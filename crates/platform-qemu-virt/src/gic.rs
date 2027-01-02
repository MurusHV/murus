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

/// INTID of the GICv3 virtualization maintenance interrupt (PPI 25).
pub const VGIC_MAINT_INTID: u64 = 25;

/// SGI used by the QEMU physical-FIQ fixture to inject a lower-EL FIQ.
pub const FIQ_FIXTURE_SGI: u32 = 15;

/// Per-core redistributor frame stride on QEMU `virt` (RD_base + SGI_base).
const GICR_STRIDE: usize = 0x2_0000;

/// Initializes the physical GICv3 distributor and CPU0, then configures core 0.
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
    // 1. Use the system-register interface at EL2 on this core.
    // 2. Priority mask: allow every priority.
    // 3. Enable group 1 interrupts.
    unsafe {
        core::arch::asm!("msr icc_sre_el2, {v}", v = in(reg) 0x9u64);
        core::arch::asm!("msr icc_pmr_el1, {v}", v = in(reg) 0xFFu64);
        core::arch::asm!("msr icc_igrpen1_el1, {v}", v = in(reg) 1u64);
        // Group 0 is enabled so the QEMU fixture can deliver a physical FIQ
        // to EL2 (HCR_EL2.FMO) as the INV-9 lower-EL asynchronous fault
        // stimulus. Existing Group 1 timer/vGIC/SPI behavior is unchanged.
        core::arch::asm!("msr icc_igrpen0_el1, {v}", v = in(reg) 1u64);
    }

    // 4. Distributor: affinity routing + enable group 0 and group 1.
    //    GICv3 GICD_CTLR layout: [0]=EnableGrp0, [1]=EnableGrp1NS,
    //    [2]=EnableGrp1S, [4]=ARE_S, [5]=ARE_NS, [6]=DS. In single-security
    //    state (DS=1) QEMU treats bit 4 as ARE; with two security states
    //    (DS=0) the non-secure view needs ARE_NS (bit 5). Set both so SPI
    //    IROUTER writes are honoured regardless of QEMU's DS reset value.
    // Linux's GICv3 driver enables both Group 1A (bit 1) and Group 1
    // (bit 0) alongside ARE_NS (bit 4). The bit-0 enable is required for
    // non-secure SPIs to be forwarded from GICD to the CPU interface.
    write_mmio32(GICD_BASE as usize + GICD_CTLR, (1 << 4) | (1 << 1) | 1);

    // 5. Per-core redistributor and PPI configuration for CPU0.
    // SAFETY: CPU0 at EL2; GICR frame 0 is valid on the QEMU virt machine.
    unsafe { init_core(0) };
}

/// Initializes the GICv3 redistributor, CPU interface and PPIs for `core`.
///
/// # Safety
/// Must be called at EL2 on `core` with a valid core index (< 4 on QEMU's
/// default 4-CPU `virt` configuration).
///
/// # Examples
///
/// No runnable example (MMIO + AArch64 inline assembly, host-incompatible);
/// exercised by `make test-run` under QEMU.
pub unsafe fn init_core(core: usize) {
    // Redistributor frame for this core.
    let gicr = GICR_BASE as usize + core * GICR_STRIDE;

    // Use the system-register interface on this core.
    unsafe {
        core::arch::asm!("msr icc_sre_el2, {v}", v = in(reg) 0x9u64);
        core::arch::asm!("msr icc_pmr_el1, {v}", v = in(reg) 0xFFu64);
        core::arch::asm!("msr icc_igrpen1_el1, {v}", v = in(reg) 1u64);
        core::arch::asm!("msr icc_igrpen0_el1, {v}", v = in(reg) 1u64);
    }

    // Wake the redistributor (clear ProcessorSleep [1] and ChildrenAsleep [2]).
    let waker = gicr + GICR_WAKER;
    write_mmio32(waker, 0);
    while read_mmio32(waker) & 0x6 != 0 {
        core::hint::spin_loop();
    }

    // PPI 26 (CNTHP): group 1, priority, enable. All offsets already include
    // GICR_SGI_BASE, so they are added to the redistributor frame base.
    write_mmio32(
        gicr + GICR_IGROUPR0,
        read_mmio32(gicr + GICR_IGROUPR0) | (1 << 26) | (1 << 25),
    );
    write_mmio32(
        gicr + GICR_IPRIORITYR6,
        (read_mmio32(gicr + GICR_IPRIORITYR6) & !(0xFFFF << 8))
            | (CNTHP_PRIORITY << 16)
            | (CNTHP_PRIORITY << 8),
    );
    write_mmio32(
        gicr + GICR_ISENABLER0,
        read_mmio32(gicr + GICR_ISENABLER0) | (1 << 26) | (1 << 25) | (1 << FIQ_FIXTURE_SGI),
    );
    // FIQ_FIXTURE_SGI (15) is a Group 0 interrupt (GICR_IGROUPR0 bit 15 clear)
    // with priority 0xA0 so the QEMU FIQ fixture reaches EL2 as a physical FIQ.
    write_mmio32(
        gicr + GICR_IGROUPR0,
        read_mmio32(gicr + GICR_IGROUPR0) & !(1 << FIQ_FIXTURE_SGI),
    );
    let prio_reg = gicr + GICR_SGI_BASE + 0x0400 + ((FIQ_FIXTURE_SGI / 4) * 4) as usize;
    let prio_shift = (FIQ_FIXTURE_SGI % 4) * 8;
    write_mmio32(
        prio_reg,
        (read_mmio32(prio_reg) & !(0xFFu32 << prio_shift))
            | ((CNTHP_PRIORITY & 0xFF) << prio_shift),
    );
}

/// Enables and routes a shared peripheral interrupt (INTID >= 32) to `core`.
///
/// Used for host PCIe legacy INTx lines exposed by QEMU `virt` (SPIs 3..6 ->
/// INTIDs 35..38). The SPI is placed in Group 1, given priority 0xA0 and its
/// IROUTER affinity set to `Aff0 = core`.
///
/// # Safety
/// Must be called at EL2 on the primary core before the owning VM runs; the
/// distributor must already be enabled by [`init`].
///
/// # Examples
///
/// No runnable example (MMIO, host-incompatible); exercised by `make test SCENARIO=qemu-4vm-smmu-pcie`.
pub unsafe fn enable_spi(intid: u32, core: usize) {
    if !(32..1020).contains(&intid) {
        return;
    }
    let id = intid as usize;
    let word = id / 32;
    let bit = 1u32 << (id % 32);
    let group_off = GICD_BASE as usize + 0x0080 + 4 * word;
    let enable_off = GICD_BASE as usize + 0x0100 + 4 * word;
    write_mmio32(group_off, read_mmio32(group_off) | bit);
    write_mmio32(enable_off, read_mmio32(enable_off) | bit);
    // Priority byte register (one byte per INTID); write via byte access.
    let prio = (GICD_BASE as usize + 0x0400 + id) as *mut u8;
    // SAFETY: GICD_IPRIORITYR is a byte-addressable register array.
    unsafe { core::ptr::write_volatile(prio, 0xA0) };
    // Keep the architectural level-triggered configuration for host INTx.
    // (QEMU's virtio INTx line stays asserted between requests; forcing edge
    // here loses subsequent completions after the first EOI.)
    // IROUTER: the affinity value uses MPIDR affinity packing
    // (Aff0 at bits [7:0], Aff1 at [15:8], Aff2 at [23:16], Aff3 at [32+]);
    // the Linux GICv3 driver writes this packed value directly. QEMU's CPUs
    // have Aff1..3=0, so Aff0 is simply the CPU index. Writing it at bit 24
    // or 32 silently targets the wrong/nonexistent CPU.
    let router = (GICD_BASE as usize + 0x6000 + 8 * id) as *mut u64;
    // SAFETY: GICD_IROUTER<n> is a valid 64-bit register for an SPI.
    unsafe { core::ptr::write_volatile(router, core as u64) };
    // SAFETY: barrier after GIC register updates.
    unsafe { core::arch::asm!("dsb ishst", "isb") };
}

/// Disables a shared peripheral interrupt in the physical distributor.
///
/// Used when a host INTx SPI is forwarded to a VM: the physical line is
/// deactivated immediately so the vGIC maintenance PPI is not blocked, while
/// the guest handles the virtual interrupt. [`enable_spi`] re-enables it after
/// the guest completion.
///
/// # Safety
/// Must be called at EL2 on the routed core; the distributor must be enabled.
///
/// # Examples
///
/// No runnable example (MMIO, host-incompatible); exercised by `make test SCENARIO=qemu-4vm-smmu-pcie`.
pub unsafe fn disable_spi(intid: u32) {
    if !(32..1020).contains(&intid) {
        return;
    }
    let word = (intid as usize) / 32;
    let bit = 1u32 << (intid as usize % 32);
    // GICD_ISENABLER (0x100) is write-1-to-set; to clear the enable bit the
    // write must go to GICD_ICENABLER (0x180).
    let disable_off = GICD_BASE as usize + 0x0180 + 4 * word;
    write_mmio32(disable_off, bit);
    // SAFETY: barrier after GIC register update.
    unsafe { core::arch::asm!("dsb ishst", "isb") };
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
