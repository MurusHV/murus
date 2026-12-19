// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Polling driver for the PL011 UART at `UART_BASE` (QEMU `virt`).
//!
//! The UART is used before any interrupt subsystem is live (early banner) and
//! remains the only output device in Phase 0. All access is polled.

use crate::memory::{UART1_BASE, UART_BASE};

/// PL011 Flag register offset (TXFF = bit 5).
const UARTFR: usize = 0x18;
/// PL011 Data register offset.
const UARTDR: usize = 0x00;
/// PL011 Control register offset.
const UARTCR: usize = 0x30;
/// PL011 Line Control register offset.
const UARTLCR_H: usize = 0x2C;

/// Initializes the UART: 8N1 framing with FIFOs and transmit/receive enabled.
///
/// # Safety
/// `UART_BASE` must be a valid PL011 MMIO region (true on the QEMU virt
/// machine). Idempotent; safe to call more than once.
///
/// # Examples
///
/// No runnable example (MMIO, host-incompatible); exercised by `make test-run`
/// under QEMU.
pub unsafe fn init() {
    // SAFETY: UART_BASE is a valid PL011 MMIO region on QEMU virt.
    unsafe { init_at(UART_BASE) };
}

/// Initializes UART1, the shared backend for VM virtual-UART output.
///
/// # Safety
/// `UART1_BASE` must be a valid PL011 MMIO region (true on the QEMU virt
/// machine). Idempotent; safe to call more than once.
pub unsafe fn vm_init() {
    // SAFETY: UART1_BASE is a valid PL011 MMIO region on QEMU virt.
    unsafe { init_at(UART1_BASE) };
}

/// Initializes a PL011 at `base` for 8N1 with FIFOs, TX and RX enabled.
///
/// # Safety
/// `base` must be a valid PL011 MMIO region.
///
/// # Examples
///
/// No runnable example (MMIO, host-incompatible).
pub unsafe fn init_at(base: u64) {
    unsafe {
        // UARTCR: UARTEN (bit 0) | TXE (bit 8) | RXE (bit 9).
        core::ptr::write_volatile((base as usize + UARTCR) as *mut u32, 0x301);
        // UARTLCR_H: WLEN = 8 bits (0b11 << 5) | FEN = FIFO enable (bit 4).
        core::ptr::write_volatile((base as usize + UARTLCR_H) as *mut u32, 0x70);
    }
}

/// Blocks until the transmit FIFO has room, then writes one byte.
///
/// # Safety
/// `UART_BASE` is a fixed, valid PL011 MMIO region on the QEMU virt machine.
///
/// # Examples
///
/// No runnable example (MMIO, host-incompatible); exercised by `make test-run`
/// under QEMU.
pub fn putc(byte: u8) {
    putc_at(UART_BASE, byte);
}

/// Writes one byte to UART1 (shared VM virtual-UART backend).
///
/// # Examples
///
/// No runnable example (MMIO, host-incompatible).
pub fn vm_putc(byte: u8) {
    putc_at(UART1_BASE, byte);
}

/// Blocks until the transmit FIFO of `base` has room, then writes one byte.
///
/// # Examples
///
/// No runnable example (MMIO, host-incompatible).
pub fn putc_at(base: u64, byte: u8) {
    // SAFETY: `base` is a fixed MMIO region valid on the QEMU virt machine;
    // the PL011 data register is a 32-bit register but writes the low byte.
    unsafe {
        let fr = (base as usize + UARTFR) as *const u32;
        while core::ptr::read_volatile(fr) & (1 << 5) != 0 {
            core::hint::spin_loop();
        }
        core::ptr::write_volatile((base as usize + UARTDR) as *mut u32, byte as u32);
    }
}

/// Writes a string, translating `\n` to `\r\n` for a raw serial console.
///
/// # Examples
///
/// No runnable example (MMIO via [`putc`], host-incompatible); exercised by
/// `make test-run` under QEMU.
pub fn puts(s: &str) {
    puts_at(UART_BASE, s);
}

/// Writes a string to UART1 (shared VM virtual-UART backend).
///
/// # Examples
///
/// No runnable example (MMIO, host-incompatible).
pub fn vm_puts(s: &str) {
    puts_at(UART1_BASE, s);
}

/// Writes a string to `base`, translating `\n` to `\r\n`.
///
/// # Examples
///
/// No runnable example (MMIO, host-incompatible).
pub fn puts_at(base: u64, s: &str) {
    for b in s.bytes() {
        if b == b'\n' {
            putc_at(base, b'\r');
        }
        putc_at(base, b);
    }
}
