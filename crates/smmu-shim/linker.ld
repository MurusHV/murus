/* SPDX-FileCopyrightText: 2026 Murus contributors */
/* SPDX-License-Identifier: Apache-2.0 */
/*
 * Linker script for `murus-smmu-shim`.
 *
 * Linked at address 0x0 and must be fully position-independent: the
 * hypervisor flattens it with `objcopy -O binary` and copies the raw bytes
 * into the service VM partition. Every reference is PC-relative or
 * register-relative.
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
