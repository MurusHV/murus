// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Polling driver for the PL011 UART at `UART_BASE` (QEMU `virt`).
//!
//! The UART is used before any interrupt subsystem is live (early banner) and
//! remains the only output device in Phase 0. All access is polled.

use crate::memory::{UART1_BASE, UART_BASE};
use core::sync::atomic::{AtomicBool, Ordering};

/// Simple test-and-set spinlock serializing multi-core UART access.
struct SpinLock(AtomicBool);

impl SpinLock {
    const fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    fn lock(&self) {
        while self.0.swap(true, Ordering::Acquire) {
            core::hint::spin_loop();
        }
    }

    fn unlock(&self) {
        self.0.store(false, Ordering::Release);
    }
}

static UART0_LOCK: SpinLock = SpinLock::new();
static UART1_LOCK: SpinLock = SpinLock::new();

/// Static bounded TX ring used by single-UART mode (ADR-016).
///
/// Guest output is enqueued here (never busy-waits for the hardware TX FIFO in
/// the guest-MMIO/timer path) and drained opportunistically from the EL2 timer
/// path. Overflow is counted, not allocated.
const TX_RING_SIZE: usize = 4096;
static mut TX_RING: [u8; TX_RING_SIZE] = [0; TX_RING_SIZE];
static mut TX_HEAD: usize = 0;
static mut TX_TAIL: usize = 0;
static mut TX_COUNT: usize = 0;
static mut TX_DROPPED: u64 = 0;

fn lock_for(base: u64) -> &'static SpinLock {
    if base == UART1_BASE {
        &UART1_LOCK
    } else {
        &UART0_LOCK
    }
}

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
    UART0_LOCK.lock();
    // SAFETY: UART_BASE is a valid PL011 region; the lock serializes access.
    unsafe { putc_at_unlocked(UART_BASE, byte) };
    UART0_LOCK.unlock();
}

/// Non-blocking read of one byte from the UART1 RX FIFO.
///
/// Returns `None` when the RX FIFO is empty. Used by the EL2 interactive console
/// mux; the UART1 lock serializes it with guest output on the same backend.
pub fn vm_getc() -> Option<u8> {
    UART1_LOCK.lock();
    // SAFETY: UART1_BASE is the fixed QEMU PL011 MMIO mapping on the reference platform.
    let fr = unsafe { core::ptr::read_volatile((UART1_BASE as usize + UARTFR) as *const u32) };
    let byte = if fr & (1 << 4) != 0 {
        None
    } else {
        Some(unsafe {
            // SAFETY: same fixed PL011 MMIO mapping; UARTFR reported data available.
            core::ptr::read_volatile((UART1_BASE as usize + UARTDR) as *const u32) as u8
        })
    };
    UART1_LOCK.unlock();
    byte
}

/// Writes one byte to UART1 (shared VM virtual-UART backend).
///
/// # Examples
///
/// No runnable example (MMIO, host-incompatible).
pub fn vm_putc(byte: u8) {
    UART1_LOCK.lock();
    // SAFETY: UART1_BASE is a valid PL011 region; the lock serializes access.
    unsafe { putc_at_unlocked(UART1_BASE, byte) };
    UART1_LOCK.unlock();
}

/// Locks the shared VM-UART backend for a multi-byte tagged write.
///
/// # Safety
/// Callers must pair with [`vm_unlock`]; no IRQ handler uses UART1.
pub fn vm_lock() {
    UART1_LOCK.lock();
}

/// Releases the shared VM-UART backend lock.
///
/// # Safety
/// Must be paired with [`vm_lock`].
pub fn vm_unlock() {
    UART1_LOCK.unlock();
}

/// Writes one byte to UART1 while the caller already holds the VM-UART lock.
///
/// # Safety
/// The caller must hold [`vm_lock`].
pub unsafe fn vm_putc_locked(byte: u8) {
    // SAFETY: caller holds the VM-UART lock.
    unsafe { putc_at_unlocked(UART1_BASE, byte) };
}

/// Locks the EL2 log UART (UART0) for a multi-byte tagged output.
pub fn log_lock() {
    UART0_LOCK.lock();
}

/// Releases the EL2 log UART lock.
pub fn log_unlock() {
    UART0_LOCK.unlock();
}

/// Writes one byte to UART0 while the caller already holds its lock.
///
/// # Safety
/// The caller must hold [`log_lock`].
pub unsafe fn log_putc_locked(byte: u8) {
    // SAFETY: caller holds the UART0 lock.
    unsafe { putc_at_unlocked(UART_BASE, byte) };
}

/// Attempts one non-blocking TX write to `base`; returns false when TXFF is set.
///
/// # Safety
/// `base` must be a valid PL011 MMIO region and the caller must serialize it.
unsafe fn try_putc_at_unlocked(base: u64, byte: u8) -> bool {
    let fr = (base as usize + UARTFR) as *const u32;
    // SAFETY: caller guarantees `base` names a valid PL011 mapping.
    if unsafe { core::ptr::read_volatile(fr) } & (1 << 5) != 0 {
        return false;
    }
    // SAFETY: same contract; TXFF is clear so the TX FIFO accepts the byte.
    unsafe { core::ptr::write_volatile((base as usize + UARTDR) as *mut u32, byte as u32) };
    true
}

/// Acquires the UART0 transmit-ring lock for a multi-byte enqueue.
pub fn tx_lock() {
    UART0_LOCK.lock();
}

/// Releases the UART0 transmit-ring lock.
pub fn tx_unlock() {
    UART0_LOCK.unlock();
}

/// Enqueues one byte into the bounded TX ring while the caller holds [`tx_lock`].
///
/// Returns false (and counts a drop) when the ring is full.
///
/// # Safety
/// The caller must hold [`tx_lock`].
pub unsafe fn tx_putc_locked(byte: u8) -> bool {
    unsafe {
        if TX_COUNT >= TX_RING_SIZE {
            TX_DROPPED = TX_DROPPED.wrapping_add(1);
            return false;
        }
        let tail = TX_TAIL;
        TX_RING[tail] = byte;
        TX_TAIL = (tail + 1) % TX_RING_SIZE;
        TX_COUNT += 1;
        true
    }
}

/// Enqueues a string into the TX ring, translating `\n` to `\r\n`.
pub fn tx_puts(s: &str) {
    UART0_LOCK.lock();
    for &byte in s.as_bytes() {
        if byte == b'\n' {
            // SAFETY: caller holds the ring lock.
            unsafe {
                tx_putc_locked(b'\r');
                tx_putc_locked(byte);
            }
        } else {
            // SAFETY: caller holds the ring lock.
            unsafe {
                tx_putc_locked(byte);
            }
        }
    }
    UART0_LOCK.unlock();
}

/// Drains queued bytes to UART0 without blocking on the hardware TX FIFO.
///
/// Called from the EL2 timer path (via `Platform::console_read`) so guest
/// output never busy-waits.
pub fn drain_tx() {
    UART0_LOCK.lock();
    // SAFETY: the lock serializes the ring and the UART0 MMIO access.
    unsafe {
        while TX_COUNT != 0 {
            let head = TX_HEAD;
            if !try_putc_at_unlocked(UART_BASE, TX_RING[head]) {
                break;
            }
            TX_HEAD = (head + 1) % TX_RING_SIZE;
            TX_COUNT -= 1;
        }
    }
    UART0_LOCK.unlock();
}

/// Returns the number of bytes dropped from the single-UART TX ring.
pub fn tx_dropped() -> u64 {
    UART0_LOCK.lock();
    // SAFETY: the lock serializes the static counter.
    let dropped = unsafe { TX_DROPPED };
    UART0_LOCK.unlock();
    dropped
}

/// Non-blocking read of one byte from the console backend.
///
/// `single_uart` selects UART0 (the only physical UART) instead of UART1.
pub fn console_getc(single_uart: bool) -> Option<u8> {
    let base = if single_uart { UART_BASE } else { UART1_BASE };
    let lock = lock_for(base);
    lock.lock();
    // SAFETY: both bases are fixed PL011 MMIO mappings on QEMU virt.
    let fr = unsafe { core::ptr::read_volatile((base as usize + UARTFR) as *const u32) };
    let byte = if fr & (1 << 4) != 0 {
        None
    } else {
        Some(unsafe {
            // SAFETY: same mapping; UARTFR reported receive data available.
            core::ptr::read_volatile((base as usize + UARTDR) as *const u32) as u8
        })
    };
    lock.unlock();
    byte
}

/// Blocks until the transmit FIFO of `base` has room, then writes one byte.
///
/// # Examples
///
/// No runnable example (MMIO, host-incompatible).
pub fn putc_at(base: u64, byte: u8) {
    let lock = lock_for(base);
    lock.lock();
    // SAFETY: `base` must be a valid MMIO PL011 region per the public contract.
    unsafe { putc_at_unlocked(base, byte) };
    lock.unlock();
}

/// Writes one byte without taking the UART lock.
///
/// # Safety
/// `base` must be a valid PL011 MMIO region and the caller must serialize
/// access to it (hold the matching lock).
unsafe fn putc_at_unlocked(base: u64, byte: u8) {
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
    let lock = lock_for(base);
    lock.lock();
    for b in s.bytes() {
        if b == b'\n' {
            // SAFETY: `base` is valid and the lock serializes access.
            unsafe { putc_at_unlocked(base, b'\r') };
        }
        // SAFETY: `base` is valid and the lock serializes access.
        unsafe { putc_at_unlocked(base, b) };
    }
    lock.unlock();
}
