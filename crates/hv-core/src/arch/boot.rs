// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Boot entry: `_start` (`global_asm!`) + `kernel_main` (the `unsafe` core).

// Platform implementations injected via extern link symbols (defined by the
// platform crate):
// - `murus_early_abort`: error print + halt when booted at a non-EL2 level.
// - `murus_platform_run`: platform init + entry into `hv_core::boot::run`.
extern "C" {
    // `murus_early_abort` is only referenced by the `_start` assembly, which
    // Rust's dead_code analysis cannot see, so it is explicitly allowed (the
    // platform crate provides the implementation).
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
    // Set up the EL2 stack FIRST, before the CurrentEL self-check, so the
    // `not_el2` branch below has a valid stack pointer for the Rust
    // `murus_early_abort` call (B3: the previous order branched to `not_el2`
    // with sp = 0, wrapping the stack write to 0xFFFF...FFF0 and dead-looping).
    msr  spsel, #1
    ldr  x0, =__stack_top
    mov  sp, x0

    // Self-check the current exception level (CurrentEL[3:2] == 2 => EL2);
    // otherwise print an error and halt.
    mrs  x0, CurrentEL
    lsr  x1, x0, #2
    cmp  x1, #2
    b.ne not_el2

    // Zero BSS.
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

    // Secondary CPU entry: PSCI CPU_ON starts each core here at EL2. The stack
    // must be set before any Rust call; core N = MPIDR_EL1.Aff0 uses its own
    // 64 KiB stack. BSS was already cleared by the primary core.
    .global _secondary_entry
    .type _secondary_entry, %function
_secondary_entry:
    msr  spsel, #1
    mrs  x0, mpidr_el1
    and  x0, x0, #0xff
    ldr  x1, =__stack_top
    ldr  x2, =__hv_stack_size
    mul  x3, x0, x2
    sub  sp, x1, x3
    bl   secondary_entry_rust
    b    .
    .size _secondary_entry, . - _secondary_entry

not_el2:
    mov  x0, x1
    bl   murus_early_abort
    b    .
    .size _start, . - _start
    "#
);

/// Address of the secondary-CPU entry trampoline passed to PSCI `CPU_ON`.
///
/// # Examples
///
/// No runnable example (AArch64 link-time symbol); used by `make test-run`
/// under QEMU.
pub fn secondary_entry_address() -> u64 {
    extern "C" {
        fn _secondary_entry();
    }
    // Taking the address of an extern function yields its linked address.
    _secondary_entry as *const () as usize as u64
}

/// EL2 entry: delegates platform work to the platform crate's
/// `murus_platform_run`.
///
/// Called by the `_start` assembly and never returns.
///
/// # Examples
///
/// No runnable example (AArch64 EL2 entry, never returns); exercised by
/// `make test-run` under QEMU.
#[no_mangle]
pub extern "C" fn kernel_main() -> ! {
    // SAFETY: `murus_platform_run` is the platform entry point, reachable only
    // after `_start` has set up the EL2 stack and verified CurrentEL == EL2.
    unsafe { murus_platform_run() }
}
