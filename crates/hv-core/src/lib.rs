// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! `murus-hv-core` — the architecture-level core of the Murus Type-1 hypervisor.
//!
//! This crate owns the **aarch64 architecture-level** but **board-agnostic**
//! logic: EL2 boot entry, stage-2 page-table building, VM abstraction, EL1 guest
//! context, time-slice scheduling, shared-memory IPC layout, and the
//! [`Platform`] trait for platform implementations.
//!
//! # Crate boundary (ADR-002)
//!
//! This crate contains **no MMIO addresses or platform register details**: the
//! UART, GIC, timer and RAM layout are injected by `murus-platform-qemu-virt`
//! through the [`Platform`] trait.
//!
//! # Targets and tests
//!
//! * The cross-compilation target is `aarch64-unknown-none` (`no_std`, no alloc).
//! * On the host (x86_64), `cargo test` builds this crate with `std` so pure
//!   functions like the stage-2 builder can be unit-tested (see [`stage2`]).
//! * The architecture module ([`arch`]) and boot orchestration ([`boot`]) are
//!   compiled only on `target_arch = "aarch64"` because they contain
//!   `global_asm!` and EL2 system-register access.

#![cfg_attr(not(any(test, doctest)), no_std)]
#![deny(unsafe_op_in_unsafe_fn)]
// `missing_docs` is enforced workspace-wide via `[workspace.lints.rust]`.
#![cfg_attr(ferrocene, deny(warnings))]
#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]

pub mod config;
pub mod image;
pub mod ipc;
pub mod lifecycle;
pub mod partition;
pub mod platform;
pub mod scheduler;
pub mod smmu;
pub mod stage2;
#[cfg(any(target_arch = "aarch64", test))]
pub(crate) mod vgic;
#[cfg(any(target_arch = "aarch64", test))]
pub(crate) mod vgic_mmio;
pub mod vm;

#[cfg(target_arch = "aarch64")]
pub mod arch;

#[cfg(target_arch = "aarch64")]
pub mod boot;

#[cfg(target_arch = "aarch64")]
pub(crate) mod virtio;

pub use lifecycle::{
    CommandDecision, PlatformCommand, VmLifecycleState, VmStateEvent, VmStateReason,
};
pub use partition::Partition;
pub use platform::{El2Irq, Platform};
pub use vm::{GuestContext, Vm, VmId};
