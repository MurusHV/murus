//! Guest 上下文的保存/恢复（unsafe 圈禁区）。
//!
//! GPR（x0..x30）由 trap 入口汇编（[`crate::arch::vectors`]）直接以 `stp`/`ldp`
//! 读写 [`GuestContext::x`]（连续前 31 个 u64，offset 0）。其余系统寄存器在此处
//! 按名以 `mrs`/`msr` 读写。最后用 [`restore_and_eret`] 恢复 GPR 并 `eret`。

use crate::vm::GuestContext;
use super::sysregs::{mrs, msr};

/// 保存当前 guest 的非 GPR 系统寄存器状态到 `ctx`。
///
/// 前置条件：`ctx.x` 已由 trap 入口汇编填充（x0..x30）。此处保存 `pc`（ELR_EL2）、
/// `pstate`（SPSR_EL2）与其余 EL1 系统寄存器。ELR_EL2/SPSR_EL2 不会被任何 Rust
/// 代码改写，因此可在进入 Rust 后再读。
///
/// # Safety
/// 仅在 EL2 trap 处理路径中、trap 入口汇编保存完 GPR 之后调用。
pub unsafe fn save_sysregs(ctx: &mut GuestContext) {
    ctx.pc = mrs!("elr_el2");
    ctx.pstate = mrs!("spsr_el2");
    ctx.sp_el0 = mrs!("sp_el0");
    ctx.sp_el1 = mrs!("sp_el1");
    ctx.elr_el1 = mrs!("elr_el1");
    ctx.spsr_el1 = mrs!("spsr_el1");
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
    ctx.cntv_tval_el0 = mrs!("cntv_tval_el0");
    ctx.cntkctl_el1 = mrs!("cntkctl_el1");
}

/// 恢复一个 guest 的非 GPR 系统寄存器状态（不含 GPR 与 `eret`）。
///
/// 写完 ELR_EL2/SPSR_EL2 后调用 [`restore_and_eret`] 完成 GPR 恢复与 `eret`。
///
/// # Safety
/// 仅在准备进入 guest 时调用，随后必须调用 [`restore_and_eret`]。
pub unsafe fn restore_sysregs(ctx: &GuestContext) {
    msr!("sp_el0", ctx.sp_el0);
    msr!("sp_el1", ctx.sp_el1);
    msr!("elr_el1", ctx.elr_el1);
    msr!("spsr_el1", ctx.spsr_el1);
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
    msr!("cntv_ctl_el0", ctx.cntv_ctl_el0);
    msr!("cntv_cval_el0", ctx.cntv_cval_el0);
    msr!("cntv_tval_el0", ctx.cntv_tval_el0);
    msr!("cntkctl_el1", ctx.cntkctl_el1);
    // guest PC / PSTATE 经 EL2 的 ELR_EL2 / SPSR_EL2 恢复
    msr!("elr_el2", ctx.pc);
    msr!("spsr_el2", ctx.pstate);
}

core::arch::global_asm!(
    r#"
    // 恢复 GPR（x0..x30）后 eret。入口 x0 = GuestContext 指针。
    // 用 x30 作为 ctx 基址（x0 即将被覆盖），x30 最后才恢复。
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
    /// 恢复 GPR 后 `eret` 进入 guest（不返回）。
    ///
    /// # Safety
    /// 前置：ELR_EL2/SPSR_EL2 已设为 guest 的 PC/PSTATE（由
    /// [`restore_sysregs`] 完成）。调用后控制流永久离开 EL2。
    pub fn restore_and_eret(ctx: *const GuestContext) -> !;
}
