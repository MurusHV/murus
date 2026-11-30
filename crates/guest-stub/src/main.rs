// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Position-independent EL1 bare-metal guest stub.
//!
//! The stub is compiled to a raw blob and copied into each VM partition by the
//! hypervisor. It is the simplest possible guest for the Phase 0 dual-VM
//! milestone: it logs its presence, then spins incrementing a counter at the
//! address handed to it in `x0` until the EL2 physical timer preempts it.
//!
//! Registers on entry (set by the hypervisor):
//!   * `x0` — address of the partition counter (partition base + 0x1000)
//!
//! Hypercalls used:
//!   * `hvc #1` — `LOG`: print the value in `x0`, then return to the guest.
//!
//! # Unsafe boundary
//!
//! This crate is `#![forbid(unsafe_code)]` (F4): it contains **no Rust
//! `unsafe` at all**. The stub's only unsafety is the `_start` entry point in
//! [`src/entry.s`], which `build.rs` assembles with the host C compiler and
//! links as `entry.o`. `cargo-geiger` therefore reports this crate as
//! `forbids_unsafe = true` with zero instrumented sites — exactly the F4
//! hard gate that the assembly is the boundary, not the Rust.

#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![cfg_attr(ferrocene, deny(warnings))]
#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]

use core::panic::PanicInfo;

/// The stub has no panic-recovery path: no Rust code in this crate can panic,
/// so this handler is unreachable. Under `#![forbid(unsafe_code)]` the `wfi`
/// halt (which requires `unsafe { asm!(...) }`) is unavailable, so the handler
/// halts with a plain branch-to-self loop instead.
#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    // Intentional halt: `loop {}` compiles to a branch-to-self. `empty_loop`
    // is allowed because there is no safe `wfi` under `forbid(unsafe_code)`.
    #[allow(clippy::empty_loop)]
    loop {}
}
