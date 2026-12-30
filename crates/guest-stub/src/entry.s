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
 *        0x18 ipc_addr        u64 (first endpoint address, legacy)
 *        0x20 uart_base       u64 (guest virtual PL011 base for this VM)
 *        0x28 stack_addr      u64
 *        0x30 ipc_channel     u64 (first endpoint: channel | role<<32)
 *        0x38 ipc_irq         u64 (first endpoint's virtual INTID)
 *        0x100 endpoint_count u64 (number of static IPC endpoints)
 *        0x108 endpoint_table: endpoint_count entries of
 *               { ring_base u64, channel_and_role u64, irq u64 }
 *        role 1 = sender, role 2 = receiver; channel is the low 32 bits.
 *
 * The stub sends on every sender endpoint (formatting payload
 * "m<vm>-c<channel>"), waits for each receiver ACK while keeping IRQs
 * unmasked, and handles every receiver endpoint by matching the acknowledged
 * INTID against the table. The HVC #4 doorbell and vGIC injection stay in EL2;
 * the stub never parses EL2 state.
 *
 * The stub prints "guest" through its virtual PL011, probes PSCI VERSION over
 * both HVC and trapped SMC, arms the virtual timer when it has no IPC endpoints
 * and waits for the injected virtual timer interrupt. The EL2 hypervisor turns
 * the timer expiry into a virtual Group 1 IRQ through ICH_LR; the EL1 IRQ
 * handler prints "vtimer".
 *
 * `x19` is intentionally kept as the counter address at `guest_loop`:
 * tools/test-stage2-fault.py corrupts it there to exercise the EL2 data-abort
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
    /* Role marker: this image is the bare-metal primacy stub. */
    adr     x25, primacy_message
    bl      stub_print
    /* IPC stubs do not arm the guest timer, so their IPC output is not
       interleaved with vtimer messages. EL2 preemption still schedules them. */
    ldr     x1, [x21, #0x100]
    cbnz    x1, ipc_timer_done
    /* Arm the virtual timer for roughly 2 ms (QEMU counter is 62.5 MHz). */
    mov     x1, #0x20000
    msr     cntv_tval_el0, x1
    mov     x1, #1
    msr     cntv_ctl_el0, x1
    isb
ipc_timer_done:

    /* Enable IRQs before sending: waiting for a receiver ACK must let this
       VM's own receiver endpoints make progress. */
    msr     daifclr, #2

    /* Walk the endpoint table and send on every sender endpoint. */
    add     x29, x21, #0x108     /* endpoint table base */
    ldr     x28, [x21, #0x100]   /* remaining endpoints */
    mov     x27, x29             /* current endpoint */
    cbz     x28, ipc_send_done
ipc_send_loop:
    ldr     x23, [x27, #8]       /* channel | role<<32 */
    lsr     x10, x23, #32
    cmp     x10, #1
    b.ne    ipc_send_next
    ldr     x22, [x27, #0]       /* ring base */

    str     wzr, [x22, #0]       /* read index */
    str     wzr, [x22, #4]       /* write index */
    add     x9, x22, #8
    mov     w10, #'m'
    strb    w10, [x9, #0]
    ldr     w10, [x21, #8]       /* vm_index */
    add     w10, w10, #'0'
    strb    w10, [x9, #1]
    mov     w10, #'-'
    strb    w10, [x9, #2]
    mov     w10, #'c'
    strb    w10, [x9, #3]
    and     w10, w23, #0xff      /* channel index */
    add     w10, w10, #'0'
    strb    w10, [x9, #4]
    strb    wzr, [x9, #5]        /* NUL terminator */
    mov     w10, #6              /* 5 characters + NUL */
    str     w10, [x22, #4]
    dmb     ish

ipc_send_doorbell:
    mov     w0, w23              /* static channel capability */
    hvc     #4
    cmp     x0, #0
    b.eq    ipc_send_wait
    cmn     x0, #2               /* IPC_ERR_NOT_READY == -2 */
    b.eq    ipc_send_retry
    b       ipc_error
ipc_send_retry:
    mov     x20, #0x10000
ipc_send_delay:
    subs    x20, x20, #1
    b.ne    ipc_send_delay
    b       ipc_send_doorbell

ipc_send_wait:
    /* Wait for the receiver to advance the read index (the ACK). */
    dmb     ish
    ldr     w11, [x22, #0]
    cmp     w11, #6
    b.lo    ipc_send_wait
    adr     x25, ipc_sent_message
    bl      stub_print
    and     w26, w23, #0xff
    add     w26, w26, #'0'
    str     w26, [x24]
    mov     w26, #10
    str     w26, [x24]

ipc_send_next:
    add     x27, x27, #24
    subs    x28, x28, #1
    b.ne    ipc_send_loop
    b       ipc_send_done
ipc_error:
    adr     x25, ipc_error_message
    bl      stub_print
    adr     x25, ipc_fail_message
    bl      stub_print
ipc_send_done:
    adr     x25, stub_message
    bl      stub_print
    /* Heartbeat setup runs before the exported `guest_loop`, so the first
       instruction at that symbol is still the load from x19. The stage-2
       fault injector resumes from that symbol after deleting its breakpoint;
       keeping the load first preserves its x19 injection exactly as before
       the heartbeat was added. */
    sub     sp, sp, #48        /* line buffer: prefix + digits + "s\n\0" */
    mrs     x22, cntfrq_el0
    add     x22, x22, x22, lsl #2   /* 5 second period in counter ticks */
    mrs     x23, cntvct_el0
    add     x23, x23, x22           /* next heartbeat deadline */
    mov     x28, #0                 /* uptime seconds */
    b       guest_loop

/* Prints the NUL-terminated string at x25 to the PL011 at x24. */
stub_print:
    msr     daifset, #2          /* keep this line atomic against EL1 IRQs */
    ldrb    w26, [x25], #1
    cbz     w26, stub_print_done
    str     w26, [x24]
    b       stub_print
stub_print_done:
    msr     daifclr, #2
    ret

    /*
     * `guest_loop` is exported so tools/test-stage2-fault.py can place its
     * breakpoint by symbol instead of a hard-coded address (N-22).
     */
    .global guest_loop
    .type guest_loop, %function
guest_loop:
    /* Periodic UART heartbeat. Only registers saved by el1_irq are used, so
       the virtual timer interrupt can be delivered between any two
       instructions. x19 stays the injected guest counter address, and the
       load below is deliberately the first instruction at this symbol. */
4:
    ldr     x20, [x19]         /* read the counter */
    add     x20, x20, #1       /* increment it */
    str     x20, [x19]         /* write it back */
    mrs     x27, cntvct_el0
    cmp     x27, x23
    b.lo    4b                 /* keep counting until the deadline */
    add     x28, x28, #5       /* uptime advances by the 5s period */

    /* Copy "stub alive uptime=" into the buffer at sp (x27 end pointer). */
    mov     x27, sp
    adr     x29, heartbeat_prefix
5:
    ldrb    w25, [x29], #1
    cbz     w25, 6f
    strb    w25, [x27], #1
    b       5b
6:
    /* Format the decimal uptime backwards, then append "s\n\0". */
    add     x29, sp, #47
    strb    wzr, [x29]
    sub     x29, x29, #1
    mov     w25, #10
    strb    w25, [x29]
    sub     x29, x29, #1
    mov     w25, #'s'
    strb    w25, [x29]
    sub     x29, x29, #1
    mov     x25, x28
7:
    mov     x26, #10
    udiv    x0, x25, x26
    msub    x1, x0, x26, x25
    add     x1, x1, #'0'
    strb    w1, [x29]
    sub     x29, x29, #1
    mov     x25, x0
    cbnz    x25, 7b
    add     x29, x29, #1
8:
    ldrb    w0, [x29], #1
    cbz     w0, 9f
    strb    w0, [x27], #1
    b       8b
9:
    /* One stub_print call keeps the complete heartbeat line atomic. */
    mov     x25, sp
    bl      stub_print
    mrs     x27, cntvct_el0
    add     x23, x27, x22      /* next deadline from the current counter */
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
    sub     sp, sp, #160
    stp     x0, x1, [sp, #0]
    stp     x2, x3, [sp, #16]
    stp     x4, x5, [sp, #32]
    stp     x8, x9, [sp, #48]
    stp     x19, x20, [sp, #64]
    stp     x21, x22, [sp, #80]
    stp     x23, x24, [sp, #96]
    stp     x25, x26, [sp, #112]
    stp     x27, x28, [sp, #128]
    stp     x29, x30, [sp, #144]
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
    b       el1_irq_done
ipc_irq_check:
    add     x27, x21, #0x108     /* endpoint table base */
    ldr     x29, [x21, #0x100]   /* endpoint count */
    cbz     x29, el1_irq_done
    mov     x28, x27             /* current endpoint */
ipc_irq_loop:
    ldr     x9, [x28, #16]       /* endpoint IRQ */
    cmp     x9, x8
    b.ne    ipc_irq_next
    ldr     x9, [x28, #8]
    lsr     x10, x9, #32
    cmp     x10, #2              /* receiver endpoint */
    b.ne    ipc_irq_next
    b       ipc_irq_match
ipc_irq_next:
    add     x28, x28, #24
    subs    x29, x29, #1
    b.ne    ipc_irq_loop
    b       el1_irq_done
ipc_irq_match:
    msr     icc_eoir1_el1, x8
    ldr     x22, [x28, #0]       /* ring base */
    dmb     ish
    ldr     w0, [x22, #0]        /* read index */
    ldr     w1, [x22, #4]        /* write index */
    cmp     w0, w1
    b.eq    el1_irq_done
    str     w1, [x22, #0]        /* consume the message (ACK) */
    adr     x25, ipc_recv_message
    bl      stub_print
    ldr     x9, [x28, #8]
    and     w10, w9, #0xff
    add     w26, w10, #'0'
    str     w26, [x24]
    mov     w26, #32
    str     w26, [x24]
    add     x2, x22, #8
ipc_recv_payload:
    ldrb    w3, [x2], #1
    cbz     w3, ipc_recv_done
    str     w3, [x24]
    b       ipc_recv_payload
ipc_recv_done:
    mov     w3, #10
    str     w3, [x24]
el1_irq_done:
    ldp     x29, x30, [sp, #144]
    ldp     x27, x28, [sp, #128]
    ldp     x25, x26, [sp, #112]
    ldp     x23, x24, [sp, #96]
    ldp     x21, x22, [sp, #80]
    ldp     x19, x20, [sp, #64]
    ldp     x8, x9, [sp, #48]
    ldp     x4, x5, [sp, #32]
    ldp     x2, x3, [sp, #16]
    ldp     x0, x1, [sp, #0]
    add     sp, sp, #160
    eret
    .size el1_irq, . - el1_irq

    .section .rodata
stub_message:
    .asciz  "guest\n"
psci_message:
    .asciz  "psci\n"
primacy_message:
    .asciz  "primacy\n"
smc_message:
    .asciz  "smc\n"
vtimer_message:
    .asciz  "vtimer\n"
heartbeat_prefix:
    .asciz  "stub alive uptime="
ipc_sent_message:
    .asciz  "ipc sent c"
ipc_recv_message:
    .asciz  "ipc recv c"
ipc_error_message:
    .asciz  "ipc error\n"
ipc_fail_message:
    .asciz  "ipc FAIL\n"
