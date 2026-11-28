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
    pub const fn new() -> Self {
        Scheduler {
            current: VmId::Vm0,
            switches: 0,
        }
    }

    /// Returns the current VM.
    pub const fn current(&self) -> VmId {
        self.current
    }

    /// Returns the number of switches performed so far.
    pub const fn switches(&self) -> u64 {
        self.switches
    }

    /// Records one switch, advancing to the next VM and returning the VM that
    /// was current **before** the switch.
    pub fn advance(&mut self) -> VmId {
        let from = self.current;
        self.current = self.current.next();
        self.switches += 1;
        from
    }

    /// Whether the deterministic exit threshold has been reached.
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
        assert_eq!(s.advance(), VmId::Vm0);
        assert_eq!(s.current(), VmId::Vm1);
        assert_eq!(s.advance(), VmId::Vm1);
        assert_eq!(s.current(), VmId::Vm0);
        assert_eq!(s.switches(), 2);
    }

    #[test]
    fn exits_after_threshold() {
        let mut s = Scheduler::new();
        for _ in 0..TEST_SWITCHES {
            s.advance();
        }
        assert!(s.should_exit());
    }
}
