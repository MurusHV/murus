// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Shared-memory IPC layout and EL2 doorbell state.
//!
//! Phase 0 reserved a ring plus read/write indices inside each VM partition.
//! Phase 1 generalizes that layout to statically configured channels: the
//! channel region is mapped into the configured sender and receiver, and the
//! sender rings the receiver with a hypercall doorbell (ADR-008). This module
//! owns the ABI constants and the pending-doorbell mask; configuration,
//! mapping and vGIC injection live in `config`, `stage2` and `boot`.

/// Ring-buffer byte capacity (data area, excluding the index header).
///
/// # Panics
/// Never — this module only declares constants and runs `const`-friendly layout
/// assertions in its tests.
pub const IPC_RING_BYTES: usize = 4096;
/// Byte offset of the read index (u32) within the IPC region.
pub const IPC_READ_INDEX_OFFSET: usize = 0x0;
/// Byte offset of the write index (u32) within the IPC region.
pub const IPC_WRITE_INDEX_OFFSET: usize = 0x4;
/// Byte offset of the data area within the IPC region.
pub const IPC_DATA_OFFSET: usize = 0x8;
/// Total IPC region size (read/write index header + data area).
pub const IPC_TOTAL_BYTES: usize = IPC_DATA_OFFSET + IPC_RING_BYTES;
/// Size of one stage-2 page.
pub const IPC_PAGE_BYTES: usize = 4096;
/// Size of the shared IPC channel mapping (two pages, covering the 4104-byte
/// ring layout with page granularity). Both endpoints map the whole region.
pub const IPC_MAP_BYTES: usize = 2 * IPC_PAGE_BYTES;

/// Maximum number of static IPC channels (one bit per channel in a pending
/// doorbell mask).
pub const MAX_IPC_CHANNELS: usize = 8;

/// HVC immediate value for an IPC doorbell. The capability is the static
/// channel index passed in x0; the exact calling/semantics are documented in
/// AOU-030.
pub const IPC_DOORBELL_HVC: u16 = 4;
/// Doorbell accepted and queued for the receiver.
pub const IPC_OK: u64 = 0;
/// Channel does not exist or the caller is not the configured sender.
pub const IPC_ERR_INVALID: u64 = u64::MAX;
/// Receiver is currently halted; the doorbell was not queued.
pub const IPC_ERR_NOT_READY: u64 = u64::MAX - 1;

#[cfg(any(target_arch = "aarch64", test))]
#[cfg(any(target_arch = "aarch64", test))]
use crate::config::MAX_VMS;
#[cfg(any(target_arch = "aarch64", test))]
use core::sync::atomic::{AtomicU32, Ordering};

#[cfg(any(target_arch = "aarch64", test))]
static PENDING: [AtomicU32; MAX_VMS] = [const { AtomicU32::new(0) }; MAX_VMS];

/// Queue a doorbell for `vm` on `channel` in the per-VM pending mask.
#[cfg(any(target_arch = "aarch64", test))]
pub(crate) fn set_pending(vm: usize, channel: usize) {
    if vm < MAX_VMS && channel < MAX_IPC_CHANNELS {
        let bit = 1u32 << channel;
        let _ = PENDING[vm].fetch_or(bit, Ordering::Release);
    }
}

/// Return the pending doorbell bits for `vm`.
#[cfg(any(target_arch = "aarch64", test))]
pub(crate) fn pending_mask(vm: usize) -> u32 {
    if vm < MAX_VMS {
        PENDING[vm].load(Ordering::Acquire)
    } else {
        0
    }
}

/// Clear a delivered doorbell bit. Coalescing is intentional: a doorbell
/// need only make the receiver observe the ring, not count events.
#[cfg(any(target_arch = "aarch64", test))]
pub(crate) fn clear_pending(vm: usize, channel: usize) {
    if vm < MAX_VMS && channel < MAX_IPC_CHANNELS {
        let bit = !(1u32 << channel);
        let _ = PENDING[vm].fetch_and(bit, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_has_no_overlap() {
        assert_eq!(IPC_READ_INDEX_OFFSET, 0);
        assert_eq!(IPC_WRITE_INDEX_OFFSET, 4);
        assert_eq!(IPC_DATA_OFFSET, 8);
        assert_eq!(IPC_TOTAL_BYTES, 8 + IPC_RING_BYTES);
        assert!(IPC_RING_BYTES.is_power_of_two());
    }

    #[test]
    fn pending_doorbells_coalesce_and_clear() {
        let vm = 7usize;
        set_pending(vm, 0);
        set_pending(vm, 0);
        set_pending(vm, 3);
        assert_eq!(pending_mask(vm) & 0b1001, 0b1001);
        clear_pending(vm, 0);
        assert_eq!(pending_mask(vm) & 0b1001, 0b1000);
        clear_pending(vm, 3);
        assert_eq!(pending_mask(vm) & 0b1001, 0);
    }

    #[test]
    fn ipc_region_fits_in_partition() {
        // The IPC region + the code/counter offsets before it must fit in one
        // 2 MiB block (Phase 0 has no Level-3 mapping).
        assert!(crate::partition::GUEST_IPC_OFFSET as usize + IPC_TOTAL_BYTES < 2 * 1024 * 1024);
    }
}
