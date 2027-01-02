// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Round-robin scheduler: fixed configured order with a switch counter.
//!
//! The scheduler only holds **pure state** (current VM, configured VM count,
//! switch count) and the decision logic; the actual context switch, stage-2/
//! VTTBR_EL2 switch and ERET are done by [`crate::arch`] and [`crate::boot`].

use crate::config::TdmPcpu;
use crate::vm::VmId;

/// Scheduling-round threshold for test runs (≥10). Reached => deterministic
/// exit; `switches()` still counts only real VM/vCPU changes.
pub const TEST_SWITCHES: u64 = 12;

/// Fixed-order round-robin scheduler state.
#[derive(Debug, Clone, Copy)]
pub struct Scheduler {
    /// The currently running VM.
    current: VmId,
    /// The currently running vCPU within `current`.
    current_vcpu: u8,
    /// Number of configured VMs.
    count: usize,
    /// The number of VM-to-VM switches performed so far.
    switches: u64,
    /// Number of scheduling rounds (timer ticks plus yields) on this core.
    rounds: u64,
    /// Bitmask of VM indices bound to this physical CPU.
    bound: u32,
    /// Optional static TDM table for this physical CPU.
    tdm: Option<&'static TdmPcpu>,
}

impl Scheduler {
    /// Creates a scheduler for `count` VMs starting at VM index 0.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::{scheduler::Scheduler, VmId};
    /// let s = Scheduler::new(3);
    /// assert_eq!(s.current(), VmId::from_index(0));
    /// assert_eq!(s.switches(), 0);
    /// ```
    pub const fn new(count: usize) -> Self {
        Scheduler {
            current: VmId::from_index(0),
            current_vcpu: 0,
            count,
            switches: 0,
            rounds: 0,
            bound: if count >= 32 {
                u32::MAX
            } else {
                (1u32 << count) - 1
            },
            tdm: None,
        }
    }

    /// Creates a per-core scheduler for `count` VMs with binding mask `bound`.
    ///
    /// The starting VM is the lowest-index bound VM; `bound` must be non-zero
    /// for the scheduler to have runnable VMs.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::{scheduler::Scheduler, VmId};
    /// let s = Scheduler::new_bound(3, 0b100);
    /// assert_eq!(s.current(), VmId::from_index(2));
    /// assert_eq!(s.switches(), 0);
    /// ```
    pub const fn new_bound(count: usize, bound: u32) -> Self {
        let mut i = 0usize;
        let mut first = 0usize;
        while i < count && i < 32 {
            if (bound & (1u32 << i)) != 0 {
                first = i;
                break;
            }
            i += 1;
        }
        Scheduler {
            current: VmId::from_index(first),
            current_vcpu: 0,
            count,
            switches: 0,
            rounds: 0,
            bound,
            tdm: None,
        }
    }

    /// Creates a per-core scheduler with an optional static TDM table.
    ///
    /// When `tdm` is `Some`, scheduling follows the configured slot order and
    /// selects individual vCPUs; otherwise the scheduler keeps the
    /// round-robin behaviour over whole VMs (vCPU 0).
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::scheduler::Scheduler;
    /// let s = Scheduler::new_bound_tdm(3, 0b100, None);
    /// assert_eq!(s.current().index(), 2);
    /// assert_eq!(s.current_vcpu(), 0);
    /// ```
    pub const fn new_bound_tdm(count: usize, bound: u32, tdm: Option<&'static TdmPcpu>) -> Self {
        let mut s = Self::new_bound(count, bound);
        s.tdm = tdm;
        s
    }

    /// Returns the current vCPU index within [`Scheduler::current`].
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::scheduler::Scheduler;
    /// assert_eq!(Scheduler::new(2).current_vcpu(), 0);
    /// ```
    pub const fn current_vcpu(&self) -> u8 {
        self.current_vcpu
    }

    /// Returns the static TDM table, when this core uses TDM.
    pub const fn tdm(&self) -> Option<&'static TdmPcpu> {
        self.tdm
    }

    /// Selects the next live `(VM, vCPU)`.
    ///
    /// With a TDM table the order is the configured slot order, starting after
    /// the current slot and skipping halted vCPUs. Without TDM this is the
    /// existing round-robin over whole VMs with vCPU 0.
    pub fn pick_next_live_slot(
        &self,
        mut is_halted: impl FnMut(VmId, u8) -> bool,
    ) -> Option<(VmId, u8)> {
        if let Some(tdm) = self.tdm {
            let n = tdm.slots.len();
            if n == 0 {
                return None;
            }
            let mut start = 0usize;
            for (i, slot) in tdm.slots.iter().enumerate() {
                if slot.vm as usize == self.current.index() && slot.vcpu == self.current_vcpu {
                    start = i;
                    break;
                }
            }
            for step in 1..=n {
                let slot = &tdm.slots[(start + step) % n];
                let id = VmId::from_index(slot.vm as usize);
                if !is_halted(id, slot.vcpu) {
                    return Some((id, slot.vcpu));
                }
            }
            return None;
        }
        self.pick_next_live(|id| is_halted(id, 0)).map(|id| (id, 0))
    }

    /// Records a switch to `(to, vcpu)`.
    pub fn record_switch_slot(&mut self, to: VmId, vcpu: u8) {
        if to != self.current || vcpu != self.current_vcpu {
            self.switches += 1;
        }
        self.current = to;
        self.current_vcpu = vcpu;
        self.rounds += 1;
    }

    /// Returns whether any VM is bound to this scheduler's core.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::scheduler::Scheduler;
    /// assert!(Scheduler::new_bound(3, 0b001).has_vms());
    /// assert!(!Scheduler::new_bound(3, 0).has_vms());
    /// ```
    pub const fn has_vms(&self) -> bool {
        self.bound != 0
    }

    /// Returns the current VM.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::{scheduler::Scheduler, VmId};
    /// assert_eq!(Scheduler::new(2).current(), VmId::from_index(0));
    /// ```
    pub const fn current(&self) -> VmId {
        self.current
    }

    /// Returns the number of switches performed so far.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::scheduler::Scheduler;
    /// assert_eq!(Scheduler::new(2).switches(), 0);
    /// ```
    pub const fn switches(&self) -> u64 {
        self.switches
    }

    /// Returns the number of scheduling rounds on this core.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::scheduler::Scheduler;
    /// assert_eq!(Scheduler::new(2).rounds(), 0);
    /// ```
    pub const fn rounds(&self) -> u64 {
        self.rounds
    }

    /// Selects the next live VM in round-robin order, skipping halted ones.
    ///
    /// This is a pure selection (no state mutation, no counter change): the
    /// caller decides whether to actually switch and, if so, calls
    /// [`record_switch`]. A halted VM is skipped without consuming a switch
    /// count, so the counter reflects real context switches only (N-8).
    ///
    /// `is_halted` reports whether a VM must not be scheduled. Returns `None`
    /// when every VM is halted.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::{scheduler::Scheduler, VmId};
    /// let s = Scheduler::new(2);
    /// assert_eq!(s.pick_next_live(|_| false), Some(VmId::from_index(1)));
    /// assert_eq!(
    ///     s.pick_next_live(|id| id == VmId::from_index(1)),
    ///     Some(VmId::from_index(0))
    /// );
    /// assert_eq!(s.pick_next_live(|_| true), None);
    /// ```
    pub fn pick_next_live(&self, mut is_halted: impl FnMut(VmId) -> bool) -> Option<VmId> {
        let mut candidate = self.current;
        for _ in 0..self.count {
            candidate = candidate.next(self.count);
            let idx = candidate.index();
            let bound = idx < 32 && (self.bound & (1u32 << idx)) != 0;
            if bound && !is_halted(candidate) {
                return Some(candidate);
            }
        }
        None
    }

    /// Records an actual context switch to `to`: advances the current VM and
    /// increments the switch counter. A switch back to the *same* VM (a
    /// self-switch, possible when the other VMs are halted) does not advance
    /// the counter — only real VM-to-VM transitions count (N-17).
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::{scheduler::Scheduler, VmId};
    /// let mut s = Scheduler::new(2);
    /// s.record_switch(VmId::from_index(1));
    /// assert_eq!(s.current(), VmId::from_index(1));
    /// assert_eq!(s.switches(), 1);
    /// // A self-switch does not advance the counter (N-17).
    /// s.record_switch(VmId::from_index(1));
    /// assert_eq!(s.switches(), 1);
    /// ```
    pub fn record_switch(&mut self, to: VmId) {
        self.record_switch_slot(to, 0);
    }

    /// Whether the deterministic exit threshold has been reached.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::scheduler::{Scheduler, TEST_SWITCHES};
    /// let mut s = Scheduler::new(2);
    /// assert!(!s.should_exit());
    /// for _ in 0..TEST_SWITCHES {
    ///     let to = s.pick_next_live(|_| false).unwrap();
    ///     s.record_switch(to);
    /// }
    /// assert!(s.should_exit());
    /// ```
    pub fn should_exit(&self) -> bool {
        self.rounds >= TEST_SWITCHES
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(i: usize) -> VmId {
        VmId::from_index(i)
    }

    #[test]
    fn round_robin_over_three_vms() {
        let mut s = Scheduler::new(3);
        assert_eq!(s.current(), v(0));
        for expected in [1, 2, 0] {
            let to = s.pick_next_live(|_| false).unwrap();
            assert_eq!(to, v(expected));
            s.record_switch(to);
        }
        assert_eq!(s.switches(), 3);
    }

    #[test]
    fn skips_halted_vms() {
        let mut s = Scheduler::new(3);
        // VM1 halted: from VM0 the next live VM is VM2.
        assert_eq!(s.pick_next_live(|id| id == v(1)), Some(v(2)));
        s.record_switch(v(1));
        assert_eq!(s.pick_next_live(|id| id == v(1)), Some(v(2)));
        assert_eq!(s.switches(), 1);
    }

    #[test]
    fn none_when_all_halted() {
        let s = Scheduler::new(3);
        assert_eq!(s.pick_next_live(|_| true), None);
    }

    #[test]
    fn self_switch_does_not_count() {
        let mut s = Scheduler::new(2);
        let to = s.pick_next_live(|id| id == v(1)).unwrap();
        assert_eq!(to, v(0));
        s.record_switch(to);
        assert_eq!(s.switches(), 0);
        assert_eq!(s.current(), v(0));
    }

    #[test]
    fn bound_scheduler_skips_unbound_vms() {
        let mut s = Scheduler::new_bound(3, 0b010);
        assert_eq!(s.current(), v(1));
        assert_eq!(s.pick_next_live(|_| false), Some(v(1)));
        s.record_switch(v(1));
        assert_eq!(s.rounds(), 1);
        assert_eq!(s.switches(), 0);
    }

    #[test]
    fn exits_after_threshold() {
        let mut s = Scheduler::new(2);
        for _ in 0..TEST_SWITCHES {
            let to = s.pick_next_live(|_| false).unwrap();
            s.record_switch(to);
        }
        assert!(s.should_exit());
    }
}
