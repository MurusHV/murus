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
- [ ] vGIC 优先级/抢占、SPI/SGI 注入、虚拟 UART 中断、完整嵌套/异常路径。
- [ ] M4 QEMU PCIe 宿主设备（NIC/blk/vsock）完整端到端与宿主通信的复核；QEMU SMMU 模型仅功能子集。
- [ ] 自动化需求追踪报告的覆盖口径扩展（当前仅 `# Examples` 公共项；Phase 2 补模块级需求/单元测试映射）。
- [ ] QEMU 固定版本与夜间 CI 的长期维护策略（当前 CI 记录/使用系统包，真板之前继续固定 11.1.3 语义）。

## 里程碑配置与继承

- [x] Phase 1 的 `m3`/`m4`/`m5` 配置是独立验收夹具：`m5.toml`（4 VM、5 vCPU、TDM）不继承 `m4.toml` 的 SMMU/PCIe host 设备，避免提前固化 Phase 2 真板组合；M4 与 M5 分别由 `test-smmu-pcie`/`test-4vm` 覆盖。
- [ ] Phase 2 新增**累积参考配置**：SMMU/PCIe 宿主设备 + 4-VM/TDM + 真板平台同时启用；在此之前不要把 M5 配置误当作完整量产组合。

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
