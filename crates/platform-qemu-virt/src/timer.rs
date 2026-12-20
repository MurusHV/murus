// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! EL2 physical timer (CNTHP) driver: the 1 ms scheduling quantum source.
//!
//! `HCR_EL2.IMO` routes the physical timer interrupt to EL2; the GIC delivers
//! it as PPI 26. Each expiry reloads `CNTHP_CVAL_EL2` (absolute) for the next
//! quantum.

/// Arms the EL2 physical timer and enables its interrupt.
///
/// # Safety
/// Must be called once, at EL2, after GIC PPI 26 is configured.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn init() {
    unsafe {
        let _ = reload();
        // CNTHP_CTL_EL2: ENABLE (bit 0) = 1, IMASK (bit 1) = 0.
        core::arch::asm!("msr cnthp_ctl_el2, {v}", v = in(reg) 1u64);
    }
}

/// Reloads the timer for the next 1 ms quantum.
///
/// Uses an **absolute** expiry (`CNTHP_CVAL_EL2 = CNTPCT_EL0 + period`) rather
/// than a relative one (`CNTHP_TVAL_EL2`), so the quantum is measured from the
/// moment of reload and cannot be silently shortened by work performed between
/// arming and the next ERET (C1).
///
/// Returns `(before, after)` = `CNTPCT_EL0` sampled immediately before and after
/// the reload, for switch-log observability (N-7).
///
/// # Safety
/// Must be called at EL2 with the timer accessible.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn reload() -> (u64, u64) {
    unsafe { reload_us(1000) }
}

/// Reloads the timer for an arbitrary microsecond budget (M5 TDM).
///
/// # Safety
/// Must be called at EL2 with the timer accessible.
pub unsafe fn reload_us(micros: u32) -> (u64, u64) {
    let ticks = (cntfrq() * micros as u64) / 1_000_000;
    let before = unsafe { read_cntpct() };
    unsafe {
        core::arch::asm!("msr cnthp_cval_el2, {v}", v = in(reg) before + ticks);
    }
    let after = unsafe { read_cntpct() };
    (before, after)
}

/// Reads the physical counter (`CNTPCT_EL0`).
///
/// # Safety
/// Reading CNTPCT_EL0 is always permitted at EL2.
///
/// # Examples
///
/// No runnable example (AArch64 inline assembly, host-incompatible); exercised
/// by `make test-run` under QEMU.
pub unsafe fn read_cntpct() -> u64 {
    let v: u64;
    // SAFETY: reading CNTPCT_EL0 is always permitted at EL2.
    unsafe {
        core::arch::asm!("mrs {v}, cntpct_el0", v = out(reg) v);
    }
    v
}

/// Reads the system counter frequency (`CNTFRQ_EL0`).
///
/// # Safety
/// Reading `CNTFRQ_EL0` is always permitted at EL2.
pub fn cntfrq() -> u64 {
    let v: u64;
    // SAFETY: reading CNTFRQ_EL0 is always permitted at EL2.
    unsafe {
        core::arch::asm!("mrs {v}, cntfrq_el0", v = out(reg) v);
    }
    v
}

/// Public wrapper for the platform crate counter frequency.
///
/// # Safety
///
/// No additional safety requirements: the caller must be running at EL2 (where
/// `CNTFRQ_EL0` is accessible); this wrapper performs no other privileged
/// side effects.
pub unsafe fn cntfrq_public() -> u64 {
    cntfrq()
}
