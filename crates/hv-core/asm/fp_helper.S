// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
// EL1 FP/SIMD context helper, entered by EL2 without executing FP itself.
// x0 = outgoing state IPA, x1 = scratch (restored state) IPA.
    .section .text
    .p2align 12
    .global fp_helper_page
fp_helper_page:
fp_helper_save_restore:
    stp q0,  q1,  [x0], #32
    stp q2,  q3,  [x0], #32
    stp q4,  q5,  [x0], #32
    stp q6,  q7,  [x0], #32
    stp q8,  q9,  [x0], #32
    stp q10, q11, [x0], #32
    stp q12, q13, [x0], #32
    stp q14, q15, [x0], #32
    stp q16, q17, [x0], #32
    stp q18, q19, [x0], #32
    stp q20, q21, [x0], #32
    stp q22, q23, [x0], #32
    stp q24, q25, [x0], #32
    stp q26, q27, [x0], #32
    stp q28, q29, [x0], #32
    stp q30, q31, [x0], #32
    mrs x2, fpcr
    str x2, [x0], #8
    mrs x2, fpsr
    str x2, [x0]
    b    fp_helper_restore_common
    .org 0x200
fp_helper_restore:
fp_helper_restore_common:
    ldp q0,  q1,  [x1], #32
    ldp q2,  q3,  [x1], #32
    ldp q4,  q5,  [x1], #32
    ldp q6,  q7,  [x1], #32
    ldp q8,  q9,  [x1], #32
    ldp q10, q11, [x1], #32
    ldp q12, q13, [x1], #32
    ldp q14, q15, [x1], #32
    ldp q16, q17, [x1], #32
    ldp q18, q19, [x1], #32
    ldp q20, q21, [x1], #32
    ldp q22, q23, [x1], #32
    ldp q24, q25, [x1], #32
    ldp q26, q27, [x1], #32
    ldp q28, q29, [x1], #32
    ldp q30, q31, [x1], #32
    ldr x2, [x1], #8
    msr fpcr, x2
    ldr x2, [x1]
    msr fpsr, x2
    hvc #5
