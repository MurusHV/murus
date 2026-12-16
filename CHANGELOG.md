<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# 变更记录（CHANGELOG.md）

本文件记录对外可见的变更。格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，
版本号遵循 [语义化版本](https://semver.org/lang/zh-CN/)。发布流程见 [CONTRIBUTING.md](./CONTRIBUTING.md)。

## [Unreleased]

## [0.2.1] - 2026-12-16

CI 修复版本：确保集成测试门禁稳定通过，不涉及 hypervisor 行为变更。

### Fixed

- 修复 CI 中 awk 断言脚本因注释里的撇号提前结束程序，导致集成输出断言失败。
- REUSE 门禁升级到 `fsfe/reuse-action@v6`，识别 `REUSE.toml` 并正确处理 `Cargo.lock`；
  同时在扫描前清理构建/测试步骤留下的未跟踪文件。

## [0.2.0] - 2026-12-03

Phase 0 收口：在 `v0.1.0` 骨架之上补齐故障隔离、运行时可观测性与工程质量门禁，并修正首轮 review 指出的
stage-2 语义问题。

### Added

- 故障隔离：guest 触发同步异常时按分区终止该 VM 并继续调度；`test-run` 模式下打印
  `TEST FAIL (vm halted = <bitmap>)` 并以退出码 4 结束，全部 VM 终止时以退出码 5 结束。
- `make test-inject`：用 gdb 破坏 VM0 的计数器基址，断言 stage-2 fault 被隔离（退出码 4）。
- 未知 hypercall 立即数返回错误值（`u64::MAX`）而不终止整机；hypercall ABI 四要素写入模块文档。
- 每次切换都重装 `CNTHP_CVAL_EL2`（绝对到期），并在 `[switch]` 行输出 `cntpct` 与
  `reload=<before>..<after>`。
- 启动期 `MemoryLayout::validate()` 布局校验；QEMU `-m` 由 `tools/ram_mib.sh` 从
  `RAM_SIZE_MIB` 单一真值派生。
- 工程质量门禁：clippy（交叉/主机）、doctest、`cargo deny`、REUSE 合规、unsafe 落点清单
  集合相等（`tools/unsafe_sites.py` + `tools/unsafe-inventory.tsv` + `tools/unsafe_check.py`）、
  `cargo geiger` 的 `forbids_unsafe` 硬门。
- 文档：`doc/requirements.md` §6 示例覆盖表、AoU 边界说明、git-flow 发布流程。

### Changed

- stage-2 描述符 `MemAttr[3:0]` 改为 Arm DDI 0487 Table D8-96 的**直接编码**
  （RAM = `0b1111` Normal WB、MMIO = `0b0000` Device-nGnRnE）；不再配置 `MAIR_EL2`，
  `VTCR_EL2.DS` 保持 0。
- stage-2 执行禁止位改为 `bit[54]`（cortex-a72 无 FEAT_XNX，`bit[53]` 为 RES0）。
- stage-2 构建器改为两级 walk（L1 → L2），并拒绝跨 1 GiB 边界的非对齐分区。
- 调度器分离「选择」与「计数」：`pick_next_live()` 只选不计数，`record_switch()` 在真正切换时
  计数（自切换不再累加）。
- `guest-stub` 的 `_start` 从 `global_asm!` 移到 `crates/guest-stub/src/entry.s`，Rust 侧启用
  `#![forbid(unsafe_code)]`。

### Fixed

- GICD_CTLR 使能位错误（把 `EnableGrp1NS` 当成 bit0），导致 `CNTHP` 中断永不投递。
- `VBAR_EL2` 安装缺 `:lo12:` 重定位（向量表未页对齐时跳到页首）。
- GICR 的 SGI 寄存器偏移双重累加（访问到未映射的 VLPI 帧）。
- stage-2 `S2AP` 编码错误（读写应为 `0b11`，原值 `0b00` = 禁止访问）。
- `VTCR_EL2.SL0` 编码（4KB 颗粒下 `0b01` 才表示「从 Level 1 开始」）。
- 非 EL2 自检分支在栈指针建立前调用函数，导致报错路径自身崩溃。
- panic / early-abort 退化为超时（改为 semihosting 真实退出码 1 / 2）。
- 向量表未实现入口的 `b .` 死循环（改为显式防御路径，lower-EL 例外按分区隔离）。

## [0.1.0] - 2026-11-26

### Added

- Phase 0 骨架：EL2 启动自检、静态分区双 VM、stage-2 页表构建器、GICv3（物理侧）+
  `CNTHP` 时间片轮转、`ERET`/`hvc` 上下文切换、IPC 布局常量、`fp-audit` FP/SIMD 静态审计。
