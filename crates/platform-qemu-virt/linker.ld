/*
 * Linker script for the `murus` hypervisor image (QEMU virt, aarch64).
 *
 * The image is linked at 0x40080000 (inside the 2 GiB RAM starting at
 * 0x40000000) and runs entirely in the lower 2 GiB so that no EL2-specific
 * high-address mappings are required in Phase 0. The stack grows down from
 * __stack_top = 0x40180000 (1 MiB above the image base).
 */

ENTRY(_start)

SECTIONS
{
    . = 0x40080000;

    /* Boot trampoline: EL2 entry, BSS zeroing, then kernel_main. */
    .text.boot : {
        KEEP(*(.text.boot))
    }

    /* EL2 exception vector table: VBAR_EL2 requires 2 KiB (0x800) alignment. */
    .vectors : ALIGN(0x800) {
        KEEP(*(.vectors))
    }

    .text : {
        *(.text .text.*)
    }

    .rodata : ALIGN(8) {
        *(.rodata .rodata.*)
    }

    .data : ALIGN(8) {
        *(.data .data.*)
    }

    .bss (NOLOAD) : ALIGN(8) {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        __bss_end = .;
    }

    __stack_top = 0x40180000;
}
