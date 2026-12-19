// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Abstract description of a VM memory partition.
//!
//! A [`Partition`] describes a range of guest physical address space (IPA) and
//! its access attributes. It is the input to the stage-2 page-table builder
//! ([`crate::stage2`]).

/// Byte offset of the guest code within a partition (relative to its base).
pub const GUEST_CODE_OFFSET: u64 = 0x0000;
/// Byte offset of the per-VM counter within a partition (relative to its base).
pub const GUEST_COUNTER_OFFSET: u64 = 0x1000;
/// Byte offset of the shared-memory IPC region within a partition.
pub const GUEST_IPC_OFFSET: u64 = 0x2000;
/// Byte offset of the guest EL1 stack within a partition (the stack grows down
/// from here).
pub const GUEST_STACK_OFFSET: u64 = 0x8000;

/// Access permission of a memory partition.
///
/// Directly maps to the S2AP[1:0] field of a stage-2 descriptor (see
/// [`crate::stage2`]). Note that the stage-2 S2AP encoding **differs** from the
/// stage-1 AP encoding:
/// * `ReadWrite` → S2AP = 0b11 (read/write)
/// * `ReadOnly`  → S2AP = 0b01 (read-only)
/// * `0b00` = no access, `0b10` = write-only (unused in Phase 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Read and write permitted.
    ReadWrite,
    /// Read-only.
    ReadOnly,
    /// No access: any guest access traps to EL2 (virtual device emulation).
    None,
}

impl Access {
    /// Returns the S2AP[1:0] value for a stage-2 descriptor.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::partition::Access;
    /// assert_eq!(Access::ReadWrite.s2ap_bits(), 0b11);
    /// assert_eq!(Access::ReadOnly.s2ap_bits(), 0b01);
    /// assert_eq!(Access::None.s2ap_bits(), 0b00);
    /// ```
    pub const fn s2ap_bits(self) -> u64 {
        match self {
            Access::ReadWrite => 0b11,
            Access::ReadOnly => 0b01,
            Access::None => 0b00,
        }
    }
}

/// Description of a guest physical address (IPA) partition, the input to the
/// stage-2 builder.
///
/// # Constraints
///
/// The Phase 0 stage-2 builder only supports partitions that are 2 MiB aligned
/// with a size that is a non-zero multiple of 2 MiB (mapped with 2 MiB blocks).
/// `base` and `size` must satisfy that constraint, otherwise
/// [`crate::stage2::Stage2Builder`] returns an error.
///
/// # Examples
///
/// ```
/// use murus_hv_core::{Partition, partition::Access};
///
/// let p = Partition {
///     base: 0x50000000,
///     size: 0x10000000, // 256 MiB
///     access: Access::ReadWrite,
///     executable: true,
///     memattr: 0b1111, // Normal Outer/Inner Write-Back Cacheable
/// };
///
/// assert!(p.is_2m_aligned());
/// assert_eq!(p.counter_addr(), 0x50001000);
/// assert_eq!(p.ipc_addr(), 0x50002000);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Partition {
    /// Partition start IPA (bytes); must be 2 MiB aligned.
    pub base: u64,
    /// Partition size (bytes); must be a non-zero multiple of 2 MiB.
    pub size: u64,
    /// Access permission (S2AP).
    pub access: Access,
    /// Whether execution is permitted (`false` sets XN in the descriptor).
    pub executable: bool,
    /// Stage-2 `MemAttr[3:0]` **direct encoding** (ARM ARM Table D8-96):
    /// `0b1111` = Normal Outer/Inner Write-Back Cacheable (RAM), `0b0000` =
    /// Device-nGnRnE (MMIO). This is **not** a `MAIR_EL2` index — `MAIR_EL2`
    /// only supplies attributes for EL2 stage-1 translations, which are disabled
    /// (`HCR_EL2.E2H = 0`, `SCTLR_EL2.M = 0`).
    pub memattr: u8,
}

impl Partition {
    /// Whether this partition satisfies the Phase 0 stage-2 2 MiB alignment
    /// constraint.
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::{Partition, partition::Access};
    /// let p = Partition { base: 0x50000000, size: 0x200000, access: Access::ReadWrite, executable: true, memattr: 0b1111 };
    /// assert!(p.is_2m_aligned());
    /// let q = Partition { base: 0x50001000, ..p };
    /// assert!(!q.is_2m_aligned());
    /// ```
    pub const fn is_2m_aligned(&self) -> bool {
        self.base.is_multiple_of(2 * 1024 * 1024) && self.size.is_multiple_of(2 * 1024 * 1024)
    }

    /// Returns the counter address (`base + GUEST_COUNTER_OFFSET`).
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::{Partition, partition::Access};
    /// let p = Partition { base: 0x50000000, size: 0x200000, access: Access::ReadWrite, executable: true, memattr: 0b1111 };
    /// assert_eq!(p.counter_addr(), 0x50001000);
    /// ```
    pub const fn counter_addr(&self) -> u64 {
        self.base + GUEST_COUNTER_OFFSET
    }

    /// Returns the shared IPC region address (`base + GUEST_IPC_OFFSET`).
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::{Partition, partition::Access};
    /// let p = Partition { base: 0x50000000, size: 0x200000, access: Access::ReadWrite, executable: true, memattr: 0b1111 };
    /// assert_eq!(p.ipc_addr(), 0x50002000);
    /// ```
    pub const fn ipc_addr(&self) -> u64 {
        self.base + GUEST_IPC_OFFSET
    }

    /// Returns the guest code load address (`base + GUEST_CODE_OFFSET`).
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::{Partition, partition::Access};
    /// let p = Partition { base: 0x50000000, size: 0x200000, access: Access::ReadWrite, executable: true, memattr: 0b1111 };
    /// assert_eq!(p.code_addr(), 0x50000000);
    /// ```
    pub const fn code_addr(&self) -> u64 {
        self.base + GUEST_CODE_OFFSET
    }

    /// Returns the guest EL1 stack top address (`base + GUEST_STACK_OFFSET`).
    ///
    /// # Examples
    /// ```
    /// use murus_hv_core::{Partition, partition::Access};
    /// let p = Partition { base: 0x50000000, size: 0x200000, access: Access::ReadWrite, executable: true, memattr: 0b1111 };
    /// assert_eq!(p.guest_stack_addr(), 0x50008000);
    /// ```
    pub const fn guest_stack_addr(&self) -> u64 {
        self.base + GUEST_STACK_OFFSET
    }
}

// Compile-time layout invariants (AOU-005): the per-VM regions (guest code,
// counter, IPC ring, guest stack) must all fit within the first 2 MiB block of
// a partition and must not overlap. Enforced here rather than in a test so a
// violation is a build error, not a test failure.
const _: () = {
    assert!(GUEST_CODE_OFFSET < GUEST_COUNTER_OFFSET);
    assert!(GUEST_COUNTER_OFFSET < GUEST_IPC_OFFSET);
    assert!(GUEST_IPC_OFFSET as usize + crate::ipc::IPC_TOTAL_BYTES <= GUEST_STACK_OFFSET as usize);
    assert!(GUEST_STACK_OFFSET < 2 * 1024 * 1024);
    assert!(GUEST_CODE_OFFSET < 2 * 1024 * 1024);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_s2ap_encoding() {
        assert_eq!(Access::ReadWrite.s2ap_bits(), 0b11);
        assert_eq!(Access::ReadOnly.s2ap_bits(), 0b01);
    }

    #[test]
    fn partition_alignment_check() {
        let p = Partition {
            base: 0x50000000,
            size: 0x10000000,
            access: Access::ReadWrite,
            executable: true,
            memattr: 0b1111,
        };
        assert!(p.is_2m_aligned());
        assert_eq!(p.counter_addr(), 0x50001000);
        assert_eq!(p.ipc_addr(), 0x50002000);
        assert_eq!(p.code_addr(), 0x50000000);
        assert_eq!(p.guest_stack_addr(), 0x50008000);
    }

    #[test]
    fn partition_rejects_unaligned() {
        let p = Partition {
            base: 0x50001000,
            size: 0x10000000,
            access: Access::ReadWrite,
            executable: true,
            memattr: 0b1111,
        };
        assert!(!p.is_2m_aligned());
    }
}
