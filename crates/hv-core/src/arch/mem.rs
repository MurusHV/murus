//! 标量 `memcpy`/`memset`/`memmove`/`memcmp` 覆盖实现（aarch64）。
//!
//! `compiler_builtins` 自带的 `mem*` 系列用 NEON 向量化实现；Hypervisor 在 EL2
//! 运行且必须不触碰 FP/SIMD 寄存器（否则会破坏 guest 的浮点上下文），因此这里用
//! **纯标量**汇编覆盖这四个符号。链接时本 crate 对象中的强符号先于
//! `compiler_builtins` 的 rlib 成员被解析，从而整体替换掉向量化版本。
//!
//! 逐字节实现足够 Phase 0 使用：这些调用只发生在启动期（stage-2 表清零、guest
//! 上下文清零、guest stub 复制），总量约数 KB。

use core::arch::global_asm;

global_asm!(
    r#"
    .section .text
    .globl memset
memset:
    // memset(dst: x0, c: w1, n: x2) -> x0
    mov     x3, x0
    cbz     x2, 1f
2:
    strb    w1, [x3], #1
    subs    x2, x2, #1
    b.ne    2b
1:
    ret

    .globl memcpy
memcpy:
    // memcpy(dst: x0, src: x1, n: x2) -> x0
    mov     x3, x0
    cbz     x2, 1f
2:
    ldrb    w4, [x1], #1
    strb    w4, [x3], #1
    subs    x2, x2, #1
    b.ne    2b
1:
    ret

    .globl memmove
memmove:
    // memmove(dst: x0, src: x1, n: x2) -> x0
    mov     x3, x0
    cbz     x2, 3f
    cmp     x0, x1
    b.hi    2f
    // 前向拷贝（dst <= src，无重叠风险）
1:
    ldrb    w4, [x1], #1
    strb    w4, [x3], #1
    subs    x2, x2, #1
    b.ne    1b
    ret
    // 后向拷贝（dst > src，避免重叠覆盖）
2:
    add     x1, x1, x2
    add     x3, x3, x2
4:
    ldrb    w4, [x1, #-1]!
    strb    w4, [x3, #-1]!
    subs    x2, x2, #1
    b.ne    4b
3:
    ret

    .globl memcmp
memcmp:
    // memcmp(a: x0, b: x1, n: x2) -> w0
    cbz     x2, 3f
1:
    ldrb    w3, [x0], #1
    ldrb    w4, [x1], #1
    cmp     w3, w4
    b.ne    2f
    subs    x2, x2, #1
    b.ne    1b
3:
    mov     w0, #0
    ret
2:
    sub     w0, w3, w4
    ret
"#
);
