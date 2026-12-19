/* SPDX-FileCopyrightText: 2026 Murus contributors */
/* SPDX-License-Identifier: Apache-2.0 */
/*
 * Position-independent EL1 bare-metal guest stub entry point.
 *
 * Registers on entry (set by the hypervisor):
 *   x0 = guest descriptor IPA.  The M1 descriptor layout is:
 *        0x00 magic           u64
 *        0x08 vm_index        u64
 *        0x10 counter_addr    u64 (guest IPA of the partition counter)
 *        0x18 ipc_addr        u64
 *        0x20 uart_base       u64 (guest virtual PL011 base for this VM)
 *        0x28 stack_addr      u64
 *
 * The stub prints a line through its virtual PL011 (each store traps to EL2
 * and is routed to the VM-tagged shared backend), then increments the counter
 * at `counter_addr` in a tight loop until the EL2 physical timer preempts it.
 *
 * `x19` is intentionally kept as the counter address at `guest_loop`:
 * tools/inject-stage2-fault.sh corrupts it there to exercise the EL2 data-abort
 * path.
 *
 * This lives in a separate assembly file (rather than `global_asm!`) so that
 * `main.rs` can carry `#![forbid(unsafe_code)]` (F4): `global_asm!` triggers the
 * `unsafe_code` lint, while a `.s` file assembled by `build.rs` does not.
 */

    .text
    .global _start
    .type _start, %function
_start:
    ldr     x19, [x0, #0x10]   /* counter address (kept in x19 for inject) */
    ldr     x24, [x0, #0x20]   /* this VM's virtual PL011 base */

    adr     x25, stub_message
1:
    ldrb    w26, [x25], #1
    cbz     w26, 2f
    str     w26, [x24]         /* PL011 DR write -> trapped and routed by EL2 */
    b       1b
2:
    /*
     * `guest_loop` is exported so tools/inject-stage2-fault.sh can place its
     * hardware breakpoint by symbol instead of a hard-coded address (N-22).
     */
    .global guest_loop
    .type guest_loop, %function
guest_loop:
3:
    ldr     x20, [x19]         /* read the counter */
    add     x20, x20, #1       /* increment it */
    str     x20, [x19]         /* write it back */
    b       3b                 /* loop forever; the EL2 timer preempts us */
    .size guest_loop, . - guest_loop
    .size _start, . - _start

    .section .rodata
stub_message:
    .asciz  "guest\n"
