// SPDX-FileCopyrightText: 2026 Murus contributors
// SPDX-License-Identifier: Apache-2.0
//! SMMUv3 register map and static stream table helpers (M4, program-then-lock).
//!
//! This module is deliberately **pure**: it contains the register offsets,
//! stream table encodings and FNV-1a 64 comparison shared by the host
//! validator and the EL2 audit. The actual MMIO reads live in [`crate::boot`]
//! so that the host build can test every pure primitive without a device.
//!
//! # Static stream table format
//!
//! Phase 1 uses a linear stream table (`STRTAB_BASE_CFG.FMT = 0`) with
//! `LOG2SIZE = 6` (64 entries of 64 bytes, 4 KiB, 4 KiB aligned). Every entry
//! is either:
//!
//! * **abort** — word 0 = [`crate::config::SMMU_STE_ABORT_WORD0`] (VALID=1,
//!   CONFIG=0b000); an unknown stream ID must fault rather than bypass;
//! * **bypass** — word 0 = [`crate::config::SMMU_STE_BYPASS_WORD0`] (VALID=1,
//!   CONFIG=0b100); used only by explicitly configured bypass devices;
//! * **stage-2 translation** — word 0 = [`crate::config::SMMU_STE_STAGE2_WORD0`]
//!   (VALID=1, CONFIG=0b110); word 2 carries S2VTCR/S2AA64/S2PTW/S2R/S2VMID and
//!   word 3 points at the fixed locked stage-2 root
//!   [`crate::config::SMMU_STE_STAGE2_S2TTB`].
//!
//! Words 4..7 stay zero. The configured devices are either bypass (no
//! translation) or stage-2 translated; all other streams abort.

use crate::config::{
    PcieDevice, SMMU_MAX_STREAMS, SMMU_STE_ABORT_WORD0, SMMU_STE_BYPASS_WORD0, SMMU_STE_SIZE,
    SMMU_STE_STAGE2_S2TTB, SMMU_STE_STAGE2_VTCR, SMMU_STE_STAGE2_WORD0, SMMU_STREAM_TABLE_LOG2SIZE,
    SMMU_STREAM_TABLE_SIZE,
};

/// SMMUv3 `IDR0` register offset (read-only identification).
pub const REG_IDR0: u64 = 0x000;
/// SMMUv3 `IIDR` register offset.
pub const REG_IIDR: u64 = 0x018;
/// SMMUv3 `AIDR` register offset.
pub const REG_AIDR: u64 = 0x01c;
/// SMMUv3 `CR0` register offset.
pub const REG_CR0: u64 = 0x020;
/// SMMUv3 `CR0ACK` register offset.
pub const REG_CR0ACK: u64 = 0x024;
/// SMMUv3 `CR1` register offset.
pub const REG_CR1: u64 = 0x028;
/// SMMUv3 `CR2` register offset.
pub const REG_CR2: u64 = 0x02c;
/// SMMUv3 `STATUSR` register offset.
pub const REG_STATUSR: u64 = 0x030;
/// SMMUv3 `GBPA` register offset.
pub const REG_GBPA: u64 = 0x044;
/// SMMUv3 `IRQ_CTRL` register offset.
pub const REG_IRQ_CTRL: u64 = 0x050;
/// SMMUv3 `GERROR` register offset.
pub const REG_GERROR: u64 = 0x060;
/// SMMUv3 `GERRORN` register offset.
pub const REG_GERRORN: u64 = 0x064;
/// SMMUv3 `STRTAB_BASE` (low 32 bits) register offset.
pub const REG_STRTAB_BASE: u64 = 0x080;
/// SMMUv3 `STRTAB_BASE` (high 32 bits) register offset.
pub const REG_STRTAB_BASE_HI: u64 = 0x084;
/// SMMUv3 `STRTAB_BASE_CFG` register offset.
pub const REG_STRTAB_BASE_CFG: u64 = 0x088;
/// SMMUv3 `CMDQ_BASE` (low) register offset.
pub const REG_CMDQ_BASE: u64 = 0x090;
/// SMMUv3 `CMDQ_PROD` register offset.
pub const REG_CMDQ_PROD: u64 = 0x098;
/// SMMUv3 `CMDQ_CONS` register offset.
pub const REG_CMDQ_CONS: u64 = 0x09c;
/// SMMUv3 `EVENTQ_BASE` (low) register offset.
pub const REG_EVENTQ_BASE: u64 = 0x0a0;
/// SMMUv3 `EVENTQ_PROD` register offset.
pub const REG_EVENTQ_PROD: u64 = 0x0a8;
/// SMMUv3 `EVENTQ_CONS` register offset.
pub const REG_EVENTQ_CONS: u64 = 0x0ac;

/// `CR0.SMMUEN` — enable translation.
pub const CR0_SMMUEN: u32 = 1 << 0;
/// `CR0` value programmed by the shim: translation enabled only.
///
/// No command queue, event queue, PRI queue or ATS is enabled: the shim uses
/// the linear stream table only, so a single write to `CR0` with `SMMUEN` is
/// the complete program-then-lock configuration knob (there is no command
/// stream that could mutate the table later).
pub const SHIM_CR0: u32 = CR0_SMMUEN;
/// `STRTAB_BASE_CFG.FMT` linear stream table encoding (bits 1..2).
pub const STRTAB_CFG_FMT_LINEAR: u32 = 0 << 1;
/// `STRTAB_BASE_CFG` value for a 64-entry linear table.
pub const SHIM_STRTAB_BASE_CFG: u32 = STRTAB_CFG_FMT_LINEAR | (SMMU_STREAM_TABLE_LOG2SIZE as u32);

/// Magic written by EL2 at the start of the EL1 shim descriptor page.
pub const SHIM_MAGIC: u64 = 0x4D55_5255_5348_494D;
/// Stream ID the shim corrupts in the SA-003-1 audit-failure test. It is the
/// last entry of the table and is never a configured host PCIe device RID.
pub const UNAUTHORIZED_SID: usize = SMMU_MAX_STREAMS - 1;

/// QEMU `virt` SMMUv3 reset value of `GBPA` (offset 0x044) with the shim's
/// queue configuration. QEMU boots GBPA at 0x1000 and ignores/retains that
/// implementation-defined bit pattern; the shim does not rely on GBPA for
/// isolation (the stream table and CR0 are the authority). The audit
/// therefore expects the reset value, recorded here as part of the build-time
/// expected state.
pub const QEMU_GBPA_RESET: u32 = 0x1000;

/// Number of SMMUv3 registers in the audit coverage matrix.
///
/// This is the complete set of 32-bit registers the Phase 1 audit reads back
/// and compares against the build-time expectation:
///
/// `IDR0`, `IIDR`, `AIDR`, `CR0`, `CR0ACK`, `CR1`, `CR2`, `STATUSR`, `GBPA`,
/// `IRQ_CTRL`, `GERROR`, `GERRORN`, `STRTAB_BASE` (low + high),
/// `STRTAB_BASE_CFG`, `CMDQ_BASE`, `CMDQ_PROD`, `CMDQ_CONS`, `EVENTQ_BASE`,
/// `EVENTQ_PROD`, `EVENTQ_CONS`.
///
/// Secure/EL3 registers and implementation-defined alias windows are N/A in
/// QEMU (no EL3/secure firmware); the Phase 1 enumeration records them as
/// checked-and-absent and Phase 2 must redo the enumeration on the board.
pub const AUDIT_REGISTER_COUNT: usize = 21;

/// Audit register offsets in the order used by the EL2 audit and the
/// build-time expected-state hash.
///
/// The first [`ID_REGISTER_COUNT`] entries are read-only identification
/// registers: the EL2 audit snapshots them before the shim runs and requires
/// them to stay unchanged, while the build-time hash covers every programmable
/// register from [`ID_REGISTER_COUNT`] onward.
pub const AUDIT_REGISTER_OFFSETS: [u64; AUDIT_REGISTER_COUNT] = [
    REG_IDR0,
    REG_IIDR,
    REG_AIDR,
    REG_CR0,
    REG_CR0ACK,
    REG_CR1,
    REG_CR2,
    REG_STATUSR,
    REG_GBPA,
    REG_IRQ_CTRL,
    REG_GERROR,
    REG_GERRORN,
    REG_STRTAB_BASE,
    REG_STRTAB_BASE_HI,
    REG_STRTAB_BASE_CFG,
    REG_CMDQ_BASE,
    REG_CMDQ_PROD,
    REG_CMDQ_CONS,
    REG_EVENTQ_BASE,
    REG_EVENTQ_PROD,
    REG_EVENTQ_CONS,
];

/// Number of read-only identification registers at the head of
/// [`AUDIT_REGISTER_OFFSETS`].
pub const ID_REGISTER_COUNT: usize = 3;

/// Returns the build-time expected value of every audited register for the
/// given stream-table placement.
///
/// The three read-only identification registers are left as zero because they
/// are implementation-defined; the EL2 audit compares them against the
/// pre-shim snapshot instead of this table.
/// Fills `out` with the expected audited register values.
///
/// # Safety
/// `out` must point to an writable array of `AUDIT_REGISTER_COUNT` `u32`s.
pub unsafe fn expected_registers_into(out: *mut u32, stream_table_base: u64, log2size: u8) {
    let mut i = 0usize;
    while i < AUDIT_REGISTER_COUNT {
        unsafe { core::ptr::write_volatile(out.add(i), 0) };
        i += 1;
    }
    unsafe {
        core::ptr::write_volatile(out.add(3), SHIM_CR0);
        core::ptr::write_volatile(out.add(4), SHIM_CR0);
        core::ptr::write_volatile(out.add(8), QEMU_GBPA_RESET);
        core::ptr::write_volatile(out.add(12), (stream_table_base & 0xFFFF_FFFF) as u32);
        core::ptr::write_volatile(out.add(13), (stream_table_base >> 32) as u32);
        core::ptr::write_volatile(out.add(14), STRTAB_CFG_FMT_LINEAR | (log2size as u32));
    }
}

/// Returns the build-time expected value of every audited register for the
/// given stream-table placement.
///
/// The three read-only identification registers are left as zero because they
/// are implementation-defined; the EL2 audit compares them against the
/// pre-shim snapshot instead of this table.
pub fn expected_registers(stream_table_base: u64, log2size: u8) -> [u32; AUDIT_REGISTER_COUNT] {
    let mut refresh = core::mem::MaybeUninit::<[u32; AUDIT_REGISTER_COUNT]>::uninit();
    // SAFETY: `refresh` has room for the full audited register array, and the
    // helper initializes every element before `assume_init`.
    unsafe {
        expected_registers_into(
            refresh.as_mut_ptr() as *mut u32,
            stream_table_base,
            log2size,
        );
        refresh.assume_init()
    }
}

/// Returns the build-time expected state hash over the stream table and every
/// programmable audited register.
///
/// The hash starts as FNV-1a over the stream table bytes, then folds each
/// register from [`ID_REGISTER_COUNT`] onward in little-endian order. Read-only
/// identity registers are excluded (they are checked against the EL2 snapshot).
pub fn state_hash(stream_table: &[u8], registers: &[u32; AUDIT_REGISTER_COUNT]) -> u64 {
    let mut hash = fnv1a64(stream_table);
    for &reg in &registers[ID_REGISTER_COUNT..] {
        for &byte in &reg.to_le_bytes() {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

/// FNV-1a 64-bit hash.
///
/// # Examples
///
/// ```
/// use murus_hv_core::smmu::fnv1a64;
/// assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
/// assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
/// ```
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Returns the expected first four words of the stream table entry for `sid`.
///
/// A listed bypass device yields [`SMMU_STE_BYPASS_WORD0`]; a listed
/// non-bypass device yields a stage-2 STE pointing at the locked service-VM
/// stage-2 root ([`SMMU_STE_STAGE2_S2TTB`]). Every unlisted stream ID aborts.
/// `s2_vmid` is the 16-bit VMID placed in the S2 STE (normally the owner
/// VM's AArch64 VMID, index + 1).
pub fn expected_entry(devices: &[PcieDevice], sid: usize, s2_vmid: u16) -> [u64; 4] {
    for dev in devices {
        if dev.rid as usize == sid {
            if dev.bypass {
                return [SMMU_STE_BYPASS_WORD0, 0, 0, 0];
            }
            let word2 = ((SMMU_STE_STAGE2_VTCR & 0x7_FFFF) << 32)
                | (1 << 51)  // S2AA64
                | (1 << 54)  // S2PTW
                | (1 << 58)  // S2R
                | (u64::from(s2_vmid) & 0xFFFF);
            return [SMMU_STE_STAGE2_WORD0, 0, word2, SMMU_STE_STAGE2_S2TTB];
        }
    }
    [SMMU_STE_ABORT_WORD0, 0, 0, 0]
}

/// Returns the expected stream table entry word 0 for `sid`.
///
/// # Examples
///
/// ```
/// use murus_hv_core::config::PcieDevice;
/// use murus_hv_core::smmu::expected_word0;
/// use murus_hv_core::config::{SMMU_STE_ABORT_WORD0, SMMU_STE_BYPASS_WORD0};
/// let devices = [PcieDevice { name: "blk", rid: 0x8, bypass: true }];
/// assert_eq!(expected_word0(&devices, 0x8, 3), SMMU_STE_BYPASS_WORD0);
/// assert_eq!(expected_word0(&devices, 0x9, 3), SMMU_STE_ABORT_WORD0);
/// ```
pub fn expected_word0(devices: &[PcieDevice], sid: usize, s2_vmid: u16) -> u64 {
    expected_entry(devices, sid, s2_vmid)[0]
}

/// Checks that `table` is exactly the stream table described by the config.
///
/// Validates the table length, `LOG2SIZE`, the build-time hash, and every one
/// of the [`SMMU_MAX_STREAMS`] entries (all 8 words of each 64-byte entry). A
/// mismatch returns `Err`; the caller maps it to a configuration error.
pub fn validate_stream_table(
    table: &[u8],
    log2size: u8,
    hash: u64,
    devices: &[PcieDevice],
    s2_vmid: u16,
) -> Result<(), &'static str> {
    if table.len() != SMMU_STREAM_TABLE_SIZE {
        return Err("stream table length");
    }
    if log2size != SMMU_STREAM_TABLE_LOG2SIZE {
        return Err("stream table log2size");
    }
    if hash != fnv1a64(table) {
        return Err("stream table hash");
    }
    // Device RIDs must be unique and inside the table.
    for (i, dev) in devices.iter().enumerate() {
        if dev.rid as usize >= SMMU_MAX_STREAMS {
            return Err("device RID out of range");
        }
        if dev.name.is_empty() {
            return Err("device name empty");
        }
        for other in &devices[..i] {
            if other.rid == dev.rid {
                return Err("duplicate device RID");
            }
        }
    }
    for sid in 0..SMMU_MAX_STREAMS {
        let base = sid * SMMU_STE_SIZE;
        let expected = expected_entry(devices, sid, s2_vmid);
        for (word, value) in expected.iter().enumerate() {
            let start = base + word * 8;
            let actual = u64::from_le_bytes([
                table[start],
                table[start + 1],
                table[start + 2],
                table[start + 3],
                table[start + 4],
                table[start + 5],
                table[start + 6],
                table[start + 7],
            ]);
            if actual != *value {
                return Err("stream table entry mismatch");
            }
        }
        for &byte in &table[base + 32..base + SMMU_STE_SIZE] {
            if byte != 0 {
                return Err("stream table entry word mismatch");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{SMMU_STE_ABORT_WORD0, SMMU_STE_BYPASS_WORD0};

    fn table_with(devices: &[PcieDevice]) -> Vec<u8> {
        let mut table = vec![0u8; SMMU_STREAM_TABLE_SIZE];
        for sid in 0..SMMU_MAX_STREAMS {
            let entry = expected_entry(devices, sid, 3);
            for (word, value) in entry.iter().enumerate() {
                let start = sid * SMMU_STE_SIZE + word * 8;
                table[start..start + 8].copy_from_slice(&value.to_le_bytes());
            }
        }
        table
    }

    #[test]
    fn hash_matches_known_fnv1a_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn stream_table_keeps_devices_bypass_and_others_abort() {
        let devices = [
            PcieDevice {
                name: "blk",
                rid: 0x8,
                bypass: true,
            },
            PcieDevice {
                name: "net",
                rid: 0x10,
                bypass: true,
            },
            PcieDevice {
                name: "serial",
                rid: 0x18,
                bypass: true,
            },
        ];
        let table = table_with(&devices);
        assert!(validate_stream_table(
            &table,
            SMMU_STREAM_TABLE_LOG2SIZE,
            fnv1a64(&table),
            &devices,
            3
        )
        .is_ok());
        assert_eq!(expected_word0(&devices, 0x8, 3), SMMU_STE_BYPASS_WORD0);
        assert_eq!(expected_word0(&devices, 0x9, 3), SMMU_STE_ABORT_WORD0);
        assert_eq!(expected_word0(&devices, 0x10, 3), SMMU_STE_BYPASS_WORD0);
        assert_eq!(expected_word0(&devices, 0x18, 3), SMMU_STE_BYPASS_WORD0);
    }

    #[test]
    fn stream_table_audit_rejects_extra_bypass_and_hash_changes() {
        let devices = [PcieDevice {
            name: "blk",
            rid: 0x8,
            bypass: true,
        }];
        let mut table = table_with(&devices);
        let hash = fnv1a64(&table);
        assert!(validate_stream_table(&table, 6, hash, &devices, 3).is_ok());

        // Corrupt an entry that must abort (SA-003-1 style unauthorized STE):
        // the cached hash catches it.
        let off = 0x20 * SMMU_STE_SIZE;
        table[off..off + 8].copy_from_slice(&SMMU_STE_BYPASS_WORD0.to_le_bytes());
        assert!(validate_stream_table(&table, 6, hash, &devices, 3).is_err());
        // Even with a matching hash, the semantic entry check rejects it.
        let new_hash = fnv1a64(&table);
        assert!(validate_stream_table(&table, 6, new_hash, &devices, 3).is_err());
    }

    #[test]
    fn stream_table_audit_rejects_device_outside_table() {
        let devices = [PcieDevice {
            name: "blk",
            rid: 0x40,
            bypass: true,
        }];
        let table = table_with(&devices);
        assert!(validate_stream_table(&table, 6, fnv1a64(&table), &devices, 3).is_err());
    }

    #[test]
    fn stage2_entry_points_to_locked_root() {
        use crate::config::{
            SMMU_STE_ABORT_WORD0, SMMU_STE_STAGE2_S2TTB, SMMU_STE_STAGE2_VTCR,
            SMMU_STE_STAGE2_WORD0,
        };
        let devices = [PcieDevice {
            name: "blk",
            rid: 0x8,
            bypass: false,
        }];
        let entry = expected_entry(&devices, 0x8, 3);
        assert_eq!(entry[0], SMMU_STE_STAGE2_WORD0);
        assert_eq!(entry[1], 0);
        assert_eq!(
            entry[2],
            ((SMMU_STE_STAGE2_VTCR & 0x7_FFFF) << 32) | (1 << 51) | (1 << 54) | (1 << 58) | 3
        );
        assert_eq!(entry[3], SMMU_STE_STAGE2_S2TTB);
        assert_eq!(expected_entry(&devices, 0x9, 3)[0], SMMU_STE_ABORT_WORD0);
        let table = table_with(&devices);
        assert!(validate_stream_table(
            &table,
            SMMU_STREAM_TABLE_LOG2SIZE,
            fnv1a64(&table),
            &devices,
            3
        )
        .is_ok());
    }
}
