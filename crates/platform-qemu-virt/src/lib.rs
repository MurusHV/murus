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

pub mod fixture;
pub mod memory;
pub mod uart;

#[cfg(target_arch = "aarch64")]
pub mod gic;
#[cfg(target_arch = "aarch64")]
pub mod timer;

use murus_hv_core::{El2Irq, Platform};

/// Generated per-VM configuration, images, and guest stub (aarch64 builds).
#[cfg(target_arch = "aarch64")]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/generated/murus_config.rs"));
}

/// Per-VM partial-line buffer for the shared UART backend. Output is flushed
/// atomically per line so concurrent VMs' lines do not interleave mid-line.
#[cfg(target_arch = "aarch64")]
const VM_LINE_MAX: usize = 128;
#[cfg(target_arch = "aarch64")]
static mut VM_LINE: [[u8; VM_LINE_MAX]; murus_hv_core::config::MAX_VMS] =
    [[0; VM_LINE_MAX]; murus_hv_core::config::MAX_VMS];
#[cfg(target_arch = "aarch64")]
static mut VM_LINE_LEN: [usize; murus_hv_core::config::MAX_VMS] =
    [0; murus_hv_core::config::MAX_VMS];

/// Interactive-console "p" command: suppress guest UART line output.
static LOG_PAUSED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static CONSOLE_FOCUS: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// Emits a `[vmname] tagged\r\n` line through `emit`.
#[cfg(target_arch = "aarch64")]
fn emit_tagged<F: FnMut(u8)>(vm: usize, line: &[u8], mut emit: F) {
    emit(b'[');
    for b in generated::MURUS_CONFIG.vms[vm].name.bytes() {
        emit(b);
    }
    emit(b']');
    emit(b' ');
    for &b in line {
        if b == b'\n' {
            emit(b'\r');
        }
        emit(b);
    }
}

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
            let config = &generated::MURUS_CONFIG;
            let idx = vm_index.min(murus_hv_core::config::MAX_VMS - 1);
            let focused = config.console_shell
                && CONSOLE_FOCUS.load(core::sync::atomic::Ordering::Relaxed) == (idx + 1) as u8;
            // SAFETY: each VM owns its line buffer; the physical UART/ring is
            // serialized by the platform UART lock only while flushing.
            unsafe {
                if config.single_uart {
                    // ADR-016 single physical UART: EL2 logs, guest tagged
                    // lines, and the focused raw stream share UART0. Guest
                    // output only enqueues into a static bounded ring, so this
                    // path never busy-waits on the hardware TX FIFO.
                    if focused {
                        uart::tx_lock();
                        uart::tx_putc_locked(byte);
                        uart::tx_unlock();
                        return;
                    }
                    if LOG_PAUSED.load(core::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    let len = VM_LINE_LEN[idx];
                    if len < VM_LINE_MAX {
                        VM_LINE[idx][len] = byte;
                        VM_LINE_LEN[idx] = len + 1;
                    }
                    let len = VM_LINE_LEN[idx];
                    if byte == b'\n' || len >= VM_LINE_MAX {
                        uart::tx_lock();
                        emit_tagged(idx, &VM_LINE[idx][..len], |b| {
                            let _ = uart::tx_putc_locked(b);
                        });
                        uart::tx_unlock();
                        VM_LINE_LEN[idx] = 0;
                    }
                    return;
                }

                // Dual-UART fixture (ADR-015).
                if focused {
                    // Focused interactive shell: raw bytes to UART1, and the
                    // same stream is mirrored to UART0 below as a tagged line.
                    uart::vm_putc(byte);
                }
                if LOG_PAUSED.load(core::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                let len = VM_LINE_LEN[idx];
                if len < VM_LINE_MAX {
                    VM_LINE[idx][len] = byte;
                    VM_LINE_LEN[idx] = len + 1;
                }
                let len = VM_LINE_LEN[idx];
                if byte == b'\n' || len >= VM_LINE_MAX {
                    if config.console_shell {
                        // UART0 is the complete log channel: every VM
                        // (including the focused one) emits tagged lines.
                        uart::log_lock();
                        emit_tagged(idx, &VM_LINE[idx][..len], |b| {
                            uart::log_putc_locked(b);
                        });
                        uart::log_unlock();
                    } else {
                        // Non-console scenarios keep the legacy VM-output
                        // channel on UART1 for existing test fixtures.
                        uart::vm_lock();
                        emit_tagged(idx, &VM_LINE[idx][..len], |b| {
                            uart::vm_putc_locked(b);
                        });
                        uart::vm_unlock();
                    }
                    VM_LINE_LEN[idx] = 0;
                }
            }
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            let _ = (vm_index, byte);
        }
    }

    fn console_read(&self) -> Option<u8> {
        #[cfg(target_arch = "aarch64")]
        {
            // Drain queued single-UART output on every timer tick (the core
            // polls this from the EL2 timer path).
            if generated::MURUS_CONFIG.single_uart {
                uart::drain_tx();
            }
            uart::console_getc(generated::MURUS_CONFIG.single_uart)
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            None
        }
    }

    fn console_write(&self, s: &str) {
        #[cfg(target_arch = "aarch64")]
        {
            if generated::MURUS_CONFIG.single_uart {
                // Same-channel control output: enqueue so timer-path console
                // handling does not block on the TX FIFO.
                uart::tx_puts(s);
            } else {
                uart::vm_puts(s);
            }
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            let _ = s;
        }
    }

    fn console_output_dropped(&self) -> u64 {
        uart::tx_dropped()
    }

    fn set_log_paused(&self, paused: bool) {
        LOG_PAUSED.store(paused, core::sync::atomic::Ordering::Relaxed);
    }

    fn set_console_focus(&self, focus: u8) {
        CONSOLE_FOCUS.store(focus, core::sync::atomic::Ordering::Relaxed);
    }

    /// Initializes the GICv3 distributor, CPU0 redistributor and CPU0 timer.
    ///
    /// # Safety
    /// Must be called exactly once, at EL2, before any guest executes.
    fn init_interrupts(&self) {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: `hv-core::boot::run` calls this exactly once, at EL2, before
        // any guest executes.
        unsafe {
            // Single-UART scenarios wire only one QEMU PL011 (UART0). The
            // `virt` machine does not instantiate the second PL011 without a
            // second `-serial` backend, so touching UART1 here would take an
            // EL2 external abort. ADR-016 keeps the single-uart backend on
            // UART0 only.
            if !generated::MURUS_CONFIG.single_uart {
                uart::vm_init();
            }
            gic::init();
            // Route configured SPIs (M4 host PCIe INTx lines 35..38) to the
            // owning VM's pCPU. Only INTID >= 32 are SPIs; SGIs/PPIs are
            // handled per-core.
            let config = &generated::MURUS_CONFIG;
            for route in config.irq_routes {
                if route.intid >= 32 {
                    let core = config
                        .vms
                        .get(route.vm as usize)
                        .map_or(0, |vm| vm.pcpu as usize);
                    gic::enable_spi(route.intid, core);
                }
            }
            timer::init();
        }
    }

    fn init_core_interrupts(&self, core: usize) {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: called at EL2 on `core` by the secondary boot path.
        unsafe {
            gic::init_core(core);
            timer::init();
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            let _ = core;
        }
    }

    fn start_secondary(&self, core: usize, entry: u64) -> i64 {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: at EL2 with a valid PSCI CPU_ON function ID (called by the
        // primary core during boot).
        unsafe {
            psci_cpu_on(core as u64, entry, core as u64) as i64
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            let _ = (core, entry);
            0
        }
    }

    /// Handles and classifies the pending EL2 interrupt.
    ///
    /// # Safety
    /// Only reachable from the EL2 IRQ handler while a group 1 interrupt is
    /// active and pending.
    fn on_el2_irq(&self) -> El2Irq {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: only reached from the EL2 IRQ handler while an IRQ is active.
        unsafe {
            let intid = gic::ack();
            if intid < 1023 {
                gic::eoi(intid);
            }
            match intid {
                gic::CNTHP_INTID => El2Irq::Timer,
                gic::VGIC_MAINT_INTID => El2Irq::Maintenance,
                32..=1019 => El2Irq::Spi(intid as u32),
                _ => El2Irq::Spurious,
            }
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            El2Irq::Spurious
        }
    }

    /// Enables/re-enables a forwarded SPI on `core`.
    fn gic_enable_spi(&self, intid: u32, core: usize) {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: called at EL2 from the interrupt/maintenance handler or
        // initial interrupt setup.
        unsafe {
            gic::enable_spi(intid, core);
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            let _ = (intid, core);
        }
    }

    /// Disables a forwarded SPI in the physical distributor.
    fn gic_disable_spi(&self, intid: u32) {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: called at EL2 from the SPI handler.
        unsafe {
            gic::disable_spi(intid);
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            let _ = intid;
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

    /// Reloads the EL2 physical timer for a guest-specified budget.
    fn timer_reload_us(&self, micros: u32) -> (u64, u64) {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: called by `hv-core` at EL2 with the timer accessible.
        unsafe {
            timer::reload_us(micros)
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            let _ = micros;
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

    fn counter_freq(&self) -> u64 {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: CNTFRQ_EL0 is always readable at EL2.
        unsafe {
            timer::cntfrq_public()
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            0
        }
    }

    /// Drains at most one raw external command from the QEMU fixture control
    /// area (ADR-018). Product validation/reset/status stay in `hv-core`.
    fn poll_platform_command(&self) -> Option<murus_hv_core::lifecycle::PlatformCommand> {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: called at EL2 from a scheduling safe point.
        unsafe {
            fixture::poll(fixture::platform_core(), &generated::MURUS_CONFIG)
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            None
        }
    }

    /// Records a VM lifecycle event in the QEMU fixture status area.
    fn publish_vm_state(&self, event: murus_hv_core::lifecycle::VmStateEvent) {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: called at EL2; the status area is fixture memory.
        unsafe {
            fixture::publish(event);
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            let _ = event;
        }
    }

    /// Bounded idle wait: arm the physical timer for one 1 ms quantum, then
    /// WFI. This lets an idle core observe a later platform command without a
    /// busy loop while no VM is runnable.
    fn wait_for_idle(&self) {
        #[cfg(target_arch = "aarch64")]
        {
            let _ = self.timer_reload_us(1000);
            // SAFETY: WFI at EL2 with no architectural state preconditions.
            unsafe {
                core::arch::asm!("wfi", options(nomem, nostack, preserves_flags));
            }
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            core::hint::spin_loop();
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

/// Issues a PSCI `CPU_ON` (SMC64, function ID `0xC400_0003`) for `target_mpidr`.
///
/// # Safety
/// Called at EL2 by the primary core during boot with a valid entry address.
#[cfg(target_arch = "aarch64")]
unsafe fn psci_cpu_on(target_mpidr: u64, entry: u64, context_id: u64) -> u64 {
    let ret: u64;
    unsafe {
        core::arch::asm!(
            "smc #0",
            inout("x0") 0xC400_0003u64 => ret,
            in("x1") target_mpidr,
            in("x2") entry,
            in("x3") context_id,
            options(nomem, nostack),
        );
    }
    ret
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
