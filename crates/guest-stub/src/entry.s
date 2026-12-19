/* SPDX-FileCopyrightText: 2026 Murus contributors */
/* SPDX-License-Identifier: Apache-2.0 */
/*
 * Position-independent EL1 bare-metal guest stub entry point.
 *
 * Registers on entry (set by the hypervisor):
 *   x0 = guest descriptor IPA:
 *        0x00 magic           u64
 *        0x08 vm_index        u64
 *        0x10 counter_addr    u64 (guest IPA of the partition counter)
 *        0x18 ipc_addr        u64
 *        0x20 uart_base       u64 (guest virtual PL011 base for this VM)
 *        0x28 stack_addr      u64
 *
 * The stub prints "guest" through its virtual PL011, probes PSCI VERSION over
 * both HVC and trapped SMC, arms the virtual timer and waits for the injected
 * virtual timer interrupt. The EL2 hypervisor turns the timer expiry into a
 * virtual Group 1 IRQ through ICH_LR; the EL1 IRQ handler prints "vtimer".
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
    mov     x21, x0              /* keep descriptor pointer */
    ldr     x1, [x0, #0x28]      /* guest stack top */
    mov     sp, x1
    ldr     x19, [x0, #0x10]     /* counter address (kept in x19 for inject) */
    ldr     x24, [x0, #0x20]     /* this VM's virtual PL011 base */

    adr     x1, guest_vectors
    msr     vbar_el1, x1
    isb

    /* Virtual GIC CPU interface: allow all priorities, enable Group 1. */
    mov     x1, #0xff
    msr     icc_pmr_el1, x1
    mov     x1, #1
    msr     icc_sre_el1, x1
    msr     icc_igrpen1_el1, x1
    isb

    /* Probe PSCI VERSION over HVC (HVC #0 with a PSCI function ID). */
    mov     x0, #0x84000000
    hvc     #0
    mov     x1, #0x10000
    cmp     x0, x1
    b.ne    1f
    adr     x25, psci_message
    bl      stub_print
1:
    /* Probe PSCI VERSION over SMC (HCR_EL2.TSC traps it to EL2). */
    mov     x0, #0x84000000
    smc     #0
    mov     x1, #0x10000
    cmp     x0, x1
    b.ne    2f
    adr     x25, smc_message
    bl      stub_print
2:
    /* Arm the virtual timer for roughly 2 ms (QEMU counter is 62.5 MHz). */
    mov     x1, #0x20000
    msr     cntv_tval_el0, x1
    mov     x1, #1
    msr     cntv_ctl_el0, x1
    isb

    adr     x25, stub_message
    bl      stub_print

    msr     daifclr, #2          /* unmask IRQ */
    b       guest_loop

/* Prints the NUL-terminated string at x25 to the PL011 at x24. */
stub_print:
    msr     daifset, #2          /* keep this line atomic against EL1 IRQs */
    ldrb    w26, [x25], #1
    cbz     w26, 3f
    str     w26, [x24]
    b       stub_print
3:
    msr     daifclr, #2
    ret

    /*
     * `guest_loop` is exported so tools/inject-stage2-fault.sh can place its
     * breakpoint by symbol instead of a hard-coded address (N-22).
     */
    .global guest_loop
    .type guest_loop, %function
guest_loop:
4:
    ldr     x20, [x19]         /* read the counter */
    add     x20, x20, #1       /* increment it */
    str     x20, [x19]         /* write it back */
    b       4b                 /* loop forever; EL2 preempts us */
    .size guest_loop, . - guest_loop
    .size _start, . - _start

/*
 * EL1 vector table. Only the current-EL with SPx IRQ slot (offset 0x280) is
 * populated; everything else parks.
 */
    .balign 0x800
guest_vectors:
    .balign 0x80
    b       .
    .balign 0x80
    b       .
    .balign 0x80
    b       .
    .balign 0x80
    b       .
    .balign 0x80
    b       .
    .balign 0x80
    b       el1_irq

    /* Only the IRQ vector (offset 0x280) is populated; remaining entries
       are intentionally omitted so the flattened image stays below the
       guest counter at partition offset 0x1000. */

    .type el1_irq, %function
el1_irq:
    sub     sp, sp, #112
    stp     x0, x1, [sp, #0]
    stp     x2, x3, [sp, #16]
    stp     x4, x5, [sp, #32]
    stp     x8, x9, [sp, #48]
    stp     x19, x20, [sp, #64]
    stp     x24, x25, [sp, #80]
    stp     x30, xzr, [sp, #96]   /* x30 + padding: reserve 112 bytes */
    mrs     x8, icc_iar1_el1
    mov     x9, #27
    cmp     x8, x9
    b.ne    5f
    /* Deactivate and disarm before printing: stub_print traps to EL2 per
       character and a host timer preemption during it could otherwise inject
       a duplicate virtual timer interrupt. */
    msr     icc_eoir1_el1, x8
    msr     cntv_ctl_el0, xzr
    isb
    adr     x25, vtimer_message
    bl      stub_print
5:
    ldp     x30, xzr, [sp, #96]
    ldp     x24, x25, [sp, #80]
    ldp     x19, x20, [sp, #64]
    ldp     x8, x9, [sp, #48]
    ldp     x4, x5, [sp, #32]
    ldp     x2, x3, [sp, #16]
    ldp     x0, x1, [sp, #0]
    add     sp, sp, #112
    eret
    .size el1_irq, . - el1_irq

    .section .rodata
stub_message:
    .asciz  "guest\n"
psci_message:
    .asciz  "psci\n"
smc_message:
    .asciz  "smc\n"
vtimer_message:
    .asciz  "vtimer\n"
