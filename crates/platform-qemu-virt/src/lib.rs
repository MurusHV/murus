// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! QEMU `virt` (aarch64) platform crate for Murus.
//!
//! Owns every board-specific detail that `hv-core` is not allowed to know:
//! memory-map constants, the PL011 UART, GICv3 physical init, and the EL2
//! physical timer. It implements the [`Platform`] trait and is consumed by the
//! `murus` binary (which supplies the two extern entry points referenced by
//! `hv-core`'s `_start`).
//!
//! The GIC and timer modules are `aarch64`-only (they use EL2 system-register
//! inline asm); the crate still compiles on the host so that `cargo check` and
//! workspace-wide builds do not break, with those paths stubbed out.

#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
// `missing_docs` is enforced workspace-wide via `[workspace.lints.rust]`.
#![cfg_attr(ferrocene, deny(warnings))]
#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]

pub mod memory;
pub mod uart;

#[cfg(target_arch = "aarch64")]
pub mod gic;
#[cfg(target_arch = "aarch64")]
pub mod timer;

use murus_hv_core::Platform;

/// Generated per-VM configuration, images, and guest stub (aarch64 builds).
#[cfg(target_arch = "aarch64")]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/generated/murus_config.rs"));
}

/// Per-VM line-start tracking for the shared UART backend.
#[cfg(target_arch = "aarch64")]
static mut LINE_START: [bool; murus_hv_core::config::MAX_VMS] =
    [true; murus_hv_core::config::MAX_VMS];

/// QEMU `virt` platform implementation (a zero-sized marker struct).
pub struct QemuVirt;

/// The single static [`QemuVirt`] instance handed to `hv-core`.
pub static QEMU_VIRT: QemuVirt = QemuVirt;

impl Platform for QemuVirt {
    fn puts(&self, s: &str) {
        uart::puts(s);
    }

    fn putc(&self, b: u8) {
        uart::putc(b);
    }

    fn config(&self) -> &'static murus_hv_core::config::Config {
        #[cfg(target_arch = "aarch64")]
        {
            &generated::MURUS_CONFIG
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            panic!("configuration is only generated for aarch64 builds")
        }
    }

    fn vm_uart_putc(&self, vm_index: usize, byte: u8) {
        #[cfg(target_arch = "aarch64")]
        {
            // SAFETY: single-core EL2 code; each VM has its own line-start slot.
            unsafe {
                let idx = vm_index.min(murus_hv_core::config::MAX_VMS - 1);
                if LINE_START[idx] {
                    uart::vm_putc(b'[');
                    uart::vm_puts(generated::MURUS_CONFIG.vms[idx].name);
                    uart::vm_puts("] ");
                    LINE_START[idx] = false;
                }
                if byte == b'\n' {
                    uart::vm_putc(b'\r');
                    LINE_START[idx] = true;
                }
                uart::vm_putc(byte);
            }
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            let _ = (vm_index, byte);
        }
    }

    /// Initializes the GICv3 and the EL2 physical timer.
    ///
    /// # Safety
    /// Must be called exactly once, at EL2, before any guest executes.
    fn init_interrupts(&self) {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: `hv-core::boot::run` calls this exactly once, at EL2, before
        // any guest executes.
        unsafe {
            uart::vm_init();
            gic::init();
            timer::init();
        }
    }

    /// Handles the pending EL2 interrupt; returns `true` iff it was the CNTHP.
    ///
    /// # Safety
    /// Only reachable from the EL2 IRQ handler while a group 1 interrupt is
    /// active and pending.
    fn on_el2_timer_irq(&self) -> bool {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: only reached from the EL2 IRQ handler while the timer IRQ is
        // active and pending.
        unsafe {
            let intid = gic::ack();
            if intid == gic::CNTHP_INTID {
                // The EL2 physical timer. Do NOT reload here: the core reloads
                // the timer inside `switch_next` (N-7), so a timer-driven,
                // hypercall-yield and fault-isolation switch all arm a full
                // quantum uniformly.
                gic::eoi(intid);
                true
            } else {
                // Spurious (1023) requires no EOI; any other unexpected INTID is
                // acknowledged but does not switch VMs.
                if intid < 1023 {
                    gic::eoi(intid);
                }
                false
            }
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            false
        }
    }

    /// Reloads the EL2 physical timer for the next scheduling quantum.
    ///
    /// # Safety
    /// Called at EL2 with the timer accessible.
    fn timer_reload(&self) -> (u64, u64) {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: called by `hv-core` on every context switch, at EL2, with the
        // timer accessible.
        unsafe {
            timer::reload()
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            (0, 0)
        }
    }

    /// Reads the physical counter (`CNTPCT_EL0`).
    ///
    /// # Safety
    /// Reading `CNTPCT_EL0` is always permitted at EL2.
    fn read_cntpct(&self) -> u64 {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: reading CNTPCT_EL0 is always permitted at EL2.
        unsafe {
            timer::read_cntpct()
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            0
        }
    }

    fn exit(&self, status: u64) -> ! {
        platform_exit(status)
    }
}

/// Terminates the machine: semihosting in CI test runs (deterministic exit
/// status), otherwise the real PSCI `SYSTEM_OFF` (status 0) or `SYSTEM_RESET`
/// (any other status) path.
///
/// # Safety
/// Must be called at EL2.
pub fn platform_exit(status: u64) -> ! {
    #[cfg(all(target_arch = "aarch64", feature = "test-run"))]
    {
        semihosting_exit(status)
    }
    #[cfg(all(target_arch = "aarch64", not(feature = "test-run")))]
    {
        uart::puts("[Murus] platform exit status=");
        uart::putc(b'0' + (status % 10) as u8);
        uart::putc(b'\n');
        // SAFETY: at EL2 with a valid PSCI function ID; these calls do not
        // return on success.
        if status == 0 {
            unsafe { psci_call(0x8400_0008) };
        } else {
            unsafe { psci_call(0x8400_0009) };
        }
        loop {
            // SAFETY: wfi is always safe at EL2.
            unsafe {
                core::arch::asm!("wfi", options(nomem, nostack, preserves_flags));
            }
        }
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        let _ = status;
        panic!("platform_exit is aarch64-only");
    }
}

/// Issues an SMC32 PSCI call (QEMU virt uses the SMC conduit when
/// virtualization is enabled).
///
/// # Safety
/// Called at EL2 with a valid PSCI function ID.
#[cfg(target_arch = "aarch64")]
#[allow(dead_code)]
unsafe fn psci_call(function: u64) {
    unsafe {
        core::arch::asm!(
            "smc #0",
            inout("x0") function => _,
            in("x1") 0u64,
            in("x2") 0u64,
            in("x3") 0u64,
            options(nomem, nostack),
        );
    }
}

/// Exits QEMU via the semihosting `SYS_EXIT` (`0x18`) call.
///
/// Exposed (rather than only reachable through [`Platform::exit`]) so the
/// `murus` binary's panic handler and `murus_early_abort` can terminate with a
/// real QEMU exit code instead of a busy loop (B1).
///
/// # Safety
/// The semihosting call convention is a fixed ARM idiom with no caller
/// preconditions beyond EL2 execution.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
#[cfg(target_arch = "aarch64")]
pub fn semihosting_exit(status: u64) -> ! {
    // SAFETY: the semihosting call convention is a fixed ARM idiom; the
    // parameter block lives on the stack for the duration of the `hlt`.
    unsafe {
        let block: [u64; 2] = [0x20026, status];
        core::arch::asm!(
            "mov x0, #0x18",
            "mov x1, {block}",
            "hlt #0xf000",
            block = in(reg) block.as_ptr(),
            options(noreturn),
        );
    }
}
