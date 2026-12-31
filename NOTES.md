<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# 开发过程记录（NOTES.md）

本文件记录 Phase 0/Phase 1 实现过程中得到的**关键结论**与**实测结果**，供后续阶段直接复用，避免重新踩坑。内容分五部分：QEMU 启动参数结论、EL2 自检结果、GICv3 初始化要点、Phase 1 待修问题清单、M1 实现记录。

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

1. **guest FP/SIMD 上下文（M1 处理）**：M1 采用 deny-and-hide —— `CPTR_EL2.TFP/TZ=1` 拒绝 guest FP/SIMD/SVE 访问，同时把 guest 可见 `ID_AA64PFR0_EL1` 的 FP/AdvSIMD/SVE 位报告为无实现（AOU-013，AOU-007 已 retired）。未采用保存/恢复或 TFP 懒保存的原因：`tools/fp-audit.sh` 硬门禁禁止 EL2 可执行段出现任何 FP/SIMD/SVE 指令，而保存 V0–V31/FPCR/FPSR 必然需要 EL2 执行 FP 指令。Linux/Android guest 需要 FP 时须在后续里程碑重新评估该门禁与上下文实现。
2. **vGIC / vTimer**（M2 已处理，见 §6）：guest 虚拟中断投递（`ICH_*` 寄存器、LR 注入、维护中断）、`CNTVOFF` 虚拟定时器模型已接入；SPI/SGI 注入与抢占优先级仍未完整。
3. **stage-2 细粒度映射（M1 处理）**：Stage2Builder 已支持 4KB Level-3（非 2MB 对齐区间与 4KB 设备页）和每区间独立 MemAttr/Access/XN；默认配置把每个 VM 的虚拟 PL011 映射为 Device-nGnRnE 只读 XN 页。
4. **多核 SMP**（M2 已处理，见 §6）：逐核 redistributor/定时器/vGIC 与每核调度器已接入；默认三 VM 静态绑定 pCPU 0/1/2。
5. **EL2 栈重入**（M2 已处理，见 §6）：lower-EL 入口仍每次重置到当前核 EL2 栈顶；EL2 自身异常向量不再重置 SP，改为每核显式嵌套深度计数（`EL2_NESTING`）。在 EL2 处理路径中再次取异常时，嵌套路径只打印 `nested EL2 exception`（或非嵌套的 `unexpected EL2 exception`）、ESR/ELR 并以退出码 5 终止，不返回、不取日志锁；维护中断路径的故障注入用例 `make test-inject-nested` 覆盖该路径（AOU-017 已闭环）。
6. **中断控制器 trap**（M2 部分处理，见 §6）：guest 通过 ICC_SRE_EL1/ICC_PMR_EL1/ICC_IGRPEN1_EL1 使用虚拟 CPU 接口，EL2 配置 ICH_HCR_EL2/ICH_VMCR_EL2；ICC_* 陷入策略与多 vCPU 仍不完整。
7. **定时器虚拟化模型**（M2 已处理，见 §6）：采用每 VM `CNTVOFF` 偏移模型；guest `CNTV_CTL/CVAL` 保存/恢复，EL2 检查到期并向 vGIC 注入 INTID 27。
8. **semihosting 退出（M1 处理）**：hypervisor 级退出已走真实 `PSCI SYSTEM_OFF`（正常）或 `SYSTEM_RESET`（异常）路径；semihosting 仅在 `test-run` feature 下保留，用于 CI 的确定性 `TEST PASS`/退出码。guest 级 PSCI 子集属 M2（见 §6）。
9. **guest 加载（M1 处理）**：镜像格式已定稿（magic `0x5552554D`、version 1、64B 头、4KB 对齐、64MiB 上限、CRC-32），构建期 `murus-config` 校验并包装为 `.mimg`，运行时启动前再次校验才复制到配置分区；非法镜像按配置错误路径启动失败。

## 5. Phase 1 M1 实现记录（2026-12）

* **配置驱动**：`crates/platform-qemu-virt/config/default.toml` 声明 instrument/adas/service 三个 stub VM（各 8MiB，base `0x50000000`/`0x51000000`/`0x52000000`，虚拟 UART `0x0a000000`/`0x0a001000`/`0x0a002000`，descriptor 位于分区 `+0x6000`）。构建期 host 工具 `murus-config` 解析/验证 TOML，生成 const `MURUS_CONFIG` 与嵌入镜像；运行时 `hv-core` 仅接收生成数据并再次校验，不引入 TOML 依赖。启动日志打印配置名与哈希。
* **验证器**：配置互不重叠/对齐/落在 RAM、镜像范围与随机化镜像校验（magic/版本/类型/对齐/大小/CRC）、pCPU 绑定唯一、TDM 预算（`period_us`、`sum(budget_us) <= period_us`、安全 VM 不入槽、引用存在、vCPU 不重复）、中断路由/直通 MMIO/virtio 区域不冲突等；错误有稳定 `ErrorCode` 数值。`crates/config-tool/tests/fixtures/` 含 14 个非法夹具 + 1 个合法 3-VM 夹具，`make test`/CI 运行。
* **VM 数配置化**：`VmId` 已配置化为索引，调度器/VM 表按 `config.vms.len()` 初始化，stage-2 表池静态分配（每 VM 16 表，3 表即可容纳默认配置），不再硬编码 VM0/VM1 基址常量与单例调度器。
* **虚拟 UART 与日志**：每个 VM 有独立虚拟 PL011 页（MMIO trap 模拟）；EL2 识别 guest 对 DR/FR/CR 等寄存器的访问，把 TX 字节按行路由到 UART1（`0x09040000`），并在每行前加配置声明的 VM 标签（`[instrument] `、`[adas] `、`[service] `）。UART0/stdio 只走 hypervisor 日志。QEMU 参数显式给第二个 PL011：`-serial stdio -serial file:target/murus-vm-uart.log`。默认测试日志出现三行 `[<name>] guest`。
* **FP/SIMD**：deny-and-hide（见 §4 第 1 项与 AOU-013）。`ID_AA64PFR0_EL1` 的 FP/AdvSIMD/SVE 位被屏蔽，guest 访问陷入后按 guest fault 处理；没有测量 TFP 懒保存开销，因为没有实现保存/恢复（这是与 prompt 字面要求的已知偏差，理由见 AoU）。
* **退出路径**：`test-run` 模式保留 semihosting 以便 CI 得到确定退出码；普通构建在 hypervisor 级退出时调用 PSCI `SYSTEM_OFF`（正常）或 `SYSTEM_RESET`（异常），并在 UART0 打印状态。guest 级 PSCI 模拟在 M2 接入。
* **实测**：`make build`、`make test`（hv-core + murus-config 负向夹具）、`cargo test --doc --workspace`（18）、交叉/主机 clippy、`make test-run`（`TEST PASS (switches = 12)`，三 VM 标签日志）、`make test-inject`（guest fault + `TEST FAIL`，退出码 4）、`python3 tools/unsafe_check.py`（83 处集合相等）均通过；`tools/fp-audit.sh` 在干净重建后的最终 ELF 为 0 命中。
* **待办（M2 起）**：SMP/每核调度/PSCI 模拟、vGICv3/vTimer、虚拟 UART 中断（RX/IRQ，属 vGIC 投递路径）、Linux guest/DTB/virtio、SMMU 与 4-VM/TDM 测量。

## 6. Phase 1 M2 实现记录（2026-12）

* **SMP 与每核调度**：`Makefile`/CI 使用 `-smp 4`；默认配置 `smp = true`，三 VM 分别绑定 pCPU 0/1/2。主核用 PSCI `CPU_ON`（SMC64，target MPIDR=核索引）启动次核；每次核初始化自身 GICR（stride `0x20000`）、EL2 定时器、vGIC 与调度器。没有 VM 的核（如核心 3）idle。**踩坑**：QEMU `cortex-a72` 的 `mp-affinity` 是 1/2/3；`-smp 1` 时 CPU_ON 返回 -2。
* **guest PSCI 子集**：HVC 与 TSC 捕获的 SMC 均进入模拟；VERSION=1.0、FEATURES、CPU_OFF/AFFINITY_INFO/CPU_ON/SYSTEM_OFF/SYSTEM_RESET（只影响当前 VM），CPU_SUSPEND 不支持；vCPU0 之外的 CPU_ON 返回 INVALID_PARAMS。**踩坑**：被捕获 SMC 的 ELR_EL2 指向 SMC 指令本身，需手动 `pc += 4`；HVC 的 ELR 已指向下一条，不能重复推进。`HDC`/`TID3` 位曾写错（HCR_EL2.TID3 是 bit 15，bit 29 是 HCD，置错会禁用 guest HVC）。
* **vTimer**：每 VM `CNTVOFF_EL2 = 装载时 CNTPCT`；切换时恢复 `CNTV_CTL/CVAL` 与 `CNTVOFF`；EL2 按 guest 虚拟计数器比较 CVAL，到期注入虚拟定时器 INTID 27。stub 以约 2ms TVAL 自测并打印 `vtimer`。
* **vGICv3**：`ICH_HCR_EL2` 开 En + Group1 deactivation maintenance；LR 带 **EOI 位（bit 41）**，否则 guest EOI 不产生维护中断；维护 PPI 25 为 level，处理程序读 MISR/EISR 并清除 State=Invalid 且 EOI=1 的 LR（不清理会风暴）。QEMU cortex-a72 有 4 个 LR；每个 VM 另有 8 项软件待注入队列（`crates/hv-core/src/vgic.rs`，去重、FIFO、满丢弃）。当前只注入 INTID 27。
* **guest stub**：向量表仅保留 Current-EL SPx IRQ 槽；IRQ 处理先 EOI/disarm 再打印；`stub_print` 期间屏蔽 IRQ 保证输出行原子性；镜像保持 < `0x1000`，避免覆盖分区 `+0x1000` 的计数器。
* **嵌套 trap 与故障注入**：EL2 向量表不再为 EL2 自身异常重置 SP；每核维护 `EL2_NESTING` 深度，handler 进入/退出时增减；`el2_unexpected_handler` 区分 `nested`/`unexpected` 并确定性退出 5。`vgic_handle_maintenance` 标记 `#[inline(never)]` 提供符号；`tools/inject-el2-nested.sh` 在该符号处断下并把 PC 改写为 0，验证维护中断路径中的嵌套 EL2 异常被识别（`make test-inject-nested`，QEMU 退出 5，日志含 `nested EL2 exception`）。
* **验证**：`make test-run` PASS（出现 `[vgic maint]`、三核 `[switch]` 行、每 VM `psci`/`smc`/`guest`/`vtimer`）；`make test-inject` 与 `make test-inject-nested` PASS；host `murus-hv-core` 与 `murus-config` 测试、21 doctest、交叉/主机 clippy、`tools/fp-audit.sh`（0 命中）、`python3 tools/unsafe_check.py`（160 处集合相等）。
* **已知缺口**：vGIC 优先级/抢占、SPI/SGI 注入、多 vCPU/CPU_ON 次级 vCPU 未实现；虚拟 UART 中断未接；M3 Linux/DTB/virtio 未开始。


## 7. Phase 1 M3 实现记录（2026-12）

* **主机侧 DTB**：`crates/config-tool/src/dtb.rs` 在构建期按 `VmKind::Linux` 生成每个 Linux VM 的扁平设备树，`config-tool` 写入 `MURUS_DTB_<n>` 的 const 字节数组；运行时 `crates/hv-core/src/fdt.rs` 只做拷贝，不解析 DTB。Linux 入口 `x0` 指向分区顶部的 DTB 页（`FDT_MAX_SIZE=8192`，位于 `partition.top - 0x2000`），不再写入口描述符。DT 含 GICv3、虚拟定时器 PPI 27、PL011（含 `arm,primecell-periphid`、时钟、IRQ+32）与 virtio-mmio 节点；属性与 stage-2 由 M3 测试验证。
* **GICv3 陷阱**：`crates/hv-core/src/vgic_mmio.rs` 提供每 VM 的 GICD/GICR 状态机；GICD（0x08000000/0x10000）与 GICR（0x080a0000/0x20000）在 Linux stage-2 中被 trap，EL2 按 MMIO 写/读模拟最小寄存器集，使 Linux 的 GICv3 初始化与 vGIC 运行；`vgic.rs` 继续负责 LR 注入、维护中断和虚拟定时器。AOU-021。
* **virtio-mmio 链**：`crates/hv-core/src/virtio.rs` 为每个配置设备分配 4 KiB 共享页（`VIRTIO_PAGES`）。owner stage-2 为只读（每次写都 trap），服务 VM 以 canonical ReadWrite + `virtio_alias_base()`（+0x01000000）ReadOnly alias 映射，所有映射 Device-nGnRnE（`config::virtio_stage2_attributes` 主机单测）。owner 的原始寄存器写由 EL2 放大到共享页，并通过服务 mailbox 通知服务 VM；feature 选择、队列配置和每队列视图全部由服务 VM 实现（`service_show_queue`），EL2 不解析 feature/queue 语义。owner 的读直接来自只读共享页；服务 VM 经 alias 写 `InterruptStatus` 通知 owner。服务 VM 停机时 owner 写被丢弃并计数，但允许写 status=0 复位。
* **Linux/service VM**：ADAS Linux 以 `root=/dev/vda` 挂载 ext2 rootfs，init 用 `murus.role=service` 区分角色；服务 VM 从 initramfs 运行 `murus-service`（静态 C 后端），经 `/dev/mem` 映射共享页与 peer RAM，提供 blk/net/vsock 的内部后端（RAM disk、loopback、文件/echo）。内核启用 `DEVMEM=y, STRICT_DEVMEM=n`（仅测试后端需要）与 GIC/PSCI/PL011/VIRTIO/VSOCKETS。
* **FP/SIMD**：M3/M4 静态 1:1 绑定下 `CPTR_EL2=0`，guest Linux 直接使用 FP/SIMD；M5 TDM vCPU 分时由 EL1 helper 保存/恢复 `q0–q31`/`FPCR`/`FPSR`（AOU-029）。EL2 本身始终不执行 FP/SIMD（`fp-audit` 0 命中）。
* **验证**：`tools/test-m3.py normal` 断言三方 VM 启动、rootfs 挂载、net/vsock 测试；`sa004` 断言 `[adas] SA-004-1 stress: PASS`、`[adas] SA-004-2 service halt observed`、`[Murus] virtio write dropped: service backend halted`、`[adas] SA-004-2 guest still alive`、`[adas] SA-004-3 unauthorized alias write` 与预期 `[Murus] guest fault vm1`。证据：`EVID-M3-BOOT`、`EVID-SA004-1/2/3`。主机测试（55 hv-core + 9 config-tool 单元 + 2 集成 + 25 doctest）、交叉构建、`make test-run`、`make test-ipc`、`make test-ipc-linux`、`fp-audit`、`unsafe_check`（287 处集合相等）保持通过；CI 新增 `m3-end-to-end` job（检出 guests/service-vm、构建 Linux 工件后跑 normal/sa004）。
* **通用 IPC**：`crates/hv-core/src/ipc.rs` 提供静态单向共享通道（8 KiB）与 `HVC #4` doorbell；`crates/config-tool` 解析 `[[ipc]]`，`boot.rs` 仅向 sender/receiver 映射；pending 门铃按 per-VM bitmask 合并，目标下次 EL2 进入时注入配置虚拟 IRQ；EL2 不解析 payload。`tools/test-ipc.py` 用两个 bare-metal VM 验证 `ipc sent` / `ipc recv ping`；文档见 AOU-030、ADR-013。Linux VM 通过 host DTB 的 `murus,ipc` 节点发现端点，内置驱动 `guests/kernel/driver/murus-ipc.c` 提供 `/dev/murus-ipcN`；`make test-ipc-linux` 验证 ADAS sender/service receiver 的 `send PASS`/`recv PASS`，见 AOU-031、ADR-014。
* **已知边界**：服务 VM 的后端故障恢复仅覆盖停机丢弃/status=0 复位；宿主 PCIe/SMMU 已在 M4 接入（stage-2 STE 与锁定 root 见 §8），4-VM/TDM 已验收（M5）。M3 的 EL2 feature/queue 语义镜像偏差已消除。

## 8. Phase 1 M4：QEMU SMMUv3 与 program-then-lock

* **平台**：`crates/platform-qemu-virt/config/m4.toml` 使用 `-machine virt,virtualization=on,gic-version=3,iommu=smmuv3`；service VM 配置 host PCIe 设备 `virtio-blk-pci`（host ext2）、`virtio-net-pci`（socket netdev）、`virtio-serial-pci`+Unix chardev。QEMU 11.1.3 无 `vhost-vsock-pci`，未使用；host 设备位于 SMMUv3 之后（host DT `iommu-map` 将 RID 映射到 SID=RID）。
* **两阶段启动**：service 分区先运行 `crates/smmu-shim`（no_std、无堆、IRQ 屏蔽、单线程），入口描述符扩展为 SMMU 基址/流表地址/日志大小/注入标志/栈等字段；shim 搬运构建期流表并写 CR0/STRTAB（program-then-lock），以 `hvc #2` 通知 EL2；EL2 在 `smmu_config_done` 中读回全部 64 项流表与 21 个寄存器，验证表哈希、状态哈希、只读 ID 快照后，构建/切换到 service 的 locked stage-2（PCIe ECAM/32-bit/64-bit MMIO/IO 映射，SMMU MMIO `Access::None`），`TLBI`+`DSB`/`ISB`；shim 随后写一次 SMMU（`STRTAB_BASE_CFG` 等）触发 stage-2 fault，EL2 `smmu_handle_probe_fault` 断言寄存器未变，再切 Linux（x0=DTB）。审计失败路径打印 `[smmu] audit failed ... refusing to lock; service VM Linux not entered` 并保持 Linux 不运行；`hvc #3` 用于 shim 失败上报。
* **流表与 SMMU 硬件细节**：线性流表 64 项×64 字节（4 KiB），每项 64-bit word0 有效/配置位；service host SID 0x8/0x10/0x18 为 stage-2 STE（S2VTCR/S2VMID/S2TTB 指向 0x4F100000 固定 locked stage-2 root），其他为 abort；QEMU SMMUv3 CR0 写前需配置 GBPA（reset 0x1000），STRTAB_BASE_CFG=LOG2SIZE(6)|FMT=0，CR0=SMMUEN；审计寄存器集合见 `crates/hv-core/src/smmu.rs`（21 个，含 IDR0/IIDR/AIDR、CR0/CR1/CR2/GBPA/IRQ_CTRL/GERROR、STRTAB/CMDQ/EVENTQ 基址与读写指针）。
* **枚举（步骤 4）**：QEMU 单 MMIO 窗、无 EL3/secure 固件、无 MMIO 别名、无 power/clock/reset 控制；日志 `[smmu] enumerate channels: mmio=checked alias=N/A qemu-single-window secure_el3=N/A qemu-no-el3 power_clock_reset=N/A qemu-virt`。Phase 2 真板需重做（AOU-023）。
* **QEMU 踩坑**：Cortex-A72 stage-2 输出地址宽度需 `VTCR_EL2.PS=0b010`（40-bit），否则 4 GiB 以上 ECAM（0x4010000000）映射触发 translation fault；QEMU PCIe host 的 64-bit MMIO 需在 guest FDT 中以 32-bit IPA 别名（0x0e0000000）给出；`pcie` `ranges` 每窗 7 cells（3 child + 2 CPU + 2 size）；guest DT 不登记 SMMU 节点/iommu-map。
* **证据与命令**：`make test-m4`（`normal`）：断言审计/锁定/锁定后写 fault/`state_unchanged=1`/shim→Linux 顺序、service Linux `pci-host-generic`/`virtio-pci` 绑定与 host virtio-blk `[vda]`；`make test-m4-sa003`：`inject_unauthorized` 流表项被审计捕获并拒绝锁定。证据 ID：`EVID-M4-SMMU-WINDOW`、`EVID-M4-SA003-1`、`EVID-M4-SA003-3`、`EVID-M4-PCIE`、`EVID-M4-HOST-DATA`。`make test-m4 normal` 还验证 ADAS net/vsock 端到端与 rootfs 挂载；主机测试 55（hv-core）+ 8（config-tool 单元）+ 2（集成），doctest 25，unsafe 清单 287 处集合相等。
* **ADR-008 控制接口登记**：`HVC #2`（capability=服务 VM 的 shim 角色；调用者=无中断 EL1 shim；失败语义=审计失败拒绝锁定并停机/不进入 Linux、`hvc #3` 失败上报；证据 ID=`EVID-M4-SA003-1`/`EVID-M4-SMMU-WINDOW`）；`HVC #3`（capability 同上；调用者=shim；失败语义=配置失败终止该 VM；证据 ID=`EVID-M4-SMMU-WINDOW`）。
* **已知缺口**：QEMU SMMU 模型仍为功能子集（无 EL3/别名/power 通道，Phase 2 真板复核）；host PCIe DMA 已使用 stage-2 STE 翻译。host PCIe 数据面（ADAS net/vsock/blk 经 service VM 后端）已由 `make test-m4 normal` 端到端验证；service 用户态 `murus-service` 已接入 host ext2/socket netdev/Unix chardev；QEMU 11.1.3 无 vhost-vsock-pci，vsock 宿主演化为串行 chardev 等价路径。

## 9. Phase 1 M5 实现记录（2026-12）

* **4-VM 参考配置**：`crates/platform-qemu-virt/config/m5.toml` 固定仪表 1 vCPU@pCPU0（128MB）、ADAS 1 vCPU@pCPU1（256MB）、服务 VM 1 vCPU@pCPU2（256MB）、Android Linux 替代 2 vCPU@pCPU3（1GB）；共 5 vCPU / 4 pCPU。Android 的两个 vCPU 通过 PSCI CPU_ON 上线，`VMPIDR`、GICR 帧与 DT CPU 节点按 vCPU 展开；启动日志确认 `[android] CPU1: Booted` 与 `smp: Brought up 1 node, 2 CPUs`。
* **TDM 执行**：pCPU3 `period_us=2000`，槽位 `{vm=3,vcpu=0,1000us}`、`{vm=3,vcpu=1,1000us}`；`Scheduler` 选择当前槽位并在每次切换后用槽位预算重装 CNTHP。安全 vCPU 不在表中（M1 验证器保证）。
* **测量**：`m5-measure.toml` 打开 `tdm_measure`；本次 QEMU TCG 运行 2460 个样本（vCPU0 1363 / vCPU1 1097）。预算 1000us 下 vCPU0 均值 6.66ms、p50 6.65ms、p99 16.49ms；vCPU1 均值 6.57ms、p50 7.00ms、p99 13.76ms。QEMU 11.1.3 / Darwin x86_64 TCG 环境，详细统计与限制见 `https://github.com/MurusHV/docs/blob/develop/murus-archive/design/m5-tdm-report.md`；数字标注「占位 guest 测得」，不作为真板实时性结论。
* **确定性退出与测试**：`make test-m5`（`tools/test-m5.py`）依次运行 boot（4 VM、Android 2 CPU、ADAS net/vsock PASS）、tdm（vCPU0/1 均有样本）、test-run（`TEST PASS`，4 VM）。test-run 需 QEMU `-semihosting-config enable=on,target=native`；`TEST PASS` 到 QEMU 退出实测约 15ms。
* **platform trait 冻结**：`platform-trait-1.0.0` 记录于 `https://github.com/MurusHV/docs/blob/develop/murus-archive/design/platform-trait-freeze.md`；`tools/check-platform-boundary.py` 静态检查平台只引用 `Platform`/`El2Irq`/`config`/`boot`；CI 化。
* **需求追踪**：`tools/traceability.py` 扫描带 `# Examples` 的公开项，生成 `../docs/murus-archive/design/traceability-report.md` 并在 CI 执行 `--check`；当前 90 个需求条目全部有 doctest 或书面豁免（25 doctest + 65 书面豁免）。
* **宿主/依赖**：本机 QEMU 11.1.3（Darwin x86_64），交叉 Rust 1.99.1；Linux guest 工件来自 `tarball/m3`，M5 不重新构建 guest 侧。
* **门禁**：主机测试 55（hv-core）+ 8（config-tool 单元）+ 2（集成）、doctest 25、交叉/主机 clippy、`fp-audit`、`unsafe_check`（287 处集合相等）、REUSE（118/118）、`make build`、`make test-run`、`make test-m3`、`make test-m4`、`make test-m5` 通过；`test-inject` 受本机 gdb Python 3.14 动态库缺失影响未复跑（历史 M2 通过）。
* **已知边界**：服务 VM 的后端故障恢复仅覆盖停机丢弃；M4 SMMU 模型为 QEMU 子集（见 §8）；本机 `test-inject` 受 gdb Python 3.14 动态库缺失影响未复跑（历史 M2 通过，CI 有 Linux 配置）。M5 TDM 测量为 QEMU TCG 占位数据，真板时延留 Phase 2。

## 10. Phase 1 收尾修复与交互 console（2026-12-21）

* **M4 timer 风暴**：`hv_irq_handler` 在 shim 窗口内遇到 timer IRQ 时，早退路径现在重新装载 CNTHP（与 `switch_next` 相同 1 ms quantum），避免 level-triggered PPI26 立即重挂导致 shim 停在入口；QEMU 11.1.3 与 10.x 的 `test-m4 normal/sa003` 均通过。
* **CI 真实失败定位**：run `50803327999`、`50809912101`、`50812757787` 的 `build-and-test` 均在最后一步 REUSE 失败；M3/M4 两个 job 成功，但不等于整个 CI 成功。本机系统 Python 3.9 只能安装 REUSE 5.1.1，其在 clean checkout 与 shallow clone 上通过；CI 的 Python 3.12+ 运行 REUSE 6.3.0，最终在 `NOTES.md` 的正文中把字面的 SPDX 许可证标识当成第二条许可证表达式。已去掉该正文中的冒号字面，并继续在 CI 临时 venv 中显式安装 `reuse==6.3.0`；失败时输出详情。当前 workflow 使用 `actions/checkout@v6`（Node24）、composite rust-toolchain 与 Docker cargo-deny，不含 Node 20 runtime 警告来源。
* **入口与测试体验**：`make run` 改为 `-serial mon:stdio`，支持 `Ctrl-A x`；`m3-console.toml` + `make console` 提供 UART1 TCP 4444 交互焦点（ADAS=2、service=3）；M3/M4/M5 测试输出阶段化、非静默；语义目标 `test-linux-virtio`/`test-smmu-pcie`/`test-4vm` 等与旧名并存。
* **交互 console 架构**：UART0 保留 hypervisor 日志，UART1 由 EL2 mux 路由到 UART0 或某 VM 的虚拟 PL011 RX FIFO；`console_escape` 默认 Ctrl-A，`console_shell` 仅测试配置启用；平台 trait 追加四个默认方法并登记为 `platform-trait-1.1.0`（ADR-015）。焦点/暂停不改变调度、绑定或 guest 可见状态。
* **构建健壮性**：`guest-stub`/`smmu-shim` 的 EL1 入口汇编要求 clang 兼容的汇编器（`--target aarch64-none-elf`）；`cc` 仅在它本身就是 clang 时被接受，普通 GCC `cc` 会以清晰错误拒绝，因此 **clang 是硬性前置**。
* **配置关系**：M5 `m5.toml` 是独立 4-VM/TDM 验收夹具，不继承 M4 SMMU/PCIe host 设备；Phase 2 累积参考配置与真板边界见 `https://github.com/MurusHV/docs/blob/develop/murus-archive/design/phase2-preflight.md`，避免误读为量产组合。

## 11. 重构批次 4：console 与单 UART（2026-12-26）

* **双 UART 语义（`qemu-4vm-console`）**：UART0 是完整日志通道（EL2 + 所有 VM 带 `[vmname]` 行，含焦点镜像），UART1 只输出焦点 VM 原始流与 `[murus-console]` 控制消息；`log-only` 时所有 guest 行带标签进 UART0；前缀 + `p` 只暂停/恢复 guest 行，前缀 + `?` 显示各 VM `rx-dropped` 与 `tx-dropped`；双按前缀发送字面字节；`0`/`1..n` 焦点提示使用配置中的通用 VM 名与当前前缀。
* **escape 可配置**：默认 `Ctrl-A`（`0x01`）；`[hypervisor] console_escape` 或构建期 `CONSOLE_ESCAPE` 覆盖（`make run`/`make test` 可用，接受 `0x1d`、`Ctrl-]`、`^]` 等）；允许非打印控制字节，拒绝 NUL/可打印/CR/LF/TAB/退格/ESC/Ctrl-C/Ctrl-D/Ctrl-Q/Ctrl-S/Ctrl-Z，非法值配置生成阶段报错并列出允许范围与示例；`Plan:`/启动日志打印实际前缀字节与按键名；核心/平台提示不写死 Ctrl-A。
* **连接与 QEMU monitor**：统一 `nc 127.0.0.1 4444`（`CONSOLE_PORT`/`--console-port` 覆盖），不再需要额外串口转发工具；`make run` 当前终端为 QEMU monitor（`-monitor stdio`），输入 `quit` 回车退出；`-echr` 与 EL2 前缀不同（默认 `0x1d`，前缀 `0x1d` 时 `0x02`），EL2 前缀只从 nc/TCP console 通道消费。旧“`Ctrl-A x`/`Ctrl-C` 退出”说明仅保留为历史。
* **交互与日志**：guest init 使用控制终端（`setsid -c`/`cttyhack`），无 `can't access tty` 警告，Ctrl-C/作业控制可用；DTB bootargs 去掉 `keep_bootcon`（保留 `earlycon`），断言每个 Linux VM 的 `Freeing unused kernel memory` 只出现一次。
* **单 UART 目标形态**：`qemu-4vm-single-uart` 单 chardev、`-monitor none`，EL2 与所有 VM 带标签日志和输入 mux 同通道；焦点 VM 原始流、非焦点带标签行、`log-only` 全部带标签；输出进入静态有界 TX 环并由 EL2 timer 路径非阻塞排空，满时丢弃计数可见。平台 trait 升至 `platform-trait-1.2.0`（追加 `console_output_dropped`），双串口仅是测试夹具（ADR-016）。
* **验证与限制**：`qemu-4vm-console`/`qemu-4vm-single-uart` 在默认 `0x01` 与 `CONSOLE_ESCAPE=0x1d` 下通过（本机 QEMU 11.1.3）；CI 固定 QEMU 10.2.1 待 CI 复跑；完整命令/证据/工件重建校验见 `docs/murus-refactor/run/04-report.md`。

## 12. 重构批次 5：CI、文档拆分与遗留项收口（2026-12-26）

* **CI 两逻辑 job**：`build-and-test` 在 PR/push/手动/nightly 运行 `make check`（含 `tools/check-rename.py` 与 `check-docs-commands.py`）及免工件场景（`qemu-4vm-smoke`、`qemu-4vm-stage2-fault`、`qemu-4vm-nested-el2-fault`），不检出 sibling、不构建 guest 工件；`qemu-guest-scenarios` 只在 push `develop`/nightly/手动运行，一次检出、一次共享 composite setup、一次 `guests/scripts/build-all.sh`，随后经 `make test` 运行全部需工件场景（含 `qemu-4vm-full` 与 console/single-uart 的默认与非默认 escape）。旧的 `m3-end-to-end`/`m4-end-to-end` 与直接调用 `tools/test-*.py` 的结构已移除。
* **场景与文档真值**：`tools/check-rename.py` 作为 §6.3 可机判检查覆盖角色名、连接方案、escape、配置真值、场景清单、CI 结构与文档覆盖，并接入 `make check` 与 `build-and-test`。
* **文档拆分**：门户 `README.md`、`doc/README.md`、`doc/user/{quickstart,scenarios,console,troubleshooting}.md`；`CONTRIBUTING`/`NOTES`/`CHANGELOG` 同步。历史证据与需求 ID 未改写。
* **遗留项**：guest 工件校验改为 `tarball/m3/SHA256SUMS`（由 `build-all.sh` 生成、是未提交的构建产物；guest RAM 的 `-m` 与工具脚本 continue 共用 `RAM_SIZE_MIB` 单一真值（`tools/ram_mib.sh`）；场景超时由 `scenarios.json` 与公共 `testlib` 等待/退出短路规则统一约束。
* **产品形态累积参考**：新增 `qemu-4vm-full`（`tools/test-full.py`、`qemu-4vm-full.toml`），在 QEMU 上启用 4-VM + TDM + IPC + virtio + SMMU/PCIe + console，并接入 `qemu-guest-scenarios`；真板累积参考留 Phase 2。
* **ASIL-D 与更正**：ADR-017 合入 `https://github.com/MurusHV/docs/blob/develop/murus-archive/design/architecture-decisions.md`；`https://github.com/MurusHV/docs/blob/develop/murus-archive/design/project-vision.md` 追加 2026-12-24 更正（原 ASIL-B 方案保留为记录，`primacy` 安全目标为 ASIL-D、非认证状态，OS/显示栈选型归集成方）；ADR-009/010 追加只读更正；`https://github.com/MurusHV/docs/blob/develop/murus-archive/design/phase2-preflight.md` 登记 INV-1..10（INV-7 待批次 6，INV-9/10 待批次 7），拆分 vGIC 与累积配置条目。
* **验证与限制**：主机门禁、场景与 CI 结构见 `docs/murus-refactor/run/05-report.md`。本机仅 QEMU 11.1.3 实测；CI 固定/断言 10.2.1，其实际结果以 CI 日志为准；批次 6/7 场景不在本批实现或登记。
* **前批缺陷修复**：`test-run` 多核到达 `TEST_SWITCHES` 后不再继续切换（改为等待其余活动核），消除 `TEST PASS (switches = N)` 的核间竞态（曾出现 14，导致 `qemu-4vm-smoke` 断言失败）；其余批次 1–4 断言未放宽。

## 重构批次 6 补充（2026-12-27）

- 本批实跑与门禁证据、未复跑项见 `docs/murus-refactor/run/06-report.md`。
- `qemu-4vm-irq`（路线 A：4 个 Linux 占位 + virtio-mmio，`guest2` 2 vCPU@pCPU3 静态 TDM）验证 vGIC 优先级顺序/抢占/EOI、HVC #6 INVALID/NOT_READY 边界、guest2 两 vCPU 双向 SGI 各处理一次、SPI 48/49 仅投递到 guest2/primacy、pending 溢出为 0。
- HVC #6 是本批唯一新增 hypercall；`HVC #0`–`#5`、IPC ring 布局、`MAX_IPC_CHANNELS`/`MAX_VMS`、调度/TDM、SMMU 五步、stage-2、FP 策略、virtio 转发语义均未变。
- guest 交换期间的 `printk` 在本地 IRQ 关闭/TDM 分时下可能延迟到日志缓冲，因此 `sgi send`/`sgi recv` 机判标记由 guest 测试程序在 ioctl 返回后打印（kernel driver 负责严格计数并回传结果），避免依赖内核日志时机。
- service-vm 后端原先只支持一个 peer RAM 区间；同一后端服务多个不同 VM 的 virtio-mmio 设备（primacy net/vsock 与 guest2 blk）需要按设备记录 peer 区间，本批按此修正，不改变转发语义。
- guest 交换驱动位于目标补丁队列 `0002-murus-irq.patch`；直接改 `kernel/driver/` 下松散源码不会进入 `build-kernel.sh` 构建的 Image，必须刷新补丁或干净重解内核源码后重建。
- QEMU 版本：本机 11.1.3 实测通过；10.2.1 由 CI 固定运行，本机不可用。

## 重构批次 7 补充（2026-12-27）

- 本批实跑与门禁证据、未复跑项见 `docs/murus-refactor/run/07-report.md`。
- INV-9：lower-EL FIQ/SError 由 EL2 真实向量入口归因当前 VM，记录 VM/核/kind/ESR/FAR/ELR 并将整个 VM halt，其它 VM 继续调度；不再整机 `p.exit(3)`/PSCI 复位。EL2 自身与嵌套异常仍走 INV-6 确定性安全出口；既有同步 guest fault/test-run 语义未变。QEMU 只为真实 FIQ 夹具启用 GICv3 Group0 路由，Group1 既有中断语义未变。
- INV-10：`reset_vm` 清分区/镜像/DTB 或 shim、descriptor、contexts/FP/cntvoff、vGIC 与每 vCPU pending/SGI、console RX/焦点、IPC pending、virtio pending/drop；SMMU owner 复位清 lock/probe/审计寄存器快照、重载 shim 入口/描述符并重走 program-then-lock 五步（枚举→审计→lock→锁后写 probe `state_unchanged=1`→切 Linux）；SMMU ID 回读不一致时确定性拒绝。
- ADR-018：外部安全岛单 VM 重启走 `Platform` 事件通道（`platform-trait-1.3.0` 的 `poll_platform_command`/`publish_vm_state`/`wait_for_idle` 默认方法），不是 guest hypercall；静态 `restart_allowlist` 默认空、`qemu-4vm-full` 仅允许 `service`/`guest1`；EL2 校验动作/目标/允许列表/seq/目标已 halted，非法/陈旧/重复命令拒绝且不影响其它 VM；QEMU 控制/状态夹具不映射任何 guest stage-2；EL2 不内建看门狗/健康策略/自动重启。
- 新场景 `qemu-4vm-vm-fault-isolation`（复用 `qemu-4vm-virtio.toml`）与 `qemu-4vm-vm-restart`（复用 `qemu-4vm-full.toml`）均需 aarch64 gdb 投递真实 Group-0 FIQ/平台命令；命令与复位仍走共享 EL2 产品路径，没有 test-only 绕过。
- 遗留：真板安全岛物理传输/命令源认证/FTTI、自动恢复策略、SMMU 真板失败处置/回退与累积参考配置属 Phase 2（`https://github.com/MurusHV/docs/blob/develop/murus-archive/design/phase2-preflight.md`）。

## Phase 1.5 镜像外置与按角色镜像补充（2026-12-31）

- ADR-019 已在 QEMU 产品形态实现并收口：guest 镜像不再 `include_bytes!` 进 hypervisor ELF；每个 VM/shim 从静态 staging 物理区读取（QEMU `-device loader,file=<img>,addr=<pa>,force-raw=on`），EL2 在冷启动首个 VM 进入前校验全部镜像（magic/version/kind/边界/CRC）并对失败整机拒绝；四条装载路径共用 `validate_staged_image`/`load_staged_image` 等 helper。
- staging 布局（QEMU virt 2 GiB）：hypervisor 保留 `0x40000000–0x44000000`；staging 基址 `0x44000000`、槽距 32 MiB，4 个 VM 槽 `0x44000000/0x46000000/0x48000000/0x4a000000`，shim 槽 `0x4c000000`；最坏预留 160 MiB，`qemu-4vm-full` 实际 128 MiB+24 KiB；`RAM_SIZE_MIB` 保持 2048，VM 分区不变。真板引导器/保留内存/安全启动链待 Phase 2 复核（真板待验）。
- 镜像产物与校验：`guests/scripts/build-all.sh` 产出 `service-linux.img`/`guest1-linux.img`/`guest2-linux.img`/`primacy-stub.img`（tarball/artifacts）；QEMU 平台 stub/shim 包装产物在 `target/murus-images/{guest-stub,smmu-shim}.mimg`；11 份含 Linux 场景切到角色镜像，`qemu-4vm` 仍 4 stub，`qemu-4vm-irq` 的 primacy 用 `guest1-linux.img` 为例外。镜像校验新增 `KindMismatch=0x10B`/`BeyondStaging=0x10C`，配置布局错误 `Staging=0x02D`/`StagingOverlap=0x02E`。
- ELF 由 12,781,480 字节降至 290,328 字节；QEMU TCG 实测（i5-5257U、QEMU 11.1.3）`qemu-4vm-full` 冷启动校验 1.26–1.33 s（4 次，CNTPCT 62.5 MHz），stub 基线约 0.0009 s；数字仅作开发机参考，真板须用板载定时器复测。22 个 QEMU 场景在本机全部通过；CI 10.2.1 结果以 CI 日志为准。
- `Platform` trait 未变更（保持 1.3.0）；AOU-038–042、需求 E1（95=26+69）、unsafe/fp-audit/traceability 与边界检查在 `make check` 中验证；证据链见 `docs/murus-distinct-images/run/06-report.md`。
