// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! VM abstraction: the guest context ([`GuestContext`]), VM identity ([`VmId`])
//! and the [`Vm`] struct.

use crate::partition::Partition;

/// VM identity.
///
/// Phase 0 supports two VMs. `VmId` is used for both:
/// * the scheduler round-robin order;
/// * the 16-bit VMID in VTTBR_EL2: VM0 → 1, VM1 → 2 (VMID 0 is reserved).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum VmId {
    /// The first VM (VMID = 1).
    Vm0,
    /// The second VM (VMID = 2).
    Vm1,
}

impl VmId {
    /// The number of VMs in the Phase 0 round-robin set (single source of truth
    /// for iterating the whole set).
    pub const COUNT: usize = 2;

    /// All VM IDs in round-robin order.
    pub const ALL: [VmId; 2] = [VmId::Vm0, VmId::Vm1];

    /// Returns the VMID used in VTTBR_EL2 (0 reserved, so start at 1).
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::VmId;
    /// assert_eq!(VmId::Vm0.vmid(), 1);
    /// assert_eq!(VmId::Vm1.vmid(), 2);
    /// ```
    pub const fn vmid(self) -> u16 {
        match self {
            VmId::Vm0 => 1,
            VmId::Vm1 => 2,
        }
    }

    /// Returns the next VM in round-robin order.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::VmId;
    /// assert_eq!(VmId::Vm0.next(), VmId::Vm1);
    /// assert_eq!(VmId::Vm1.next(), VmId::Vm0);
    /// ```
    pub const fn next(self) -> VmId {
        match self {
            VmId::Vm0 => VmId::Vm1,
            VmId::Vm1 => VmId::Vm0,
        }
    }

    /// Returns a debug index (0 or 1).
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::VmId;
    /// assert_eq!(VmId::Vm0.index(), 0);
    /// assert_eq!(VmId::Vm1.index(), 1);
    /// ```
    pub const fn index(self) -> usize {
        match self {
            VmId::Vm0 => 0,
            VmId::Vm1 => 1,
        }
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
/// * OSLAR_EL1 (write-only debug) and the ICC_*/ICH_* vGIC registers are out of
///   scope for this context (vGIC is Phase 1).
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
}

/// The initial PSTATE for a guest's first entry into EL1.
///
/// Bit fields: M[3:0] = 0b0101 (EL1h, AArch64), F/A/D masked (bits 6/8/9 = 1),
/// I (IRQ) = 0 unmasked — so the CNTHP physical IRQ can trap to EL2 during guest
/// execution for time-slice preemption.
pub const GUEST_ENTRY_PSTATE: u64 = 0x345;

impl GuestContext {
    /// Builds a guest's "first entry" context.
    ///
    /// * `entry_pc` — guest code entry address (partition base + code offset).
    /// * `counter_addr` — counter address, passed to the guest as `x0`.
    /// * `sp_el1` — the guest's EL1 stack pointer.
    ///
    /// All other EL1 system registers are set to their reset values (MMU off,
    /// `SCTLR_EL1.M = 0`).
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::GuestContext;
    /// let ctx = GuestContext::new_entry(0x50000000, 0x50001000, 0x50008000);
    /// assert_eq!(ctx.pc, 0x50000000);
    /// assert_eq!(ctx.x[0], 0x50001000);
    /// assert_eq!(ctx.sp_el1, 0x50008000);
    /// ```
    ///
    /// # Panics
    ///
    /// This function does not panic.
    pub fn new_entry(entry_pc: u64, counter_addr: u64, sp_el1: u64) -> Self {
        let mut ctx = GuestContext {
            x: [0; 31],
            pc: entry_pc,
            pstate: GUEST_ENTRY_PSTATE,
            sp_el0: 0,
            sp_el1,
            elr_el1: 0,
            spsr_el1: 0,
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
        };
        ctx.x[0] = counter_addr;
        ctx
    }
}

/// A VM's runtime state.
pub struct Vm {
    /// VM identity.
    pub id: VmId,
    /// Memory partition description (guest code + counter + IPC region).
    pub partition: Partition,
    /// Guest context.
    pub context: GuestContext,
    /// Whether this VM has been terminated (e.g. after an unexpected synchronous
    /// trap) and must no longer be scheduled. When a guest faults, the
    /// hypervisor records evidence, marks it halted, and continues scheduling
    /// the remaining VM(s) instead of halting the whole machine (A3).
    pub halted: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vmid_is_never_zero() {
        assert_eq!(VmId::Vm0.vmid(), 1);
        assert_eq!(VmId::Vm1.vmid(), 2);
    }

    #[test]
    fn round_robin_alternates() {
        assert_eq!(VmId::Vm0.next(), VmId::Vm1);
        assert_eq!(VmId::Vm1.next(), VmId::Vm0);
    }

    #[test]
    fn entry_context_sets_x0_pc_and_el1h() {
        let ctx = GuestContext::new_entry(0x50000000, 0x50001000, 0x50008000);
        assert_eq!(ctx.x[0], 0x50001000);
        assert_eq!(ctx.pc, 0x50000000);
        assert_eq!(ctx.sp_el1, 0x50008000);
        // EL1h (M=0b0101), IRQ unmasked (bit 7 = 0).
        assert_eq!(ctx.pstate & 0xF, 0b0101);
        assert_eq!((ctx.pstate >> 7) & 1, 0);
    }
}
