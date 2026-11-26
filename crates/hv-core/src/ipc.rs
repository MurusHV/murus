//! 共享内存 IPC 桩的常量布局（ADR-001 路径落地的内存布局）。
//!
//! Phase 0 只为每个 VM 在分区内预留一块共享内存区域并定义其布局，不实现协议：
//! 环形缓冲 + 读写索引。协议与跨 VM 共享在 Phase 1 落地。

/// 环形缓冲字节容量（数据区，不含读写索引头）。
pub const IPC_RING_BYTES: usize = 4096;
/// 读索引（u32）在 IPC 区内的偏移（字节）。
pub const IPC_READ_INDEX_OFFSET: usize = 0x0;
/// 写索引（u32）在 IPC 区内的偏移（字节）。
pub const IPC_WRITE_INDEX_OFFSET: usize = 0x4;
/// 数据区在 IPC 区内的偏移（字节）。
pub const IPC_DATA_OFFSET: usize = 0x8;
/// IPC 区总大小（读写索引头 + 数据区）。
pub const IPC_TOTAL_BYTES: usize = IPC_DATA_OFFSET + IPC_RING_BYTES;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_has_no_overlap() {
        assert_eq!(IPC_READ_INDEX_OFFSET, 0);
        assert_eq!(IPC_WRITE_INDEX_OFFSET, 4);
        assert_eq!(IPC_DATA_OFFSET, 8);
        assert_eq!(IPC_TOTAL_BYTES, 8 + IPC_RING_BYTES);
        assert!(IPC_RING_BYTES.is_power_of_two());
    }

    #[test]
    fn ipc_region_fits_in_partition() {
        // IPC 区 + 其前的 code/counter 偏移必须落在一个 2MB block 内（Phase 0 无 Level-3 映射）。
        assert!(crate::partition::GUEST_IPC_OFFSET as usize + IPC_TOTAL_BYTES < 2 * 1024 * 1024);
    }
}
