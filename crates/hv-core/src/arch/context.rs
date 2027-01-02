// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Guest context save/restore (the `unsafe` core).
//!
//! The GPRs (x0..x30) are read/written directly by the trap-entry assembly
//! ([`crate::arch::vectors`]) with `stp`/`ldp` into/from [`GuestContext::x`]
//! (the first 31 contiguous `u64`s at offset 0). The remaining system registers
//! are read/written by name here with `mrs`/`msr`. Finally [`restore_and_eret`]
//! restores the GPRs and `eret`s.

use super::sysregs::{mrs, msr};
use crate::vm::GuestContext;

/// Saves the current guest's non-GPR system-register state into `ctx`.
///
/// Precondition: `ctx.x` is already filled by the trap-entry assembly
/// (x0..x30). This saves `pc` (ELR_EL2), `pstate` (SPSR_EL2) and the remaining
/// EL1 system registers. ELR_EL2/SPSR_EL2 are not modified by any Rust code, so
/// they can be read after entering Rust.
///
/// # Safety
/// Only called from the EL2 trap path after the trap-entry assembly has saved
/// the GPRs.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn save_sysregs(ctx: &mut GuestContext) {
    ctx.pc = mrs!("elr_el2");
    ctx.pstate = mrs!("spsr_el2");
    ctx.sp_el0 = mrs!("sp_el0");
    ctx.sp_el1 = mrs!("sp_el1");
    ctx.elr_el1 = mrs!("elr_el1");
    ctx.spsr_el1 = mrs!("spsr_el1");
    ctx.esr_el1 = mrs!("esr_el1");
    ctx.far_el1 = mrs!("far_el1");
    ctx.sctlr_el1 = mrs!("sctlr_el1");
    ctx.tcr_el1 = mrs!("tcr_el1");
    ctx.ttbr0_el1 = mrs!("ttbr0_el1");
    ctx.ttbr1_el1 = mrs!("ttbr1_el1");
    ctx.mair_el1 = mrs!("mair_el1");
    ctx.vbar_el1 = mrs!("vbar_el1");
    ctx.cpacr_el1 = mrs!("cpacr_el1");
    ctx.mdscr_el1 = mrs!("mdscr_el1");
    ctx.tpidr_el0 = mrs!("tpidr_el0");
    ctx.tpidr_el1 = mrs!("tpidr_el1");
    ctx.tpidrro_el0 = mrs!("tpidrro_el0");
    ctx.cntv_ctl_el0 = mrs!("cntv_ctl_el0");
    ctx.cntv_cval_el0 = mrs!("cntv_cval_el0");
    // CNTV_TVAL_EL0 is deliberately **not** saved: reading it with
    // CNTV_CTL_EL0.ENABLE = 0 returns an UNKNOWN value, and it is not restored
    // either (A4) — the virtual timer is Phase 1 scope. The field stays in
    // `GuestContext` for Phase 1 but is unused here.
    ctx.cntkctl_el1 = mrs!("cntkctl_el1");
}

/// Saves the current vCPU's vGIC virtual CPU interface state into `ctx`.
///
/// The `ICH_VMCR_EL2`, `ICH_AP*R*_EL2` and `ICH_LR*_EL2` registers describe
/// the currently scheduled vCPU's virtual CPU interface; they are not banked by
/// hardware across vCPU switches. When two vCPUs share one pCPU (static TDM),
/// the outgoing vCPU's list/active-priority state must be saved and the
/// incoming vCPU's state restored, otherwise a pending/active virtual
/// interrupt leaks across vCPUs. Call after any maintenance handler has cleared
/// completed list registers and immediately before switching away.
///
/// # Safety
/// Must be called at EL2 while the outgoing vCPU is current. Callers must pair
/// it with [`restore_vgic_state`] for the incoming vCPU.
pub unsafe fn save_vgic_state(ctx: &mut GuestContext) {
    ctx.vgic_vmcr = mrs!("ich_vmcr_el2");
    // ICH_AP*R*_EL2 are not accessible on all GICv3 implementations at EL2
    // (QEMU's virt GICv3 traps them), so per-vCPU active-priority state is
    // left to the hardware/guest path until batch 6's full vGIC split.
    ctx.vgic_lr0 = mrs!("ich_lr0_el2");
    ctx.vgic_lr1 = mrs!("ich_lr1_el2");
    ctx.vgic_lr2 = mrs!("ich_lr2_el2");
    ctx.vgic_lr3 = mrs!("ich_lr3_el2");
}

/// Restores a vCPU's vGIC virtual CPU interface state from `ctx`.
///
/// # Safety
/// Must be called at EL2 immediately before ERET into the vCPU described by
/// `ctx`, with that vCPU's stage-2/context already selected.
pub unsafe fn restore_vgic_state(ctx: &GuestContext) {
    msr!("ich_vmcr_el2", ctx.vgic_vmcr);
    msr!("ich_lr0_el2", ctx.vgic_lr0);
    msr!("ich_lr1_el2", ctx.vgic_lr1);
    msr!("ich_lr2_el2", ctx.vgic_lr2);
    msr!("ich_lr3_el2", ctx.vgic_lr3);
}

/// Restores a guest's non-GPR system-register state (without the GPRs or
/// `eret`).
///
/// Call [`restore_and_eret`] after writing ELR_EL2/SPSR_EL2 to complete the GPR
/// restore and `eret`.
///
/// # Safety
/// Only called when about to enter the guest; must be followed by
/// [`restore_and_eret`].
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn restore_sysregs(ctx: &GuestContext) {
    msr!("sp_el0", ctx.sp_el0);
    msr!("sp_el1", ctx.sp_el1);
    msr!("elr_el1", ctx.elr_el1);
    msr!("spsr_el1", ctx.spsr_el1);
    msr!("esr_el1", ctx.esr_el1);
    msr!("far_el1", ctx.far_el1);
    msr!("sctlr_el1", ctx.sctlr_el1);
    msr!("tcr_el1", ctx.tcr_el1);
    msr!("ttbr0_el1", ctx.ttbr0_el1);
    msr!("ttbr1_el1", ctx.ttbr1_el1);
    msr!("mair_el1", ctx.mair_el1);
    msr!("vbar_el1", ctx.vbar_el1);
    msr!("cpacr_el1", ctx.cpacr_el1);
    msr!("mdscr_el1", ctx.mdscr_el1);
    msr!("tpidr_el0", ctx.tpidr_el0);
    msr!("tpidr_el1", ctx.tpidr_el1);
    msr!("tpidrro_el0", ctx.tpidrro_el0);
    // CNTV: write CVAL first, then CTL. Never write TVAL on restore: writing
    // TVAL recomputes CVAL (= CNTVCT + TVAL), overwriting the CVAL just set,
    // and reading TVAL with ENABLE = 0 is UNKNOWN (A4).
    msr!("cntv_cval_el0", ctx.cntv_cval_el0);
    msr!("cntv_ctl_el0", ctx.cntv_ctl_el0);
    msr!("cntkctl_el1", ctx.cntkctl_el1);
    // Guest PC / PSTATE are restored through EL2's ELR_EL2 / SPSR_EL2.
    msr!("elr_el2", ctx.pc);
    msr!("spsr_el2", ctx.pstate);
}

core::arch::global_asm!(
    r#"
    // Restores the GPRs (x0..x30) then `eret`s. Entry x0 = GuestContext pointer.
    // x30 is used as the ctx base (x0 is about to be overwritten); x30 is
    // restored last.
    .section .text, "ax"
    .global restore_and_eret
    .type restore_and_eret, %function
restore_and_eret:
    mov  x30, x0
    ldp  x0, x1, [x30, #0]
    ldp  x2, x3, [x30, #16]
    ldp  x4, x5, [x30, #32]
    ldp  x6, x7, [x30, #48]
    ldp  x8, x9, [x30, #64]
    ldp  x10, x11, [x30, #80]
    ldp  x12, x13, [x30, #96]
    ldp  x14, x15, [x30, #112]
    ldp  x16, x17, [x30, #128]
    ldp  x18, x19, [x30, #144]
    ldp  x20, x21, [x30, #160]
    ldp  x22, x23, [x30, #176]
    ldp  x24, x25, [x30, #192]
    ldp  x26, x27, [x30, #208]
    ldp  x28, x29, [x30, #224]
    ldr  x30, [x30, #240]
    eret
    .size restore_and_eret, . - restore_and_eret
    "#
);

extern "C" {
    /// Restores the GPRs then `eret`s into the guest (does not return).
    ///
    /// # Safety
    /// Precondition: ELR_EL2/SPSR_EL2 are already set to the guest's PC/PSTATE
    /// (done by [`restore_sysregs`]). After the call, control permanently leaves
    /// EL2.
    ///
    /// # Examples
    ///
    /// No runnable example (AArch64 assembly, host-incompatible); exercised by
    /// `make test-run` under QEMU.
    pub fn restore_and_eret(ctx: *const GuestContext) -> !;
}
