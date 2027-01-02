// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Guest FP/SIMD state helper.
//!
//! EL2 never executes FP/SIMD instructions (`tools/fp-audit.sh`). On a vCPU
//! switch the hypervisor ERETs to a tiny EL1 helper that saves the outgoing
//! state and restores the incoming state, then returns through HVC #5; EL2
//! switches stage-2 and enters the guest. Configurations that never
//! multiplex vCPUs on a pCPU (static one-vCPU-per-pCPU bindings, with or
//! without SMMU) keep the direct-FP path.

use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicU32, Ordering};

use crate::config::{MAX_PCPUS, MAX_VMS};
use crate::vm::GuestContext;

/// Size of one saved FP/SIMD context (32 Q registers + FPCR + FPSR).
pub(crate) const STATE_SIZE: usize = 32 * 16 + 16;

pub(crate) const HELPER_CODE_IPA: u64 = 0x0F000000;
pub(crate) const STATE_IPA: u64 = 0x0F001000;
pub(crate) const SCRATCH_IPA: u64 = 0x0F002000;
/// Entry offset of the save+restore path.
pub(crate) const ENTRY_SAVE: u64 = 0;
/// Entry offset of the restore-only path.
pub(crate) const ENTRY_RESTORE: u64 = 0x200;

const INVALID: u32 = u32::MAX;

#[repr(align(4096))]
struct Page([u8; 4096]);
static FP_HELPER_PAGE: Page = Page(*include_bytes!("../fp_helper.bin"));
static mut FP_STATES: [Page; MAX_VMS] = [const { Page([0; 4096]) }; MAX_VMS];
static mut FP_SCRATCH: [Page; MAX_VMS] = [const { Page([0; 4096]) }; MAX_VMS];
static mut FP_HELPER_CTX: [MaybeUninit<GuestContext>; MAX_PCPUS] =
    [const { MaybeUninit::uninit() }; MAX_PCPUS];
static FP_ACTIVE: [AtomicU32; MAX_PCPUS] = [const { AtomicU32::new(INVALID) }; MAX_PCPUS];
static FP_PENDING: [AtomicU32; MAX_PCPUS] = [const { AtomicU32::new(INVALID) }; MAX_PCPUS];

fn pack(vm: usize, vcpu: u8) -> u32 {
    (vm as u32) | ((vcpu as u32) << 8)
}

/// Returns whether the EL1 FP helper is used for this configuration.
///
/// The helper is required exactly when a configuration can multiplex more
/// than one vCPU on a physical core. The config validator requires vcpus > 1
/// to be fully TDM-scheduled, so any multi-vCPU VM or TDM table means some
/// pCPU has more than one vCPU using the hardware FP/SIMD registers. SMMU is
/// orthogonal: an SMMU configuration may still time-slice guest2's two vCPUs
/// on one core.
pub(crate) fn enabled(config: &crate::config::Config) -> bool {
    !config.tdm.is_empty() || config.vms.iter().any(|vm| vm.vcpus > 1)
}

pub(crate) fn helper_code_pa() -> u64 {
    core::ptr::addr_of!(FP_HELPER_PAGE.0) as u64
}

/// # Safety
/// `vm` must be a valid configured VM index; the returned symbolic address is
/// only used for stage-2 installation on the primary core.
pub(crate) unsafe fn state_page_pa(vm: usize) -> u64 {
    unsafe { core::ptr::addr_of!(FP_STATES[vm]) as u64 }
}

/// # Safety
/// `vm` must be a valid configured VM index; the returned symbolic address is
/// only used for stage-2 installation on the primary core.
pub(crate) unsafe fn scratch_page_pa(vm: usize) -> u64 {
    unsafe { core::ptr::addr_of!(FP_SCRATCH[vm]) as u64 }
}

pub(crate) fn state_slot_ipa(_vm: usize, vcpu: u8) -> u64 {
    STATE_IPA + vcpu as u64 * STATE_SIZE as u64
}

pub(crate) fn scratch_ipa(_vm: usize) -> u64 {
    SCRATCH_IPA
}

/// # Safety
/// `core` must name a live physical core; the helper state table is only
/// touched by that core before/after vCPU switches.
pub(crate) unsafe fn active(core: usize) -> Option<(usize, u8)> {
    let v = FP_ACTIVE[core].load(Ordering::Acquire);
    if v == INVALID {
        None
    } else {
        Some(((v & 0xFF) as usize, ((v >> 8) & 0xFF) as u8))
    }
}

/// # Safety
/// `core` must name the current physical core and `vm`/`vcpu` a valid vCPU.
pub(crate) unsafe fn set_active(core: usize, vm: usize, vcpu: u8) {
    FP_ACTIVE[core].store(pack(vm, vcpu), Ordering::Release);
}

/// # Safety
/// `core` must name the current physical core.
pub(crate) unsafe fn invalidate(core: usize) {
    FP_ACTIVE[core].store(INVALID, Ordering::Release);
}

/// A pending switch: target VM/vCPU and the VM whose scratch page holds the
/// incoming state. `save` is true for save+restore, false for restore-only.
pub(crate) fn set_pending(core: usize, vm: usize, vcpu: u8, scratch_vm: usize, save: bool) {
    let v = pack(vm, vcpu) | ((scratch_vm as u32) << 12) | ((save as u32) << 16) | (1 << 31);
    FP_PENDING[core].store(v, Ordering::Release);
}

/// Returns whether the current core is executing the EL1 FP/SIMD helper
/// context (an FP/SIMD switch is in flight). Such a helper runs at EL1 with
/// interrupts masked, but a physical IRQ routed to EL2 can still arrive and
/// must not switch vCPUs before the helper completes its HVC #5.
pub(crate) fn pending_active(core: usize) -> bool {
    let v = FP_PENDING[core].load(Ordering::Acquire);
    v != INVALID && (v & (1 << 31)) != 0
}

pub(crate) fn take_pending(core: usize) -> Option<(usize, u8, usize, bool)> {
    let v = FP_PENDING[core].swap(INVALID, Ordering::AcqRel);
    if v == INVALID || (v & (1 << 31)) == 0 {
        return None;
    }
    Some((
        (v & 0xFF) as usize,
        ((v >> 8) & 0x0F) as u8,
        ((v >> 12) & 0x0F) as usize,
        ((v >> 16) & 1) != 0,
    ))
}

/// # Safety
/// `core` must be a valid physical core and the returned context is only
/// entered while its stage-2 mapping and HVC #5 path are installed.
pub(crate) unsafe fn helper_ctx(core: usize) -> *mut GuestContext {
    unsafe { FP_HELPER_CTX[core].as_mut_ptr() }
}

/// Copies one vCPU's saved state into `dst_scratch` using integer loads/stores.
/// # Safety
/// `dst_scratch`, `src_vm` and `src_vcpu` must be valid indices; the caller
/// must not run concurrently with another access to the same state pages.
pub(crate) unsafe fn copy_state_to_scratch(
    dst_scratch: usize,
    src_vm: usize,
    src_vcpu: u8,
    save: bool,
) {
    unsafe {
        let src = core::ptr::addr_of!(FP_STATES[src_vm]) as *const u8;
        let src = src.add(src_vcpu as usize * STATE_SIZE);
        let dst = core::ptr::addr_of_mut!(FP_SCRATCH[dst_scratch]) as *mut u8;
        if save {
            for i in 0..STATE_SIZE {
                core::ptr::write_volatile(dst.add(i), core::ptr::read_volatile(src.add(i)));
            }
        } else {
            for i in 0..STATE_SIZE {
                core::ptr::write_volatile(dst.add(i), 0);
            }
        }
    }
}

/// # Safety
/// `vm` must be a configured VM index and no vCPU of that VM may be running.
pub(crate) unsafe fn zero_state(vm: usize) {
    unsafe {
        let p = core::ptr::addr_of_mut!(FP_STATES[vm]) as *mut u8;
        for i in 0..4096 {
            core::ptr::write_volatile(p.add(i), 0);
        }
    }
}

/// # Safety
/// `vm` must be a configured VM index and the scratch page must not be in use
/// by the EL1 FP helper on any core.
pub(crate) unsafe fn clear_scratch(vm: usize) {
    unsafe {
        let p = core::ptr::addr_of_mut!(FP_SCRATCH[vm]) as *mut u8;
        for i in 0..STATE_SIZE {
            core::ptr::write_volatile(p.add(i), 0);
        }
    }
}

extern "C" {
    fn eret_fp_helper(entry: u64, x0: u64, x1: u64, sp: u64) -> !;
}

core::arch::global_asm!(
    r#"
    .section .text, "ax"
    .global eret_fp_helper
    .type eret_fp_helper, %function
eret_fp_helper:
    msr elr_el2, x0
    mov x4, #0x3c5
    msr spsr_el2, x4
    msr sp_el1, x3
    mov x4, #0x300000
    msr cpacr_el1, x4
    msr sctlr_el1, xzr
    mov x0, x1
    mov x1, x2
    eret
    .size eret_fp_helper, . - eret_fp_helper
    "#
);

/// ERETs to the EL1 helper with x0/x1 state pointers.
///
/// # Safety
/// The caller must have set VTTBR/stage-2 to a table mapping the helper code,
/// state and scratch pages, and must have installed the HVC #5 path.
pub(crate) unsafe fn enter_helper(_core: usize, entry: u64, x0: u64, x1: u64) -> ! {
    let sp = x1 + 4096 - 16;
    unsafe { eret_fp_helper(HELPER_CODE_IPA + entry, x0, x1, sp) }
}
