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

## AOU-004 单核执行（无 SMP）+ VM↔物理核静态绑定

**假设**：Phase 0 只有一个 CPU（CPU0）参与执行；GIC 只初始化 CPU0 的 redistributor；不存在跨核同步问题。两个 VM 与物理核是**静态一一绑定**的——VM0/VM1 始终在 CPU0 上运行，不存在 VM 迁移到其它物理核的语义，故上下文切换无需处理跨核的 TLB/缓存一致性协调。

**为什么成立**：QEMU `-machine virt` 默认单核（未加 `-smp`），Phase 0 明确不做 SMP（见 [prompt-phase0.md](./prompt-phase0.md) 非目标清单）。静态绑定使 `CURRENT_CONTEXT` / `VTTBR_EL2` 切换可以不做核间同步。

**证据 ID**：`EVID-SINGLE-CPU`（Phase 1 回填）

---

## AOU-005 物理内存布局

**假设**：RAM 基址 `0x40000000`、大小 2GB；`0x50000000`（VM0）与 `0x60000000`（VM1）各 256MB 分区落在真实 RAM 内且无空洞。

**为什么成立**：QEMU `-m 2G` 的 virt 机型 RAM 从 `0x40000000` 起连续 2GB（`info mtree` 已确认）；链接脚本与内存常量据此排布。启动期由 `MemoryLayout::validate()` 断言（vm0/vm1 落在 RAM 内、互不重叠），并由 `partition.rs` 编译期常量断言（`const _: () = { assert!(…) }`）双重保证；`Makefile` 的 `-m` 容量从 `memory.rs` 的 `RAM_SIZE_MIB` 单一真值派生（`tools/ram_mib.sh`），保证 QEMU 参数与常量不脱节。

> 边界说明（如实声明，Phase 1 建模项）：`validate()` 目前**不**校验分区与 hypervisor 镜像（`0x40080000`）的重叠——默认常量下两者不重叠是「按构造成立」而非被断言；`validate()` 也只拿编译期常量 `RAM_SIZE` 作边界，无法感知实际 QEMU `-m`。若绕过 Makefile 直接用小于 VM1 上界的 `-m` 启动，`validate()` 仍会通过；越界访问会在 guest 首次触达该地址时以 stage-2 translation fault 出现，并被 N-6 的致命事件路径（`guest fault` → `TEST FAIL`）捕获，而非静默错位。

**证据 ID**：`EVID-MEM-LAYOUT`（Phase 1 回填）

---

## AOU-006 定时器频率

**假设**：`CNTFRQ_EL0` 报告正确的物理计数器频率（QEMU virt 为 62.5 MHz）；1ms 时间片 = `CNTFRQ / 1000` 个 tick，据此重装 `CNTHP_CVAL_EL2`（绝对到期值 = `CNTPCT + tick`）。

**为什么成立**：Phase 0 已实测 `CNTFRQ_EL0 = 0x03b9aca0`（62.5 MHz），定时器按 1ms 周期正常到期并投递中断。采用 CVAL 绝对到期（而非 TVAL 相对重装）是为了免疫「arming 与 ERET 之间的 EL2 打印延迟」——首片时间片曾因此被吃光（`[switch 1] counter=0`），见 [NOTES.md](../NOTES.md)。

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

**假设**：运行环境提供 PL011 UART @ `0x09000000`，复位后可经显式初始化（`UARTCR` 使能 UART/TX/RX、`UARTLCR_H` 设 8N1 + FIFO）后用于轮询输出；`SCTLR_EL2` 复位值不作为前提，hypervisor 启动时**显式清零**（`M=0` 关 EL2 stage-1、`I/C=0` 关 EL2 cache、`EE=0` 小端）。

**为什么成立**：QEMU `virt` 机型把主 UART 挂在 `0x09000000`（PL011 兼容）；显式初始化使 UART 与 SCTLR_EL2 不再依赖复位值，真板移植时只需改地址常量与初始化值。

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
