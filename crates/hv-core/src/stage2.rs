// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Stage-2 page-table builder (pure function, host-testable).
//!
//! # Translation scheme (Phase 0)
//!
//! * Translation granule: 4 KB (`VTCR_EL2.TG0 = 0b00`).
//! * Input (IPA) size: 32 bits (`VTCR_EL2.T0SZ = 32`, covering 4 GB).
//! * Start level: Level 1 (`VTCR_EL2.SL0 = 0b01`), i.e. a 2-level walk
//!   (Level-1 table -> Level-2 block).
//! * Page size: **2 MB block** mappings (Level-2 block). A 256 MB partition needs
//!   128 block descriptors, occupying a single 4 KB Level-2 table; the Level-1
//!   table uses only one entry to point at it. 4 KB pages (Level-3) are deferred
//!   to Phase 1 when MMIO / fine-grained mappings are needed.
//!
//! Why we cannot start at Level 2: with a 32-bit IPA the Level-2 index is
//! `IPA[29:21]`, which only covers the low 1 GB (`IPA[31:30]` must be 0). The
//! partitions live at `0x50000000` / `0x60000000` (`IPA[30] = 1`), so a Level-1
//! table (index `IPA[31:30]`) is required to first locate the 1 GB region.
//!
//! The output is an **identity mapping**: IPA == PA. The partition base must be
//! 2 MB aligned and the size an integer multiple of 2 MB.
//!
//! # Stage-2 descriptor bit definitions (4 KB granule)
//!
//! * `[1:0]`   Descriptor type: `0b11` = table (Level-1 -> Level-2), `0b01` = block (Level-2)
//! * `[5:2]`   MemAttr: 4-bit Table D8-96 **direct encoding** (`0b1111` = Normal
//!   Outer/Inner Write-Back Cacheable, `0b0000` = Device-nGnRnE).
//!   It is **not** a `MAIR_EL2` index — `MAIR_EL2` only supplies
//!   attributes for EL2 stage-1 translations, and EL2 has no stage-1
//!   (`HCR_EL2.E2H = 0`, `SCTLR_EL2.M = 0`).
//! * `[6]`     S2AP[0] (stage-2 access permission, read; `0b11` = read-write, `0b01` = read-only)
//! * `[7]`     S2AP[1] (stage-2 access permission, write)
//! * `[9:8]`   SH (`0b11` = Inner Shareable)
//! * `[10]`    AF (access flag, software sets it to 1; `VTCR_EL2.HA = 0`)
//! * `[47:21]` Output physical address (block PA base, identity mapping)
//! * `[47:12]` Next-level table address (Level-1 table descriptor)
//! * `[53]`    RES0 (must be 0; FEAT_XNX is not implemented on Cortex-A72)
//! * `[54]`    XN (execute-never)

use crate::partition::Partition;

/// Number of bytes covered by a single 2 MB block mapping.
const BLOCK_SIZE: u64 = 2 * 1024 * 1024;
/// Number of entries in a single translation table (512 entries x 8 bytes = 4096 bytes).
const TABLE_ENTRIES: usize = 512;
/// Size of a single translation table in bytes.
const TABLE_SIZE: usize = TABLE_ENTRIES * 8;
/// Offset of the Level-1 table within the output buffer (bytes).
const LEVEL1_OFFSET: usize = 0;
/// Offset of the Level-2 table within the output buffer (bytes).
const LEVEL2_OFFSET: usize = TABLE_SIZE;
/// Total size of the stage-2 structure (Level-1 table + Level-2 table).
pub const STAGE2_SIZE: usize = TABLE_SIZE * 2;

/// Stage-2 build error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage2Error {
    /// Output buffer is too small (fewer than two tables).
    BufferTooSmall,
    /// Partition base is not 2 MB aligned.
    UnalignedBase,
    /// Partition size is zero or not an integer multiple of 2 MB.
    UnalignedSize,
    /// Partition exceeds the 32-bit IPA space (4 GB).
    IpaOverflow,
    /// Partition crosses a 1 GiB boundary (the Level-1 index of its first and
    /// last byte differ), which this single-entry builder does not support.
    CrossesOneGiB,
}

/// Stage-2 page-table builder.
///
/// Pure function: given a [`Partition`] and the root-table physical address, it
/// writes the two generated tables (Level-1 + Level-2) into `out` and returns the
/// number of bytes written. It has no side effects and can be unit-tested on the
/// host directly.
pub struct Stage2Builder;

impl Stage2Builder {
    /// Builds a stage-2 page table that identity-maps `partition` onto itself
    /// (IPA == PA).
    ///
    /// Produces a two-level contiguous structure (a total of [`STAGE2_SIZE`] bytes):
    ///
    /// * `out[LEVEL1_OFFSET..LEVEL2_OFFSET]` — Level-1 table (the root table that
    ///   `VTTBR_EL2` points at).
    /// * `out[LEVEL2_OFFSET..STAGE2_SIZE]` — Level-2 table (2 MB block descriptors).
    ///
    /// # Arguments
    ///
    /// * `partition` — partition descriptor (must be 2 MB aligned and a 2 MB
    ///   multiple in size).
    /// * `out` — output buffer, at least [`STAGE2_SIZE`] bytes.
    /// * `root_pa` — the physical address at which `out` is placed (i.e. the
    ///   Level-1 root-table address); used to write the Level-2 table's physical
    ///   address into the Level-1 table descriptor.
    ///
    /// # Returns
    ///
    /// On success the number of bytes written (always [`STAGE2_SIZE`]).
    ///
    /// # Errors
    ///
    /// Returns a [`Stage2Error`] variant describing the first invalid argument.
    ///
    /// # Panics
    ///
    /// Does not panic; all invalid inputs are reported through `Err`.
    ///
    /// # Examples
    ///
    /// ```
    /// use murus_hv_core::{Partition, partition::Access};
    /// use murus_hv_core::stage2::{Stage2Builder, STAGE2_SIZE};
    ///
    /// let partition = Partition {
    ///     base: 0x50000000,
    ///     size: 0x10000000, // 256 MiB
    ///     access: Access::ReadWrite,
    ///     executable: true,
    ///     memattr: 0b1111, // Normal Outer/Inner Write-Back Cacheable
    /// };
    ///
    /// let mut table = [0u8; STAGE2_SIZE];
    /// let written = Stage2Builder::build(&partition, &mut table, 0x40000000).unwrap();
    /// assert_eq!(written, STAGE2_SIZE);
    /// ```
    pub fn build(
        partition: &Partition,
        out: &mut [u8],
        root_pa: u64,
    ) -> Result<usize, Stage2Error> {
        if out.len() < STAGE2_SIZE {
            return Err(Stage2Error::BufferTooSmall);
        }
        if !partition.base.is_multiple_of(BLOCK_SIZE) {
            return Err(Stage2Error::UnalignedBase);
        }
        if partition.size == 0 || !partition.size.is_multiple_of(BLOCK_SIZE) {
            return Err(Stage2Error::UnalignedSize);
        }
        let end = partition
            .base
            .checked_add(partition.size)
            .ok_or(Stage2Error::IpaOverflow)?;
        if end > (1u64 << 32) {
            return Err(Stage2Error::IpaOverflow);
        }
        // This builder emits a single Level-1 entry and a single Level-2 table. A
        // partition that crosses a 1 GiB boundary would need a second Level-1 entry
        // and table; reject it instead of silently aliasing the second region onto
        // the first (the Level-2 index would wrap via `& 0x1FF`).
        if (end - 1) >> 30 != partition.base >> 30 {
            return Err(Stage2Error::CrossesOneGiB);
        }

        // Unmapped regions fault (all-zero entries). Zero both tables first.
        out[..STAGE2_SIZE].fill(0);

        // Level-1 table: with a 32-bit IPA the index is IPA[31:30] (the 1 GiB region
        // number).
        let l1_idx = (partition.base >> 30) as usize;
        let level2_pa = root_pa + LEVEL2_OFFSET as u64;
        // Table descriptor: points at the Level-2 table.
        let l1_desc = (level2_pa & 0x0000_FFFF_FFFF_F000) | 0b11;
        out[LEVEL1_OFFSET + l1_idx * 8..LEVEL1_OFFSET + l1_idx * 8 + 8]
            .copy_from_slice(&l1_desc.to_le_bytes());

        // Level-2 table: 2 MB block descriptors (identity mapping).
        let blocks = partition.size / BLOCK_SIZE;
        for i in 0..blocks {
            let ipa = partition.base + i * BLOCK_SIZE;
            let idx = ((ipa >> 21) & (TABLE_ENTRIES as u64 - 1)) as usize;
            let desc = Self::block_descriptor(ipa, partition);
            // Little-endian write, avoiding any alignment assumption on the output
            // buffer (aarch64 is little-endian).
            out[LEVEL2_OFFSET + idx * 8..LEVEL2_OFFSET + idx * 8 + 8]
                .copy_from_slice(&desc.to_le_bytes());
        }

        Ok(STAGE2_SIZE)
    }

    /// Reads the `idx`-th descriptor (little-endian) from the table bytes.
    #[cfg(test)]
    pub(crate) fn read_entry(out: &[u8], table_offset: usize, idx: usize) -> u64 {
        u64::from_le_bytes(
            out[table_offset + idx * 8..table_offset + idx * 8 + 8]
                .try_into()
                .unwrap(),
        )
    }

    /// Constructs a single 2 MB block descriptor (identity mapping).
    fn block_descriptor(ipa: u64, partition: &Partition) -> u64 {
        let mut desc = 0u64;
        // [1:0] = block
        desc |= 0b01;
        // [5:2] = MemAttr (4-bit Table D8-96 direct encoding; not a MAIR index)
        desc |= ((partition.memattr & 0xF) as u64) << 2;
        // [6] = S2AP[0], [7] = S2AP[1]
        desc |= (partition.access.s2ap_bits() & 0b01) << 6;
        desc |= (partition.access.s2ap_bits() & 0b10) << 6;
        // [9:8] = SH = Inner Shareable
        desc |= 0b11 << 8;
        // [10] = AF = 1
        desc |= 1 << 10;
        // [47:21] = output PA (identity mapping)
        desc |= ipa & 0x0000_FFFF_FFE0_0000;
        // [54] = XN (execute-never); [53] is RES0 without FEAT_XNX.
        if !partition.executable {
            desc |= 1 << 54;
        }
        desc
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::partition::Access;

    /// Arbitrary root-table physical address (used only to compute the Level-2
    /// table pointer).
    const ROOT_PA: u64 = 0x4008_0000;

    fn ram_partition() -> Partition {
        Partition {
            base: 0x50000000,
            size: 0x10000000, // 256 MiB
            access: Access::ReadWrite,
            executable: true,
            memattr: 0b1111, // Normal Outer/Inner Write-Back Cacheable
        }
    }

    #[test]
    fn builds_identity_mapping() {
        let mut buf = [0u8; STAGE2_SIZE];
        let n = Stage2Builder::build(&ram_partition(), &mut buf, ROOT_PA).unwrap();
        assert_eq!(n, STAGE2_SIZE);

        // Level-1 table: 0x50000000 >> 30 = 1, so entry 1 is a table descriptor
        // pointing at the Level-2 table.
        let l1 = Stage2Builder::read_entry(&buf, LEVEL1_OFFSET, 1);
        assert_eq!(l1 & 0b11, 0b11); // table descriptor
        assert_eq!(l1 & 0x0000_FFFF_FFFF_F000, ROOT_PA + LEVEL2_OFFSET as u64);
        // All other Level-1 entries must fault (0).
        for i in 0..TABLE_ENTRIES {
            if i != 1 {
                assert_eq!(Stage2Builder::read_entry(&buf, LEVEL1_OFFSET, i), 0);
            }
        }

        // Level-2 table: 256 MiB = 128 2 MB blocks, first index = (0x50000000 >> 21) & 0x1FF.
        let first_idx = ((0x50000000u64 >> 21) & 0x1FF) as usize;
        assert_eq!(first_idx, 0x80);

        for i in 0..128usize {
            let desc = Stage2Builder::read_entry(&buf, LEVEL2_OFFSET, first_idx + i);
            // block type
            assert_eq!(desc & 0b11, 0b01);
            // identity mapping: output PA == input IPA
            let out_pa = desc & 0x0000_FFFF_FFE0_0000;
            let ipa = 0x50000000u64 + (i as u64) * BLOCK_SIZE;
            assert_eq!(out_pa, ipa);
            // RW: S2AP = 11
            assert_eq!((desc >> 6) & 0b11, 0b11);
            // executable: XN = 0
            assert_eq!((desc >> 54) & 1, 0);
            // AF = 1
            assert_eq!((desc >> 10) & 1, 1);
            // MemAttr = 0b1111 (Normal Outer/Inner Write-Back Cacheable)
            assert_eq!((desc >> 2) & 0xF, 0b1111);
        }

        // The rest of the Level-2 table (unmapped) must fault (0).
        for i in 0..first_idx {
            assert_eq!(Stage2Builder::read_entry(&buf, LEVEL2_OFFSET, i), 0);
        }
        for i in (first_idx + 128)..TABLE_ENTRIES {
            assert_eq!(Stage2Builder::read_entry(&buf, LEVEL2_OFFSET, i), 0);
        }
    }

    #[test]
    fn vm1_maps_later_partition() {
        let p = Partition {
            base: 0x60000000,
            ..ram_partition()
        };
        let mut buf = [0u8; STAGE2_SIZE];
        Stage2Builder::build(&p, &mut buf, ROOT_PA).unwrap();

        // 0x60000000 is still within the 1 GiB region [0x40000000, 0x80000000),
        // so its Level-1 index is 1.
        let l1 = Stage2Builder::read_entry(&buf, LEVEL1_OFFSET, 1);
        assert_eq!(l1 & 0b11, 0b11);

        let first_idx = ((0x60000000u64 >> 21) & 0x1FF) as usize;
        assert_eq!(first_idx, 0x100);
        let desc = Stage2Builder::read_entry(&buf, LEVEL2_OFFSET, first_idx);
        assert_eq!(desc & 0x0000_FFFF_FFE0_0000, 0x60000000);
    }

    #[test]
    fn read_only_partition_sets_s2ap() {
        let p = Partition {
            access: Access::ReadOnly,
            ..ram_partition()
        };
        let mut buf = [0u8; STAGE2_SIZE];
        Stage2Builder::build(&p, &mut buf, ROOT_PA).unwrap();
        let desc = Stage2Builder::read_entry(&buf, LEVEL2_OFFSET, 0x80);
        assert_eq!((desc >> 6) & 0b11, 0b01); // S2AP = 01 = read-only
    }

    #[test]
    fn non_executable_partition_sets_xn() {
        let p = Partition {
            executable: false,
            ..ram_partition()
        };
        let mut buf = [0u8; STAGE2_SIZE];
        Stage2Builder::build(&p, &mut buf, ROOT_PA).unwrap();
        let desc = Stage2Builder::read_entry(&buf, LEVEL2_OFFSET, 0x80);
        assert_eq!((desc >> 54) & 1, 1); // XN = 1 at bit[54]
    }

    #[test]
    fn rejects_small_buffer() {
        let mut buf = [0u8; STAGE2_SIZE - 1];
        assert_eq!(
            Stage2Builder::build(&ram_partition(), &mut buf, ROOT_PA),
            Err(Stage2Error::BufferTooSmall)
        );
    }

    #[test]
    fn rejects_unaligned_base() {
        let p = Partition {
            base: 0x50001000,
            ..ram_partition()
        };
        let mut buf = [0u8; STAGE2_SIZE];
        assert_eq!(
            Stage2Builder::build(&p, &mut buf, ROOT_PA),
            Err(Stage2Error::UnalignedBase)
        );
    }

    #[test]
    fn rejects_ipa_overflow() {
        let p = Partition {
            base: 0xFFFFE00000,
            size: BLOCK_SIZE * 16,
            ..ram_partition()
        };
        let mut buf = [0u8; STAGE2_SIZE];
        assert_eq!(
            Stage2Builder::build(&p, &mut buf, ROOT_PA),
            Err(Stage2Error::IpaOverflow)
        );
    }

    #[test]
    fn rejects_crosses_1gib_boundary() {
        // Base sits in the 1 GiB region [0x40000000, 0x80000000), but the tail
        // extends past 0x80000000 into the next region.
        let p = Partition {
            base: 0x70000000,
            size: 0x20000000, // 512 MiB -> crosses 0x80000000
            ..ram_partition()
        };
        let mut buf = [0u8; STAGE2_SIZE];
        assert_eq!(
            Stage2Builder::build(&p, &mut buf, ROOT_PA),
            Err(Stage2Error::CrossesOneGiB)
        );
    }
}
