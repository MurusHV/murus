// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Round-robin scheduler: fixed order VM0 → VM1 → VM0 … with a switch counter.
//!
//! The scheduler only holds **pure state** (current VM, switch count) and the
//! decision logic; the actual context switch, stage-2/VTTBR_EL2 switch and ERET
//! are done by [`crate::arch`] and [`crate::boot`].

use crate::vm::VmId;

/// Switch-count threshold for test runs (≥10). Reached => deterministic exit.
pub const TEST_SWITCHES: u64 = 12;

/// Fixed-order round-robin scheduler state.
#[derive(Debug, Clone, Copy)]
pub struct Scheduler {
    /// The currently running VM.
    current: VmId,
    /// The number of switches performed so far.
    switches: u64,
}

impl Scheduler {
    /// Creates a scheduler starting at [`VmId::Vm0`].
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::{scheduler::Scheduler, VmId};
    /// let s = Scheduler::new();
    /// assert_eq!(s.current(), VmId::Vm0);
    /// assert_eq!(s.switches(), 0);
    /// ```
    pub const fn new() -> Self {
        Scheduler {
            current: VmId::Vm0,
            switches: 0,
        }
    }

    /// Returns the current VM.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::{scheduler::Scheduler, VmId};
    /// assert_eq!(Scheduler::new().current(), VmId::Vm0);
    /// ```
    pub const fn current(&self) -> VmId {
        self.current
    }

    /// Returns the number of switches performed so far.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::scheduler::Scheduler;
    /// assert_eq!(Scheduler::new().switches(), 0);
    /// ```
    pub const fn switches(&self) -> u64 {
        self.switches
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
    /// let s = Scheduler::new();
    /// assert_eq!(s.pick_next_live(|_| false), Some(VmId::Vm1));
    /// assert_eq!(s.pick_next_live(|id| id == VmId::Vm1), Some(VmId::Vm0));
    /// assert_eq!(s.pick_next_live(|_| true), None);
    /// ```
    pub fn pick_next_live(&self, mut is_halted: impl FnMut(VmId) -> bool) -> Option<VmId> {
        let mut candidate = self.current;
        for _ in 0..VmId::COUNT {
            candidate = candidate.next();
            if !is_halted(candidate) {
                return Some(candidate);
            }
        }
        None
    }

    /// Records an actual context switch to `to`: advances the current VM and
    /// increments the switch counter. A switch back to the *same* VM (a
    /// self-switch, possible when the other VM is halted) does not advance the
    /// counter — only real VM-to-VM transitions count (N-17).
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::{scheduler::Scheduler, VmId};
    /// let mut s = Scheduler::new();
    /// s.record_switch(VmId::Vm1);
    /// assert_eq!(s.current(), VmId::Vm1);
    /// assert_eq!(s.switches(), 1);
    /// // A self-switch does not advance the counter (N-17).
    /// s.record_switch(VmId::Vm1);
    /// assert_eq!(s.switches(), 1);
    /// ```
    pub fn record_switch(&mut self, to: VmId) {
        if to != self.current {
            self.switches += 1;
        }
        self.current = to;
    }

    /// Whether the deterministic exit threshold has been reached.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::scheduler::{Scheduler, TEST_SWITCHES};
    /// let mut s = Scheduler::new();
    /// assert!(!s.should_exit());
    /// for _ in 0..TEST_SWITCHES {
    ///     let to = s.pick_next_live(|_| false).unwrap();
    ///     s.record_switch(to);
    /// }
    /// assert!(s.should_exit());
    /// ```
    pub fn should_exit(&self) -> bool {
        self.switches >= TEST_SWITCHES
    }
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternates_vm0_vm1() {
        let mut s = Scheduler::new();
        assert_eq!(s.current(), VmId::Vm0);
        let to = s.pick_next_live(|_| false).unwrap();
        assert_eq!(to, VmId::Vm1);
        s.record_switch(to);
        assert_eq!(s.current(), VmId::Vm1);
        let to = s.pick_next_live(|_| false).unwrap();
        assert_eq!(to, VmId::Vm0);
        s.record_switch(to);
        assert_eq!(s.current(), VmId::Vm0);
        assert_eq!(s.switches(), 2);
    }

    #[test]
    fn skips_halted_vms() {
        let mut s = Scheduler::new();
        // VM1 is halted: pick_next_live from VM0 must still yield VM0 (only live VM).
        assert_eq!(s.pick_next_live(|id| id == VmId::Vm1), Some(VmId::Vm0));
        // From VM1's perspective, the only live VM is VM0.
        s.record_switch(VmId::Vm1);
        assert_eq!(s.pick_next_live(|id| id == VmId::Vm1), Some(VmId::Vm0));
        // A skip does not count as a switch.
        assert_eq!(s.switches(), 1);
    }

    #[test]
    fn none_when_all_halted() {
        let s = Scheduler::new();
        assert_eq!(s.pick_next_live(|_| true), None);
    }

    #[test]
    fn self_switch_does_not_count() {
        let mut s = Scheduler::new();
        // With VM1 halted, pick_next_live from VM0 yields VM0 (self-switch).
        let to = s.pick_next_live(|id| id == VmId::Vm1).unwrap();
        assert_eq!(to, VmId::Vm0);
        s.record_switch(to);
        // A self-switch must not advance the counter (N-17).
        assert_eq!(s.switches(), 0);
        assert_eq!(s.current(), VmId::Vm0);
    }

    #[test]
    fn exits_after_threshold() {
        let mut s = Scheduler::new();
        for _ in 0..TEST_SWITCHES {
            let to = s.pick_next_live(|_| false).unwrap();
            s.record_switch(to);
        }
        assert!(s.should_exit());
    }
}
