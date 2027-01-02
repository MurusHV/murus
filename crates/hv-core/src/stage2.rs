// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! Stage-2 page-table builder (pure function, host-testable).
//!
//! # Translation scheme (Phase 1)
//!
//! * 4 KiB granule, 32-bit IPA (`VTCR_EL2.T0SZ = 32`, `SL0 = 0b01`), start at
//!   Level 1 (4 entries covering 4 GiB).
//! * Large RAM ranges use 2 MiB Level-2 blocks; any range that is not 2 MiB
//!   aligned, or any 4 KiB device page, uses a Level-3 table of 4 KiB pages.
//! * Each region carries its own `MemAttr`, access permission and execute
//!   permission, so RAM (Normal WB, RW, executable), virtual PL011 pages
//!   (Device-nGnRnE, read-only, XN) and passthrough MMIO can coexist in one
//!   stage-2 table.
//! * The builder is an identity mapper unless `pa` differs from `ipa`; the
//!   loader currently maps sequentially.
//!
//! Descriptor encoding is the same as Phase 0: `MemAttr[5:2]` direct encoding
//! (`0b1111` Normal WB, `0b0000` Device-nGnRnE), `S2AP[7:6]`, `SH[9:8] = 0b11`,
//! `AF[10] = 1`, `XN[54]`, block PA `[47:21]`, page/table PA `[47:12]`.
//!
//! # Behavior
//!
//! [`Stage2Builder::build`] zeroes the output pool, allocates tables
//! sequentially (root table first), rejects overlapping regions, and returns
//! the number of pool bytes used. Unmapped IPAs fault.

use crate::partition::Access;

/// Size of one translation table (512 entries x 8 bytes).
pub const TABLE_SIZE: usize = 4096;
/// Number of entries in one table.
pub const TABLE_ENTRIES: usize = 512;
/// Number of 4 KiB tables available in one VM's static pool.
pub const STAGE2_MAX_TABLES: usize = 16;
/// Size of the per-VM stage-2 pool in bytes.
pub const STAGE2_SIZE: usize = TABLE_SIZE * STAGE2_MAX_TABLES;
/// Maximum number of regions accepted by one build.
pub const MAX_REGIONS: usize = 48;
/// 2 MiB block size.
const BLOCK_SIZE: u64 = 2 * 1024 * 1024;
/// 4 KiB page size.
const PAGE_SIZE: u64 = 4096;

/// Stage-2 build error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage2Error {
    /// Output pool has fewer than [`STAGE2_SIZE`] bytes.
    BufferTooSmall,
    /// One region has a misaligned or zero base/size.
    Unaligned,
    /// A region extends past the 32-bit IPA space.
    IpaOverflow,
    /// A region's output address extends past the 48-bit PA space.
    PaOverflow,
    /// More than [`MAX_REGIONS`] regions were supplied.
    TooManyRegions,
    /// The static table pool ran out (more than [`STAGE2_MAX_TABLES`]).
    TooManyTables,
    /// Two regions overlap in IPA, or a descriptor conflicts with an existing
    /// mapping.
    Overlap,
    /// `memattr` is not one of the two supported direct encodings.
    InvalidAttr,
}

/// One stage-2 mapping request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stage2Region {
    /// Input IPA base (4 KiB aligned).
    pub ipa: u64,
    /// Output PA base (4 KiB aligned).
    pub pa: u64,
    /// Size in bytes (non-zero, 4 KiB multiple).
    pub size: u64,
    /// Stage-2 `MemAttr[3:0]` direct encoding (`0b1111` Normal WB,
    /// `0b0000` Device-nGnRnE).
    pub memattr: u8,
    /// Access permission.
    pub access: Access,
    /// Whether execution is permitted.
    pub executable: bool,
}

impl Stage2Region {
    /// Builds a region descriptor.
    ///
    /// # Examples
    ///
    /// No runnable example: the struct is a plain data carrier constructed by
    /// the boot loader and stage-2 unit tests.
    pub const fn new(
        ipa: u64,
        pa: u64,
        size: u64,
        memattr: u8,
        access: Access,
        executable: bool,
    ) -> Self {
        Self {
            ipa,
            pa,
            size,
            memattr,
            access,
            executable,
        }
    }
}

/// Stage-2 page-table builder.
pub struct Stage2Builder;

impl Stage2Builder {
    /// Builds stage-2 tables for a list of regions into `out`.
    ///
    /// # Behavior
    ///
    /// * Zeroes `out[..STAGE2_SIZE]` and places the root (Level-1) table at
    ///   offset 0.
    /// * Allocates Level-2 tables (one per touched 1 GiB region) and Level-3
    ///   tables (one per touched 2 MiB slot needing 4 KiB pages) from the same
    ///   pool.
    /// * Maps 2 MiB-aligned chunks as blocks and the rest as 4 KiB pages.
    /// * Rejects overlapping regions before emitting any descriptor.
    ///
    /// # Arguments
    ///
    /// * `regions` — mapping list; order only affects table allocation.
    /// * `out` — pool of at least [`STAGE2_SIZE`] bytes, 4 KiB aligned in memory.
    /// * `root_pa` — physical address of `out[0]` (written into descriptors).
    ///
    /// # Returns
    ///
    /// Number of pool bytes used (a multiple of [`TABLE_SIZE`]), or an error.
    ///
    /// # Errors
    ///
    /// Returns the first [`Stage2Error`] encountered.
    ///
    /// # Panics
    ///
    /// Does not panic; all invalid input is reported through `Err`.
    ///
    /// # Examples
    ///
    /// No runnable example: building tables needs a 4 KiB-aligned pool and a
    /// known root physical address; covered by the host unit tests in this
    /// module and by the QEMU boot test.
    pub fn build(
        regions: &[Stage2Region],
        out: &mut [u8],
        root_pa: u64,
    ) -> Result<usize, Stage2Error> {
        if out.len() < STAGE2_SIZE {
            return Err(Stage2Error::BufferTooSmall);
        }
        if regions.len() > MAX_REGIONS {
            return Err(Stage2Error::TooManyRegions);
        }
        let mut used: usize = TABLE_SIZE; // root table at offset 0
        out[..STAGE2_SIZE].fill(0);

        for (i, r) in regions.iter().enumerate() {
            if r.memattr != 0b1111 && r.memattr != 0b0000 {
                return Err(Stage2Error::InvalidAttr);
            }
            if r.ipa % PAGE_SIZE != 0
                || r.pa % PAGE_SIZE != 0
                || r.size == 0
                || r.size % PAGE_SIZE != 0
            {
                return Err(Stage2Error::Unaligned);
            }
            if r.ipa.checked_add(r.size).is_none_or(|e| e > (1u64 << 32)) {
                return Err(Stage2Error::IpaOverflow);
            }
            if r.pa.checked_add(r.size).is_none_or(|e| e > (1u64 << 48)) {
                return Err(Stage2Error::PaOverflow);
            }
            for other in &regions[..i] {
                if overlaps(r.ipa, r.size, other.ipa, other.size) {
                    return Err(Stage2Error::Overlap);
                }
            }
        }
        // Second pass: emit descriptors (all validation done).
        for r in regions {
            let mut offset: u64 = 0;
            while offset < r.size {
                let ipa = r.ipa + offset;
                let pa = r.pa + offset;
                let remaining = r.size - offset;
                let block_ok = ipa.is_multiple_of(BLOCK_SIZE)
                    && pa.is_multiple_of(BLOCK_SIZE)
                    && remaining >= BLOCK_SIZE;
                if block_ok {
                    let l2 = ensure_l2(out, root_pa, &mut used, ipa)?;
                    let idx = ((ipa >> 21) & 0x1FF) as usize;
                    if read_entry(out, l2, idx) != 0 {
                        return Err(Stage2Error::Overlap);
                    }
                    write_entry(out, l2, idx, block_descriptor(ipa, pa, r));
                    offset += BLOCK_SIZE;
                } else {
                    let l2 = ensure_l2(out, root_pa, &mut used, ipa)?;
                    let l2_idx = ((ipa >> 21) & 0x1FF) as usize;
                    let l3 = ensure_l3(out, root_pa, &mut used, l2, l2_idx)?;
                    let l3_idx = ((ipa >> 12) & 0x1FF) as usize;
                    if read_entry(out, l3, l3_idx) != 0 {
                        return Err(Stage2Error::Overlap);
                    }
                    write_entry(out, l3, l3_idx, page_descriptor(ipa, pa, r));
                    offset += PAGE_SIZE;
                }
            }
        }
        Ok(used)
    }
}

/// Checks whether `[a, a+sa)` overlaps `[b, b+sb)`.
const fn overlaps(a: u64, sa: u64, b: u64, sb: u64) -> bool {
    a < b + sb && b < a + sa
}

/// Reads an entry from the table at pool offset `table_off`.
fn read_entry(out: &[u8], table_off: usize, idx: usize) -> u64 {
    let off = table_off + idx * 8;
    u64::from_le_bytes(out[off..off + 8].try_into().unwrap())
}

/// Writes an entry into the table at pool offset `table_off`.
fn write_entry(out: &mut [u8], table_off: usize, idx: usize, value: u64) {
    let off = table_off + idx * 8;
    out[off..off + 8].copy_from_slice(&value.to_le_bytes());
}

/// Allocates a new 4 KiB table from the pool and returns its pool offset.
fn alloc_table(out: &mut [u8], used: &mut usize) -> Result<usize, Stage2Error> {
    if *used + TABLE_SIZE > STAGE2_SIZE {
        return Err(Stage2Error::TooManyTables);
    }
    let off = *used;
    *used += TABLE_SIZE;
    out[off..off + TABLE_SIZE].fill(0);
    Ok(off)
}

/// Returns the pool offset of the Level-2 table for `ipa`, allocating it if
/// the Level-1 entry is empty.
fn ensure_l2(
    out: &mut [u8],
    root_pa: u64,
    used: &mut usize,
    ipa: u64,
) -> Result<usize, Stage2Error> {
    let l1_idx = ((ipa >> 30) & 0x3) as usize;
    let desc = read_entry(out, 0, l1_idx);
    if desc == 0 {
        let off = alloc_table(out, used)?;
        let pa = root_pa + off as u64;
        write_entry(out, 0, l1_idx, (pa & 0x0000_FFFF_FFFF_F000) | 0b11);
        Ok(off)
    } else if desc & 0b11 == 0b11 {
        let pa = desc & 0x0000_FFFF_FFFF_F000;
        Ok((pa - root_pa) as usize)
    } else {
        Err(Stage2Error::Overlap)
    }
}

/// Returns the pool offset of the Level-3 table for the Level-2 entry `l2_idx`,
/// allocating it if that entry is empty.
fn ensure_l3(
    out: &mut [u8],
    root_pa: u64,
    used: &mut usize,
    l2_off: usize,
    l2_idx: usize,
) -> Result<usize, Stage2Error> {
    let desc = read_entry(out, l2_off, l2_idx);
    if desc == 0 {
        let off = alloc_table(out, used)?;
        let pa = root_pa + off as u64;
        write_entry(out, l2_off, l2_idx, (pa & 0x0000_FFFF_FFFF_F000) | 0b11);
        Ok(off)
    } else if desc & 0b11 == 0b11 {
        let pa = desc & 0x0000_FFFF_FFFF_F000;
        Ok((pa - root_pa) as usize)
    } else {
        Err(Stage2Error::Overlap)
    }
}

/// Common descriptor attribute bits (MemAttr, S2AP, SH, AF, XN).
fn attr_bits(r: &Stage2Region) -> u64 {
    let mut desc = 0u64;
    desc |= ((r.memattr & 0xF) as u64) << 2;
    let s2ap = r.access.s2ap_bits();
    desc |= (s2ap & 0b01) << 6;
    desc |= (s2ap & 0b10) << 6;
    desc |= 0b11 << 8;
    desc |= 1 << 10;
    if !r.executable {
        desc |= 1 << 54;
    }
    desc
}

/// Level-2 2 MiB block descriptor.
fn block_descriptor(ipa: u64, pa: u64, r: &Stage2Region) -> u64 {
    let _ = ipa;
    (pa & 0x0000_FFFF_FFE0_0000) | attr_bits(r) | 0b01
}

/// Level-3 4 KiB page descriptor.
fn page_descriptor(ipa: u64, pa: u64, r: &Stage2Region) -> u64 {
    let _ = ipa;
    (pa & 0x0000_FFFF_FFFF_F000) | attr_bits(r) | 0b11
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT_PA: u64 = 0x4008_0000;

    fn ram(base: u64, size: u64) -> Stage2Region {
        Stage2Region::new(base, base, size, 0b1111, Access::ReadWrite, true)
    }

    fn uart(base: u64) -> Stage2Region {
        Stage2Region::new(base, base, PAGE_SIZE, 0b0000, Access::ReadOnly, false)
    }

    /// Walks to the entry mapping `ipa`, returning the descriptor.
    fn lookup(buf: &[u8], root_pa: u64, ipa: u64) -> u64 {
        let l1 = read_entry(buf, 0, ((ipa >> 30) & 3) as usize);
        if l1 == 0 {
            return 0;
        }
        assert_eq!(l1 & 0b11, 0b11);
        let l2_off = ((l1 & 0x0000_FFFF_FFFF_F000) - root_pa) as usize;
        let l2 = read_entry(buf, l2_off, ((ipa >> 21) & 0x1FF) as usize);
        if l2 == 0 {
            return 0;
        }
        if l2 & 0b11 == 0b01 {
            return l2;
        }
        assert_eq!(l2 & 0b11, 0b11);
        let l3_off = ((l2 & 0x0000_FFFF_FFFF_F000) - root_pa) as usize;
        read_entry(buf, l3_off, ((ipa >> 12) & 0x1FF) as usize)
    }

    #[test]
    fn maps_ram_with_blocks_and_device_with_pages() {
        let regions = [ram(0x5000_0000, 0x1000_0000), uart(0x0A00_0000)];
        let mut buf = [0u8; STAGE2_SIZE];
        let used = Stage2Builder::build(&regions, &mut buf, ROOT_PA).unwrap();
        assert!(used.is_multiple_of(TABLE_SIZE));

        let d = lookup(&buf, ROOT_PA, 0x5000_0000);
        assert_eq!(d & 0b11, 0b01);
        assert_eq!((d >> 2) & 0xF, 0b1111);
        assert_eq!((d >> 6) & 0b11, 0b11);
        assert_eq!((d >> 54) & 1, 0);
        assert_eq!((d >> 10) & 1, 1);

        let u = lookup(&buf, ROOT_PA, 0x0A00_0000);
        assert_eq!(u & 0b11, 0b11);
        assert_eq!((u >> 2) & 0xF, 0b0000);
        assert_eq!((u >> 6) & 0b11, 0b01); // read-only
        assert_eq!((u >> 54) & 1, 1); // XN
        assert_eq!(u & 0x0000_FFFF_FFFF_F000, 0x0A00_0000);

        // Unmapped IPA faults.
        assert_eq!(lookup(&buf, ROOT_PA, 0x6000_0000), 0);
    }

    #[test]
    fn supports_partition_crossing_one_gib() {
        let regions = [ram(0x7000_0000, 0x4000_0000)]; // 1 GiB spanning 0x8000_0000
        let mut buf = [0u8; STAGE2_SIZE];
        Stage2Builder::build(&regions, &mut buf, ROOT_PA).unwrap();
        assert_eq!((lookup(&buf, ROOT_PA, 0x7000_0000) >> 2) & 0xF, 0b1111);
        assert_eq!((lookup(&buf, ROOT_PA, 0xAFFF_F000) >> 2) & 0xF, 0b1111);
        assert_eq!(lookup(&buf, ROOT_PA, 0xB000_0000), 0);
    }

    #[test]
    fn maps_small_unaligned_size_as_pages() {
        let regions = [ram(0x5000_0000, 0x3000)];
        let mut buf = [0u8; STAGE2_SIZE];
        Stage2Builder::build(&regions, &mut buf, ROOT_PA).unwrap();
        let d = lookup(&buf, ROOT_PA, 0x5000_0000);
        assert_eq!(d & 0b11, 0b11);
        assert_eq!(
            lookup(&buf, ROOT_PA, 0x5000_2000) & 0x0000_FFFF_FFFF_F000,
            0x5000_2000
        );
        assert_eq!(lookup(&buf, ROOT_PA, 0x5000_3000), 0);
    }

    #[test]
    fn rejects_overlap_small_buffer_and_bad_attr() {
        let regions = [ram(0x5000_0000, 0x200000), ram(0x5000_1000, 0x1000)];
        let mut buf = [0u8; STAGE2_SIZE];
        assert_eq!(
            Stage2Builder::build(&regions, &mut buf, ROOT_PA),
            Err(Stage2Error::Overlap)
        );
        let regions = [ram(0x5000_0000, 0x200000)];
        let mut small = [0u8; STAGE2_SIZE - 1];
        assert_eq!(
            Stage2Builder::build(&regions, &mut small, ROOT_PA),
            Err(Stage2Error::BufferTooSmall)
        );
        let regions = [Stage2Region::new(
            0x5000_0000,
            0x5000_0000,
            PAGE_SIZE,
            0b0011,
            Access::ReadWrite,
            true,
        )];
        let mut buf = [0u8; STAGE2_SIZE];
        assert_eq!(
            Stage2Builder::build(&regions, &mut buf, ROOT_PA),
            Err(Stage2Error::InvalidAttr)
        );
    }

    #[test]
    fn rejects_ipa_overflow_and_misalignment() {
        let regions = [ram(0xFFFF_F000, 0x2000)];
        let mut buf = [0u8; STAGE2_SIZE];
        assert_eq!(
            Stage2Builder::build(&regions, &mut buf, ROOT_PA),
            Err(Stage2Error::IpaOverflow)
        );
        let regions = [Stage2Region::new(
            0x5000_0100,
            0x5000_0000,
            PAGE_SIZE,
            0b1111,
            Access::ReadWrite,
            true,
        )];
        assert_eq!(
            Stage2Builder::build(&regions, &mut buf, ROOT_PA),
            Err(Stage2Error::Unaligned)
        );
    }
}
