// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Platform abstraction ([`Platform`]) and memory-layout description
//! ([`MemoryLayout`]).
//!
//! `hv-core` knows no board-level details; the platform crate
//! (`murus-platform-qemu-virt`) implements [`Platform`], injecting the UART,
//! GIC, timer and memory layout into the core. This trait is deliberately
//! coarse in Phase 0 and will be refined in Phase 1.

/// Platform memory layout (board-level constants).
///
/// Provided by the platform crate and consumed by the core when building the
/// stage-2 tables and loading the guests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryLayout {
    /// Physical RAM base (QEMU virt: `0x40000000`).
    pub ram_base: u64,
    /// Physical RAM size (QEMU virt: `0x80000000` = 2 GiB).
    pub ram_size: u64,
    /// VM0 partition base.
    pub vm0_base: u64,
    /// VM0 partition size.
    pub vm0_size: u64,
    /// VM1 partition base.
    pub vm1_base: u64,
    /// VM1 partition size.
    pub vm1_size: u64,
}

impl MemoryLayout {
    /// Whether the layout is internally consistent: both VM partitions fit
    /// entirely within RAM and do not overlap each other (AOU-005).
    pub fn validate(&self) -> bool {
        let ram_end = self.ram_base.checked_add(self.ram_size);
        let vm0_end = self.vm0_base.checked_add(self.vm0_size);
        let vm1_end = self.vm1_base.checked_add(self.vm1_size);

        let (Some(ram_end), Some(vm0_end), Some(vm1_end)) = (ram_end, vm0_end, vm1_end) else {
            return false;
        };

        let vm0_in_ram = self.vm0_base >= self.ram_base && vm0_end <= ram_end;
        let vm1_in_ram = self.vm1_base >= self.ram_base && vm1_end <= ram_end;
        let no_overlap = vm0_end <= self.vm1_base || vm1_end <= self.vm0_base;

        vm0_in_ram && vm1_in_ram && no_overlap
    }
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

    /// Returns the platform memory layout.
    fn memory_layout(&self) -> &'static MemoryLayout;

    /// Returns the guest stub (guest-stub flat binary) bytes, copied by the
    /// core into each VM partition at boot.
    fn guest_stub(&self) -> &'static [u8];

    /// Initializes the physical interrupt subsystem (GICv3, CPU0 only) and the
    /// EL2 physical timer (CNTHP, 1 ms).
    ///
    /// Must be called after the EL2 system registers are configured.
    fn init_interrupts(&self);

    /// Handles one EL2 physical IRQ: acknowledges the GIC interrupt and, if it
    /// is the CNTHP timer, reloads the timer.
    ///
    /// # Returns
    ///
    /// `true` when the CNTHP timer was the source (the caller should switch VM);
    /// `false` for a spurious interrupt or an unexpected INTID (the caller
    /// should resume the same guest). Called from the core's IRQ trap path.
    fn on_el2_timer_irq(&self) -> bool;

    /// Deterministic exit: ends QEMU via the semihosting `SYS_EXIT` call (CI).
    fn exit(&self, status: u64) -> !;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn qemu_layout() -> MemoryLayout {
        MemoryLayout {
            ram_base: 0x4000_0000,
            ram_size: 0x8000_0000,
            vm0_base: 0x5000_0000,
            vm0_size: 0x1000_0000,
            vm1_base: 0x6000_0000,
            vm1_size: 0x1000_0000,
        }
    }

    #[test]
    fn valid_qemu_layout_passes() {
        assert!(qemu_layout().validate());
    }

    #[test]
    fn overlapping_partitions_fail() {
        let mut l = qemu_layout();
        l.vm1_base = l.vm0_base + 0x1000; // overlap into VM0
        assert!(!l.validate());
    }

    #[test]
    fn partition_outside_ram_fails() {
        let mut l = qemu_layout();
        // RAM spans 0x40000000..0xC0000000 (2 GiB); place VM1 beyond its end.
        l.vm1_base = 0xE000_0000;
        assert!(!l.validate());
    }
}
