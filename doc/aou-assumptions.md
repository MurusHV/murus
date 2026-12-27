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

## AOU-004 单核执行（无 SMP）+ VM↔物理核静态绑定（已 retired，2026-12 M2）

**状态**：**retired**（Phase 1 M2）。被 AOU-014（SMP 与每核执行）取代；历史内容保留如下。

**历史假设**：截至 Phase 1 M1 只有一个 CPU（CPU0）参与执行；GIC 只初始化 CPU0 的 redistributor；不存在跨核同步问题。配置声明的所有 VM 都只在 CPU0 上分时运行，不存在 VM 迁移到其它物理核的语义，故上下文切换无需处理跨核的 TLB/缓存一致性协调。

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

## AOU-013 guest FP/SIMD 采用 deny-and-hide 策略（M1 定稿；M3 retired）

**状态**：**retired**（Phase 1 M3）。被 AOU-019（guest FP/SIMD 直通）取代；历史内容保留如下。

**历史假设**：M1 不实现 `V0–V31/FPCR/FPSR` 的保存/恢复，也不做 `CPTR_EL2.TFP` 首次访问后的懒保存；而是对 guest **隐藏 FP/SIMD/SVE 实现并拒绝访问**。具体为：`CPTR_EL2.TFP=1`、`CPTR_EL2.TZ=1` 使 guest 的 FP/SIMD/SVE 访问陷入 EL2；guest 可见的 `ID_AA64PFR0_EL1` 中 FP（bits 16..19）、AdvSIMD（bits 20..23）、SVE（bits 32..35）报告为 0（无实现）；陷入的指令按非法/不可用异常处理，作为 guest fault 终止该 VM。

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

> **2026-12-27 追加更正（批次 7，文档口径对齐）**：上段“panic 后 wfi 安全停机”是 Phase 0 的描述，不是 Phase 1 生产形态。Phase 1 生产构建中，EL2 致命出口记录证据后走平台整机复位/停机（`platform_exit`：PSCI `SYSTEM_OFF`/`SYSTEM_RESET`），不是 `wfi` 无限停机；EL2 内部**无主动看门狗、无健康策略、无自动重启/自动恢复**，这类监控与恢复决定由平台/外部安全岛承担（ADR-017 INV-6/INV-9/INV-10、ADR-018）。Phase 1 的 `test-run` 形态仍以 semihosting 退出码结束测试。

**证据 ID**：`EVID-NO-WATCHDOG`（Phase 1 回填；2026-12-27 更正：Phase 1 生产致命出口为平台整机复位/停机，EL2 无主动看门狗/自动恢复；`test-run` 为 semihosting 退出）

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

## AOU-014 SMP 与每核执行（M2）

**假设**：QEMU 用 `-smp 4` 启动（`Makefile`/CI 保持一致），hypervisor 最多管理 `MAX_PCPUS = 4` 个物理核。默认配置 `smp = true`，三个 stub VM 分别绑定 pCPU 0/1/2；主核（CPU0）在完成全局初始化后，用 PSCI `CPU_ON`（SMC64，`0xC4000003`，target MPIDR 为 `core` 索引，context_id=`core`）启动 CPU1–CPU3。每个次核在进入首个绑定 VM 前独立初始化 VBAR、EL2 系统寄存器、自身 GIC redistributor（GICR 帧基址 `0x080A0000 + core * 0x20000`）、定时器与 vGIC；每核有独立的调度器状态/时间片状态，无跨核 VM 迁移。没有绑定 VM 的核保持 idle。

**为什么成立**：QEMU `virt` 的 `cortex-a72` 核 QOM `mp-affinity` 为 1/2/3（CPU1–CPU3），不是 `0x80000000 | (core << 8)`；用 `-smp 1` 时 CPU_ON 返回 -2（有效核不存在），仅单核可运行。因此 CI 与 `make test-run` 必须给 `-smp 4`。静态绑定保持每 VM 每核状态单所有者，仍不需要 VM 迁移/核间 TLB shootdown。

**证据 ID**：`EVID-SMP-PER-CORE`（M2：`make test-run` 中 `core=0/1/2` 三核均有 [switch] 行，且三个 VM 标签日志各自出现）

---

## AOU-015 vTimer：CNTVOFF 偏移模型与虚拟定时器绑定（M2）

**假设**：每个 VM 在首次装载时把 `vm.cntvoff` 设为当时的 `CNTPCT`，每次切入该 VM 时写 `CNTVOFF_EL2`；guest 看到的虚拟计数器为 `CNTPCT - CNTVOFF`。`CNTV_CTL_EL0/CNTV_CVAL_EL0` 按 VM 保存/恢复，不对 guest 陷入；EL2 在每次从 guest 返回/调度时检查 `CNTV_CTL`（使能且不屏蔽）与绝对到期值，到期后向该 VM 注入虚拟定时器 INTID 27，并重新装载。guest 以 CVAL 绝对到期或 TVAL 相对到期编程均可用（TVAL 写由硬件转换为 CVAL）。

**为什么成立**：guest stub 在 M2 用约 2ms 的 `CNTV_TVAL` 自测；QEMU 62.5MHz 计数器下 `CNTPCT` 单调递增，`CNTVOFF` 使 guest 虚拟计数器从 0 附近开始，避免 guest 看到宿主绝对计数。采用每 VM `CNTVOFF` 而不用固定 offset，不需要在 guest 切换时重写 `CNTV_CVAL`。

**证据 ID**：`EVID-VTIMER-OFFSET`（M2：每个 VM 的 VM UART 日志出现 `vtimer`；`make test-run` 通过）

---

## AOU-016 vGICv3 LR 注入、维护中断与溢出队列（M2）

**假设**：QEMU `cortex-a72` 的 `ICH_VTR_EL2.Num_LRs = 4`；EL2 用 `ICH_HCR_EL2.En` 使能 vGIC，`ICH_VMCR_EL2` 使能 Group 1；注入的 Group 1 LR 同时置 EOI 位（bit 41），以便 guest EOI 时产生维护中断（PPI 25）。vGIC 维护中断是 level 语义：只要已完成 LR 的 EOI 位未清，中断保持；EL2 在维护中断处理中读 `ICH_MISR_EL2/ICH_EISR_EL2` 并把 State=Invalid 且 EOI=1 的 LR 清零。LR 满时每个 VM 有 8 项软件待注入队列（FIFO、去重、满时丢弃），在下次注入机会排空。

**为什么成立**：QEMU vGIC 实现中，不设 LR EOI 位则 guest EOI 不会触发维护中断（M2 调试实测，缺 EOI 位导致维护风暴/无维护交付）；异步清理已完成 LR 是避免 level 维护中断风暴的必要步骤。**2026-12-27 批次 6 追加更正**：上述“只注入虚拟定时器 INTID 27；SPI/SGI 注入、优先级/抢占尚未接入”为 M2 时点状态；批次 6 已实现按 guest GIC 优先级排序的 per-vCPU 静态待注入队列（容量仍为 8、溢出显式计数）、统一优先级来源（未实现位默认 `0xA0`）、按 `[[irq]]` 路由的通用 SPI 注入及 `HVC #6` 同 VM 跨 vCPU SGI 注入，优先级/抢占/EOI 语义以 `qemu-4vm-irq` 实跑为准（见 `docs/murus-refactor/run/06-report.md`）。

**证据 ID**：`EVID-VGIC-MAINT`（M2：`make test-run` 日志出现 `[vgic maint]`，三个 VM 均收到 vtimer，无维护风暴）

---

## AOU-017 EL2 嵌套 trap 策略（M2，已闭环）

**假设**：lower-EL 向量入口仍把 SP 重置到当前核 EL2 栈顶；EL2 自身异常向量不重置 SP，并在每个 trap handler 上用每核 `EL2_NESTING` 深度计数显式跟踪嵌套。EL2 处理路径保持 IRQ mask，因此正常不会嵌套；一旦在 EL2 处理中再次取异常（含维护中断路径中将来可能出现的嵌套），`el2_unexpected_handler` 读取深度：嵌套时打印 `[Murus] nested EL2 exception at core=... esr=... elr=...`，非嵌套时打印 `unexpected EL2 exception`，随后不返回、不取日志锁，以确定性退出码 5 终止（`test-run` 为 semihosting，生产为平台复位路径）。外层帧不被覆盖/破坏，因为 EL2 异常向量不入栈重置、嵌套路径只退出。

**为什么选择**：完整可恢复嵌套需要保存/恢复嵌套 EL2 状态与额外栈空间，超出 M2 最小验收；确定性识别并终止是安全且可验证的策略。`vgic_handle_maintenance` 标记 `#[inline(never)]` 以提供稳定符号，`tools/inject-el2-nested.sh` 在维护中断处理入口断下并改写 PC 到未映射地址，验证 `make test-inject-nested` 得到退出码 5 与 `nested EL2 exception` 日志且无 `TEST PASS`。

**证据 ID**：`EVID-NESTED-EL2`（M2：`make test-inject-nested` PASS，QEMU 退出 5，串口日志含 `nested EL2 exception`，无 `TEST PASS`；`make test-run` 正常路径仍 PASS）

---

## AOU-018 guest PSCI 子集（M2）

**假设**：guest 可用 PSCI v1.0 的 VERSION/FEATURES/CPU_ON/AFFINITY_INFO/CPU_OFF/SYSTEM_OFF/SYSTEM_RESET；每个 VM 只调度 vCPU0。CPU_ON target affinity=0 返回 `ALREADY_ON(-4)`，其他 affinity 返回 `INVALID_PARAMS(-2)`；AFFINITY_INFO 对 0 返回 ON，其他 affinity 返回 `INVALID_PARAMS(-2)`；CPU_SUSPEND 返回 `NOT_SUPPORTED(-1)`。CPU_OFF/SYSTEM_OFF 只 halt 当前 VM，SYSTEM_OFF 不关机其他 VM；SYSTEM_RESET 重建当前 VM 分区并重置 vCPU。HVC 与 `HCR_EL2.TSC` 捕获的 SMC 都进入该模拟；SMC 被捕获时 ELR_EL2 指向 SMC 指令本身，由 EL2 手动推进 4 字节，HVC 的 ELR 已指向下一条指令。

**为什么成立**：M2 stub 用 HVC 与 SMC 各探测 PSCI VERSION；QEMU `cortex-a72` 在 EL2 下 HVC/SMC 的 ELR 语义不同（实测缺 SMC PC 推进时 guest 卡死）。多 vCPU/CPU_ON 次级 vCPU 目前不调度，故返回明确的 PSCI 错误码而不是假装成功。

**证据 ID**：`EVID-GUEST-PSCI-SUBSET`（M2：每个 VM 日志出现 `psci` 与 `smc`，`make test-run` 通过）

---

## AOU-019 guest FP/SIMD 直通与静态绑定前提（M3）

**假设**：M3 Linux guest 的 EL1/EL0 直接使用 FP/SIMD；hypervisor 将 `CPTR_EL2.TFP/TZ` 置 0（`CPTR_EL2_INIT = 0`），不再对 guest FP 访问做 deny-and-hide。EL2 自身仍不执行任何 FP/SIMD 指令（`tools/fp-audit.sh` 0 命中）。当前每个物理核只运行一个 VM（或同一 VM 的 vCPU），因此无需在 VM 间保存/恢复 V0–V31/FPCR/FPSR；一旦启用跨核迁移、多 VM 分时共享同一核或 vCPU 调度，必须补完整 FP 上下文保存/恢复后才能继续依赖本假设。

**为什么选择**：Linux 内核与用户态（busybox/net tools/vsock 测试）需要 FP/SIMD；M3 的静态 1:1 绑定下物理核的 FP 状态天然属于唯一 VM。与 M1 的 deny-and-hide 相比，本策略放宽了 guest 能力，但仍保持 EL2 不碰 FP 的硬门禁。**这不是完整虚拟化 FP 上下文的验收**；M4 多 VM 静态配置仍沿用直接 FP，M5 TDM 切换 vCPU 时由 AOU-029 的 EL1 helper 保存/恢复上下文。

**证据 ID**：`EVID-M3-FP-DIRECT`（M3：`tools/fp-audit.sh` 0 命中；Linux guest 正常运行；`make test-m3` PASS）

---

## AOU-020 virtio 共享寄存器页的所有权与 Device 属性（M3）

**假设**：每个 virtio-mmio 设备共享页在 owner stage-2 只读（写全部 trap 到 EL2）、在服务 VM canonical 视图可写、在服务 VM alias 视图只读，其余 VM 不映射；三处均为 Device-nGnRnE。`config::virtio_stage2_attributes(service, alias)` 是主机侧静态断言入口（owner=(ReadOnly,Device)、service canonical=(ReadWrite,Device)、service alias=(ReadOnly,Device)），`boot.rs` 用其构建 stage-2。owner 的读直接来自只读寄存器页，写由 EL2 应用到共享页；服务 VM 通过 alias 写 `InterruptStatus` 触发 owner IRQ。EL2 只转发原始寄存器写并通过服务 mailbox 通知服务 VM；feature/queue 语义、队列配置与每队列视图由服务 VM 维护（ADR-004 的 M3 实现偏差已消除）。

**为什么选择**：满足 SA-004-1/3 的权限与 cache/ordering 要求，同时让 Linux virtio 驱动在无 host PCIe/SMMU 的 M3 能用标准 virtio-mmio 启动。

**证据 ID**：`EVID-M3-VIRTIO-ATTR`（`virtio_stage2_attributes`）与 `EVID-SA004-1`（M3 `tools/test-m3.py sa004` 的 50 次 ping 压测 PASS）。

---

## AOU-021 主机侧 DTB 与 GICD/GICR 模拟（M3）

**假设**：Linux 的 DTB 由 host 构建工具 `config-tool/src/dtb.rs` 生成并作为 `MURUS_DTB_<n>` const 嵌入镜像，运行时只拷贝、不解析；Linux 入口 x0 指向分区顶部 DTB 页，guest 不再需要入口描述符。GICD/GICR 地址在 Linux stage-2 中 trap 到 EL2，由 `vgic_mmio.rs` 以每 VM 状态模拟最小 GICv3 分布式/重分发寄存器；GICv3 探测和 vGIC 注入配合完成中断交付。此假设覆盖 M3 QEMU 的 Linux 启动，不代表宿主 PCIe/SMMU（M4）已实现。

**为什么选择**：满足 prompt 的「DTB 在 host 构建期生成」与 Linux 对 GICv3 的初始化要求，同时保持运行时无 TOML/DTB 解析依赖。

**证据 ID**：`EVID-M3-BOOT`（M3：Linux 日志显示 GICv3 988 SPIs / 16 PPIs、`ttyAMA0`、rootfs 挂载；`tools/test-m3.py normal` PASS）。

---

## AOU-022 服务 VM 后端停机时的 virtio 写失败语义（M3）

**假设**：服务 VM 处于 halted 状态时，owner 对 virtio 寄存器的写（status=0 复位除外）由 EL2 直接丢弃并累加 `VIRTIO_DROPPED`；首次丢弃打印一次 `[Murus] virtio write dropped: service backend halted`；guest 应依靠驱动超时/设备复位恢复。服务 VM 停机后其共享页映射仍保留，允许 guest 完成 status=0 复位。该简化语义覆盖 SA-004-2 的「服务未就绪/崩溃时确定失败」，不实现跨 VM 重试状态机；服务 VM 的后端进程崩溃（而非整 VM halt）目前由 guest 侧超时观察，尚无独立的崩溃检测回调。

**为什么选择**：M3 目标是最小可验证的失败路径，避免把可恢复的重试状态机引入 TCB；`tools/test-m3.py sa004` 已覆盖服务 VM 经 guest1 显式 `vsock-test --halt` 握手停机后的 drop 日志与 guest 存活。

**证据 ID**：`EVID-SA004-2`（M3：guest 输出 `service halt observed`、`guest still alive`，EL2 输出 drop 日志）。

---

## AOU-023 QEMU SMMUv3 模型边界与 program-then-lock 原型范围（M4）

**假设**：QEMU 11.1.3 的 `iommu=smmuv3` 是功能子集：只有单一 MMIO 窗（0x09050000/0x20000），覆盖 PCIe root complex 而不覆盖 guest virtio-mmio；支持静态线性流表、SMMUEN/STRTAB 编程与 stage-2 转换，无 EL3/安全固件、无 MMIO 别名窗、无 power/clock/reset 控制寄存器。M4 原型对 service VM 的 host PCIe SID（0x8/0x10/0x18）生成 stage-2 STE：S2VTCR 与 40-bit PA、S2VMID=3、S2TTB 指向链接期固定在 0x4F100000 的 locked stage-2 root；未列出的 SID 仍为 abort。流表在 host 构建期生成，因此锁定后的 root 地址也必须构建期确定；EL2 在服务 VM 进入 locked stage-2 后沿用同一页表作为 SMMU S2 翻译表。QEMU 仍无 EL3/别名/power 通道，这些项显式记 N/A；Phase 2 真板必须重新枚举攻击面并验证硬件 SMMU 语义。

**4-VM 重排复核（批次 2，2026-12-26）**：4-VM 基线不改变 QEMU SMMUv3 功能子集边界；`service` 为 index 1/pCPU1，`[smmu]` 仍按 VM 名解析 owner，`stream_table_base=0x66000000`、`log2size=6`（64 项×64 B）、审计 21 个寄存器与只读 ID 快照不变，N/A 项与 Phase 2 真板重枚举要求保留。

**为什么选择**：构建期把 S2TTB 固定到专用 64 KiB 段（`SMMU_STE_STAGE2_S2TTB = 0x4F10_0000`，链接脚本 `.stage2_locked`）才能与构建期流表一致；服务 VM 的 locked stage-2 同时服务 CPU 与 SMMU 的 host PCIe DMA。M4 端到端测试覆盖 stage-2 转换下的 host blk/net/serial 数据面；QEMU 无 EL3/别名/power 通道，故这些项显式记 N/A 而非静默忽略。

**证据 ID**：`EVID-M4-SMMU-WINDOW`、`EVID-M4-SA003-1`、`EVID-M4-SA003-3`、`EVID-M4-S2-STE`（`tools/test-m4.py normal|sa003`；SID 0x8/0x10/0x18 STEs 为 S2；`[smmu] enumerate channels: ... alias=N/A ... secure_el3=N/A ... power_clock_reset=N/A`）。

---

## AOU-024 host PCIe 平台配置与 40-bit stage-2 输出地址（M4）

**假设**：QEMU `virt` PCIe host 的 ECAM 为 0x4010000000/0x10000000，32-bit MMIO 为 0x10000000/0x2eff0000，IO 为 0x3eff0000/0x10000，64-bit MMIO 为 0x8000000000 起，经 guest IPA 别名（0x0e0000000/0x10000000）暴露给 Linux；host 设备 RID 为 01.0→0x8、02.0→0x10、03.0→0x18（QEMU 分配，配置中显式绑定）；Cortex-A72 的 stage-2 输出地址需 40-bit（`VTCR_EL2.PS=0b010`）。service Linux 的 FDT `pcie@10000000` 使用 3 个 ranges（IO/32-bit/64-bit，7 cells/window），且不包含 SMMU 节点或 iommu-map。

**为什么选择**：32-bit stage-2 输出地址在映射 4 GiB 以上 ECAM 时触发 translation fault（实测），QEMU PCIe host 的 64-bit MMIO 需经 IPA 别名才能被 guest 的 32-bit CPU 地址空间访问；guest DT 不暴露 SMMU 以免 Linux SMMU 驱动探测/写入。

**证据 ID**：`EVID-M4-PCIE`（`tools/test-m4.py normal`：`pci-host-generic` 枚举 00:01.0/02.0/03.0、virtio-pci 绑定、host virtio-blk 出 `[vda]`）。

**4-VM 重排复核（批次 2，2026-12-26）**：PCIe 平台坐标（ECAM/MMIO/IO/64-bit MMIO 与设备 RID 0x8/0x10/0x18）不变；`host_vm` 按 VM 名解析为 `service`（index 1/pCPU1），legacy INTx 路由为 SPI 35..38，service DTB 地址 `0x67ffe000`、`descriptor_base=0x65000000`、`uart_base=0x0a001000`/IRQ 33；service DT 仍不含 SMMU 节点/iommu-map。新证据命令为 `make test SCENARIO=qemu-4vm-smmu-pcie`（原 `tools/test-m4.py normal` 为历史记录）。

---

## AOU-025 服务 VM 窗口期不可抢占与锁定后写 fault（M4）

**假设**：SMMU 窗口（shim stage-2 映射 SMMU→锁定）内，EL2 定时器中断仍处理但不抢占该服务 VM（shim 单线程、guest IRQ 屏蔽；其他 VM 无 SMMU 映射）；锁定后服务 VM 进入 locked stage-2（SMMU MMIO `Access::None`、PCIe ECAM/MMIO 映射），并执行 `TLBI`+`DSB`/`ISB`；shim 随后执行一次写 SMMU MMIO，必须触发 stage-2 fault，EL2 断言 SMMU 寄存器状态未变后才切换到 Linux。审计失败（越权流表项注入）时 EL2 拒绝锁定且不进入 Linux 服务 VM。

**为什么选择**：只有确保窗口内没有其他 VM/Linux 运行，SA-003-2 的「窗口内只有 shim」论证才成立；`Access::None` 使锁定后任何 SMMU 访问都陷入 EL2 成为可观测的 guest fault；切换前由 shim 自身完成写探测，可在不修改 sibling `service-vm` 的前提下验证锁定生效。

**证据 ID**：`EVID-M4-SMMU-WINDOW`（`window_ticks` 与顺序日志）、`EVID-M4-SA003-1`（`sa003`: `audit failed ... refusing to lock`）、`EVID-M4-SA003-3`（`normal`: `lock probe fault vm2 write=1 ... state_unchanged=1`）。

**4-VM 重排复核（批次 2，2026-12-26）**：旧 `vm2` 期望值改为 `service` 的新 index 1/pCPU1（原记录保留为历史）；`far` 仍为 `0x9050020`，锁定后写探测仍断言 `lock probe fault vm1 write=1`、`state_unchanged=1`，`shim->linux switch vm1 entry=0x58000000`，顺序 `audit < lock < probe < switch < [service] linux booted`；shim 窗口内 timer IRQ 重装载 CNTHP 的修复保持，窗口正常结束且无 timer 风暴。审计拒绝模式额外断言 `ids=1`、`registers=1`、`table_hash=0`、`state_hash_ok=0`。

---

## AOU-026 服务 VM 宿主 PCIe 数据面边界（M4）

**假设**：QEMU 11.1.3 无 `vhost-vsock-pci`，M4 用 `virtio-blk-pci`（host ext2 disk）、`virtio-net-pci`（socket netdev）与 `virtio-serial-pci`+Unix chardev 作为 host-facing PCIe 设备示例；guest 前端仍是 virtio-mmio 经服务 VM 转发。host PCIe 设备由 service Linux 枚举并绑定 virtio-pci；服务 VM 用户态 `murus-service` 使用 host ext2 块设备、socket netdev、Unix chardev（作为 vsock 宿主桥等价物）实现后端。`make test-m4` 验证 ADAS rootfs 挂载及 net/vsock 端到端；QEMU 11.1.3 无 `vhost-vsock-pci` 的限制保留。host PCIe DMA 使用 AOU-023 的 stage-2 STE 与固定 locked stage-2 root。

**为什么选择**：M4 的可验证范围聚焦 SMMU 五步与平台 PCIe 暴露，通过服务 VM 用户态后端完成 host 设备数据面，同时保留 QEMU 模型子集的明确限制；QEMU 11.1.3 的 `vhost-vsock-pci` 缺失使 vsock 宿主通道改用串行字符设备等价路径，并在文档中标注。

**证据 ID**：`EVID-M4-HOST-DATA`（`make test-m4`：`[adas] net test: PASS`、`[adas] vsock test: PASS`、rootfs 挂载）、`EVID-M4-PCIE`（service Linux 枚举与 virtio-pci 绑定）、`EVID-M3-BOOT`（guest 内部后端回归仍通过）。

**4-VM 重排复核（批次 2，2026-12-26）**：旧 `[adas]` 标签历史称呼现为 `[guest1]`；host-facing PCIe 设备与 `murus-service` 后端边界不变，证据命令改为 `make test SCENARIO=qemu-4vm-smmu-pcie`（断言 `[guest1] net test: PASS`、`[guest1] vsock test: PASS`）与 `make test SCENARIO=qemu-4vm-smmu-audit-reject`（断言审计拒绝、不进入 service Linux）。QEMU 11.1.3 无 `vhost-vsock-pci` 的限制保留。

---

## 维护约定

* 新增「对环境/硬件的承诺」时，追加新的 `AOU-xxx` 条目；改动既有假设时，**标记 retired 并保留历史**（规则同 [`requirements.md`](./requirements.md) §3 需求状态机）。
* 每条假设的「证据 ID」字段在 Phase 1 证据体系建立后回填，Phase 0 只保证「为什么成立」这一推理成立。

## AOU-027 4-VM 固定基线与 pCPU3 TDM（M5）

**假设**：QEMU `-smp 4` 下按固定参考表运行 4 VM：仪表 1 vCPU@pCPU0、ADAS 1 vCPU@pCPU1、服务 VM 1 vCPU@pCPU2 独占，Android Linux 替代 2 vCPU@pCPU3 分时；5 vCPU on 4 pCPU，安全 vCPU 永不进入 TDM。pCPU3 的静态预算为 `{vm=3,vcpu=0,1000us}`、`{vm=3,vcpu=1,1000us}`，period=2000us。

**为什么成立**：M1 验证器保证 TDM 槽位合法、安全 vCPU 不在表中；M5 调度器按槽位选择 vCPU 并验证 vCPU1 经 PSCI CPU_ON 上线。**证据**：`m5.toml`、`config::validate`、`Scheduler::pick_next_live_slot`、`make test-m5`（boot/tdm/test-run）、`doc/m5-tdm-report.md`。**失效后果**：超配预算或 vCPU 绑定错误会被验证器/测试拒绝；真板性能不受此假设保证。

## AOU-028 QEMU TCG 时间测量仅作指示性数字（M5）

**假设**：Phase 1 的 TDM 实际分配、抖动、退出与注入延迟均在 QEMU TCG（本机 Darwin x86_64、QEMU 11.1.3）测得；TCG 定时器粒度与主机调度使实测值显著大于配置预算。该数字只证明机制可观测与预算装载，不作为硬实时/真板性能结论。

**为什么成立**：prompt-phase1 明确 TCG 下只记录实测值；M5 报告标注「占位 guest 测得」并给出环境。**证据**：`doc/m5-tdm-report.md`、`tools/test-m5.py tdm`、`tdm_measure` 日志。**失效后果**：若把它作为实时性承诺会误导 Phase 2；Phase 2 必须在真板复测。


---

## AOU-029 M5 TDM vCPU 切换的 EL1 FP 上下文 helper（M5）

**假设**：启用 TDM 且同一物理核复用多个 vCPU 时，hypervisor 通过 EL1 helper（`arch/fp.rs` + `fp_helper.bin`）保存/恢复 `q0–q31`、`FPCR`、`FPSR`；helper 以 EL1 权限在映射的 scratch/状态页上执行，EL2 只用 `HVC #5` 处理请求并返回，不包含任何 FP/SIMD 指令。M4 静态独占配置继续直接放行 FP（AOU-019），不启用 helper。`fp-audit` 仍为 0，`tools/test-m5.py` 的 TDM 测试覆盖 vCPU 切换。

**为什么选择**：EL2 禁止 FP 是项目硬门禁；把 FP 保存/恢复下沉到 EL1 helper 能在不引入 EL2 FP 指令的前提下满足 M5 的 vCPU 分时复用，同时保持 M4 的静态 1:1 路径。helper 的代码/状态页由 host 构建期静态链接，不解析 guest 数据。

**证据 ID**：`EVID-M5-FP`（`arch/fp.rs`、`fp_helper.bin`、`fp-audit` 0 命中、`make test-m5` PASS）。

## AOU-030 通用 IPC：静态共享通道与 HVC #4 doorbell（M3）

**假设**：通用 IPC 是构建期静态声明的单向共享内存通道。每条 `[[ipc]]` 记录绑定 `from`→`to` 两个 VM、一个 8 KiB 对齐的共享区和一个虚拟 IRQ；验证器要求两端不同、通道数与端点合法、共享区不与其他分区/设备/virtio/通道重叠，且 IRQ 不与 UART、virtio、其它通道冲突。sender 与 receiver 的 stage-2 都映射该共享区为 Normal ReadWrite（其它 VM 不映射）；sender 写 payload 与 write index，然后执行 `HVC #4`（x0=channel index）；EL2 只校验调用者是 `from`、目标是该通道的 receiver 且未 halted，然后设置 per-VM pending bit，并在 receiver 下一次进入 EL2 时合并注入其配置 IRQ。EL2 不解析 payload、队列或业务协议；协议和环形索引布局由 guest 侧定义，布局常量见 `crates/hv-core/src/ipc.rs`。

描述符的多端点约定：`0x00..0x3F` 的旧字段语义保持不变，其中 `0x18`/`0x30`/`0x38` 仍填该 VM 的首个端点（无端点时回退 `partition.ipc_addr()`/0/0）；`0x100` 写端点数量，`0x108` 起按 `{ring_base, channel_and_role, irq}` 每项 3 个 u64 记录本 VM 的全部端点，`channel_and_role` 低 32 位是通道索引、高 32 位为 1(send)/2(recv)，容量为 `MAX_IPC_CHANNELS`(8)。端点表必须落在 descriptor 页内且不覆盖 shim 的 `0x00..0x68` 独立布局；冷启动与 CPU_ON 重新拉起路径都写全端点表。多端点只是 guest 侧描述符的扩展，`HVC #4` 语义、通道上限、8 KiB 环形布局与 EL2 不解析 payload 的边界不变。

**ADR-008 四要素**：capability 是静态 channel index（仅 bound sender 可调用）；调用者是 guest EL1；失败语义为 `IPC_ERR_INVALID`（不存在/非 sender）与 `IPC_ERR_NOT_READY`（receiver halted），成功返回 `IPC_OK`，门铃可合并（coalesce）；证据 ID 为 `EVID-M3-IPC`。

**证据 ID**：`EVID-M3-IPC`（`make test SCENARIO=qemu-4vm-ipc`：6 条静态单向通道逐条成对成功；host 单测覆盖多端点 descriptor 编码、pending 合并/清除与配置验证）。**失效后果**：静态配置错误会在构建期/启动校验失败；guest 不遵守索引协议或未及时 EOI 时按协议自行恢复，EL2 不介入 payload。

## AOU-031 Linux VM 通用 IPC 端点（M3）

**假设**：Linux guest 通过宿主构建期生成的 DTB 发现通用 IPC 端点。根节点携带 `murus,vm-index`；每个属于该 VM 的通道在 DTB 中生成一个 `ipc@<base>` 平台节点，携带 8 KiB `reg`、`murus,channel-id`、`murus,role`（sender/receiver）、`murus,peer-vm` 以及 receiver 的 GIC SPI 中断；EL2 仍只实现 AOU-030 的静态共享区与 `HVC #4` 门铃，不解析环形索引或业务 payload。Linux 侧使用内置 platform 驱动 `drivers/misc/murus-ipc.c`，把共享区映射为 `/dev/murus-ipcN`：sender 写共享区后通过 ioctl 执行 `HVC #4`，receiver 在虚拟 IRQ 后读取并 ACK。驱动必须以 built-in（`CONFIG_MURUS_IPC=y`）与内核一起构建，rootfs 中放置静态测试程序 `murus-ipc-test`；测试程序枚举本 VM 的全部端点并在单一线程事件循环中并发处理同 VM 的多发多收端点。`murus.ipc_test=1` bootarg 仅对拥有 IPC 端点的 VM 写入，没有端点的 `service` 不运行 IPC 测试。

**为什么选择**：DTB 发现符合「host 生成 DTB、运行时 EL2 不解析 DTB/TOML」的边界；HVC 门铃与 bare-metal IPC 共用同一 capability/失败语义，避免为 Linux 复制 EL2 逻辑。**证据 ID**：`EVID-M3-IPC-LINUX`（`make test SCENARIO=qemu-4vm-ipc`：guest1/guest2 按 6 条通道逐条输出配对的 `send PASS channel=<idx> to=<vm>` / `recv PASS channel=<idx> from=<vm>`，`service` 只启动不跑 IPC；host DTB 单测覆盖 IPC 节点与 bootarg 门控；`murus-ipc-test` 已进入 `tarball/m3` 工件与 `SHA256SUMS`）。**失效后果**：driver/DTB ABI 不匹配时 Linux 设备无法 probe，测试直接失败；驱动或 guest 不遵守环形协议时只影响该通道，EL2 不介入 payload。


## AOU-032 HVC #6 同 VM 跨 vCPU SGI 注入（批次 6）

**假设**：SGI 注入的唯一 guest 入口是新增 hypercall `HVC #6`（立即数 6），`x0` = 调用者所属 VM 内的目标 vCPU 索引（0-based），`x1` = SGI INTID（0..=15）；返回 `x0`：`0` 成功、`u64::MAX` 表示 INVALID（目标 vCPU 越界或 INTID>15，输入无效）、`u64::MAX-1` 表示 NOT_READY（目标 vCPU 尚未启动或处于 halted，未修改 pending，调用者可重试）。hypercall 不接受 VM 选择器，不能以任何参数跨越同一 VM 边界；EL2 校验后仅设置目标 vCPU 的静态 16-bit SGI pending 位（去重/合并），在目标下次被调度/进入 EL2 时按目标 GICR 优先级（默认 `0xA0`）作为 Group 1 虚拟 IRQ 注入，guest 以常规 IAR/EOI 处理。per-vCPU 虚拟中断状态全部来自编译期静态池，不使用动态分配或忙等；目标合法性以 VM 配置的 `vcpus` 与运行时 live 状态判断，不使用硬编码 VM 数量或 pCPU 绑定推断。

**为什么选择**：让 SGI 保持“guest 自有的同 VM 内同步机制”，由 guest 通过标准 GIC 接口发起并接收，EL2 不解析 guest 业务；与现有 HVC #4 IPC 门铃不同，此入口不携带共享内存/payload，避免把跨 VM 共享语义混入 SGI。攻击面限定为：调用者只能影响同 VM 内合法目标 vCPU 的 16 个 SGI 之一；NOT_READY/INVALID 不改变任何状态；错误输入不泄露其它 VM 状态；目标未 live 的调用可重试而不污染队列。跨 VM SGI/任意 INTID 注入在此 ABI 下不可表达，也不提供新 hypercall/寄存器接口绕过。EL2 只有一个 guest 可控的新增 hypercall ID，HVC #0–#5 语义与 IPC ring 布局保持不变。

**证据 ID**：`EVID-M3-IRQ`（`make test SCENARIO=qemu-4vm-irq`：`guest2` 两 vCPU 双向各处理一次并输出可机判的 `sgi send`/`sgi recv` 标记；目标越界与 INTID>15 返回 INVALID，目标未 live 返回 NOT_READY；host SPI 路由/未误投；vGIC 优先级顺序、抢占、EOI 与无溢出断言；日志与断言顺序不以 QEMU TCG 墙钟为判据，见 AOU-028）。**失效后果**：若 ABI/状态码或 live 判定错误，负例测试失败或错误地修改 pending；若 per-vCPU 状态隔离失效，同 VM 两个 vCPU 可能互相丢/重复注入，场景会以计数和 LR/EOI 状态失败；不影响其它 VM 的状态清零/隔离语义。真板中断延迟/WCET 仍留 Phase 2（AOU-028），本假设仅覆盖 QEMU 级功能不变量。

## AOU-033 平台命令源可信与控制区完整性（批次 7，ADR-018）

**假设**：向 EL2 投递外部单 VM 重启命令的平台命令源（Phase 1：QEMU 夹具控制区；Phase 2：安全岛 mailbox/共享内存 + SPI、SCMI 或 EL3 转发）是可信的，且控制区/状态区不映射进入任何 guest 的 stage-2、不存在 guest 可达路径。平台负责控制区完整性（如真板的 MPU/防火墙/安全岛侧校验），EL2 只校验命令字段与静态配置允许列表；命令源认证、安全岛表决与 FTTI 属平台/AoU，不在 Murus 范围（ADR-018 决定 1/2/4）。

**为什么成立**：ADR-002 规定平台细节归 `platform-*`；ADR-018 锁定的是 EL2 与平台之间的软件契约（`Platform` trait EVOLUTION + `hv-core` 校验/执行/状态语义），不是安全岛到平台的物理传输。Phase 1 QEMU 夹具仅模拟命令源（`platform-qemu-virt` 非 guest 映射的静态控制/状态区 + gdb/测试投递），不构成架构模型；Phase 2 真板须补传输、时序/FTTI、控制区完整性与安全手册证据。

**证据 ID**：`EVID-PLATFORM-EVENT`（`crates/hv-core/src/lifecycle.rs` 校验单测、`crates/platform-qemu-virt/src/fixture.rs`、`tools/test-vm-restart.py` 断言 `qemu-4vm-vm-restart` 中控制/状态区不进入 guest stage-2 且非法/陈旧/重复命令被拒绝且不影响运行 VM；Phase 2 真板传输证据留待 `platform-*` 与安全岛）。

**失效后果**：若控制区被映射进 guest stage-2 或被 guest 写入，guest 可伪造重启/状态；若平台不校验命令源，EL2 的静态允许列表与 seq 校验不能阻止恶意命令。Phase 1 由静态配置校验与 QEMU 夹具失败负例覆盖；真板由平台安全手册与 FTTI 证据覆盖。

## AOU-034 外部重启是平台事件面，非 guest hypercall（批次 7，ADR-018）

**假设**：外部单 VM 重启的唯一入口是 `Platform` 事件通道（`poll_platform_command`）与静态配置允许列表（`Config::restart_allowlist`，默认空、构建期生成、运行时不解析 TOML/DTB）；EL2 不内建看门狗/健康策略/自动重启，只执行平台/安全岛已决定的命令。`HVC #0`–`#5` 与批次 6 的 `HVC #6` 语义不变，不新增任何 guest hypercall；平台控制区/状态区不映射任何 guest stage-2（ADR-018 决定 2/3/5）。

**为什么成立**：ADR-008 已裁决单 VM 分区重启属静态分区基础设施；guest 不可信且崩溃/halted 的 VM 不能自救，故恢复决定必须来自平台/安全岛；把命令入口放在平台事件面而不是 guest hypercall，避免扩大 guest 攻击面（ADR-018 备选已否决 guest hypercall 与 EL2 看门狗）。静态 allowlist 由构建期配置生成并经校验器拒绝未知/重复名称（`ErrorCode::RestartAllowlist`=0x02C）。

**证据 ID**：`EVID-PLATFORM-EVENT`（`make test SCENARIO=qemu-4vm-vm-restart`：`qemu-4vm-full` 仅允许 `service`/`guest1`，`primacy` 未允许、未知动作、重复/陈旧 seq、目标未 halted、seq=0 均确定性拒绝且运行 VM 状态/调度不受影响；`qemu-4vm-virtio` 默认空 allowlist 拒绝全部外部重启；`make check` 的主机单测覆盖 `evaluate_command` 与配置校验；`tools/check-platform-boundary.py` 允许清单只含冻结契约根）。

**失效后果**：若增加 guest hypercall 入口或运行时可变 allowlist，会扩大攻击面或让不可信 guest 重启其它 VM；若 EL2 自动重启，安全岛职责与 FTTI/认证边界被破坏。负例测试与边界检查失败时应阻断合并。

## AOU-035 QEMU 状态/控制夹具不是架构模型（批次 7，ADR-018）

**假设**：`platform-qemu-virt` 的控制/状态区（`fixture.rs`）只是 QEMU 产品形态的确定性测试夹具，用于模拟可信安全岛命令源与状态读回；它不锁定真板传输形态（真板可为 mailbox+共享内存+SPI / SCMI / EL3 转发），也不进入 `hv-core` 的架构边界。命令字段经平台规范化后交给共享的 EL2 `evaluate_command`/`reset_vm`/状态发布路径；测试通过 gdb 投递仍走同一产品路径，不存在 test-only 绕过或直接调用内部复位函数（ADR-018 决定 5）。

**为什么成立**：QEMU 无真实安全岛硬件；把夹具放在 `platform-*` 可保持 `hv-core` 板级无关，同时让 Phase 1 能在 QEMU 上验证共享契约。`platform-trait-1.3.0` 的新方法均有默认实现，其它平台无需实现夹具。

**证据 ID**：`EVID-PLATFORM-EVENT`（`crates/platform-qemu-virt/src/fixture.rs` 的夹具说明与静态布局；`tools/test-vm-restart.py` 通过 gdb 写控制区并断言状态区/日志、命令全部经 EL2 产品日志 `[Murus] external restart ...`/`[Murus] vm-state ...`）；`doc/platform-trait-freeze.md`（`platform-trait-1.3.0` EVOLUTION 记录）。

**失效后果**：若夹具成为架构依赖或测试绕过 EL2 校验，Phase 2 真板移植会返工且测试证明力失效；若夹具状态区映射进 guest stage-2，会破坏隔离边界。平台边界检查与场景断言应阻断此类改动。

## AOU-036 SMMU owner 复位重建的证据门（批次 7，ADR-017 INV-10/ADR-018）

**假设**：Phase 1 中 SMMU owner（`service`）的外部/自复位按同一 program-then-lock 五步重建：清 `SMMU_LOCKED`/`SMMU_PROBE_DONE`/审计寄存器快照、重载 shim 入口与描述符、重新枚举（ID 快照复核）→审计→lock（切 locked stage-2、SMMU MMIO Access::None）→锁后写 probe（`state_unchanged=1`）→切 Linux；未锁定前不放行 DMA/进入 Linux。若真板/未来配置无法保证安全重建，则配置/命令校验必须确定性拒绝该 owner 重启并记录，不得静默破坏 SMMU 状态（ADR-018 决定 3）。Phase 1 QEMU 采用安全重建路径并已实跑；真板的 SMMU 失败处置/核心所有权回退与内存别名/secure 通道证据留 Phase 2。

**为什么成立**：QEMU SMMUv3 模型仅功能子集（AOU-023/025）；`service` 复位必须重建 SMMU 状态，否则旧 lock/table 状态会与新分区不一致。批次 7 的 `qemu-4vm-vm-restart` 已断言五步日志重新出现与 `state_unchanged=1`，其它 VM 不被重启。真板的 SMMU 行为、失败回退与时序仍属 Phase 2 证据门。

**证据 ID**：`EVID-SMMU-OWNER-REBUILD`（`make test SCENARIO=qemu-4vm-vm-restart`：service 故障→外部重启后日志重现 `[smmu] enumerate`、`[smmu] audit ok`、`[smmu] lock ok`、`[smmu] lock probe fault ... state_unchanged=1`、`[smmu] shim->linux switch`；`qemu-4vm-full`/`qemu-4vm-smmu-audit-reject` 回归；host 单测覆盖 owner 复位状态清理/确定性拒绝路径）。

**失效后果**：若 owner 复位跳过 shim/审计/lock/probe，可能让未受控 DMA 或旧 SMMU 状态进入新生命周期，破坏 INV-10/ADR-007；若降级则必须拒绝并保持目标 halted，不能静默继续。Phase 2 真板需补齐 SMMU 失败处置与回退证据。

## AOU-037 guest 异步故障归因与遏制边界（批次 7，ADR-017 INV-9）

**假设**：lower-EL 的 FIQ/SError（`EC` 非已知同步路径）可归因于当前被调度的 VM 时，EL2 记录 VM 名/索引、物理核、异常类别、ESR/FAR/ELR 证据，并把整个 VM 置为 halted（所有 vCPU 不再调度），其它 VM 继续运行；EL2 自身/嵌套异常与已知同步 guest fault（test-run 语义）保持原路径。QEMU 上以 GICv3 Group0 的真实 FIQ（SGI15 pending）作为激励，平台开启 Group0 路由仅服务该夹具，既有 Group1 中断语义不变（ADR-017 INV-9）。

**为什么成立**：guest 侧异步异常可能由 guest 自身设备/内存/软件引起；安全 VM 与其它 VM 的连续性要求单 VM 遏制而不是整机复位（ADR-017 INV-9）。QEMU 没有真实 SError 注入器时，FIQ 是可由 guest/平台触发的真实 lower-EL 异步路径；实现不提供 test-only 绕过，故障由 EL2 向量入口真实捕获。EL2 自身错误仍是 INV-6 的确定性安全出口，不因本假设被弱化。

**证据 ID**：`EVID-VM-ASYNC-FAULT`（`make test SCENARIO=qemu-4vm-vm-fault-isolation`：gdb 向目标核 GICR 注入 pending Group-0 SGI15，断言 `[Murus] guest async fault ...`、故障 VM 不再调度、其它 VM 启动/数据面继续、无 `platform exit status=3`/整机复位/意外 `TEST FAIL`；`make check` host 单测覆盖异步故障证据/状态编码）。

**失效后果**：若异步故障继续整机退出或未 halt 整个 VM，会破坏其它 VM 连续性；若归因过宽导致 EL2/嵌套异常被误遏制，会掩盖 hypervisor 自身故障（INV-6 回归场景失败）。场景断言与 `qemu-4vm-stage2-fault`/`qemu-4vm-nested-el2-fault` 回归应阻断。
