<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# ADR-017：ASIL-D 仪表准入的虚拟化不变量（草案）
> 草案（2026-12-24）：编号取 ADR-017（ADR-016 已被 2026-12-22 重构批次 4「双串口夹具/单 UART 目标形态」占用）。合入 `doc/architecture-decisions.md` 时删去本草案说明行。  
交接草案：本文件随 2026-12-22 重构交接包保存在 `doc/refactor-2026-12-22/`，合入 ADR-017 后仅作历史记录，不具规范效力（长期规范以 `doc/architecture-decisions.md` 为准）。  
落点：`doc/architecture-decisions.md`（由开发机侧在批次 5 合入；合入时只取正文，不带本页头部草案/交接说明与指向交接包的链接）。
>

## ADR-017：ASIL-D 仪表准入的虚拟化不变量（2026-12）
+ **背景**：2026-12-24 起，4-VM 参考配置中 `primacy`（仪表位）的安全目标由 ASIL-B 提升为 ASIL-D（`doc/project-vision.md` 4-VM 表）。Murus 是面向车载 ARM 的 Type-1 静态分区 Hypervisor；其职责边界仅在于**虚拟化设计不阻碍 ASIL-D 仪表**，仪表 OS/显示栈的认证选型属于集成方决策，不在本 ADR 范围。ASIL-D 仪表能否准入，取决于一组虚拟化不变量是否被架构硬性保障；本项目要求在 Phase 1 的 QEMU 工作形态内即可验证这些不变量，避免 Phase 2 真板阶段出现结构性返工。ADR-006（不宣称 ASIL 认证）不变：本 ADR 定义的是"不阻碍"的设计门槛，不是认证结论。
+ **决定**：
    1. 下列不变量是 `primacy`（及任何安全 VM）的准入前提，分两级：**Phase 1 QEMU 级（结构不变量，必须可验证）** 与 **Phase 2 真板证据门（不属 Phase 1 QEMU 判定）**。后续任何变更不得回退已成立者。
    2. Phase 1 QEMU 级不变量：

| ID | 不变量 | 验证方式 | 现状（2026-12） |
| --- | --- | --- | --- |
| INV-1 | **时间独占**：安全 VM 的 vCPU 1:1 绑定 pCPU，永不进入 TDM 槽 | 配置校验器拒绝安全 vCPU 入 TDM 槽；`qemu-4vm-tdm*` 回归断言 | 已满足（AOU-027） |
| INV-2 | **内存隔离**：每 VM 独立 stage-2；除 `[[ipc]]`/virtio 共享页等显式声明区外无跨 VM 共享可写映射；越权访问确定性故障终止 | stage-2 fault 注入场景；配置校验；共享区仅按声明生成 | 已满足 |
| INV-3 | **配置静态可审计**：全部资源来自构建期配置，运行时核心无 TOML/DTB 解析；启动打印配置哈希；非法配置启动前拒绝 | 配置验证器负向单测；启动日志 | 已满足 |
| INV-4 | **DMA 路径受控**：安全 VM 的安全相关设备不得经服务 VM 的 virtio 后端；直通设备的 DMA 必须受 SMMU stage-2 约束，且在其流表锁定前不得启用 | Phase 1 QEMU：`primacy` 不映射/不编程 SMMU MMIO、不依赖直通 DMA、启动路径不经 `service`；Phase 2：ADR-010 方案 B/C 定案，排除 A（bypass） | QEMU 级设计已满足（ADR-004/007/009/010）；真板待验 |
| INV-5 | **启动自包含**：`primacy` 先于 `service` 启动、不等待任何 VM 就绪；`service` 未就绪/停机不影响 `primacy` | 启动偏序断言；`qemu-4vm-service-fault-isolation` 场景 | 已满足（ADR-010） |
| INV-6 | **失效出口确定**：EL2 自身失效（panic/abort、嵌套/意外 EL2 异常、SMMU 审计失败等）记录证据后按平台出口策略确定性进入安全态（生产构建经 `platform_exit(status!=0)` 走 PSCI `SYSTEM_RESET` 整机复位，`test-run` 走 semihosting 退出；不得 panic 后继续执行）；guest 侧同步故障只遏制故障 VM；Phase 1 不自动重启 VM、无 EL2 主动看门狗（外部安全机制联动归平台/AoU） | `qemu-4vm-nested-el2-fault` 场景；代码审查；`AOU-009`/`EVID-NO-WATCHDOG` 按实现追加更正 | 机制已满足；文档口径待批次 7 对齐：`AOU-009` 原“panic 后 wfi 停机”为 Phase 0 描述，Phase 1 生产出口为平台整机复位，`EVID-NO-WATCHDOG` 回填“EL2 无主动看门狗，依赖平台/外部安全机制” |
| INV-7 | **中断语义可界**：安全 VM 的虚拟中断优先级与抢占语义由 guest 可配置的 GIC 优先级与 `ICH_VMCR_EL2` 优先级掩码决定（取消注入点硬编码优先级），待注入队列按优先级出队且溢出可观测；通用 SPI/SGI 注入可用（SPI 按 `[[irq]]` 路由；SGI 经唯一新增 hypercall `HVC #6`，仅同 VM 内跨 vCPU 投递，per-vCPU 虚拟中断状态用静态池）；虚拟 UART RX 注入已有 `console_inject_rx` 仅核验 | 新增 `qemu-4vm-irq` 场景（路线 A：Linux 占位 + virtio-mmio，需 guest 工件，CI 归 `qemu-guest-scenarios`）：vGIC 优先级/抢占、通用 SPI 注入与跨 vCPU SGI 注入（`guest2` 2 vCPU@TDM 双向）断言，以事件顺序与状态（`ICC_IAR1` 顺序、LR 状态、维护中断/EOI 行为）可机判，不以 QEMU TCG 墙钟为判据 | **未满足**：`doc/phase2-preflight.md`「Phase 1 遗留/已知偏差」未勾选项（vGIC 优先级/抢占、SPI/SGI 注入；虚拟 UART 中断已有实现仅核验；完整嵌套/异常路径留 Phase 2）——纳入 Phase 1 收尾批次 6 补齐 |
| INV-8 | **产品路径一致**：安全 VM 的虚拟化逻辑与 QEMU 验证路径共享同一代码面；QEMU 专用分支不得绕过产品逻辑；QEMU 产品形态须能同时承载全部定义功能（不以“每个功能一个版本/配置”替代） | 代码审查；platform 边界检查；重构契约（2026-12-22 重构交接包，随仓库留档作历史记录，不构成长期规范）§1 第 5 条「最大代码面共享」与「产品形态完整性」；产品形态累积参考场景 `qemu-4vm-full`（同一 4-VM 配置/同一份 hypervisor 同时启用 4-VM/TDM + IPC + virtio + SMMU/PCIe + console；例外：批次 6 的 `qemu-4vm-irq` 使用独立配置 `qemu-4vm-irq.toml` 做中断不变量专项验证，不要求把其设备组合并入 `qemu-4vm-full`） | 已满足（重构契约固化；产品形态完整性由批次 5 的 `qemu-4vm-full` 累积场景验证，单一功能配置仅作定位/回归分解） |
| INV-9 | **异步故障单 VM 遏制**：guest 侧 SError/FIQ（及可归因于单个 VM 的未预期异常）确定性终止故障 VM（记录证据 + halted）并继续调度其它 VM，不得触发整机复位；EL2 自身/嵌套异常仍走 INV-6 的确定性安全出口 | `qemu-4vm-vm-fault-isolation`（真实 lower-EL 异常路径，不以代码审查替代）；受影响场景回归 | **未满足**：`boot.rs` 的 `lower_unexpected_handler` 当前打印后 `p.exit(3)`，生产构建触发整机 PSCI `SYSTEM_RESET`；由批次 7 补齐 |
| INV-10 | **复位/重建状态一致**：任何 VM 复位/重建路径（PSCI `SYSTEM_RESET`、外部重启命令、故障后重启）必须使目标 VM 的 EL2 维护状态一致清零/重建（partition、镜像/DTB、descriptor、上下文/vGIC/FP/`cntvoff`、IPC pending、virtio pending、console RX）；SMMU owner 还须清 `SMMU_LOCKED`/`SMMU_PROBE_DONE`/审计快照并重走 program-then-lock 五步（或确定性拒绝重启直到支持）；不得破坏其它 VM | `qemu-4vm-vm-restart`（含 SMMU owner 路径、外部命令与非法/陈旧命令）；主机单测；受影响场景回归 | **未满足**：`reset_vm` 零化 service 分区（含 m4 基线 `stream_table_base=0x6f000000`，批次 1 重排后的实际地址以当时配置/坐标表为准）却不重跑 shim/审计、不复位 `SMMU_LOCKED`/`SMMU_PROBE_DONE`、未清 IPC/virtio/console pending；由批次 7 补齐 |


3. **门禁与文档固化**：`doc/phase2-preflight.md` 增加「ASIL-D 仪表准入不变量」对照表并逐项登记检查结果（INV-7 从"Phase 2 前置"改列为"Phase 1 收尾批次 6"；INV-9/INV-10 与 ADR-018 外部重启接口列为"Phase 1 收尾批次 7"，并在 `qemu-4vm-vm-fault-isolation`/`qemu-4vm-vm-restart` 通过后登记证据）；`doc/architecture-freeze.md`、`doc/phase1-audit.md` 追加说明（不改写历史）；`doc/project-vision.md` 4-VM 表以**追加日期更正**方式注明 `primacy`（原“仪表 VM”）安全目标为 ASIL-D（安全目标、非认证状态；保留原文 ASIL-B 与历史称呼不改写），并注明仪表 OS 选型为集成方事项、非 Murus 范围；`doc/architecture-decisions.md` 中 ADR-009/ADR-010 的"仪表（ASIL-B）"表述只追加更正说明、不改写原文。
4. **INV-7 纳入 Phase 1 收尾的必做补项**，不并入 2026-12-22 的 1–5 重构批次（其契约是"重构入口/4-VM 通用形态/console/文档收口，不是开启新功能阶段"）；作为重构完成后的独立批次（06）实施，范围仅限 vGIC 优先级/抢占与通用 SPI/SGI 注入（含优先级来源取消对 `0xA0` 的硬编码并接入 guest GIC 优先级与 VPMR、待注入队列按优先级出队且溢出可观测、host SPI 转发记账泛化与 `[[irq]]` 目标 vCPU 语义、并补齐静态 per-vCPU 虚拟中断状态（编译期常量容量、不引入 alloc）；SGI 注入经唯一新增 hypercall `HVC #6`（仅同 VM 内跨 vCPU 投递，ABI/状态码见 06，验收须由 2 vCPU@TDM 的 `guest2` 双向覆盖）；`qemu-4vm-irq` 激励源为 Linux 占位载荷 + 至少两个 virtio-mmio 设备（不启用 PCIe/SMMU），需 guest 工件，CI 归 `qemu-guest-scenarios`；虚拟 UART RX 注入已有 `console_inject_rx`，仅核验不重做；需求/E1/AOU/证据/文档同步），不改调度/TDM 算法、不修改 `HVC #0`–`#5`、除 `HVC #6` 外不新建 hypercall、不改 SMMU 五步与 stage-2 规则。
5. **Phase 2 真板证据门**（不构成 Phase 1 QEMU 阻塞，但必须在 Phase 2 闭合）：真板 SMMU 攻击面枚举与锁定窗口裁决；EL2 WCET 与中断延迟真板实测（QEMU TCG 仅指示，AOU-028）；DC 直通/合层与 SA-009-1..3 验证；平台安全机制（watchdog/RAS/复位）与安全手册；安全岛真实传输接口（mailbox/共享内存+SPI 或 SCMI/EL3 转发）、安全岛决策/认证/FTTI 与自动恢复策略；正式的安全概念/HARA/FMEA/FTA 不在本 ADR 内。
6. **INV-9/INV-10 与外部安全岛重启命令接口纳入 Phase 1 收尾的必做补项（批次 7）**：恢复由平台/集成方或安全岛决定，Murus 不实现安全岛决策/看门狗/自动重启策略；但单 VM 重启入口必须在 hypervisor 侧——除已有 guest 自复位 PSCI `SYSTEM_RESET` 外，按 ADR-018 以**平台事件通道**（`Platform` trait EVOLUTION 扩展，不新增 guest hypercall）接收外部安全岛/平台的单 VM 重启命令，经校验后调用与 INV-10 一致的重建路径，并向平台发布 VM 故障/停机/重启状态供安全岛决策；Phase 1 在 QEMU 上以平台夹具验证共享 EL2 路径，真板传输与安全岛事项留 Phase 2。批次 7 同时补齐 INV-9（guest 侧 SError/FIQ 仅遏制故障 VM，不整机复位）、INV-10（`reset_vm` 状态清除与 SMMU owner 重建一致性）与 `qemu-4vm-vm-fault-isolation`/`qemu-4vm-vm-restart` 场景，不改调度/TDM 算法与 SMMU 五步顺序（仅允许复位后按原顺序重建）、不修改 `HVC #0`–`#5` 与批次 6 的 `HVC #6`；详见 2026-12-22 重构交接包中的批次 7 子提示词（故障遏制、复位一致性与外部重启接口，历史记录）与 ADR-018 草案。
+ **后果**：
    - 正面：Phase 1 QEMU 成为"对 ASIL-D 仪表结构不阻碍"的可验证基线，真板阶段只剩平台/时序证据，不出现架构返工；不变量可由配置校验、场景断言与门禁机判，不依赖人工记忆。
    - 代价：补齐 INV-7 是对已冻结 vGICv3 语义的增量（`ICH_LR` 优先级/抢占位、维护中断与注入路径、通用 SPI/SGI 注入、唯一新增 hypercall `HVC #6` 与静态 per-vCPU 虚拟中断状态），需同步需求 ID/E1/AOU/证据与文档；批次 7 补齐 INV-9/INV-10 与 ADR-018 平台事件通道需按平台 trait EVOLUTION 规则演进并同步 `platform-trait-freeze.md`、复位依赖的资源清理与 QEMU 夹具；`doc/phase2-preflight.md` 未勾选项需拆分（INV-7 归批次 6，INV-9/INV-10 与外部重启接口归批次 7，其余留 Phase 2）；仪表 OS 选型从 Murus 事项中除名。
    - ASIL-D 的系统性证据（MC/DC、独立性 I3、工具鉴定、Ferrocene `core` 子集仅认证到 ASIL-B 等）仍是后续事项，本 ADR 不代替之。
+ **备选**：
    - 只在 Phase 2 前置清单里记录不变量——太晚，结构性约束在真板才暴露需返工；不采用。
    - 把"仪表 OS/显示栈需换 ASIL-D 候选"也写进本 ADR——越出 Murus 职责，不采用（仅在 `doc/project-vision.md` 标注归属）。
    - 把不变量合并进 ADR-006/009/010——会改写历史 ADR 的理由段落，违反文档纪律；不采用（历史 ADR 只追加更正）。
+ **证据**：`doc/project-vision.md`（4-VM 表，2026-12-24 更正）、`doc/architecture-decisions.md`（ADR-004/006/008/009/010 追加说明）、`doc/architecture-freeze.md`（已冻结「SMP 与固定绑定…安全 vCPU 不进入 TDM」）、`doc/phase2-preflight.md`（「Phase 2 前置清单」「ASIL-D 仪表准入不变量」「Phase 1 遗留/已知偏差」）、`doc/aou-assumptions.md`（AOU-027/028/009/017）、重构契约（2026-12-22 重构交接包，历史记录，不构成长期规范）§1 第 5 条/§2.1、ADR-018 草案（外部安全岛重启命令接口）与批次 7 子提示词（故障遏制、复位一致性与外部重启接口）。

