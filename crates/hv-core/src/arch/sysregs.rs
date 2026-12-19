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
/// TID3 = 1: trap ID_AA64PFR0_EL1 and the ID register group to EL2 so the
/// hypervisor can hide FP/SIMD when its own FP/SIMD usage is forbidden.
const HCR_EL2_TID3: u64 = 1 << 29;

/// HCR_EL2 initial value: `0xA000_0039` (TGE=0, E2H=0; TID3=1 to sanitize ID
/// registers so guests see no FP/SIMD).
pub const HCR_EL2_INIT: u64 =
    HCR_EL2_VM | HCR_EL2_FMO | HCR_EL2_IMO | HCR_EL2_AMO | HCR_EL2_RW | HCR_EL2_TID3;

/// CPTR_EL2.TFP: trap EL1/EL0 accesses to FP/SIMD registers to EL2.
const CPTR_EL2_TFP: u64 = 1 << 10;
/// CPTR_EL2.TZ: trap SVE accesses to EL2.
const CPTR_EL2_TZ: u64 = 1 << 8;

/// FP/SIMD policy: advertise no FP/SIMD (sanitized ID_AA64PFR0_EL1) and trap
/// any attempted FP/SIMD access. The hypervisor itself executes no FP/SIMD
/// instructions (enforced by `tools/fp-audit.sh`), so it cannot save/restore
/// guest V registers; the trap policy is therefore deny-and-report-absent.
pub const CPTR_EL2_INIT: u64 = CPTR_EL2_TFP | CPTR_EL2_TZ;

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

/// VTCR_EL2 initial value: `0x3560` (HA=0, HD=0: AF is pinned to 1 by software).
///
/// Note: `VTCR_EL2.DS` (bit 32) is part of FEAT_LPA2 and is RES0 on Cortex-A72;
/// it is intentionally left 0. Even where FEAT_LPA2 exists, `DS` only affects
/// output-address/shareability encoding — never whether `MemAttr[3:0]` is a
/// `MAIR_EL2` index. Stage-2 `MemAttr[3:0]` is **always** a Table D8-96 direct
/// encoding, so `MAIR_EL2` is not programmed here (see `crate::stage2`).
pub const VTCR_EL2_INIT: u64 = VTCR_EL2_T0SZ
    | VTCR_EL2_SL0
    | VTCR_EL2_IRGN0
    | VTCR_EL2_ORGN0
    | VTCR_EL2_SH0
    | VTCR_EL2_TG0
    | VTCR_EL2_PS;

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
/// HCR_EL2, VTCR_EL2.
///
/// `MAIR_EL2` is deliberately **not** programmed: it only provides the attribute
/// encodings for EL2's own stage-1 translations, and with `HCR_EL2.E2H = 0` and
/// `SCTLR_EL2.M = 0` EL2 performs no stage-1 translation. Stage-2 `MemAttr[3:0]`
/// is a Table D8-96 direct encoding and does not consult `MAIR_EL2`.
///
/// # Safety
/// Must be called exactly once, at EL2, before entering any guest.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn configure_el2() {
    unsafe {
        core::arch::asm!(
            "msr spsel, #1",
            "msr sctlr_el2, {sctlr}",
            "msr hcr_el2, {hcr}",
            "msr vtcr_el2, {vtcr}",
            "msr cptr_el2, {cptr}",
            "isb",
            sctlr = in(reg) SCTLR_EL2_INIT,
            hcr = in(reg) HCR_EL2_INIT,
            vtcr = in(reg) VTCR_EL2_INIT,
            cptr = in(reg) CPTR_EL2_INIT,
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
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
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
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn read_esr() -> u64 {
    mrs!("esr_el2")
}

/// Reads ELR_EL2 (the trap return address = guest PC).
///
/// # Safety
/// Call only from the EL2 exception-handling path.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn read_elr_el2() -> u64 {
    mrs!("elr_el2")
}

/// Reads FAR_EL2 (faulting virtual address).
///
/// # Safety
/// Call only from the EL2 exception-handling path.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn read_far_el2() -> u64 {
    mrs!("far_el2")
}

/// Reads HPFAR_EL2 (the stage-2 fault IPA; meaningful only when stage-2 took the
/// exception).
///
/// # Safety
/// Call only from the EL2 exception-handling path.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn read_hpfar_el2() -> u64 {
    mrs!("hpfar_el2")
}

/// Reads the architectural `ID_AA64PFR0_EL1` value visible to EL2.
///
/// # Safety
/// Must be called at EL2 where the register is readable.
pub unsafe fn read_id_aa64pfr0_el1() -> u64 {
    mrs!("id_aa64pfr0_el1")
}

/// Returns the `ID_AA64PFR0_EL1` value a guest is allowed to observe.
///
/// FP (bits 16..19), AdvSIMD (bits 20..23), and SVE (bits 32..35 in newer
/// revisions; masked here too) are cleared because the guest FP/SIMD policy
/// is deny-and-report-absent. Guest-visible ID fields must match the chosen
/// policy (no lying about implemented state).
///
/// # Safety
/// Must be called at EL2 where `ID_AA64PFR0_EL1` is readable.
pub unsafe fn guest_id_aa64pfr0_el1() -> u64 {
    // SAFETY: caller is at EL2.
    let raw = unsafe { read_id_aa64pfr0_el1() };
    raw & !((0xFFu64 << 16) | (0xFu64 << 32))
}
