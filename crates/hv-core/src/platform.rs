//! 平台抽象（[`Platform`] trait）与内存布局描述（[`MemoryLayout`]）。
//!
//! hv-core 不依赖任何具体板级细节；平台 crate（`murus-platform-qemu-virt`）实现
//! [`Platform`]，把串口、GIC、定时器、内存布局注入核心。本阶段 trait 刻意保持粗糙，
//! Phase 1 再定稿。

/// 平台内存布局（板级常量）。
///
/// 由平台 crate 提供，供核心在构建 stage-2、加载 guest 时使用。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryLayout {
    /// RAM 起始物理地址（QEMU virt：`0x40000000`）。
    pub ram_base: u64,
    /// RAM 大小（QEMU virt：`0x80000000` = 2GB）。
    pub ram_size: u64,
    /// VM0 分区基址。
    pub vm0_base: u64,
    /// VM0 分区大小。
    pub vm0_size: u64,
    /// VM1 分区基址。
    pub vm1_base: u64,
    /// VM1 分区大小。
    pub vm1_size: u64,
}

/// 平台抽象：hv-core 通过它访问板级资源。
///
/// 本 trait 的方法都是「平台负责做，核心负责何时做」的接口；具体寄存器/MMIO 细节
/// 全部封装在平台实现内部（ADR-002 的 crate 边界）。
pub trait Platform {
    /// 打印一个字符串到平台控制台（轮询，不依赖中断）。
    fn puts(&self, s: &str);

    /// 打印单个字节到平台控制台。
    fn putc(&self, b: u8);

    /// 返回平台内存布局。
    fn memory_layout(&self) -> &'static MemoryLayout;

    /// 返回 guest 桩（guest-stub 扁平二进制）字节，由核心在启动时复制到各 VM 分区。
    fn guest_stub(&self) -> &'static [u8];

    /// 初始化物理侧中断子系统（GICv3 仅 CPU0）+ EL2 物理定时器（CNTHP，1ms）。
    ///
    /// 必须在 EL2 系统寄存器配置完成后调用。
    fn init_interrupts(&self);

    /// 处理一次 EL2 物理定时器中断（CNTHP）：确认 GIC 中断、重载定时器。
    ///
    /// 由核心的 IRQ trap 处理路径调用。
    fn on_el2_timer_irq(&self);

    /// 确定性退出：通过 semihosting SYS_EXIT 结束 QEMU（CI 用）。
    fn exit(&self, status: u64) -> !;
}
