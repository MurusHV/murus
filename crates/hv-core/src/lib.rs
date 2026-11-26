//! `murus-hv-core` —— Murus Type-1 Hypervisor 的架构层核心。
//!
//! 本 crate 负责 **aarch64 架构层面**但 **板级无关** 的逻辑：EL2 启动入口、stage-2
//! 页表构建、VM 抽象、EL1 guest 上下文、时间片调度、共享内存 IPC 布局，以及供平台
//! 实现的 [`Platform`] trait。
//!
//! # crate 边界（ADR-002）
//!
//! 本 crate **不包含任何 MMIO 地址与平台寄存器细节**：串口、GIC、定时器、RAM 布局
//! 等板级信息都由 `murus-platform-qemu-virt` 通过 [`Platform`] trait 注入。
//!
//! # 目标与测试
//!
//! * 交叉编译目标为 `aarch64-unknown-none`（`no_std`、无 alloc）。
//! * 在主机（x86_64）上 `cargo test` 时，本 crate 使用 `std`，以便对 stage-2 构建器
//!   等纯函数做单元测试（见 [`stage2`]）。
//! * 架构相关模块（[`arch`]）与启动编排（[`boot`]）仅在 `target_arch = "aarch64"`
//!   时编译，因为它们包含 `global_asm!` 与 EL2 系统寄存器访问。

#![cfg_attr(not(any(test, doctest)), no_std)]
#![deny(unsafe_op_in_unsafe_fn)]
#![deny(missing_docs)]
#![cfg_attr(ferrocene, deny(warnings))]
#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]
#![allow(clippy::missing_safety_doc)] // unsafe 职责见各模块文档；deny(missing_docs) 已覆盖公开项

pub mod ipc;
pub mod partition;
pub mod platform;
pub mod scheduler;
pub mod stage2;
pub mod vm;

#[cfg(target_arch = "aarch64")]
pub mod arch;

#[cfg(target_arch = "aarch64")]
pub mod boot;

pub use partition::Partition;
pub use platform::{MemoryLayout, Platform};
pub use vm::{GuestContext, Vm, VmId};
