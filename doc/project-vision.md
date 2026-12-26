<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# 项目愿景：Murus——车载 Rust Type-1 Hypervisor
> 本文由 2026-11-18 立项讨论整理，记录项目的定位、动机、差异化与路线。技术决策详见
[ADR](./architecture-decisions.md)，领域背景详见
[生态分散分析](./hypervisor-ecosystem-fragmentation.md) 与
[认证分析](./functional-safety-certification.md)。项目名与许可证（Murus，Apache-2.0）已定稿，见 ADR-011。
>

## 一句话定位
**一个面向车载 ARM 平台的 Rust Type-1 Hypervisor 框架，把"安全认证证据管线"作为与代码同等地位的一等公民交付。**

## 背景与动机
1. **生态分散是结构性的**：硬件耦合、按配置取证、价值链卡位导致车载 Hypervisor 方案百花齐放——这既是项目存在的背景，也是机会：接口层（virtio/AVP 规范）正在收敛，实现层长期分散。
2. **认证成本的结构性机会**：认证成本大头在证据生成，而证据有"实证"与"构造"两种形态。Rust 类型系统把内存安全证据从实证变为构造，是成本结构的质变；Ferrocene 提供了经鉴定的工具链路径。
3. **研究空白**：Rust 写虚拟化栈已有成熟先例（crosvm、Cloud Hypervisor、Firecracker）；裸机 ARM Type-1 的 Rust Hypervisor 也有先例（北航 Rust-Shyper，openEuler 开源，支持 RK3588S），但其定位是嵌入式可靠性（VM 迁移/热更新），**尚无项目把车载认证证据管线作为一等公民与 Rust ARM Type-1 Hypervisor 一起交付**——Gunyah（C 实现）是车载定位最近的参照，Rust-Shyper 是技术路线最近的参照。
4. **商业现实**：Hypervisor 认证需求分层（安全域控要 ASIL-D 证据，座舱域 QM/ASIL-B），SEooC 假设验证普遍流于形式——一个把"假设验证工具"内建的项目有真实商业落点。

## 目标
| 维度 | 目标 |
| --- | --- |
| 安全 | 静态分区 + 免干扰论证可行；核心 TCB 1–2 万行；certification-ready 证据包（追踪、覆盖率、故障注入、安全手册骨架） |
| 性能 | 可测量的确定性指标：VM exit < 1–2 μs、中断注入 < 1 μs、冷启动 < 100 ms、干扰抖动有固定预算 |
| 可移植 | 声明式配置 + platform crate + 配置验证器的三件套模式，QEMU 先行、真板后行 |
| 开源 | 生态友好许可证、LTS 冻结分支、fork-and-certify 为预期使用方式 |


## 差异化：凭什么是这个项目
不是"第 N+1 个 Hypervisor"，而是三个没有同时存在过的东西的组合：

1. **证据管线一等公民**：需求追踪框架（需求 ID 嵌入测试名自动生成追踪矩阵）、MC/DC 就绪的覆盖率管线、故障注入框架——采纳者 fork 后可直接进入认证流程，而非从零搭建证据体系；
2. **AVP 规范对齐**：设备接口以 SOAFEE/GENIVI Automotive Virtual Platform Specification 为合同，接入行业收敛趋势；
3. **Rust + Ferrocene 子集**：从第一天为认证而写，而不是事后补救。

判断标准：两年后，一个 OEM 认证团队拿到本仓库，能否说"比从零自研省 40% 的认证准备成本"。能，则项目成立。

## 定位说明：大件设备都直通了，Hypervisor 还有什么用？
对一个高频疑问的预先回答。直通清单（DC→仪表、GPU→Android、NPU/DSP→ADAS、传感器→ADAS）看似架空了 Hypervisor，实则相反：

1. **直通放行的只是外设**。CPU 时间、内存空间、中断投递永远无法直通——它们是 Hypervisor 的专属领地，也是隔离的三支柱；
2. **静态分区 Hypervisor 的本质是"默认拒绝 + 例外放行"**：直通是例外清单，其余一切访问（跨 VM 内存、未授权 MMIO、越界 DMA）被 stage-2 与 SMMU 硬件拒绝。Hypervisor 的稳态工作是"执行这些缺席"；
3. **免干扰论证是第一理由**：QM guest 的任意失效不得延迟、阻塞或破坏安全 guest——这条命题靠硬件强制隔离证明，直通不削弱它，反而缩小了 TCB 论证面（设备复杂度被挡在核心之外）；
4. **Hypervisor 的生意是"整合"**：把仪表 MCU、IVI SoC、ADAS 域控等多个物理盒子整合进一颗 SoC，同时保留物理分离时代的隔离强度——它替代的是"盒子之间的空气"。

结论：直通多不是 Hypervisor 的失职，而是其成熟形态——带宽路径绕过它（性能）、隔离边界由它独裁（安全）、TCB 因直通而缩小（可认证）。

## 非目标（明确不做）
动态调度、overcommit、live migration、多核负载均衡、x86 支持。违反任一即退出车载定位。

## 架构决策摘要
+ 分离内核 + 静态分区（ADR-001）；
+ 声明式配置 + platform crate + 配置验证器（ADR-002）；
+ SMMU 编程责任归特权服务 VM（program-then-lock，ADR-003，Phase 1 原型 → Phase 2 最终裁决，保留核心所有权回退）；
+ virtio-mmio + AVP 规范接口合同（ADR-004）；
+ Rust no_std + Ferrocene 子集 + 无 unwind 的 panic 策略 + unsafe 圈禁（ADR-005）；
+ certification-ready 定位 + LTS 分支（ADR-006）；
+ QEMU virt 先行（ADR-007）；
+ 范围纪律（ADR-008）；
+ 显示所有权与单屏合层：DC 直通仪表 VM + 硬件多平面合层 + 帧活性降级（ADR-009）；
+ 启动时序与早期显示：仪表关键路径不经过服务 VM + 分阶段显示（ADR-010）；
+ 项目名与许可证：Murus，Apache-2.0（ADR-011）。

## 路线图
| 阶段 | 内容 | 验收 |
| --- | --- | --- |
| Phase 0 机制原型 | QEMU 单核：EL2 启动、双 stub VM、stage-2、共享内存 IPC 桩、CI | 双 VM 轮转；手工 exit/注入延迟钩子（指示性、非基准） |
| Phase 1 QEMU 多核与参考形态（M1–M5） | SMP 支持（PSCI、每核 GIC、每核调度）；最小 vGIC/vTimer（guest 定时器注入）；QEMU 4-VM 参考配置（M5，按 RK3588S 8 核预算映射，见下表）；QM 边缘超配验证（5 vCPU on 4 核：TDM 预算正确性 + Linux guest 抖动测量）；Linux 服务 VM + virtio 转发链（guest 前端 → 核心转发 → 服务 VM 设备模拟后端）；SMMU program-then-lock 原型（M4，QEMU smmuv3；服务 VM 的宿主 NIC/blk/vsock 走 PCIe 并置于 SMMU 后，Phase 1 完成完整五步）；声明式配置格式 + 验证器 v1、platform crate 边界定稿 | QEMU 4-VM 跑通 + virtio 转发链可用 + SMMU 五步验证记录 + 边缘超配测量报告 + 配置验证器可拒绝非法配置 |
| Phase 2 RK3588S 真板 | platform-rk3588s crate（UART/GIC/SMMU/定时器/DC 子集）；EL2 启动链（TF-A/U-Boot）；真板 4-VM（仪表 stub、Linux 服务 VM、ADAS stub、Android 占位）；真板硬件后端（eMMC/网络）；直通实验（DC/GPU/NPU 分配）；性能实测（ADR-010 预算校准）；SMMU 归属定案 | 真板 4-VM + virtio 设备可用 + 性能报告 + 移植手册 |
| Phase 3 安全工具链 | 追踪框架、故障注入、覆盖率管线、安全手册骨架、Miri/Kani 覆盖 unsafe 核心的纯逻辑部分 | 干扰测量报告 + 证据包演示：覆盖一个示例需求到测试的全链路 |
| Phase 4 生态 | LTS 分支策略、AVP 符合性子集、文档与教程体系 | 至少一个外部 SoC port 能在 CI 中构建并通过冒烟测试；至少一个采纳者完成证据包试用（访谈/issue 记录） |


Phase 0/1 的任务提示词见
[prompt-phase0.md](./prompt-phase0.md) 与
[prompt-phase1.md](./prompt-phase1.md)。各阶段交付代码的 review 策略与方法见
[code-review-strategy.md](../../review/method/code-review-strategy.md)，执行工件（规则与日志）在与 murus 同级的
[review/](../../review/)。

### 4-VM 参考配置的核预算映射（Phase 1 固定参考配置，M5 验收）
| VM | vCPU | QEMU pCPU（4 核） | RK3588S pCPU（8 核） | 关键性 |
| --- | --- | --- | --- | --- |
| 仪表 VM | 1 | pCPU0 独占 | pCPU0 独占 | ASIL-B |
| ADAS VM | 1 | pCPU1 独占 | pCPU1–2 独占 | 混合 |
| 服务 VM | 1 | pCPU2 独占 | pCPU3 独占 | QM |
| Android VM | 2 | pCPU3 分时 | pCPU4–7 中 2 核分时 | QM |


说明：“5 vCPU on 4 核”指 Android VM 持有 2 vCPU、在 QEMU 的 1 个 pCPU 上分时（TDM 预算验证 + Linux guest 抖动测量）；安全 vCPU（仪表/ADAS）一律 1:1 绑定、永不参与分时。**验证占位**：Hypervisor 验证的是隔离与调度机制，guest 内容是黑盒——服务 VM、ADAS、Android 位置均使用 Linux 实例（服务 VM 本身即为 Linux；ADAS/Android 保持 vCPU 数/内存/绑定方式不变）；本开发机无 Android 构建环境，不要求真实 Android 用户态，性能与抖动数字标注“占位 guest 测得”，Phase 2 真板再以真实 guest 复核。

### Phase 1 五个里程碑（M1–M5，任务细节见 [prompt-phase1.md](./prompt-phase1.md)）
| 里程碑 | 目标 |
| --- | --- |
| M1 | 配置驱动多 VM（3 个 stub VM）+ 验证器 v1 + 细粒度 stage-2 + 虚拟 UART + FP/复位 |
| M2 | SMP + PSCI + 每核调度 + vGICv3/vTimer |
| M3 | ADAS Linux 替代 + 服务 VM Linux 基础 + virtio 转发链（宿主后端留 M4） |
| M4 | 服务 VM 宿主 PCIe 设备 + SMMU program-then-lock 完整五步（两阶段 shim） |
| M5 | 加入 Android Linux 替代（4-VM 固定参考配置）+ TDM 边缘超配 + platform trait 冻结 |

### 粗略工作量/前置条件（经验估计，非承诺）
| 阶段 | 人员 | 工作量 | 前置条件 |
| --- | --- | --- | --- |
| Phase 0 | 1 名有经验工程师 | 6–10 周 | 本文件与 prompt-phase0 定稿、rust-toolchain 锁定 1.99.1 |
| Phase 1 | 2 名工程师 | 4–6 个月 | Phase 0 验收；按 M1–M5 五个里程碑推进（M3 Linux/virtio、M4 SMMU/PCIe、M5 4-VM/TDM） |
| Phase 2 | 2–3 名工程师 | 9–12 个月 + 硬件 | Phase 1 验收；RK3588S 板与 vendor BSP |
| Phase 3 | 1–2 名 + 0.2–0.5 功能安全工程师 | 6–12 个月 | Phase 2 架构定型；认证本身需采纳者主导 |
| Phase 4 | 生态，不可按工程排期 | 持续 | 采纳者/外部 SoC port/LTS 维护 |


## 风险清单（按杀伤力排序）
1. 适配框架抽象过度 → 核心膨胀（对策：ADR-002 三件套）；
2. 卡在某块真板的 undocumented errata（对策：QEMU 先行 + Phase 2 显式预算）；
3. 范围蔓延（对策：ADR-008 + 每阶段验收标准）；
4. 无采纳者 → 维护动力枯竭（对策：Phase 2 即交付证据包，把价值前置）；
5. 使用了日后无法认证的 Rust 特性（对策：ADR-005，第一天遵守 Ferrocene 子集）。

## 参考项目
+ **Gunyah**（高通）：ARM64 Type-1 结构、资源管理 VM 概念、virtio 支持——架构参照（非代码）；
+ **Jailhouse**（西门子）：配置驱动的静态分区哲学；
+ **seL4**：最小 hypercall 面、capability 模型、验证思维；
+ **NOVA**（Steinberg）：微 Hypervisor 的最小化设计；
+ **Xen ARM / ACRN**：平台移植结构与车载场景覆盖的对照；
+ **Rust-Shyper**（北航/openEuler，MulanPSL-2.0）：Rust 裸机 ARM Type-1 的最近同侪——Rust 语言、特权 VM（MVM）模式、virtio 设备与 GIC 直通均可对照；官方支持 ROC-RK3588S-PC（与本项目 Phase 2 目标平台一致，其平台手册可直接参考）；其 VM 迁移/热更新等动态机制与核心内模拟设备路线与 Murus 的静态分区哲学相反，是定位差异的活样本；
+ **crosvm / Cloud Hypervisor / Firecracker**：Rust 虚拟化栈的工程实践与 virtio 设备实现。

## Phase 2 定案项（硬件核验门）
> 以下各项的架构决策均已作出，仅待 Phase 2 真板实测确认——不是开放设计问题。
>

1. ADR-003 SMMU 编程责任归属：已裁决为 Phase 1 服务 VM 原型 + Phase 2 真板最终裁决（回退：核心所有权）；
2. ADR-009 平台依赖核验：核验 RK3588S VOP3 多平面能力（Phase 2）；SA-009-1 失效处置已定——若 DC 无法做 SMMU 细粒度 DMA 限制，回退「静态 DC 配置归 Hypervisor」（已采纳，2026-11-25）；
3. ADR-010 SMMU 启动方案：优先 B/C，Phase 2 实测定案；
4. 仪表 OS 选型：Zephyr+LVGL / 自研 Rust 最小栈 / ASIL-B Linux 兜底，Phase 2 视 SoC 厂商安全显示 SDK 定案。

## 2026-12-24 追加更正（ASIL-D 目标）

- 本节保留上述原 ASIL-B 方案与历史记录，不改写原文；当前口径以 ADR-017 为准。
- 4-VM 参考配置的 `primacy`（原“仪表 VM”）安全目标自 2026-12-24 起为 **ASIL-D**（安全目标，非认证状态）；原表中“仪表 VM ASIL-B”与“ASIL-B Linux 兜底候选”均作为历史方案保留，需在 ASIL-D 目标下由集成方重新评估。
- 仪表 OS/显示栈选型属于集成方事项，不是 Murus 范围；Murus 提供 ASIL-D 目标所需的虚拟化准入不变量，而不是替集成方选定 OS 或完成认证。
- 具体不变量与批次登记见 ADR-017 与 [`phase2-preflight.md`](./phase2-preflight.md)。

