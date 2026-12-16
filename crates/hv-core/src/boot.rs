// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Boot orchestration and trap handling (aarch64-only, the `unsafe` core).
//!
//! [`run`] is the hypervisor's "main program": it installs the vector table,
//! configures EL2, builds the stage-2 tables, loads the guest stubs, initializes
//! the VM contexts, and finally ERETs into VM0. After that, all control flow is
//! driven by traps (`hvc` / CNTHP timer) via [`hv_sync_handler`] /
//! [`hv_irq_handler`], which rotate between the guests.
//!
//! # Hypercall ABI (ADR-008)
//!
//! The Phase 0 guest talks to the hypervisor through two `hvc` calls:
//!
//! * **Capability** — `hvc #0` = `YIELD` (switch to the next VM); `hvc #1` =
//!   `LOG` (print `x0`, then return to the same guest).
//! * **Caller** — an EL1 guest in AArch64 state (set by `HCR_EL2.RW`).
//! * **Failure semantics** — any other `imm` is an *unknown hypercall*: the
//!   hypervisor prints a diagnostic, writes `x0 = u64::MAX` and resumes the same
//!   guest. A guest can never halt the whole machine (A3).
//! * **EVID** — exercised by `make test-run` (`LOG` at first entry, `YIELD`
//!   implicitly via timer-driven preemption and the switch sequence).

use crate::arch;
use crate::partition::{Access, Partition};
use crate::platform::Platform;
use crate::scheduler::Scheduler;
use crate::stage2::{Stage2Builder, STAGE2_SIZE};
use crate::vm::{GuestContext, Vm, VmId};
use core::mem::MaybeUninit;

/// Global hypervisor state (initialized once in [`run`], read-only afterwards).
struct Hypervisor {
    /// The two VMs.
    vms: [Vm; 2],
    /// The round-robin scheduler.
    scheduler: Scheduler,
    /// The platform (injected by the platform crate, `'static`).
    platform: &'static dyn Platform,
    /// `(before, after)` CNTPCT_EL0 samples of the most recent timer reload,
    /// printed on the *next* switch line (N-20).
    last_reload: (u64, u64),
}

static mut HV: MaybeUninit<Hypervisor> = MaybeUninit::uninit();

/// 4 KiB-aligned stage-2 table (Level-1 root table + Level-2 block table,
/// [`STAGE2_SIZE`] bytes total; VTTBR_EL2 requires a 4 KiB-aligned root).
#[repr(align(4096))]
struct Stage2Table([u8; STAGE2_SIZE]);

static mut VM0_STAGE2: Stage2Table = Stage2Table([0; STAGE2_SIZE]);
static mut VM1_STAGE2: Stage2Table = Stage2Table([0; STAGE2_SIZE]);

/// Returns a mutable reference to the global hypervisor state.
///
/// # Safety
/// [`run`] must complete `HV` initialization before any trap handler runs (this
/// crate guarantees: handlers can only fire after ERET into a guest, which is
/// after `run` writes `HV`). Callers must not hold two such references at once.
unsafe fn hv() -> &'static mut Hypervisor {
    // SAFETY: see the function contract; `addr_of_mut!` takes an address without
    // forming a reference, avoiding a `static mut` reference (`static_mut_refs`).
    unsafe { &mut *core::ptr::addr_of_mut!(HV).cast::<Hypervisor>() }
}

/// Boots the hypervisor: installs the vector table, configures EL2, builds the
/// stage-2 tables, loads the guests, arms the timer, then enters VM0 (control
/// flow is trap-driven afterwards and never returns).
///
/// # Safety
/// Must run at EL2, exactly once (called by `murus_platform_run` after it has
/// confirmed EL2).
///
/// # Panics
/// Panics (via `assert!`) if the platform memory layout fails validation or the
/// stage-2 tables cannot be built.
///
/// # Examples
///
/// No runnable example (AArch64-only, never returns); exercised by
/// `make test-run` under QEMU.
pub unsafe fn run(platform: &'static dyn Platform) -> ! {
    platform.puts("[Murus] Type-1 hypervisor booting (Phase 0)\n");
    platform.puts("[Murus] running at EL2 on aarch64\n");

    // 1. Vector table + EL2 system registers.
    unsafe {
        arch::vectors::install();
        arch::sysregs::configure_el2();
    }

    let layout = platform.memory_layout();
    assert!(
        layout.validate(),
        "invalid platform memory layout (AOU-005)"
    );

    let vm0_part = Partition {
        base: layout.vm0_base,
        size: layout.vm0_size,
        access: Access::ReadWrite,
        executable: true,
        // Table D8-96 direct encoding: 0b1111 = Normal, Outer/Inner Write-Back
        // Cacheable (RAM). MAIR_EL2 does not apply to stage-2 attributes.
        memattr: 0b1111,
    };
    let vm1_part = Partition {
        base: layout.vm1_base,
        size: layout.vm1_size,
        access: Access::ReadWrite,
        executable: true,
        memattr: 0b1111,
    };

    // 2. Build the stage-2 tables.
    unsafe {
        let vm0_root_pa = core::ptr::addr_of!(VM0_STAGE2.0) as u64;
        let vm1_root_pa = core::ptr::addr_of!(VM1_STAGE2.0) as u64;
        Stage2Builder::build(
            &vm0_part,
            &mut *core::ptr::addr_of_mut!(VM0_STAGE2.0),
            vm0_root_pa,
        )
        .expect("vm0 stage2 build failed");
        Stage2Builder::build(
            &vm1_part,
            &mut *core::ptr::addr_of_mut!(VM1_STAGE2.0),
            vm1_root_pa,
        )
        .expect("vm1 stage2 build failed");
    }

    // 3. Copy the guest stub into both partitions (guest code at offset 0).
    let stub = platform.guest_stub();
    unsafe {
        core::ptr::copy_nonoverlapping(stub.as_ptr(), layout.vm0_base as *mut u8, stub.len());
        core::ptr::copy_nonoverlapping(stub.as_ptr(), layout.vm1_base as *mut u8, stub.len());
    }

    // 4. Initialize both VM contexts.
    let vm0 = Vm {
        id: VmId::Vm0,
        partition: vm0_part,
        context: GuestContext::new_entry(
            vm0_part.code_addr(),
            vm0_part.counter_addr(),
            vm0_part.guest_stack_addr(),
        ),
        halted: false,
    };
    let vm1 = Vm {
        id: VmId::Vm1,
        partition: vm1_part,
        context: GuestContext::new_entry(
            vm1_part.code_addr(),
            vm1_part.counter_addr(),
            vm1_part.guest_stack_addr(),
        ),
        halted: false,
    };

    unsafe {
        // SAFETY: `addr_of_mut!` takes an address without forming a reference;
        // `write` is equivalent to `MaybeUninit::write`.
        core::ptr::addr_of_mut!(HV)
            .cast::<Hypervisor>()
            .write(Hypervisor {
                vms: [vm0, vm1],
                scheduler: Scheduler::new(),
                platform,
                last_reload: (0, 0),
            });
    }

    platform.puts("[Murus] entering VM0 (timer-driven preemption every 1ms)\n");

    // 5. Arm the timer as the very last step before the first ERET, so the
    //    first 1 ms quantum is measured from now and is not consumed by
    //    EL2-side printing (C1). The UART print above is polled at 115200 baud
    //    and takes longer than one 1 ms quantum, so it must precede arming.
    platform.init_interrupts();

    // 6. Switch to VM0: VTTBR_EL2 + CURRENT_CONTEXT + ERET.
    unsafe {
        arch::sysregs::set_vttbr(VmId::Vm0.vmid(), core::ptr::addr_of!(VM0_STAGE2.0) as u64);
        let ctx = core::ptr::addr_of_mut!(hv().vms[0].context);
        arch::vectors::CURRENT_CONTEXT = ctx;
        arch::context::restore_sysregs(&*ctx);
        arch::context::restore_and_eret(ctx);
    }
}

/// EL2 synchronous trap (an `hvc` from EL1) entry point, `bl`-called by the trap
/// assembly.
///
/// Decodes `ESR_EL2.imm16`: `hvc #0` = YIELD (switch), `hvc #1` = LOG (print and
/// return to the same guest). Any other synchronous trap (e.g. an unhandled data
/// abort) records evidence, terminates the faulting VM, and continues scheduling
/// the remaining VM(s) — it never halts the whole machine (A3).
///
/// # Examples
/// Trap entry: entered from the synchronous exception vector with a live guest
/// context and never returns. Exercised end-to-end by `make test-run` and
/// `make test-inject`; no host-side doctest is possible.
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

        if ec != 0x16 {
            // Not an hvc: a guest fault. Record evidence, terminate the faulting
            // VM (A3), and continue scheduling the other VM instead of halting
            // the whole machine.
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
            hv.vms[current.index()].halted = true;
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
            // Unknown hypercall: report, return -1 (u64::MAX), resume the same
            // guest. Never halts the machine (A3).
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

/// EL2 IRQ trap (a physical IRQ from EL1 = the CNTHP timer) entry point.
///
/// Acknowledges the interrupt and, if it is the CNTHP timer, switches to the
/// next VM; a spurious or unexpected INTID resumes the same guest.
///
/// # Examples
/// Trap entry: entered from the IRQ exception vector with a live guest context
/// and never returns. Exercised end-to-end by `make test-run`; no host-side
/// doctest is possible.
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
        // Spurious or unexpected INTID: resume the same guest (RC-17).
        arch::context::restore_sysregs(&*ctx);
        arch::context::restore_and_eret(ctx);
    }
}

/// Handler for unexpected exceptions taken at EL2 (the hypervisor's own faults).
///
/// These indicate a hypervisor bug and must never occur in Phase 0. The handler
/// cannot safely print (the `HV` global may not be initialized yet), so it halts
/// the core in a low-power state.
///
/// # Examples
/// Trap entry: an unexpected exception taken from the EL2 vector table, never
/// returning. Defensive path: no test triggers it; the vector-table wiring
/// itself is covered by `make test-run`; no host-side doctest is possible.
///
/// # Safety
/// Called from the EL2 vector table (no guest GPRs to save; the GPRs belong to
/// the hypervisor).
#[no_mangle]
pub unsafe extern "C" fn el2_unexpected_handler() -> ! {
    halt();
}

/// Handler for unexpected lower-EL exceptions (FIQ / SError from the guest).
///
/// # Examples
/// Trap entry: wired into the lower-EL FIQ/SError vector. This is a defensive
/// path: no test triggers it, so it has never run end-to-end; exercised only on
/// hardware; no host-side doctest is possible.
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

/// Halts the core in a low-power loop (`wfi`, not a hot spin).
///
/// # Safety
/// `wfi` is architecturally safe in any privileged state; the wrapping `unsafe`
/// block imposes no caller preconditions.
fn halt() -> ! {
    loop {
        // SAFETY: `wfi` is always safe and puts the core in a low-power state.
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack, preserves_flags));
        }
    }
}

/// Returns a bitmask of halted VMs: bit `i` is set iff VM `i` is halted.
///
/// Only used in `test-run` mode to decide TEST PASS vs TEST FAIL (N-6).
#[cfg(feature = "test-run")]
fn halted_bitmap(hv: &Hypervisor) -> u64 {
    let mut bitmap = 0u64;
    for (i, vm) in hv.vms.iter().enumerate() {
        if vm.halted {
            bitmap |= 1u64 << i;
        }
    }
    bitmap
}

/// Switches to the next VM: prints the switch line, selects the next live VM
/// (skipping halted ones), records the switch, (optionally) performs the
/// deterministic exit, reloads the timer for a fresh quantum, switches the
/// stage-2 table and VTTBR_EL2, updates CURRENT_CONTEXT, then restores and ERETs
/// into the next guest.
///
/// The timer is reloaded on **every** switch — timer-driven, hypercall yield, or
/// fault isolation — as the last step before ERET (N-7), so each VM always
/// receives a full 1 ms quantum.
///
/// # Safety
/// Must only be called from a trap handler while at EL2 with a valid, fully
/// initialized `HV`; never returns.
unsafe fn switch_next() -> ! {
    unsafe {
        let hv = hv();

        // 1. Read the current VM's counter + the physical counter (observability,
        //    N-7), plus the previous switch's timer-reload samples (N-20), and
        //    print the switch line.
        let from = hv.scheduler.current();
        let from_counter =
            core::ptr::read_volatile(hv.vms[from.index()].partition.counter_addr() as *const u64);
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

        // 2. Select the next live VM, skipping halted ones (N-8). A skip is a
        //    pure selection and does not consume a switch count.
        let to = hv.scheduler.pick_next_live(|id| hv.vms[id.index()].halted);
        let Some(to) = to else {
            // Every VM is halted: nothing left to schedule. Exit with a
            // deterministic status (N-6) instead of spinning in `halt()`.
            hv.platform.puts("[Murus] all VMs halted\n");
            hv.platform.exit(5);
        };

        // 3. Record the actual switch (N-8: only real switches count).
        hv.scheduler.record_switch(to);

        // 4. Deterministic exit — test mode only (B5). When a VM has been
        //    terminated, report TEST FAIL (N-6) instead of TEST PASS so the gate
        //    can observe fatal events. A self-switch (`to == from`) while a VM is
        //    halted means only the current VM remains live; N-17 keeps the switch
        //    counter from advancing on self-switches, so terminate deterministically
        //    here instead of spinning forever (N-17 + N-6).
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
        let to_table = match to {
            VmId::Vm0 => core::ptr::addr_of!(VM0_STAGE2.0) as u64,
            VmId::Vm1 => core::ptr::addr_of!(VM1_STAGE2.0) as u64,
        };
        let to_ctx = core::ptr::addr_of_mut!(hv.vms[to.index()].context);

        // 5. Reload the timer as the last step before ERET (N-7): every switch
        //    arms a fresh 1 ms quantum measured from now, so the EL2-side switch
        //    printing above never shortens the next guest's quantum. Stash the
        //    (before, after) CNTPCT_EL0 samples so the NEXT switch line reports
        //    them (N-20).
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

/// Prints a `u64` in decimal (no leading zeros; `0` prints `"0"`).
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

/// Prints a `u64` in lowercase hex with a `0x` prefix (at least one digit).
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
