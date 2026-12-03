<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# 开发过程记录（NOTES.md）

本文件记录 Phase 0 实现过程中得到的**关键结论**与**实测结果**，供 Phase 1 及后续阶段直接复用，避免重新踩坑。内容分四部分：QEMU 启动参数结论、EL2 自检结果、GICv3 初始化要点、Phase 1 待修问题清单。

## 1. QEMU 启动参数结论

| 项 | 结论 |
| --- | --- |
| 机型 | `-M virt,virtualization=on,gic-version=3`（`virtualization=on` 使 CPU 复位于 EL2；`gic-version=3` 显式指定 GICv3） |
| CPU | `-cpu cortex-a72`（generic ARMv8-A 基线，不设 `-C target-cpu`） |
| 内存 | `-m $(RAM_MIB)`（=`2048`，即 2 GiB；`RAM_MIB` 由 `tools/ram_mib.sh` 从 `RAM_SIZE_MIB` 单一真值派生，不再硬编码），RAM 从 `0x40000000` 起连续 2GB（`info mtree` 确认） |
| 镜像 | `-kernel <elf>`：QEMU 按 **ELF 入口**跳转（`0x40080000`），无需 Linux Image 头部约定 |
| 串口 | `-nographic`；监控另用 `-monitor stdio`（`-nographic` 与 `-monitor stdio` 冲突，不能同时用） |
| 确定性退出 | 必须加 `-semihosting-config enable=on,target=native`（等价 `-semihosting`）：`SYS_EXIT` 的 `hlt #0xf000` 才能让 QEMU 以 guest 退出码结束进程；否则只 halt 不退出 |
| 定时器频率 | `CNTFRQ_EL0 = 0x03b9aca0` = 62.5 MHz；1ms = 62500 tick |
| GICv3 内存映射（QEMU 11.1.3） | `gicv3_dist @ 0x08000000`（0x10000）；`gicv3_its @ 0x08080000`；`gicv3_redist_region[0] @ 0x080A0000–0x080BFFFF`（0x20000 = RD 帧 0x10000 + SGI 帧 0x10000） |
| 宿主平台 | Intel Mac（x86_64-apple-darwin）；`cargo`/`rustc` 在 `~/.cargo/bin`（不在默认 PATH）；`llvm-objcopy`/`llvm-objdump` 在 `$(rustc --print sysroot)/lib/rustlib/<host>/bin/` |

**Make 关键坑**：GNU Make 对「无 shell 元字符的简单命令」走 execvp 快路径、直接用 Make 进程自身环境 PATH，`export PATH` 只对经 shell 运行的 recipe 生效。因此 Makefile 里 `CARGO`/`QEMU` 必须解析为**绝对路径**，不能依赖 `export PATH`（已在 Makefile 注释说明）。

## 2. EL2 自检结果

入口 `_start`（`.text.boot`）读 `CurrentEL` 并判断：

```
mrs x0, CurrentEL
lsr x1, x0, #2     // EL 字段
cmp x1, #2         // 2 = EL2
b.ne not_el2       // 非 EL2 → 打印错误 + 停机
```

实测：`-M virt,virtualization=on -cpu cortex-a72` 下 `CurrentEL = 0x8`（EL2），启动 banner 第 2 行输出 `[Murus] running at EL2 on aarch64`。自检逻辑正确。

> 注意：非 EL2 分支**此前有缺陷**——`b.ne not_el2` 早于栈指针设置，此时 sp=0，`bl murus_early_abort` 入栈回绕到 `0xFFFF..FFF0`，导致非 EL2 时报错路径自身崩溃（串口零字节）。现已把 `msr spsel,#1` + 栈设置移到 CurrentEL 自检**之前**（`arch/boot.rs`），非 EL2 分支才有合法栈可用。

## 3. GICv3 初始化要点（物理侧，仅 CPU0）

寄存器配置顺序与关键值（`murus-platform-qemu-virt/src/gic.rs`）：

1. `ICC_SRE_EL2.SRE = 1`（使能系统寄存器接口）
2. `ICC_PMR_EL1 = 0xFF`（**读回 0xF8**：5-bit 优先级，低 3 位 RAZ/WI，正常）
3. `ICC_IGRPEN1_EL1 = 1`（使能 group1）
4. `GICD_CTLR = (1<<4) | (1<<1)` = ARE + **EnableGrp1NS**
5. `GICR_WAKER = 0` 后轮询 `ProcessorSleep/ChildrenAsleep`（bit1/bit2）清 0
6. PPI 26（CNTHP）：`IGROUPR0`(bit26=1 group1) + `ISENABLER0`(bit26=1) + priority `0xA0`

### 踩过的坑（勿重犯）

* **GICR SGI 寄存器偏移双重累加**：`GICR_SGI_BASE = 0x10000` 是相对 RD 帧基址的偏移；而 `GICR_IGROUPR0 = GICR_SGI_BASE + 0x80 = 0x10080`、`GICR_ISENABLER0 = +0x100`、`GICR_ISPENDR0 = +0x200`、`GICR_IPRIORITYR = +0x400` **已是相对 RD 基址的完整偏移**。正确访问是 `GICR_BASE + GICR_IGROUPR0`（= `0x080B0080`），**不要再加一次 `GICR_SGI_BASE`**（否则落到 0x080C0080 = GICv3 未映射的 VLPI 帧 → Synchronous External Abort）。
* **GICD_CTLR 位布局**：`EN_GRP0=bit0`、`EN_GRP1NS=bit1`、`EN_GRP1S=bit2`、`ARE=bit4`、`ARE_NS=bit5`、`DS=bit6`。使能 group1 非安全中断要写 `(1<<4)|(1<<1)`；**误写成 `(1<<4)|(1<<0)` 只使能了 group0**，group1 中断（CNTHP）在 distributor 级永不使能 → HPPIR1 恒为 spurious（0x3ff）、中断「在 redistributor pending 但 CPU 接口看不见」。
* **VBAR 装载**：`adrp x0, el2_vector_table` 后**必须** `add x0, x0, :lo12:el2_vector_table` 再 `msr vbar_el2, x0`。`.vectors` 段 ALIGN(0x800) 落在页内偏移，`adrp` 只给页基址，缺 `:lo12:` 会导致 VBAR 指向 `0x40080000` 而非表址 `0x40080800` → 异常落到垃圾字节。
* **stage-2 S2AP 编码**：stage-2 的 S2AP[1:0] **不同于** stage-1 AP：`0b00`=禁止、`0b01`=只读、`0b10`=只写、`0b11`=读写。可读可写分区必须写 `0b11`，写 `0b00` 会导致 guest 数据访问 Permission fault（EC=0x24）。
* **VTCR_EL2.SL0 编码（4KB 颗粒）**：`0b00`=Level 2、`0b01`=Level 1、`0b10`=Level 0（无效）、`0b11`=Level 3。要「从 Level-1 开始」必须 SL0=`0b01`（`VTCR_EL2 = 0x3560`）。

## 4. Phase 1 需要修正的架构问题

以下为 Phase 0 原型中已知的简化/缺口，Phase 1 必须处理：

1. **guest FP/SIMD 上下文**：Phase 0 不保存/恢复 V0–V31/FPCR/FPSR（AOU-007 依赖 guest 不用 FP）。接 Linux/Android guest 时必须补全，或用 `CPTR_EL2.TFP` 懒保存策略；同时按需屏蔽 SVE 且不得谎报 ID 寄存器。
2. **vGIC / vTimer**：guest 虚拟中断投递（`ICH_*` 寄存器、LR 注入、维护中断）整体缺失——没有 vGIC 就无法投递虚拟中断，`CNTV_CTL_EL0/CNTV_CVAL_EL0` 目前只是保存/恢复，未虚拟化。
3. **stage-2 细粒度映射**：目前只有 2MB block 映射；guest MMIO 直通（Device 属性、4KB Level-3 页）留待 Phase 1。
4. **多核 SMP**：GIC 只初始化 CPU0 的 redistributor；SMP 需逐核 redistributor 初始化 + 跨核上下文/调度。
5. **EL2 栈重入**：trap 入口每次重置 EL2 栈到 `__stack_top`（防止 Rust frame 泄漏累积），但**嵌套 trap（trap 中再 trap）未处理**——当前 GIC/timer 路径不会重入，Phase 1 引入 vGIC 维护中断后需重新审视。
6. **中断控制器 trap**：`ICC_*` 系统寄存器被 guest 访问时的 trap（`ICH_HCR_EL2` 策略）未实现。
7. **定时器虚拟化模型**：Phase 0 直接用 `CNTHP`（EL2 物理定时器）驱动轮转，guest 侧 `CNTV`（虚拟定时器）只保存/恢复、不虚拟化；Phase 1 需定稿 offset 方案或按 guest 重装 `CNTV_CVAL`。
8. **semihosting 退出**是调试机制，生产平台需替换为真实关机/复位路径。
9. **guest 加载**目前是「启动时把 `include_bytes!` 的 stub 复制到分区」的静态方式；Phase 1 需定稿 guest 镜像格式与加载校验（对齐、大小上限、magic 头）。
