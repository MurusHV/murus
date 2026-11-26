//! 轮转调度器：固定顺序 VM0 → VM1 → VM0 …，按时间片切换计数。
//!
//! 调度器只维护**纯状态**（当前 VM、切换计数）与决策逻辑；真正的上下文切换、
//! stage-2/VTTBR_EL2 切换、ERET 由 [`crate::arch`] 与 [`crate::boot`] 完成。

use crate::vm::VmId;

/// 测试运行时的切换次数阈值（≥10）。达到后确定性退出。
pub const TEST_SWITCHES: u64 = 12;

/// 固定顺序轮转调度器状态。
#[derive(Debug, Clone, Copy)]
pub struct Scheduler {
    /// 当前运行的 VM。
    current: VmId,
    /// 已发生的切换次数。
    switches: u64,
}

impl Scheduler {
    /// 新建调度器，从 [`VmId::Vm0`] 开始。
    pub const fn new() -> Self {
        Scheduler {
            current: VmId::Vm0,
            switches: 0,
        }
    }

    /// 返回当前 VM。
    pub const fn current(&self) -> VmId {
        self.current
    }

    /// 返回已发生的切换次数。
    pub const fn switches(&self) -> u64 {
        self.switches
    }

    /// 记录一次切换，把当前 VM 推进到下一个，返回**切换前的** VM。
    pub fn advance(&mut self) -> VmId {
        let from = self.current;
        self.current = self.current.next();
        self.switches += 1;
        from
    }

    /// 是否应确定性退出（切换次数达到阈值）。
    pub fn should_exit(&self) -> bool {
        self.switches >= TEST_SWITCHES
    }
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternates_vm0_vm1() {
        let mut s = Scheduler::new();
        assert_eq!(s.current(), VmId::Vm0);
        assert_eq!(s.advance(), VmId::Vm0);
        assert_eq!(s.current(), VmId::Vm1);
        assert_eq!(s.advance(), VmId::Vm1);
        assert_eq!(s.current(), VmId::Vm0);
        assert_eq!(s.switches(), 2);
    }

    #[test]
    fn exits_after_threshold() {
        let mut s = Scheduler::new();
        for _ in 0..TEST_SWITCHES {
            s.advance();
        }
        assert!(s.should_exit());
    }
}
