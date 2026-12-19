// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Platform abstraction ([`Platform`]).
//!
//! `hv-core` knows no board-level details; the platform crate
//! (`murus-platform-qemu-virt`) implements [`Platform`], injecting the UART,
//! GIC, timer and the validated configuration into the core.

/// Platform abstraction: the core accesses board resources through this trait.
///
/// Every method is a "the platform does it, the core decides when" interface;
/// all register/MMIO details stay inside the platform implementation
/// (ADR-002 crate boundary).
pub trait Platform {
    /// Prints a string to the platform console (polled, no interrupts).
    fn puts(&self, s: &str);

    /// Prints a single byte to the platform console.
    fn putc(&self, b: u8);

    /// Returns the validated configuration embedded at build time.
    fn config(&self) -> &'static crate::config::Config;

    /// Emits one byte written by a guest to its virtual PL011 data register.
    ///
    /// The platform owns the shared physical backend and the VM-tagged log
    /// format; the core owns the guest-visible per-VM PL011 register state.
    fn vm_uart_putc(&self, vm_index: usize, byte: u8);

    /// Initializes the physical interrupt subsystem (GICv3, CPU0 only) and the
    /// EL2 physical timer (CNTHP, 1 ms).
    ///
    /// Must be called after the EL2 system registers are configured.
    fn init_interrupts(&self);

    /// Handles one EL2 physical IRQ: acknowledges the GIC interrupt and reports
    /// whether it was the CNTHP timer.
    ///
    /// # Returns
    ///
    /// `true` when the CNTHP timer was the source (the caller should switch VM
    /// and reload the timer via [`timer_reload`](Self::timer_reload)); `false`
    /// for a spurious interrupt or an unexpected INTID (the caller should resume
    /// the same guest). Called from the core's IRQ trap path.
    fn on_el2_timer_irq(&self) -> bool;

    /// Reloads the EL2 physical timer for the next 1 ms quantum and returns the
    /// physical counter (`CNTPCT_EL0`) before and after the reload.
    ///
    /// The core calls this on **every** context switch — timer-driven, hypercall
    /// yield, or fault-isolation — so each VM always receives a full quantum
    /// (N-7). The timer reload is deliberately the last step before ERET so the
    /// quantum is measured from now and is not shortened by EL2-side printing.
    fn timer_reload(&self) -> (u64, u64);

    /// Reads the physical counter (`CNTPCT_EL0`), used for switch-log
    /// observability (N-7).
    fn read_cntpct(&self) -> u64;

    /// Deterministic exit: ends QEMU via the semihosting `SYS_EXIT` call in
    /// test builds, or `PSCI SYSTEM_OFF`/`SYSTEM_RESET` in production builds.
    fn exit(&self, status: u64) -> !;
}
