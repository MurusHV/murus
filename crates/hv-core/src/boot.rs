// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Boot orchestration and trap handling (aarch64-only, the `unsafe` core).
//!
//! [`run`] installs the vector table, configures EL2, builds one stage-2 table
//! and boots every VM described by the embedded configuration. With
//! `config.smp`, secondary CPUs are released via PSCI `CPU_ON` (SMC conduit)
//! after all global state is built; each core owns its stack, GIC
//! redistributor, CNTHP timer and scheduler. Control flow is trap-driven
//! afterwards via [`hv_sync_handler`] / [`hv_irq_handler`].

use crate::arch;
use crate::config::{self, ConfigError, VmKind};
const FDT_MAX_SIZE: usize = 8192;
use crate::image;
use crate::lifecycle::{
    evaluate_command, CommandDecision, VmLifecycleState, VmStateEvent, VmStateReason,
};
use crate::partition::Access;
use crate::platform::{El2Irq, Platform};
use crate::scheduler::Scheduler;
use crate::smmu;
use crate::stage2::{Stage2Builder, Stage2Region, MAX_REGIONS, STAGE2_SIZE};
use crate::vgic_mmio::{GicState, GIC_DIST_BASE, GIC_DIST_SIZE, GIC_REDIST_BASE, GIC_REDIST_SIZE};
use crate::vm::{GuestContext, Vm, VmId};
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// Magic written at the start of every guest boot descriptor.
pub const BOOT_INFO_MAGIC: u64 = 0x4D55_5255_535F_5631;
/// Number of bytes EL2 writes in the guest boot descriptor (the legacy
/// fields plus the static IPC endpoint table). The configuration validator
/// still reserves a whole page.
pub const BOOT_INFO_SIZE: u64 = crate::ipc::IPC_DESCRIPTOR_BYTES as u64;
/// Offset of the VM index field in the descriptor.
pub const BOOT_INFO_VM_INDEX: u64 = 8;
/// Offset of the counter address field in the descriptor.
pub const BOOT_INFO_COUNTER: u64 = 16;
/// Offset of the shared IPC region address field in the descriptor.
pub const BOOT_INFO_IPC: u64 = 24;
/// Offset of the virtual PL011 base address in the descriptor.
pub const BOOT_INFO_UART: u64 = 32;
/// Offset of the guest stack top in the descriptor.
pub const BOOT_INFO_STACK: u64 = 40;
/// 2 MiB block/window size used to map trapped device windows.
const BLOCK_2M: u64 = 0x20_0000;
/// Number of simultaneously supported VMs.
const MAX_VMS: usize = config::MAX_VMS;

/// Serializes multi-call hypervisor log lines across cores.
static LOG_LOCK: AtomicBool = AtomicBool::new(false);

fn log_lock() {
    while LOG_LOCK.swap(true, Ordering::Acquire) {
        core::hint::spin_loop();
    }
}

fn log_unlock() {
    LOG_LOCK.store(false, Ordering::Release);
}
/// Number of physical CPUs the hypervisor can run on (QEMU `-smp 4`).
const MAX_PCPUS: usize = config::MAX_PCPUS;

/// Global hypervisor state (initialized once by the primary core before any
/// secondary is released; immutable thereafter except per-VM `halted`/context
/// fields, which are only mutated by the VM's owning core).
struct Hypervisor {
    /// Configured VMs, indexed by [`VmId::index`].
    vms: [Option<Vm>; MAX_VMS],
    /// The platform (injected by the platform crate, `'static`).
    platform: &'static dyn Platform,
}

static mut HV: MaybeUninit<Hypervisor> = MaybeUninit::uninit();

/// 4 KiB-aligned stage-2 table pool.
#[repr(align(4096))]
#[derive(Clone, Copy)]
struct Stage2Table([u8; STAGE2_SIZE]);

/// Per-VM stage-2 table pools, indexed by VM index.
static mut VM_STAGE2: [Stage2Table; MAX_VMS] = [Stage2Table([0; STAGE2_SIZE]); MAX_VMS];

/// Post-lock stage-2 table of the SMMU owner VM: the host PCIe windows
/// are mapped read-write and the SMMUv3 MMIO window is mapped [`Access::None`].
/// Built once at boot from the same regions as the shim table plus PCIe.
#[link_section = ".stage2_locked"]
static mut SMMU_LOCKED_STAGE2: Stage2Table = Stage2Table([0; STAGE2_SIZE]);

/// Set once EL2 has audited and locked the SMMU (post-lock probe enabled).
static SMMU_LOCKED: AtomicBool = AtomicBool::new(false);
/// CNTPCT when the shim window was entered (evidence: window length).
static SMMU_WINDOW_START: AtomicU64 = AtomicU64::new(0);

/// Set once the post-lock write probe has been handled and the owner VM has
/// been switched to Linux. Further faults in the SMMU window are guest faults.
static SMMU_PROBE_DONE: AtomicBool = AtomicBool::new(false);

/// Read-only SMMUv3 identification registers captured before any guest runs.
static mut SMMU_ID_SNAPSHOT: [u32; smmu::ID_REGISTER_COUNT] = [0; smmu::ID_REGISTER_COUNT];

/// Complete audited register snapshot taken at lock time, compared after the
/// post-lock write probe to prove the SMMU state did not change.
static mut SMMU_LOCKED_REGS: [u32; smmu::AUDIT_REGISTER_COUNT] = [0; smmu::AUDIT_REGISTER_COUNT];

/// Per-core schedulers (each core writes only its own element).
static mut SCHEDULERS: [Scheduler; MAX_PCPUS] = [Scheduler::new(0); MAX_PCPUS];

/// Per-core `(before, after)` samples of the most recent timer reload.
static mut LAST_RELOAD: [(u64, u64); MAX_PCPUS] = [(0, 0); MAX_PCPUS];

/// Per-vCPU vGIC software overflow queues (ADR-017 INV-7). Kept out of `Vm`
/// so the queues live in `.bss` zero-initialized by the loader, avoiding NEON
/// zeroing code at EL2 where FP/SIMD is trapped. Each vCPU owns its own queue
/// and list-register state; a queued interrupt is never delivered to a
/// different vCPU of the same VM.
static mut VGIC_PENDING: [[crate::vgic::PendingQueue; config::MAX_VCPUS_PER_VM]; MAX_VMS] =
    [[crate::vgic::PendingQueue::new(); config::MAX_VCPUS_PER_VM]; MAX_VMS];

/// Returns the overflow queue of `(vm, vcpu)`.
///
/// # Safety
/// `vm < MAX_VMS`, `vcpu < MAX_VCPUS_PER_VM`, and called on the core that
/// owns the VM.
unsafe fn pending_ptr(vm: usize, vcpu: u8) -> *mut crate::vgic::PendingQueue {
    unsafe {
        core::ptr::addr_of_mut!(VGIC_PENDING[0][0])
            .cast::<crate::vgic::PendingQueue>()
            .add(vm * config::MAX_VCPUS_PER_VM + vcpu as usize)
    }
}

/// Returns the vCPU that owns `intid` in VM `id`, falling back to `fallback`
/// when no route names the interrupt (for example the virtual timer PPI or a
/// per-vCPU local interrupt).
fn irq_target_vcpu(id: VmId, intid: u32, fallback: u8) -> u8 {
    // SAFETY: `platform()` is installed before any trap and leaves for boot.
    let config = unsafe { platform() }.config();
    config
        .irq_routes
        .iter()
        .find(|route| route.vm as usize == id.index() && route.intid == intid)
        .map_or(fallback, |route| route.vcpu)
}

/// Returns the injection priority for `intid` on `(id, vcpu)`.
///
/// Linux guests configure priorities through GICD/GICR; bare-metal guests do
/// not and keep the architectural default (0xA0). The priority is taken from
/// the target vCPU's state, never from the currently running vCPU.
fn irq_priority(id: VmId, vcpu: u8, intid: u32) -> u8 {
    // SAFETY: `platform()` is installed before any trap and leaves for boot.
    let config = unsafe { platform() }.config();
    if config.vms[id.index()].kind != VmKind::Linux {
        return crate::vgic::DEFAULT_PRIORITY;
    }
    // SAFETY: `id` is a valid VM index and its GIC state lives for the VM.
    unsafe { (*gic_state_ptr(id.index())).priority(vcpu as usize, intid) }
}

/// Queues `intid` on `(id, vcpu)` with its priority snapshot, counting an
/// overflow instead of dropping silently. Returns false when the queue is full.
///
/// # Safety
/// Called at EL2 with a valid VM index.
unsafe fn queue_irq(id: VmId, vcpu: u8, intid: u32) -> bool {
    let priority = irq_priority(id, vcpu, intid);
    // SAFETY: `pending_ptr` requires a bounded VM/vCPU pair.
    let queued = unsafe { (*pending_ptr(id.index(), vcpu)).push(intid, priority) };
    if !queued {
        // Never drop silently: the test scenarios assert that this line does
        // not appear with a non-zero count and that the guest sees
        // `[irq] overflow count=0`.
        let count = unsafe { (*pending_ptr(id.index(), vcpu)).overflow_count() };
        let p = unsafe { platform() };
        log_lock();
        p.puts("[irq] overflow count=");
        put_dec(p, count as u64);
        p.putc(b'\n');
        log_unlock();
    }
    queued
}

/// Per-VM emulated GICv3 distributor/redistributor state. Only Linux guests
/// traverse the trapped GICD/GICR windows; the array is BSS zero-initialized
/// and each element is mutated only by its owning core.
static mut GIC_STATES: [GicState; MAX_VMS] = [const { GicState::new() }; MAX_VMS];

/// Returns the emulated GIC state of VM `index`.
///
/// # Safety
/// `index < MAX_VMS` and called on the core that owns the VM.
unsafe fn gic_state_ptr(index: usize) -> *mut GicState {
    unsafe {
        core::ptr::addr_of_mut!(GIC_STATES)
            .cast::<GicState>()
            .add(index)
    }
}

/// Interactive console mux state (UART1 input -> focused Linux/BareMetal VM).
const CONSOLE_RX_SIZE: usize = 256;
static mut CONSOLE_RX: [[u8; CONSOLE_RX_SIZE]; MAX_VMS] = [[0; CONSOLE_RX_SIZE]; MAX_VMS];
static mut CONSOLE_RX_HEAD: [usize; MAX_VMS] = [0; MAX_VMS];
static mut CONSOLE_RX_TAIL: [usize; MAX_VMS] = [0; MAX_VMS];
static mut CONSOLE_RX_COUNT: [usize; MAX_VMS] = [0; MAX_VMS];
static mut CONSOLE_RX_IMSC: [u32; MAX_VMS] = [0; MAX_VMS];
/// Whether a virtual UART IRQ has already been injected for queued data.
static mut CONSOLE_RX_NOTIFIED: [bool; MAX_VMS] = [false; MAX_VMS];
/// 0 = log-only, 1..=MAX_VMS = VM index+1.
static mut CONSOLE_FOCUS: u8 = 0;
/// Escape-prefix state: 0 idle, 1 prefix seen.
static mut CONSOLE_ESCAPE_STATE: u8 = 0;
static mut CONSOLE_PAUSED: bool = false;
static mut CONSOLE_DROPPED: [u64; MAX_VMS] = [0; MAX_VMS];
static CONSOLE_LOCK: AtomicBool = AtomicBool::new(false);

fn console_lock() {
    while CONSOLE_LOCK.swap(true, Ordering::Acquire) {
        core::hint::spin_loop();
    }
}
fn console_unlock() {
    CONSOLE_LOCK.store(false, Ordering::Release);
}

/// Push one byte into `vm`'s RX FIFO. Caller holds `CONSOLE_LOCK`.
/// # Safety
/// Caller holds [`CONSOLE_LOCK`] and `vm < MAX_VMS`.
unsafe fn console_rx_push_locked(vm: usize, byte: u8) {
    unsafe {
        if CONSOLE_RX_COUNT[vm] >= CONSOLE_RX_SIZE {
            CONSOLE_DROPPED[vm] = CONSOLE_DROPPED[vm].wrapping_add(1);
            return;
        }
        let tail = CONSOLE_RX_TAIL[vm];
        CONSOLE_RX[vm][tail] = byte;
        CONSOLE_RX_TAIL[vm] = (tail + 1) % CONSOLE_RX_SIZE;
        CONSOLE_RX_COUNT[vm] += 1;
    }
}

/// Writes a decimal number to the interactive console without allocating.
fn console_write_dec(p: &dyn Platform, mut value: u64) {
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    if value == 0 {
        p.console_write("0");
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    while value > 0 {
        i -= 1;
        buf[i] = (value % 10) as u8;
        value /= 10;
    }
    while i < buf.len() {
        p.console_write(DIGITS[buf[i] as usize]);
        i += 1;
    }
}

/// Writes a two-digit lowercase hex byte to the interactive console.
fn console_write_byte_hex(p: &dyn Platform, byte: u8) {
    const HEX: [&str; 16] = [
        "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "a", "b", "c", "d", "e", "f",
    ];
    p.console_write(HEX[(byte >> 4) as usize]);
    p.console_write(HEX[(byte & 0x0f) as usize]);
}

/// Writes `prefix=<key name> (0x<byte>)` to the boot/log UART.
fn log_console_prefix(p: &dyn Platform) {
    const HEX: [u8; 16] = *b"0123456789abcdef";
    let escape = p.config().console_escape;
    p.puts("prefix=");
    p.puts(crate::config::console_escape_name(escape));
    p.puts(" (0x");
    p.putc(HEX[(escape >> 4) as usize]);
    p.putc(HEX[(escape & 0x0f) as usize]);
    p.puts(")");
}

/// Writes `prefix=<key name> (0x<byte>)` for the currently configured prefix.
fn console_write_prefix(p: &dyn Platform) {
    let escape = p.config().console_escape;
    p.console_write("prefix=");
    p.console_write(crate::config::console_escape_name(escape));
    p.console_write(" (0x");
    console_write_byte_hex(p, escape);
    p.console_write(")");
}

fn console_focus_message(p: &dyn Platform, focus: u8) {
    p.console_write("[murus-console] focus=");
    if focus == 0 {
        p.console_write("log-only");
    } else if let Some(vm) = p.config().vms.get((focus - 1) as usize) {
        p.console_write(vm.name);
    } else {
        p.console_write("invalid");
    }
    p.console_write(" ");
    console_write_prefix(p);
    p.console_write("\n");
}

/// Prints per-VM RX drop counters and the single-UART TX ring drop counter.
fn console_status(p: &dyn Platform) {
    for (index, vm) in p.config().vms.iter().enumerate() {
        p.console_write("[murus-console] rx-dropped ");
        p.console_write(vm.name);
        p.console_write("=");
        // SAFETY: config validation bounds `vms.len()` to MAX_VMS, the array
        // length, and this function runs on the boot CPU.
        console_write_dec(p, unsafe { CONSOLE_DROPPED[index] });
        p.console_write("\n");
    }
    p.console_write("[murus-console] tx-dropped=");
    console_write_dec(p, p.console_output_dropped());
    p.console_write("\n");
}

fn console_help(p: &dyn Platform) {
    let escape = p.config().console_escape;
    let name = crate::config::console_escape_name(escape);
    p.console_write("[murus-console] ");
    console_write_prefix(p);
    p.console_write(": ");
    p.console_write(name);
    p.console_write(" 0=log-only  1..n=focus VM  p=pause guest UART logs  ?=help  ");
    p.console_write(name);
    p.console_write(" ");
    p.console_write(name);
    p.console_write("=literal prefix\n");
    console_status(p);
}

/// Route one byte from the host console. Caller holds `CONSOLE_LOCK`.
/// # Safety
/// Caller holds [`CONSOLE_LOCK`]; `p` is the active platform.
unsafe fn console_feed_locked(p: &dyn Platform, byte: u8) {
    unsafe {
        let escape = p.config().console_escape;
        let name = crate::config::console_escape_name(escape);
        let vm_count = p.config().vms.len() as u8;
        if CONSOLE_ESCAPE_STATE != 0 {
            CONSOLE_ESCAPE_STATE = 0;
            if byte == escape {
                if CONSOLE_FOCUS > 0 && CONSOLE_FOCUS <= vm_count {
                    console_rx_push_locked((CONSOLE_FOCUS - 1) as usize, byte);
                }
            } else if byte == b'0' {
                CONSOLE_FOCUS = 0;
                p.set_console_focus(0);
                console_focus_message(p, 0);
            } else if (b'1'..=b'9').contains(&byte) {
                let index = (byte - b'1') as usize;
                if index < vm_count as usize {
                    CONSOLE_FOCUS = (index + 1) as u8;
                    p.set_console_focus(CONSOLE_FOCUS);
                    console_focus_message(p, CONSOLE_FOCUS);
                } else {
                    p.console_write("[murus-console] no such VM; press ");
                    p.console_write(name);
                    p.console_write(" ?\n");
                }
            } else if byte == b'p' {
                CONSOLE_PAUSED = !CONSOLE_PAUSED;
                p.set_log_paused(CONSOLE_PAUSED);
                p.console_write(if CONSOLE_PAUSED {
                    "[murus-console] guest UART logs paused\n"
                } else {
                    "[murus-console] guest UART logs resumed\n"
                });
            } else if byte == b'?' {
                console_help(p);
            } else {
                p.console_write("[murus-console] unknown command; press ");
                p.console_write(name);
                p.console_write(" ?\n");
            }
            return;
        }
        if byte == escape {
            CONSOLE_ESCAPE_STATE = 1;
            return;
        }
        if CONSOLE_FOCUS > 0 && CONSOLE_FOCUS <= vm_count {
            console_rx_push_locked((CONSOLE_FOCUS - 1) as usize, byte);
        }
    }
}

/// Poll up to 64 bytes from the host console and feed the mux. Called from EL2
/// timer IRQs on every core; the lock serializes cores and the UART driver.
///
/// # Safety
/// Called at EL2 after the platform is initialized.
/// # Safety
/// Caller is in the EL2 exception context with a valid platform reference.
unsafe fn console_poll(p: &dyn Platform) {
    unsafe {
        console_lock();
        for _ in 0..64 {
            match p.console_read() {
                Some(byte) => console_feed_locked(p, byte),
                None => break,
            }
        }
        console_unlock();
    }
}

/// Read one virtual PL011 register for VM `vm`, including the RX FIFO.
///
/// # Safety
/// `vm < MAX_VMS`; called from the EL2 data-abort handler.
/// # Safety
/// `vm < MAX_VMS`; caller holds [`CONSOLE_LOCK`].
unsafe fn console_uart_read(vm: usize, offset: u64) -> u64 {
    unsafe {
        console_lock();
        let value = match offset {
            0x00 => {
                if CONSOLE_RX_COUNT[vm] == 0 {
                    0
                } else {
                    let head = CONSOLE_RX_HEAD[vm];
                    let byte = CONSOLE_RX[vm][head];
                    CONSOLE_RX_HEAD[vm] = (head + 1) % CONSOLE_RX_SIZE;
                    CONSOLE_RX_COUNT[vm] -= 1;
                    if CONSOLE_RX_COUNT[vm] == 0 {
                        CONSOLE_RX_NOTIFIED[vm] = false;
                    }
                    byte as u64
                }
            }
            0x18 => {
                // TXFE is always set. With queued RX data RXFE is clear;
                // otherwise RXFE is set (no RXFF/TXFF/BUSY flags needed).
                if CONSOLE_RX_COUNT[vm] == 0 {
                    0x90
                } else {
                    0x80
                }
            }
            0x2c => 0x70,
            0x30 => 0x301,
            0x38 => CONSOLE_RX_IMSC[vm] as u64,
            0x3c => {
                if CONSOLE_RX_COUNT[vm] != 0 {
                    0x10
                } else {
                    0
                }
            }
            0x40 if CONSOLE_RX_COUNT[vm] != 0 && (CONSOLE_RX_IMSC[vm] & 0x10) != 0 => 0x10,
            0x40 => 0,
            _ => 0,
        };
        console_unlock();
        value
    }
}

/// Write one virtual PL011 register that affects RX interrupt state.
/// # Safety
/// `vm < MAX_VMS`; caller holds [`CONSOLE_LOCK`].
unsafe fn console_uart_write(vm: usize, offset: u64, value: u64) {
    unsafe {
        console_lock();
        if offset == 0x38 {
            // Only RXIM (bit 4) is emulated.
            CONSOLE_RX_IMSC[vm] = (value as u32) & 0x10;
            if CONSOLE_RX_IMSC[vm] == 0 {
                CONSOLE_RX_NOTIFIED[vm] = false;
            }
        }
        console_unlock();
    }
}

/// Inject the virtual UART IRQ for `id` if RX data is queued and unmasked.
///
/// # Safety
/// Must be called at EL2 for VM `id` before ERET.
/// # Safety
/// `id` names a configured VM and its GIC state is initialized.
unsafe fn console_inject_rx(id: VmId, vcpu: u8) {
    unsafe {
        let index = id.index();
        console_lock();
        let need = CONSOLE_RX_COUNT[index] != 0
            && (CONSOLE_RX_IMSC[index] & 0x10) != 0
            && !CONSOLE_RX_NOTIFIED[index];
        if need {
            let cfg = &platform().config().vms[index];
            let target = irq_target_vcpu(id, cfg.uart_irq, vcpu);
            if target == vcpu
                && guest_irq_enabled_vcpu(id, target, cfg.uart_irq)
                && arch::sysregs::vgic_inject_virtual(
                    cfg.uart_irq,
                    irq_priority(id, target, cfg.uart_irq),
                )
            {
                CONSOLE_RX_NOTIFIED[index] = true;
            }
        }
        console_unlock();
    }
}

/// Set once any guest fault is observed; test runs turn this into exit code 4.
static FAULTED: AtomicBool = AtomicBool::new(false);
/// Last accepted external-restart sequence number (ADR-018).
static LAST_ACCEPTED_SEQ: AtomicU32 = AtomicU32::new(0);
/// VMs with an accepted external restart in progress (one bit per VM).
static RESTART_PENDING: AtomicU32 = AtomicU32::new(0);
/// Routed host SPIs whose virtual interrupt has been delivered and whose
/// physical line is masked until the guest EOIs it. Bit = route index in
/// `config.irq_routes` (all routes, preserving the INTx 35..38 behaviour).
static HOST_SPI_PENDING: AtomicU32 = AtomicU32::new(0);
/// Per-vCPU software SGI pending bits (INTID 0..15), set by trapped guest
/// `ICC_SGI1R_EL1` writes and drained when that vCPU is entered.
static SGI_PENDING: [[AtomicU32; config::MAX_VCPUS_PER_VM]; config::MAX_VMS] =
    [const { [const { AtomicU32::new(0) }; config::MAX_VCPUS_PER_VM] }; config::MAX_VMS];
/// Per-route delivery counters for the machine-checkable
/// `[irq] spi route vm=<name> intid=<n> count=<k>` marker. Capacity is the
/// compile-time host SPI route bound (`MAX_IRQ_ROUTES`), never dynamic.
static SPI_ROUTE_COUNTS: [AtomicU32; config::MAX_IRQ_ROUTES] =
    [const { AtomicU32::new(0) }; config::MAX_IRQ_ROUTES];

/// Emits the SPI route marker when the scenario's IRQ test hook is enabled.
fn log_spi_route(config: &crate::config::Config, route_index: usize, intid: u32) {
    if !config.irq_test || route_index >= config.irq_routes.len() {
        return;
    }
    let route = &config.irq_routes[route_index];
    let name = config.vms.get(route.vm as usize).map_or("?", |vm| vm.name);
    let count = SPI_ROUTE_COUNTS[route_index].fetch_add(1, Ordering::Relaxed) + 1;
    // SAFETY: `platform()` is installed before any trap and leaves for boot.
    let p = unsafe { platform() };
    log_lock();
    p.puts("[irq] spi route vm=");
    p.puts(name);
    p.puts(" intid=");
    put_dec(p, intid as u64);
    p.puts(" count=");
    put_dec(p, count as u64);
    p.putc(b'\n');
    log_unlock();
}

/// Emits the overflow marker with the total dropped-interrupt count of every
/// vCPU queue in `vm`. Called from the HVC #6 path, which every IRQ test runs.
///
/// # Safety
/// `vm` must be a valid VM index.
unsafe fn log_irq_overflow(vm: usize) {
    let config = unsafe { platform() }.config();
    if !config.irq_test {
        return;
    }
    let mut total = 0u32;
    for vcpu in 0..config::MAX_VCPUS_PER_VM {
        total = total.saturating_add(unsafe { (*pending_ptr(vm, vcpu as u8)).overflow_count() });
    }
    let p = unsafe { platform() };
    log_lock();
    p.puts("[irq] overflow count=");
    put_dec(p, total as u64);
    p.putc(b'\n');
    log_unlock();
}

/// Queues SGI `intid` for one vCPU of `vm`.
fn sgi_set(vm: usize, vcpu: u8, intid: u32) {
    if vm < config::MAX_VMS && (vcpu as usize) < config::MAX_VCPUS_PER_VM && intid < 16 {
        SGI_PENDING[vm][vcpu as usize].fetch_or(1u32 << intid, Ordering::Release);
    }
}

/// Delivers this vCPU's queued SGIs into free LRs; retains bits that could not
/// be injected yet (LR full or the guest has not enabled the SGI).
///
/// # Safety
/// Must be called at EL2 immediately before entering vCPU `vcpu` of `id`,
/// after its GIC state has been restored.
unsafe fn inject_sgi_if_needed(id: VmId, vcpu: u8) {
    let vm = id.index();
    if vm >= config::MAX_VMS || (vcpu as usize) >= config::MAX_VCPUS_PER_VM {
        return;
    }
    let bits = SGI_PENDING[vm][vcpu as usize].swap(0, Ordering::AcqRel);
    let mut keep = 0u32;
    for intid in 0..16u32 {
        if bits & (1u32 << intid) != 0 {
            let enabled = guest_irq_enabled_vcpu(id, vcpu, intid);
            let injected = enabled
                && unsafe {
                    arch::sysregs::vgic_inject_virtual(intid, irq_priority(id, vcpu, intid))
                };
            if !injected {
                keep |= 1u32 << intid;
            }
        }
    }
    if keep != 0 {
        SGI_PENDING[vm][vcpu as usize].fetch_or(keep, Ordering::Release);
    }
}

/// Per-core EL2 trap nesting depth.
///
/// A depth of 1 means a lower-EL trap handler is active; a deeper value means
/// an unexpected exception was taken while already at EL2 (nested trap). The
/// vector table does not reset SP_EL2 on EL2 exceptions, so the outer frame is
/// preserved; the nested handler only reports and exits, never returning.
static EL2_NESTING: [AtomicU32; config::MAX_PCPUS] =
    [const { AtomicU32::new(0) }; config::MAX_PCPUS];

/// Marks entry into an EL2 trap handler on the current core.
fn el2_nesting_enter() {
    // SAFETY: MPIDR_EL1 is readable at EL2; the QEMU virt topology uses
    // Aff0 < MAX_PCPUS.
    let core = unsafe { arch::sysregs::current_core() };
    if let Some(cell) = EL2_NESTING.get(core) {
        cell.fetch_add(1, Ordering::AcqRel);
    }
}

/// Marks exit from an EL2 trap handler on the current core (saturating at 0).
fn el2_nesting_leave() {
    // SAFETY: MPIDR_EL1 is readable at EL2; Aff0 < MAX_PCPUS on QEMU virt.
    let core = unsafe { arch::sysregs::current_core() };
    let Some(cell) = EL2_NESTING.get(core) else {
        return;
    };
    let mut current = cell.load(Ordering::Acquire);
    while current > 0 {
        match cell.compare_exchange_weak(current, current - 1, Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) => break,
            Err(next) => current = next,
        }
    }
}

/// Bitmask of cores that have at least one bound VM (set before secondaries run).
static TEST_ACTIVE: AtomicU32 = AtomicU32::new(0);
/// Bitmask of cores that reached the deterministic test round threshold.
static TEST_DONE: AtomicU32 = AtomicU32::new(0);

/// Returns the raw pointer to the global hypervisor state.
///
/// # Safety
/// [`run`] must have initialized `HV` in its `platform` field before the pointer
/// is dereferenced (called out per use).
unsafe fn hv_ptr() -> *mut Hypervisor {
    core::ptr::addr_of_mut!(HV).cast::<Hypervisor>()
}

/// Returns the platform reference stored in `HV`.
///
/// # Safety
/// Only valid after [`run`] has written the `platform` field.
pub(crate) unsafe fn platform() -> &'static dyn Platform {
    unsafe { *core::ptr::addr_of!((*hv_ptr()).platform) }
}

/// Returns a mutable pointer to VM `index`, or null if the slot is uninitialized.
///
/// # Safety
/// `index < MAX_VMS` and `HV` must be initialized.
unsafe fn vm_ptr(index: usize) -> *mut Vm {
    let slots = unsafe { core::ptr::addr_of_mut!((*hv_ptr()).vms).cast::<Option<Vm>>() };
    // SAFETY: index is in range by contract.
    match unsafe { &mut *slots.add(index) } {
        Some(vm) => vm as *mut Vm,
        None => core::ptr::null_mut(),
    }
}

/// Returns a shared reference to an initialized VM.
///
/// # Safety
/// `index` must refer to an initialized VM slot.
unsafe fn vm_ref(index: usize) -> &'static Vm {
    unsafe { &*vm_ptr(index) }
}

/// Resolve the legacy IPC descriptor fields for a bare-metal VM.
///
/// They advertise the VM's first endpoint, or the legacy per-VM IPC page with
/// a zero channel word (role 0) when the VM has no configured endpoint.
fn ipc_descriptor_fields(
    config: &crate::config::Config,
    index: usize,
    partition: &crate::partition::Partition,
) -> (u64, u64, u64) {
    crate::ipc::first_endpoint_fields(config.ipc, index, partition.ipc_addr())
}

/// Write the static endpoint table into the VM's descriptor page.
///
/// `descriptor_base == 0` means the VM has no descriptor page (Linux VMs
/// normally use the device tree instead) and is a no-op.
///
/// # Safety
/// Called at EL2 when `vm_cfg.descriptor_base` addresses this VM's reserved
/// descriptor page.
unsafe fn write_ipc_endpoint_table(config: &crate::config::Config, index: usize) {
    let vm_cfg = &config.vms[index];
    if vm_cfg.descriptor_base == 0 {
        return;
    }
    let desc = vm_cfg.descriptor_base as *mut u64;
    let (endpoints, count) = crate::ipc::endpoint_table(config.ipc, index);
    unsafe {
        core::ptr::write_volatile(
            desc.add(crate::ipc::IPC_ENDPOINT_COUNT_OFFSET / 8),
            count as u64,
        );
        for (slot, endpoint) in endpoints.iter().take(count).enumerate() {
            let word =
                (crate::ipc::IPC_ENDPOINT_TABLE_OFFSET + slot * crate::ipc::IPC_ENDPOINT_BYTES) / 8;
            core::ptr::write_volatile(desc.add(word), endpoint.ring_base);
            core::ptr::write_volatile(desc.add(word + 1), endpoint.channel_and_role);
            core::ptr::write_volatile(desc.add(word + 2), endpoint.irq);
        }
    }
}

/// Returns whether VM `index` has halted via PSCI CPU_OFF/SYSTEM_OFF.
pub(crate) fn vm_is_halted(index: usize) -> bool {
    if index >= MAX_VMS {
        return true;
    }
    // SAFETY: `index < MAX_VMS`; `vm_ptr` returns null for an unused slot.
    unsafe {
        let vm = vm_ptr(index);
        vm.is_null() || (*vm).halted
    }
}

/// Returns whether `(index, vcpu)` is halted or not yet started.
pub(crate) fn vm_vcpu_is_halted(index: usize, vcpu: u8) -> bool {
    if index >= MAX_VMS || (vcpu as usize) >= config::MAX_VCPUS_PER_VM {
        return true;
    }
    // SAFETY: `index < MAX_VMS`; `vm_ptr` returns null for an unused slot.
    unsafe {
        let vm = vm_ptr(index);
        vm.is_null() || (*vm).halted || (*vm).vcpu_halted & (1u8 << vcpu) != 0
    }
}

/// Returns a mutable pointer to core `core`'s scheduler.
///
/// # Safety
/// `core < MAX_PCPUS`; called on the owning core after boot initialization.
unsafe fn sched_ptr(core: usize) -> *mut Scheduler {
    unsafe {
        core::ptr::addr_of_mut!(SCHEDULERS)
            .cast::<Scheduler>()
            .add(core)
    }
}

/// Returns a shared reference to core `core`'s scheduler.
///
/// # Safety
/// Same as [`sched_ptr`]; used only on the owning core.
unsafe fn sched_ref(core: usize) -> &'static Scheduler {
    unsafe { &*sched_ptr(core) }
}

/// Returns a mutable pointer to core `core`'s last timer reload samples.
///
/// # Safety
/// `core < MAX_PCPUS`; used only on the owning core.
unsafe fn last_reload_ptr(core: usize) -> *mut (u64, u64) {
    unsafe {
        core::ptr::addr_of_mut!(LAST_RELOAD)
            .cast::<(u64, u64)>()
            .add(core)
    }
}

/// Reports a configuration validation failure and terminates deterministically.
fn config_failure(platform: &dyn Platform, err: ConfigError) -> ! {
    platform.puts("[Murus] config error code=");
    put_hex(platform, err.code.as_u16() as u64);
    platform.puts(" index=");
    put_dec(platform, err.index as u64);
    platform.putc(b'\n');
    platform.exit(6)
}

/// Reports a staging image validation failure and terminates deterministically.
fn image_failure(platform: &dyn Platform, code: u16, index: usize) -> ! {
    platform.puts("[Murus] config error code=");
    put_hex(platform, code as u64);
    platform.puts(" index=");
    put_dec(platform, index as u64);
    platform.putc(b'\n');
    platform.exit(6)
}

/// Validates a staged image and checks its payload placement against the
/// destination partition. Returns the payload bytes already copied only in the
/// loading variant.
///
/// # Safety
/// `source` must describe readable EL2 staging memory; the destination range
/// is only touched by the loading variant and must be writable EL2 memory.
unsafe fn validate_staged_image(
    source: &image::ImageSource,
    partition_base: u64,
    partition_size: u64,
    load_offset: u64,
    tail_reserve: u64,
    descriptor: Option<u64>,
) -> Result<image::ImageInfo, u16> {
    let info = unsafe { image::validate(source) }.map_err(|e| e.as_u16())?;
    if tail_reserve > partition_size {
        return Err(config::ErrorCode::ImageTooLarge.as_u16());
    }
    let Some(load_end) = load_offset.checked_add(info.payload_len) else {
        return Err(config::ErrorCode::ImageTooLarge.as_u16());
    };
    if load_end > partition_size - tail_reserve
        || info.payload_len > image::IMAGE_MAX_PAYLOAD as u64
    {
        return Err(config::ErrorCode::ImageTooLarge.as_u16());
    }
    if let Some(desc) = descriptor {
        let Some(payload_start) = partition_base.checked_add(load_offset) else {
            return Err(config::ErrorCode::ImageTooLarge.as_u16());
        };
        let Some(payload_end) = payload_start.checked_add(info.payload_len) else {
            return Err(config::ErrorCode::ImageTooLarge.as_u16());
        };
        let Some(desc_end) = desc.checked_add(config::PAGE_SIZE) else {
            return Err(config::ErrorCode::Descriptor.as_u16());
        };
        if payload_start < desc_end && desc < payload_end {
            return Err(config::ErrorCode::Descriptor.as_u16());
        }
    }
    Ok(info)
}

/// Validates a staged image and copies its payload into its partition.
///
/// # Safety
/// See [`validate_staged_image`]; the destination partition range must be
/// writable EL2 memory.
unsafe fn load_staged_image(
    source: &image::ImageSource,
    partition_base: u64,
    partition_size: u64,
    load_offset: u64,
    tail_reserve: u64,
    descriptor: Option<u64>,
) -> Result<u64, u16> {
    let info = unsafe {
        validate_staged_image(
            source,
            partition_base,
            partition_size,
            load_offset,
            tail_reserve,
            descriptor,
        )
    }?;
    let Some(dest) = partition_base.checked_add(load_offset) else {
        return Err(config::ErrorCode::ImageTooLarge.as_u16());
    };
    // SAFETY: the helper above validated the payload range and the caller
    // guarantees that partition memory is writable EL2 memory.
    unsafe {
        core::ptr::copy_nonoverlapping(
            info.payload_addr as *const u8,
            dest as *mut u8,
            info.payload_len as usize,
        );
    }
    Ok(info.payload_len)
}

/// Validates a VM's staged image against its partition layout.
///
/// # Safety
/// The configured staging source must be readable EL2 memory.
unsafe fn validate_vm_image(vm_cfg: &config::VmConfig) -> Result<image::ImageInfo, u16> {
    let partition = vm_cfg.partition();
    let linux = vm_cfg.kind == VmKind::Linux;
    let descriptor = if linux {
        None
    } else {
        Some(vm_cfg.descriptor_base)
    };
    let tail_reserve = if linux { FDT_MAX_SIZE as u64 } else { 0 };
    unsafe {
        validate_staged_image(
            &vm_cfg.image,
            partition.base,
            partition.size,
            vm_cfg.load_offset,
            tail_reserve,
            descriptor,
        )
    }
}

/// Validates and copies a VM's staged image into its partition.
///
/// # Safety
/// The configured staging source must be readable and the partition writable
/// EL2 memory.
unsafe fn load_vm_image(vm_cfg: &config::VmConfig) -> Result<u64, u16> {
    let partition = vm_cfg.partition();
    let linux = vm_cfg.kind == VmKind::Linux;
    let descriptor = if linux {
        None
    } else {
        Some(vm_cfg.descriptor_base)
    };
    let tail_reserve = if linux { FDT_MAX_SIZE as u64 } else { 0 };
    unsafe {
        load_staged_image(
            &vm_cfg.image,
            partition.base,
            partition.size,
            vm_cfg.load_offset,
            tail_reserve,
            descriptor,
        )
    }
}

/// Validates the SMMU shim's staged image against its owner partition.
///
/// # Safety
/// The configured staging source must be readable EL2 memory.
unsafe fn validate_shim_image(
    shim: &config::ShimConfig,
    owner: &config::VmConfig,
) -> Result<image::ImageInfo, u16> {
    let partition = owner.partition();
    unsafe {
        validate_staged_image(
            &shim.image,
            partition.base,
            partition.size,
            shim.load_offset,
            FDT_MAX_SIZE as u64,
            Some(owner.descriptor_base),
        )
    }
}

/// Validates and copies the SMMU shim's staged image into its owner partition.
///
/// # Safety
/// The configured staging source must be readable and the owner partition
/// writable EL2 memory.
unsafe fn load_shim_image(shim: &config::ShimConfig, owner: &config::VmConfig) -> Result<u64, u16> {
    let partition = owner.partition();
    unsafe {
        load_staged_image(
            &shim.image,
            partition.base,
            partition.size,
            shim.load_offset,
            FDT_MAX_SIZE as u64,
            Some(owner.descriptor_base),
        )
    }
}

/// Boots the hypervisor from the platform-provided configuration.
///
/// # Safety
/// Must run at EL2, exactly once (called by the primary core's
/// `murus_platform_run` after it has confirmed EL2).
///
/// # Panics
/// Panics only on an internal invariant violation.
///
/// # Examples
///
/// No runnable example (AArch64-only, never returns); exercised by
/// `make test-run` under QEMU.
pub unsafe fn run(platform: &'static dyn Platform) -> ! {
    platform.puts("[Murus] Type-1 hypervisor booting\n");
    platform.puts("[Murus] running at EL2 on aarch64\n");

    // 1. Vector table + EL2 system registers on the primary core.
    unsafe {
        arch::vectors::install();
        arch::sysregs::configure_el2();
    }

    let config = platform.config();
    if let Err(err) = config::validate(config) {
        config_failure(platform, err);
    }
    if config.vms.is_empty() || config.vms.len() > MAX_VMS {
        platform.puts("[Murus] config error: invalid vm count\n");
        platform.exit(6);
    }

    // Capture the read-only SMMUv3 identification registers before any
    // guest can run. The audit requires them to remain unchanged.
    if let Some(smmu_cfg) = config.smmu {
        unsafe {
            smmu_enumerate(platform, smmu_cfg, true);
        }
    }

    // Virtio register pages must be initialized before any stage-2 table is
    // built, because those tables map the backing page physical address.
    unsafe { crate::virtio::init(config) };
    for ch in config.ipc {
        unsafe { core::ptr::write_bytes(ch.base as *mut u8, 0, crate::ipc::IPC_MAP_BYTES) };
    }
    let service_index = config
        .vms
        .iter()
        .position(|vm| vm.kind == VmKind::Linux && vm.name == "service");

    platform.puts("[Murus] config name=\"");
    platform.puts(config.name);
    platform.puts("\" hash=");
    put_hex(platform, config.hash);
    platform.puts(" vms=");
    put_dec(platform, config.vms.len() as u64);
    platform.puts(" smp=");
    platform.putc(if config.smp { b'1' } else { b'0' });
    platform.putc(b'\n');
    if config.console_shell || config.single_uart {
        platform.puts("[murus-console] escape ");
        log_console_prefix(platform);
        platform.puts(if config.single_uart {
            " single-uart\n"
        } else {
            " dual-uart\n"
        });
    }

    // Initialize the global state field-by-field with volatile writes. A
    // `[None; MAX_VMS]` local makes LLVM lower the zeroing to NEON stores,
    // which would fault at EL2 once CPTR_EL2.TFP traps FP/SIMD.
    let hv = unsafe { hv_ptr() };
    unsafe {
        let vms = core::ptr::addr_of_mut!((*hv).vms).cast::<Option<Vm>>();
        for i in 0..MAX_VMS {
            core::ptr::write_volatile(vms.add(i), None);
        }
        core::ptr::write_volatile(core::ptr::addr_of_mut!((*hv).platform), platform);
    }

    // 2. Per-core schedulers: with smp=false all VMs run on core 0;
    // with smp=true each VM is bound to its configured pCPU.
    let vm_count = config.vms.len();
    for core in 0..MAX_PCPUS {
        let mut mask = 0u32;
        for (index, vm_cfg) in config.vms.iter().enumerate() {
            if index >= 32 {
                break;
            }
            let bound = if config.smp {
                vm_cfg.pcpu as usize == core
            } else {
                core == 0
            };
            if bound {
                mask |= 1u32 << index;
            }
        }
        let tdm = if config.smp {
            config.tdm.iter().find(|t| t.pcpu as usize == core)
        } else {
            None
        };
        let sched = Scheduler::new_bound_tdm(vm_count, mask, tdm);
        unsafe {
            core::ptr::write_volatile(sched_ptr(core), sched);
            core::ptr::write_volatile(last_reload_ptr(core), (0, 0));
        }
    }

    // 3a. Validate every staged image before any guest runs. The SMMU owner's
    // Linux image is validated here but copied only after the lock (below and
    // in `smmu_handle_probe_fault`).
    for (index, vm_cfg) in config.vms.iter().enumerate() {
        if let Err(code) = unsafe { validate_vm_image(vm_cfg) } {
            image_failure(platform, code, index);
        }
    }
    if let Some(shim) = config.shim {
        let owner = &config.vms[shim.vm as usize];
        if let Err(code) = unsafe { validate_shim_image(shim, owner) } {
            image_failure(platform, code, shim.vm as usize);
        }
    }

    // 3b. Build every VM (image, partition, descriptor, stage-2 table, context).
    for (index, vm_cfg) in config.vms.iter().enumerate() {
        let id = VmId::from_index(index);
        let partition = vm_cfg.partition();

        let linux = vm_cfg.kind == VmKind::Linux;
        let shim_vm = config.shim.is_some_and(|shim| shim.vm as usize == index);
        let mut dtb_addr = 0u64;
        let dtb_size = if linux {
            if vm_cfg.dtb.is_empty() || vm_cfg.dtb.len() > FDT_MAX_SIZE {
                platform.puts("[Murus] config error: missing build-time DTB\n");
                platform.exit(6);
            }
            dtb_addr = partition.base + partition.size - FDT_MAX_SIZE as u64;
            vm_cfg.dtb.len()
        } else {
            0
        };

        // Load the payload (and, for Linux, the generated device tree) into
        // the VM's partition. For the service VM's shim the Linux image
        // and DTB are staged only after EL2 audits and locks the SMMU (see
        // `smmu_handle_probe_fault`), so an unvalidated SMMU configuration
        // can never reach the Linux kernel image.
        if !shim_vm {
            if let Err(code) = unsafe { load_vm_image(vm_cfg) } {
                image_failure(platform, code, index);
            }
            if dtb_size != 0 {
                // SAFETY: the DTB window at the partition end is reserved and
                // the build-time DTB length was checked above.
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        vm_cfg.dtb.as_ptr(),
                        dtb_addr as *mut u8,
                        dtb_size,
                    );
                }
            }
        }

        // Populate the boot descriptor page for bare-metal images. A Linux
        // kernel does not use the Murus descriptor and is entered with x0
        // pointing at its device tree instead.
        if !linux {
            unsafe {
                let desc = vm_cfg.descriptor_base as *mut u64;
                core::ptr::write_volatile(desc.add(0), BOOT_INFO_MAGIC);
                core::ptr::write_volatile(desc.add(1), index as u64);
                core::ptr::write_volatile(desc.add(2), partition.counter_addr());
                let (ipc_base, ipc_channel, ipc_irq) =
                    ipc_descriptor_fields(config, index, &partition);
                core::ptr::write_volatile(desc.add(3), ipc_base);
                core::ptr::write_volatile(desc.add(4), vm_cfg.uart_base);
                core::ptr::write_volatile(desc.add(5), partition.guest_stack_addr());
                core::ptr::write_volatile(desc.add(6), ipc_channel);
                core::ptr::write_volatile(desc.add(7), ipc_irq);
            }
        }

        // Load the EL1 SMMU shim (the service VM's first EL1 image), its
        // descriptor page and the staged stream-table source page.
        if shim_vm {
            if let (Some(shim), Some(smmu_cfg)) = (config.shim, config.smmu) {
                if let Err(code) = unsafe { load_shim_image(shim, vm_cfg) } {
                    image_failure(platform, code, index);
                }
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        smmu_cfg.stream_table.as_ptr(),
                        (vm_cfg.descriptor_base + config::PAGE_SIZE) as *mut u8,
                        smmu_cfg.stream_table.len(),
                    );
                    let desc = vm_cfg.descriptor_base as *mut u64;
                    core::ptr::write_volatile(desc.add(0), smmu::SHIM_MAGIC);
                    core::ptr::write_volatile(desc.add(1), index as u64);
                    core::ptr::write_volatile(desc.add(2), smmu_cfg.base);
                    core::ptr::write_volatile(
                        desc.add(3),
                        vm_cfg.descriptor_base + config::PAGE_SIZE,
                    );
                    core::ptr::write_volatile(desc.add(4), smmu_cfg.stream_table_base);
                    core::ptr::write_volatile(
                        desc.add(5),
                        smmu_cfg.stream_table_base & 0xFFFF_FFFF,
                    );
                    core::ptr::write_volatile(desc.add(6), smmu_cfg.stream_table_base >> 32);
                    core::ptr::write_volatile(
                        desc.add(7),
                        (smmu::STRTAB_CFG_FMT_LINEAR | smmu_cfg.log2size as u32) as u64,
                    );
                    core::ptr::write_volatile(desc.add(8), smmu::SHIM_CR0 as u64);
                    core::ptr::write_volatile(desc.add(9), u64::from(smmu_cfg.inject_unauthorized));
                    core::ptr::write_volatile(desc.add(10), partition.guest_stack_addr());
                    core::ptr::write_volatile(desc.add(11), smmu::UNAUTHORIZED_SID as u64);
                    core::ptr::write_volatile(desc.add(12), smmu_cfg.stream_table.len() as u64);
                }
            }
        }

        // Publish the static IPC endpoint table for every VM that has a
        // descriptor page (bare-metal guests, or a descriptor-backed Linux
        // image such as the SMMU shim).
        unsafe { write_ipc_endpoint_table(config, index) };

        // Build this VM's stage-2 table: RAM, trapped 2 MiB UART window,
        // passthrough MMIO, and trapped virtio register windows.
        let mut regions = MaybeUninit::<[Stage2Region; MAX_REGIONS]>::uninit();
        let regions_ptr = regions.as_mut_ptr().cast::<Stage2Region>();
        let mut count = 0usize;
        let mut overflow = false;
        let mut push = |region: Stage2Region| {
            if count < MAX_REGIONS {
                unsafe { core::ptr::write(regions_ptr.add(count), region) };
                count += 1;
            } else {
                overflow = true;
            }
        };
        push(Stage2Region::new(
            partition.base,
            partition.base,
            partition.size,
            0b1111,
            Access::ReadWrite,
            partition.executable,
        ));
        push(Stage2Region::new(
            vm_cfg.uart_base & !(BLOCK_2M - 1),
            vm_cfg.uart_base & !(BLOCK_2M - 1),
            BLOCK_2M,
            0b0000,
            Access::None,
            false,
        ));
        if linux {
            // A Linux guest programs the GICv3 distributor and redistributor
            // through MMIO; trap both windows to the EL2 emulator.
            push(Stage2Region::new(
                GIC_DIST_BASE,
                GIC_DIST_BASE,
                GIC_DIST_SIZE,
                0b0000,
                Access::None,
                false,
            ));
            push(Stage2Region::new(
                GIC_REDIST_BASE,
                GIC_REDIST_BASE,
                GIC_REDIST_SIZE,
                0b0000,
                Access::None,
                false,
            ));
        }
        for (ch_index, ch) in config.ipc.iter().enumerate() {
            if ch.from as usize == index || ch.to as usize == index {
                // Both endpoints see the channel; no other VM gets it. The
                // region is ordinary Normal memory at the fixed static IPA.
                let _ = ch_index;
                push(Stage2Region::new(
                    ch.base,
                    ch.base,
                    crate::ipc::IPC_MAP_BYTES as u64,
                    0b1111,
                    Access::ReadWrite,
                    false,
                ));
            }
        }
        for mmio in config.mmio {
            if mmio.vm as usize == index {
                push(Stage2Region::new(
                    mmio.base,
                    mmio.base,
                    mmio.size,
                    if mmio.device { 0b0000 } else { 0b1111 },
                    Access::ReadWrite,
                    false,
                ));
            }
        }
        // Backends need a view of the peer VM's queue memory. The
        // service VM is trusted: map every other Linux VM's RAM into it at the
        // same IPA. This is deliberately narrower than a general IPC channel.
        if Some(index) == service_index {
            for (peer_index, peer) in config.vms.iter().enumerate() {
                if peer_index == index || peer.kind != VmKind::Linux {
                    continue;
                }
                push(Stage2Region::new(
                    peer.ram_base,
                    peer.ram_base,
                    peer.ram_size,
                    0b1111,
                    Access::ReadWrite,
                    false,
                ));
            }
        }
        for (dev_index, dev) in config.virtio.iter().enumerate() {
            let page = crate::virtio::page_pa(dev_index);
            let (owner_access, device) = crate::config::virtio_stage2_attributes(false, false);
            let (service_access, _) = crate::config::virtio_stage2_attributes(true, false);
            let (alias_access, _) = crate::config::virtio_stage2_attributes(true, true);
            if Some(index) == service_index {
                // Backend view: writable Device mapping. Direct writes update
                // the shared page. The read-only alias is the notification
                // path: writes trap and are forwarded to the owner as an IRQ.
                push(Stage2Region::new(
                    dev.reg_base,
                    page,
                    dev.reg_size,
                    0b0000,
                    service_access,
                    device,
                ));
                push(Stage2Region::new(
                    crate::config::virtio_alias_base(dev.reg_base),
                    page,
                    dev.reg_size,
                    0b0000,
                    alias_access,
                    device,
                ));
            } else if dev.vm as usize == index {
                // Frontend view: read-only; every store traps to EL2.
                push(Stage2Region::new(
                    dev.reg_base,
                    page,
                    dev.reg_size,
                    0b0000,
                    owner_access,
                    device,
                ));
            }
        }

        // Map the EL1 FP helper code and this VM's state/scratch
        // pages. The helper executes entirely at EL1; EL2 only ERETs into it
        // and never contains FP/SIMD instructions. SMMU/static configs keep
        // the direct-FP path because they do not multiplex vCPUs.
        if arch::fp::enabled(config.smmu.is_some()) {
            push(Stage2Region::new(
                arch::fp::HELPER_CODE_IPA,
                arch::fp::helper_code_pa(),
                4096,
                0b1111,
                Access::ReadOnly,
                true,
            ));
            push(Stage2Region::new(
                arch::fp::STATE_IPA,
                unsafe { arch::fp::state_page_pa(index) },
                4096,
                0b1111,
                Access::ReadWrite,
                false,
            ));
            push(Stage2Region::new(
                arch::fp::SCRATCH_IPA,
                unsafe { arch::fp::scratch_page_pa(index) },
                4096,
                0b1111,
                Access::ReadWrite,
                false,
            ));
        }

        // The shim's table maps only the SMMUv3 MMIO window (RW) — no
        // PCIe. The locked table used after the audit adds the host PCIe
        // windows and revokes the SMMU window (Access::None).
        let pcie_owner = config
            .pcie
            .is_some_and(|pcie| pcie.host_vm as usize == index);
        let mut locked_storage = MaybeUninit::<[Stage2Region; MAX_REGIONS]>::uninit();
        let locked_ptr = locked_storage.as_mut_ptr().cast::<Stage2Region>();
        let mut locked_count = 0usize;
        let mut locked_overflow = false;
        if shim_vm {
            if let Some(smmu_cfg) = config.smmu {
                push(Stage2Region::new(
                    smmu_cfg.base,
                    smmu_cfg.base,
                    smmu_cfg.size,
                    0b0000,
                    Access::ReadWrite,
                    false,
                ));
            }
            let mut i = 0usize;
            while i < count {
                let region = unsafe { core::ptr::read(regions_ptr.add(i)) };
                // The locked table revokes the shim's SMMU mapping; drop the
                // RW window and re-add it below as Access::None.
                let is_smmu = config
                    .smmu
                    .is_some_and(|s| region.ipa == s.base && region.size == s.size);
                if !is_smmu {
                    unsafe { core::ptr::write(locked_ptr.add(locked_count), region) };
                    locked_count += 1;
                }
                i += 1;
            }
            {
                let mut lpush = |region: Stage2Region| {
                    if locked_count < MAX_REGIONS {
                        unsafe { core::ptr::write(locked_ptr.add(locked_count), region) };
                        locked_count += 1;
                    } else {
                        locked_overflow = true;
                    }
                };
                if pcie_owner {
                    if let Some(pcie) = config.pcie {
                        // Host ECAM (above 4 GiB) is forwarded at the 32-bit
                        // guest IPA alias; MMIO/IO are identity mapped.
                        lpush(Stage2Region::new(
                            pcie.ecam_ipa,
                            pcie.ecam_pa,
                            pcie.ecam_size,
                            0b0000,
                            Access::ReadWrite,
                            false,
                        ));
                        lpush(Stage2Region::new(
                            pcie.mmio_pa,
                            pcie.mmio_pa,
                            pcie.mmio_size,
                            0b0000,
                            Access::ReadWrite,
                            false,
                        ));
                        if pcie.mmio64_size != 0 {
                            // 64-bit MMIO window: host PA above 4 GiB is
                            // forwarded through a 32-bit guest IPA alias.
                            lpush(Stage2Region::new(
                                pcie.mmio64_ipa,
                                pcie.mmio64_pa,
                                pcie.mmio64_size,
                                0b0000,
                                Access::ReadWrite,
                                false,
                            ));
                        }
                        lpush(Stage2Region::new(
                            pcie.io_pa,
                            pcie.io_pa,
                            pcie.io_size,
                            0b0000,
                            Access::ReadWrite,
                            false,
                        ));
                    }
                }
                if let Some(smmu_cfg) = config.smmu {
                    lpush(Stage2Region::new(
                        smmu_cfg.base,
                        smmu_cfg.base,
                        smmu_cfg.size,
                        0b0000,
                        Access::None,
                        false,
                    ));
                }
            }
        }

        if overflow || locked_overflow {
            platform.puts("[Murus] config error: too many stage2 regions vm=");
            put_dec(platform, index as u64);
            platform.putc(b'\n');
            platform.exit(6);
        }
        let table_ptr = unsafe { core::ptr::addr_of_mut!(VM_STAGE2[index].0) };
        let root_pa = table_ptr as u64;
        let table_slice = unsafe { &mut *table_ptr };
        let region_slice = unsafe { core::slice::from_raw_parts(regions_ptr, count) };
        if Stage2Builder::build(region_slice, table_slice, root_pa).is_err() {
            platform.puts("[Murus] config error: stage2 build failed vm=");
            put_dec(platform, index as u64);
            platform.putc(b'\n');
            platform.exit(6);
        }

        if shim_vm {
            let locked_root = unsafe { core::ptr::addr_of_mut!(SMMU_LOCKED_STAGE2.0) };
            let locked_slice = unsafe { &mut *locked_root };
            let locked_regions = unsafe { core::slice::from_raw_parts(locked_ptr, locked_count) };
            if Stage2Builder::build(locked_regions, locked_slice, locked_root as u64).is_err() {
                platform.puts("[Murus] config error: locked stage2 build failed vm=");
                put_dec(platform, index as u64);
                platform.putc(b'\n');
                platform.exit(6);
            }
        }

        let mut entry = partition.base + vm_cfg.entry_offset;
        let mut x0 = if linux {
            dtb_addr
        } else {
            vm_cfg.descriptor_base
        };
        if shim_vm {
            if let Some(shim) = config.shim {
                entry = partition.base + shim.entry_offset;
                x0 = vm_cfg.descriptor_base;
            }
        }
        let mut contexts = [GuestContext::new_entry(0, 0, 0); crate::config::MAX_VCPUS_PER_VM];
        contexts[0] = GuestContext::new_entry(entry, x0, partition.guest_stack_addr());
        let vcpu_halted = if vm_cfg.vcpus > 1 {
            (((1u32 << vm_cfg.vcpus) - 1) & !1u32) as u8
        } else {
            0
        };
        let vm = Vm {
            id,
            partition,
            contexts,
            vcpu_halted,
            halted: false,
            cntvoff: platform.read_cntpct(),
        };
        unsafe {
            (*gic_state_ptr(index)).reset_with_vcpus(vm_cfg.vcpus);
            let vms = core::ptr::addr_of_mut!((*hv).vms).cast::<Option<Vm>>();
            core::ptr::write_volatile(vms.add(index), Some(vm));
        }

        platform.puts("[Murus] vm");
        put_dec(platform, index as u64);
        platform.puts(" name=\"");
        platform.puts(vm_cfg.name);
        platform.puts("\" entry=");
        put_hex(platform, entry);
        platform.puts(" uart=");
        put_hex(platform, vm_cfg.uart_base);
        platform.puts(" pcpu=");
        put_dec(platform, vm_cfg.pcpu as u64);
        platform.putc(b'\n');
        unsafe {
            publish_vm_state(
                config,
                index as u32,
                index as u32,
                VmLifecycleState::Running,
                VmStateReason::None,
                0,
            );
        }
    }

    // 4. Record which cores have runnable VMs for the deterministic test exit.
    let mut active = 0u32;
    for core in 0..MAX_PCPUS {
        if unsafe { sched_ref(core).has_vms() } {
            active |= 1u32 << core;
        }
    }
    TEST_ACTIVE.store(active, Ordering::SeqCst);
    TEST_DONE.store(0, Ordering::SeqCst);

    platform.puts("[Murus] entering VM0 (timer-driven preemption every 1ms)\n");

    // 5. Primary core interrupt init (distributor + CPU0 redistributor) and
    //    the GICv3 virtual CPU interface on this core.
    platform.init_interrupts();
    unsafe { arch::sysregs::configure_vgic() };

    // 6. Release secondary cores via PSCI CPU_ON after publishing all state.
    if config.smp {
        unsafe { arch::sysregs::publish_writes() };
        for core in 1..MAX_PCPUS {
            let entry = arch::boot::secondary_entry_address();
            let ret = platform.start_secondary(core, entry);
            if ret != 0 {
                log_lock();
                platform.puts("[Murus] warning: CPU_ON core=");
                put_dec(platform, core as u64);
                platform.puts(" status=");
                put_hex(platform, ret as u64);
                platform.putc(b'\n');
                log_unlock();
            }
        }
    }

    // 7. Enter the first VM on the primary core.
    unsafe { enter_core(0) }
}

/// Secondary-core entry called from `_secondary_entry` with the core index.
///
/// # Safety
/// Called by the secondary trampoline at EL2 after the primary core has built
/// all global state; must never return.
#[no_mangle]
pub extern "C" fn secondary_entry_rust(core: u64) -> ! {
    let core = core as usize;
    if core >= MAX_PCPUS {
        halt();
    }
    unsafe {
        arch::vectors::install();
        arch::sysregs::configure_el2();
    }
    // The distributor was initialized by the primary; each secondary sets up
    // its own redistributor/timer.
    unsafe { platform() }.init_core_interrupts(core);
    unsafe { arch::sysregs::configure_vgic() };
    unsafe { enter_core(core) }
}

/// Enters the first VM bound to `core`.
///
/// # Safety
/// Global state must be initialized and `core`'s interrupts configured.
unsafe fn enter_core(core: usize) -> ! {
    let sched = unsafe { sched_ref(core) };
    if !sched.has_vms() {
        // Core with no bound VM (e.g. core 3 of a 3-VM config): stay idle.
        idle(core);
    }
    let first = sched.current();
    let first_vcpu = sched.current_vcpu();
    unsafe { enter_vm(core, first, first_vcpu) }
}

/// Enters VM `id` on `core`, setting stage-2, virtual timer offset and TPIDR.
///
/// # Safety
/// `HV` and `core`'s scheduler must be initialized; `id` must be a live VM.
unsafe fn enter_vm(core: usize, id: VmId, vcpu: u8) -> ! {
    unsafe {
        let p = platform();
        let (before, after) = p.timer_reload();
        *last_reload_ptr(core) = (before, after);
        enter_selected(core, id, vcpu);
    }
}

/// Programs the stage-2/system state for `id` and enters it.
///
/// # Safety
/// `id` must be a live VM and the timer must already be armed.
unsafe fn enter_guest_raw(core: usize, id: VmId, vcpu: u8) -> ! {
    let p = unsafe { platform() };
    let vm = unsafe { &mut *vm_ptr(id.index()) };
    let ctx = &mut vm.contexts[vcpu as usize] as *mut GuestContext;
    let table = vm_stage2_root(id.index());
    if !SMMU_LOCKED.load(Ordering::SeqCst)
        && p.config()
            .shim
            .is_some_and(|shim| shim.vm == id.index() as u8)
    {
        SMMU_WINDOW_START.store(p.read_cntpct(), Ordering::SeqCst);
    }
    unsafe {
        arch::sysregs::set_vttbr(id.vmid(), table);
        arch::sysregs::set_current_context(ctx as u64);
        arch::sysregs::set_cntvoff(vm.cntvoff);
        arch::sysregs::set_vmpidr(vcpu as u64);
    }
    for (route_index, route) in p.config().irq_routes.iter().enumerate() {
        if route.vm == id.index() as u8
            && route.vcpu == vcpu
            && HOST_SPI_PENDING.load(Ordering::SeqCst) & (1u32 << route_index) == 0
        {
            p.gic_enable_spi(route.intid, core);
        }
    }
    unsafe {
        arch::context::restore_sysregs(&*ctx);
        arch::context::restore_vgic_state(&*ctx);
        inject_sgi_if_needed(id, vcpu);
        inject_vtimer_if_needed(id, vcpu);
        arch::context::restore_and_eret(ctx);
    }
}

/// Enters `id`/`vcpu`, using the EL1 FP helper when the outgoing FP state is
/// not the incoming vCPU's state.
///
/// # Safety
/// Must be called from a trap or boot path with valid `HV`, and the timer must
/// already be armed.
unsafe fn enter_selected(core: usize, id: VmId, vcpu: u8) -> ! {
    let p = unsafe { platform() };
    if arch::fp::enabled(p.config().smmu.is_some()) {
        let target = (id.index(), vcpu);
        let active = unsafe { arch::fp::active(core) };
        if active != Some(target) {
            if let Some((from, from_vcpu)) = active {
                unsafe {
                    arch::fp::copy_state_to_scratch(from, id.index(), vcpu, true);
                    arch::fp::set_pending(core, id.index(), vcpu, from, true);
                    let x0 = arch::fp::state_slot_ipa(from, from_vcpu);
                    let x1 = arch::fp::scratch_ipa(from);
                    arch::sysregs::set_current_context(arch::fp::helper_ctx(core) as u64);
                    arch::fp::enter_helper(core, arch::fp::ENTRY_SAVE, x0, x1);
                }
            } else {
                unsafe {
                    arch::sysregs::set_vttbr(id.vmid(), vm_stage2_root(id.index()));
                    arch::fp::copy_state_to_scratch(id.index(), id.index(), vcpu, false);
                    arch::fp::set_pending(core, id.index(), vcpu, id.index(), false);
                    let x1 = arch::fp::scratch_ipa(id.index());
                    arch::sysregs::set_current_context(arch::fp::helper_ctx(core) as u64);
                    arch::fp::enter_helper(core, arch::fp::ENTRY_RESTORE, 0, x1);
                }
            }
        }
    }
    unsafe { enter_guest_raw(core, id, vcpu) }
}

/// Low-power idle loop for a core with no runnable VM.
///
/// Each iteration drains at most one platform external command (ADR-018) and
/// then re-checks whether a VM became runnable (for example after a restart
/// command reset a halted target). With no runnable VM the platform's bounded
/// idle wait is used instead of a busy loop; `wait_for_idle` arms a timer so a
/// later platform command can be observed even when every VM is halted.
fn idle(core: usize) -> ! {
    loop {
        // SAFETY: the platform event channel and per-core scheduler are
        // installed before any core enters the idle loop and live for boot;
        // every VM index returned by the scheduler is bounded by MAX_VMS.
        unsafe { service_platform_command() };
        let next = {
            // SAFETY: `core < MAX_PCPUS` for every core that runs this loop.
            let sched = unsafe { &*sched_ptr(core) };
            sched.pick_next_live_slot(|id, vcpu| {
                // SAFETY: scheduler slots only name configured VM indices.
                let vm = unsafe { vm_ref(id.index()) };
                vm.halted || (vm.vcpu_halted & (1u8 << vcpu)) != 0
            })
        };
        if let Some((to, to_vcpu)) = next {
            // SAFETY: the platform is installed before any VM runs.
            let p = unsafe { platform() };
            let (before, after) = {
                // SAFETY: this physical core owns its scheduler exclusively.
                let sched = unsafe { &mut *sched_ptr(core) };
                sched.record_switch_slot(to, to_vcpu);
                if let Some(tdm) = sched.tdm() {
                    if let Some(slot) = tdm
                        .slots
                        .iter()
                        .find(|s| s.vm as usize == to.index() && s.vcpu == to_vcpu)
                    {
                        p.timer_reload_us(slot.budget_us)
                    } else {
                        p.timer_reload()
                    }
                } else {
                    p.timer_reload()
                }
            };
            // SAFETY: per-core reload state and the selected VM slot are valid
            // for this core; `to`/`to_vcpu` came from the bounded scheduler.
            unsafe {
                *last_reload_ptr(core) = (before, after);
                enter_selected(core, to, to_vcpu);
            }
        }
        // SAFETY: the platform is installed and its idle wait is bounded.
        unsafe { platform().wait_for_idle() };
    }
}

/// Emulates a trapped access to the current VM's virtual PL011.
///
/// Returns `true` when the abort was handled (PC advanced and, for a load, the
/// destination register updated) and `false` for any other data abort.
///
/// # Safety
/// `ctx` must be the saved context of the current VM at EL2.
unsafe fn emulate_uart(ctx: *mut GuestContext, esr: u64) -> bool {
    unsafe {
        let core = arch::sysregs::current_core();
        let current = sched_ref(core).current();
        let p = platform();
        let cfg = &p.config().vms[current.index()];
        let far = arch::sysregs::read_far_el2();
        let hpfar = arch::sysregs::read_hpfar_el2();
        let ipa = ((hpfar & 0x0000_0FFF_FFFF_FFF0) << 8) | (far & 0xFFF);
        if ipa < cfg.uart_base || ipa >= cfg.uart_base + crate::config::PAGE_SIZE {
            return false;
        }
        if (esr >> 24) & 1 == 0 {
            return false;
        }
        let offset = ipa - cfg.uart_base;
        let is_write = (esr >> 6) & 1 == 1;
        let srt = ((esr >> 16) & 0x1F) as usize;
        let value = if srt == 31 { 0 } else { (*ctx).x[srt] };
        if is_write {
            if offset == 0 {
                p.vm_uart_putc(current.index(), (value & 0xFF) as u8);
            } else if offset == 0x38 {
                console_uart_write(current.index(), offset, value);
            }
        } else if srt < 31 {
            let loaded = console_uart_read(current.index(), offset);
            (*ctx).x[srt] = loaded;
        }
        (*ctx).pc = (*ctx).pc.wrapping_add(4);
        true
    }
}

/// Emulates a trapped access to the current Linux VM's GICD/GICR windows.
///
/// The register state lives in [`GIC_STATES`]; only single-instruction loads
/// and stores are handled (ESR_EL2.ISV must be set). Returns `false` for any
/// address outside the emulated windows or for an undecodable access.
///
/// # Safety
/// `ctx` must be the saved context of the current VM at EL2.
unsafe fn emulate_gic(ctx: *mut GuestContext, esr: u64) -> bool {
    unsafe {
        let core = arch::sysregs::current_core();
        let current = sched_ref(core).current();
        let far = arch::sysregs::read_far_el2();
        let hpfar = arch::sysregs::read_hpfar_el2();
        let ipa = ((hpfar & 0x0000_0FFF_FFFF_FFF0) << 8) | (far & 0xFFF);
        let in_dist = (GIC_DIST_BASE..GIC_DIST_BASE + GIC_DIST_SIZE).contains(&ipa);
        let in_redist = (GIC_REDIST_BASE..GIC_REDIST_BASE + GIC_REDIST_SIZE).contains(&ipa);
        if !in_dist && !in_redist {
            return false;
        }
        if (esr >> 24) & 1 == 0 {
            return false;
        }
        let size = 1usize << ((esr >> 22) & 0x3);
        let is_write = (esr >> 6) & 1 == 1;
        let srt = ((esr >> 16) & 0x1F) as usize;
        if is_write {
            let value = if srt == 31 { 0 } else { (*ctx).x[srt] };
            (*gic_state_ptr(current.index())).write(ipa, size, value);
        } else {
            let loaded = (*gic_state_ptr(current.index())).read(ipa, size);
            if srt < 31 {
                (*ctx).x[srt] = loaded;
            }
        }
        (*ctx).pc = (*ctx).pc.wrapping_add(4);
        true
    }
}

/// Whether guest `id` has enabled `intid` on `vcpu` in its GIC. Bare-metal
/// guests do not program the emulated distributor; for them the hypervisor
/// keeps the earlier behavior of delivering the virtual timer
/// unconditionally.
fn guest_irq_enabled_vcpu(id: VmId, vcpu: u8, intid: u32) -> bool {
    // SAFETY: `platform()` is initialized before any trap and lives for boot.
    let config = unsafe { platform() }.config();
    if config.vms[id.index()].kind != VmKind::Linux {
        return true;
    }
    // SAFETY: `id` is a valid VM index and its GIC state lives for the VM.
    unsafe { (*gic_state_ptr(id.index())).irq_enabled_for(vcpu as usize, intid) }
}

/// Emulates a trapped `MRS` of an ID register (TID3 trap): PFR0 is sanitized to
/// hide FP/SIMD, other trapped ID registers read as zero for now.
///
/// # Safety
/// `ctx` must be the saved context of the current VM at EL2.
unsafe fn emulate_id_read(ctx: *mut GuestContext, esr: u64) -> bool {
    unsafe {
        let op1 = (esr >> 17) & 0x7;
        let crn = (esr >> 13) & 0xF;
        let crm = (esr >> 9) & 0xF;
        let op2 = (esr >> 5) & 0x7;
        let rt = (esr & 0x1F) as usize;
        let value = if op1 == 0 && crn == 0 && crm == 4 && op2 == 0 {
            arch::sysregs::guest_id_aa64pfr0_el1()
        } else {
            0
        };
        if rt < 31 {
            (*ctx).x[rt] = value;
        }
        (*ctx).pc = (*ctx).pc.wrapping_add(4);
        true
    }
}

/// Emulates a trapped guest write to `ICC_SGI1R_EL1` / `ICC_ASGI1R_EL1` /
/// `ICC_SGI0R_EL1` by queueing same-VM SGI delivery per target vCPU. This is
/// the minimum needed for an SMP Linux guest to send its own IPIs, using the
/// target vCPU priority. Cross-VM SGIs are not representable.
///
/// # Safety
/// `ctx` must be the saved context of `vm` at EL2; `vm`/`cur_vcpu` must be the
/// vCPU that took the trap.
fn emulate_gic_sgi(ctx: *mut GuestContext, esr: u64, vm: VmId, cur_vcpu: u8) -> bool {
    let op0 = (esr >> 20) & 0x3;
    let op1 = (esr >> 14) & 0x7;
    let crn = (esr >> 10) & 0xF;
    let crm = (esr >> 1) & 0xF;
    let op2 = (esr >> 17) & 0x7;
    if op0 != 3 || op1 != 0 || crn != 12 || crm != 11 || !(5..=7).contains(&op2) {
        return false;
    }
    let dir = esr & 1;
    let rt = ((esr >> 5) & 0x1F) as usize;
    if dir != 0 {
        if rt < 31 {
            unsafe { (*ctx).x[rt] = 0 };
        }
        unsafe { (*ctx).pc = (*ctx).pc.wrapping_add(4) };
        return true;
    }
    let value = if rt < 31 { unsafe { (*ctx).x[rt] } } else { 0 };
    let intid = ((value >> 24) & 0xF) as u32;
    let irm = (value >> 40) & 1 != 0;
    let target_list = (value & 0xFFFF) as u32;
    let aff1 = (value >> 16) & 0xFF;
    let aff2 = (value >> 32) & 0xFF;
    let aff3 = (value >> 48) & 0xFF;
    let vcpus = unsafe { platform() }.config().vms[vm.index()].vcpus as u32;
    let mut targets = 0u32;
    if irm {
        for v in 0..vcpus {
            if v != cur_vcpu as u32 {
                targets |= 1 << v;
            }
        }
    } else if aff1 == 0 && aff2 == 0 && aff3 == 0 {
        for v in 0..vcpus {
            if target_list & (1 << v) != 0 {
                targets |= 1 << v;
            }
        }
    }
    for v in 0..vcpus {
        if targets & (1 << v) == 0 {
            continue;
        }
        let target = v as u8;
        if target == cur_vcpu
            && guest_irq_enabled_vcpu(vm, target, intid)
            && unsafe { arch::sysregs::vgic_inject_virtual(intid, irq_priority(vm, target, intid)) }
        {
            // Delivered directly into this vCPU's LR.
        } else {
            sgi_set(vm.index(), target, intid);
        }
    }
    unsafe { (*ctx).pc = (*ctx).pc.wrapping_add(4) };
    true
}

/// Returns the normalized PSCI function ID for `id`, or `None` if not PSCI.
fn psci_base_id(id: u64) -> Option<u64> {
    let top = id & 0xFFFF_0000;
    if top == 0x8400_0000 {
        Some(id)
    } else if top == 0xC400_0000 {
        Some(id & !0x4000_0000)
    } else {
        None
    }
}

/// Whether `id` is in the PSCI SMC32/SMC64 function ID range.
fn is_psci_id(id: u64) -> bool {
    psci_base_id(id).is_some()
}

/// PSCI feature probe used by `PSCI_FEATURES`.
fn psci_feature_supported(feature: u64) -> bool {
    match psci_base_id(feature) {
        Some(id) => matches!(
            id & 0xFFFF,
            0xFF00 | 0xFF01 | 0x0002 | 0x0003 | 0x0004 | 0x0008 | 0x0009 | 0x000A
        ),
        None => false,
    }
}

/// Handles a guest PSCI call (HVC or trapped SMC) and returns the PSCI result
/// in `x0` for non-control functions. CPU_OFF/SYSTEM_OFF/SYSTEM_RESET switch
/// away and never return.
///
/// # Safety
/// `ctx` must be the saved context of the current VM at EL2.
unsafe fn handle_psci(ctx: *mut GuestContext, id: u64) -> u64 {
    let base = match psci_base_id(id) {
        Some(b) => b,
        None => return u64::MAX,
    };
    let arg1 = unsafe { (*ctx).x[1] };
    let arg2 = unsafe { (*ctx).x[2] };
    let arg3 = unsafe { (*ctx).x[3] };
    match base & 0xFFFF {
        // PSCI_VERSION: report v1.0.
        0x0000 => 0x0001_0000,
        // CPU_SUSPEND: not supported.
        0x0001 => u64::MAX,
        // CPU_OFF: stop the calling vCPU. vCPU0 stops the VM; a secondary
        // vCPU is merely taken offline.
        0x0002 => unsafe {
            let core = arch::sysregs::current_core();
            let current = sched_ref(core).current();
            let vcpu = sched_ref(core).current_vcpu();
            let vm = &mut *vm_ptr(current.index());
            if vcpu == 0 {
                vm.halted = true;
            } else {
                vm.vcpu_halted |= 1u8 << vcpu;
            }
            let p = platform();
            p.puts("[Murus] vm");
            put_dec(p, current.index() as u64);
            p.puts(" vcpu=");
            put_dec(p, vcpu as u64);
            p.puts(" CPU_OFF\n");
            switch_next(core);
        },
        // CPU_ON: bring a configured secondary vCPU online at the entry and
        // context_id supplied by the guest (PSCI 1.0 semantics). The image
        // was copied at cold boot or reset_vm; re-validate the staging source
        // through the same helper on this path instead of overwriting the
        // running VM's memory. A tampered staging image fails the call.
        0x0003 => unsafe {
            let core = arch::sysregs::current_core();
            let current = sched_ref(core).current();
            let vm = &mut *vm_ptr(current.index());
            let config = platform().config();
            let cfg = &config.vms[current.index()];
            if let Err(code) = validate_vm_image(cfg) {
                let p = platform();
                p.puts("[Murus] image error code=");
                put_hex(p, code as u64);
                p.puts(" index=");
                put_dec(p, current.index() as u64);
                p.putc(b'\n');
                return (-6i64) as u64;
            }
            let target = arg1;
            if target >= cfg.vcpus as u64 {
                (-2i64) as u64
            } else if target == 0 || (vm.vcpu_halted & (1u8 << target)) == 0 {
                (-4i64) as u64
            } else {
                vm.contexts[target as usize] = GuestContext::new_entry(arg2, arg3, 0);
                // Re-publish the static endpoint table on the second bring-up
                // path as well as at cold boot.
                write_ipc_endpoint_table(config, current.index());
                // Publish the new context before clearing the halted bit so
                // the target pCPU cannot observe a live-but-stale context.
                arch::sysregs::publish_writes();
                vm.vcpu_halted &= !(1u8 << target);
                0
            }
        },
        // AFFINITY_INFO: report ON (0) or OFF (2) for a configured vCPU.
        0x0004 => unsafe {
            let core = arch::sysregs::current_core();
            let current = sched_ref(core).current();
            let vm = vm_ref(current.index());
            let cfg = &platform().config().vms[current.index()];
            if arg1 >= cfg.vcpus as u64 || arg2 != 0 {
                (-2i64) as u64
            } else if vm.halted || (vm.vcpu_halted & (1u8 << arg1)) != 0 {
                2
            } else {
                0
            }
        },
        // SYSTEM_OFF: power down this VM only; other VMs keep running.
        0x0008 => unsafe {
            let core = arch::sysregs::current_core();
            let current = sched_ref(core).current();
            (*vm_ptr(current.index())).halted = true;
            let p = platform();
            p.puts("[Murus] vm");
            put_dec(p, current.index() as u64);
            p.puts(" SYSTEM_OFF\n");
            publish_vm_state(
                p.config(),
                current.index() as u32,
                current.index() as u32,
                VmLifecycleState::Halted,
                VmStateReason::SystemOff,
                0,
            );
            switch_next(core);
        },
        // SYSTEM_RESET: rebuild this VM partition and reset its vCPU.
        0x0009 => unsafe {
            let core = arch::sysregs::current_core();
            let current = sched_ref(core).current();
            let p = platform();
            let rebuilt = reset_vm(current.index());
            p.puts("[Murus] vm");
            put_dec(p, current.index() as u64);
            p.puts(" SYSTEM_RESET\n");
            if rebuilt {
                publish_vm_state(
                    p.config(),
                    current.index() as u32,
                    current.index() as u32,
                    VmLifecycleState::Running,
                    VmStateReason::None,
                    0,
                );
            } else {
                publish_vm_state(
                    p.config(),
                    current.index() as u32,
                    current.index() as u32,
                    VmLifecycleState::Halted,
                    VmStateReason::RebuildFailed,
                    0,
                );
            }
            switch_next(core);
        },
        // PSCI_FEATURES.
        0x000A if psci_feature_supported(arg1) => 0,
        0x000A => u64::MAX,
        _ => u64::MAX,
    }
}

/// Publishes one VM lifecycle state to the platform status channel and the
/// machine-checkable EL2 log (ADR-018). `log_index` is the command's target
/// index (or the configured VM index) used in the log record.
///
/// # Safety
/// Called at EL2 after the platform is installed.
unsafe fn publish_vm_state(
    config: &crate::config::Config,
    event_vm: u32,
    log_index: u32,
    state: VmLifecycleState,
    reason: VmStateReason,
    seq: u32,
) {
    let p = unsafe { platform() };
    p.publish_vm_state(VmStateEvent {
        vm: event_vm,
        state,
        reason,
        seq,
    });
    let name = config.vms.get(log_index as usize).map_or("?", |vm| vm.name);
    log_lock();
    p.puts("[Murus] vm-state vm=");
    p.puts(name);
    p.puts(" idx=");
    put_dec(p, log_index as u64);
    p.puts(" state=");
    p.puts(state.as_str());
    p.puts(" reason=");
    p.puts(reason.as_str());
    p.puts(" seq=");
    put_dec(p, seq as u64);
    p.putc(b'\n');
    log_unlock();
}

/// Logs the result of one external restart command with stable key names.
///
/// # Safety
/// Called at EL2 after the platform is installed.
unsafe fn log_external_restart(
    config: &crate::config::Config,
    kind: &str,
    log_index: u32,
    action: u32,
    seq: u32,
    reason: Option<VmStateReason>,
) {
    let p = unsafe { platform() };
    let name = config.vms.get(log_index as usize).map_or("?", |vm| vm.name);
    log_lock();
    p.puts("[Murus] external restart ");
    p.puts(kind);
    p.puts(" vm=");
    p.puts(name);
    p.puts(" idx=");
    put_dec(p, log_index as u64);
    p.puts(" action=");
    put_dec(p, action as u64);
    p.puts(" seq=");
    put_dec(p, seq as u64);
    if let Some(reason) = reason {
        p.puts(" reason=");
        p.puts(reason.as_str());
    }
    p.putc(b'\n');
    log_unlock();
}

/// Advances the accepted sequence number atomically. Returns `false` when
/// another core already accepted this or a newer sequence number.
fn advance_sequence(seq: u32) -> bool {
    let mut current = LAST_ACCEPTED_SEQ.load(Ordering::Acquire);
    loop {
        if seq <= current {
            return false;
        }
        match LAST_ACCEPTED_SEQ.compare_exchange_weak(
            current,
            seq,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => return true,
            Err(next) => current = next,
        }
    }
}

/// Polls the platform event channel and validates/handles at most one external
/// single-VM command (ADR-018).
///
/// The platform routes a command to the pCPU that owns its target VM, so the
/// target's `Vm` state is only read and written by its owning core. Validation
/// is the shared [`evaluate_command`] policy; a rejected command changes no
/// state and never advances the sequence number. An accepted command runs the
/// same [`reset_vm`] path as PSCI SYSTEM_RESET (INV-10) and publishes the
/// restart lifecycle transitions. EL2 never chooses to restart a VM on its own.
///
/// # Safety
/// Called at EL2 from a scheduling safe point (timer IRQ or idle loop).
unsafe fn service_platform_command() {
    let p = unsafe { platform() };
    let Some(cmd) = p.poll_platform_command() else {
        return;
    };
    let config = p.config();
    let mut names = [""; MAX_VMS];
    for (i, vm) in config.vms.iter().enumerate() {
        names[i] = vm.name;
    }
    let target = cmd.target_vm as usize;
    let valid = target < config.vms.len() && target < MAX_VMS;
    let target_halted = valid && unsafe { (*vm_ptr(target)).halted };
    let pending = valid && (RESTART_PENDING.load(Ordering::Acquire) & (1u32 << target)) != 0;
    let last = LAST_ACCEPTED_SEQ.load(Ordering::Acquire);
    let decision = evaluate_command(
        cmd.action,
        cmd.target_vm,
        cmd.seq,
        &names[..config.vms.len()],
        config.restart_allowlist,
        target_halted,
        pending,
        last,
    );
    let reject_log_index = cmd.target_vm;
    match decision {
        CommandDecision::Accept => {
            if !advance_sequence(cmd.seq) {
                unsafe {
                    publish_vm_state(
                        config,
                        u32::MAX,
                        reject_log_index,
                        VmLifecycleState::RestartRejected,
                        VmStateReason::StaleSeq,
                        cmd.seq,
                    );
                    log_external_restart(
                        config,
                        "rejected",
                        reject_log_index,
                        cmd.action,
                        cmd.seq,
                        Some(VmStateReason::StaleSeq),
                    );
                }
                return;
            }
            RESTART_PENDING.fetch_or(1u32 << target, Ordering::AcqRel);
            unsafe {
                publish_vm_state(
                    config,
                    cmd.target_vm,
                    cmd.target_vm,
                    VmLifecycleState::RestartAccepted,
                    VmStateReason::ExternalRestart,
                    cmd.seq,
                );
                log_external_restart(config, "accepted", cmd.target_vm, cmd.action, cmd.seq, None);
                if reset_vm(target) {
                    publish_vm_state(
                        config,
                        cmd.target_vm,
                        cmd.target_vm,
                        VmLifecycleState::RestartCompleted,
                        VmStateReason::ExternalRestart,
                        cmd.seq,
                    );
                    log_external_restart(
                        config,
                        "completed",
                        cmd.target_vm,
                        cmd.action,
                        cmd.seq,
                        None,
                    );
                    publish_vm_state(
                        config,
                        cmd.target_vm,
                        cmd.target_vm,
                        VmLifecycleState::Running,
                        VmStateReason::ExternalRestart,
                        cmd.seq,
                    );
                } else {
                    publish_vm_state(
                        config,
                        u32::MAX,
                        cmd.target_vm,
                        VmLifecycleState::RestartRejected,
                        VmStateReason::RebuildFailed,
                        cmd.seq,
                    );
                    log_external_restart(
                        config,
                        "rejected",
                        cmd.target_vm,
                        cmd.action,
                        cmd.seq,
                        Some(VmStateReason::RebuildFailed),
                    );
                }
            }
            RESTART_PENDING.fetch_and(!(1u32 << target), Ordering::AcqRel);
        }
        CommandDecision::Reject(reason) => unsafe {
            publish_vm_state(
                config,
                u32::MAX,
                reject_log_index,
                VmLifecycleState::RestartRejected,
                reason,
                cmd.seq,
            );
            log_external_restart(
                config,
                "rejected",
                reject_log_index,
                cmd.action,
                cmd.seq,
                Some(reason),
            );
        },
    }
}

/// Enumerates the SMMUv3 identification registers and records the audited
/// channels. At boot (`capture`) this fills the read-only ID snapshot; on a
/// later SMMU-owner rebuild it re-reads the registers and verifies they still
/// match that snapshot before allowing the five-step sequence to replay.
///
/// # Safety
/// At EL2 with `smmu_cfg.base` addressing the SMMUv3 MMIO window.
unsafe fn smmu_enumerate(
    platform: &'static dyn crate::platform::Platform,
    smmu_cfg: &crate::config::SmmuConfig,
    capture: bool,
) -> bool {
    let snap = unsafe { &mut *core::ptr::addr_of_mut!(SMMU_ID_SNAPSHOT) };
    let mut ok = true;
    let mut i = 0usize;
    while i < smmu::ID_REGISTER_COUNT {
        let value = unsafe { read_smmu_reg(smmu_cfg.base, smmu::AUDIT_REGISTER_OFFSETS[i]) };
        if capture {
            snap[i] = value;
        } else if snap[i] != value {
            ok = false;
        }
        i += 1;
    }
    platform.puts("[Murus] smmu audit coverage: table=");
    put_dec(platform, smmu_cfg.stream_table.len() as u64);
    platform.puts(" bytes registers=");
    put_dec(platform, smmu::AUDIT_REGISTER_COUNT as u64);
    platform.putc(b'\n');
    // Step 1 (enumeration): QEMU's machine-wide SMMUv3 has one MMIO window and
    // no EL3/secure firmware, alias window, or power/clock/reset controls.
    // Record checked vs N/A channels for the lock audit; the Phase 2 board
    // must extend this list.
    platform.puts("[smmu] enumerate channels: mmio=checked alias=N/A qemu-single-window secure_el3=N/A qemu-no-el3 power_clock_reset=N/A qemu-virt
");
    if !capture && !ok {
        platform.puts("[smmu] enumerate failed: identification registers changed\n");
    }
    ok
}

/// Rebuilds VM `index` (INV-10): clears every software-pending state tied to
/// the VM, clears its RAM partition, reloads the embedded image (or, for the
/// SMMU owner, the shim image and its descriptor), rewrites the boot/endpoint
/// descriptors and resets the guest context.
///
/// For the SMMU owner (`config.shim.vm == index`) the SMMU is returned to its
/// pre-shim state: lock/probe flags and the audited-register snapshot are
/// cleared and the shim is staged again. The next entry therefore replays the
/// full five-step sequence (enumerate, shim audit, lock, post-lock probe,
/// Linux handoff); no DMA or Linux runs before the lock.
///
/// # Safety
/// Called at EL2 on the target VM's owning core with `index` a live VM.
unsafe fn reset_vm(index: usize) -> bool {
    unsafe {
        let p = platform();
        let config = p.config();
        let vm_cfg = &config.vms[index];
        let linux = vm_cfg.kind == VmKind::Linux;
        let shim_vm = config.shim.is_some_and(|shim| shim.vm as usize == index);
        // Validate the image(s) this reset will reload before touching any VM
        // state or hardware. An invalid staged image fails the reset instead
        // of silently skipping the copy and reporting success.
        if shim_vm {
            // The SMMU owner reloads two staged images: the shim now and its
            // Linux image after the lock probe. Validate both before clearing
            // state so a corrupt owner image rejects the reset instead of
            // reporting completion and aborting the machine from the deferred
            // load path.
            if let Some(shim) = config.shim {
                if validate_shim_image(shim, vm_cfg).is_err() {
                    return false;
                }
            }
            if validate_vm_image(vm_cfg).is_err() {
                return false;
            }
        } else if validate_vm_image(vm_cfg).is_err() {
            return false;
        }
        if shim_vm {
            if let Some(smmu_cfg) = config.smmu {
                if !smmu_enumerate(p, smmu_cfg, false) {
                    return false;
                }
            }
        }
        let partition = vm_cfg.partition();
        let core = arch::sysregs::current_core();

        // INV-10: drop every software-pending event associated with the target.
        crate::ipc::clear_all_pending(index);
        crate::virtio::reset_vm(config, index);
        for (vcpu, sgi_slot) in SGI_PENDING[index].iter().enumerate() {
            (*pending_ptr(index, vcpu as u8)).clear();
            sgi_slot.store(0, Ordering::Release);
        }
        for (route_index, route) in config.irq_routes.iter().enumerate() {
            if route.vm as usize == index {
                let bit = 1u32 << route_index;
                if HOST_SPI_PENDING.fetch_and(!bit, Ordering::SeqCst) & bit != 0 {
                    p.gic_enable_spi(route.intid, core);
                }
            }
        }
        // Console RX queue and interactive focus tied to this VM.
        console_lock();
        CONSOLE_RX_HEAD[index] = 0;
        CONSOLE_RX_TAIL[index] = 0;
        CONSOLE_RX_COUNT[index] = 0;
        CONSOLE_RX_IMSC[index] = 0;
        CONSOLE_RX_NOTIFIED[index] = false;
        CONSOLE_DROPPED[index] = 0;
        for byte in CONSOLE_RX[index].iter_mut() {
            *byte = 0;
        }
        let clear_focus = CONSOLE_FOCUS == index as u8 + 1;
        if clear_focus {
            CONSOLE_FOCUS = 0;
        }
        console_unlock();
        if clear_focus {
            p.set_console_focus(0);
        }

        // SMMU owner: return to the pre-shim state so the next entry replays
        // the full five-step sequence. The audit ID snapshot is read-only and
        // stays as captured before any guest ran.
        if shim_vm {
            SMMU_LOCKED.store(false, Ordering::SeqCst);
            SMMU_PROBE_DONE.store(false, Ordering::SeqCst);
            SMMU_WINDOW_START.store(0, Ordering::SeqCst);
            let stored = core::ptr::addr_of_mut!(SMMU_LOCKED_REGS) as *mut u32;
            let mut i = 0usize;
            while i < smmu::AUDIT_REGISTER_COUNT {
                core::ptr::write_volatile(stored.add(i), 0);
                i += 1;
            }
        }

        let words = (partition.size / 8) as usize;
        let ptr = partition.base as *mut u64;
        for i in 0..words {
            core::ptr::write_volatile(ptr.add(i), 0);
        }
        let mut dtb_addr = 0u64;
        let mut dtb_size = 0usize;
        if linux {
            dtb_addr = partition.base + partition.size - FDT_MAX_SIZE as u64;
            dtb_size = core::cmp::min(vm_cfg.dtb.len(), FDT_MAX_SIZE);
        }
        if shim_vm {
            if let (Some(shim), Some(smmu_cfg)) = (config.shim, config.smmu) {
                if load_shim_image(shim, vm_cfg).is_err() {
                    return false;
                }
                core::ptr::copy_nonoverlapping(
                    smmu_cfg.stream_table.as_ptr(),
                    (vm_cfg.descriptor_base + config::PAGE_SIZE) as *mut u8,
                    smmu_cfg.stream_table.len(),
                );
                let desc = vm_cfg.descriptor_base as *mut u64;
                core::ptr::write_volatile(desc.add(0), smmu::SHIM_MAGIC);
                core::ptr::write_volatile(desc.add(1), index as u64);
                core::ptr::write_volatile(desc.add(2), smmu_cfg.base);
                core::ptr::write_volatile(desc.add(3), vm_cfg.descriptor_base + config::PAGE_SIZE);
                core::ptr::write_volatile(desc.add(4), smmu_cfg.stream_table_base);
                core::ptr::write_volatile(desc.add(5), smmu_cfg.stream_table_base & 0xFFFF_FFFF);
                core::ptr::write_volatile(desc.add(6), smmu_cfg.stream_table_base >> 32);
                core::ptr::write_volatile(
                    desc.add(7),
                    (smmu::STRTAB_CFG_FMT_LINEAR | smmu_cfg.log2size as u32) as u64,
                );
                core::ptr::write_volatile(desc.add(8), smmu::SHIM_CR0 as u64);
                core::ptr::write_volatile(desc.add(9), u64::from(smmu_cfg.inject_unauthorized));
                core::ptr::write_volatile(desc.add(10), partition.guest_stack_addr());
                core::ptr::write_volatile(desc.add(11), smmu::UNAUTHORIZED_SID as u64);
                core::ptr::write_volatile(desc.add(12), smmu_cfg.stream_table.len() as u64);
            }
        } else {
            if load_vm_image(vm_cfg).is_err() {
                return false;
            }
            if dtb_size != 0 {
                core::ptr::copy_nonoverlapping(vm_cfg.dtb.as_ptr(), dtb_addr as *mut u8, dtb_size);
            }
        }
        if !linux && !shim_vm {
            let desc = vm_cfg.descriptor_base as *mut u64;
            core::ptr::write_volatile(desc.add(0), BOOT_INFO_MAGIC);
            core::ptr::write_volatile(desc.add(1), index as u64);
            core::ptr::write_volatile(desc.add(2), partition.counter_addr());
            let (ipc_base, ipc_channel, ipc_irq) = ipc_descriptor_fields(config, index, &partition);
            core::ptr::write_volatile(desc.add(3), ipc_base);
            core::ptr::write_volatile(desc.add(4), vm_cfg.uart_base);
            core::ptr::write_volatile(desc.add(5), partition.guest_stack_addr());
            core::ptr::write_volatile(desc.add(6), ipc_channel);
            core::ptr::write_volatile(desc.add(7), ipc_irq);
        }
        // Rewrite the endpoint table on reset so a reset VM never observes
        // stale endpoints, matching the cold-boot descriptor population.
        write_ipc_endpoint_table(config, index);
        let mut entry = partition.base + vm_cfg.entry_offset;
        let mut x0 = if linux {
            dtb_addr
        } else {
            vm_cfg.descriptor_base
        };
        if shim_vm {
            if let Some(shim) = config.shim {
                entry = partition.base + shim.entry_offset;
                x0 = vm_cfg.descriptor_base;
            }
        }
        let vm = &mut *vm_ptr(index);
        for ctx in vm.contexts.iter_mut() {
            *ctx = GuestContext::new_entry(0, 0, 0);
        }
        vm.contexts[0] = GuestContext::new_entry(entry, x0, partition.guest_stack_addr());
        vm.vcpu_halted = if vm_cfg.vcpus > 1 {
            (((1u32 << vm_cfg.vcpus) - 1) & !1u32) as u8
        } else {
            0
        };
        vm.halted = false;
        vm.cntvoff = p.read_cntpct();
        (*gic_state_ptr(index)).reset_with_vcpus(vm_cfg.vcpus);
        arch::fp::zero_state(index);
        arch::fp::invalidate(core);
        true
    }
}

/// Reads one 32-bit SMMUv3 register at EL2.
///
/// # Safety
/// `base + offset` must be the SMMUv3 MMIO window, which EL2 can access.
unsafe fn read_smmu_reg(base: u64, offset: u64) -> u32 {
    unsafe { core::ptr::read_volatile((base + offset) as *const u32) }
}

/// EL2 audit + lock handler invoked by the shim's `hvc #2`.
///
/// Reads every stream-table byte and every audited register back from
/// hardware, compares the table against the build-time expectation (hash +
/// semantic check of all 64 entries), compares the read-only identification
/// registers against the pre-shim snapshot, compares every programmable
/// register with the build-time expected value, and verifies the combined
/// state hash. On any mismatch it logs the failing categories and exits
/// without locking or entering Linux (SA-003-1). On success it switches the
/// owner VM's VTTBR to the locked stage-2 table (PCIe mapped, SMMU MMIO mapped
/// [`Access::None`]), which revokes every write path to the SMMU.
///
/// # Safety
/// Called at EL2 from `hv_sync_handler` with the shim as the current VM and
/// `ctx` pointing at its guest context.
unsafe fn smmu_config_done(core: usize, ctx: *mut GuestContext) {
    let p = unsafe { platform() };
    let config = p.config();
    let (Some(smmu_cfg), Some(pcie_cfg)) = (config.smmu, config.pcie) else {
        p.puts("[smmu] config error: hvc #2 without SMMU configuration\n");
        p.exit(6);
    };
    let current = unsafe { sched_ref(core).current() };
    if current.index() != smmu_cfg.owner_vm as usize || SMMU_LOCKED.load(Ordering::SeqCst) {
        p.puts("[smmu] unexpected SMMU configuration-done hypercall\n");
        p.exit(2);
    }

    // Read the stream table the shim programmed from the owner's memory.
    let table_ptr = smmu_cfg.stream_table_base as *const u8;
    let table = unsafe { core::slice::from_raw_parts(table_ptr, smmu_cfg.stream_table.len()) };
    // Do not zero-initialize this array with an ordinary aggregate literal:
    // LLVM may lower it to NEON stores, which are forbidden at EL2 (fp-audit).
    let mut regs_buf = core::mem::MaybeUninit::<[u32; smmu::AUDIT_REGISTER_COUNT]>::uninit();
    let regs_ptr = regs_buf.as_mut_ptr() as *mut u32;
    let mut i = 0usize;
    while i < smmu::AUDIT_REGISTER_COUNT {
        unsafe {
            core::ptr::write_volatile(
                regs_ptr.add(i),
                read_smmu_reg(smmu_cfg.base, smmu::AUDIT_REGISTER_OFFSETS[i]),
            );
        }
        i += 1;
    }
    let regs = unsafe { &*regs_buf.as_ptr() };

    let actual_table_hash = smmu::fnv1a64(table);
    let actual_state_hash = smmu::state_hash(table, regs);
    let table_ok = smmu::validate_stream_table(
        table,
        smmu_cfg.log2size,
        smmu_cfg.hash,
        pcie_cfg.devices,
        (smmu_cfg.owner_vm as u16) + 1,
    )
    .is_ok();
    let table_hash_ok = actual_table_hash == smmu_cfg.hash;

    let snap = unsafe { &*core::ptr::addr_of!(SMMU_ID_SNAPSHOT) };
    let mut ids_ok = true;
    let mut j = 0usize;
    while j < smmu::ID_REGISTER_COUNT {
        if regs[j] != snap[j] {
            ids_ok = false;
        }
        j += 1;
    }

    let mut expected_buf = core::mem::MaybeUninit::<[u32; smmu::AUDIT_REGISTER_COUNT]>::uninit();
    unsafe {
        smmu::expected_registers_into(
            expected_buf.as_mut_ptr() as *mut u32,
            smmu_cfg.stream_table_base,
            smmu_cfg.log2size,
        );
    }
    let expected = unsafe { &*expected_buf.as_ptr() };
    let mut regs_ok = true;
    let mut k = smmu::ID_REGISTER_COUNT;
    while k < smmu::AUDIT_REGISTER_COUNT {
        if regs[k] != expected[k] {
            regs_ok = false;
        }
        k += 1;
    }
    let state_ok = actual_state_hash == smmu_cfg.state_hash;

    if !(table_ok && table_hash_ok && ids_ok && regs_ok && state_ok) {
        log_lock();
        p.puts("[smmu] audit failed table=");
        p.putc(if table_ok { b'1' } else { b'0' });
        p.puts(" table_hash=");
        p.putc(if table_hash_ok { b'1' } else { b'0' });
        p.puts(" ids=");
        p.putc(if ids_ok { b'1' } else { b'0' });
        p.puts(" registers=");
        p.putc(if regs_ok { b'1' } else { b'0' });
        p.puts(" state_hash_ok=");
        p.putc(if state_ok { b'1' } else { b'0' });
        p.puts(" table_hash=");
        put_hex(p, actual_table_hash);
        p.puts(" expected_table_hash=");
        put_hex(p, smmu_cfg.hash);
        p.puts(" state_hash=");
        put_hex(p, actual_state_hash);
        p.puts(" expected_state_hash=");
        put_hex(p, smmu_cfg.state_hash);
        let mut m = smmu::ID_REGISTER_COUNT;
        while m < smmu::AUDIT_REGISTER_COUNT {
            if regs[m] != expected[m] {
                p.puts(" reg[");
                put_dec(p, m as u64);
                p.puts("]=");
                put_hex(p, regs[m] as u64);
                p.puts(" expected=");
                put_hex(p, expected[m] as u64);
            }
            m += 1;
        }
        p.putc(b'\n');
        log_unlock();
        p.puts("[smmu] audit failed: refusing to lock; service VM Linux not entered\n");
        p.exit(1);
    }

    log_lock();
    p.puts("[smmu] audit ok entries=");
    put_dec(
        p,
        (smmu_cfg.stream_table.len() / config::SMMU_STE_SIZE) as u64,
    );
    p.puts(" registers=");
    put_dec(p, smmu::AUDIT_REGISTER_COUNT as u64);
    p.puts(" table_hash=");
    put_hex(p, actual_table_hash);
    p.puts(" state_hash=");
    put_hex(p, actual_state_hash);
    p.putc(b'\n');
    log_unlock();

    // Lock: switch this VM's stage-2 table to the locked one. `set_vttbr`
    // performs TLBI VMALLS12E1IS + DSB/ISB after the write.
    let locked_pa = unsafe { core::ptr::addr_of!(SMMU_LOCKED_STAGE2.0) as u64 };
    unsafe { arch::sysregs::set_vttbr(current.vmid(), locked_pa) };
    let window_ticks = p
        .read_cntpct()
        .wrapping_sub(SMMU_WINDOW_START.load(Ordering::SeqCst));
    let stored = core::ptr::addr_of_mut!(SMMU_LOCKED_REGS) as *mut u32;
    let mut z = 0usize;
    while z < smmu::AUDIT_REGISTER_COUNT {
        unsafe { core::ptr::write_volatile(stored.add(z), regs[z]) };
        z += 1;
    }
    SMMU_LOCKED.store(true, Ordering::SeqCst);
    unsafe { (*ctx).x[0] = 0 };
    log_lock();
    p.puts("[smmu] lock ok vm=");
    put_dec(p, current.index() as u64);
    p.puts(" vttbr_table=");
    put_hex(p, locked_pa);
    p.puts(" pcie_mapped=1 smmu_mmio=AccessNone window_ticks=");
    put_dec(p, window_ticks);
    p.putc(b'\n');
    log_unlock();
}

/// Handles the post-lock SMMU write probe (SA-003-3).
///
/// After [`smmu_config_done`] revoked the SMMU mapping, the shim attempts one
/// write to the SMMUv3 MMIO window. That instruction must raise a stage-2
/// permission fault. This handler proves the fault is a write into the SMMU
/// window, reads every audited register back and compares it with the lock-time
/// snapshot (state unchanged), logs the evidence, and then switches the owner
/// VM's context to its Linux kernel entry (x0 = DTB) under the same locked
/// stage-2 table.
///
/// Returns `true` when the fault was the expected probe and the VM has been
/// switched to Linux; returns `false` for any other data abort.
///
/// # Safety
/// Called at EL2 from `hv_sync_handler` for an EC=0x24 data abort.
unsafe fn smmu_handle_probe_fault(core: usize, esr: u64) -> bool {
    let p = unsafe { platform() };
    let config = p.config();
    let Some(smmu_cfg) = config.smmu else {
        return false;
    };
    if !SMMU_LOCKED.load(Ordering::SeqCst) || SMMU_PROBE_DONE.load(Ordering::SeqCst) {
        return false;
    }
    let current = unsafe { sched_ref(core).current() };
    if current.index() != smmu_cfg.owner_vm as usize {
        return false;
    }
    let far = unsafe { arch::sysregs::read_far_el2() };
    if far < smmu_cfg.base || far >= smmu_cfg.base.saturating_add(smmu_cfg.size) {
        return false;
    }
    let write = ((esr >> 6) & 1) != 0;
    if !write {
        return false;
    }
    let stored = unsafe { &*core::ptr::addr_of!(SMMU_LOCKED_REGS) };
    let mut unchanged = true;
    let mut i = 0usize;
    while i < smmu::AUDIT_REGISTER_COUNT {
        let v = unsafe { read_smmu_reg(smmu_cfg.base, smmu::AUDIT_REGISTER_OFFSETS[i]) };
        if v != stored[i] {
            unchanged = false;
        }
        i += 1;
    }
    log_lock();
    p.puts("[smmu] lock probe fault vm");
    put_dec(p, current.index() as u64);
    p.puts(" write=");
    p.putc(if write { b'1' } else { b'0' });
    p.puts(" esr=");
    put_hex(p, esr);
    p.puts(" far=");
    put_hex(p, far);
    p.puts(" state_unchanged=");
    p.putc(if unchanged { b'1' } else { b'0' });
    p.putc(b'\n');
    log_unlock();
    if !unchanged {
        p.puts("[smmu] LOCK FAILED: SMMU state changed after lock\n");
        p.exit(2);
    }

    // Only now, with the SMMU locked, stage the service VM's Linux image
    // and DTB into its partition, then switch from the shim to Linux. The
    // locked stage-2 table maps the RAM, DTB and PCIe windows and has revoked
    // the SMMU MMIO mapping.
    let vm_cfg = &config.vms[current.index()];
    let partition = vm_cfg.partition();
    if vm_cfg.dtb.is_empty() || vm_cfg.dtb.len() > FDT_MAX_SIZE {
        p.puts("[smmu] LOCK FAILED: missing service Linux DTB\n");
        p.exit(2);
    }
    let linux_entry = partition.base + vm_cfg.entry_offset;
    let dtb_addr = partition.base + partition.size - FDT_MAX_SIZE as u64;
    if unsafe { load_vm_image(vm_cfg) }.is_err() {
        p.puts("[smmu] LOCK FAILED: invalid service Linux image\n");
        p.exit(2);
    }
    unsafe {
        core::ptr::copy_nonoverlapping(vm_cfg.dtb.as_ptr(), dtb_addr as *mut u8, vm_cfg.dtb.len());
    }
    SMMU_PROBE_DONE.store(true, Ordering::SeqCst);
    let vm = unsafe { &mut *vm_ptr(current.index()) };
    vm.contexts[0] = GuestContext::new_entry(linux_entry, dtb_addr, partition.guest_stack_addr());
    vm.vcpu_halted = if vm_cfg.vcpus > 1 {
        (((1u32 << vm_cfg.vcpus) - 1) & !1u32) as u8
    } else {
        0
    };
    vm.halted = false;
    log_lock();
    p.puts("[smmu] shim->linux switch vm");
    put_dec(p, current.index() as u64);
    p.puts(" entry=");
    put_hex(p, linux_entry);
    p.puts(" dtb=");
    put_hex(p, dtb_addr);
    p.putc(b'\n');
    log_unlock();
    true
}

/// Injects the guest's expired virtual timer as a virtual Group 1 IRQ.
///
/// The guest's `CNTV_CTL_EL0`/`CNTV_CVAL_EL0` are part of the per-VM context
/// (and were just restored to hardware by `restore_sysregs`). The virtual
/// counter is `CNTPCT - CNTVOFF_EL2`; when the timer is enabled, unmasked and
/// expired, a pending virtual interrupt for the virtual timer PPI is written
/// into a free `ICH_LR`.
///
/// # Safety
/// Must be called at EL2 for VM `id` immediately before `eret` into it.
unsafe fn inject_vtimer_if_needed(id: VmId, vcpu: u8) {
    let vm = unsafe { &*vm_ptr(id.index()) };
    let pending = unsafe { &mut *pending_ptr(id.index(), vcpu) };
    // Drain interrupts queued while every LR was occupied or while the target
    // vCPU was not scheduled. The queue ordering is priority based.
    while let Some(intid) = pending.peek() {
        let priority = pending
            .peek_priority()
            .unwrap_or(crate::vgic::DEFAULT_PRIORITY);
        if !guest_irq_enabled_vcpu(id, vcpu, intid)
            || !unsafe { arch::sysregs::vgic_inject_virtual(intid, priority) }
        {
            break;
        }
        let _ = pending.pop();
    }
    // Static IPC doorbells are coalescible: deliver each pending channel's
    // virtual IRQ on the target vCPU when its LR is available and enabled.
    let ipc_config = unsafe { platform() }.config();
    let ipc_mask = crate::ipc::pending_mask(id.index());
    if ipc_mask != 0 {
        for (ch_index, ch) in ipc_config.ipc.iter().enumerate() {
            let bit = 1u32 << ch_index;
            if ch.to as usize != id.index() || ipc_mask & bit == 0 {
                continue;
            }
            let target = irq_target_vcpu(id, ch.irq, 0);
            if target != vcpu {
                continue;
            }
            if guest_irq_enabled_vcpu(id, target, ch.irq)
                && unsafe {
                    arch::sysregs::vgic_inject_virtual(ch.irq, irq_priority(id, target, ch.irq))
                }
            {
                crate::ipc::clear_pending(id.index(), ch_index);
            }
        }
    }
    // Interactive UART RX: only inject for queued data while RXIM is set and
    // the UART's route names this vCPU.
    unsafe { console_inject_rx(id, vcpu) };
    // A virtio backend event was posted by another core. Deliver it to the
    // route's target vCPU; if that vCPU is not current, leave the event
    // pending so its next entry takes it (a coalescible virtio interrupt).
    let virtio_intid = crate::virtio::take_pending(id.index());
    if virtio_intid != 0 {
        let target = irq_target_vcpu(id, virtio_intid, 0);
        if target != vcpu {
            crate::virtio::request_irq(id.index(), virtio_intid);
        } else {
            let priority = irq_priority(id, target, virtio_intid);
            if (!guest_irq_enabled_vcpu(id, target, virtio_intid)
                || !unsafe { arch::sysregs::vgic_inject_virtual(virtio_intid, priority) })
                && !unsafe { queue_irq(id, target, virtio_intid) }
            {
                crate::virtio::request_irq(id.index(), virtio_intid);
            }
            if let Some((route_index, _)) = unsafe { platform() }
                .config()
                .irq_routes
                .iter()
                .enumerate()
                .find(|(_, r)| r.intid == virtio_intid && r.vm as usize == id.index())
            {
                log_spi_route(unsafe { platform() }.config(), route_index, virtio_intid);
            }
        }
    }
    if !guest_irq_enabled_vcpu(id, vcpu, arch::sysregs::VGIC_VTIMER_INTID) {
        return;
    }
    let vcpu_usize = vcpu as usize;
    let ctx = &vm.contexts[vcpu_usize];
    if ctx.cntv_ctl_el0 & 0x3 != 0x1 {
        return;
    }
    let now = unsafe { platform() }.read_cntpct().wrapping_sub(vm.cntvoff);
    if now >= ctx.cntv_cval_el0
        && !unsafe {
            arch::sysregs::vgic_inject_virtual(
                arch::sysregs::VGIC_VTIMER_INTID,
                irq_priority(id, vcpu, arch::sysregs::VGIC_VTIMER_INTID),
            )
        }
    {
        let _ = unsafe { queue_irq(id, vcpu, arch::sysregs::VGIC_VTIMER_INTID) };
    }
}

/// Returns the stage-2 root table PA that must be installed for VM `index`.
///
/// Once the SMMU is locked, the service VM's shim table is replaced by
/// the locked table (PCIe mapped, SMMU MMIO revoked) for every entry and
/// scheduler switch, including after the shim transitions to Linux.
fn vm_stage2_root(index: usize) -> u64 {
    let locked = SMMU_LOCKED.load(Ordering::SeqCst);
    // SAFETY: `platform()` is the static platform installed before any VM
    // runs; its config is immutable.
    if locked
        && unsafe { platform() }
            .config()
            .smmu
            .is_some_and(|s| s.owner_vm as usize == index)
    {
        // SAFETY: the locked table is a static, page-aligned stage-2 root that
        // is only built before the lock is published.
        unsafe { core::ptr::addr_of!(SMMU_LOCKED_STAGE2.0) as u64 }
    } else {
        // SAFETY: `index` comes from a validated config VM id (< MAX_VMS).
        unsafe { core::ptr::addr_of!(VM_STAGE2[index].0) as u64 }
    }
}

/// EL2 synchronous trap entry point, called by the vector assembly.
///
/// Decodes `ESR_EL2.EC`: HVC/SMC PSCI calls, hypercalls (YIELD/LOG),
/// virtual PL011 and ID-register emulation; any other synchronous exception
/// records evidence and terminates the faulting VM while the other VMs keep
/// running.
///
/// # Safety
/// Called by the vector-table assembly with `x0 = GuestContext pointer` and the
/// GPRs already saved into `ctx.x`.
#[no_mangle]
pub unsafe extern "C" fn hv_sync_handler(ctx: *mut GuestContext) -> ! {
    unsafe {
        el2_nesting_enter();
        arch::context::save_sysregs(&mut *ctx);

        let esr = arch::sysregs::read_esr();
        let ec = (esr >> 26) & 0x3F;
        let imm = (esr & 0xFFFF) as u16;
        let core = arch::sysregs::current_core();

        // HVC #5 is the return from the EL1 FP/SIMD context helper. The helper
        // has already saved the outgoing state and restored the incoming one;
        // switch stage-2 and enter the selected guest.
        if ec == 0x16 && imm == 5 {
            if let Some((to, to_vcpu, scratch_vm, save)) = arch::fp::take_pending(core) {
                if save {
                    arch::fp::clear_scratch(scratch_vm);
                }
                arch::fp::set_active(core, to, to_vcpu);
                el2_nesting_leave();
                enter_guest_raw(core, VmId::from_index(to), to_vcpu)
            }
            let p = platform();
            p.puts("[Murus] internal error: unexpected HVC #5\n");
            p.exit(5);
        }

        // Post-lock SMMU write probe (SA-003-3). Must precede generic
        // device emulation because the SMMU window is not an emulated device.
        if ec == 0x24 && smmu_handle_probe_fault(core, esr) {
            el2_nesting_leave();
            arch::context::restore_sysregs(&*ctx);
            arch::context::restore_and_eret(ctx);
        }
        if ec == 0x24 && emulate_uart(ctx, esr) {
            el2_nesting_leave();
            arch::context::restore_sysregs(&*ctx);
            arch::context::restore_and_eret(ctx);
        }
        if ec == 0x24 && emulate_gic(ctx, esr) {
            el2_nesting_leave();
            arch::context::restore_sysregs(&*ctx);
            arch::context::restore_and_eret(ctx);
        }
        let current = sched_ref(core).current();
        if ec == 0x24 && crate::virtio::emulate(ctx, esr, current, platform().config()) {
            el2_nesting_leave();
            arch::context::restore_sysregs(&*ctx);
            arch::context::restore_and_eret(ctx);
        }
        let cur_vcpu = sched_ref(core).current_vcpu();
        if ec == 0x18 && emulate_gic_sgi(ctx, esr, current, cur_vcpu) {
            el2_nesting_leave();
            arch::context::restore_sysregs(&*ctx);
            arch::context::restore_and_eret(ctx);
        }
        if ec == 0x18 && emulate_id_read(ctx, esr) {
            el2_nesting_leave();
            arch::context::restore_sysregs(&*ctx);
            arch::context::restore_and_eret(ctx);
        }

        // PSCI over trapped SMC (HCR_EL2.TSC), or HVC #0 when x0 carries a PSCI
        // function ID. Existing hypercalls keep their immediate encoding.
        if ec == 0x17 || (ec == 0x16 && is_psci_id((*ctx).x[0])) {
            let id = (*ctx).x[0];
            let ret = handle_psci(ctx, id);
            (*ctx).x[0] = ret;
            // HVC leaves ELR_EL2 at the following instruction, but a trapped
            // SMC (HCR_EL2.TSC) leaves ELR_EL2 at the SMC itself; skip only
            // the SMC instruction in that case.
            if ec == 0x17 {
                (*ctx).pc = (*ctx).pc.wrapping_add(4);
            }
            el2_nesting_leave();
            arch::context::restore_sysregs(&*ctx);
            arch::context::restore_and_eret(ctx);
        }

        if ec == 0x16 {
            match imm {
                // hvc #0 = YIELD: yield and switch to the next VM.
                0 => switch_next(core),
                // hvc #1 = LOG: print x0 and return to the same guest.
                1 => {
                    let p = platform();
                    let arg = (*ctx).x[0];
                    let vm = sched_ref(core).current();
                    p.puts("[hypercall] vm");
                    put_dec(p, vm.index() as u64);
                    p.puts(" LOG ");
                    put_hex(p, arg);
                    p.putc(b'\n');
                    el2_nesting_leave();
                    arch::context::restore_sysregs(&*ctx);
                    arch::context::restore_and_eret(ctx);
                }
                // hvc #2 = SMMU_SYNC: audit + lock, return to the shim.
                2 if platform()
                    .config()
                    .smmu
                    .is_some_and(|s| s.owner_vm as usize == current.index()) =>
                {
                    smmu_config_done(core, ctx);
                    el2_nesting_leave();
                    arch::context::restore_sysregs(&*ctx);
                    arch::context::restore_and_eret(ctx);
                }
                // hvc #3 = SHIM_FAILURE: report and terminate.
                3 if platform()
                    .config()
                    .smmu
                    .is_some_and(|s| s.owner_vm as usize == current.index()) =>
                {
                    let p = platform();
                    let arg = (*ctx).x[0];
                    p.puts("[smmu] shim failure x0=");
                    put_dec(p, arg);
                    if arg == 1 {
                        p.puts(" (CR0ACK timeout)\n");
                    } else {
                        p.puts(" (post-lock write was not trapped)\n");
                    }
                    p.exit(5);
                }
                // hvc #4 = IPC doorbell (ADR-008): x0 is the static channel
                // capability. Only the configured sender may ring; the target
                // must be live. The receiver observes the ring and gets the
                // channel's virtual IRQ at its next EL2 entry.
                crate::ipc::IPC_DOORBELL_HVC => {
                    let p = platform();
                    let config = p.config();
                    let channel = (*ctx).x[0] as usize;
                    let mut status = crate::ipc::IPC_ERR_INVALID;
                    if channel < config.ipc.len() {
                        let ch = &config.ipc[channel];
                        if ch.from as usize == current.index() {
                            if vm_is_halted(ch.to as usize) {
                                status = crate::ipc::IPC_ERR_NOT_READY;
                            } else {
                                crate::ipc::set_pending(ch.to as usize, channel);
                                status = crate::ipc::IPC_OK;
                            }
                        }
                    }
                    (*ctx).x[0] = status;
                    el2_nesting_leave();
                    arch::context::restore_sysregs(&*ctx);
                    arch::context::restore_and_eret(ctx);
                }
                // hvc #6 = same-VM SGI injection (ADR-017 INV-7):
                // x0 = target vCPU index within the caller VM, x1 = SGI INTID
                // (0..=15). Returns SGI_OK / SGI_INVALID / SGI_NOT_READY.
                // There is no VM selector; the target is always in the caller.
                6 => {
                    let p = platform();
                    let config = p.config();
                    let vm_index = current.index();
                    let target = (*ctx).x[0];
                    let intid = (*ctx).x[1];
                    let cur_vcpu = sched_ref(core).current_vcpu();
                    let cfg = &config.vms[vm_index];
                    let status = if target >= cfg.vcpus as u64 || intid > 15 {
                        crate::vgic::SGI_INVALID
                    } else if vm_vcpu_is_halted(vm_index, target as u8) {
                        crate::vgic::SGI_NOT_READY
                    } else {
                        sgi_set(vm_index, target as u8, intid as u32);
                        if target as u8 == cur_vcpu
                            && guest_irq_enabled_vcpu(current, target as u8, intid as u32)
                            && arch::sysregs::vgic_inject_virtual(
                                intid as u32,
                                irq_priority(current, target as u8, intid as u32),
                            )
                        {
                            SGI_PENDING[vm_index][target as usize]
                                .fetch_and(!(1u32 << intid), Ordering::Release);
                        }
                        crate::vgic::SGI_OK
                    };
                    log_irq_overflow(vm_index);
                    (*ctx).x[0] = status;
                    el2_nesting_leave();
                    arch::context::restore_sysregs(&*ctx);
                    arch::context::restore_and_eret(ctx);
                }
                _ => {
                    let p = platform();
                    p.puts("[Murus] unknown hypercall imm=");
                    put_dec(p, imm as u64);
                    p.putc(b'\n');
                    (*ctx).x[0] = u64::MAX;
                    el2_nesting_leave();
                    arch::context::restore_sysregs(&*ctx);
                    arch::context::restore_and_eret(ctx);
                }
            }
        }

        // Not an emulated trap: a guest fault (including FP/SIMD trap or an
        // unhandled data abort). Record evidence, terminate the faulting VM,
        // and continue scheduling the other VMs.
        FAULTED.store(true, Ordering::SeqCst);
        let p = platform();
        let current = sched_ref(core).current();
        log_lock();
        p.puts("[Murus] guest fault vm");
        put_dec(p, current.index() as u64);
        p.puts(" core=");
        put_dec(p, core as u64);
        p.puts(" ec=");
        put_hex(p, ec);
        p.puts(" esr=");
        put_hex(p, esr);
        p.puts(" elr=");
        put_hex(p, arch::sysregs::read_elr_el2());
        p.puts(" far=");
        put_hex(p, arch::sysregs::read_far_el2());
        p.puts(" hpfar=");
        put_hex(p, arch::sysregs::read_hpfar_el2());
        p.putc(b'\n');
        log_unlock();
        (*vm_ptr(current.index())).halted = true;
        publish_vm_state(
            p.config(),
            current.index() as u32,
            current.index() as u32,
            VmLifecycleState::GuestFault,
            VmStateReason::GuestFault,
            0,
        );
        publish_vm_state(
            p.config(),
            current.index() as u32,
            current.index() as u32,
            VmLifecycleState::Halted,
            VmStateReason::GuestFault,
            0,
        );
        el2_nesting_leave();
        switch_next(core);
    }
}

/// EL2 IRQ trap entry point (CNTHP timer; later vTimer/maintenance PPIs).
///
/// # Safety
/// Called by the vector-table assembly with `x0 = GuestContext pointer` and the
/// GPRs already saved into `ctx.x`.
#[no_mangle]
pub unsafe extern "C" fn hv_irq_handler(ctx: *mut GuestContext) -> ! {
    unsafe {
        el2_nesting_enter();
        arch::context::save_sysregs(&mut *ctx);
        let p = platform();
        let core = arch::sysregs::current_core();
        let fp_helper = arch::fp::pending_active(core);
        match p.on_el2_irq() {
            El2Irq::Timer => {
                // Drain host console input on every 1 ms tick; focus routing is
                // global and the per-VM RX FIFOs are consumed by guests later.
                console_poll(p);
                // Bounded scheduling safe point: accept at most one platform
                // external command per tick (ADR-018). The platform routes a
                // command to the owning pCPU and validation is O(VMs).
                service_platform_command();
                if fp_helper {
                    // The EL1 FP/SIMD helper is mid-switch. Never switch vCPUs
                    // from under it: its target is already recorded as the
                    // scheduler's current vCPU, so a switch here would save
                    // the wrong vGIC and overwrite the helper's pending state.
                    // Re-arm the timer and resume the helper to its HVC #5.
                    let (before, after) = p.timer_reload();
                    *last_reload_ptr(core) = (before, after);
                    el2_nesting_leave();
                    arch::context::restore_sysregs(&*ctx);
                    arch::context::restore_and_eret(ctx);
                }
                // The shim window (map SMMU MMIO -> program -> audit ->
                // lock) is non-preemptible. Until the shim signals completion
                // and EL2 locks the SMMU, keep the owner VM's shim running
                // instead of switching VMs and re-installing its shim
                // stage-2 table.
                let current = sched_ref(core).current();
                let shim_window = p.config().smmu.is_some()
                    && !SMMU_LOCKED.load(Ordering::SeqCst)
                    && p.config()
                        .shim
                        .is_some_and(|shim| shim.vm == current.index() as u8);
                if shim_window {
                    // The shim window must stay non-preemptible, but the
                    // physical CNTHP timer is level-triggered: returning to
                    // the shim without re-arming it re-pends PPI 26 forever
                    // and starves the shim (regression under QEMU 10.x).
                    // Re-arm the same 1 ms EL2 quantum before returning.
                    let (before, after) = p.timer_reload();
                    *last_reload_ptr(core) = (before, after);
                    el2_nesting_leave();
                    arch::context::restore_sysregs(&*ctx);
                    arch::context::restore_and_eret(ctx);
                }
                el2_nesting_leave();
                switch_next(core)
            }
            El2Irq::Maintenance => {
                let completed = arch::sysregs::vgic_completed_intids();
                arch::sysregs::vgic_handle_maintenance();
                let current = sched_ref(core).current();
                let current_vcpu = sched_ref(core).current_vcpu();
                for id in completed {
                    for (route_index, route) in p.config().irq_routes.iter().enumerate() {
                        if route.intid == id
                            && route.vm == current.index() as u8
                            && route.vcpu == current_vcpu
                        {
                            let bit = 1u32 << route_index;
                            if HOST_SPI_PENDING.fetch_and(!bit, Ordering::SeqCst) & bit != 0 {
                                p.gic_enable_spi(id, core);
                            }
                        }
                    }
                }
                #[cfg(feature = "test-run")]
                {
                    use core::sync::atomic::{AtomicBool, Ordering};
                    static MAINT_SEEN: AtomicBool = AtomicBool::new(false);
                    if !MAINT_SEEN.swap(true, Ordering::Relaxed) {
                        log_lock();
                        p.puts("[vgic maint] maintenance interrupt core=");
                        p.putc(b'0' + core as u8);
                        p.puts("\n");
                        log_unlock();
                    }
                }
            }
            El2Irq::Spi(intid) => {
                // Forward a routed SPI to the vCPU named by its route as a
                // virtual Group 1 IRQ, using that vCPU's priority and GIC
                // enable view. All routed SPIs get the same physical
                // mask/pending bookkeeping (previously only INTx 35..38).
                let current = sched_ref(core).current();
                let current_vcpu = sched_ref(core).current_vcpu();
                let config = p.config();
                if let Some((route_index, route)) = config
                    .irq_routes
                    .iter()
                    .enumerate()
                    .find(|(_, r)| r.intid == intid)
                {
                    p.gic_disable_spi(intid);
                    if route.vm as usize == current.index() {
                        log_spi_route(config, route_index, intid);
                        let target = route.vcpu;
                        let bit = 1u32 << route_index;
                        HOST_SPI_PENDING.fetch_or(bit, Ordering::SeqCst);
                        let mut injected = false;
                        if !fp_helper
                            && target == current_vcpu
                            && guest_irq_enabled_vcpu(current, target, intid)
                        {
                            injected = arch::sysregs::vgic_inject_virtual(
                                intid,
                                irq_priority(current, target, intid),
                            );
                        }
                        if !injected && !queue_irq(current, target, intid) {
                            // The queue counts the overflow; release the line
                            // so a later delivery attempt is not lost.
                            HOST_SPI_PENDING.fetch_and(!bit, Ordering::SeqCst);
                            p.gic_enable_spi(intid, core);
                        }
                    }
                }
            }
            El2Irq::Spurious => {}
        }
        let current = sched_ref(core).current();
        let current_vcpu = sched_ref(core).current_vcpu();
        el2_nesting_leave();
        arch::context::restore_sysregs(&*ctx);
        if !fp_helper {
            inject_vtimer_if_needed(current, current_vcpu);
        }
        arch::context::restore_and_eret(ctx);
    }
}

/// Handler for unexpected exceptions taken at EL2 (hypervisor bug).
///
/// # Safety
/// Called from the EL2 vector table; never returns.
#[no_mangle]
pub unsafe extern "C" fn el2_unexpected_handler() -> ! {
    unsafe {
        let core = arch::sysregs::current_core();
        let nested = EL2_NESTING
            .get(core)
            .is_some_and(|cell| cell.load(Ordering::Acquire) > 0);
        let p = platform();
        // Do not take the log lock here: the fault may have happened while the
        // outer handler holds it. The machine is about to exit anyway.
        if nested {
            p.puts("[Murus] nested EL2 exception at core=");
        } else {
            p.puts("[Murus] unexpected EL2 exception at core=");
        }
        put_dec(p, core as u64);
        p.puts(" esr=");
        put_hex(p, arch::sysregs::read_esr());
        p.puts(" elr=");
        put_hex(p, arch::sysregs::read_elr_el2());
        p.putc(b'\n');
        // Deterministic fatal exit (test-run semihosting code 5; production
        // reset through the platform exit policy).
        p.exit(5);
    }
}

/// Handler for lower-EL asynchronous exceptions (FIQ / SError).
///
/// INV-9: a lower-EL FIQ/SError is attributable to the current VM. Record
/// machine-checkable evidence, mark the whole VM halted (all its vCPUs), and
/// continue scheduling the other VMs. It never calls `p.exit(3)` and never
/// resets the platform; EL2-internal/nested exceptions still take the
/// `el2_unexpected` fatal exit (INV-6).
///
/// # Safety
/// Called by the vector-table assembly with `x0 = GuestContext pointer`,
/// `x1 = kind` (1 = FIQ, 2 = SError), and the GPRs already saved into `ctx.x`.
#[no_mangle]
pub unsafe extern "C" fn hv_async_handler(ctx: *mut GuestContext, kind: u64) -> ! {
    unsafe {
        el2_nesting_enter();
        arch::context::save_sysregs(&mut *ctx);
        let p = platform();
        let core = arch::sysregs::current_core();
        let current = sched_ref(core).current();
        let cfg = &p.config().vms[current.index()];
        let esr = arch::sysregs::read_esr();
        let elr = arch::sysregs::read_elr_el2();
        let far = arch::sysregs::read_far_el2();
        let mut acked: Option<u64> = None;
        if kind == 1 {
            // Consume the Group-0 FIQ from the GIC so it does not stay pending.
            let intid = arch::sysregs::ack_group0();
            if intid < 1022 {
                arch::sysregs::eoi_group0(intid);
                acked = Some(intid);
            }
        }
        log_lock();
        p.puts("[Murus] guest async fault vm");
        put_dec(p, current.index() as u64);
        p.puts(" name=\"");
        p.puts(cfg.name);
        p.puts("\" kind=");
        p.puts(if kind == 1 { "fiq" } else { "serror" });
        p.puts(" core=");
        put_dec(p, core as u64);
        p.puts(" esr=");
        put_hex(p, esr);
        p.puts(" elr=");
        put_hex(p, elr);
        p.puts(" far=");
        put_hex(p, far);
        if let Some(intid) = acked {
            p.puts(" intid=");
            put_dec(p, intid);
        }
        p.putc(b'\n');
        log_unlock();
        (*vm_ptr(current.index())).halted = true;
        publish_vm_state(
            p.config(),
            current.index() as u32,
            current.index() as u32,
            VmLifecycleState::GuestFault,
            VmStateReason::AsyncFault,
            0,
        );
        publish_vm_state(
            p.config(),
            current.index() as u32,
            current.index() as u32,
            VmLifecycleState::Halted,
            VmStateReason::AsyncFault,
            0,
        );
        el2_nesting_leave();
        switch_next(core);
    }
}

/// Halts the core in a low-power loop.
fn halt() -> ! {
    loop {
        unsafe {
            // SAFETY: WFI at EL2 with no architectural state preconditions.
            core::arch::asm!("wfi", options(nomem, nostack, preserves_flags));
        }
    }
}

/// In `test-run` every switch is logged for deterministic CI assertions. A
/// production build keeps the first few lines for observability and then goes
/// quiet: one line per scheduler tick floods the UART and stalls TCG guests.
fn should_log_switch() -> bool {
    #[cfg(feature = "test-run")]
    {
        return true;
    }
    #[cfg(not(feature = "test-run"))]
    {
        use core::sync::atomic::{AtomicU32, Ordering};
        static SWITCH_LOGS: AtomicU32 = AtomicU32::new(0);
        SWITCH_LOGS.fetch_add(1, Ordering::Relaxed) < 64
    }
}

/// Switches to the next live VM on this core and ERETs into it.
///
/// # Safety
/// Must only be called from a trap handler while at EL2 with initialized `HV`.
unsafe fn switch_next(core: usize) -> ! {
    unsafe {
        let p = platform();
        let sched = &mut *sched_ptr(core);

        // Fault-injection contract: any unexpected guest fault fails the test
        // run deterministically (exit 4).
        #[cfg(feature = "test-run")]
        if FAULTED.load(Ordering::SeqCst) {
            p.puts("[Murus] TEST FAIL (guest fault)\n");
            p.exit(4);
        }

        let from = sched.current();
        let from_vcpu = sched.current_vcpu();

        let from_counter =
            core::ptr::read_volatile(vm_ref(from.index()).partition.counter_addr() as *const u64);
        let cntpct = p.read_cntpct();
        let (reload_before, reload_after) = *last_reload_ptr(core);
        if p.config().tdm_measure {
            if let Some(tdm) = sched.tdm() {
                if let Some(slot) = tdm
                    .slots
                    .iter()
                    .find(|s| s.vm as usize == from.index() && s.vcpu == from_vcpu)
                {
                    let freq = p.counter_freq();
                    let ticks = cntpct.wrapping_sub(reload_after);
                    let actual_us = ticks
                        .checked_mul(1_000_000)
                        .and_then(|v| v.checked_div(freq))
                        .unwrap_or(0);
                    log_lock();
                    p.puts("[tdm-measure] core=");
                    put_dec(p, core as u64);
                    p.puts(" vm=");
                    put_dec(p, from.index() as u64);
                    p.puts(" vcpu=");
                    put_dec(p, from_vcpu as u64);
                    p.puts(" budget_us=");
                    put_dec(p, slot.budget_us as u64);
                    p.puts(" actual_us=");
                    put_dec(p, actual_us);
                    p.puts(" ticks=");
                    put_dec(p, ticks);
                    p.putc(b'\n');
                    log_unlock();
                }
            }
        }
        if should_log_switch() {
            log_lock();
            p.puts("[switch ");
            put_dec(p, sched.rounds() + 1);
            p.puts("] core=");
            put_dec(p, core as u64);
            p.puts(" vm=");
            put_dec(p, from.index() as u64);
            p.puts(" vcpu=");
            put_dec(p, from_vcpu as u64);
            p.puts(" counter=");
            put_dec(p, from_counter);
            p.puts(" cntpct=");
            put_hex(p, cntpct);
            p.puts(" reload=");
            put_hex(p, reload_before);
            p.puts("..");
            put_hex(p, reload_after);
            p.putc(b'\n');
            log_unlock();
        }

        let to = sched.pick_next_live_slot(|id, vcpu| {
            let vm = vm_ref(id.index());
            vm.halted || (vm.vcpu_halted & (1u8 << vcpu)) != 0
        });
        let Some((to, to_vcpu)) = to else {
            // No runnable VM on this core. In a test run this is a failure;
            // production mode parks the core while other cores keep running.
            #[cfg(feature = "test-run")]
            {
                p.puts("[Murus] TEST FAIL (core idle) core=");
                put_dec(p, core as u64);
                p.putc(b'\n');
                p.exit(4);
            }
            #[cfg(not(feature = "test-run"))]
            {
                p.puts("[Murus] core idle\n");
                idle(core);
            }
        };

        sched.record_switch_slot(to, to_vcpu);

        // Deterministic test exit: every core that owns VMs must complete
        // TEST_SWITCHES rounds; the last core to finish ends QEMU.
        #[cfg(feature = "test-run")]
        if sched.should_exit() {
            // A core that already completed its TEST_SWITCHES rounds must not
            // keep switching (that made the printed count race between cores
            // and produced 12..15 under the same configuration). Park here
            // until every active core reaches the threshold; the last one
            // prints the verdict, and every core's count is exactly the target.
            TEST_DONE.fetch_or(1u32 << core, Ordering::SeqCst);
            let active = TEST_ACTIVE.load(Ordering::SeqCst);
            while (TEST_DONE.load(Ordering::SeqCst) & active) != active {
                core::hint::spin_loop();
            }
            log_lock();
            p.puts("[Murus] TEST PASS (switches = ");
            put_dec(p, sched.rounds());
            p.puts(")\n");
            log_unlock();
            p.exit(0);
        }

        // Reload the EL2 timer as the last step before ERET. For a TDM slot
        // use its configured budget; otherwise keep the 1 ms quantum.
        let budget_us = sched
            .tdm()
            .and_then(|t| {
                t.slots
                    .iter()
                    .find(|s| s.vm as usize == to.index() && s.vcpu == to_vcpu)
                    .map(|s| s.budget_us)
            })
            .unwrap_or(0);
        let (before, after) = if budget_us != 0 {
            p.timer_reload_us(budget_us)
        } else {
            p.timer_reload()
        };
        *last_reload_ptr(core) = (before, after);

        // Save the outgoing vCPU's vGIC virtual CPU interface state before
        // switching. The ICH_VMCR/AP/LR registers are per physical core, so
        // two vCPUs sharing this core (guest2 2 vCPU TDM) must not inherit
        // each other's pending/active virtual interrupts.
        {
            let from_vm = &mut *vm_ptr(from.index());
            let from_ctx = &mut from_vm.contexts[from_vcpu as usize];
            arch::context::save_vgic_state(from_ctx);
        }

        enter_selected(core, to, to_vcpu);
    }
}

/// Prints a `u64` in decimal.
fn put_dec(platform: &dyn Platform, mut v: u64) {
    if v == 0 {
        platform.putc(b'0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    while v > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    for &b in &buf[i..] {
        platform.putc(b);
    }
}

/// Prints a `u64` in lowercase hex with a `0x` prefix.
fn put_hex(platform: &dyn Platform, v: u64) {
    platform.puts("0x");
    let mut started = false;
    for i in (0..16).rev() {
        let digit = ((v >> (i * 4)) & 0xF) as u8;
        if digit != 0 || started || i == 0 {
            started = true;
            platform.putc(if digit < 10 {
                b'0' + digit
            } else {
                b'a' + digit - 10
            });
        }
    }
}
