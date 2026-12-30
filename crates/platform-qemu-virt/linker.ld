/* SPDX-FileCopyrightText: 2026 Murus contributors */
/* SPDX-License-Identifier: Apache-2.0 */
/*
 * Linker script for the `murus` hypervisor image (QEMU virt, aarch64).
 *
 * The image is linked at 0x40080000 (inside the 2 GiB RAM starting at
 * 0x40000000) and runs entirely in the lower 2 GiB, so no EL2-specific
 * high-address mappings are required. Guest images live in the static
 * staging region (starting at 0x44000000) rather than in the ELF, so the
 * EL2 stacks reserve the top of the image window below the guest RAM
 * windows (0x4F000000..0x50000000).
 */

ENTRY(_start)

PHDRS
{
    text PT_LOAD FLAGS(5);   /* R-X */
    data PT_LOAD FLAGS(6);   /* RW- */
    stage2 PT_LOAD FLAGS(6); /* fixed-address SMMU stage-2 pool */
}

SECTIONS
{
    . = 0x40080000;

    /* Boot trampoline: EL2 entry, BSS zeroing, then kernel_main. */
    .text.boot : {
        KEEP(*(.text.boot))
    } :text

    /* EL2 exception vector table: VBAR_EL2 requires 2 KiB (0x800) alignment. */
    .vectors : ALIGN(0x800) {
        KEEP(*(.vectors))
    } :text

    .text : {
        *(.text .text.*)
    } :text

    .rodata : ALIGN(8) {
        *(.rodata .rodata.*)
    } :text

    .data : ALIGN(8) {
        *(.data .data.*)
    } :data

    .bss (NOLOAD) : ALIGN(8) {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        . = ALIGN(8);
        __bss_end = .;
    } :data

    /* Per-core EL2 stacks grow down from __stack_top. Core N's stack top is
     * __stack_top - N * __hv_stack_size (MPIDR_EL1.Aff0 selects the core).
     * Guest images are staged after the hypervisor ELF window
     * (0x40080000..0x44000000), so the stacks reserve the 1 MiB immediately
     * below the guest RAM base (1 GiB guest windows start at 0x50000000). */
    __stack_top = 0x4F000000;
    __hv_stack_size = 0x10000;
    __stack_base = __stack_top - 4 * __hv_stack_size;

    /* The boot code clears BSS with 8-byte stores, so both ends must be
     * 8-byte aligned; the image must also stay below the per-core stack
     * region. */
    ASSERT(ALIGN(__bss_end, 8) == __bss_end, "BSS end must be 8-byte aligned")
    ASSERT(. <= __stack_base, "image overlaps the per-core stack region")
    ASSERT(__bss_end <= 0x44000000, "image overlaps the staging region")

    /* The SMMU stream table is built at host build time, so its stage-2
     * STEs need a fixed page-table root. Reserve the 64 KiB pool here; the
     * service VM's locked stage-2 builder fills it before the SMMU is enabled.
     * It must not be part of BSS (the early BSS zeroing must not overwrite it
     * after the table has been built), and it is outside the per-core stacks. */
    .stage2_locked 0x4F100000 (NOLOAD) : ALIGN(4096) {
        __smmu_locked_stage2 = .;
        KEEP(*(.stage2_locked))
        . = ALIGN(4096);
    } :stage2
    ASSERT(__smmu_locked_stage2 == 0x4F100000, "SMMU locked stage-2 root moved")
}
