//! 架构专用（aarch64）核心代码。
//!
//! 本模块整体由 `lib.rs` 中的 `#[cfg(target_arch = "aarch64")]` 门控，仅在目标
//! aarch64 上编译（global_asm / 系统寄存器访问无法在 x86 主机上编译）。所有
//! `unsafe` 圈禁于此（ADR-005）。

pub mod boot;
pub mod context;
pub mod mem;
pub mod sysregs;
pub mod vectors;
