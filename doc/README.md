<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# Murus 文档索引

文档按读者分层；首次接触按“使用者”顺序阅读：

**使用者**（主路径）：

1. [../README.md](../README.md)：门户、QEMU 产品形态定位、快速开始、当前形态与范围。
2. [user/quickstart.md](user/quickstart.md)：每个顶层命令做什么/构建什么/前置/连接/日志/失败下一步，以及角色期望。
3. [user/scenarios.md](user/scenarios.md)：全部 QEMU 场景、配置、工件依赖、断言与判据。
4. [user/console.md](user/console.md)：UART/console 焦点、escape、暂停与日志开关。
5. [user/troubleshooting.md](user/troubleshooting.md)：常见失败与定位。
6. [../CONTRIBUTING.md](../CONTRIBUTING.md)：提交与门禁。

**开发与维护**：

- [../CONTRIBUTING.md](../CONTRIBUTING.md)：门禁与 CI 两个逻辑 job。
- [../NOTES.md](../NOTES.md)：架构要点与 Phase 1 实测结论（含历史记录）。
- [../CHANGELOG.md](../CHANGELOG.md)：版本、命令/配置改名与迁移对照。
- [toolchain-setup.md](toolchain-setup.md)：工具链与 guest 工件构建链。

**设计与认证证据**（非日常上手主路径）：

- 架构决策、冻结、需求、审计、追溯与认证路径，见下方表格。
- [refactor-2026-12-22/](refactor-2026-12-22/) 交接包属于**证据/历史交接层**，
  不是长期规范；批次报告在工作区 `docs/murus-refactor/run/`。

| 文档 | 内容 |
| --- | --- |
| [architecture-decisions.md](architecture-decisions.md) | ADR-001..018（含 2026-12-24 ASIL-D 更正、ADR-016/017/018） |
| [architecture-freeze.md](architecture-freeze.md) | Phase 1 架构冻结与范围 |
| [platform-trait-freeze.md](platform-trait-freeze.md) | `platform` trait 冻结与 changelog |
| [requirements.md](requirements.md)、[aou-assumptions.md](aou-assumptions.md) | 需求 E1 与假设 |
| [phase1-audit.md](phase1-audit.md) | Phase 1 完成度审计（含批次 1–7 行） |
| [phase2-preflight.md](phase2-preflight.md) | Phase 2 前置、ASIL-D 不变量登记 |
| [traceability-report.md](traceability-report.md) | 需求追踪矩阵 |
| [functional-safety-certification.md](functional-safety-certification.md) | 认证路径分析 |
| [m5-tdm-report.md](m5-tdm-report.md) | TDM 超配测量（QEMU 指示性） |
| [toolchain-setup.md](toolchain-setup.md) | 工具链与 guest 工件构建链 |

## 历史/参考（非当前用户入口）

- `doc/refactor-2026-12-22/`：2026-12-22 重构交接包（历史记录，不构成长期规范）；
  批次报告见工作区 `docs/murus-refactor/run/`。
- `doc/prompt-phase0.md`、`doc/prompt-phase1.md`：阶段任务提示词。
- `doc/核查报告-2026-11-24.md`、`doc/hypervisor-ecosystem-fragmentation.md`、
  `doc/车机Hypervisor调研-Rust实现.md`：调研与历史核查。
