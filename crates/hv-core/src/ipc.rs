// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Shared-memory IPC stub layout (the memory layout from the ADR-001 path).
//!
//! Phase 0 only reserves a shared-memory region inside each VM partition and
//! defines its layout — a ring buffer plus read/write indices — without
//! implementing a protocol. The protocol and cross-VM sharing land in Phase 1.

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
    fn ipc_region_fits_in_partition() {
        // The IPC region + the code/counter offsets before it must fit in one
        // 2 MiB block (Phase 0 has no Level-3 mapping).
        assert!(crate::partition::GUEST_IPC_OFFSET as usize + IPC_TOTAL_BYTES < 2 * 1024 * 1024);
    }
}
