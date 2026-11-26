//! VM 抽象：guest 上下文（[`GuestContext`]）、VM 标识（[`VmId`]）与 [`Vm`] 结构。

use crate::partition::Partition;

/// VM 标识。
///
/// Phase 0 支持两个 VM。`VmId` 同时用于：
/// * 调度器轮转顺序；
/// * VMID（VTTBR_EL2 中的 16-bit VMID）：VM0 → 1，VM1 → 2（VMID 0 保留）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum VmId {
    /// 第一个 VM（VMID = 1）。
    Vm0,
    /// 第二个 VM（VMID = 2）。
    Vm1,
}

impl VmId {
    /// 返回该 VM 在 VTTBR_EL2 中使用的 VMID（0 保留，故从 1 开始）。
    pub const fn vmid(self) -> u16 {
        match self {
            VmId::Vm0 => 1,
            VmId::Vm1 => 2,
        }
    }

    /// 返回轮转调度中的下一个 VM。
    pub const fn next(self) -> VmId {
        match self {
            VmId::Vm0 => VmId::Vm1,
            VmId::Vm1 => VmId::Vm0,
        }
    }

    /// 调试用编号（0 或 1）。
    pub const fn index(self) -> usize {
        match self {
            VmId::Vm0 => 0,
            VmId::Vm1 => 1,
        }
    }
}

/// EL1 guest 的完整架构上下文。
///
/// 保存/恢复的寄存器清单见 `doc/prompt-phase0.md` §"上下文切换"。字段顺序与
/// [`crate::arch`] 中的 `save`/`restore` 汇编严格对应：`x`（x0..x30）为连续的前
/// 31 个 u64，其余字段按名读写。
///
/// 说明：
/// * `pc` / `pstate` 对应「guest 被 trap 时的 PC/PSTATE」，即 EL2 的 ELR_EL2/SPSR_EL2
///   （在 ERET 进入 guest 时写入 ELR_EL2/SPSR_EL2）。
/// * `elr_el1` / `spsr_el1` 是 guest 自身的 EL1 异常返回状态，与上面的 `pc`/`pstate`
///   不可混用（ADR-005 特别提醒不要把 Hypervisor 与 guest 的 EL1 状态混淆）。
/// * OSLAR_EL1（写专用调试寄存器）与 ICC_*/ICH_*（vGIC，Phase 1）不在此上下文内。
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct GuestContext {
    /// 通用寄存器 x0..x30（共 31 个）。
    pub x: [u64; 31],
    /// guest PC（trap 时的 ELR_EL2，进入 guest 时写回 ELR_EL2）。
    pub pc: u64,
    /// guest PSTATE（trap 时的 SPSR_EL2）。
    pub pstate: u64,
    /// 栈指针 SP_EL0。
    pub sp_el0: u64,
    /// 栈指针 SP_EL1。
    pub sp_el1: u64,
    /// guest 异常返回地址 ELR_EL1。
    pub elr_el1: u64,
    /// guest 保存的 PSTATE（SPSR_EL1）。
    pub spsr_el1: u64,
    /// 系统控制寄存器 SCTLR_EL1。
    pub sctlr_el1: u64,
    /// 翻译控制寄存器 TCR_EL1。
    pub tcr_el1: u64,
    /// 翻译表基址 TTBR0_EL1。
    pub ttbr0_el1: u64,
    /// 翻译表基址 TTBR1_EL1。
    pub ttbr1_el1: u64,
    /// 内存属性 MAIR_EL1。
    pub mair_el1: u64,
    /// 向量表基址 VBAR_EL1。
    pub vbar_el1: u64,
    /// 架构特性访问 CPACR_EL1。
    pub cpacr_el1: u64,
    /// 调试监视 MDSCR_EL1。
    pub mdscr_el1: u64,
    /// 软件线程 ID TPIDR_EL0。
    pub tpidr_el0: u64,
    /// 软件线程 ID TPIDR_EL1。
    pub tpidr_el1: u64,
    /// 只读软件线程 ID TPIDRRO_EL0。
    pub tpidrro_el0: u64,
    /// 虚拟定时器控制 CNTV_CTL_EL0。
    pub cntv_ctl_el0: u64,
    /// 虚拟定时器比较值 CNTV_CVAL_EL0。
    pub cntv_cval_el0: u64,
    /// 虚拟定时器计数值 CNTV_TVAL_EL0。
    pub cntv_tval_el0: u64,
    /// 计数器访问控制 CNTKCTL_EL1。
    pub cntkctl_el1: u64,
}

/// guest 首次进入 EL1 时的 PSTATE 初值。
///
/// 位域：M[3:0] = 0b0101（EL1h，AArch64），F/A/D 屏蔽（bit6/8/9 = 1），
/// I（IRQ）= 0 未屏蔽 —— 让 CNTHP 物理 IRQ 能在 guest 运行期间 trap 到 EL2 做时间片抢占。
pub const GUEST_ENTRY_PSTATE: u64 = 0x345;

impl GuestContext {
    /// 构造一个 guest 的「首次进入」上下文。
    ///
    /// * `entry_pc` — guest 代码入口地址（分区基址 + 代码偏移）。
    /// * `counter_addr` — 计数器地址，作为 guest 的 x0 传入。
    /// * `sp_el1` — guest 的 EL1 栈指针。
    ///
    /// 除上述值外，其余 EL1 系统寄存器按复位值（MMU 关闭，SCTLR_EL1.M = 0）置零。
    pub fn new_entry(entry_pc: u64, counter_addr: u64, sp_el1: u64) -> Self {
        let mut ctx = GuestContext {
            x: [0; 31],
            pc: entry_pc,
            pstate: GUEST_ENTRY_PSTATE,
            sp_el0: 0,
            sp_el1,
            elr_el1: 0,
            spsr_el1: 0,
            sctlr_el1: 0, // MMU 关闭
            tcr_el1: 0,
            ttbr0_el1: 0,
            ttbr1_el1: 0,
            mair_el1: 0,
            vbar_el1: 0,
            cpacr_el1: 0,
            mdscr_el1: 0,
            tpidr_el0: 0,
            tpidr_el1: 0,
            tpidrro_el0: 0,
            cntv_ctl_el0: 0,
            cntv_cval_el0: 0,
            cntv_tval_el0: 0,
            cntkctl_el1: 0,
        };
        ctx.x[0] = counter_addr;
        ctx
    }
}

/// 一个 VM 的运行时状态。
pub struct Vm {
    /// VM 标识。
    pub id: VmId,
    /// 内存分区描述（guest 代码 + 计数器 + IPC 区都落在其中）。
    pub partition: Partition,
    /// guest 上下文。
    pub context: GuestContext,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vmid_is_never_zero() {
        assert_eq!(VmId::Vm0.vmid(), 1);
        assert_eq!(VmId::Vm1.vmid(), 2);
    }

    #[test]
    fn round_robin_alternates() {
        assert_eq!(VmId::Vm0.next(), VmId::Vm1);
        assert_eq!(VmId::Vm1.next(), VmId::Vm0);
    }

    #[test]
    fn entry_context_sets_x0_pc_and_el1h() {
        let ctx = GuestContext::new_entry(0x50000000, 0x50001000, 0x50008000);
        assert_eq!(ctx.x[0], 0x50001000);
        assert_eq!(ctx.pc, 0x50000000);
        assert_eq!(ctx.sp_el1, 0x50008000);
        // EL1h (M=0b0101)、IRQ 未屏蔽（bit7=0）
        assert_eq!(ctx.pstate & 0xF, 0b0101);
        assert_eq!((ctx.pstate >> 7) & 1, 0);
    }
}
