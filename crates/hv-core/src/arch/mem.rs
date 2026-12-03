// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Scalar `memcpy`/`memset`/`memmove`/`memcmp` override implementations (aarch64).
//!
//! `compiler_builtins` implements the `mem*` family with NEON-vectorized code.
//! The hypervisor runs at EL2 and must never touch FP/SIMD registers (doing so
//! would corrupt the guest's floating-point context), so this module overrides
//! the four symbols with **pure scalar** assembly. At link time the strong
//! symbols in this crate's objects resolve before the `compiler_builtins` rlib
//! members, replacing the vectorized versions entirely.
//!
//! Byte-by-byte is sufficient for Phase 0: these calls only happen at boot
//! (stage-2 table zeroing, guest context zeroing, guest stub copy), a few KiB in
//! total.

use core::arch::global_asm;

global_asm!(
    r#"
    .section .text
    .globl memset
    .type memset, %function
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
    .size memset, . - memset

    .globl memcpy
    .type memcpy, %function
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
    .size memcpy, . - memcpy

    .globl memmove
    .type memmove, %function
memmove:
    // memmove(dst: x0, src: x1, n: x2) -> x0
    mov     x3, x0
    cbz     x2, 3f
    cmp     x0, x1
    b.hi    2f
    // Forward copy (dst <= src, no overlap risk).
1:
    ldrb    w4, [x1], #1
    strb    w4, [x3], #1
    subs    x2, x2, #1
    b.ne    1b
    ret
    // Backward copy (dst > src, avoid overwriting before reading).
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
    .size memmove, . - memmove

    .globl memcmp
    .type memcmp, %function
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
    .size memcmp, . - memcmp
"#
);
