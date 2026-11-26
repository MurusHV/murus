ENTRY(_start)

SECTIONS
{
    /* QEMU virt: RAM 从 0x4000_0000 开始，内核加载到 0x4008_0000 */
    . = 0x40080000;
    __kernel_start = .;

    .text : {
        KEEP(*(.text.boot))
        *(.text .text.*)
    }

    .rodata : {
        *(.rodata .rodata.*)
    }

    .data : {
        *(.data .data.*)
    }

    .bss (NOLOAD) : {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        __bss_end = .;
    }

    . = ALIGN(16);
    __kernel_end = .;

    /* 栈放在内核镜像上方 1MB 处，向下增长 */
    __stack_top = 0x40180000;
}
