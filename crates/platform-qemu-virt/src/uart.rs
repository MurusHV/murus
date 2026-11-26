//! Polling driver for the PL011 UART at `UART_BASE` (QEMU `virt`).
//!
//! The UART is used before any interrupt subsystem is live (early banner) and
//! remains the only output device in Phase 0. All access is polled.

use crate::memory::UART_BASE;

/// PL011 Flag register offset (TXFF = bit 5).
const UARTFR: usize = 0x18;
/// PL011 Data register offset.
const UARTDR: usize = 0x00;

/// Blocks until the transmit FIFO has room, then writes one byte.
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
pub fn puts(s: &str) {
    for b in s.bytes() {
        if b == b'\n' {
            putc(b'\r');
        }
        putc(b);
    }
}
