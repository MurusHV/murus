// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Position-independent EL1 bare-metal guest stub.
//!
//! The stub is compiled to a raw blob and copied into each VM partition by the
//! hypervisor. It is the simplest possible guest for the Phase 1 M1 milestone:
//! it reads its guest descriptor, logs a line through its virtual PL011, then
//! spins incrementing a counter until the EL2 physical timer preempts it.
//!
//! Registers on entry (set by the hypervisor):
//!   * `x0` — guest IPA of the descriptor (magic at 0x00, vm_index at 0x08,
//!     counter address at 0x10, IPC address at 0x18, virtual UART base at 0x20,
//!     guest stack at 0x28)
//!
//! The only output path is the virtual PL011: each store to `uart_base` raises
//! a stage-2 data abort that EL2 emulates and routes to the shared tagged log.
//! No hypercalls are used.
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
