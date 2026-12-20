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
 *        0x30 ipc_channel     u64 (low 32: channel index, high 32: 1=send, 2=recv)
 *        0x38 ipc_irq         u64 (virtual INTID for the receiver)
 *
 * If ipc_channel is nonzero the stub initializes the shared IPC ring (for the
 * sender), rings the doorbell with HVC #4, and/or handles its virtual IPC IRQ
 * and prints the received payload. This keeps the protocol test entirely in
 * the bare-metal guest while the hypervisor owns validation and injection.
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
    ldr     x22, [x21, #0x18]    /* IPC channel base */
    ldr     x27, [x21, #0x30]    /* IPC channel word (channel | role<<32) */
    ldr     x23, [x21, #0x38]    /* IPC IRQ */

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
    /* IPC-role test stubs do not arm the guest timer, so their IPC output is
       not interleaved with vtimer messages. EL2 preemption still schedules
       them. */
    lsr     x1, x27, #32
    cbnz    x1, ipc_timer_done
    /* Arm the virtual timer for roughly 2 ms (QEMU counter is 62.5 MHz). */
    mov     x1, #0x20000
    msr     cntv_tval_el0, x1
    mov     x1, #1
    msr     cntv_ctl_el0, x1
    isb
ipc_timer_done:

    /* Optional IPC sender: initialize the ring, write "ping", ring HVC #4. */
    lsr     x1, x27, #32
    cbz     x1, ipc_done
    cmp     x1, #1
    b.ne    ipc_done
    str     wzr, [x22, #0]       /* read index */
    str     wzr, [x22, #4]       /* write index */
    mov     w1, #0x6970          /* "pi" */
    strh    w1, [x22, #8]
    mov     w1, #0x676e          /* "ng" */
    strh    w1, [x22, #10]
    strb    wzr, [x22, #12]      /* NUL terminator */
    mov     w1, #5
    str     w1, [x22, #4]
    dmb     ish
    mov     w0, w27              /* static channel capability */
    hvc     #4
    cbnz    x0, ipc_error
    adr     x25, ipc_sent_message
    bl      stub_print
    b       ipc_done
ipc_error:
    adr     x25, ipc_error_message
    bl      stub_print
ipc_done:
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
    b.ne    ipc_irq_check
    /* Deactivate and disarm before printing: stub_print traps to EL2 per
       character and a host timer preemption during it could otherwise inject
       a duplicate virtual timer interrupt. */
    msr     icc_eoir1_el1, x8
    msr     cntv_ctl_el0, xzr
    isb
    adr     x25, vtimer_message
    bl      stub_print
    b       5f
ipc_irq_check:
    lsr     x9, x27, #32
    cmp     x9, #2
    b.ne    5f
    cmp     x8, x23
    b.ne    5f
    msr     icc_eoir1_el1, x8
    dmb     ish
    ldr     w0, [x22, #0]        /* read index */
    ldr     w1, [x22, #4]        /* write index */
    cmp     w0, w1
    b.eq    5f
    str     w1, [x22, #0]        /* consume the message */
    adr     x25, ipc_recv_message
    bl      stub_print
    add     x2, x22, #8
    add     x2, x2, x0
6:
    ldrb    w3, [x2], #1
    cbz     w3, 7f
    str     w3, [x24]
    b       6b
7:
    mov     w3, #10
    str     w3, [x24]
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
ipc_sent_message:
    .asciz  "ipc sent\n"
ipc_recv_message:
    .asciz  "ipc recv "
ipc_error_message:
    .asciz  "ipc error\n"
