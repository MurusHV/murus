// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Pure vGIC list-register overflow queue.
//!
//! Hardware list registers (ICH_LR*_EL2) are scarce (four on the QEMU
//! cortex-a72 default). When every LR is occupied, a pending virtual interrupt
//! is kept in this per-VM software queue and injected on the next entry or
//! maintenance interrupt. The queue is intentionally architecture-independent
//! so its allocation and overflow behaviour is host-testable.

/// Maximum number of queued virtual interrupts per VM.
pub(crate) const MAX_PENDING: usize = 8;

/// A small FIFO of virtual interrupt IDs waiting for a free list register.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PendingQueue {
    items: [u32; MAX_PENDING],
    len: u8,
}

impl PendingQueue {
    /// Creates an empty queue.
    pub(crate) const fn new() -> Self {
        Self {
            items: [0; MAX_PENDING],
            len: 0,
        }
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

    /// Returns the oldest queued interrupt without removing it.
    pub(crate) const fn peek(&self) -> Option<u32> {
        if self.len == 0 {
            None
        } else {
            Some(self.items[0])
        }
    }

    /// Returns whether `intid` is already queued.
    pub(crate) fn contains(&self, intid: u32) -> bool {
        self.items[..self.len as usize].contains(&intid)
    }

    /// Enqueues `intid` unless it is already queued or the queue is full.
    ///
    /// Returns `true` if the interrupt is queued (including already-present),
    /// `false` when the queue is full and the new interrupt was dropped.
    pub(crate) fn push(&mut self, intid: u32) -> bool {
        if self.contains(intid) {
            return true;
        }
        let len = self.len as usize;
        if len == MAX_PENDING {
            return false;
        }
        self.items[len] = intid;
        self.len += 1;
        true
    }

    /// Removes and returns the oldest queued interrupt.
    pub(crate) fn pop(&mut self) -> Option<u32> {
        if self.len == 0 {
            return None;
        }
        let head = self.items[0];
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
    fn fifo_order_and_dedupe() {
        let mut q = PendingQueue::new();
        assert!(q.is_empty());
        assert_eq!(q.peek(), None);
        assert!(q.push(27));
        assert!(q.push(31));
        assert!(q.push(27));
        assert_eq!(q.len(), 2);
        assert_eq!(q.pop(), Some(27));
        assert_eq!(q.pop(), Some(31));
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn full_queue_drops_new_but_keeps_existing() {
        let mut q = PendingQueue::new();
        for i in 0..MAX_PENDING as u32 {
            assert!(q.push(i + 1));
        }
        assert_eq!(q.len(), MAX_PENDING);
        assert!(!q.push(100));
        assert!(q.push(1));
        assert_eq!(q.len(), MAX_PENDING);
        for i in 0..MAX_PENDING as u32 {
            assert_eq!(q.pop(), Some(i + 1));
        }
        assert!(q.is_empty());
    }
}
