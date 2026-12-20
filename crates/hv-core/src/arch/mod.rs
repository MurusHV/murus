// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Architecture-specific (aarch64) core code.
//!
//! This whole module is gated by `#[cfg(target_arch = "aarch64")]` in `lib.rs`
//! and only compiles on the aarch64 target (`global_asm!` / system-register
//! access cannot compile on an x86 host). All `unsafe` is confined here
//! (ADR-005).

pub mod boot;
pub mod context;
pub mod fp;
pub mod mem;
pub mod sysregs;
pub mod vectors;
