// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! EL2 system-register access and constants (unsafe quarantine zone).
//!
//! Contains only architectural (aarch64) registers — **no MMIO addresses or
//! board-level constants** (those live in the platform crate). Register values
//! and rationale are documented in `NOTES.md` §"EL2 register configuration".

/// Reads a 64-bit system register (`mrs`).
///
/// The macro wraps the `asm!` in an inner `unsafe {}` (required under
/// `unsafe_op_in_unsafe_fn`). The caller's unsafety comes from *when* it is
/// invoked (must be at EL2 with the right semantics), not from the `mrs` itself.
macro_rules! mrs {
    ($reg:literal) => {{
        let v: u64;
        unsafe {
            core::arch::asm!(
                concat!("mrs {v}, ", $reg),
                v = out(reg) v,
                options(preserves_flags),
            );
        }
        v
    }};
}

/// Writes a 64-bit system register (`msr`).
///
/// Same as [`mrs!`]: the `asm!` is wrapped in an inner `unsafe {}` and the
/// caller's unsafety comes from when it is invoked.
macro_rules! msr {
    ($reg:literal, $v:expr) => {{
        let v: u64 = $v;
        unsafe {
            core::arch::asm!(
                concat!("msr ", $reg, ", {v}"),
                v = in(reg) v,
                options(preserves_flags),
            );
        }
    }};
}

pub(crate) use {mrs, msr};

// ---- HCR_EL2 ----------------------------------------------------------------
/// VM = 1: enable stage-2 translation for EL1&0.
const HCR_EL2_VM: u64 = 1 << 0;
/// FMO = 1: route physical FIQs to EL2.
const HCR_EL2_FMO: u64 = 1 << 3;
/// IMO = 1: route physical IRQs to EL2 (the CNTHP timer interrupt is handled at EL2).
const HCR_EL2_IMO: u64 = 1 << 4;
/// AMO = 1: route physical SErrors to EL2.
const HCR_EL2_AMO: u64 = 1 << 5;
/// RW = 1: EL1 executes in AArch64.
const HCR_EL2_RW: u64 = 1 << 31;

/// HCR_EL2 initial value: `0x8000_0039` (TGE=0, E2H=0; a typical Type-1 hypervisor
/// configuration).
pub const HCR_EL2_INIT: u64 = HCR_EL2_VM | HCR_EL2_FMO | HCR_EL2_IMO | HCR_EL2_AMO | HCR_EL2_RW;

// ---- VTCR_EL2 ---------------------------------------------------------------
/// T0SZ = 32 (32-bit IPA space, covering 4 GB).
const VTCR_EL2_T0SZ: u64 = 32;
/// SL0 = 0b01 (start at Level 1: a 2-level walk, Level-1 table -> Level-2 block).
///
/// Note: with a 4 KB granule the SL0 encoding is `0b00`=Level 2, `0b01`=Level 1,
/// `0b10`=Level 0 (invalid), `0b11`=Level 3 (see the ARM ARM VTCR_EL2.SL0). We must
/// start at Level 1: with a 32-bit IPA the Level-2 index is `IPA[29:21]`, which only
/// covers the low 1 GB, whereas the partitions live at `0x50000000`/`0x60000000`
/// (`IPA[30] = 1`) and need a Level-1 table to first locate the 1 GB region.
const VTCR_EL2_SL0: u64 = 0b01 << 6;
/// IRGN0 = WB (inner cacheability of the stage-2 walk).
const VTCR_EL2_IRGN0: u64 = 0b01 << 8;
/// ORGN0 = WB (outer cacheability of the stage-2 walk).
const VTCR_EL2_ORGN0: u64 = 0b01 << 10;
/// SH0 = Inner Shareable (shareability of the stage-2 walk).
const VTCR_EL2_SH0: u64 = 0b11 << 12;
/// TG0 = 0b00 (4 KB granule).
const VTCR_EL2_TG0: u64 = 0b00 << 14;
/// PS = 0b000 (32-bit physical address; 2 GB RAM is sufficient).
const VTCR_EL2_PS: u64 = 0b000 << 16;
/// DS = 1: the stage-2 MemAttr[3:0] field is a `MAIR_EL2` index (not a direct
/// encoding). Without this, MemAttr=0 would decode to Device-nGnRnE and the RAM
/// partitions would lose Normal-cacheable semantics.
const VTCR_EL2_DS: u64 = 1 << 32;

/// VTCR_EL2 initial value: `0x1_0000_3560` (HA=0, HD=0: AF is pinned to 1 by
/// software; DS=1: MemAttr indexes MAIR_EL2).
pub const VTCR_EL2_INIT: u64 = VTCR_EL2_T0SZ
    | VTCR_EL2_SL0
    | VTCR_EL2_IRGN0
    | VTCR_EL2_ORGN0
    | VTCR_EL2_SH0
    | VTCR_EL2_TG0
    | VTCR_EL2_PS
    | VTCR_EL2_DS;

// ---- MAIR_EL2 ---------------------------------------------------------------
/// attr0 = Normal memory, Inner/Outer Write-Back non-transient = `0xFF`.
const MAIR_ATTR_NORMAL_WB: u64 = 0xFF;
/// attr1 = Device-nGnRnE = `0x00`.
const MAIR_ATTR_DEVICE_NGNRN: u64 = 0x00;

/// MAIR_EL2 initial value: `0x0000_00FF` (attr0=Normal WB, attr1=Device-nGnRnE).
/// Used by the stage-2 MemAttr field because `VTCR_EL2.DS = 1`.
pub const MAIR_EL2_INIT: u64 = MAIR_ATTR_NORMAL_WB | (MAIR_ATTR_DEVICE_NGNRN << 8);

// ---- SCTLR_EL2 --------------------------------------------------------------
/// SCTLR_EL2 initial value: `0x0`.
///
/// M=0 keeps EL2 stage-1 translation disabled (EL2 accesses physical addresses
/// directly and only programs stage-2 for guests); I=0/C=0 leave the EL2 caches
/// disabled (correct, if slow, for Phase 0); EE=0/E0E=0 select little-endian;
/// WXN=0. Writing it explicitly documents the reset value rather than relying on
/// the reset state, as required by the stage-2 enablement checklist.
pub const SCTLR_EL2_INIT: u64 = 0x0;

/// Configures the EL2 system registers: SPSel=1 (use SP_EL2 at EL2), SCTLR_EL2,
/// HCR_EL2, VTCR_EL2, MAIR_EL2.
///
/// # Safety
/// Must be called exactly once, at EL2, before entering any guest.
pub unsafe fn configure_el2() {
    unsafe {
        core::arch::asm!(
            "msr spsel, #1",
            "msr sctlr_el2, {sctlr}",
            "msr hcr_el2, {hcr}",
            "msr vtcr_el2, {vtcr}",
            "msr mair_el2, {mair}",
            "isb",
            sctlr = in(reg) SCTLR_EL2_INIT,
            hcr = in(reg) HCR_EL2_INIT,
            vtcr = in(reg) VTCR_EL2_INIT,
            mair = in(reg) MAIR_EL2_INIT,
        );
    }
}

/// Switches the stage-2 page table: writes VTTBR_EL2 (VMID + table base) and
/// invalidates the relevant TLBs.
///
/// Switch order: write VTTBR -> `isb` -> `tlbi vmalls12e1is` -> `dsb ish` -> `isb`.
///
/// # Safety
/// `table` must point to a 4 KiB-aligned Level-1 root table built by
/// [`crate::stage2::Stage2Builder`]; `vmid` must be non-zero (0 is reserved).
///
/// # Panics
/// Panics if `table` is not 4 KiB aligned (a programming error that must be caught
/// at boot rather than produce a misaligned stage-2 walk).
pub unsafe fn set_vttbr(vmid: u16, table: u64) {
    assert!(
        table & 0xFFF == 0,
        "stage-2 root table must be 4 KiB aligned"
    );
    let vttbr = ((vmid as u64) << 48) | (table & 0x0000_FFFF_FFFF_F000);
    unsafe {
        core::arch::asm!(
            "msr vttbr_el2, {vttbr}",
            "isb",
            "tlbi vmalls12e1is",
            "dsb ish",
            "isb",
            vttbr = in(reg) vttbr,
        );
    }
}

/// Reads ESR_EL2 (exception syndrome register).
///
/// # Safety
/// Call only from the EL2 exception-handling path.
pub unsafe fn read_esr() -> u64 {
    mrs!("esr_el2")
}

/// Reads ELR_EL2 (the trap return address = guest PC).
///
/// # Safety
/// Call only from the EL2 exception-handling path.
pub unsafe fn read_elr_el2() -> u64 {
    mrs!("elr_el2")
}

/// Reads FAR_EL2 (faulting virtual address).
///
/// # Safety
/// Call only from the EL2 exception-handling path.
pub unsafe fn read_far_el2() -> u64 {
    mrs!("far_el2")
}

/// Reads HPFAR_EL2 (the stage-2 fault IPA; meaningful only when stage-2 took the
/// exception).
///
/// # Safety
/// Call only from the EL2 exception-handling path.
pub unsafe fn read_hpfar_el2() -> u64 {
    mrs!("hpfar_el2")
}
