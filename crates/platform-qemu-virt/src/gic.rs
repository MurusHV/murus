// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! GICv3 physical-side initialization for CPU0 on the QEMU `virt` machine.
//!
//! Phase 0 only uses the physical interrupt path: the EL2 physical timer
//! (CNTHP, PPI INTID 26) is delivered to EL2 via `HCR_EL2.IMO` and drives the
//! 1 ms VM round-robin. Virtual interrupt injection (`ICC_*_EL1` list
//! registers) is deferred to Phase 1.

use crate::memory::{GICD_BASE, GICR_BASE};

/// GICD control register offset.
const GICD_CTLR: usize = 0x0000;
/// GICR_WAKER offset (redistributor control page).
const GICR_WAKER: usize = 0x0014;

/// SGI/PPI register page offset within the redistributor frame.
const GICR_SGI_BASE: usize = 0x1_0000;
/// GICR_IGROUPR0 (INTID 0..31 group).
const GICR_IGROUPR0: usize = GICR_SGI_BASE + 0x0080;
/// GICR_ISENABLER0 (INTID 0..31 enable).
const GICR_ISENABLER0: usize = GICR_SGI_BASE + 0x0100;
/// GICR_IPRIORITYR6 (INTID 24..27); CNTHP = INTID 26 => byte 2 (bits 23:16).
const GICR_IPRIORITYR6: usize = GICR_SGI_BASE + 0x0400 + 6 * 4;

/// CNTHP priority (lower = higher priority; 0xA0 is arbitrary but above the mask).
const CNTHP_PRIORITY: u32 = 0xA0;

/// INTID of the EL2 physical timer (CNTHP), a shared PPI.
pub const CNTHP_INTID: u64 = 26;

/// Initializes the physical GICv3 for CPU0 and configures PPI 26 (CNTHP).
///
/// # Safety
/// Must be called exactly once, at EL2, on CPU0, after `ICC_SRE_EL2.SRE` is
/// writable (the caller runs before any guest executes).
///
/// # Examples
///
/// No runnable example (MMIO + AArch64 inline assembly, host-incompatible);
/// exercised by `make test-run` under QEMU.
pub unsafe fn init() {
    // 1. Use the system-register interface at EL2.
    unsafe {
        core::arch::asm!("msr icc_sre_el2, {v}", v = in(reg) 1u64);
        // 2. Priority mask: allow every priority.
        core::arch::asm!("msr icc_pmr_el1, {v}", v = in(reg) 0xFFu64);
        // 3. Enable group 1 interrupts.
        core::arch::asm!("msr icc_igrpen1_el1, {v}", v = in(reg) 1u64);
    }

    // 4. Distributor: affinity routing (ARE, bit 4) + enable group 1
    //    non-secure (EnableGrp1NS, bit 1). Per the GICv3 spec GICD_CTLR
    //    layout: [0]=EnableGrp0, [1]=EnableGrp1NS, [2]=EnableGrp1S, [4]=ARE_S,
    //    [5]=ARE_NS, [6]=DS. In single-security-state (DS=1) mode QEMU already
    //    sets ARE (bit 4) and DS (bit 6) at reset, so we only add EnableGrp1NS.
    write_mmio32(GICD_BASE as usize + GICD_CTLR, (1 << 4) | (1 << 1));

    // 5. Wake the redistributor (clear ProcessorSleep [1] and ChildrenAsleep [2]).
    let waker = GICR_BASE as usize + GICR_WAKER;
    write_mmio32(waker, 0);
    while read_mmio32(waker) & 0x6 != 0 {
        core::hint::spin_loop();
    }

    // 6. PPI 26 (CNTHP): group 1, priority, enable.
    // NOTE: `GICR_IGROUPR0`/`GICR_IPRIORITYR6`/`GICR_ISENABLER0` are full
    // offsets from the redistributor base (already include `GICR_SGI_BASE`),
    // so they are added to `GICR_BASE` directly — not to `GICR_BASE +
    // GICR_SGI_BASE` (which would double-count the SGI frame and land in the
    // unmapped VLPI frame).
    write_mmio32(
        GICR_BASE as usize + GICR_IGROUPR0,
        read_mmio32(GICR_BASE as usize + GICR_IGROUPR0) | (1 << 26),
    );
    write_mmio32(
        GICR_BASE as usize + GICR_IPRIORITYR6,
        (read_mmio32(GICR_BASE as usize + GICR_IPRIORITYR6) & !(0xFF << 16))
            | (CNTHP_PRIORITY << 16),
    );
    write_mmio32(
        GICR_BASE as usize + GICR_ISENABLER0,
        read_mmio32(GICR_BASE as usize + GICR_ISENABLER0) | (1 << 26),
    );
}

/// Acknowledges the current group 1 interrupt and returns its INTID.
///
/// # Safety
/// Must be called from the EL2 IRQ handler while a group 1 interrupt is active.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn ack() -> u64 {
    let iar: u64;
    unsafe {
        core::arch::asm!("mrs {v}, icc_iar1_el1", v = out(reg) iar);
    }
    iar & 0x00FF_FFFF
}

/// Signals end-of-interrupt for `intid`.
///
/// # Safety
/// `intid` must be the value returned by a preceding [`ack`].
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn eoi(intid: u64) {
    unsafe {
        core::arch::asm!("msr icc_eoir1_el1, {v}", v = in(reg) intid);
    }
}

/// Reads a 32-bit MMIO register.
///
/// # Safety
/// `addr` must be a valid, readable MMIO register address.
fn read_mmio32(addr: usize) -> u32 {
    // SAFETY: `addr` is a GICv3 register valid on the QEMU virt machine.
    unsafe { core::ptr::read_volatile(addr as *const u32) }
}

/// Writes a 32-bit MMIO register.
///
/// # Safety
/// `addr` must be a valid, writable MMIO register address.
fn write_mmio32(addr: usize, value: u32) {
    // SAFETY: `addr` is a GICv3 register valid on the QEMU virt machine.
    unsafe { core::ptr::write_volatile(addr as *mut u32, value) }
}
