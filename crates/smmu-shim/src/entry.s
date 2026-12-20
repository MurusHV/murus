/* SPDX-FileCopyrightText: 2026 Murus contributors */
/* SPDX-License-Identifier: Apache-2.0 */
/*
 * EL1 SMMUv3 programming shim entry (M4).
 *
 * The hypervisor enters with:
 *   x0 = guest IPA of the shim descriptor
 *        0x00 magic            u64  ("SMMUSHIM" constant, sanity only)
 *        0x08 vm_index         u64
 *        0x10 smmu_base        u64  SMMUv3 MMIO base (stage-2 mapped RW)
 *        0x18 table_src        u64  staged stream table source page
 *        0x20 table_dst        u64  SMMU stream table base (programmed)
 *        0x28 strtab_lo        u64  STRTAB_BASE low 32 bits (already >> 6)
 *        0x30 strtab_hi        u64  STRTAB_BASE high 32 bits
 *        0x38 strtab_cfg       u64  STRTAB_BASE_CFG (linear, log2size)
 *        0x40 cr0              u64  CR0 value (SMMUEN)
 *        0x48 inject_flag      u64  test-only: corrupt one stream entry
 *        0x50 stack            u64  shim stack top
 *        0x58 corrupt_sid      u64  stream ID to corrupt when inject_flag != 0
 *        0x60 table_bytes      u64  stream table size in bytes (4096)
 *
 * The shim is deliberately tiny and single-threaded:
 *   1. mask IRQs (DAIF) and switch to the provided stack;
 *   2. copy the staged stream table into the SMMU stream table memory;
 *   3. optionally corrupt one entry (SA-003 audit-failure test only);
 *   4. program STRTAB_BASE / STRTAB_BASE_CFG, enable SMMUEN, wait for CR0ACK;
 *   5. `hvc #2` — EL2 audits all entries/registers and locks (revokes) the
 *      SMMU MMIO mapping from this VM;
 *   6. attempt one write to CR0. With the locked stage-2 this must raise a
 *      stage-2 permission fault, which EL2 records and then enters Linux. If
 *      the write unexpectedly succeeds, report failure through `hvc #3`.
 *
 * No FP/SIMD instructions are used. No stack is used beyond the entry switch
 * (the routine is leaf-like, no C calls).
 */

    .text
    .global _start
    .type _start, %function
_start:
    msr     daifset, #0xf          /* mask all interrupts for the whole window */
    mov     x19, x0                /* keep descriptor pointer */
    ldr     x1, [x19, #0x50]       /* shim stack top */
    mov     sp, x1
    ldr     x20, [x19, #0x10]      /* SMMUv3 MMIO base */

    /* Copy the staged stream table into the SMMU stream table memory. */
    ldr     x2, [x19, #0x18]       /* src */
    ldr     x3, [x19, #0x20]       /* dst */
    ldr     x4, [x19, #0x60]       /* bytes */
1:  cbz     x4, 2f
    ldr     x5, [x2], #8
    str     x5, [x3], #8
    sub     x4, x4, #8
    b       1b
2:

    /* Optional test-only corruption: overwrite one stream entry with bypass
       so EL2's full audit must catch it and refuse to lock. */
    ldr     x5, [x19, #0x48]
    cbz     x5, 3f
    ldr     x6, [x19, #0x20]
    ldr     x7, [x19, #0x58]       /* stream ID */
    lsl     x7, x7, #6             /* * 64-byte STE */
    add     x6, x6, x7
    mov     x7, #0x9               /* valid, config=bypass (word0) */
    str     x7, [x6]
3:

    /* Program the stream table base (low/high) and configuration. */
    ldr     x5, [x19, #0x28]
    str     w5, [x20, #0x80]       /* STRTAB_BASE low */
    ldr     x5, [x19, #0x30]
    str     w5, [x20, #0x84]       /* STRTAB_BASE high */
    ldr     x5, [x19, #0x38]
    str     w5, [x20, #0x88]       /* STRTAB_BASE_CFG */

    /* Normalize the remaining programmable state to the build-time expected
       values: no command/event queue base. GBPA is left at its QEMU reset
       value (the audit expects it, and the stream table/CR0 are the
       authority). The audit checks
       all of these registers against the expected state hash. */
    str     wzr, [x20, #0x90]      /* CMDQ_BASE = 0 (queue disabled) */
    str     wzr, [x20, #0xa0]      /* EVENTQ_BASE = 0 (queue disabled) */
    dsb     sy

    /* Make sure the SMMU is disabled before programming is complete. */
    str     wzr, [x20, #0x20]      /* CR0 = 0 */
    dsb     sy
    mov     x6, #0x100000
4:  ldr     w7, [x20, #0x24]       /* CR0ACK */
    cbz     w7, 5f
    subs    x6, x6, #1
    b.ne    4b
5:

    /* Enable SMMUEN. */
    ldr     x5, [x19, #0x40]
    str     w5, [x20, #0x20]
    dsb     sy
    mov     x6, #0x100000
6:  ldr     w7, [x20, #0x24]
    ldr     w8, [x19, #0x40]
    cmp     w7, w8
    b.eq    8f
    subs    x6, x6, #1
    b.ne    6b
    /* Timeout: report through HVC #3 (x0 = 1). */
    mov     x0, #1
    hvc     #3
7:  b       7b
8:
    /* Signal "SMMU configuration done"; EL2 audits, locks and returns. */
    mov     x0, #0
    hvc     #2

    /* Post-lock write probe: this must fault at stage 2. If it does not, the
       lock failed and we report it through HVC #3 (x0 = 2). */
    str     wzr, [x20, #0x20]
    mov     x0, #2
    hvc     #3
9:  b       9b
