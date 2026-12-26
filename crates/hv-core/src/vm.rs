// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! VM abstraction: the guest context ([`GuestContext`]), VM identity ([`VmId`])
//! and the [`Vm`] struct.

use crate::config::MAX_VCPUS_PER_VM;
use crate::partition::Partition;

/// VM identity.
///
/// `VmId` is a compact index in the configured VM array (`0..vm_count`). It is
/// used for the scheduler round-robin order, the per-VM stage-2/AArch64 context
/// selection, and the 16-bit VMID written to `VTTBR_EL2` (VMID 0 is reserved,
/// so index `i` maps to VMID `i + 1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct VmId(u8);

impl VmId {
    /// Creates a VM identity from a zero-based configuration index.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::VmId;
    /// assert_eq!(VmId::from_index(0).vmid(), 1);
    /// assert_eq!(VmId::from_index(1).vmid(), 2);
    /// ```
    pub const fn from_index(index: usize) -> Self {
        VmId(index as u8)
    }

    /// Returns the zero-based index into the configured VM array.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::VmId;
    /// assert_eq!(VmId::from_index(0).index(), 0);
    /// assert_eq!(VmId::from_index(2).index(), 2);
    /// ```
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// Returns the VMID used in `VTTBR_EL2` (0 is reserved, so start at 1).
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::VmId;
    /// assert_eq!(VmId::from_index(0).vmid(), 1);
    /// assert_eq!(VmId::from_index(1).vmid(), 2);
    /// ```
    pub const fn vmid(self) -> u16 {
        self.0 as u16 + 1
    }

    /// Returns the next VM in round-robin order for a set of `count` VMs.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::VmId;
    /// let a = VmId::from_index(0);
    /// let b = VmId::from_index(1);
    /// assert_eq!(a.next(2), b);
    /// assert_eq!(b.next(2), a);
    /// ```
    pub const fn next(self, count: usize) -> VmId {
        VmId(if (self.0 as usize + 1) >= count {
            0
        } else {
            self.0 + 1
        })
    }
}

/// The complete architectural context of an EL1 guest.
///
/// # Register ownership (RC-19)
///
/// This struct holds only **per-VM** state — every field is saved on a trap into
/// EL2 and restored before ERET back into the guest. **Hypervisor-global** EL2
/// registers (HCR_EL2, VTCR_EL2, MAIR_EL2, SCTLR_EL2, VBAR_EL2) are deliberately
/// absent: they are configured once in `arch::sysregs::configure_el2` and are
/// not per-VM; only VTTBR_EL2 (VMID + stage-2 root) is switched per VM.
///
/// Within the per-VM set, a few fields are **hardware-banked**: `pc`/`pstate`
/// are the guest's EL2-visible state (ELR_EL2/SPSR_EL2), and `elr_el1`/`spsr_el1`
/// are the guest's own EL1 exception-return state (ELR_EL1/SPSR_EL1); the
/// hardware banks both on the exception that brought us to EL2, and we capture
/// them here so the switch is faithful.
///
/// The field order strictly matches the `save`/`restore` assembly in
/// [`crate::arch`]: `x` (x0..x30) is the first 31 contiguous `u64`s (offset 0),
/// written by `stp`/`ldp`; the remaining fields are read/written by name.
///
/// Notes:
/// * `pc` / `pstate` are the guest's "PC/PSTATE at trap" (ELR_EL2/SPSR_EL2),
///   written to ELR_EL2/SPSR_EL2 on ERET into the guest.
/// * `elr_el1` / `spsr_el1` are the guest's own EL1 exception-return state and
///   must not be confused with the above (ADR-005).
/// * OSLAR_EL1 (write-only debug) is out of scope for this context.
/// * The vGIC virtual CPU interface registers (`ICH_VMCR_EL2`, `ICH_LR*_EL2`)
///   are hardware-banked per physical core and saved/restored per vCPU here.
///   This is required when two vCPUs share one pCPU under static TDM: without
///   it, one vCPU's pending/active list registers leak into the other. Full
///   per-vCPU pending-interrupt queues, priority/preemption and SGI state
///   remain out of scope (batch 6).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct GuestContext {
    /// General-purpose registers x0..x30 (31 registers). Per-VM.
    pub x: [u64; 31],
    /// Guest PC (ELR_EL2 at trap time). Per-VM, hardware-banked.
    pub pc: u64,
    /// Guest PSTATE (SPSR_EL2 at trap time). Per-VM, hardware-banked.
    pub pstate: u64,
    /// Stack pointer SP_EL0. Per-VM.
    pub sp_el0: u64,
    /// Stack pointer SP_EL1. Per-VM.
    pub sp_el1: u64,
    /// Guest exception-return address ELR_EL1. Per-VM, hardware-banked.
    pub elr_el1: u64,
    /// Guest saved PSTATE (SPSR_EL1). Per-VM, hardware-banked.
    pub spsr_el1: u64,
    /// Guest exception syndrome ESR_EL1. Per-vCPU: a vCPU that is preempted
    /// while handling an EL1 exception must see its own syndrome when it
    /// resumes. Not hardware-banked across vCPUs sharing one pCPU.
    pub esr_el1: u64,
    /// Guest fault address FAR_EL1. Per-vCPU for the same reason as
    /// [`Self::esr_el1`].
    pub far_el1: u64,
    /// System control register SCTLR_EL1. Per-VM.
    pub sctlr_el1: u64,
    /// Translation control register TCR_EL1. Per-VM.
    pub tcr_el1: u64,
    /// Translation table base TTBR0_EL1. Per-VM.
    pub ttbr0_el1: u64,
    /// Translation table base TTBR1_EL1. Per-VM.
    pub ttbr1_el1: u64,
    /// Memory attributes MAIR_EL1. Per-VM.
    pub mair_el1: u64,
    /// Vector table base VBAR_EL1. Per-VM.
    pub vbar_el1: u64,
    /// Architectural feature access CPACR_EL1. Per-VM.
    pub cpacr_el1: u64,
    /// Debug monitor MDSCR_EL1. Per-VM.
    pub mdscr_el1: u64,
    /// Software thread ID TPIDR_EL0. Per-VM.
    pub tpidr_el0: u64,
    /// Software thread ID TPIDR_EL1. Per-VM.
    pub tpidr_el1: u64,
    /// Read-only software thread ID TPIDRRO_EL0. Per-VM.
    pub tpidrro_el0: u64,
    /// Virtual timer control CNTV_CTL_EL0. Per-VM (vTimer in Phase 1).
    pub cntv_ctl_el0: u64,
    /// Virtual timer compare value CNTV_CVAL_EL0. Per-VM (vTimer in Phase 1).
    pub cntv_cval_el0: u64,
    /// Virtual timer count value CNTV_TVAL_EL0. Per-VM (vTimer in Phase 1).
    pub cntv_tval_el0: u64,
    /// Counter access control CNTKCTL_EL1. Per-VM.
    pub cntkctl_el1: u64,
    /// vGIC virtual CPU interface control `ICH_VMCR_EL2` (virtual PMR, BPR,
    /// CTLR and group enables). Per-vCPU; see [`VGIC_DEFAULT_VMCR`].
    pub vgic_vmcr: u64,
    /// vGIC list register 0 (`ICH_LR0_EL2`). Per-vCPU; ownership must switch
    /// with the vCPU on a shared pCPU (TDM).
    pub vgic_lr0: u64,
    /// vGIC list register 1 (`ICH_LR1_EL2`).
    pub vgic_lr1: u64,
    /// vGIC list register 2 (`ICH_LR2_EL2`).
    pub vgic_lr2: u64,
    /// vGIC list register 3 (`ICH_LR3_EL2`).
    pub vgic_lr3: u64,
}

/// The initial PSTATE for a guest's first entry into EL1.
///
/// Bit fields: M[3:0] = 0b0101 (EL1h, AArch64), F/A/D masked (bits 6/8/9 = 1),
/// I (IRQ) = 0 unmasked — so the CNTHP physical IRQ can trap to EL2 during guest
/// execution for time-slice preemption.
pub const GUEST_ENTRY_PSTATE: u64 = 0x345;

/// Reset/initial value of `ICH_VMCR_EL2` for a vCPU that has not programmed
/// its virtual CPU interface yet: virtual priority mask `0xFF` (bits 31:24)
/// and virtual Group 1 enable (bit 1). Kept in sync with
/// `arch::sysregs::configure_vgic`.
pub const VGIC_DEFAULT_VMCR: u64 = (0xFFu64 << 24) | (1u64 << 1);

impl GuestContext {
    /// Builds a guest's "first entry" context.
    ///
    /// * `entry_pc` — guest code entry address (partition base + code offset).
    /// * `info_addr` — boot descriptor address, passed to the guest as `x0`.
    /// * `sp_el1` — the guest's EL1 stack pointer.
    ///
    /// All other EL1 system registers are set to their reset values (MMU off,
    /// `SCTLR_EL1.M = 0`).
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::GuestContext;
    /// let ctx = GuestContext::new_entry(0x50000000, 0x50000000, 0x50008000);
    /// assert_eq!(ctx.pc, 0x50000000);
    /// assert_eq!(ctx.x[0], 0x50000000);
    /// assert_eq!(ctx.sp_el1, 0x50008000);
    /// ```
    ///
    /// # Panics
    ///
    /// This function does not panic.
    pub fn new_entry(entry_pc: u64, info_addr: u64, sp_el1: u64) -> Self {
        // Keep the list-register clear scalar: a constant four-element zero
        // initializer is vectorized into a NEON store at EL2, which the
        // FP/SIMD audit forbids.
        let lr_zero = core::hint::black_box(0u64);
        let mut ctx = GuestContext {
            x: [0; 31],
            pc: entry_pc,
            pstate: GUEST_ENTRY_PSTATE,
            sp_el0: 0,
            sp_el1,
            elr_el1: 0,
            spsr_el1: 0,
            esr_el1: 0,
            far_el1: 0,
            sctlr_el1: 0, // MMU off
            tcr_el1: 0,
            ttbr0_el1: 0,
            ttbr1_el1: 0,
            mair_el1: 0,
            vbar_el1: 0,
            cpacr_el1: 0,
            mdscr_el1: 0,
            tpidr_el0: 0,
            tpidr_el1: 0,
            tpidrro_el0: 0,
            cntv_ctl_el0: 0,
            cntv_cval_el0: 0,
            cntv_tval_el0: 0,
            cntkctl_el1: 0,
            vgic_vmcr: VGIC_DEFAULT_VMCR,
            vgic_lr0: lr_zero,
            vgic_lr1: lr_zero,
            vgic_lr2: lr_zero,
            vgic_lr3: lr_zero,
        };
        ctx.x[0] = info_addr;
        ctx
    }
}

/// A VM's runtime state.
#[derive(Clone, Copy)]
pub struct Vm {
    /// VM identity.
    pub id: VmId,
    /// Memory partition description (guest code + counter + IPC region).
    pub partition: Partition,
    /// Per-vCPU guest contexts (index = vCPU number).
    pub contexts: [GuestContext; MAX_VCPUS_PER_VM],
    /// Bitmask of halted/offline vCPUs (bit `i` = vCPU `i`). vCPU 0 starts
    /// online; secondary vCPUs start offline until PSCI CPU_ON.
    pub vcpu_halted: u8,
    /// Whether this VM has been terminated (e.g. after an unexpected synchronous
    /// trap) and must no longer be scheduled. When a guest faults, the
    /// hypervisor records evidence, marks it halted, and continues scheduling
    /// the remaining VM(s) instead of halting the whole machine (A3).
    pub halted: bool,
    /// `CNTVOFF_EL2` value for this VM's virtual counter (M2): virtual time =
    /// physical `CNTPCT_EL0` - `cntvoff`. Chosen timer model: offset, not CVAL
    /// rewriting.
    pub cntvoff: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vmid_is_never_zero() {
        assert_eq!(VmId::from_index(0).vmid(), 1);
        assert_eq!(VmId::from_index(5).vmid(), 6);
    }

    #[test]
    fn round_robin_wraps_for_configured_count() {
        let a = VmId::from_index(0);
        let b = VmId::from_index(1);
        let c = VmId::from_index(2);
        assert_eq!(a.next(3), b);
        assert_eq!(b.next(3), c);
        assert_eq!(c.next(3), a);
    }

    #[test]
    fn entry_context_sets_x0_pc_and_el1h() {
        let ctx = GuestContext::new_entry(0x50000000, 0x50000000, 0x50008000);
        assert_eq!(ctx.x[0], 0x50000000);
        assert_eq!(ctx.pc, 0x50000000);
        assert_eq!(ctx.sp_el1, 0x50008000);
        // EL1h (M=0b0101), IRQ unmasked (bit 7 = 0).
        assert_eq!(ctx.pstate & 0xF, 0b0101);
        assert_eq!((ctx.pstate >> 7) & 1, 0);
    }
}
