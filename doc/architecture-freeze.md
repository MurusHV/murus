<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# Phase 1 架构定型声明

本声明记录 Phase 1（M1–M5）末已经冻结的机制、保留到 Phase 2 实测的项目，以及当前已知偏差。详细设计、FMEA/FTA 与完整测试规格按 prompt-phase1 的文档计划在 Phase 2 初完成。

## 已冻结

- **静态分区与配置驱动**：VM/分区/中断/virtio/MMIO/TDM/启动组全部由构建期配置生成；运行时核心无 TOML/DTB 解析器，配置哈希在启动日志打印；非法配置在启动前以稳定错误码拒绝。
- **SMP 与固定绑定**：pCPU 固定绑定；pCPU0–2 上 primacy/service/guest1 各独占一核；pCPU3 上 guest2 的 2 个 vCPU 按静态 TDM 预算轮转；primacy 不进入 TDM。
- **vGICv3/vTimer**：`ICH_LR` 虚拟中断注入、维护中断 PPI 25、溢出 `PendingQueue`、`CNTVOFF` 偏移模型与虚拟定时器 PPI 27；guest CPU 接口寄存器模拟。
- **Linux guest 平台**：host 构建期生成 DTB（const 数据）；GICD/GICR MMIO 模拟；PL011、PSCI、定时器；Linux 6.18.68 占位镜像。
- **通用 IPC**：`[[ipc]]` 静态单向共享通道（8 KiB）+ `HVC #4` doorbell；EL2 只校验 sender capability/目标状态并合并 pending 虚拟 IRQ，不解析 payload；见 AOU-030、ADR-013、`make test SCENARIO=qemu-4vm-ipc`。
- **交互式 console**：Phase 1 延伸的平台级可选能力，EL2 mux 负责焦点/日志暂停/可配置 escape 前缀；QEMU `qemu-4vm-console` 使用双串口（UART0 完整日志、UART1 焦点控制台），`qemu-4vm-single-uart` 验证单物理 UART 目标形态（EL2 日志与带标签 VM 日志共享单通道、静态有界 TX 环）。默认前缀 `Ctrl-A`，可经 `[hypervisor] console_escape` 或 `CONSOLE_ESCAPE` 覆盖；4-VM 通用名从配置读取。见 ADR-015、ADR-016。
- **virtio-mmio 转发边界**：核心只做寄存器页写陷阱转发、原始写应用与服务 mailbox 通知，不解析 feature/queue 语义；virtqueue 共享内存直通；blk/net/vsock 设备子集；共享页 owner 只读、服务 VM 可写 canonical、alias 只读；越权/停机 drop 语义经 SA-004 验证。
- **SMMU program-then-lock（Phase 1 QEMU 级）**：五步在 QEMU SMMUv3 模型上执行，服务 VM 两阶段（无中断 EL1 shim → 核心审计/锁定 → Linux）；不声称真板攻击面结论。
- **TDM**：M1 最小格式与 M5 测量共用；静态预算、`CNTPCT_EL0` 记录、报告脚本；M5 报告见 [m5-tdm-report.md](./m5-tdm-report.md)。
- **platform trait**：`platform-trait-1.3.0`，签名/语义/版本见 [platform-trait-freeze.md](./platform-trait-freeze.md)，反向依赖检查 CI 化。1.1.0 的交互 console 方法、1.2.0 的 `console_output_dropped` 与 1.3.0 的外部单 VM 重启/状态发布方法（`poll_platform_command`/`publish_vm_state`/`wait_for_idle`）均为默认实现，旧平台无需迁移。
- **安全/需求证据链**：E1 覆盖表、unsafe 落点清单、fp-audit 零命中、AOU/ADR/NOTES/CHANGELOG、需求追踪报告。

## 批次 6 追加说明（2026-12-27，INV-7 中断语义）

- vGIC 注入优先级从目标 vCPU 的 guest GIC 优先级寄存器读取（未实现位 `0xA0`），待注入队列按优先级出队并保留溢出计数；per-vCPU 虚拟中断状态为编译期静态池，不引入动态分配。
- 通用 SPI 注入按 `[[irq]]` 路由的 `vm`/`vcpu` 投递并按目标 vCPU 检查使能；同 VM 跨 vCPU SGI 仅经唯一新增 `HVC #6`（ABI/状态码见 AOU-032），`HVC #0`–`#5`、IPC ring 布局、调度/TDM 算法、SMMU 五步、stage-2 规则、FP 策略与 virtio 转发语义不变。
- 新增专项场景 `qemu-4vm-irq`（路线 A：Linux 占位 + virtio-mmio，4 个 Linux 占位，`guest2` 2 vCPU@TDM，不启用 `[pcie]/[smmu]/[shim]`）；该场景使用独立配置，`qemu-4vm-full` 的产品形态累积职责不变。证据见 `docs/murus-refactor/run/06-report.md`。

## 已知偏差（已在 AOU/ADR 记录）

- **FP/SIMD**：guest 直通；M4 静态 1:1 绑定直接放行（AOU-019），M5 TDM vCPU 分时由 EL1 helper 保存/恢复 `q0–q31`/`FPCR`/`FPSR`（AOU-029）。`fp-audit` 仍要求 EL2 自身 0 条 FP/SIMD 指令。
- **virtio 寄存器语义**：owner 读写全部触发 EL2，EL2 只转发原始寄存器写并通过服务 mailbox 通知服务 VM；feature/queue/每队列视图语义由服务 VM 维护（ADR-004 的 M3 实现偏差已消除）。
- **QEMU TCG 时间**：TDM/中断延迟数字只作指示性测量，见 M5 报告；不作为真板实时性结论。
- **gdb 测试**：本机 gdb 环境如受影响，按 `doc/user/troubleshooting.md` 检查；标准入口为 `make test SCENARIO=qemu-4vm-stage2-fault` 与 `make test SCENARIO=qemu-4vm-nested-el2-fault`，CI 使用 Linux runner 并保留门禁。
- **里程碑配置不累积**：M4 的 SMMU/PCIe host 设备与 M5 的 4-VM/TDM 是各自验收夹具，`qemu-4vm.toml` 不继承 M4 设备；批次 5 新增 QEMU 产品形态累积参考场景 `qemu-4vm-full.toml`（4-VM + TDM + IPC + virtio + SMMU/PCIe + console）；真板累积参考配置留 Phase 2（见 `phase2-preflight.md`）。

## 保留至 Phase 2

- RK3588S 真板移植、SMMU 真板攻击面/别名/EL3 通道枚举、真实车机用户态集成（primacy/guest1/guest2；原角色口径见 ADR-009/010 的 2026-12-24 更正）、GICv4/ITS、性能基准、真实 guest 抖动复核。
- SMMU 真板最终裁决与核心所有权回退验证。
- 真板上的 TDM/中断时延与安全手册、HARA/TARA。

## 相关文档

- [requirements.md](./requirements.md) — 需求规范/E1
- [aou-assumptions.md](./aou-assumptions.md) — 假设及 retired
- [architecture-decisions.md](./architecture-decisions.md) — ADR-001..017（含 ASIL-D 仪表准入不变量与 Phase 1 交互 console/单 UART 目标形态）
- [NOTES.md](../NOTES.md) — Phase 1 实测结论
- [platform-trait-freeze.md](./platform-trait-freeze.md) — 冻结 trait
- [m5-tdm-report.md](./m5-tdm-report.md) — 超配测量
- [traceability-report.md](./traceability-report.md) — 需求追踪矩阵
