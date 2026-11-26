//! EL2 异常向量表与 trap 入口（unsafe 圈禁区）。
//!
//! 向量表置于 `.vectors` 段（由链接脚本放置），每项 128B（0x80）对齐。仅实现
//! 需要的两项：`0x400`（sync lower EL，AArch64 → hvc）与 `0x480`（IRQ lower EL →
//! CNTHP 定时器），其余 `b .` 停机。

use crate::vm::GuestContext;

/// 当前运行 VM 的上下文指针（trap 入口汇编读、核心更新）。
///
/// trap 入口汇编用 `adrp/ldr` 取此符号的值；`boot` 在切换时更新它。
#[no_mangle]
pub static mut CURRENT_CONTEXT: *mut GuestContext = core::ptr::null_mut();

core::arch::global_asm!(
    r#"
    .macro ventry label
        .balign 0x80
        b \label
    .endm

    .macro save_guest_gprs
        // 先借 [sp,#-16]! 暂存 guest x30，再把 x30 复用为 ctx 基址
        str  x30, [sp, #-16]!
        adrp x30, CURRENT_CONTEXT
        ldr  x30, [x30, :lo12:CURRENT_CONTEXT]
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
        // 重置 EL2 栈顶，防止 Rust 调用帧在每次 trap 时累积
        ldr  x1, =__stack_top
        mov  sp, x1
        mov  x0, x30
    .endm

    .section .vectors, "ax"
    .balign 0x800
    .global el2_vector_table
    .type el2_vector_table, %object
el2_vector_table:
    ventry .
    ventry .
    ventry .
    ventry .
    ventry .
    ventry .
    ventry .
    ventry .
    ventry sync_lower_el
    ventry irq_lower_el
    ventry .
    ventry .
    ventry .
    ventry .
    ventry .
    ventry .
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
    "#
);

/// 安装 EL2 向量表（写 VBAR_EL2）。
///
/// # Safety
/// 必须在 EL2 执行、启用中断前调用一次。
pub unsafe fn install() {
    unsafe {
        core::arch::asm!(
            "adrp x0, el2_vector_table",
            // `adrp` 只给页基址；`.vectors` 段 ALIGN(0x800) 落在页内非零偏移，
            // 必须补上低 12 位，否则 VBAR_EL2 指向页首而非向量表首项。
            "add x0, x0, :lo12:el2_vector_table",
            "msr vbar_el2, x0",
            "isb",
            out("x0") _,
        );
    }
}
