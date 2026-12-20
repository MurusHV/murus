// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Position-independent EL1 SMMUv3 programming shim for the service VM (M4).
//!
//! The shim is the *only* EL1 code that runs in the service VM before Linux:
//! it runs single-threaded with IRQs masked, uses no heap and no scheduler,
//! copies the build-time stream table into place, programs the SMMUv3 static
//! configuration, signals completion through `HVC #2`, and then attempts one
//! post-lock write to the SMMU MMIO window. That write must fault because EL2
//! revoked the mapping; the fault handler in `boot.rs` verifies the SMMU state
//! is unchanged and switches to the service VM Linux entry.
//!
//! All of the shim's logic is in [`src/entry.s`], the single unsafe boundary,
//! so this crate can keep `#![forbid(unsafe_code)]` (F4, ADR-003): there is no
//! Rust `unsafe` here at all, and `cargo-geiger` reports zero sites.

#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![cfg_attr(ferrocene, deny(warnings))]
#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]

use core::panic::PanicInfo;

/// Unreachable: the assembly path never calls back into Rust and contains no
/// panicking operations. Halt with a branch-to-self because `wfi` needs
/// `unsafe` and this crate forbids it.
#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    #[allow(clippy::empty_loop)]
    loop {}
}
