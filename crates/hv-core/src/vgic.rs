// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Pure vGIC list-register overflow queue.
//!
//! Hardware list registers (ICH_LR*_EL2) are scarce (four on the QEMU
//! cortex-a72 default). When every LR is occupied, a pending virtual interrupt
//! is kept in this per-vCPU software queue and injected on the next entry or
//! maintenance interrupt. The queue is intentionally architecture-independent
//! so its allocation, priority ordering, and overflow behaviour is
//! host-testable.
//!
//! **Requirement (06 sub-prompt, vGIC priority/preemption):** queued virtual
//! interrupts are ordered by the priority the target vCPU programmed in its
//! GICR/GICD priority registers (lower numeric value first). The queue keeps
//! its capacity of [`MAX_PENDING`]; an insertion that cannot be stored does
//! not silently vanish — it is counted in [`PendingQueue::overflow_count`] so
//! the guest-visible diagnostic and tests can detect it.

/// Maximum number of queued virtual interrupts per vCPU.
pub(crate) const MAX_PENDING: usize = 8;

/// Default virtual interrupt priority (unimplemented priority bits all set).
pub(crate) const DEFAULT_PRIORITY: u8 = 0xA0;

/// HVC #6 status: SGI queued for the target vCPU.
///
/// HVC #6 (same-VM cross-vCPU SGI injection) returns this value in `x0` after
/// a successful `set-pending` on the target vCPU. The hypercall takes
/// immediate `6` with `x0` = target vCPU index within the caller VM (0-based)
/// and `x1` = SGI INTID in `0..=15`; it never accepts a VM selector and never
/// touches a vCPU in another VM. Every successful send sets the target vCPU's
/// pending bit in a static per-vCPU 16-bit basin; duplicate sends coalesce,
/// and the bit is injected as a Group 1 virtual IRQ on the target's next
/// schedule/EL2 entry with the priority programmed in that target's
/// `GICR_IPRIORITYR0` (default `0xA0`).
///
/// State machine: `(valid target, live)` -> pending bit set -> delivered on
/// target entry -> guest IAR/EOI clears it. Invalid input returns
/// [`SGI_INVALID`]; a target not yet started/halted returns
/// [`SGI_NOT_READY`] and changes no state, allowing the caller to retry.
///
/// # Safety
/// The status value is an ABI constant; callers compare it with `0`,
/// `u64::MAX`, and `u64::MAX - 1` and must not treat [`SGI_NOT_READY`] as a
/// permanent failure.
///
/// # Panics
/// Never panics; the constants are compile-time values.
///
/// # Examples
///
/// No runnable example (the constants describe the internal HVC #6 ABI of a
/// `pub(crate)` module); `crates/hv-core/src/boot.rs` host tests and the
/// `qemu-4vm-irq` scenario cover all three status values.
#[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
pub const SGI_OK: u64 = 0;
/// HVC #6 status: target vCPU out of range or INTID outside `0..=15`.
///
/// Returned as `u64::MAX`; no pending state is changed.
#[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
pub const SGI_INVALID: u64 = u64::MAX;
/// HVC #6 status: target vCPU is not live/started; caller may retry.
///
/// Returned as `u64::MAX - 1`; no pending state is changed.
#[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
pub const SGI_NOT_READY: u64 = u64::MAX - 1;

/// One queued virtual interrupt with the priority snapshot used for ordering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingEntry {
    intid: u32,
    priority: u8,
}

/// A small priority-ordered queue of virtual interrupts waiting for an LR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PendingQueue {
    items: [PendingEntry; MAX_PENDING],
    len: u8,
    overflow: u32,
}

impl PendingQueue {
    /// Creates an empty queue.
    pub(crate) const fn new() -> Self {
        Self {
            items: [PendingEntry {
                intid: 0,
                priority: 0,
            }; MAX_PENDING],
            len: 0,
            overflow: 0,
        }
    }

    /// Clears the queue and its overflow counter for a VM reset (INV-10).
    ///
    /// A reset VM must not inherit stale software-pended virtual interrupts
    /// from before the reset.
    pub(crate) fn clear(&mut self) {
        self.len = 0;
        self.overflow = 0;
    }

    /// Returns the number of queued interrupts.
    #[cfg(test)]
    pub(crate) const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns `true` when no interrupt is queued.
    #[cfg(test)]
    pub(crate) const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the number of interrupts dropped because the queue was full.
    pub(crate) const fn overflow_count(&self) -> u32 {
        self.overflow
    }

    /// Returns the intid of the highest-priority queued interrupt.
    pub(crate) const fn peek(&self) -> Option<u32> {
        if self.len == 0 {
            None
        } else {
            Some(self.items[0].intid)
        }
    }

    /// Returns the priority of the highest-priority queued interrupt.
    pub(crate) const fn peek_priority(&self) -> Option<u8> {
        if self.len == 0 {
            None
        } else {
            Some(self.items[0].priority)
        }
    }

    /// Returns whether `intid` is already queued.
    pub(crate) fn contains(&self, intid: u32) -> bool {
        self.items[..self.len as usize]
            .iter()
            .any(|entry| entry.intid == intid)
    }

    /// Inserts `intid` at `priority` unless it is already queued or full.
    ///
    /// Lower numeric priority values are delivered first; equal priorities
    /// keep insertion (FIFO) order. Returns `true` if the interrupt is queued
    /// (including already-present), `false` when the queue is full and the new
    /// interrupt was dropped (also counted in `overflow_count`).
    pub(crate) fn push(&mut self, intid: u32, priority: u8) -> bool {
        if self.contains(intid) {
            return true;
        }
        let len = self.len as usize;
        if len == MAX_PENDING {
            self.overflow = self.overflow.saturating_add(1);
            return false;
        }
        // Insert after any entry with priority <= the new one, so equal
        // priorities preserve arrival order.
        let mut pos = len;
        while pos > 0 && self.items[pos - 1].priority > priority {
            self.items[pos] = self.items[pos - 1];
            pos -= 1;
        }
        self.items[pos] = PendingEntry { intid, priority };
        self.len += 1;
        true
    }

    /// Removes and returns the highest-priority queued interrupt.
    pub(crate) fn pop(&mut self) -> Option<u32> {
        if self.len == 0 {
            return None;
        }
        let head = self.items[0].intid;
        let len = self.len as usize;
        for i in 1..len {
            self.items[i - 1] = self.items[i];
        }
        self.len -= 1;
        Some(head)
    }
}

impl Default for PendingQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority_order_and_dedupe() {
        let mut q = PendingQueue::new();
        assert!(q.is_empty());
        assert_eq!(q.peek(), None);
        // Enqueue low, default, then high priority and observe high first.
        assert!(q.push(31, 0xC0));
        assert!(q.push(27, DEFAULT_PRIORITY));
        assert!(q.push(25, 0x40));
        assert!(q.push(27, DEFAULT_PRIORITY));
        assert_eq!(q.len(), 3);
        assert_eq!(q.peek(), Some(25));
        assert_eq!(q.peek_priority(), Some(0x40));
        // Equal priority keeps FIFO order.
        assert!(q.push(26, 0x40));
        assert_eq!(q.pop(), Some(25));
        assert_eq!(q.pop(), Some(26));
        assert_eq!(q.pop(), Some(27));
        assert_eq!(q.pop(), Some(31));
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn reset_clear_drops_stale_pending_and_overflow() {
        let mut q = PendingQueue::new();
        for i in 0..MAX_PENDING as u32 {
            assert!(q.push(i + 1, DEFAULT_PRIORITY));
        }
        assert!(!q.push(99, DEFAULT_PRIORITY));
        assert_eq!(q.overflow_count(), 1);
        q.clear();
        assert!(q.is_empty());
        assert_eq!(q.len(), 0);
        assert_eq!(q.overflow_count(), 0);
        // The queue remains usable after a reset.
        assert!(q.push(27, DEFAULT_PRIORITY));
        assert_eq!(q.pop(), Some(27));
    }

    #[test]
    fn full_queue_drops_new_but_keeps_existing_and_counts_overflow() {
        let mut q = PendingQueue::new();
        for i in 0..MAX_PENDING as u32 {
            assert!(q.push(i + 1, DEFAULT_PRIORITY));
        }
        assert_eq!(q.len(), MAX_PENDING);
        assert!(!q.push(100, DEFAULT_PRIORITY));
        assert_eq!(q.overflow_count(), 1);
        assert!(!q.push(101, 0x40));
        assert_eq!(q.overflow_count(), 2);
        assert!(q.push(1, DEFAULT_PRIORITY));
        assert_eq!(q.len(), MAX_PENDING);
        for i in 0..MAX_PENDING as u32 {
            assert_eq!(q.pop(), Some(i + 1));
        }
        assert!(q.is_empty());
        assert_eq!(q.overflow_count(), 2);
    }
}
