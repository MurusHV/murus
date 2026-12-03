// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Polling driver for the PL011 UART at `UART_BASE` (QEMU `virt`).
//!
//! The UART is used before any interrupt subsystem is live (early banner) and
//! remains the only output device in Phase 0. All access is polled.

use crate::memory::UART_BASE;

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
    unsafe {
        // UARTCR: UARTEN (bit 0) | TXE (bit 8) | RXE (bit 9).
        core::ptr::write_volatile((UART_BASE as usize + UARTCR) as *mut u32, 0x301);
        // UARTLCR_H: WLEN = 8 bits (0b11 << 5) | FEN = FIFO enable (bit 4).
        core::ptr::write_volatile((UART_BASE as usize + UARTLCR_H) as *mut u32, 0x70);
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
    // SAFETY: `UART_BASE` is a fixed MMIO region valid on the QEMU virt machine;
    // the PL011 data register is a 32-bit register but writes the low byte.
    unsafe {
        let fr = (UART_BASE as usize + UARTFR) as *const u32;
        while core::ptr::read_volatile(fr) & (1 << 5) != 0 {
            core::hint::spin_loop();
        }
        core::ptr::write_volatile((UART_BASE as usize + UARTDR) as *mut u32, byte as u32);
    }
}

/// Writes a string, translating `\n` to `\r\n` for a raw serial console.
///
/// # Examples
///
/// No runnable example (MMIO via [`putc`], host-incompatible); exercised by
/// `make test-run` under QEMU.
pub fn puts(s: &str) {
    for b in s.bytes() {
        if b == b'\n' {
            putc(b'\r');
        }
        putc(b);
    }
}
