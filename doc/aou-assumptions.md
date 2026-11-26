# AoU 假设清单（Assumption of Use，aou-assumptions.md）

本文档记录 Murus 对**环境 / 硬件**的承诺（Assumptions of Use，简称 AoU）。这些假设针对**外部环境**而非内部设计，Phase 1+ 的代码演进不会影响其稳定性，因此构成「稳定层」证据，Phase 0 一次建立、后续不重写。

每条假设预留 **证据 ID** 字段——该 ID 指向验证该假设的证据（测试用例、QEMU 实测、规范条文），Phase 1 架构定型后再回填；Phase 0 先记录假设本身与「为什么成立」。

---

## AOU-001 启动异常级别（EL2 首个启动并独占 stage-2 控制）

**假设**：CPU 复位后以 EL2 进入 hypervisor 入口；hypervisor 是系统中**唯一**配置 stage-2 翻译（VTCR_EL2 / VTTBR_EL2 / HCR_EL2）的软件，且在整个运行期独占该控制权。

**为什么成立**：Type-1 hypervisor 的定义前提；QEMU 侧由 `-machine virt,virtualization=on -cpu cortex-a72` 保证 CPU 复位在 EL2（已用入口 `CurrentEL` 自检验证，见 [NOTES.md](../NOTES.md)）。

**证据 ID**：`EVID-EL2-ENTRY`（Phase 1 回填）

---

## AOU-002 QEMU virt 硬件前提

**假设**：运行平台为 QEMU `virt` 机型，硬件拓扑满足：

* GIC 版本为 **GICv3**（`gic-version=3`），且 distributor / redistributor 地址分别为 `0x08000000` / `0x080A0000`；
* GIC 处于**单安全状态**（`GICD_CTLR.DS = 1`），group1 中断按非安全 group1 投递为 IRQ；
* EL2 物理定时器 `CNTHP` 对应 PPI **26**。

**为什么成立**：Phase 0 已实测（`info mtree` + DTB + 定时器中断正常送达），地址与中断号均已验证，见 [NOTES.md](../NOTES.md)。

**证据 ID**：`EVID-QEMU-VIRT-GIC`（Phase 1 回填）

---

## AOU-003 无硬件 errata 假设

**假设**：Phase 0 依赖的 ARM 架构特性（EL2、stage-2 翻译、GICv3 物理侧、EL2 物理定时器）在目标硬件上**无影响正确性的 errata**；不实现任何 errata 规避逻辑。

**为什么成立**：Phase 0 仅验证架构可行性，目标是 generic ARMv8-A 基线（`-C target-cpu` 不设，见 [ferrocene-certified-subset.md](./ferrocene-certified-subset.md) §3.4）；errata 规避属真板移植阶段，列入 Phase 1+。

**证据 ID**：`EVID-NO-ERRATA`（Phase 1 回填）

---

## AOU-004 单核执行（无 SMP）

**假设**：Phase 0 只有一个 CPU（CPU0）参与执行；GIC 只初始化 CPU0 的 redistributor；不存在跨核同步问题。

**为什么成立**：QEMU `-machine virt` 默认单核（未加 `-smp`），Phase 0 明确不做 SMP（见 [prompt-phase0.md](./prompt-phase0.md) 非目标清单）。

**证据 ID**：`EVID-SINGLE-CPU`（Phase 1 回填）

---

## AOU-005 物理内存布局

**假设**：RAM 基址 `0x40000000`、大小 2GB；`0x50000000`（VM0）与 `0x60000000`（VM1）各 256MB 分区落在真实 RAM 内且无空洞；分区与 hypervisor 镜像（`0x40080000`）不重叠。

**为什么成立**：QEMU `-m 2G` 的 virt 机型 RAM 从 `0x40000000` 起连续 2GB（`info mtree` 已确认）；链接脚本与内存常量据此排布。

**证据 ID**：`EVID-MEM-LAYOUT`（Phase 1 回填）

---

## AOU-006 定时器频率

**假设**：`CNTFRQ_EL0` 报告正确的物理计数器频率（QEMU virt 为 62.5 MHz）；1ms 时间片 = `CNTFRQ / 1000` 个 tick，据此重装 `CNTHP_TVAL_EL2`。

**为什么成立**：Phase 0 已实测 `CNTFRQ_EL0 = 0x03b9aca0`（62.5 MHz），定时器按 1ms 周期正常到期并投递中断。

**证据 ID**：`EVID-CNTFRQ`（Phase 1 回填）

---

## AOU-007 guest stub 不使用 FP/SIMD

**假设**：Phase 0 的两个 guest（bare-metal EL1 stub）**不使用** FP/SIMD 指令，因此 hypervisor 在上下文切换时**不保存/恢复**客户机 FP/SIMD 状态（V0–V31、FPCR、FPSR）。

**为什么成立**：guest stub 是纯整数的汇编死循环（计数器递增）；Phase 1 接 Linux/Android guest 时此假设**失效**，必须补 FP/SIMD 保存/恢复（或用 `CPTR_EL2.TFP` 策略），见 [prompt-phase0.md](./prompt-phase0.md) §虚拟化核心第 4 条。

**证据 ID**：`EVID-GUEST-NOFP`（Phase 1 回填；届时此假设将退役并被新的 FP 处理需求取代）

---

## AOU-008 semihosting 可用于确定性退出

**假设**：运行环境提供 semihosting 接口，hypervisor 通过 `SYS_EXIT`（`hlt #0xf000`）能让 QEMU 以 guest 退出码结束进程，作为 CI 确定性退出的机制。

**为什么成立**：QEMU 的 `-semihosting-config enable=on,target=native`（或 `-semihosting`）实现该接口；Phase 0 已实测 `make test-run` 退出码 0。

**证据 ID**：`EVID-SEMIHOSTING`（Phase 1 回填）

---

## AOU-009 无外部 watchdog（Phase 0）

**假设**：Phase 0 的 hypervisor 没有外部看门狗监控；panic 时进入「记录状态 + 安全停机（wfi 死循环）」，不依赖外部复位恢复。

**为什么成立**：车载平台通常有外部 watchdog，但 QEMU 环境没有；本假设记录「外部 watchdog 缺席」这一环境事实，其对应的安全停机策略（panic handler）在 Phase 0 即为最终形态。真板移植时需重新评估。

**证据 ID**：`EVID-NO-WATCHDOG`（Phase 1 回填）

---

## 维护约定

* 新增「对环境/硬件的承诺」时，追加新的 `AOU-xxx` 条目；改动既有假设时，**标记 retired 并保留历史**（规则同 [`requirements.md`](./requirements.md) §3 需求状态机）。
* 每条假设的「证据 ID」字段在 Phase 1 证据体系建立后回填，Phase 0 只保证「为什么成立」这一推理成立。
