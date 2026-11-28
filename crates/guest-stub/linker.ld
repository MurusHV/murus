/* SPDX-FileCopyrightText: 2026 Murus contributors */
/* SPDX-License-Identifier: Apache-2.0 */
/*
 * Linker script for `murus-guest-stub`.
 *
 * The stub is linked at address 0x0 and must be fully position-independent:
 * the hypervisor flattens it with `objcopy -O binary` and copies the raw bytes
 * into each VM partition (whose base address is not known at link time). Every
 * reference in the stub is PC-relative or register-relative.
 */

ENTRY(_start)

SECTIONS
{
    . = 0x0;

    .text : {
        *(.text .text.*)
    }

    .rodata : {
        *(.rodata .rodata.*)
    }

    .data : {
        *(.data .data.*)
    }

    .bss (NOLOAD) : {
        *(.bss .bss.*)
        *(COMMON)
    }
}
