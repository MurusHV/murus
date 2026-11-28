// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Board-level memory-map constants for the QEMU `virt` machine (aarch64).
//!
//! These addresses are the platform's private detail; `hv-core` never sees them
//! directly — it only consumes the [`MemoryLayout`](murus_hv_core::MemoryLayout)
//! returned by [`super::QemuVirt`].

use murus_hv_core::MemoryLayout;

/// Physical RAM base (QEMU `virt`).
pub const RAM_BASE: u64 = 0x4000_0000;
/// Physical RAM size: 2 GiB.
///
/// Must stay in sync with the `-m 2G` QEMU argument in the top-level Makefile
/// (C2); the compile-time check below pins this cross-dependency.
pub const RAM_SIZE: u64 = 0x8000_0000;

// Compile-time cross-consistency check (C2): `RAM_SIZE` must equal the `-m 2G`
// QEMU argument in the Makefile (2 GiB). `MemoryLayout::validate()` — asserted
// at boot — then guarantees the VM partitions fit within this RAM.
const _: () = assert!(RAM_SIZE == 2 * 1024 * 1024 * 1024);

/// VM0 partition base (256 MiB).
pub const VM0_BASE: u64 = 0x5000_0000;
/// VM0 partition size.
pub const VM0_SIZE: u64 = 0x1000_0000;
/// VM1 partition base (256 MiB).
pub const VM1_BASE: u64 = 0x6000_0000;
/// VM1 partition size.
pub const VM1_SIZE: u64 = 0x1000_0000;

/// PL011 UART0 MMIO base (QEMU `virt`).
pub const UART_BASE: u64 = 0x0900_0000;

/// GICv3 distributor base (QEMU `virt`).
pub const GICD_BASE: u64 = 0x0800_0000;
/// GICv3 redistributor base for CPU0 (QEMU `virt`).
pub const GICR_BASE: u64 = 0x080A_0000;

/// The static memory layout exposed to `hv-core`.
pub const QEMU_VIRT_MEMORY_LAYOUT: MemoryLayout = MemoryLayout {
    ram_base: RAM_BASE,
    ram_size: RAM_SIZE,
    vm0_base: VM0_BASE,
    vm0_size: VM0_SIZE,
    vm1_base: VM1_BASE,
    vm1_size: VM1_SIZE,
};
