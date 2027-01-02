<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# Murus 文档索引

本索引只列出 Murus 当前产品与使用方式的文档。设计、需求、认证证据、审计、调研、阶段提示词与重构交接包等非产品文档已迁往 docs 仓库 `murus-archive/`。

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
- [../NOTES.md](../NOTES.md)：架构要点与 Phase 1/Phase 1.5 实测结论（含历史记录）。
- [../CHANGELOG.md](../CHANGELOG.md)：版本、命令/配置改名与迁移对照。

## 仓库外文档

设计、需求、AOU 假设、认证证据（含工具链与 Ferrocene 指南）、审计、调研、阶段提示词与 2026-12-22 重构交接包均已迁往 docs 仓库 `murus-archive/`，索引见 <https://github.com/MurusHV/docs/blob/develop/murus-archive/README.md>。
