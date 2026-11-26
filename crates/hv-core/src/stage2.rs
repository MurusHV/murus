//! Stage-2 页表构建器（纯函数，主机侧可测）。
//!
//! # 翻译方案（Phase 0）
//!
//! * 翻译颗粒：4KB（VTCR_EL2.TG0 = 0b00）。
//! * 输入地址（IPA）大小：32 位（VTCR_EL2.T0SZ = 32，覆盖 4GB）。
//! * 起始级别：Level 1（VTCR_EL2.SL0 = 0b01），即 2 级 walk（Level 1 表 → Level 2 块）。
//! * 页尺寸：使用 **2MB block** 映射（Level-2 block）。256MB 分区只需 128 个 block
//!   描述符，占用一张 4KB Level-2 表；Level-1 表仅用 1 项指向它。4KB 页（Level-3）
//!   留待 Phase 1 对 MMIO/细粒度映射的需求再实现。
//!
//! 为什么不能只从 Level 2 开始：32 位 IPA 下 Level-2 索引是 `IPA[29:21]`，只覆盖低
//! 1GB（`IPA[31:30]` 必须为 0）。而分区位于 `0x50000000`/`0x60000000`（`IPA[30]=1`），
//! 因此必须用 Level-1 表（索引 `IPA[31:30]`）先定位到对应的 1GB 区域。
//!
//! 输出为**恒等映射**：IPA == PA。分区基址必须 2MB 对齐、大小为 2MB 整数倍。
//!
//! # Stage-2 描述符位定义（4KB 颗粒）
//!
//! * `[1:0]`   描述符类型：`0b11` = 表（Level-1 → Level-2）、`0b01` = block（Level-2）
//! * `[5:2]`   MemAttr：4-bit 索引，指向 MAIR_EL2（0 = Normal WB，1 = Device-nGnRnE）
//! * `[6]`     S2AP[0]（stage-2 访问权限低位；0b11 = 可读可写，0b01 = 只读）
//! * `[7]`     S2AP[1]（stage-2 访问权限高位）
//! * `[9:8]`   SH（0b11 = Inner Shareable）
//! * `[10]`    AF（访问标志，软件固定置 1；VTCR_EL2.HA = 0）
//! * `[47:21]` 输出物理地址（block 的 PA 基址，恒等映射）
//! * `[47:12]` 下一级表地址（Level-1 表描述符）
//! * `[53]`    XN（执行禁止）

use crate::partition::Partition;

/// 单个 2MB block 映射的覆盖字节数。
const BLOCK_SIZE: u64 = 2 * 1024 * 1024;
/// 单张翻译表项数量（512 项 × 8 字节 = 4096 字节）。
const TABLE_ENTRIES: usize = 512;
/// 单张翻译表大小（字节）。
const TABLE_SIZE: usize = TABLE_ENTRIES * 8;
/// Level-1 表在输出缓冲区内的偏移（字节）。
const LEVEL1_OFFSET: usize = 0;
/// Level-2 表在输出缓冲区内的偏移（字节）。
const LEVEL2_OFFSET: usize = TABLE_SIZE;
/// Stage-2 完整结构大小（Level-1 表 + Level-2 表）。
pub const STAGE2_SIZE: usize = TABLE_SIZE * 2;

/// Stage-2 构建错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage2Error {
    /// 输出缓冲区过小（不足两张表）。
    BufferTooSmall,
    /// 分区基址未 2MB 对齐。
    UnalignedBase,
    /// 分区大小非 2MB 整数倍或为零。
    UnalignedSize,
    /// 分区超出 32 位 IPA 空间（4GB）。
    IpaOverflow,
}

/// Stage-2 页表构建器。
///
/// 纯函数：输入 [`Partition`] 与根表物理地址，把生成的两张表（Level-1 + Level-2）
/// 写入 `out`，返回实际写入的字节数。无任何副作用，可在主机上直接单元测试。
pub struct Stage2Builder;

impl Stage2Builder {
    /// 构建 Stage-2 页表，把 `partition` 恒等映射到自身（IPA == PA）。
    ///
    /// 产出两级的连续结构（共 [`STAGE2_SIZE`] 字节）：
    ///
    /// * `out[LEVEL1_OFFSET..LEVEL2_OFFSET]` — Level-1 表（根表，VTTBR_EL2 指向它）。
    /// * `out[LEVEL2_OFFSET..STAGE2_SIZE]` — Level-2 表（2MB block 描述符）。
    ///
    /// # 参数
    ///
    /// * `partition` — 分区描述（必须 2MB 对齐、大小为 2MB 整数倍）。
    /// * `out` — 输出缓冲区，至少需要 [`STAGE2_SIZE`] 字节。
    /// * `root_pa` — `out` 被放置的物理地址（即 Level-1 表根地址）；用于在 Level-1
    ///   表描述符里写入 Level-2 表的物理地址。
    ///
    /// # 返回
    ///
    /// 成功时返回写入的字节数（恒为 [`STAGE2_SIZE`]）。
    ///
    /// # 示例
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
    ///     memattr: 0,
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
        if partition.base % BLOCK_SIZE != 0 {
            return Err(Stage2Error::UnalignedBase);
        }
        if partition.size == 0 || partition.size % BLOCK_SIZE != 0 {
            return Err(Stage2Error::UnalignedSize);
        }
        let end = partition
            .base
            .checked_add(partition.size)
            .ok_or(Stage2Error::IpaOverflow)?;
        if end > (1u64 << 32) {
            return Err(Stage2Error::IpaOverflow);
        }

        // 未映射区域 = fault（全 0）。先把两张表清零。
        out[..STAGE2_SIZE].fill(0);

        // Level-1 表：32 位 IPA 下索引为 IPA[31:30]（即 1GB 区域号）。
        let l1_idx = (partition.base >> 30) as usize;
        let level2_pa = root_pa + LEVEL2_OFFSET as u64;
        // 表描述符：指向 Level-2 表。
        let l1_desc = (level2_pa & 0x0000_FFFF_FFFF_F000) | 0b11;
        out[LEVEL1_OFFSET + l1_idx * 8..LEVEL1_OFFSET + l1_idx * 8 + 8]
            .copy_from_slice(&l1_desc.to_le_bytes());

        // Level-2 表：2MB block 描述符（恒等映射）。
        let blocks = partition.size / BLOCK_SIZE;
        for i in 0..blocks {
            let ipa = partition.base + i * BLOCK_SIZE;
            let idx = ((ipa >> 21) & (TABLE_ENTRIES as u64 - 1)) as usize;
            let desc = Self::block_descriptor(ipa, partition);
            // 小端写入，避免对输出缓冲区的对齐假设（aarch64 为小端）。
            out[LEVEL2_OFFSET + idx * 8..LEVEL2_OFFSET + idx * 8 + 8]
                .copy_from_slice(&desc.to_le_bytes());
        }

        Ok(STAGE2_SIZE)
    }

    /// 从表字节中读取第 `idx` 个描述符（小端）。
    #[cfg(test)]
    pub(crate) fn read_entry(out: &[u8], table_offset: usize, idx: usize) -> u64 {
        u64::from_le_bytes(
            out[table_offset + idx * 8..table_offset + idx * 8 + 8]
                .try_into()
                .unwrap(),
        )
    }

    /// 构造单个 2MB block 描述符（恒等映射）。
    fn block_descriptor(ipa: u64, partition: &Partition) -> u64 {
        let mut desc = 0u64;
        // [1:0] = block
        desc |= 0b01;
        // [5:2] = MemAttr（4-bit MAIR 索引）
        desc |= ((partition.memattr & 0xF) as u64) << 2;
        // [6] = S2AP[0]，[7] = S2AP[1]
        desc |= (partition.access.s2ap_bits() & 0b01) << 6;
        desc |= (partition.access.s2ap_bits() & 0b10) << 6;
        // [9:8] = SH = Inner Shareable
        desc |= 0b11 << 8;
        // [10] = AF = 1
        desc |= 1 << 10;
        // [47:21] = 输出 PA（恒等映射）
        desc |= ipa & 0x0000_FFFF_FFE0_0000;
        // [53] = XN
        if !partition.executable {
            desc |= 1 << 53;
        }
        desc
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::partition::Access;

    /// 测试用的根表物理地址（任意、仅用于计算 Level-2 表指针）。
    const ROOT_PA: u64 = 0x4008_0000;

    fn ram_partition() -> Partition {
        Partition {
            base: 0x50000000,
            size: 0x10000000, // 256MB
            access: Access::ReadWrite,
            executable: true,
            memattr: 0,
        }
    }

    #[test]
    fn builds_identity_mapping() {
        let mut buf = [0u8; STAGE2_SIZE];
        let n = Stage2Builder::build(&ram_partition(), &mut buf, ROOT_PA).unwrap();
        assert_eq!(n, STAGE2_SIZE);

        // Level-1 表：0x50000000 >> 30 = 1，应是指向 Level-2 表的表描述符。
        let l1 = Stage2Builder::read_entry(&buf, LEVEL1_OFFSET, 1);
        assert_eq!(l1 & 0b11, 0b11); // 表描述符
        assert_eq!(l1 & 0x0000_FFFF_FFFF_F000, ROOT_PA + LEVEL2_OFFSET as u64);
        // 其余 Level-1 项必须为 fault（0）。
        for i in 0..TABLE_ENTRIES {
            if i != 1 {
                assert_eq!(Stage2Builder::read_entry(&buf, LEVEL1_OFFSET, i), 0);
            }
        }

        // Level-2 表：256MB = 128 个 2MB block，首项索引 = (0x50000000 >> 21) & 0x1FF。
        let first_idx = ((0x50000000u64 >> 21) & 0x1FF) as usize;
        assert_eq!(first_idx, 0x80);

        for i in 0..128usize {
            let desc = Stage2Builder::read_entry(&buf, LEVEL2_OFFSET, first_idx + i);
            // block 类型
            assert_eq!(desc & 0b11, 0b01);
            // 恒等映射：输出 PA == 输入 IPA
            let out_pa = desc & 0x0000_FFFF_FFE0_0000;
            let ipa = 0x50000000u64 + (i as u64) * BLOCK_SIZE;
            assert_eq!(out_pa, ipa);
            // RW：S2AP = 11
            assert_eq!((desc >> 6) & 0b11, 0b11);
            // 可执行：XN = 0
            assert_eq!((desc >> 53) & 1, 0);
            // AF = 1
            assert_eq!((desc >> 10) & 1, 1);
            // MemAttr = 0
            assert_eq!((desc >> 2) & 0xF, 0);
        }

        // Level-2 表其余部分（未映射）必须为 fault（0）。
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

        // 0x60000000 仍在 1GB 区域 [0x40000000, 0x7FFFFFFF)，Level-1 索引 = 1。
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
        assert_eq!((desc >> 53) & 1, 1);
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
}
