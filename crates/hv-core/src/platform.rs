// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Platform abstraction ([`Platform`]).
//!
//! `hv-core` knows no board-level details; the platform crate
//! (`murus-platform-qemu-virt`) implements [`Platform`], injecting the UART,
//! GIC, timer and the validated configuration into the core.

/// Physical EL2 interrupt classes returned by [`Platform::on_el2_irq`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum El2Irq {
    /// The EL2 physical timer (CNTHP PPI 26): time to switch VMs.
    Timer,
    /// The GIC virtualization maintenance interrupt (PPI 25).
    Maintenance,
    /// A routable shared peripheral interrupt (INTID >= 32), forwarded to the
    /// owning VM as a virtual Group 1 IRQ (M4: host PCIe legacy INTx).
    Spi(u32),
    /// Spurious or currently ignored interrupt.
    Spurious,
}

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

    /// Non-blocking read of one byte from the host console backend (UART1).
    ///
    /// The default implementation has no input device. Platforms that provide
    /// a multiplexed interactive console override this; the core polls it from
    /// the EL2 timer path and feeds the focused VM's virtual PL011 RX FIFO.
    fn console_read(&self) -> Option<u8> {
        None
    }

    /// Writes a mux/control message to the interactive console backend.
    ///
    /// Defaults to the platform log console; QEMU writes it to UART1 so users
    /// attached to the guest console see focus/pause messages.
    fn console_write(&self, s: &str) {
        self.puts(s);
    }

    /// Pauses or resumes guest UART log output for the interactive console.
    ///
    /// Hypervisor EL2 logs are not affected. Defaults to a no-op for platforms
    /// without a mux.
    fn set_log_paused(&self, _paused: bool) {}

    /// Selects the interactive-console focus (0 = log-only, N = VM N-1).
    /// Platforms that do not implement a guest console mux ignore this.
    fn set_console_focus(&self, _focus: u8) {}

    /// Counts bytes dropped from any bounded console output queue.
    ///
    /// The QEMU platform overrides this for the single-UART TX ring (ADR-016);
    /// dual-UART platforms keep the zero default.
    fn console_output_dropped(&self) -> u64 {
        0
    }

    /// Initializes the physical interrupt subsystem on CPU0 (GIC distributor,
    /// CPU0 redistributor) and the EL2 physical timer (CNTHP, 1 ms).
    ///
    /// Must be called after the EL2 system registers are configured.
    fn init_interrupts(&self);

    /// Initializes the per-core interrupt state on `core`: the GICv3
    /// redistributor (`GICR_BASE + core * 0x20000`), its CPU interface, the
    /// EL2 physical timer PPI, and the CNTHP timer.
    ///
    /// Called on every secondary core after PSCI `CPU_ON` (and may also be
    /// called for CPU0). The distributor is initialized once by
    /// [`init_interrupts`](Self::init_interrupts).
    fn init_core_interrupts(&self, core: usize);

    /// Powers on secondary `core` via the platform PSCI conduit and starts it
    /// at `entry` (physical address, EL2) with `context_id = core`.
    ///
    /// Returns the PSCI status (0 on success). Used only by the primary core
    /// during SMP boot.
    fn start_secondary(&self, core: usize, entry: u64) -> i64;

    /// Handles one EL2 physical IRQ: acknowledges and EOIs the GIC interrupt
    /// and classifies it for the core.
    ///
    /// [`El2Irq::Timer`] switches VMs and reloads the EL2 timer;
    /// [`El2Irq::Maintenance`] services the vGIC maintenance path and resumes
    /// the same guest; [`El2Irq::Spurious`] resumes the same guest.
    fn on_el2_irq(&self) -> El2Irq;

    /// Enables (or re-enables) and routes a shared peripheral interrupt to
    /// `core`. Used when a host INTx line is forwarded to a VM: the physical
    /// line is disabled while the guest handles the virtual interrupt and
    /// re-enabled after the guest completes it.
    fn gic_enable_spi(&self, _intid: u32, _core: usize) {}

    /// Disables a shared peripheral interrupt in the physical distributor.
    /// Used to deactivate a forwarded host INTx line before injecting its
    /// virtual counterpart, so an active physical interrupt cannot block the
    /// vGIC maintenance PPI.
    fn gic_disable_spi(&self, _intid: u32) {}

    /// Reloads the EL2 physical timer for the next 1 ms quantum and returns the
    /// physical counter (`CNTPCT_EL0`) before and after the reload.
    ///
    /// The core calls this on **every** context switch — timer-driven, hypercall
    /// yield, or fault-isolation — so each VM always receives a full quantum
    /// (N-7). The timer reload is deliberately the last step before ERET so the
    /// quantum is measured from now and is not shortened by EL2-side printing.
    fn timer_reload(&self) -> (u64, u64);

    /// Reloads the EL2 physical timer for a `micros`-microsecond quantum.
    ///
    /// M5 TDM schedules one configured budget per slot; the default keeps the
    /// M2 1 ms quantum for implementations that do not support finer budgets.
    fn timer_reload_us(&self, _micros: u32) -> (u64, u64) {
        self.timer_reload()
    }

    /// Reads the physical counter (`CNTPCT_EL0`), used for switch-log
    /// observability (N-7).
    fn read_cntpct(&self) -> u64;

    /// Returns `CNTFRQ_EL0` (counter ticks per second), or 0 if unavailable.
    fn counter_freq(&self) -> u64 {
        0
    }

    /// Polls the platform event channel for one external single-VM command
    /// (ADR-018 EVOLUTION).
    ///
    /// The platform only transports the raw command fields; EL2 validates the
    /// action, target, static allow-list, sequence number and target state.
    /// Implementations must be non-blocking and bounded. The default has no
    /// event channel and returns `None`, preserving existing platforms.
    fn poll_platform_command(&self) -> Option<crate::lifecycle::PlatformCommand> {
        None
    }

    /// Publishes one VM lifecycle state event to the platform status channel.
    ///
    /// The platform records the event where its status interface exposes it
    /// (the QEMU fixture stores it in a non-guest-mapped status area); EL2 also
    /// logs the same transition. Implementations must be bounded and must not
    /// map the status area into any guest stage-2 table. The default is a
    /// no-op for platforms without a status channel.
    fn publish_vm_state(&self, _event: crate::lifecycle::VmStateEvent) {}

    /// Waits for the next platform or timer event while no VM is runnable.
    ///
    /// Used only by the EL2 idle loop. The default executes `WFI` on AArch64;
    /// platforms whose event channel is memory-polled may override this with a
    /// short bounded wait. The core re-polls the platform command channel after
    /// every return, so a halted VM can be restarted while the core is idle.
    fn wait_for_idle(&self) {
        #[cfg(target_arch = "aarch64")]
        // SAFETY: WFI is unprivileged and valid in this EL2 idle path; a
        // pending physical interrupt wakes the core without changing state.
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack, preserves_flags));
        }
    }

    /// Deterministic exit: ends QEMU via the semihosting `SYS_EXIT` call in
    /// test builds, or `PSCI SYSTEM_OFF`/`SYSTEM_RESET` in production builds.
    fn exit(&self, status: u64) -> !;
}
