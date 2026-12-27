<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# Phase 1 完成度审计（对照 `doc/prompt-phase1.md`）

审计日期：2026-12-21。范围为 M1–M5 及 prompt 中的横切要求。结论分三等：
**完成**、**完成但有已记录偏差**、**未满足**。

| 里程碑 | 结论 | 主要证据 | 偏差 / 未满足项 |
|---|---|---|---|
| M1 配置/镜像/FP/UART/关机 | 完成 | `make test-run`、`make test-inject`（CI）、负向配置 fixtures、`make test-m3` 中使用同一配置链 | FP 上下文：M4 静态 1:1 配置采用 AOU-019 的直接放行；M5 TDM vCPU 分时由 EL1 helper 保存/恢复（AOU-029）。本机 gdb 环境限制见 M2 行。 |
| M2 SMP/vGIC/vTimer | 完成 | `make test-run`（4 核）、PSCI/vTimer/vGIC/维护中断断言、`test-inject-nested` 在 CI 配置 | 本机缺少可用的 aarch64 gdb，标准脚本未复跑；已用 LLDB 等价验证 `test-inject`（退出码 4）与 `test-inject-nested`（退出码 5）；CI 配置 gdb-multiarch 与标准脚本。 |
| M3 通用 IPC（prompt line 182） | 完成（bare-metal + Linux 多端点） | `make test SCENARIO=qemu-4vm-ipc`（4-VM：primacy stub + service/guest1/guest2 Linux，6 条单向通道逐条 send/recv 配对，`service` 只启动存活）、host DTB/IPC validator/pending/多端点 descriptor 编码测试 | 每通道一个 sender、无端到端流控；共享区协议由 guest 约定（AOU-030/031、ADR-013/014）；端点表在 descriptor `0x100`，不改变 `HVC #4`/通道上限/ring 布局。Linux 驱动随 6.18.68 目标补丁队列构建。 |
| M3 Linux guest + virtio + 服务 VM | 完成 | `make test-m3`、`test-m3-sa004`、musl BusyBox/服务 daemon/vsock-test 工件、host 生成 DTB | owner 寄存器页按 prompt 要求以只读映射，写全部触发 EL2 并用服务 mailbox 转发；feature/queue 语义与每队列视图由服务 VM 维护（ADR-004 偏差消除，AOU-020）。 |
| M4 SMMU program-then-lock + host PCIe | 完成 | `make test-m4`（host blk/net/vsock 数据面）、`test-m4-sa003`、锁定 stage-2 STE、全量流表/寄存器审计、锁定后 SMMU MMIO fault | QEMU 11.1.3 smmuv3 模型为功能子集；Phase 2 真板需重新枚举别名/EL3/power/clock/reset 通道（已在 AOU/ADR 记录）。 |
| M5 4-VM/TDM/测量/trait 冻结/跟踪矩阵 | 完成 | `make test-m5`（含 TDM 测量）、`tools/traceability.py`、`platform-trait-freeze.md`、`architecture-freeze.md`、`m5-tdm-report.md` | TDM 测量为 QEMU TCG 指示性数据，不代表真板时延；prompt 已允许。M5 夹具不继承 M4 SMMU/PCIe host 设备（独立验收；Phase 2 提供累积参考配置）。 |
| Phase 1 收尾（handoff 2026-12-21） | 完成 | `make test-m4`/`test-m4-sa003`、`make test-console`、M3/M4/M5 回归、REUSE/unsafe/fp-audit 门禁 | 修复 shim timer 风暴、REUSE 内嵌 SPDX、交互 console（platform 1.1.0）、语义测试名与文档可读性；新增仓库 `main` 分支在首个发布时按 CONTRIBUTING 流程建立。 |
| 4-VM 重排 SMMU 复核（重构批次 2，2026-12-26） | 完成 | `make test SCENARIO=qemu-4vm-smmu-pcie`、`make test SCENARIO=qemu-4vm-smmu-audit-reject`；`tools/test-smmu.py` 从场景配置推导 service index/入口/far 并断言五步顺序、哈希/ID 快照、PCIe/virtio 与 guest 数据面 | 旧 `test-m4`/`test-m4-sa003` 行保留为历史记录；`service` 现为 index 1/pCPU1，SA-003 拒绝语义与五步不变；QEMU SMMUv3 子集与 Phase 2 真板重枚举要求不变，新命令见 ADR-003/AOU-023..026 的批次 2 追加说明。 |
| 统一 IPC 多端点（重构批次 3，2026-12-26） | 完成 | `make test SCENARIO=qemu-4vm-ipc`、IPC host 单测（多端点 descriptor 编码、pending 合并/清除）；`tools/test-ipc.py` 断言 4 VM 启动、`service` 存活不跑 IPC、6 条通道逐条 send/recv 配对且各出现一次 | 端点表固定于 descriptor `0x100`，容量 `MAX_IPC_CHANNELS`(8)；`HVC #4` 语义、ring 布局与 EL2 不解析 payload 的边界不变；guest2 保持 2 vCPU@TDM；旧单端点 IPC 场景/配置/脚本名仅保留在历史文档与迁移说明中。 |
| console 双 UART / 单 UART 目标形态（重构批次 4，2026-12-26） | 完成 | `make test SCENARIO=qemu-4vm-console`（默认与 `CONSOLE_ESCAPE=0x1d`）、`make test SCENARIO=qemu-4vm-single-uart`（默认与 `0x1d`）；`tools/test-console.py` 覆盖双 UART 语义、`p`、log-only、双前缀字面量、RX 丢弃、控制提示当前前缀/通用名、两 Linux VM 交互、无 tty 警告、Ctrl-C/作业控制与 QEMU monitor `quit` 冒烟；`tools/test-single-uart.py` 覆盖单通道带标签、焦点、log-only 与有界 TX 丢弃 | 双串口仅是测试夹具，单 UART 目标形态见 ADR-016；`platform-trait-1.2.0` 追加 `console_output_dropped`；escape 默认 Ctrl-A、可经配置/`CONSOLE_ESCAPE` 覆盖，非法值报错并列出范围；`nc` 连接且不再依赖额外串口转发工具；DTB 去掉 `keep_bootcon` 并断言每个 Linux VM 的 `Freeing unused kernel memory` 只出现一次。历史 `m3-console`/`make console` 行保留；本机仅 QEMU 11.1.3，10.2.1 由 CI 固定并待 CI 复跑（详见 `docs/murus-refactor/run/04-report.md`）。 |

| ASIL-D 仪表准入不变量（重构批次 6，2026-12-27） | 完成 | `make test SCENARIO=qemu-4vm-irq`（vGIC 优先级/抢占/EOI、SPI 48/49 路由、HVC #6 负例、guest2 双 vCPU 双向 SGI、零溢出）；`cargo test` 主机单测（优先级队列/溢出/GIC 优先级）；受影响既有场景与主机门禁见报告 | INV-7 已闭合（Phase 1 QEMU 级），INV-9/INV-10 仍待批次 7；HVC #6 为唯一新增 hypercall，HVC #0–#5/ring/上限/调度/TDM/SMMU/stage-2/FP/virtio 转发未改；guest 工件与 `tarball/m3/SHA256SUMS` 已重建（详见 `docs/murus-refactor/run/06-report.md`）。 |
| 故障遏制、复位一致性与外部重启接口（重构批次 7，2026-12-27） | 完成 | `make test SCENARIO=qemu-4vm-vm-fault-isolation`（INV-9 真实 Group-0 FIQ 遏制）；`make test SCENARIO=qemu-4vm-vm-restart`（ADR-018 外部单 VM 重启、非法/陈旧/重复命令拒绝、SMMU owner 五步重建 + `state_unchanged=1`）；`make check` 主机门禁与既有场景回归见报告 | INV-9/INV-10 已闭合（Phase 1 QEMU 级），INV-6 文档口径对齐；不新增 guest hypercall、不向 guest 暴露平台控制/状态区、EL2 无看门狗/健康策略/自动重启；SMMU owner 采用安全重建路径，真板传输/FTTI/认证与 SMMU 失败处置留 Phase 2（详见 `docs/murus-refactor/run/07-report.md`）。 |
| CI/文档/遗留项收口（重构批次 5，2026-12-26） | 完成 | `make check`（含 `tools/check-rename.py`、`check-docs-commands.py`）、`make test SCENARIO=qemu-4vm-full`、CI 两逻辑 job 结构校验；`tarball/m3/SHA256SUMS` 生成；文档拆分（README/`doc/README`/`doc/user/*`/CONTRIBUTING/NOTES/CHANGELOG）；ADR-017 合入与 phase2-preflight INV-1..10 登记 | 旧 `m3-end-to-end`/`m4-end-to-end` 与单测试脚本直调已移除；`qemu-4vm-irq` 等批次 6 场景与批次 7 场景不在本批实现；本机仅 QEMU 11.1.3，CI 10.2.1 结果以 CI 日志为准（详见 `docs/murus-refactor/run/05-report.md`）。 |
## 横切门禁（2026-12-20 最终代码）

- `cargo fmt --all --check`、`cargo clippy`（host + bare-metal runtime）、`cargo test --workspace --exclude murus-platform-qemu-virt`、`cargo test --doc --workspace`：通过。
- `tools/fp-audit.sh`：0 命中；`python3 tools/unsafe_check.py`：集合一致（287 处）；M5 EL1 FP helper（`arch/fp.rs`、`fp_helper.bin`）在 M5 TDM 测试中覆盖。
- `python3 tools/check-platform-boundary.py`：通过；`tools/traceability.py` 无非豁免未覆盖段。
- `python3 -m reuse lint`：本地 REUSE 5.1.1 通过；CI 使用显式安装的 REUSE 6.3.0（`python3 -m venv` + `pip install reuse==6.3.0`）。6.3.0 曾把 `NOTES.md` 正文中的字面 SPDX 标识解析为第二条许可证表达式，已在正文改写；CI 失败时输出 REUSE 诊断行。
- 端到端：`test-run`、`test-ipc`、`test-m3`、`test-m3-sa004`、`test-m4`、`test-m4-sa003`、`test-m5` 均通过。
- CI 固定 `runs-on: ubuntu-26.04`，安装后断言 QEMU 上游版本为 10.2.1（`QEMU_UPSTREAM_VERSION`，apt 解析当前发行版包修订号）；nightly `schedule` 事件同时覆盖 M3/M4/M5 端到端作业（`.github/workflows/ci.yml`）。
- CI 通过 `guests/scripts/install-musl-toolchain.sh` 从 Alpine v3.20 安装 musl 1.2.5 sysroot，并生成 `aarch64-linux-musl-gcc` 及 musl 前缀 binutils 包装器；M3/M4 作业据此构建静态 BusyBox、服务 daemon 和 guest 测试二进制。
- 本地开发环境的 QEMU 为 11.1.3；CI 固定为 10.2.1，两者均支持 M4 所需的 SMMUv3 stage-2 翻译。
- 六个仓库均配置 `origin` 多 pushurl（Gitee fetch + Gitee/GitHub push），同时保留命名 remote；各 `develop` 已推送 Gitee 与 GitHub。
- `murus`、`guests`、`service-vm`、`manifest` 的改动均在 `develop` 提交并推送。GitHub Actions run `50815514856`（`murus` head `7d88f68`）的 `build-and-test`、`m3-end-to-end`、`m4-end-to-end` 三个 job 全部 success；未见 Node 20 runtime 弃用告警。

## 仍待处理

1. 本机缺少 aarch64 gdb，`make test-inject`/`test-inject-nested` 标准脚本未直接运行；已用 LLDB 对 QEMU gdbstub 做等价注入验证（exit 4/5），CI 配置 gdb-multiarch 与标准脚本。
2. Phase 2 真板项（RK3588S、SMMU 真板攻击面/EL3/别名/power 通道、真实 Android/ADAS/仪表用户态）不在 Phase 1 范围。

## 重构批次 4 补充（2026-12-26）

- 本批实际执行：`make test SCENARIO=qemu-4vm-console` 与 `make test SCENARIO=qemu-4vm-single-uart` 的默认/非默认 escape 用例、QEMU monitor 启动/退出冒烟、主机门禁与 `guests` 工件重建校验结果见 `docs/murus-refactor/run/04-report.md`；批量构建后 guest 工件与 `tarball/m3/SHA256SUMS` 已同步（锁文件机制已于批次 5 移除）。
- QEMU 版本：本机 11.1.3 实测通过；10.2.1 在开发机不可用（已检查 PATH、`~/.local/` 与 `QEMU` 环境变量入口），按总纲 §1 第 8 条如实记录并由 CI 固定版本运行。
- 历史证据链（`test-m4`/`make test-console`/`platform-trait-1.1.0` 等）保留原文，当前口径以 ADR-015 追加更正、ADR-016 与本节为准。

## 重构批次 5 补充（2026-12-26）

- 本批实跑与门禁证据、旧→新映射、未复跑项见 `docs/murus-refactor/run/05-report.md`。
- 文档门户与用户文档拆分完成：`README.md` → `doc/README.md` → `doc/user/{quickstart,scenarios,console,troubleshooting}.md`；`CONTRIBUTING`/`NOTES`/`CHANGELOG` 同步；历史证据与需求 ID 未改写。
- guest 工件校验使用 `tarball/m3/SHA256SUMS`，为未提交的构建产物。
