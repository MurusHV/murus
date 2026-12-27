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

/// Byte offset of the endpoint count in the guest boot descriptor.
pub const IPC_ENDPOINT_COUNT_OFFSET: usize = 0x100;
/// Byte offset of the descriptor's static endpoint table.
pub const IPC_ENDPOINT_TABLE_OFFSET: usize = 0x108;
/// Size of one endpoint-table entry (ring base, channel/role, IRQ).
pub const IPC_ENDPOINT_BYTES: usize = 24;
/// Capacity of the descriptor's endpoint table. A VM has at most one endpoint
/// per static channel, so one slot per channel covers every configuration.
pub const IPC_ENDPOINT_CAPACITY: usize = MAX_IPC_CHANNELS;
/// End offset of the descriptor data written by EL2. The configuration
/// validator still reserves a whole page.
pub const IPC_DESCRIPTOR_BYTES: usize =
    IPC_ENDPOINT_TABLE_OFFSET + IPC_ENDPOINT_BYTES * IPC_ENDPOINT_CAPACITY;

/// One static endpoint of a VM in the guest boot descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct IpcEndpoint {
    /// Shared ring region address (the channel's configured base).
    pub ring_base: u64,
    /// Channel index in the low 32 bits, role in the high 32 bits
    /// (1 = sender, 2 = receiver).
    pub channel_and_role: u64,
    /// Virtual INTID delivered to this endpoint.
    pub irq: u64,
}

/// Build the endpoint table for `vm` from the static channel list.
///
/// Endpoints are ordered by channel index, matching the sender/receiver order
/// in the configuration. `count` is at most [`IPC_ENDPOINT_CAPACITY`].
pub fn endpoint_table(
    channels: &[crate::config::IpcChannel],
    vm: usize,
) -> ([IpcEndpoint; IPC_ENDPOINT_CAPACITY], usize) {
    let mut endpoints = [IpcEndpoint {
        ring_base: 0,
        channel_and_role: 0,
        irq: 0,
    }; IPC_ENDPOINT_CAPACITY];
    let mut count = 0;
    for (index, channel) in channels.iter().enumerate() {
        if count >= IPC_ENDPOINT_CAPACITY {
            break;
        }
        let role = if channel.from as usize == vm {
            1u64
        } else if channel.to as usize == vm {
            2u64
        } else {
            continue;
        };
        endpoints[count] = IpcEndpoint {
            ring_base: channel.base,
            channel_and_role: (index as u64) | (role << 32),
            irq: channel.irq as u64,
        };
        count += 1;
    }
    (endpoints, count)
}

/// Return the first endpoint's legacy descriptor fields for `vm`, or the
/// fallback (`partition.ipc_addr()`, 0, 0) when the VM has no endpoints.
pub fn first_endpoint_fields(
    channels: &[crate::config::IpcChannel],
    vm: usize,
    fallback_base: u64,
) -> (u64, u64, u64) {
    let (endpoints, count) = endpoint_table(channels, vm);
    if count == 0 {
        (fallback_base, 0, 0)
    } else {
        (
            endpoints[0].ring_base,
            endpoints[0].channel_and_role,
            endpoints[0].irq,
        )
    }
}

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

/// Clears every pending doorbell for `vm` on a full VM reset (INV-10).
///
/// Only the target VM's own pending mask is cleared: channels between other
/// VMs are untouched, so a reset never disturbs unrelated IPC traffic.
#[cfg(any(target_arch = "aarch64", test))]
pub(crate) fn clear_all_pending(vm: usize) {
    if vm < MAX_VMS {
        PENDING[vm].store(0, Ordering::Release);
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
    fn reset_clears_only_target_vm_pending() {
        let target = 5usize;
        let other = 6usize;
        set_pending(target, 0);
        set_pending(target, 2);
        set_pending(other, 1);
        clear_all_pending(target);
        assert_eq!(pending_mask(target), 0);
        // Channels belonging to other VMs are not disturbed (INV-10).
        assert_eq!(pending_mask(other) & 0b10, 0b10);
        clear_all_pending(other);
        assert_eq!(pending_mask(other), 0);
    }

    fn channel(from: u8, to: u8, base: u64, irq: u32) -> crate::config::IpcChannel {
        crate::config::IpcChannel {
            name: "test",
            from,
            to,
            base,
            irq,
        }
    }

    #[test]
    fn descriptor_layout_keeps_legacy_fields_and_fits_page() {
        assert_eq!(IPC_ENDPOINT_COUNT_OFFSET, 0x100);
        assert_eq!(IPC_ENDPOINT_TABLE_OFFSET, 0x108);
        assert_eq!(IPC_ENDPOINT_BYTES, 24);
        assert_eq!(IPC_ENDPOINT_CAPACITY, MAX_IPC_CHANNELS);
        const {
            assert!(IPC_ENDPOINT_COUNT_OFFSET >= 64);
            assert!(IPC_DESCRIPTOR_BYTES <= IPC_PAGE_BYTES);
        }
        assert_eq!(
            IPC_DESCRIPTOR_BYTES,
            IPC_ENDPOINT_TABLE_OFFSET + 24 * MAX_IPC_CHANNELS
        );
    }

    #[test]
    fn endpoint_table_empty_vm_uses_fallback_fields() {
        let channels = [channel(1, 2, 0x6000_0000, 40)];
        let (endpoints, count) = endpoint_table(&channels, 0);
        assert_eq!(count, 0);
        assert_eq!(endpoints[0].ring_base, 0);
        assert_eq!(
            first_endpoint_fields(&channels, 0, 0x4000_0000),
            (0x4000_0000, 0, 0)
        );
    }

    #[test]
    fn endpoint_table_encodes_single_sender_and_receiver() {
        let channels = [channel(0, 1, 0x6000_0000, 51)];
        let (sender, sender_count) = endpoint_table(&channels, 0);
        assert_eq!(sender_count, 1);
        assert_eq!(
            sender[0],
            IpcEndpoint {
                ring_base: 0x6000_0000,
                channel_and_role: 1u64 << 32,
                irq: 51,
            }
        );
        let (receiver, receiver_count) = endpoint_table(&channels, 1);
        assert_eq!(receiver_count, 1);
        assert_eq!(receiver[0].channel_and_role, 2u64 << 32);
    }

    #[test]
    fn endpoint_table_encodes_multiple_endpoints_in_channel_order() {
        // Two outgoing and two incoming endpoints for VM 0, in the same shape
        // as the four-VM scenario.
        let channels = [
            channel(0, 1, 0x6000_0000, 52),
            channel(1, 0, 0x6000_2000, 53),
            channel(0, 2, 0x6000_4000, 54),
            channel(2, 0, 0x6000_6000, 55),
        ];
        let (endpoints, count) = endpoint_table(&channels, 0);
        assert_eq!(count, 4);
        assert_eq!(endpoints[0].channel_and_role, (1u64 << 32));
        assert_eq!(endpoints[0].irq, 52);
        assert_eq!(endpoints[1].channel_and_role, 1 | (2u64 << 32));
        assert_eq!(endpoints[1].irq, 53);
        assert_eq!(endpoints[2].channel_and_role, 2 | (1u64 << 32));
        assert_eq!(endpoints[2].ring_base, 0x6000_4000);
        assert_eq!(endpoints[3].channel_and_role, 3 | (2u64 << 32));
        assert_eq!(endpoints[3].irq, 55);
        // The legacy descriptor fields advertise the first endpoint.
        assert_eq!(
            first_endpoint_fields(&channels, 0, 0x4000_0000),
            (0x6000_0000, 1u64 << 32, 52)
        );
    }

    #[test]
    fn endpoint_table_handles_maximum_channel_count() {
        let mut channels = [crate::config::IpcChannel {
            name: "max",
            from: 0,
            to: 1,
            base: 0x6000_0000,
            irq: 40,
        }; MAX_IPC_CHANNELS];
        for (i, ch) in channels.iter_mut().enumerate() {
            // Alternate direction so VM 0 and VM 1 each have one endpoint per
            // channel and therefore exactly MAX_IPC_CHANNELS endpoints.
            ch.from = (i % 2) as u8;
            ch.to = ((i % 2) ^ 1) as u8;
            ch.base = 0x6000_0000 + (i as u64) * 0x2000;
            ch.irq = 40 + i as u32;
        }
        let (_, count0) = endpoint_table(&channels, 0);
        let (_, count1) = endpoint_table(&channels, 1);
        assert_eq!(count0, MAX_IPC_CHANNELS);
        assert_eq!(count1, MAX_IPC_CHANNELS);
    }

    #[test]
    fn ipc_region_fits_in_partition() {
        // The IPC region + the code/counter offsets before it must fit in one
        // 2 MiB block (Phase 0 has no Level-3 mapping).
        assert!(crate::partition::GUEST_IPC_OFFSET as usize + IPC_TOTAL_BYTES < 2 * 1024 * 1024);
    }
}
