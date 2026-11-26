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
/// can panic here) simply halts the guest.
#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}
