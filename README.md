<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# Murus

Murus 是面向车载 ARM 平台的 Rust Type-1 Hypervisor 框架：静态分区、声明式配置、
platform crate 边界与可追溯的认证就绪证据管线一起交付。当前代码完成 Phase 1
（QEMU 4-VM 参考形态，M1–M5）与 2026-12-22 重构批次 1–5。

本文件是**入口与门户**。场景清单、连接方式与故障排查在
[`doc/user/`](./doc/user/)，完整文档地图见 [`doc/README.md`](./doc/README.md)。

### QEMU 产品形态定位

当前仓库交付的是 **QEMU 产品形态验证/预览形态**，不是可装车的车机产品：它把 4-VM
分区、TDM、IPC、virtio、SMMU/PCIe 与 console 组合在同一份配置/同一份 hypervisor 上，
用于验证产品形态的代码路径与组合不退化。真板平台、真实 OS/显示栈与车规认证属于
Phase 2/集成方；平台差异只允许落在 `platform-*` crate，不进入 hypervisor 核心策略。
产品形态覆盖以 `qemu-4vm-full` 累积参考场景为准；单功能配置仅用于定位与回归分解。

## 快速开始

前置：Rust（`rust-toolchain.toml` 固定 1.99.1）、Python 3、QEMU（开发机实测 11.1.3，
CI 断言 10.2.1）、`make`、clang（`guest-stub`/`smmu-shim` 的 EL1 入口汇编硬性要求；
普通 GCC `cc` 不被接受）。需 Linux guest 工件的场景还需 `guests`/`service-vm` 同级检出
与 musl 交叉工具链（见 [`murus-archive/design/toolchain-setup.md`](https://github.com/MurusHV/docs/blob/develop/murus-archive/design/toolchain-setup.md)）。

```sh
make check                      # 主机门禁：fmt/clippy/单测/doctest/追溯/边界/FP/unsafe/check-rename
make build                      # 交叉编译（零警告）
make test                       # 主机单元测试
make test SCENARIO=qemu-4vm-smoke        # 免工件确定性场景（首次冒烟）
make test SCENARIO=qemu-4vm-stage2-fault # 故障注入回归（需要 aarch64 gdb）
guests/scripts/build-all.sh     # 首次运行需工件场景前，在工作区根构建 guest 工件
make test SCENARIO=qemu-4vm-full         # 产品形态累积参考场景
make test SCENARIO=qemu-4vm-irq          # 中断准入专项（vGIC 优先级/抢占/SPI/SGI，需工件）
make help                       # 列出顶层动作
```

`make build` 只构建 hypervisor；`make run`/`make test` 不构建 guest 工件，需先按上面准备
`tarball/m3/`。每次运行都会打印所用配置、工件、连接方式、日志位置与退出码判据。
逐场景的说明见 [`doc/user/scenarios.md`](./doc/user/scenarios.md)。

## 当前状态

- Phase 1（M1–M5）QEMU 4-VM 参考形态完成；2026-12-22 重构批次 1–7 已全部完成，入口、4-VM 坐标、
  SMMU、IPC 多端点、console/单 UART、CI 与文档收口、ASIL-D 准入不变量 INV-7、故障遏制（INV-9）、
  复位一致性（INV-10）与外部单 VM 重启平台接口（ADR-018）均已落地。
- CI 为两个逻辑 job：`build-and-test`（所有 PR/push/手动/nightly，门禁 + 免工件场景）与
  `qemu-guest-scenarios`（push `develop`/nightly/手动，一次构建 guest 工件后跑全部需工件场景）。
- Phase 1 已收尾；真板平台累积配置、真实安全岛传输/认证与自动恢复策略属 Phase 2，
  见 [`murus-archive/design/phase2-preflight.md`](https://github.com/MurusHV/docs/blob/develop/murus-archive/design/phase2-preflight.md)。
- 本机实测 QEMU 11.1.3；CI 固定并断言 10.2.1，两者都需通过 console 等场景。

## 5 分钟上手

1. `make help` 看场景与判据；`make check` 跑主机门禁。
2. `make test SCENARIO=qemu-4vm-smoke` 是最快的免工件冒烟（期望 `TEST PASS`）。
3. 需 Linux guest 的场景先跑 `guests/scripts/build-all.sh`，再
   `make test SCENARIO=qemu-4vm-full` 验证产品形态组合。
4. 交互 console：`make run SCENARIO=qemu-4vm-console`，另开终端 `nc 127.0.0.1 4444`。

## 当前形态

| VM | 角色 | vCPU / pCPU | 说明 |
| --- | --- | --- | --- |
| `primacy` | 安全 VM | 1 / pCPU0 独占 | 安全目标 ASIL-D（安全目标，非认证状态） |
| `service` | 服务 VM | 1 / pCPU1 独占 | Linux，virtio/SMMU/审计后端 |
| `guest1` | 普通 VM | 1 / pCPU2 独占 | 通用负载 |
| `guest2` | 通用 Linux VM | 2 / pCPU3 TDM | 2 vCPU 静态分时 |

配置在 `crates/platform-qemu-virt/config/qemu-4vm*.toml`；场景真值在
`scenarios.json`；`qemu-4vm-full` 是启用 TDM、IPC、virtio、SMMU/PCIe 与 console 的
QEMU 产品形态累积参考配置。

## 文档地图

**使用者**（从这里开始）：

- [`doc/user/quickstart.md`](./doc/user/quickstart.md)：命令做什么/构建什么/不构建什么、
  前置、如何运行与连接、期望输出、日志位置、限制与失败后的下一步，以及角色期望。
- [`doc/user/scenarios.md`](./doc/user/scenarios.md)：全部场景、配置、工件依赖与断言。
- [`doc/user/console.md`](./doc/user/console.md)：UART、4-VM console 焦点、escape。
- [`doc/user/troubleshooting.md`](./doc/user/troubleshooting.md)：常见失败与定位。

**开发与贡献**：

- [`CONTRIBUTING.md`](./CONTRIBUTING.md)：提交、门禁与 CI 两个逻辑 job 的对应关系。
- [`NOTES.md`](./NOTES.md)：架构要点与 Phase 1 实测结论（含历史记录）。
- [`CHANGELOG.md`](./CHANGELOG.md)：版本与重构迁移。
- [`murus-archive/design/toolchain-setup.md`](https://github.com/MurusHV/docs/blob/develop/murus-archive/design/toolchain-setup.md)：工具链与 guest 工件构建链。

**设计与认证证据**：

- 设计、需求、认证证据、审计、调研、阶段提示词与重构交接包已迁往 docs 仓库 `murus-archive/`，索引见 [`murus-archive/README.md`](https://github.com/MurusHV/docs/blob/develop/murus-archive/README.md)。

## 范围与限制

- 验证对象是隔离与调度机制；除明确注明的 Linux 场景外，guest 内容是占位镜像。
- QEMU 结果只作机制与指示性测量；真板工作、SMMU 真板攻击面、真实用户态集成属于
  Phase 2，见 [`murus-archive/design/phase2-preflight.md`](https://github.com/MurusHV/docs/blob/develop/murus-archive/design/phase2-preflight.md)。
- ASIL-D 是安全目标而非认证状态；安全 VM 的 OS/显示栈选型归集成方，不属 Murus 范围。
  历史 ASIL-B 方案保留在 ADR-009/010 原文，更正见 ADR-017。
- 批次 5 完成 CI/文档/遗留项收口，批次 6 完成中断准入（INV-7），批次 7 完成故障遏制/
  恢复接口（INV-9/INV-10、ADR-018）；Phase 2 仍待真板累积参考配置、安全岛真实传输/认证与
  自动恢复策略，登记见 [`murus-archive/design/phase2-preflight.md`](https://github.com/MurusHV/docs/blob/develop/murus-archive/design/phase2-preflight.md)。

## 作者

Murus contributors：Aningsk、DeepSeek
