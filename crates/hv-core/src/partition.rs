//! VM 内存分区的抽象描述。
//!
//! 一个 [`Partition`] 描述了一段「guest 物理地址空间（IPA）」的范围及其访问属性，
//! 是 stage-2 页表构建器（[`crate::stage2`]）的输入。

/// 分区内 guest 代码相对分区基址的偏移（字节）。
pub const GUEST_CODE_OFFSET: u64 = 0x0000;
/// 分区内计数器（counter）相对分区基址的偏移（字节）。
pub const GUEST_COUNTER_OFFSET: u64 = 0x1000;
/// 分区内共享内存 IPC 区相对分区基址的偏移（字节）。
pub const GUEST_IPC_OFFSET: u64 = 0x2000;

/// 内存分区的访问权限。
///
/// 直接对应 stage-2 描述符中的 S2AP[1:0] 字段（见 [`crate::stage2`]）。注意 stage-2
/// 的 S2AP 编码**不同于** stage-1 的 AP：
/// * `ReadWrite` → S2AP = 0b11（可读可写）
/// * `ReadOnly`  → S2AP = 0b01（只读）
/// * `0b00` = 禁止访问、`0b10` = 只写（Phase 0 未用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// 可读可写。
    ReadWrite,
    /// 只读。
    ReadOnly,
}

impl Access {
    /// 返回 stage-2 描述符的 S2AP[1:0] 值。
    pub const fn s2ap_bits(self) -> u64 {
        match self {
            Access::ReadWrite => 0b11,
            Access::ReadOnly => 0b01,
        }
    }
}

/// 一段 guest 物理地址（IPA）分区的描述，作为 stage-2 构建器的输入。
///
/// # 约束
///
/// Phase 0 的 stage-2 构建器只支持 2MB 对齐、大小为 2MB 整数倍的分区（用 2MB block
/// 映射）。`base` 与 `size` 必须满足该约束，否则 [`crate::stage2::Stage2Builder`]
/// 返回错误。
///
/// # 示例
///
/// ```
/// use murus_hv_core::{Partition, partition::Access};
///
/// let p = Partition {
///     base: 0x50000000,
///     size: 0x10000000, // 256 MiB
///     access: Access::ReadWrite,
///     executable: true,
///     memattr: 0,
/// };
///
/// assert!(p.is_2m_aligned());
/// assert_eq!(p.counter_addr(), 0x50001000);
/// assert_eq!(p.ipc_addr(), 0x50002000);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Partition {
    /// 分区起始 IPA（字节），必须 2MB 对齐。
    pub base: u64,
    /// 分区大小（字节），必须为 2MB 的整数倍且非零。
    pub size: u64,
    /// 访问权限（S2AP）。
    pub access: Access,
    /// 是否允许执行（`false` 会在描述符中置 XN）。
    pub executable: bool,
    /// MAIR_EL2 属性索引（0 = Normal WB，1 = Device-nGnRnE）。
    pub memattr: u8,
}

impl Partition {
    /// 判断该分区是否满足 Phase 0 stage-2 构建器的 2MB 对齐约束。
    pub const fn is_2m_aligned(&self) -> bool {
        self.base % (2 * 1024 * 1024) == 0 && self.size % (2 * 1024 * 1024) == 0
    }

    /// 返回计数器所在的内存地址（`base + GUEST_COUNTER_OFFSET`）。
    pub const fn counter_addr(&self) -> u64 {
        self.base + GUEST_COUNTER_OFFSET
    }

    /// 返回共享 IPC 区所在的内存地址（`base + GUEST_IPC_OFFSET`）。
    pub const fn ipc_addr(&self) -> u64 {
        self.base + GUEST_IPC_OFFSET
    }

    /// 返回 guest 代码加载地址（`base + GUEST_CODE_OFFSET`）。
    pub const fn code_addr(&self) -> u64 {
        self.base + GUEST_CODE_OFFSET
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_constants_are_inside_first_2m_block() {
        assert!(GUEST_CODE_OFFSET < 2 * 1024 * 1024);
        assert!(GUEST_COUNTER_OFFSET < 2 * 1024 * 1024);
        assert!(GUEST_IPC_OFFSET < 2 * 1024 * 1024);
    }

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
            memattr: 0,
        };
        assert!(p.is_2m_aligned());
        assert_eq!(p.counter_addr(), 0x50001000);
        assert_eq!(p.ipc_addr(), 0x50002000);
        assert_eq!(p.code_addr(), 0x50000000);
    }

    #[test]
    fn partition_rejects_unaligned() {
        let p = Partition {
            base: 0x50001000,
            size: 0x10000000,
            access: Access::ReadWrite,
            executable: true,
            memattr: 0,
        };
        assert!(!p.is_2m_aligned());
    }
}
