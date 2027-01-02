// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Board-level memory-map constants for the QEMU `virt` machine (aarch64).
//!
//! These addresses are the platform's private detail; guest partitions and
//! UART pages come from the generated configuration instead.

/// Physical RAM base (QEMU `virt`).
pub const RAM_BASE: u64 = 0x4000_0000;

/// Physical RAM size in MiB (2048 MiB = 2 GiB).
///
/// This is the single source of truth for guest RAM. The top-level Makefile
/// derives its `-m` QEMU argument from this value (C2), so the two can never
/// drift apart.
const RAM_SIZE_MIB: u64 = 2048;

/// Physical RAM size in bytes (derived from `RAM_SIZE_MIB`).
pub const RAM_SIZE: u64 = RAM_SIZE_MIB * 1024 * 1024;

/// PL011 UART0 MMIO base (QEMU `virt`): hypervisor console.
pub const UART_BASE: u64 = 0x0900_0000;

/// PL011 UART1 MMIO base (QEMU `virt`): shared VM virtual-UART backend.
pub const UART1_BASE: u64 = 0x0904_0000;

/// GICv3 distributor base (QEMU `virt`).
pub const GICD_BASE: u64 = 0x0800_0000;
/// GICv3 redistributor base for CPU0 (QEMU `virt`).
pub const GICR_BASE: u64 = 0x080A_0000;
