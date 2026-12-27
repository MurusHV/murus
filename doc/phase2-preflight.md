<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# Phase 2 前置清单

本清单来自 Phase 1（M1–M5）末的架构定型与 QEMU 实测；Phase 2 开始前逐项核对。

## 真板与平台

- [ ] RK3588S BSP/启动链核对：EL2 进入点、内存分区与保留区、GICR/ITS 地址、pCPU 启动（PSCI）与时钟/复位。
- [ ] SMMU 攻击面枚举：MMIO 别名、secure/EL3 通道、power/clock/reset 语义、Stream ID 分配与 bootmaster；在 QEMU 上标注 N/A 的项须在真板补全记录。
- [ ] SMMU 失败处置与回退路径复核：映射/配置/审计/枚举/锁定五步的失败路径与 Phase 2 裁决（核心所有权回退）保持一致。
- [ ] 显示控制器多平面/合层核验（DC 直通仪表 VM、多层合成）。
- [ ] 总线主设备（bus master）清单与设备树/IOMMU 拓扑核对；服务 VM 宿主 PCIe 设备的 stream ID 与静态流表一致。
- [ ] 真实 Linux/Android guest 替换占位镜像；内核版本/驱动/rootfs 复核（Phase 1 只要求机制验证）。
- [ ] 真板 QEMU/真实定时器下复测 TDM 边缘超配（p50/p99/max、预算偏差、exit/注入延迟）；Phase 1 数字只作指示。

## Phase 1 遗留/已知偏差

- [x] FP/SIMD 上下文：M4 静态 1:1 直接放行（AOU-019），M5 TDM 通过 EL1 helper 保存/恢复（AOU-029）；`fp-audit` 保持 0。
- [x] virtio-mmio 寄存器语义下沉：owner 读写全 trap，feature/queue/每队列视图由服务 VM 维护（ADR-004 偏差已消除）。
- [ ] 服务 VM 后端故障恢复（除停机 drop 外）、backend 重启/恢复与审计。
- [x] vGIC 优先级/抢占、SPI/SGI 注入、虚拟 UART 中断：**批次 6 已闭合**（`make test SCENARIO=qemu-4vm-irq` 实跑；虚拟 UART 中断 RX 注入已有 `console_inject_rx`，本批仅核验接入统一优先级来源，不重做；完整嵌套/异常路径仍见下一项留 Phase 2）。
- [ ] 完整嵌套/异常路径：保留为 Phase 2 证据门。
- [ ] M4 QEMU PCIe 宿主设备（NIC/blk/vsock）完整端到端与宿主通信的复核；QEMU SMMU 模型仅功能子集。
- [ ] 自动化需求追踪报告的覆盖口径扩展（当前仅 `# Examples` 公共项；Phase 2 补模块级需求/单元测试映射）。
- [ ] QEMU 固定版本与夜间 CI 的长期维护策略（当前 CI 固定/断言 10.2.1、开发机实测 11.1.3；两者均需通过 console 等场景，真板之前继续固定 11.1.3 语义）。

## 里程碑配置与继承

- [x] Phase 1 的 `m3`/`m4`/`m5` 配置是独立验收夹具：`m5.toml`（4 VM、5 vCPU、TDM）不继承 `m4.toml` 的 SMMU/PCIe host 设备，避免提前固化 Phase 2 真板组合；M4 与 M5 分别由 `qemu-4vm-smmu-pcie`/`qemu-4vm-tdm` 覆盖。
- [x] QEMU 产品形态**累积参考配置** `qemu-4vm-full`（4-VM + TDM + IPC + virtio + SMMU/PCIe + console）已在批次 5 作为参考场景实跑并通过；见 `doc/user/scenarios.md`。
- [ ] **真板平台累积参考配置**：在 Phase 2 真板上同时启用 SMMU/PCIe 宿主设备 + 4-VM/TDM + console；在此之前不要把 M5 配置误当作完整量产组合。

## 文档与证据

- [ ] 详细设计文档、FMEA/FTA 详表、完整测试规格。
- [ ] 安全手册、HARA/TARA（Phase 2）。
- [ ] 需求 ID 变更的 release 记录与 E1 对账自动化的持续维护。
- [ ] 真板实测结论回填 NOTES 与 AOU/ADR。

## 2026-12-26 重构批次 4 口径补充（console/单 UART）

- [x] QEMU 单物理 UART 目标形态机制已在批次 4 验证：`make test SCENARIO=qemu-4vm-single-uart`（单 chardev，EL2/VM 带标签日志 + 输入 escape mux 同通道，静态有界 TX 环/丢弃计数，`-monitor none`）；双串口（`qemu-4vm-console`）只是测试夹具，架构结论见 ADR-016。
- [x] 交互 console 入口/配置：4-VM 通用基线 `qemu-4vm-console`；连接用 `nc 127.0.0.1 4444`（`CONSOLE_PORT` 覆盖），不再依赖额外串口转发工具；escape 默认 Ctrl-A（`console_escape`/`CONSOLE_ESCAPE` 可覆盖，默认 `0x01`，支持 `0x1d`/`Ctrl-]`/`^]` 等）；QEMU monitor 用 `quit` 退出，`-echr` 与 EL2 前缀不同。
- [x] 交互 tty：guest init 交互 shell 使用控制终端（消除 `can't access tty`），Ctrl-C/作业控制可用；DTB bootargs 移除 `keep_bootcon`（保留 `earlycon`），每个 Linux VM 的 `Freeing unused kernel memory` 只出现一次。
- [x] `platform-trait-1.2.0` 追加带默认实现的 `console_output_dropped`（单 UART 静态 TX 环计数），既有签名/语义不变；单/双 UART 差异收敛在 `platform-qemu-virt`，核心与配置/校验器仍保持任意 VM 数量通用。
- [ ] 真板生产化仍待 Phase 2：每 VM 静态有界环形缓冲与时间戳、服务 VM 经 vsock/virtio-console 聚合落盘、安全 VM 日志采集不依赖服务 VM 存活、生产配置可禁用交互输入、物理 UART IP/时钟/波特率/pinmux 归 platform crate。
- 限制：本机仅 QEMU 11.1.3 实测；CI 固定 10.2.1 的对应场景结果以 CI 日志为准（开发机已检查 PATH/`~/.local/`/`QEMU` 覆盖，未找到 10.2.1）。

## 2026-12-26 重构批次 5 收口（CI、文档、遗留项）

- [x] CI 收敛为两个逻辑 job：`build-and-test`（PR/push/手动/nightly，`make check` + 免工件场景，不检出 sibling、不构建工件）与 `qemu-guest-scenarios`（push `develop`/nightly/手动，一次检出、一次共享 setup、一次 `build-all.sh`，经 `make test` 跑全部需工件场景）。
- [x] `tools/check-rename.py`（§6.3 可机判检查）接入 `make check` 与 `build-and-test`。
- [x] 文档拆分：门户 `README.md`、`doc/README.md`、`doc/user/{quickstart,scenarios,console,troubleshooting}.md`；`CONTRIBUTING`/`NOTES`/`CHANGELOG` 同步。
- [x] 遗留项：guest 工件校验使用 `tarball/m3/SHA256SUMS` 构建产物且不提交；guest RAM `-m` 单一真值（`RAM_SIZE_MIB`）与场景超时短路由公共 `testlib` 覆盖。
- [x] `qemu-4vm-full` 累计参考场景接入 `tools/test-full.py`、`scenarios.json` 与 `qemu-guest-scenarios`（无批次 6/7 场景登记）。

### ASIL-D 仪表准入不变量（ADR-017 登记）

`primacy`（原“仪表 VM”）安全目标自 2026-12-24 起为 ASIL-D（安全目标，非认证状态）。下表与 ADR-017 的 10 条不变量编号/含义一致；原始 ASIL-B 方案与历史证据保留不改写。

| ID | 不变量 | 本批登记状态 | 证据/门 |
| --- | --- | --- | --- |
| INV-1 | 时间独占：安全 VM 的 vCPU 1:1 绑定 pCPU，永不进入 TDM 槽 | 已满足（Phase 1 QEMU 级，AOU-027） | Phase 2 真板证据门保留 |
| INV-2 | 内存隔离：独立 stage-2；仅显式声明共享区；越权访问确定性故障终止 | 已满足（Phase 1 QEMU 级） | Phase 2 真板证据门保留 |
| INV-3 | 配置静态可审计：全部资源来自构建期配置，非法配置启动前拒绝 | 已满足（Phase 1 QEMU 级） | Phase 2 真板证据门保留 |
| INV-4 | DMA 路径受控：安全 VM 不依赖服务 VM virtio 后端，直通 DMA 受 SMMU 约束 | QEMU 级设计已满足（ADR-004/007/009/010） | Phase 2 真板待验 |
| INV-5 | 启动自包含：primacy 先于 service 且不等待任何 VM 就绪 | 已满足（ADR-010；service-fault-isolation 场景） | Phase 2 真板证据门保留 |
| INV-6 | 失效出口确定：EL2 失效记录证据后确定性进入安全态；guest 同步故障只遏制故障 VM | 已满足（Phase 1 QEMU 级；批次 7 文档口径对齐） | Phase 2 真板证据门保留 |
| INV-7 | 中断语义可界：vGIC 优先级/抢占、SPI/SGI 注入可机判 | 已满足（Phase 1 QEMU 级；批次 6 `qemu-4vm-irq` 实跑） | Phase 2 真板证据门保留 |
| INV-8 | 产品路径一致：QEMU 产品形态累积配置承载全部定义功能 | 已满足（批次 5 `qemu-4vm-full` 实跑） | 本批 + CI；Phase 2 真板累积配置另列 |
| INV-9 | 异步故障单 VM 遏制：guest 侧 SError/FIQ 只终止故障 VM | 已满足（Phase 1 QEMU 级；批次 7 `qemu-4vm-vm-fault-isolation` 实跑） | Phase 2 真板证据门保留 |
| INV-10 | 复位/重建状态一致：复位路径清零/重建目标 VM 维护状态（含 SMMU owner） | 已满足（Phase 1 QEMU 级；批次 7 `qemu-4vm-vm-restart` 实跑） | Phase 2 真板证据门保留 |

- 说明：本表登记不等于 Phase 2 安全认证证据已完成；INV-1–6 的 Phase 2 证据门保留，详见 ADR-017。批次 6 的 INV-7 已按批次 6 实跑结果登记为满足（Phase 1 QEMU 级）；批次 7 已按实跑结果把 INV-9/INV-10 登记为满足（Phase 1 QEMU 级），INV-6 文档口径同步对齐。

## 2026-12-27 重构批次 7 收口（故障遏制、复位一致性、外部重启接口）

- [x] INV-9：lower-EL FIQ/SError 由 `hv_async_handler` 归因当前 VM、记录 VM/核/kind/ESR/FAR/ELR 证据、halt 整个 VM 并发布 `vm-state state=guest-fault`；其它 VM 继续调度，不触发 `p.exit(3)`/整机 PSCI 复位；EL2/嵌套异常仍走确定性安全出口。`make test SCENARIO=qemu-4vm-vm-fault-isolation` 实跑 PASS（QEMU 11.1.3；真实 Group-0 FIQ 注入，非 test-only 绕过）。
- [x] INV-10：`reset_vm` 清分区/镜像/DTB 或 shim、descriptor、全部 vCPU 上下文/FP/cntvoff、vGIC 与每 vCPU pending/SGI、console RX/焦点、IPC pending、virtio pending/drop，并复位 SMMU owner 的 lock/probe/审计快照，重走 program-then-lock 五步；`make test SCENARIO=qemu-4vm-vm-restart` 实跑 PASS（含 SMMU owner 五步重现与 `state_unchanged=1`）。
- [x] ADR-018 合入 `doc/architecture-decisions.md`（紧随 ADR-017）：外部安全岛单 VM 重启=平台事件通道，非 guest hypercall；`Platform` trait EVOLUTION 追加 `poll_platform_command`/`publish_vm_state`/`wait_for_idle`（`platform-trait-1.3.0`）；静态 `restart_allowlist`（默认空，`ErrorCode::RestartAllowlist`），`qemu-4vm-full` 仅允许 `service`/`guest1`；非法/未允许/未知动作/陈旧/重复 seq/未 halted 均确定性拒绝且不影响运行 VM；QEMU 控制/状态区不映射任何 guest stage-2；EL2 不含看门狗/健康策略/自动重启。
- [x] AOU-009/EVID-NO-WATCHDOG 更正（Phase 1 生产致命出口为平台整机复位，EL2 无主动看门狗/自动恢复；安全机制归平台/AoU）、新增批次 7 AOU/EVID 条目；需求 E1 与 traceability 报告同步。
- [x] 既有场景回归（含 `qemu-4vm-irq`、`qemu-4vm-full`、`qemu-4vm-smmu-audit-reject`、virtio/service-fault-isolation 等）与 `make check` PASS；CI 场景登记与 `doc/user/scenarios.md`、`check-rename` 同步。
- [ ] Phase 2 残留：安全岛真实物理传输（mailbox+共享内存+SPI / SCMI / EL3 转发）与命令源可信性/控制区完整性证据、FTTI/时序/安全手册、重启后服务 VM 后端恢复与审计（本批仅复位重建与设备队列/状态清理）；EL2 不内建看门狗/自动恢复策略。
- [ ] Phase 2 残留：SMMU owner 复位依赖同一 program-then-lock 五步与 ID 快照复核；真板需补 SMMU 失败处置/回退路径与内存别名/secure 通道证据。
