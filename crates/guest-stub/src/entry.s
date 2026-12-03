/* SPDX-FileCopyrightText: 2026 Murus contributors */
/* SPDX-License-Identifier: Apache-2.0 */
/*
 * Position-independent EL1 bare-metal guest stub entry point.
 *
 * Registers on entry (set by the hypervisor):
 *   x0 = address of the partition counter (partition base + 0x1000)
 *
 * The stub logs its presence via `hvc #1` (LOG), then increments the counter
 * in a tight loop until the EL2 physical timer preempts it.
 *
 * This lives in a separate assembly file (rather than `global_asm!`) so that
 * `main.rs` can carry `#![forbid(unsafe_code)]` (F4): `global_asm!` triggers the
 * `unsafe_code` lint, while a `.s` file assembled by `build.rs` does not.
 */

    .text
    .global _start
    .type _start, %function
_start:
    mov     x19, x0            /* stash the counter address */
    mov     x0, x19            /* LOG argument = counter address */
    hvc     #1                 /* LOG hypercall (prints, then returns) */

    /*
     * `guest_loop` is exported so tools/inject-stage2-fault.sh can place its
     * hardware breakpoint by symbol instead of a hard-coded address (N-22).
     */
    .global guest_loop
    .type guest_loop, %function
guest_loop:
1:
    ldr     x20, [x19]         /* read the counter */
    add     x20, x20, #1       /* increment it */
    str     x20, [x19]         /* write it back */
    b       1b                 /* loop forever; the EL2 timer preempts us */
    .size guest_loop, . - guest_loop
    .size _start, . - _start
