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
//! This crate's real unsafety lives in [`core::arch::global_asm!`] (the `_start`
//! entry point), which `cargo-geiger` does not instrument — so a geiger report
//! of "0 unsafe functions" here does not mean "no unsafe code", it means "the
//! unsafe code is in assembly". The only `unsafe` *Rust* is the `wfi` halt in
//! the panic handler below.

#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
#![cfg_attr(ferrocene, deny(warnings))]
#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]

use core::panic::PanicInfo;

core::arch::global_asm!(
    r#"
    .section .text, "ax"
    .global _start
    .type _start, %function
_start:
    // x0 = counter address (injected by the hypervisor).
    mov     x19, x0            // stash the counter address
    mov     x0, x19            // LOG argument = counter address
    hvc     #1                 // LOG hypercall (prints, then returns)
1:
    ldr     x20, [x19]         // read the counter
    add     x20, x20, #1       // increment it
    str     x20, [x19]         // write it back
    b       1b                 // loop forever; the EL2 timer preempts us
    .size _start, . - _start
    "#
);

/// The stub has no panic-recovery path: any panic (there is no Rust code that
/// can panic here) halts the guest in a low-power loop (B4).
#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {
        // `wfi` halts until the next interrupt instead of busy-spinning.
        // SAFETY: `wfi` is always safe to execute at EL1; it has no memory
        // clobbers beyond the architectural wait state.
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack, preserves_flags));
        }
    }
}
