// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! QEMU platform event-channel fixture (ADR-018).
//!
//! This module is a **QEMU test fixture, not an architectural model**. Real
//! boards implement the platform event channel with a mailbox/register block
//! reachable from the safety island (Phase 2); the QEMU `virt` machine has no
//! such device, so this file provides a static, non-guest-mapped control area
//! and status area that automation (gdb) can write/read while EL2 uses the
//! *same* product path (`hv-core` validation, `reset_vm`, state publishing).
//!
//! Security boundary: the control/status areas live in hypervisor image
//! memory, outside every guest partition and outside every guest stage-2
//! mapping. No guest reachable path exists to them. The fixture carries no
//! policy: it only transports raw `(action, target_vm, seq)` commands and
//! records the events EL2 publishes.

use core::ptr::{addr_of, addr_of_mut};

use murus_hv_core::config::{Config, MAX_VMS};
use murus_hv_core::lifecycle::{PlatformCommand, VmStateEvent};

/// Maximum commands the fixture queue can hold.
pub const MAX_PLATFORM_COMMANDS: usize = 8;

/// Magic value of the QEMU control area (`MURC`).
pub const PLATFORM_CONTROL_MAGIC: u32 = 0x4D55_5243;
/// Magic value of the QEMU status area (`MURS`).
pub const PLATFORM_STATUS_MAGIC: u32 = 0x4D55_5253;

/// One raw command slot. Only `pending` is consumed by EL2; automation fills
/// `action`, `target_vm` and `seq` first, then sets `pending = 1`.
#[repr(C)]
pub struct PlatformCommandSlot {
    /// Non-zero while the slot holds an unread command.
    pub pending: u32,
    /// Raw action value (validated in `hv-core`).
    pub action: u32,
    /// Raw target VM index (validated in `hv-core`).
    pub target_vm: u32,
    /// Raw sequence number (validated in `hv-core`).
    pub seq: u32,
}

const EMPTY_SLOT: PlatformCommandSlot = PlatformCommandSlot {
    pending: 0,
    action: 0,
    target_vm: 0,
    seq: 0,
};

/// Fixture control area. Automation writes command slots; EL2 drains at most
/// one slot per polling core per call.
#[repr(C)]
pub struct PlatformControlArea {
    /// `PLATFORM_CONTROL_MAGIC`.
    pub magic: u32,
    /// Reserved (kept 0).
    pub reserved: u32,
    /// Command slots in FIFO order.
    pub slots: [PlatformCommandSlot; MAX_PLATFORM_COMMANDS],
}

/// Exported fixture control symbol for gdb/test automation.
#[allow(non_upper_case_globals)]
#[no_mangle]
#[used]
pub static mut murus_platform_control: PlatformControlArea = PlatformControlArea {
    magic: PLATFORM_CONTROL_MAGIC,
    reserved: 0,
    slots: [EMPTY_SLOT; MAX_PLATFORM_COMMANDS],
};

/// Latest lifecycle state plus per-VM state, reason and sequence.
#[repr(C)]
pub struct PlatformStatusArea {
    /// `PLATFORM_STATUS_MAGIC`.
    pub magic: u32,
    /// Number of published events (wrapping).
    pub count: u32,
    /// VM index of the latest event (`u32::MAX` for an invalid target).
    pub last_vm: u32,
    /// Numeric latest state ([`murus_hv_core::lifecycle::VmLifecycleState::as_code`]).
    pub last_state: u32,
    /// Numeric latest reason ([`murus_hv_core::lifecycle::VmStateReason::as_code`]).
    pub last_reason: u32,
    /// Sequence of the latest event.
    pub last_seq: u32,
    /// Per-VM latest state code (indexed by VM).
    pub per_vm_state: [u32; MAX_VMS],
    /// Per-VM latest reason code (indexed by VM).
    pub per_vm_reason: [u32; MAX_VMS],
    /// Per-VM latest event sequence (indexed by VM).
    pub per_vm_seq: [u32; MAX_VMS],
}

/// Exported fixture status symbol for gdb/test automation.
#[allow(non_upper_case_globals)]
#[no_mangle]
#[used]
pub static mut murus_platform_status: PlatformStatusArea = PlatformStatusArea {
    magic: PLATFORM_STATUS_MAGIC,
    count: 0,
    last_vm: 0,
    last_state: 0,
    last_reason: 0,
    last_seq: 0,
    per_vm_state: [0; MAX_VMS],
    per_vm_reason: [0; MAX_VMS],
    per_vm_seq: [0; MAX_VMS],
};

/// Returns the current physical core (`MPIDR_EL1.Aff0`).
#[cfg(target_arch = "aarch64")]
fn current_core() -> usize {
    let mpidr: u64;
    // SAFETY: MPIDR_EL1 is readable at EL2.
    unsafe {
        core::arch::asm!("mrs {}, mpidr_el1", out(reg) mpidr);
    }
    (mpidr & 0xFF) as usize
}

#[cfg(not(target_arch = "aarch64"))]
fn current_core() -> usize {
    0
}

/// Routes a raw command to the pCPU owning its target VM. Unknown targets go
/// to core 0 so they are validated/rejected exactly once. This mirrors the
/// routing a real platform mailbox interrupt would perform.
fn route_core(target: u32, config: &Config) -> usize {
    let idx = target as usize;
    if idx < config.vms.len() && idx < MAX_VMS {
        config.vms[idx].pcpu as usize
    } else {
        0
    }
}

/// Drains at most one pending command routed to `core` (the platform event
/// channel read side). Raw fields are returned untouched; `hv-core` validates
/// them with the shared product policy.
///
/// # Safety
/// Called at EL2; the control area is only written by platform automation.
pub unsafe fn poll(current_core: usize, config: &Config) -> Option<PlatformCommand> {
    let area = addr_of_mut!(murus_platform_control);
    if unsafe { core::ptr::read_volatile(addr_of!((*area).magic)) } != PLATFORM_CONTROL_MAGIC {
        return None;
    }
    let slots = unsafe { addr_of_mut!((*area).slots) } as *mut PlatformCommandSlot;
    let mut i = 0usize;
    while i < MAX_PLATFORM_COMMANDS {
        let slot = unsafe { slots.add(i) };
        let pending = unsafe { core::ptr::read_volatile(addr_of!((*slot).pending)) };
        if pending != 0 {
            let target = unsafe { core::ptr::read_volatile(addr_of!((*slot).target_vm)) };
            if route_core(target, config) == current_core {
                let action = unsafe { core::ptr::read_volatile(addr_of!((*slot).action)) };
                let seq = unsafe { core::ptr::read_volatile(addr_of!((*slot).seq)) };
                // Consume before returning so no core can read the same slot
                // twice.
                unsafe { core::ptr::write_volatile(addr_of_mut!((*slot).pending), 0) };
                return Some(PlatformCommand {
                    action,
                    target_vm: target,
                    seq,
                });
            }
        }
        i += 1;
    }
    None
}

/// Records one published lifecycle event in the fixture status area.
///
/// # Safety
/// Called at EL2; the status area is read-only to automation.
pub unsafe fn publish(event: VmStateEvent) {
    let area = addr_of_mut!(murus_platform_status);
    let idx = event.vm as usize;
    if idx < MAX_VMS {
        unsafe {
            let states = addr_of_mut!((*area).per_vm_state) as *mut u32;
            let reasons = addr_of_mut!((*area).per_vm_reason) as *mut u32;
            let seqs = addr_of_mut!((*area).per_vm_seq) as *mut u32;
            core::ptr::write_volatile(states.add(idx), event.state.as_code());
            core::ptr::write_volatile(reasons.add(idx), event.reason.as_code());
            core::ptr::write_volatile(seqs.add(idx), event.seq);
        }
    }
    unsafe {
        let count = core::ptr::read_volatile(addr_of!((*area).count));
        core::ptr::write_volatile(addr_of_mut!((*area).last_vm), event.vm);
        core::ptr::write_volatile(addr_of_mut!((*area).last_state), event.state.as_code());
        core::ptr::write_volatile(addr_of_mut!((*area).last_reason), event.reason.as_code());
        core::ptr::write_volatile(addr_of_mut!((*area).last_seq), event.seq);
        // Publish count last so a reader sees a complete record.
        core::ptr::write_volatile(addr_of_mut!((*area).count), count.wrapping_add(1));
    }
}

/// Current core index (used by the platform trait adapter).
pub fn platform_core() -> usize {
    current_core()
}
