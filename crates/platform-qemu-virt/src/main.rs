// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! The `murus` hypervisor image: the final aarch64 ELF linked at `0x40080000`.
//!
//! This binary supplies the two extern symbols referenced by `hv-core`'s
//! `_start` (`murus_early_abort`, `murus_platform_run`) and the panic handler;
//! the actual hypervisor logic lives in `hv-core`, and the board plumbing in the
//! `platform_qemu_virt` library.

#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
// `missing_docs` is enforced workspace-wide via `[workspace.lints.rust]`.
#![cfg_attr(ferrocene, deny(warnings))]
#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]

use core::panic::PanicInfo;

use murus_hv_core::Platform;
use platform_qemu_virt::QEMU_VIRT;

/// Prints an unsigned value as 16 lowercase hex digits using the platform UART.
fn put_hex(v: u64) {
    for shift in (0..16).rev() {
        let nibble = ((v >> (shift * 4)) & 0xF) as u8;
        let c = if nibble < 10 {
            b'0' + nibble
        } else {
            b'a' + nibble - 10
        };
        QEMU_VIRT.putc(c);
    }
}

/// Called by `hv-core`'s `_start` when `CurrentEL` is not EL2: report and halt.
///
/// `el` is the (right-shifted) exception level, so `2` means EL2, anything else
/// means the image was booted at the wrong level. The machine terminates with a
/// distinct semihosting exit code so a mis-booted image is observable (B1).
///
/// # Examples
///
/// No runnable example (AArch64 EL2 entry, never returns); exercised by
/// `make test-run` under QEMU.
#[no_mangle]
pub extern "C" fn murus_early_abort(el: u64) -> ! {
    // SAFETY: the PL011 base is valid on the QEMU virt machine.
    unsafe { platform_qemu_virt::uart::init() };
    QEMU_VIRT.puts("Murus: fatal: not running at EL2 (CurrentEL=0x");
    put_hex(el);
    QEMU_VIRT.puts(")\n");
    platform_qemu_virt::semihosting_exit(2);
}

/// Called by `hv-core`'s `kernel_main`; hands control to the hypervisor core.
///
/// # Examples
///
/// No runnable example (AArch64 EL2 entry, never returns); exercised by
/// `make test-run` under QEMU.
#[no_mangle]
pub extern "C" fn murus_platform_run() -> ! {
    // SAFETY: the PL011 base is valid on the QEMU virt machine.
    unsafe { platform_qemu_virt::uart::init() };
    // SAFETY: `boot::run` is the one-shot hypervisor entry, called from the
    // image's `kernel_main` at EL2.
    unsafe { murus_hv_core::boot::run(&QEMU_VIRT) }
}

/// Panic handler: report the location, then terminate with a real exit code.
#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    QEMU_VIRT.puts("Murus: PANIC");
    if let Some(loc) = info.location() {
        QEMU_VIRT.puts(" at ");
        QEMU_VIRT.puts(loc.file());
        QEMU_VIRT.puts(":");
        // The line number is rendered via a small decimal printer below.
        put_dec(loc.line() as u64);
    }
    QEMU_VIRT.puts("\n");
    platform_qemu_virt::semihosting_exit(1);
}

/// Prints an unsigned value as decimal using the platform UART.
fn put_dec(mut v: u64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    for b in &buf[i..] {
        QEMU_VIRT.putc(*b);
    }
}
