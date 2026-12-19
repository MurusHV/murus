<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# AoU 假设清单（Assumption of Use，aou-assumptions.md）

本文档记录 Murus 对**环境 / 硬件**的承诺（Assumptions of Use，简称 AoU）。这些假设针对**外部环境**而非内部设计，Phase 1+ 的代码演进不会影响其稳定性，因此构成「稳定层」证据，Phase 0 一次建立、后续不重写。

每条假设预留 **证据 ID** 字段——该 ID 指向验证该假设的证据（测试用例、QEMU 实测、规范条文），Phase 1 架构定型后再回填；Phase 0 先记录假设本身与「为什么成立」。

---

## AOU-001 启动异常级别（EL2 首个启动并独占 stage-2 控制）

**假设**：CPU 复位后以 EL2 进入 hypervisor 入口；hypervisor 是系统中**唯一**配置 stage-2 翻译（VTCR_EL2 / VTTBR_EL2 / HCR_EL2）的软件，且在整个运行期独占该控制权。

**为什么成立**：Type-1 hypervisor 的定义前提；QEMU 侧由 `-machine virt,virtualization=on -cpu cortex-a72` 保证 CPU 复位在 EL2（已用入口 `CurrentEL` 自检验证，见 [NOTES.md](../NOTES.md)）。

> 修正记录：入口自检的**非 EL2 报错分支**此前有缺陷（`b.ne not_el2` 早于栈指针设置，sp=0 时 `murus_early_abort` 入栈回绕崩溃）；现已把栈设置移到 CurrentEL 自检之前（`arch/boot.rs`），非 EL2 分支才真正可用。

**证据 ID**：`EVID-EL2-ENTRY`（Phase 1 回填）

---

## AOU-002 QEMU virt 硬件前提

**假设**：运行平台为 QEMU `virt` 机型，硬件拓扑满足：

* GIC 版本为 **GICv3**（`gic-version=3`），且 distributor / redistributor 地址分别为 `0x08000000` / `0x080A0000`；
* GIC 处于**单安全状态**（`GICD_CTLR.DS = 1`），group1 中断按非安全 group1 投递为 IRQ；
* EL2 物理定时器 `CNTHP` 对应 PPI **26**。

**为什么成立**：Phase 0 已实测（`info mtree` + DTB + 定时器中断正常送达），地址与中断号均已验证，见 [NOTES.md](../NOTES.md)。

> 真板移植提醒：`CNTHP` 的 PPI 编号（QEMU 上为 26）由具体 SoC 的中断控制器接线决定，真板移植时以 SoC TRM / 中断连接表为准，不可直接沿用 QEMU 的 26。

**证据 ID**：`EVID-QEMU-VIRT-GIC`（Phase 1 回填）

---

## AOU-003 无硬件 errata 假设

**假设**：Phase 0 依赖的 ARM 架构特性（EL2、stage-2 翻译、GICv3 物理侧、EL2 物理定时器）在目标硬件上**无影响正确性的 errata**；不实现任何 errata 规避逻辑。

**为什么成立**：Phase 0 仅验证架构可行性，目标是 generic ARMv8-A 基线（`-C target-cpu` 不设，见 [ferrocene-certified-subset.md](./ferrocene-certified-subset.md) §3.4）；errata 规避属真板移植阶段，列入 Phase 1+。

**证据 ID**：`EVID-NO-ERRATA`（Phase 1 回填）

---

## AOU-004 单核执行（无 SMP）+ VM↔物理核静态绑定（M1 仍成立）

**假设**：截至 Phase 1 M1 只有一个 CPU（CPU0）参与执行；GIC 只初始化 CPU0 的 redistributor；不存在跨核同步问题。配置声明的所有 VM 都只在 CPU0 上分时运行，不存在 VM 迁移到其它物理核的语义，故上下文切换无需处理跨核的 TLB/缓存一致性协调。

**为什么成立**：QEMU `-machine virt` 默认单核（未加 `-smp`），M1 明确不做 SMP；M1 的 VM 数已配置化（默认 3 个 stub VM），但每核调度状态仍单实例。SMP、每核调度器与 PSCI `CPU_ON` 是 M2 范围。静态绑定使 `CURRENT_CONTEXT` / `VTTBR_EL2` 切换可以不做核间同步。

**证据 ID**：`EVID-SINGLE-CPU`（Phase 1 回填）

---

## AOU-005 物理内存布局

**假设**：RAM 基址 `0x40000000`、大小 2GB（`RAM_SIZE_MIB = 2048`，单一真值）；所有 VM 内存分区由构建期配置声明，必须落在 RAM 内、互不重叠且满足对齐/stage-2 粒度要求。

**为什么成立**：QEMU `-m 2G` 的 virt 机型 RAM 从 `0x40000000` 起连续 2GB（`info mtree` 已确认）；`Makefile` 的 `-m` 容量由 `tools/ram_mib.sh` 从 `RAM_SIZE_MIB` 派生。M1 起不再有 Phase 0 的固定 `VM0/VM1` 分区常量：构建期 `murus-config` 的 `hv-core::config::validate` 拒绝不重叠/对齐/越界/镜像越界等非法配置，非法配置在启动前即失败并返回稳定错误码（CI 负向夹具覆盖）。默认配置是 3 个 8MiB 的 stub VM，位于 `0x50000000`/`0x51000000`/`0x52000000`，由同一验证器保证不重叠且在 RAM 内。

> 边界说明：验证器以配置中的 `ram_base/ram_size` 与编译期 `RAM_SIZE` 为边界，无法感知实际 QEMU `-m`；QEMU 参数仍须由 Makefile/CI 保持一致。stage-2 构建器另对区间对齐与最大表数做运行时校验。

**证据 ID**：`EVID-MEM-LAYOUT`（Phase 1 回填）

---

## AOU-006 定时器频率

**假设**：`CNTFRQ_EL0` 报告正确的物理计数器频率（QEMU virt 为 62.5 MHz）；1ms 时间片 = `CNTFRQ / 1000` 个 tick，据此重装 `CNTHP_CVAL_EL2`（绝对到期值 = `CNTPCT + tick`）。

**为什么成立**：Phase 0 已实测 `CNTFRQ_EL0 = 0x03b9aca0`（62.5 MHz），定时器按 1ms 周期正常到期并投递中断。采用 CVAL 绝对到期（而非 TVAL 相对重装）是为了免疫「arming 与 ERET 之间的 EL2 打印延迟」——首片时间片曾因此被吃光（`[switch 1] counter=0`），见 [NOTES.md](../NOTES.md)。

**证据 ID**：`EVID-CNTFRQ`（Phase 1 回填）

---

## AOU-007 guest stub 不使用 FP/SIMD（已 retired，2026-12 M1）

**状态**：**retired**（Phase 1 M1）。被新的 FP/SIMD 需求与 AOU-013 取代；历史内容保留如下。

**历史假设**：Phase 0 的两个 guest（bare-metal EL1 stub）**不使用** FP/SIMD 指令，因此 hypervisor 在上下文切换时**不保存/恢复**客户机 FP/SIMD 状态（V0–V31、FPCR、FPSR）。

**为什么当时成立**：guest stub 是纯整数的汇编死循环（计数器递增）。M1 起 guest 可见的 FP/SIMD 实现已被 hypervisor 关闭（见 AOU-013），不再依赖 guest 自身不使用。

**证据 ID**：`EVID-GUEST-NOFP`（历史）

---

## AOU-013 guest FP/SIMD 采用 deny-and-hide 策略（M1 定稿）

**假设**：M1 不实现 `V0–V31/FPCR/FPSR` 的保存/恢复，也不做 `CPTR_EL2.TFP` 首次访问后的懒保存；而是对 guest **隐藏 FP/SIMD/SVE 实现并拒绝访问**。具体为：`CPTR_EL2.TFP=1`、`CPTR_EL2.TZ=1` 使 guest 的 FP/SIMD/SVE 访问陷入 EL2；guest 可见的 `ID_AA64PFR0_EL1` 中 FP（bits 16..19）、AdvSIMD（bits 20..23）、SVE（bits 32..35）报告为 0（无实现）；陷入的指令按非法/不可用异常处理，作为 guest fault 终止该 VM。

**为什么选择此策略**：项目硬门禁 `tools/fp-audit.sh` 要求 hypervisor EL2 可执行段 0 条 FP/SIMD/SVE 指令（包括自动向量化的 `memcpy`/`memset` 和内联向量汇编码）。在 EL2 不执行任何 FP/SIMD 指令的约束下，无法读取/写入 guest 的 `V0–V31/FPCR/FPSR` 来完成保存/恢复；因此 M1 选择 deny-and-hide（相对于 prompt 中「保存/恢复或 TFP 懒保存」的第三种、但与 fp-audit 硬门禁一致的实现）。当前 stub guest 不使用 FP，Linux/Android guest 若需要 FP/SIMD 支持，需在 M2/M3 重新评估（例如放宽 fp-audit 的 EL2 FP 禁用约束并实现完整上下文，或在服务 VM 之外另设策略）；在本变更前，guest 看到的 ID 与实际能力一致，不谎报。

**证据 ID**：`EVID-GUEST-FP-DENY`（M1：`make test-run` 启动日志与 `tools/fp-audit.sh` 0 命中；后续里程碑补 FP 访问故障注入）

---

## AOU-008 semihosting 可用于确定性退出

**假设**：运行环境提供 semihosting 接口，hypervisor 通过 `SYS_EXIT`（`hlt #0xf000`）能让 QEMU 以 guest 退出码结束进程，作为 CI 确定性退出的机制。

**为什么成立**：QEMU 的 `-semihosting-config enable=on,target=native`（或 `-semihosting`）实现该接口；Phase 0 已实测 `make test-run` 退出码 0。

**证据 ID**：`EVID-SEMIHOSTING`（Phase 1 回填）

---

## AOU-009 无外部 watchdog（Phase 0）

**假设**：Phase 0 的 hypervisor 没有外部看门狗监控；panic 时进入「记录状态 + 安全停机（`wfi` 低功耗停机）」，不依赖外部复位恢复。

**为什么成立**：车载平台通常有外部 watchdog，但 QEMU 环境没有；本假设记录「外部 watchdog 缺席」这一环境事实。panic handler 的停机方式已按 review 从忙等（`spin_loop`）改为 `wfi` 低功耗停机（Phase 0 判定标准 `prompt-phase0.md` 明写 wfi）。真板移植时需重新评估 watchdog 策略。

**证据 ID**：`EVID-NO-WATCHDOG`（Phase 1 回填）

---

## AOU-010 目标 CPU 无 FEAT_XNX

**假设**：目标 CPU（QEMU `cortex-a72`，generic ARMv8-A 基线）**不实现 FEAT_XNX**，因此 stage-2 描述符的执行禁止位是 **bit[54] = XN**、bit[53] = RES0（见 DDI 0487 Table D8-53）。hypervisor 据此把执行禁止写在 bit[54]。

**为什么成立**：cortex-a72 的 `ID_AA64MMFR1_EL1.XNX = 0`（无 FEAT_XNX）；若未来目标 CPU 实现 FEAT_XNX，则 XN 语义回到 bit[53]，stage-2 构建器需相应调整。

**证据 ID**：`EVID-NO-XNX`（Phase 1 回填）

---

## AOU-011 PL011 UART 与 EL2 控制寄存器前提

**假设**：运行环境提供两个 PL011 UART：主 UART0 @ `0x09000000`（hypervisor 日志/stdio）与 UART1 @ `0x09040000`（所有 VM 虚拟 UART 的共享后端，由 QEMU 第二个 `-serial` 显式提供）；复位后可经显式初始化（`UARTCR` 使能 UART/TX/RX、`UARTLCR_H` 设 8N1 + FIFO）后用于轮询输出；`SCTLR_EL2` 复位值不作为前提，hypervisor 启动时**显式清零**（`M=0` 关 EL2 stage-1、`I/C=0` 关 EL2 cache、`EE=0` 小端）。

**为什么成立**：QEMU `virt` 机型把主 UART 挂在 `0x09000000`、第二个 PL011 在 `0x09040000`（需显式给第二个 chardev）；`make run`/`make test-run` 使用 `-serial stdio -serial file:<log>`，VM 输出经 EL2 trap 模拟后加配置声明的 VM 标签写入 UART1。显式初始化使 UART 与 SCTLR_EL2 不再依赖复位值，真板移植时只需改地址常量与初始化值。

**证据 ID**：`EVID-UART-SCTLR`（Phase 1 回填）

---

## AOU-012 stage-2 内存属性使用 Table D8-96 直接编码

**假设**：stage-2 描述符的 `MemAttr[3:0]` 按 **Table D8-96 直接编码**解释（RAM 分区 `0b1111` = Normal Outer/Inner Write-Back Cacheable，MMIO 分区 `0b0000` = Device-nGnRnE），**与 `VTCR_EL2.DS` / `MAIR_EL2` 无关**。`MAIR_EL2` 只提供 EL2 自己 stage-1 翻译的属性编码，而本项目 `HCR_EL2.E2H=0`、`SCTLR_EL2.M=0`（EL2 无 stage-1），故 `MAIR_EL2` 不配置、`VTCR_EL2.DS` 保持 0（cortex-a72 无 FEAT_LPA2，该位 RES0）。

**为什么成立**：DDI 0487 的 `MAIR_EL2` Purpose 明文限定为「stage 1 translations at EL2」；`VTCR_EL2.DS` 属 FEAT_LPA2、只影响输出地址/shareability 编码。首轮曾错误地把 `MemAttr[3:0]` 当作 MAIR 索引并置 `DS=1`（导致 RAM 分区被映射为 Device-nGnRnE），第二轮 review 已纠正为直接编码。

**证据 ID**：`EVID-MEMATTR-DIRECT`（Phase 1 回填）

---

## 维护约定

* 新增「对环境/硬件的承诺」时，追加新的 `AOU-xxx` 条目；改动既有假设时，**标记 retired 并保留历史**（规则同 [`requirements.md`](./requirements.md) §3 需求状态机）。
* 每条假设的「证据 ID」字段在 Phase 1 证据体系建立后回填，Phase 0 只保证「为什么成立」这一推理成立。
