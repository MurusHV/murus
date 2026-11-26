//! EL2 系统寄存器访问与常量（unsafe 圈禁区）。
//!
//! 只包含架构级（aarch64）寄存器，**不含任何 MMIO 地址或板级常量**（板级在
//! platform crate）。寄存器值与依据见 `NOTES.md` §"EL2 寄存器配置"。

/// 读一个 64 位系统寄存器（`mrs`）。
///
/// 该宏把 `asm!` 圈在内部的 `unsafe {}` 中（`unsafe_op_in_unsafe_fn` 下必须显式），
/// 使用者的「不安全」来自**调用时机**（必须在 EL2、且语义正确），而非 mrs 本身。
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

/// 写一个 64 位系统寄存器（`msr`）。
///
/// 同 [`mrs!`]：`asm!` 圈在内部 `unsafe {}` 中，使用者的「不安全」来自调用时机。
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
/// VM = 1：为 EL1&0 开启 stage-2 翻译。
const HCR_EL2_VM: u64 = 1 << 0;
/// FMO = 1：物理 FIQ 路由到 EL2。
const HCR_EL2_FMO: u64 = 1 << 3;
/// IMO = 1：物理 IRQ 路由到 EL2（CNTHP 定时器中断在 EL2 处理）。
const HCR_EL2_IMO: u64 = 1 << 4;
/// AMO = 1：物理 SError 路由到 EL2。
const HCR_EL2_AMO: u64 = 1 << 5;
/// RW = 1：EL1 执行于 AArch64。
const HCR_EL2_RW: u64 = 1 << 31;

/// HCR_EL2 初值：`0x8000_0039`（TGE=0、E2H=0，Type-1 Hypervisor 典型配置）。
pub const HCR_EL2_INIT: u64 = HCR_EL2_VM | HCR_EL2_FMO | HCR_EL2_IMO | HCR_EL2_AMO | HCR_EL2_RW;

// ---- VTCR_EL2 ---------------------------------------------------------------
/// T0SZ = 32（IPA 大小 32 位，覆盖 4GB）。
const VTCR_EL2_T0SZ: u64 = 32;
/// SL0 = 0b01（从 Level-1 开始，2 级 walk：Level-1 表 → Level-2 block）。
///
/// 注意：4KB 颗粒下 SL0 编码为 `0b00`=Level 2、`0b01`=Level 1、`0b10`=Level 0（无效）、
/// `0b11`=Level 3（见 ARM ARM VTCR_EL2.SL0）。必须从 Level-1 开始：32 位 IPA 下 Level-2
/// 索引是 `IPA[29:21]`，只覆盖低 1GB，而分区位于 `0x50000000`/`0x60000000`（`IPA[30]=1`），
/// 需要 Level-1 表先定位 1GB 区域。
const VTCR_EL2_SL0: u64 = 0b01 << 6;
/// IRGN0 = WB（stage-2 walk 内部缓存属性）。
const VTCR_EL2_IRGN0: u64 = 0b01 << 8;
/// ORGN0 = WB（stage-2 walk 外部缓存属性）。
const VTCR_EL2_ORGN0: u64 = 0b01 << 10;
/// SH0 = Inner Shareable（stage-2 walk 共享性）。
const VTCR_EL2_SH0: u64 = 0b11 << 12;
/// TG0 = 0b00（4KB 颗粒）。
const VTCR_EL2_TG0: u64 = 0b00 << 14;
/// PS = 0b000（物理地址 32 位，2GB RAM 足够）。
const VTCR_EL2_PS: u64 = 0b000 << 16;

/// VTCR_EL2 初值：`0x3560`（HA=0、HD=0：AF 由软件固定置 1）。
pub const VTCR_EL2_INIT: u64 =
    VTCR_EL2_T0SZ | VTCR_EL2_SL0 | VTCR_EL2_IRGN0 | VTCR_EL2_ORGN0 | VTCR_EL2_SH0 | VTCR_EL2_TG0 | VTCR_EL2_PS;

// ---- MAIR_EL2 ---------------------------------------------------------------
/// attr0 = Normal memory, Inner/Outer Write-Back non-transient = `0xFF`。
const MAIR_ATTR_NORMAL_WB: u64 = 0xFF;
/// attr1 = Device-nGnRnE = `0x00`。
const MAIR_ATTR_DEVICE_NGNRN: u64 = 0x00;

/// MAIR_EL2 初值：`0x0000_00FF`（attr0=Normal WB，attr1=Device-nGnRnE）。
pub const MAIR_EL2_INIT: u64 = MAIR_ATTR_NORMAL_WB | (MAIR_ATTR_DEVICE_NGNRN << 8);

/// 配置 EL2 系统寄存器：SPSel=1（EL2 用 SP_EL2）、HCR_EL2、VTCR_EL2、MAIR_EL2。
///
/// # Safety
/// 必须在 EL2 执行、且在进入任何 guest 之前调用一次。
pub unsafe fn configure_el2() {
    unsafe {
        core::arch::asm!(
            "msr spsel, #1",
            "msr hcr_el2, {hcr}",
            "msr vtcr_el2, {vtcr}",
            "msr mair_el2, {mair}",
            "isb",
            hcr = in(reg) HCR_EL2_INIT,
            vtcr = in(reg) VTCR_EL2_INIT,
            mair = in(reg) MAIR_EL2_INIT,
        );
    }
}

/// 切换 stage-2 页表：写 VTTBR_EL2（VMID + 表基址）并失效相关 TLB。
///
/// 切换顺序：写 VTTBR → `isb` → `tlbi vmalls12e1is` → `dsb ish` → `isb`。
///
/// # Safety
/// `table` 必须指向一张 4KB 对齐、由 [`crate::stage2::Stage2Builder`] 构建的
/// Level-1 根表；`vmid` 非零（0 保留）。
pub unsafe fn set_vttbr(vmid: u16, table: u64) {
    let vttbr = ((vmid as u64) << 48) | (table & 0x0000_FFFF_FFFF_FFFE);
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

/// 读 ESR_EL2（异常综合征寄存器）。
///
/// # Safety
/// 仅在 EL2 异常处理路径中调用。
pub unsafe fn read_esr() -> u64 {
    mrs!("esr_el2")
}

/// 读 ELR_EL2（trap 返回地址 = guest PC）。
///
/// # Safety
/// 仅在 EL2 异常处理路径中调用。
pub unsafe fn read_elr_el2() -> u64 {
    mrs!("elr_el2")
}

/// 读 FAR_EL2（故障虚拟地址）。
///
/// # Safety
/// 仅在 EL2 异常处理路径中调用。
pub unsafe fn read_far_el2() -> u64 {
    mrs!("far_el2")
}

/// 读 HPFAR_EL2（stage-2 故障的 IPA，仅当 stage-2 触发异常时有意义）。
///
/// # Safety
/// 仅在 EL2 异常处理路径中调用。
pub unsafe fn read_hpfar_el2() -> u64 {
    mrs!("hpfar_el2")
}
