// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! EL2 exception vector table and trap entry (the `unsafe` core).
//!
//! The vector table lives in the `.vectors` section (placed by the linker
//! script), with each entry 128 B (0x80) aligned. Only the two needed entries
//! have real handlers — `0x400` (sync from lower EL, AArch64 → `hvc`) and
//! `0x480` (IRQ from lower EL → CNTHP timer) — and the rest route to controlled
//! "unexpected" handlers rather than silently branching to themselves (B2).

// Trap-entry helper documentation: there is deliberately no global
// current-context pointer in SMP builds. Each core keeps its current
// GuestContext pointer in TPIDR_EL2 (set by the core on every context
// switch), which keeps traps from different CPUs from stomping each other.
// The trap-entry assembly resets SP_EL2 to the core's own stack top
// (__stack_top - MPIDR_EL1.Aff0 * __hv_stack_size).
core::arch::global_asm!(
    r#"
    .macro ventry label
        .balign 0x80
        b \label
    .endm

    .macro save_guest_gprs
        // Borrow [sp,#-16]! to stash the guest x30, then reuse x30 as the ctx
        // base pointer.
        str  x30, [sp, #-16]!
        mrs  x30, tpidr_el2
        stp  x0, x1, [x30, #0]
        stp  x2, x3, [x30, #16]
        stp  x4, x5, [x30, #32]
        stp  x6, x7, [x30, #48]
        stp  x8, x9, [x30, #64]
        stp  x10, x11, [x30, #80]
        stp  x12, x13, [x30, #96]
        stp  x14, x15, [x30, #112]
        stp  x16, x17, [x30, #128]
        stp  x18, x19, [x30, #144]
        stp  x20, x21, [x30, #160]
        stp  x22, x23, [x30, #176]
        stp  x24, x25, [x30, #192]
        stp  x26, x27, [x30, #208]
        stp  x28, x29, [x30, #224]
        ldr  x1, [sp], #16
        str  x1, [x30, #240]
        // Reset this core's EL2 stack top so Rust call frames do not accumulate
        // on every trap. Core N's stack top is __stack_top - N*__hv_stack_size.
        mrs  x1, mpidr_el1
        and  x1, x1, #0xff
        ldr  x2, =__stack_top
        ldr  x3, =__hv_stack_size
        mul  x1, x1, x3
        sub  x1, x2, x1
        mov  sp, x1
        mov  x0, x30
    .endm

    .section .vectors, "ax"
    .balign 0x800
    .global el2_vector_table
    .type el2_vector_table, %object
el2_vector_table:
    // 0x000-0x380: exceptions taken at EL2 (SP0 then SPx). Unexpected -> halt.
    ventry el2_unexpected   // sync, EL2 (SP0)
    ventry el2_unexpected   // IRQ, EL2 (SP0)
    ventry el2_unexpected   // FIQ, EL2 (SP0)
    ventry el2_unexpected   // SError, EL2 (SP0)
    ventry el2_unexpected   // sync, EL2 (SPx)
    ventry el2_unexpected   // IRQ, EL2 (SPx)
    ventry el2_unexpected   // FIQ, EL2 (SPx)
    ventry el2_unexpected   // SError, EL2 (SPx)
    // 0x400-0x580: exceptions taken from lower EL (AArch64).
    ventry sync_lower_el    // sync, lower EL AArch64 (hvc)
    ventry irq_lower_el     // IRQ, lower EL AArch64 (CNTHP)
    ventry lower_fiq        // FIQ, lower EL AArch64 (INV-9 containment)
    ventry lower_serror     // SError, lower EL AArch64 (INV-9 containment)
    // 0x600-0x780: exceptions taken from lower EL (AArch32). Never taken in
    // Phase 0 (HCR_EL2.RW = 1 keeps the guest in AArch64).
    ventry el2_unexpected   // sync, lower EL AArch32
    ventry el2_unexpected   // IRQ, lower EL AArch32
    ventry el2_unexpected   // FIQ, lower EL AArch32
    ventry el2_unexpected   // SError, lower EL AArch32
    .size el2_vector_table, . - el2_vector_table

    .section .text, "ax"
    .global sync_lower_el
    .type sync_lower_el, %function
sync_lower_el:
    save_guest_gprs
    bl   hv_sync_handler
    b    .

    .global irq_lower_el
    .type irq_lower_el, %function
irq_lower_el:
    save_guest_gprs
    bl   hv_irq_handler
    b    .

    // Lower-EL FIQ/SError: save guest GPRs then call the Rust asynchronous
    // fault handler with the fault kind (x1: 1 = FIQ, 2 = SError). EL2
    // contains the fault to the current VM instead of resetting the platform
    // (ADR-017 INV-9); EL2-internal/nested unexpected exceptions still take
    // the el2_unexpected fatal path (INV-6).
    .global lower_fiq
    .type lower_fiq, %function
lower_fiq:
    save_guest_gprs
    mov  x1, #1
    bl   hv_async_handler
    b    .

    .global lower_serror
    .type lower_serror, %function
lower_serror:
    save_guest_gprs
    mov  x1, #2
    bl   hv_async_handler
    b    .

    // EL2-level unexpected: no guest GPRs to save (the GPRs are the
    // hypervisor's own); call the Rust handler, which halts in a low-power loop.
    .global el2_unexpected
    .type el2_unexpected, %function
el2_unexpected:
    bl   el2_unexpected_handler
    b    .
    "#
);

/// Installs the EL2 vector table (writes VBAR_EL2).
///
/// # Safety
/// Must be called once at EL2 before enabling interrupts.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn install() {
    unsafe {
        core::arch::asm!(
            "adrp x0, el2_vector_table",
            // `adrp` only gives the page base; the `.vectors` section is
            // ALIGN(0x800), which lands at a non-zero offset within a page, so
            // the low 12 bits must be added — otherwise VBAR_EL2 points at the
            // page start rather than the first vector entry.
            "add x0, x0, :lo12:el2_vector_table",
            "msr vbar_el2, x0",
            "isb",
            out("x0") _,
        );
    }
}
