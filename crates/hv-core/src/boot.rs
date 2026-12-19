// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Boot orchestration and trap handling (aarch64-only, the `unsafe` core).
//!
//! [`run`] installs the vector table, configures EL2, builds one stage-2 table
//! and boots every VM described by the embedded configuration. Control flow is
//! trap-driven afterwards via [`hv_sync_handler`] / [`hv_irq_handler`].
//!
//! # Guest ABI
//!
//! At entry `x0` points to a 64-byte descriptor page (`BOOT_INFO`):
//! magic (offset 0), VM index (8), counter (16), IPC region (24), virtual UART
//! base (32), guest stack top (40). Each VM has a private PL011 at its
//! configured `uart_base`; EL2 emulates the data/status registers and forwards
//! bytes to the platform's shared backend with a VM tag.
//!
//! # Hypercalls
//!
//! * `hvc #0` = YIELD (switch to the next VM);
//! * `hvc #1` = LOG (print `x0`, then return to the same guest).

use crate::arch;
use crate::config::{self, ConfigError};
use crate::image;
use crate::partition::Access;
use crate::platform::Platform;
use crate::scheduler::Scheduler;
use crate::stage2::{Stage2Builder, Stage2Region, MAX_REGIONS, STAGE2_SIZE};
use crate::vm::{GuestContext, Vm, VmId};
use core::mem::MaybeUninit;

/// Magic written at the start of every guest boot descriptor.
pub const BOOT_INFO_MAGIC: u64 = 0x4D55_5255_535F_5631;
/// Size of the descriptor page reserved by the configuration validator.
pub const BOOT_INFO_SIZE: u64 = 64;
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

/// Global hypervisor state (initialized once in [`run`]).
struct Hypervisor {
    /// Configured VMs, indexed by [`VmId::index`].
    vms: [Option<Vm>; MAX_VMS],
    /// The round-robin scheduler.
    scheduler: Scheduler,
    /// The platform (injected by the platform crate, `'static`).
    platform: &'static dyn Platform,
    /// `(before, after)` CNTPCT_EL0 samples of the most recent timer reload.
    last_reload: (u64, u64),
}

impl Hypervisor {
    /// Returns the live VM for `id`.
    ///
    /// # Panics
    /// Panics only if the scheduler yields an index outside the configured set.
    fn vm(&self, id: VmId) -> &Vm {
        self.vms[id.index()]
            .as_ref()
            .expect("scheduler returned an uninitialized VM")
    }

    /// Returns the mutable live VM for `id`.
    ///
    /// # Panics
    /// Panics only if the scheduler yields an index outside the configured set.
    fn vm_mut(&mut self, id: VmId) -> &mut Vm {
        self.vms[id.index()]
            .as_mut()
            .expect("scheduler returned an uninitialized VM")
    }
}

static mut HV: MaybeUninit<Hypervisor> = MaybeUninit::uninit();

/// 4 KiB-aligned stage-2 table pool.
#[repr(align(4096))]
#[derive(Clone, Copy)]
struct Stage2Table([u8; STAGE2_SIZE]);

/// Per-VM stage-2 table pools, indexed by VM index.
static mut VM_STAGE2: [Stage2Table; MAX_VMS] = [Stage2Table([0; STAGE2_SIZE]); MAX_VMS];

/// Returns a mutable reference to the global hypervisor state.
///
/// # Safety
/// [`run`] must complete `HV` initialization before any trap handler runs.
unsafe fn hv() -> &'static mut Hypervisor {
    // SAFETY: see the function contract; `addr_of_mut!` avoids a `static mut` ref.
    unsafe { &mut *core::ptr::addr_of_mut!(HV).cast::<Hypervisor>() }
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

/// Boots the hypervisor from the platform-provided configuration.
///
/// # Safety
/// Must run at EL2, exactly once (called by `murus_platform_run` after it has
/// confirmed EL2).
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

    // 1. Vector table + EL2 system registers.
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

    platform.puts("[Murus] config name=\"");
    platform.puts(config.name);
    platform.puts("\" hash=");
    put_hex(platform, config.hash);
    platform.puts(" vms=");
    put_dec(platform, config.vms.len() as u64);
    platform.putc(b'\n');

    // Initialize the global state field-by-field with volatile writes. A
    // `[None; MAX_VMS]` local makes LLVM lower the zeroing to NEON stores,
    // which would fault at EL2 once CPTR_EL2.TFP traps FP/SIMD.
    let hv_ptr = core::ptr::addr_of_mut!(HV).cast::<Hypervisor>();
    unsafe {
        let vms = core::ptr::addr_of_mut!((*hv_ptr).vms).cast::<Option<Vm>>();
        for i in 0..MAX_VMS {
            core::ptr::write_volatile(vms.add(i), None);
        }
        (*hv_ptr).scheduler = Scheduler::new(config.vms.len());
        (*hv_ptr).platform = platform;
        (*hv_ptr).last_reload = (0, 0);
    }

    for (index, vm_cfg) in config.vms.iter().enumerate() {
        let id = VmId::from_index(index);
        let partition = vm_cfg.partition();

        let info = match image::validate(vm_cfg.image) {
            Ok(info) => info,
            Err(_) => {
                platform.puts("[Murus] config error: invalid image\n");
                platform.exit(6);
            }
        };

        // Load the payload into the VM's partition at the configured offset.
        unsafe {
            core::ptr::copy_nonoverlapping(
                info.payload.as_ptr(),
                (partition.base + vm_cfg.load_offset) as *mut u8,
                info.payload.len(),
            );
        }

        // Populate the boot descriptor page.
        unsafe {
            let desc = vm_cfg.descriptor_base as *mut u64;
            core::ptr::write_volatile(desc.add(0), BOOT_INFO_MAGIC);
            core::ptr::write_volatile(desc.add(1), index as u64);
            core::ptr::write_volatile(desc.add(2), partition.counter_addr());
            core::ptr::write_volatile(desc.add(3), partition.ipc_addr());
            core::ptr::write_volatile(desc.add(4), vm_cfg.uart_base);
            core::ptr::write_volatile(desc.add(5), partition.guest_stack_addr());
        }

        // Build this VM's stage-2 table: RAM, trapped 2 MiB UART window,
        // passthrough MMIO, and trapped virtio register windows.
        // Uninitialized storage: zeroing a `[Stage2Region; MAX_REGIONS]` local
        // makes LLVM emit NEON stores, which fault at EL2 with CPTR_EL2.TFP set.
        let mut regions = core::mem::MaybeUninit::<[Stage2Region; MAX_REGIONS]>::uninit();
        let regions_ptr = regions.as_mut_ptr().cast::<Stage2Region>();
        let mut count = 0usize;
        let mut overflow = false;
        let mut push = |region: Stage2Region| {
            if count < MAX_REGIONS {
                // SAFETY: `regions_ptr` has room for MAX_REGIONS elements and
                // this slot has not been initialized yet.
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
        for dev in config.virtio {
            if dev.vm as usize == index {
                push(Stage2Region::new(
                    dev.reg_base,
                    dev.reg_base,
                    dev.reg_size,
                    0b0000,
                    Access::None,
                    false,
                ));
            }
        }

        if overflow {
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

        let entry = partition.base + vm_cfg.entry_offset;
        let vm = Vm {
            id,
            partition,
            context: GuestContext::new_entry(
                entry,
                vm_cfg.descriptor_base,
                partition.guest_stack_addr(),
            ),
            halted: false,
        };
        unsafe {
            let vms = core::ptr::addr_of_mut!((*hv_ptr).vms).cast::<Option<Vm>>();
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
        platform.putc(b'\n');
    }

    platform.puts("[Murus] entering VM0 (timer-driven preemption every 1ms)\n");

    platform.init_interrupts();

    let first = VmId::from_index(0);
    unsafe {
        let root = core::ptr::addr_of!(VM_STAGE2[0].0) as u64;
        arch::sysregs::set_vttbr(first.vmid(), root);
        let ctx = core::ptr::addr_of_mut!(hv().vm_mut(first).context);
        arch::vectors::CURRENT_CONTEXT = ctx;
        arch::context::restore_sysregs(&*ctx);
        arch::context::restore_and_eret(ctx);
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
        let hv_ref = hv();
        let current = hv_ref.scheduler.current();
        let cfg = &hv_ref.platform.config().vms[current.index()];
        let far = arch::sysregs::read_far_el2();
        let hpfar = arch::sysregs::read_hpfar_el2();
        let ipa = ((hpfar & 0x0000_0FFF_FFFF_FFF0) << 8) | (far & 0xFFF);
        if ipa < cfg.uart_base || ipa >= cfg.uart_base + crate::config::PAGE_SIZE {
            return false;
        }
        // Syndrome valid for a single load/store; needed to identify WnR/Rt.
        if (esr >> 24) & 1 == 0 {
            return false;
        }
        let offset = ipa - cfg.uart_base;
        let is_write = (esr >> 6) & 1 == 1;
        let srt = ((esr >> 16) & 0x1F) as usize;
        let value = if srt == 31 { 0 } else { (*ctx).x[srt] };
        if is_write {
            if offset == 0 {
                hv_ref
                    .platform
                    .vm_uart_putc(current.index(), (value & 0xFF) as u8);
            }
        } else if srt < 31 {
            let loaded = if offset == 0x18 { 0x90 } else { 0 };
            (*ctx).x[srt] = loaded;
        }
        (*ctx).pc = (*ctx).pc.wrapping_add(4);
        true
    }
}

/// Emulates a trapped `MRS` of an ID register (TID3 trap): PFR0 is sanitized to
/// hide FP/SIMD, other trapped ID registers read as zero for now.
///
/// Returns `true` when the trap was an MRS handled here.
///
/// # Safety
/// `ctx` must be the saved context of the current VM at EL2.
unsafe fn emulate_id_read(ctx: *mut GuestContext, esr: u64) -> bool {
    unsafe {
        // SYS64 ISS: Op1[19:17], CRn[16:13], CRm[12:9], Op2[7:5], Rt[4:0].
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

/// EL2 synchronous trap entry point, called by the vector assembly.
///
/// Decodes `ESR_EL2.EC`: HVCs implement YIELD/LOG, data aborts on the virtual
/// PL011 are emulated, ID-register traps return sanitized values, and any other
/// synchronous exception records evidence and terminates the faulting VM while
/// the remaining VMs keep running.
///
/// # Safety
/// Called by the vector-table assembly with `x0 = GuestContext pointer` and the
/// GPRs already saved into `ctx.x`.
#[no_mangle]
pub unsafe extern "C" fn hv_sync_handler(ctx: *mut GuestContext) -> ! {
    unsafe {
        arch::context::save_sysregs(&mut *ctx);

        let esr = arch::sysregs::read_esr();
        let ec = (esr >> 26) & 0x3F;
        let imm = (esr & 0xFFFF) as u16;

        if ec == 0x24 && emulate_uart(ctx, esr) {
            arch::context::restore_sysregs(&*ctx);
            arch::context::restore_and_eret(ctx);
        }
        if ec == 0x18 && emulate_id_read(ctx, esr) {
            arch::context::restore_sysregs(&*ctx);
            arch::context::restore_and_eret(ctx);
        }

        if ec != 0x16 {
            // Not an hvc: a guest fault (including FP/SIMD trap or an
            // unhandled data abort). Record evidence, terminate the faulting
            // VM (A3), and continue scheduling the other VMs.
            let hv = hv();
            let current = hv.scheduler.current();
            hv.platform.puts("[Murus] guest fault vm");
            put_dec(hv.platform, current.index() as u64);
            hv.platform.puts(" ec=");
            put_hex(hv.platform, ec);
            hv.platform.puts(" esr=");
            put_hex(hv.platform, esr);
            hv.platform.puts(" elr=");
            put_hex(hv.platform, arch::sysregs::read_elr_el2());
            hv.platform.puts(" far=");
            put_hex(hv.platform, arch::sysregs::read_far_el2());
            hv.platform.puts(" hpfar=");
            put_hex(hv.platform, arch::sysregs::read_hpfar_el2());
            hv.platform.putc(b'\n');
            hv.vm_mut(current).halted = true;
            switch_next();
        }

        match imm {
            // hvc #0 = YIELD: yield and switch to the next VM.
            0 => switch_next(),
            // hvc #1 = LOG: print x0 and return to the same guest.
            1 => {
                let hv = hv();
                let arg = (*ctx).x[0];
                let vm = hv.scheduler.current();
                hv.platform.puts("[hypercall] vm");
                put_dec(hv.platform, vm.index() as u64);
                hv.platform.puts(" LOG ");
                put_hex(hv.platform, arg);
                hv.platform.putc(b'\n');
                arch::context::restore_sysregs(&*ctx);
                arch::context::restore_and_eret(ctx);
            }
            // Unknown hypercall: report, return -1, resume the same guest.
            _ => {
                let hv = hv();
                hv.platform.puts("[Murus] unknown hypercall imm=");
                put_dec(hv.platform, imm as u64);
                hv.platform.putc(b'\n');
                (*ctx).x[0] = u64::MAX;
                arch::context::restore_sysregs(&*ctx);
                arch::context::restore_and_eret(ctx);
            }
        }
    }
}

/// EL2 IRQ trap entry point (the CNTHP timer).
///
/// # Safety
/// Called by the vector-table assembly with `x0 = GuestContext pointer` and the
/// GPRs already saved into `ctx.x`.
#[no_mangle]
pub unsafe extern "C" fn hv_irq_handler(ctx: *mut GuestContext) -> ! {
    unsafe {
        arch::context::save_sysregs(&mut *ctx);
        if hv().platform.on_el2_timer_irq() {
            switch_next();
        }
        arch::context::restore_sysregs(&*ctx);
        arch::context::restore_and_eret(ctx);
    }
}

/// Handler for unexpected exceptions taken at EL2 (hypervisor bug).
///
/// # Safety
/// Called from the EL2 vector table; never returns.
#[no_mangle]
pub unsafe extern "C" fn el2_unexpected_handler() -> ! {
    halt();
}

/// Handler for unexpected lower-EL exceptions (FIQ / SError from the guest).
///
/// # Safety
/// Called by the vector-table assembly with `x0 = GuestContext pointer` and the
/// GPRs already saved into `ctx.x`.
#[no_mangle]
pub unsafe extern "C" fn lower_unexpected_handler(ctx: *mut GuestContext) -> ! {
    unsafe {
        arch::context::save_sysregs(&mut *ctx);
        let esr = arch::sysregs::read_esr();
        let hv = hv();
        hv.platform
            .puts("[Murus] unexpected lower-EL exception esr=");
        put_hex(hv.platform, esr);
        hv.platform.putc(b'\n');
        hv.platform.exit(3);
    }
}

/// Halts the core in a low-power loop.
fn halt() -> ! {
    loop {
        // SAFETY: `wfi` is always safe and puts the core in a low-power state.
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack, preserves_flags));
        }
    }
}

/// Returns a bitmask of halted VMs: bit `i` sets iff VM `i` is halted.
#[cfg(feature = "test-run")]
fn halted_bitmap(hv: &Hypervisor) -> u64 {
    let mut bitmap = 0u64;
    for (i, vm) in hv.vms.iter().enumerate() {
        if let Some(vm) = vm {
            if vm.halted {
                bitmap |= 1u64 << i;
            }
        }
    }
    bitmap
}

/// Switches to the next live VM and ERETs into it.
///
/// # Safety
/// Must only be called from a trap handler while at EL2 with initialized `HV`.
unsafe fn switch_next() -> ! {
    unsafe {
        let hv = hv();

        // 1. Print the switch line with the current counter and timer samples.
        let from = hv.scheduler.current();
        let from_counter =
            core::ptr::read_volatile(hv.vm(from).partition.counter_addr() as *const u64);
        let cntpct = hv.platform.read_cntpct();
        let (reload_before, reload_after) = hv.last_reload;
        hv.platform.puts("[switch ");
        put_dec(hv.platform, hv.scheduler.switches() + 1);
        hv.platform.puts("] vm=");
        put_dec(hv.platform, from.index() as u64);
        hv.platform.puts(" counter=");
        put_dec(hv.platform, from_counter);
        hv.platform.puts(" cntpct=");
        put_hex(hv.platform, cntpct);
        hv.platform.puts(" reload=");
        put_hex(hv.platform, reload_before);
        hv.platform.puts("..");
        put_hex(hv.platform, reload_after);
        hv.platform.putc(b'\n');

        // 2. Select the next live VM, skipping halted ones.
        let to = hv.scheduler.pick_next_live(|id| hv.vm(id).halted);
        let Some(to) = to else {
            hv.platform.puts("[Murus] all VMs halted\n");
            hv.platform.exit(5);
        };

        // 3. Record the actual switch.
        hv.scheduler.record_switch(to);

        // 4. Deterministic test exit.
        #[cfg(feature = "test-run")]
        {
            let bitmap = halted_bitmap(hv);
            if to == from && bitmap != 0 {
                hv.platform.puts("[Murus] TEST FAIL (vm halted = ");
                put_hex(hv.platform, bitmap);
                hv.platform.puts(", switches = ");
                put_dec(hv.platform, hv.scheduler.switches());
                hv.platform.puts(")\n");
                hv.platform.exit(4);
            }
            if hv.scheduler.should_exit() {
                if bitmap != 0 {
                    hv.platform.puts("[Murus] TEST FAIL (vm halted = ");
                    put_hex(hv.platform, bitmap);
                    hv.platform.puts(", switches = ");
                    put_dec(hv.platform, hv.scheduler.switches());
                    hv.platform.puts(")\n");
                    hv.platform.exit(4);
                }
                hv.platform.puts("[Murus] TEST PASS (switches = ");
                put_dec(hv.platform, hv.scheduler.switches());
                hv.platform.puts(")\n");
                hv.platform.exit(0);
            }
        }

        let to_vmid = to.vmid();
        let to_table = core::ptr::addr_of!(VM_STAGE2[to.index()].0) as u64;
        let to_ctx = core::ptr::addr_of_mut!(hv.vm_mut(to).context);

        // 5. Reload the timer as the last step before ERET.
        let (before, after) = hv.platform.timer_reload();
        hv.last_reload = (before, after);

        // 6. Switch stage-2 + invalidate TLB + update CURRENT_CONTEXT.
        arch::sysregs::set_vttbr(to_vmid, to_table);
        arch::vectors::CURRENT_CONTEXT = to_ctx;

        // 7. Restore and enter the next guest.
        arch::context::restore_sysregs(&*to_ctx);
        arch::context::restore_and_eret(to_ctx);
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
