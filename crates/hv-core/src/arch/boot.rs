//! 启动入口：`_start`（global_asm）+ `kernel_main`（unsafe 圈禁区）。

// 通过 extern 链接符号注入平台实现（由 platform crate 定义）：
// - `murus_early_abort`: 非 EL2 启动时的错误打印与停机
// - `murus_platform_run`: 平台初始化 + 进入 `hv_core::boot::run`
extern "C" {
    // `murus_early_abort` 仅被 `_start` 汇编引用，Rust 的 dead_code 分析看不到，
    // 故显式放行（平台 crate 提供实现）。
    #[allow(dead_code)]
    fn murus_early_abort(el: u64) -> !;
    fn murus_platform_run() -> !;
}

core::arch::global_asm!(
    r#"
    .section .text.boot, "ax"
    .global _start
    .type _start, %function
_start:
    // 自检当前异常级别（CurrentEL[3:2] == 2 即 EL2），非 EL2 打印错误停机
    mrs  x0, CurrentEL
    lsr  x1, x0, #2
    cmp  x1, #2
    b.ne not_el2

    // EL2：使用 SP_EL2 作为栈
    msr  spsel, #1
    ldr  x0, =__stack_top
    mov  sp, x0

    // 清零 BSS
    ldr  x0, =__bss_start
    ldr  x1, =__bss_end
1:
    cmp  x0, x1
    b.ge 2f
    str  xzr, [x0], #8
    b    1b
2:
    bl   kernel_main
    b    .

not_el2:
    mov  x0, x1
    bl   murus_early_abort
    b    .
    .size _start, . - _start
    "#
);

/// EL2 入口：平台相关工作交给平台 crate 的 `murus_platform_run`。
///
/// 由 `_start` 汇编调用，不返回。
#[no_mangle]
pub extern "C" fn kernel_main() -> ! {
    unsafe { murus_platform_run() }
}
