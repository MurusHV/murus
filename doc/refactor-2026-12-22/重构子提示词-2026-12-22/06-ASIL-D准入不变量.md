<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# 批次 6：ASIL-D 仪表准入不变量（ADR-017 INV-7 补齐）
> 总纲：`../开发机重构提示词-2026-12-22.md`（唯一规范真值，冲突时以总纲为准）。  
依赖：批次 1–5 均完成并确认（4-VM 通用基线/入口/命名、SMMU、IPC、console/单 UART、CI/文档收口与 ADR-017 合入均已完成且验收通过，或已给出如实未复跑依据）。本批是 Phase 1 收尾的独立补项批次，独立于重构主体；后续：批次 7（故障遏制、复位一致性与外部重启接口，ADR-017 INV-9/INV-10 + ADR-018，见 `07-故障遏制与恢复接口.md`）。  
变更仓库：`murus`（`crates/hv-core` vGIC/中断注入与 `HVC #6`、`crates/platform-qemu-virt` 配置与场景元数据、`tools/` 测试脚本与 Makefile 场景、`doc/` 证据文档与 CHANGELOG/NOTES）、`guests`（最小测试驱动/程序：触发 `HVC #6` 与读 `ICC_IAR1_EL1`/输出可机判日志；改动后必须重建 `../tarball/m3` 与 `SHA256SUMS`）；`service-vm` 如无需要不碰；`review` 不修改。
>

## 1. 开工必读与边界
阅读总纲 §1（尤其第 4 条安全路径与 ADR-017 不得回退、第 7 条范围纪律的批次 6 例外）、§2.1（4-VM 布局与载荷矩阵）、§2.3（`qemu-4vm-irq` 行）、§6.1、§6.2 第 14 项、§7、§8；阅读 `doc/architecture-decisions.md` 中 ADR-017（批次 5 已按草案合入）、`doc/phase2-preflight.md` 的「ASIL-D 仪表准入不变量」对照表与「Phase 1 遗留/已知偏差」中 vGIC 未勾选项、`doc/architecture-freeze.md`、`crates/hv-core/src/vgic.rs`、`vgic_mmio.rs`、`boot.rs`、`arch/sysregs.rs`、`arch/context.rs`、`partition.rs`、`scheduler.rs`、`crates/platform-qemu-virt/src/` 的中断接线与 `crates/platform-qemu-virt/config/` 现有配置、`tools/` 现有测试脚本与场景元数据。

本批**只做 ADR-017 的 INV-7 补齐**：vGIC 优先级/抢占语义、通用 SPI 注入、SGI 注入（新增 `HVC #6`，同 VM 内跨 vCPU）与虚拟 UART 中断核验（已有 `console_inject_rx`，见 §2.2 第 5 条），并补齐对应断言、场景、需求/追溯/证据与文档。以下明确不做（与总纲 §1 第 7 条/§7 一致）：

+ 不修改既有 hypercall（`HVC #0`–`#5` 语义与编码不变），不新增除 `HVC #6`（SGI 注入，见 §2.2 第 2 条与 §2.3.0）之外的任何 hypercall；不改 ring 布局，不扩大 `MAX_IPC_CHANNELS`；
+ 不改调度/TDM 算法与时间预算、不改 SMMU program-then-lock 五步与失败处置、不改 stage-2 隔离规则、不改 FP 策略（EL2 仍 0 FP/SIMD/SVE）、不改 virtio 转发语义；
+ 不引入动态分配（hypervisor 核心仍 `no_std` 无 alloc，全部静态/池化）；若确需新增/删除 unsafe 落点，按总纲 §1 第 3 条同步 `tools/unsafe-inventory.tsv` 并给出论证，不得静默漂移；
+ 不硬编码 VM 数为 4（核心仍支持任意合法 VM 数量），不改 `MAX_VMS`，不增删 2/3/5 VM 配置校验边界单测；
+ 不开启 ITS/GICv4、嵌套虚拟化、完整嵌套/异常路径（留 Phase 2），不改写历史证据/旧 ADR 理由，不把 QEMU 专用简化逻辑引入 `hv-core`（硬件接线差异只落 `platform-*`）；
+ 不弱化既有断言、不删场景、不跳过门禁；不得让 INV-1/2/3/4(QEMU 侧)/5/6/8 回退（尤其 `primacy` 仍不映射/不编程 SMMU MMIO、不依赖直通 DMA、启动路径不经 `service`，启动偏序与 `service` 故障隔离不变，`qemu-4vm-full` 组合基线不退化）；SGI 仅限同一 VM 内 vCPU 之间投递、永不跨 VM，不得用关闭 TDM/减 vCPU 绕过。

## 2. 本批任务
### 2.0 开工需核对的代码事实（现状，2026-12-24）
以下为调研基线（批次 1–5 之前）的现状，开发机须在批次 1–5 完成后复核（路径按语义检索，行号会随批次变化）：

1. **注入优先级硬编码**：`boot.rs` 所有 `vgic_inject_virtual(..., 0xA0)` 注入点（`console_inject_rx`、`inject_vtimer_if_needed` 的 pending drain/IPC/virtio/vtimer、`El2Irq::Spi` 分支）均写死优先级 `0xA0`；guest 写入的 `GICD_IPRIORITYR`/`GICR_IPRIORITYR0` 只保存在 `vgic_mmio` 模拟寄存器（`dist_priority`/`redist.priority`），从未进入 LR。
2. **待注入队列为 FIFO 且满时静默丢弃**：`vgic.rs` `PendingQueue` 容量 `MAX_PENDING=8`、FIFO；满时 `push` 返回 `false`，调用点多以 `let _ =` 忽略（vtimer/SPI 分支；virtio 失败会回退 request_irq）。须改为按优先级出队，并让溢出可观测（计数/日志/断言），不得静默丢失。
3. **host SPI 转发记账硬编码 INTID 35..=38**：`HOST_SPI_PENDING: AtomicU32` 为按 `intid-35` 取位的 4 位位图；`enter_guest_raw` 仅对 `35..=38` 调 `gic_enable_spi`，`El2Irq::Maintenance` 仅对 `35..=38` 清位/重使能，`El2Irq::Spi` 仅对 `35..=38` 调 `gic_disable_spi`；`routed` 判定只比较 `route.vm == current.index()`，忽略 `route.vcpu`。泛化时须保持 PCIe legacy INTx 35..38 既有行为与 `qemu-4vm-smmu-*` 证据不变。
4. `[[irq]]`** 的 **`vcpu`** 字段与使能视图**：`route.vcpu` 当前未参与投递；IPC/virtio/UART 使能检查走 vCPU0 视图 `guest_irq_enabled`→`guest_irq_enabled_vcpu(id, 0, intid)`，仅 vtimer/console rx 用当前 vCPU。本批按 §2.3.0 定稿：`qemu-4vm-irq` 用 Linux 占位载荷（使能门控可验证），`route.vcpu` 语义须在实现与文档中定义（目标 vCPU 索引；单 vCPU VM 恒 0），并使能检查按目标 vCPU 进行。
5. **无 per-vCPU 虚拟中断状态（本批必须补齐）**：`arch/sysregs.rs` 仅访问当前物理核的 `ICH_LR0..3`，`arch/context.rs` 无 `ich_*` 保存恢复；`guest2` 两个 vCPU 共用 pCPU3 的物理 LR；`inject_vtimer_if_needed` 注入后即 `pop`/`clear_pending`。按 §2.3.0 裁决，本批**必须**在 `hv-core` 内以静态池补齐 per-vCPU 虚拟中断状态（至少覆盖待注入 SGI/队列/LR 归属所需状态，容量为编译期常量、不引入 alloc），使跨 vCPU SGI 与抢占语义在多 vCPU/TDM 下正确；不得改调度/TDM 算法、不得用关 TDM/减 vCPU 绕过。
6. **guest 写 pending 未接注入、无 SGI 路径**：guest 写 `GICR_ISPENDR0`/`GICD_ISPENDR` 只更新 `vgic_mmio` 模拟 pending（`redist.pending`/`dist_pending`），无路径转换到 LR 注入；`El2Irq` 枚举仅 Timer/Maintenance/Spi/Spurious，无 SGI 变体。按 §2.3.0 裁决，SGI 注入走新增 `HVC #6`（同 VM 跨 vCPU）；`GICR_ISPENDR0` 自注入与 `ICC_SGI1R_EL1` 只实测记录、不纳入验收（若实测有 trap 行为须写入报告）。
7. **vGIC 现有配置参数与维护路径**：`configure_vgic` 设 `ICH_VMCR_EL2=(0xFF<<24)|(1<<1)`（VPMR=0xFF、VENG1）、`ICH_HCR_EL2=1|(1<<7)`（En|VGrp1DIE）；`vgic_inject_virtual` 同 intid 去重、LR 置 State=Pending/Group1/EOI=1；`vgic_handle_maintenance` 读 `ICH_MISR_EL2`/`ICH_EISR_EL2` 后清 State=Invalid 且 EOI 位置位的 LR。优先级/抢占断言须覆盖这些位的实际语义（含 VPMR、抢占与维护中断交互）。
8. **stub 载荷使能视图**：`guest_irq_enabled` 对 `kind != Linux`（stub）恒返 `true`，纯 4×stub 无法验证“未使能→排队/使能后投递”与优先级掩码。按 §2.3.0 裁决，`qemu-4vm-irq` 采用路线 A（Linux 占位 + virtio-mmio，需 guest 工件，CI 归 `qemu-guest-scenarios`），该限制不再构成约束。
9. **虚拟 UART 中断 RX 已实现**：`boot.rs` `console_inject_rx` 已按 `CONSOLE_RX_COUNT`、`CONSOLE_RX_IMSC`（RXIM=0x10）与 `CONSOLE_RX_NOTIFIED` 注入 `cfg.uart_irq`（优先级同为 `0xA0`）；本批不重做，仅核验接入统一优先级来源后的行为并纳入回归。
10. **判据口径**：优先级/抢占以事件顺序与状态（`ICC_IAR1_EL1` 返回顺序、LR 状态、维护中断/EOI 行为）为可机判判据，不以 QEMU TCG 墙钟阈值为判据（AOU-028），并双版本实测（本地 11.1.3 实测 + CI 10.2.1 运行记录，见 §3）。

### 2.1 vGIC 优先级/抢占语义补齐
1. 在 `crates/hv-core` 的 vGICv3 实现中补齐虚拟中断优先级与抢占语义（保持既有无动态分配、0 FP、panic=abort 与 unsafe 圈禁）：虚拟中断优先级字段与掩码/使能（`ICH_LR` 优先级与分组/状态字段、`ICH_VMCR_EL2` 优先级掩码与虚拟中断使能）、`ICC_IAR1_EL1` 读取应返回当前最高优先级的 pending 虚拟中断、维护中断 PPI 25 与注入/回收（PendingQueue/Active 位）顺序、以及高优先级 pending 虚拟中断可抢占低优先级 active 虚拟中断的语义（EOI/去激活路径正确，不丢中断、不重复投递、不虚假激活）。优先级来源必须取消所有注入点硬编码的 `0xA0`，从 guest 写入的 GIC 优先级配置（`GICD_IPRIORITYR`/`GICR_IPRIORITYR0`）与 `ICH_VMCR_EL2` 优先级掩码取值；未配置时的默认优先级规则须在文档与单测中写明（并保持既有场景行为兼容）。
2. 不破坏既有 TDM 场景下的投递语义：`guest2` 2 vCPU@TDM 下按 per-vCPU 状态补齐后 `ICH_LR` 注入归属按 vCPU 正确，通道/中断不被错误 vCPU 抢占或丢失；既有 vGIC/vTimer 场景（smoke、virtio、ipc、tdm 系列等）保持 PASS。
3. 优先级/抢占语义的变化点必须落到需求 ID（doc-comment 四要素 + 状态机）与 E1 覆盖表，并新增主机侧可机判单测（无硬件依赖：LR/VMCR/优先级排序/抢占判定的纯逻辑与配置校验部分），随 `make test`/`make check` 通过。按 §2.3.0 授权：允许把优先级比较、优先级出队、LR 字段编码、溢出计数等纯逻辑抽为无 asm 模块供 host 单测（沿用 `vgic.rs` 的架构无关设计），asm 封装保持薄壳，不得为此引入平台细节或动态分配。

### 2.2 通用 SPI/SGI 注入
1. **SPI 注入（通用化）**：按 `[[irq]]` 路由把 host SPI 转发从硬编码 INTID 35..=38 泛化为按配置路由（记账/pending 位图/enable/disable 均按静态有界结构泛化），保持 PCIe legacy INTx 35..38 既有行为与 `qemu-4vm-smmu-*` 证据不变；`route.vcpu` 语义按 §2.0 第 4 条定义（目标 vCPU 索引；单 vCPU VM 恒 0；使能检查按目标 vCPU）；SPI 记账/pending 位图用静态有界结构（编译期常量容量不高于配置中 host SPI 路由总数上限，文档写明）；注入优先级取 guest GIC 配置（未配置默认 `0xA0`）。
2. **SGI 注入（新增 **`HVC #6`**，同 VM 跨 vCPU）**：ABI 固定如下（不新增其他 hypercall，`HVC #0`–`#5` 不变）：
    - `HVC #6`（立即数 6）；`x0` = 目标 vCPU 索引（相对调用者所在 VM，0 起）；`x1` = SGI INTID（`0..=15`）。
    - 返回 `x0` 状态码沿用现有数值口径：`0` = OK；`u64::MAX` = INVALID（目标 vCPU 越界、INTID > 15 或非法）；`u64::MAX-1` = NOT_READY（目标 vCPU 尚未启动/live，不置 pending，调用方可重试）。可定义独立常量，但数值口径须与 `ipc.rs` 现有 `IPC_OK`/`IPC_ERR_INVALID`/`IPC_ERR_NOT_READY` 一致。
    - 边界：ABI 无 VM 选择参数，只能投递到调用者所在 VM 的 vCPU（目标 vCPU 可为调用者自身或其他 vCPU；跨 VM 在 ABI 上不可表达且须校验；越界返回 INVALID）；不携带 payload；不允许调用方指定优先级（取目标 vCPU 的 `GICR_IPRIORITYR0` 中该 INTID 的优先级，未配置默认 `0xA0`）。
    - 语义：EL2 校验后置位目标 vCPU 的 per-vCPU SGI pending（16 位位图、同 INTID 去重），在目标 vCPU 下次被调度/进入 EL2 时以 Group 1 虚拟中断注入 LR；guest 按正常 `ICC_IAR1_EL1`/EOI 维护中断路径完成。
    - 不做：`ICC_SGI1R_EL1` 虚拟化/陷阱、跨 VM SGI、任意 INTID 注入、优先级参数；也不以“同 vCPU 自注入”代替验收（SGI 的目的就是不同 vCPU 之间触发传递，验收须覆盖同 VM 内 vCPU0↔vCPU1 双向）。
3. **注入路径不变量**：无重复/丢失/串扰（不同 VM、不同 vCPU 的中断不误投）；SPI 仅路由到配置声明接收 VM；SGI 永不跨 VM；`primacy` 与 `service`/`guest1`/`guest2` 均按 4-VM 通用基线工作，且不影响 `primacy` 的启动自包含与 SMMU 约束；不引入动态分配、不忙等（按事件/状态轮询与既有调度节奏）。
4. **guest 侧最小配合**：按 §2.3.0 路线 A，`qemu-4vm-irq` 的 Linux 占位载荷需要最小测试驱动/程序：读 `ICC_IAR1_EL1`/执行 EOI 并输出可机判日志、以及触发 `HVC #6`（可在 `guests` 现有 murus 平台驱动上扩展 ioctl 或新增最小节点，不得影响既有 `/dev/murus-ipcN` 行为）；改动后按总纲重建 `../tarball/m3` 与 `SHA256SUMS`；不改业务角色名，继续使用通用名/通用标签。
5. 虚拟 UART 中断：现状 `boot.rs` 的 `console_inject_rx` 已实现虚拟 UART RX 注入（`CONSOLE_RX_IMSC` RXIM 位、RX 计数与通知重置，`cfg.uart_irq`），本批不重做；仅核验其接入统一优先级来源（去掉硬编码 `0xA0`）后的行为，并纳入既有 console 场景与 `qemu-4vm-irq` 回归，不扩大到生产级日志/输入架构。

### 2.3 `qemu-4vm-irq` 场景、配置与脚本
#### 2.3.0 定稿裁决（2026-12-24，直接执行，不再另选方案）
+ **激励源（路线 A）**：`qemu-4vm-irq` 使用 Linux 占位载荷 + virtio-mmio 设备（不使用 PCIe/SMMU，遵守 §2.6 对 `[pcie]/[smmu]/[shim]` 的限定；不引入 QEMU-only 合成中断钩子）；至少配置两个可区分 SPI 的 virtio-mmio 设备，由测试脚本控制 guest I/O 完成时序；需 guest 工件，CI 固定归 `qemu-guest-scenarios`。
+ **SGI（跨 vCPU + 新增 **`HVC #6`**）**：见 §2.2 第 2 条；`guest2`（2 vCPU@pCPU3 TDM）做 vCPU0↔vCPU1 双向 SGI 验证；需要 per-vCPU 虚拟中断状态（§2.0-5）。
+ **验收分层**：主证据链在 `primacy`（1 vCPU/1:1，INV-7 安全主体）：优先级排序、抢占、维护中断/EOI 一致性；通用性证据在 `guest2`：跨 vCPU SGI 双向、SPI 投递不丢/不重/不串扰；`service`/`guest1` 至少验证 SPI 路由不误投。
+ **测试取值与标记**：优先级取高 `0x40`、默认 `0xA0`、低 `0xC0`（数值越小优先级越高）；日志至少输出固定键名的可机判标记：`[irq] prio order hi=<intid> lo=<intid>`、`[irq] preempt hi=<intid> preempted=<intid>`、`[irq] eoi intid=<n> state=ok`、`[irq] spi route vm=<name> intid=<n> count=<k>`、`[irq] sgi send from_vcpu=<a> to_vcpu=<b> intid=<n> status=<s>`、`[irq] sgi recv vcpu=<b> intid=<n> count=<k>`、`[irq] overflow count=<k>`（须为 0）、`RESULT: PASS/FAIL`（可附加字段，键名保持稳定）。
+ **资源边界**：`PendingQueue` 容量保持 `MAX_PENDING=8`，新增溢出计数（可观测、不得静默丢弃）；per-vCPU 状态用静态池（容量为编译期常量）。
+ **主机单测**：允许把优先级比较/优先级出队/LR 字段编码/溢出计数等抽为无 asm 纯逻辑模块做 host 单测，asm 封装保持薄壳。
1. 新增配置 `crates/platform-qemu-virt/config/qemu-4vm-irq.toml`：遵循 4-VM 通用基线（`primacy`/`service`/`guest1`/`guest2`，槽位/pCPU 绑定/启动偏序/命名按总纲 §2.1），`guest2` 保持 2 vCPU@pCPU3 静态 TDM；按路线 A 使用 Linux 占位载荷 + 至少两个 virtio-mmio 设备（`primacy`、`service`、`guest1`、`guest2` 均为 Linux 占位镜像：`primacy` 选 Linux 占位以承载主证据链测试驱动，仍遵守 §2.1 角色限定——不映射 SMMU、不依赖直通设备、启动不经 `service`；两个设备的 SPI 路由按 `[[irq]]` 至少分别路由到 `primacy` 与 `guest2`、互不冲突，`service`/`guest1` 用于验证不误投，且不启用 `[pcie]/[smmu]/[shim]`）；需 guest 工件并在场景元数据标注；`[hypervisor] name` 与场景名对齐。
2. 新增场景 `qemu-4vm-irq`（`make run SCENARIO=qemu-4vm-irq` 与 `make test SCENARIO=qemu-4vm-irq` 均可用）与脚本 `tools/test-irq.py`：接入同一份场景元数据单一真值（`make help` 自动出现，含一句话目标/布局/配置/是否构建 hypervisor/是否需 guest 工件/QEMU 参数与版本/是否需 gdb/预计耗时/成功判据），脚本输出用场景语义名与统一 `RESULT: PASS/FAIL`、遵循总纲 §2.5 的公共脚本规则（轮询/超时短路/日志尾/`wait_for`）。
3. 场景断言至少覆盖并输出上文规定的可机判标记：优先级排序（低优先级 pending 时高优先级先被 `ICC_IAR1` 取到）、抢占（高优先级可抢占低优先级 active 且低优先级在正确时机被取到）、维护中断与 EOI/去激活状态一致、SPI 注入目标 VM（无重复/丢失/串扰）、跨 vCPU SGI 双向（`guest2` vCPU0↔vCPU1，各端只处理一次）、无中断风暴与 `[irq] overflow count=0`、4-VM 启动偏序与通用名仍成立；判据为事件顺序与状态（`ICC_IAR1` 返回顺序、LR 状态、维护中断/EOI 行为），不以 QEMU TCG 墙钟阈值作为 PASS 条件（AOU-028）。
4. 将该场景接入 CI 的真实入口 `make test SCENARIO=qemu-4vm-irq`：按路线 A 归入 `qemu-guest-scenarios`（`build-all.sh` 之后执行），两逻辑 job（或按总纲 §6.1 允许的 build-artifacts + 场景 matrix 拆分）清单与场景元数据一致；同步 `tools/check-rename.py`（或等价可机判检查）对场景/配置真值（4 VM、名称集合/槽位/绑定/载荷、场景元数据与 `make help` 同源、无旧名/旧脚本）的覆盖，确保新配置/场景不破坏既有检查。

### 2.4 需求、追溯、文档与证据同步
1. 需求 ID 即模块路径（`doc/requirements.md` §1：无需人工编号，新增/修改的模块/函数/类型 doc-comment 自然成为需求 ID）；为 vGIC 优先级/抢占、per-vCPU 状态、通用 SPI 注入、`HVC #6` SGI（含 ABI/边界/状态码）、`qemu-4vm-irq` 相关条目补齐 doc-comment 四要素（Behavior/Examples/Safety/Panics）与状态机；更新 `doc/requirements.md` E1 覆盖表、`AOU`（新增 `HVC #6` 假设条目，说明同 VM 跨 vCPU 边界与攻击面；真实板中断延迟/WCET 仍保留 Phase 2 标注 AOU-028 等）、`EVID` 与 `tools/traceability.py --check` 结果；`CHANGELOG.md` 按 release 记录新增/变更的需求 ID 集合；需求只新增/更新状态，不删除既有 ID。
2. `doc/phase2-preflight.md`：将「Phase 1 遗留/已知偏差」未勾选项 vGIC 优先级/抢占、SPI/SGI 注入（及虚拟 UART 中断核验，注明已有 `console_inject_rx`）勾销并注明 `qemu-4vm-irq` 证据；保留未勾选项“完整嵌套/异常路径”留 Phase 2（不得把原整行简单勾选）；「ASIL-D 仪表准入不变量」对照表中 INV-7 由“未满足/需在批次 6 闭合”改为“已满足（Phase 1 QEMU 级）”并登记证据；其余 Phase 1 未勾选项（服务 VM 后端故障恢复等）与 Phase 2 真板证据门保留不动。
3. `doc/architecture-freeze.md`、`doc/phase1-audit.md` 追加本批变更说明（不改写历史）；`doc/architecture-decisions.md` 的 ADR-017 追加实现备注（vGIC 优先级/抢占、SPI/SGI 注入与 `HVC #6` 的实现边界/攻击面/证据），并把 INV-7 行的现状由“未满足”回填为“已满足（Phase 1 QEMU 级）”并登记证据（ADR-009/010 历史表述不改写）；`CHANGELOG.md`/`NOTES.md` 记录新增场景/配置、`HVC #6` 与语义补齐。
4. 操作层文档（README/`doc/user/`/`CONTRIBUTING`/场景元数据）按需补充 `qemu-4vm-irq` 场景说明，统一通用名（禁止业务角色名作为 VM 标识）。

## 3. 本批验收与完成报告
必须实际执行并记录输出：

+ 主机门禁：`make check`（fmt/clippy/host tests/doctest/`fp-audit`/unsafe/边界/追溯/`cargo deny`/geiger/干净树 REUSE lint 6.3.0 口径，按总纲 §6.1）与 `make test`（含新增/既有 vGIC 与配置校验单测）；确认 `fp-audit` 仍 0、`unsafe_check.py` 与清单集合相等、`check-platform-boundary.py` 通过、`traceability.py --check` 通过。
+ `make test SCENARIO=qemu-4vm-irq` PASS（记录真实命令/关键输出/日志位置与耗时）；`HVC #6` 边界负例有可机判证据：同 VM 跨 vCPU 成功、目标 vCPU 越界/INTID>15 返回 INVALID、目标未 live 返回 NOT_READY、`guest2` 两 vCPU 双向均仅处理一次；`guest2` per-vCPU 状态与 LR 归属有日志证据。
+ 受影响既有场景回归：至少 `qemu-4vm-smoke`、`qemu-4vm-stage2-fault`、`qemu-4vm-nested-el2-fault`、`qemu-4vm-virtio`、`qemu-4vm-ipc`、`qemu-4vm-service-fault-isolation`、`qemu-4vm-console`、`qemu-4vm-single-uart`、`qemu-4vm-smmu-pcie`、`qemu-4vm-smmu-audit-reject`、`qemu-4vm-tdm`、`qemu-4vm-tdm-smp`、`qemu-4vm-tdm-budget`、`qemu-4vm-tdm-deterministic`、`qemu-4vm-full`（或其中受 vGIC/中断路径影响者 + 明确说明未受影响的依据；本机无法执行项按总纲 §1 第 8 条实际检查确认并给 CI/等价依据，不得凭旧记录断言）。
+ `make help`/`make run SCENARIO=qemu-4vm-irq` 的 `Plan:` 与场景元数据一致性核对；`tools/check-rename.py`（或等价检查）结果。
+ 判据可机判性与版本复核：确认 `qemu-4vm-irq` 的优先级/抢占断言基于事件顺序与状态位（非 QEMU TCG 墙钟，AOU-028）；本地 QEMU 11.1.3 实测，CI 固定 10.2.1 运行记录（本机无法安装 10.2.1 时按总纲 §1 第 8 条实际检查并给 CI 依据）；真板延迟证据留 Phase 2。
+ 若改动 `guests`：重建 `../tarball/m3` 工件并记录 `SHA256SUMS` 校验结果。
+ 反例自检（逐条确认未做）：未修改 `HVC #0`–`#5` 语义、未新增除 `HVC #6`（SGI 注入）外的 hypercall、未改 ring 布局（`HVC #6` 仅同 VM 跨 vCPU、INTID 0..15、无 payload/无优先级参数，越界与未就绪状态码可机判）；未扩大 `MAX_IPC_CHANNELS`；未改调度/TDM 算法与 SMMU 五步、stage-2 规则、FP 策略、virtio 转发语义；未硬编码 VM 数=4/缩减 `MAX_VMS`；未引入动态分配/忙等（EL2 0 FP）；未新增未登记的 unsafe 落点；未让 INV-1/2/3/4(QEMU 侧)/5/6/8 回退；未弱化断言/删场景/跳过门禁；未改写历史证据/需求 ID；未跳过 hooks 或绕过 CI。

完成报告（必须包含）：改动文件清单；vGIC 优先级/抢占、per-vCPU 状态、SPI 注入与 `HVC #6` SGI（ABI、状态码、同 VM 边界、攻击面论证）的实现边界说明（改动点、不变量保持依据、是否触及 unsafe/平台层）；`qemu-4vm-irq` 配置/场景/脚本/载荷（路线 A：Linux + virtio-mmio）说明与断言清单/标记示例；逐场景实跑命令与真实结果（含未复跑项及原因、CI 结果或日志位置）；新增/修改需求 ID、AOU（含 `HVC #6` 假设）、ADR（ADR-017 实现备注与 INV-7 状态回填）、EVID 与 `traceability.py --check` 结果；主机门禁结果；`phase2-preflight.md` 不变量对照表与未勾选项更新结果（§6.2 第 14 项的逐条证据）；`guests` 工件重建与 `SHA256SUMS` 校验结果（如涉及）；偏差/遗留问题与处理结论。

