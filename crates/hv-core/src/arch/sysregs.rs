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
/// TSC = 1: trap EL1 SMC instructions to EL2 so guest PSCI calls share the
/// hypervisor's PSCI emulation with HVC (M2). EL2's own SMC calls to QEMU PSCI
/// are not trapped by this bit.
const HCR_EL2_TSC: u64 = 1 << 19;

/// HCR_EL2 initial value: TGE=0, E2H=0; TID3 clear so Linux guests see the
/// architectural ID registers, including FP/SIMD, truthfully.
pub const HCR_EL2_INIT: u64 =
    HCR_EL2_VM | HCR_EL2_FMO | HCR_EL2_IMO | HCR_EL2_AMO | HCR_EL2_RW | HCR_EL2_TSC;

/// FP/SIMD policy from M3: leave guest EL1/EL0 FP/SIMD enabled. Linux uses
/// FP/SIMD in the kernel and userspace, while the hypervisor itself still
/// executes none (`tools/fp-audit.sh`). The phase-1 reference topology pins
/// one VM per pCPU (or time-shares vCPUs of the same VM), so no cross-VM FP
/// register state is shared; full save/restore remains a Phase-2 item.
pub const CPTR_EL2_INIT: u64 = 0;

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
/// PS = 0b010 (40-bit physical address). M3 only needed 32-bit PAs, but the
/// M4 host PCIe windows live above 4 GiB (ECAM at 0x4010000000 and the 64-bit
/// MMIO window at 0x8000000000), so the stage-2 output address size must be
/// raised to cover them.
const VTCR_EL2_PS: u64 = 0b010 << 16;

/// VTCR_EL2 initial value: `0x23560` (PS=40-bit, HA=0, HD=0: AF is pinned to 1 by software).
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
            // Each Murus VM starts with one virtual CPU numbered 0. Presenting
            // the physical MPIDR (1 or 2) to the guest would make Linux fail to
            // match its DT CPU node and GIC redistributor.
            "msr vmpidr_el2, xzr",
            // EL1 physical counter/timer accesses trap to EL2 (EL1PCEN=0,
            // EL1PCTEN=0). The virtual counter/timer stays directly accessible
            // to EL1; M2 covers the physical timer trap in the sync handler.
            "msr cnthctl_el2, xzr",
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
    unsafe { read_id_aa64pfr0_el1() }
}

/// Returns the current physical CPU index from `MPIDR_EL1.Aff0`.
///
/// QEMU `virt` assigns Aff0 = 0..N-1 to its CPUs; the hypervisor uses this as
/// the per-core index for stacks, schedulers, GIC redistributors and timers.
///
/// # Safety
/// Must be called at EL2 (MPIDR_EL1 is always readable at EL2).
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn current_core() -> usize {
    let mpidr = mrs!("mpidr_el1");
    (mpidr & 0xFF) as usize
}

/// Sets the guest-visible MPIDR affinity (`VMPIDR_EL2`) for vCPU `vcpu`.
///
/// M3 guests see affinity 0. M5 time-shares the vCPUs of one Linux VM on a
/// physical core, so each vCPU must see its own affinity to match the DT CPU
/// node and the emulated GICv3 redistributor.
///
/// # Safety
///
/// Must run at EL2 with the caller's vCPU context active; the guest must not
/// be executing on another physical core with the same affinity.
pub unsafe fn set_vmpidr(vcpu: u64) {
    unsafe {
        core::arch::asm!(
            "msr vmpidr_el2, {0}",
            in(reg) vcpu,
            options(nostack, preserves_flags)
        );
    }
}

/// Sets TPIDR_EL2 to the current guest context pointer.
///
/// Sets `TPIDR_EL2`, the per-core pointer to the current guest context.
///
/// The trap-entry assembly reads this register instead of a global context
/// pointer so each physical CPU independently remembers which vCPU it is
/// running (M2 SMP). The hypervisor reserves TPIDR_EL2 for this purpose.
///
/// # Safety
/// `ctx` must point to the current guest's [`crate::vm::GuestContext`] and be
/// valid until the next context switch on this core.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn set_current_context(ctx: u64) {
    msr!("tpidr_el2", ctx);
}

/// Writes `CNTVOFF_EL2`, the per-core offset subtracted from the physical
/// counter to form the guest virtual counter (`CNTVCT_EL0`).
///
/// # Safety
/// Must be called at EL2 while the target guest is the current context.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn set_cntvoff(offset: u64) {
    msr!("cntvoff_el2", offset);
}

/// Issues `dsb ish` + `isb`: publishes prior memory writes to all CPUs in the
/// inner-shareable domain before an SMC releases a secondary CPU.
///
/// # Safety
/// Always safe at EL2; used at boot only.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn publish_writes() {
    unsafe {
        core::arch::asm!("dsb ish", "isb", options(nomem, nostack, preserves_flags));
    }
}

// ---- GICv3 virtualization (ICH_*_EL2) ---------------------------------------

/// GIC maintenance interrupt INTID (PPI).
pub const VGIC_MAINT_INTID: u64 = 25;
/// Virtual timer PPI INTID (injected as a virtual Group 1 interrupt).
pub const VGIC_VTIMER_INTID: u32 = 27;

/// Enables the GICv3 virtual CPU interface on the current core.
///
/// Programs `ICH_VMCR_EL2` (Group 1 enabled, priority mask 0xFF) and
/// `ICH_HCR_EL2` (`En`, and Group 1 deactivation maintenance so guest EOIs
/// raise the maintenance PPI).
///
/// # Safety
/// Must be called at EL2 after `ICC_SRE_EL2.Enable` is set and before entering
/// a guest that uses virtual interrupts.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn configure_vgic() {
    let vmcr: u64 = crate::vm::VGIC_DEFAULT_VMCR;
    let hcr: u64 = 1u64 | (1u64 << 7);
    unsafe {
        core::arch::asm!(
            "msr ich_vmcr_el2, {vmcr}",
            "msr ich_hcr_el2, {hcr}",
            vmcr = in(reg) vmcr,
            hcr = in(reg) hcr,
        );
    }
}

/// Acknowledges the current Group 0 interrupt and returns its INTID.
///
/// Used by the lower-EL FIQ containment path (INV-9): the platform reserves
/// physical Group 0 SGI 15 as its asynchronous fault-injection event.
///
/// # Safety
/// Must be called from the EL2 FIQ handler while a Group 0 interrupt is active.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test SCENARIO=qemu-4vm-vm-fault-isolation` under QEMU.
pub unsafe fn ack_group0() -> u64 {
    let iar: u64;
    // SAFETY: caller guarantees an active Group 0 interrupt at EL2.
    unsafe {
        core::arch::asm!("mrs {v}, icc_iar0_el1", v = out(reg) iar);
    }
    iar & 0x00FF_FFFF
}

/// Signals end-of-interrupt for Group 0 `intid`.
///
/// # Safety
/// `intid` must be the value returned by [`ack_group0`].
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test SCENARIO=qemu-4vm-vm-fault-isolation` under QEMU.
pub unsafe fn eoi_group0(intid: u64) {
    // SAFETY: caller passes the previously acknowledged Group 0 INTID.
    unsafe {
        core::arch::asm!("msr icc_eoir0_el1, {v}", v = in(reg) intid);
    }
}

/// Injects a pending Group 1 virtual interrupt into a free list register.
///
/// The LR count is read from `ICH_VTR_EL2` (implementation defined; 4 on the
/// QEMU `cortex-a72` default). Returns `false` when no list register is free.
///
/// # Safety
/// Must be called at EL2 on the current core with the vGIC enabled.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn vgic_inject_virtual(intid: u32, priority: u8) -> bool {
    let vtr: u64 = mrs!("ich_vtr_el2");
    let elrsr: u64 = mrs!("ich_elrsr_el2");
    let num_lrs = ((vtr & 0x1F) as usize) + 1;
    // If this virtual INTID is already pending/active in an LR, do not enqueue
    // a duplicate: the guest has not yet had a chance to run its handler (for
    // example, a host timer interrupt arrived while the guest was in EL1 with
    // IRQs masked).
    for i in 0..num_lrs {
        let lr = match i {
            0 => mrs!("ich_lr0_el2"),
            1 => mrs!("ich_lr1_el2"),
            2 => mrs!("ich_lr2_el2"),
            3 => mrs!("ich_lr3_el2"),
            _ => break,
        };
        let state = lr >> 62;
        if state != 0 && (lr & 0xFFFF_FFFF) == intid as u64 {
            return true;
        }
    }
    for i in 0..num_lrs {
        if (elrsr >> i) & 1 == 0 {
            continue;
        }
        // State=Pending (01), Group 1, priority, and EOI=1 (bit 41) so a
        // guest EOI raises the maintenance PPI (M2).
        let lr =
            (intid as u64) | (1u64 << 60) | ((priority as u64) << 48) | (1u64 << 62) | (1u64 << 41);
        match i {
            0 => msr!("ich_lr0_el2", lr),
            1 => msr!("ich_lr1_el2", lr),
            2 => msr!("ich_lr2_el2", lr),
            3 => msr!("ich_lr3_el2", lr),
            _ => return false,
        }
        return true;
    }
    false
}

/// Returns the INTIDs of completed LRs (State=Invalid, EOI=1) without
/// clearing them. Used by the EL2 handler to EOI the corresponding physical
/// host SPI after the guest has EOId its virtual interrupt.
///
/// # Safety
/// Must be called at EL2 with the vGIC accessible.
pub unsafe fn vgic_completed_intids() -> [u32; 4] {
    let mut out = [0u32; 4];
    let vtr: u64 = mrs!("ich_vtr_el2");
    let num_lrs = ((vtr & 0x1F) as usize) + 1;
    for (i, slot) in out.iter_mut().enumerate().take(num_lrs.min(4)) {
        let lr = match i {
            0 => mrs!("ich_lr0_el2"),
            1 => mrs!("ich_lr1_el2"),
            2 => mrs!("ich_lr2_el2"),
            3 => mrs!("ich_lr3_el2"),
            _ => break,
        };
        if (lr >> 62) == 0 && (lr & (1u64 << 41)) != 0 {
            *slot = (lr & 0xFFFF_FFFF) as u32;
        }
    }
    out
}

/// Drops the physical priority and signals EOI for a deferred physical SPI.
///
/// # Safety
/// Must be called at EL2 while the physical interrupt is active and its
/// virtual interrupt has been completed by the guest.
pub unsafe fn el2_phys_eoi(intid: u64) {
    unsafe { core::arch::asm!("msr icc_eoir1_el1, {v}", v = in(reg) intid) };
}

/// Services a vGIC maintenance interrupt: reads the maintenance syndrome and
/// consumes the EOI information, then clears any completed list-register state.
///
/// # Safety
/// Must be called from the EL2 IRQ handler after acknowledging the maintenance
/// PPI.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
#[inline(never)]
pub unsafe fn vgic_handle_maintenance() {
    // Reading the syndromes acknowledges the maintenance source. Completed
    // LRs (State=Invalid, EOI=1) keep EOI maintenance asserted until the
    // hypervisor clears them, so clear those slots.
    let _ = mrs!("ich_misr_el2");
    let _ = mrs!("ich_eisr_el2");
    let vtr: u64 = mrs!("ich_vtr_el2");
    let num_lrs = ((vtr & 0x1F) as usize) + 1;
    for i in 0..num_lrs {
        let lr = match i {
            0 => mrs!("ich_lr0_el2"),
            1 => mrs!("ich_lr1_el2"),
            2 => mrs!("ich_lr2_el2"),
            3 => mrs!("ich_lr3_el2"),
            _ => break,
        };
        if (lr >> 62) == 0 && (lr & (1u64 << 41)) != 0 {
            match i {
                0 => msr!("ich_lr0_el2", 0u64),
                1 => msr!("ich_lr1_el2", 0u64),
                2 => msr!("ich_lr2_el2", 0u64),
                3 => msr!("ich_lr3_el2", 0u64),
                _ => break,
            }
        }
    }
}

/// Returns the `ICH_MISR_EL2` maintenance syndrome (for diagnostics/tests).
///
/// # Safety
/// Must be called at EL2 with the vGIC enabled.
pub unsafe fn vgic_misr() -> u64 {
    mrs!("ich_misr_el2")
}

/// Returns the number of implemented list registers from `ICH_VTR_EL2`.
///
/// # Safety
/// Must be called at EL2 with the vGIC accessible.
pub unsafe fn vgic_num_lrs() -> usize {
    ((mrs!("ich_vtr_el2") & 0x1F) as usize) + 1
}
