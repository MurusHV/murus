<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# 架构决策记录（ADR）—— Murus 车载 Rust Type-1 Hypervisor
> 说明：本文件由 2026-11-18 项目立项讨论起草，2026-11-25 依据《核查报告-2026-11-24》完成首轮裁决修订（ADR-003/004/005/009/010 的二选一已裁决并写入对应条目），2026-11-26 状态复核：ADR-001/002/006/007/008 已被愿景与 Phase 0 文档作为既定决策引用，状态由提议改为已裁决并补入摘要行。每条记录采用“背景 / 决策 / 后果 / 备选”格式，已定案条目（已裁决/已采纳）另含“摘要”行；ADR-008 含故障恢复与更新边界。项目名称与许可证见 ADR-011。
>

---

## ADR-001：采用分离内核 + 静态分区的架构路线
+ **状态**：已裁决
+ **摘要**：最小分离内核只做 CPU/内存/中断隔离与固定分区调度（TCB 目标 1–2 万行，Phase 0 末实测校准），设备后端与策略全部下沉特权服务 VM；宏内核与动态调度路线均放弃。
+ **背景**：车载 Hypervisor 的可认证性取决于两个因素：TCB 规模与免干扰论证的可行性。宏内核路线（设备驱动进核心）使 TCB 过大；动态调度（overcommit、负载均衡）使干扰分析在数学上不可行。车载场景的本质是"混合关键性 + 静态资源划分"，不需要数据中心的能力。
+ **决策**：静态分区分离内核。最小 Hypervisor 核心（目标 1–2 万行）只负责 CPU/内存/中断隔离与固定分区调度；设备虚拟化后端、日志、策略全部下沉到特权服务 VM。结构对齐 AVP 规范 §2.4 的 "separation kernel" 路线。TCB 行数口径：1–2 万行指 hv-core + arch + platform crate 中参与隔离论证的代码（配置验证器是证据工具，不计入 TCB 但计入证据范围），在 Phase 0 结束后首次实测校准该口径。
+ **CPU 分配模型**：固定时间预算表（TDM budget table）——每个 vCPU 的时间预算在启动配置中静态确定、运行期不可变；1:1 绑定（vCPU↔物理核独占）为生产常态，超配时仅 QM vCPU 参与固定时间片分时，安全 vCPU 永不参与分时（免干扰论证的硬性前提）。注意：vCPU 的"虚拟"来自异常模型虚拟化（vGIC/vTimer/陷阱），而非分时——即使 1:1 绑定，每次中断/异常/hypercall 仍经 EL2。
+ **后果**：TCB 最小化、免干扰论证可行、认证成本随核心规模下降；代价是跨 VM 服务请求需要 IPC 路径（性能预算需测量），且特权服务 VM 是交付物的一部分（它的开发与安全论证也是项目工作）。
+ **备选**：宏内核路线（QNX Hypervisor 式）；动态调度路线（Xen 式）——均放弃。

## ADR-002：平台适配采用"声明式配置 + platform crate"，不建统一抽象框架
+ **状态**：已裁决
+ **摘要**：平台差异用三件套适配——声明式配置、每 SoC 一个 platform crate、平台验证工具，不建统一 trait 抽象框架；统一抽象框架与 C 实现路线均放弃。
+ **背景**：ARM SoC 的差异位于语义层（GICv2/v3/v4 中断虚拟化模型、SMMUv2/v3 命令机制、errata、EL2 所有权、启动链），无法用 trait 抽象干净——抽象要么泄漏到热路径、要么退化为最小公分母。Jailhouse（配置驱动 + 极小内核）与 Xen ARM（平台代码按目录硬隔离、由 SoC 厂商贡献）的实践均支持此判断。
+ **决策**：平台适配由三件套构成，而非抽象层：
    1. **声明式配置**（DT 或自定义格式）：VM 分区、内存图、中断路由、直通设备——静态分区下大多数"适配"本质是配置；
    2. **每 SoC 一个 platform crate**：GIC/SMMU/timer/串口驱动，实现明确的 platform trait；trait 允许随平台演化，不承诺早期冻结接口。约束：platform crate 只依赖 hv-core 公开导出的最小 trait 集与配置类型，**不得反向依赖核心内部类型**（否则 Phase 2 多 SoC 时抽象会泄漏回核心）；trait 最小集在 Phase 1 结束时首次冻结并记录版本；
    3. **配置验证工具**：启动期/编译期校验配置合法性——它是"框架感"的真正来源，也是安全论证的证据件。
+ **后果**：移植新 SoC = 写一个 crate + 一份配置 + 过一遍验证器；配置验证器进入认证证据链。
+ **备选**：统一抽象层（Linux 式 drivers/ 框架）——对个人/小团队项目不可行，放弃。

## ADR-003：SMMU/IOMMU 编程责任归特权服务 VM（program-then-lock）
+ **状态**：已裁决（Phase 1 按服务 VM 方案实现原型并执行完整五步，Phase 2 真板攻击面分析后最终裁决；2026-12-19 补充：Phase 1 窗口期由服务 VM 的无中断 EL1 配置 shim 承担，Linux 服务 VM 不在窗口内）
+ **摘要**：SMMU 这道 DMA 防火墙由服务 VM 开机时配置，核心全量审计后锁定，运行期无人能改；Phase 1 原型、Phase 2 真板定案，锁不住则回退核心自管。
+ **背景**：设备隔离依赖 SMMU 的 stage-2 转换（DMA 视角的 GPA→PA 映射）。一个需要澄清的前提：SMMU 是 MMIO 设备而非 CPU 系统寄存器——"谁能碰它的寄存器"取决于谁的 stage-2 页表映射了 SMMU MMIO 区间，与 CPU 异常级别无直接关系（非虚拟化 Linux 的内核 SMMU 驱动就跑在 EL1）。因此 SMMU 编程存在两种归属：Hypervisor 核心（隔离最强、TCB 显著增大，需完整 SMMU 驱动与大量 errata workaround）或特权服务 VM（TCB 最小、但需论证特权 VM 行为受限）。
+ **决策**：归特权服务 VM（Jailhouse/Gunyah 资源管理 VM 模式），采用 program-then-lock 时序，阶段划分按裁决执行：**Phase 1 在 QEMU 按服务 VM 方案执行完整五步（枚举限于 QEMU 可见通道），Phase 2 真板完成攻击面分析后最终裁决，保留核心所有权（seL4 模式）回退**。时序五步：
    1. **映射**：核心启动时只把 SMMU MMIO 区间映射进服务 VM 的 EL1 配置 shim 的 stage-2（其他 guest 无映射，不可见）；服务 VM 的宿主访问设备（NIC/blk/vsock 后端）以 PCIe 设备形式置于 machine-wide SMMUv3 之后，**PCIe ECAM/MMIO 在锁定后才映射给 Linux 服务 VM**，窗口期 shim 不需要也不得访问 PCIe ECAM/MMIO；**锁定后也不向 Linux 服务 VM 映射可写 SMMU MMIO，Linux 不得探测或重配 SMMU**（其 DT 不得登记会被 Linux SMMU 驱动探测/写入的 SMMU 设备；确需暴露时按 QEMU 实测限定为只读且不触发写）。QEMU 的 SMMUv3 只覆盖 PCIe root complex，guest 的 virtio-mmio 设备不在此路径上；
    2. **配置**：Phase 1 由服务 VM 的无中断 EL1 配置 shim 完成全部 SMMU 编程（no_std、单线程、IRQ 屏蔽、无调度、无堆分配，只搬运构建期静态配置镜像；静态分区系统设备拓扑固定，一次配完），并在启用其 PCIe 设备前完成流表配置；静态流表必须覆盖服务 VM 自身 PCIe 设备的 stream ID。shim 通过受控控制接口报告“配置完成”，核心完成审计与锁定后才加载/切换到 Linux 服务 VM；**Linux 服务 VM 不在窗口内**；
    3. **全量审计**：核心保留只读映射，读回**全部 stream table entry、全部 SMMU 寄存器与别名寄存器**，与构建期生成的预期配置哈希比对（不是只比对"关键"寄存器——隔离效果由 stream table/SMR、TCU 配置、多级表、别名寄存器共同决定，且服务 VM 自己的设备项同样必须审计，防止它在窗口期给自己的设备配置全内存 DMA）；
    4. **枚举验证**：锁定前枚举是否存在可间接改 SMMU 的通道——MMIO 别名、secure/EL3 通道、power/clock/reset 寄存器。Phase 1 在 QEMU 可见范围内完成枚举并记录（无 EL3/不可见项明确标注 N/A）；Phase 2 在真板补全。若真板发现 SMMU 受 EL3/安全固件持有、EL2 无法读全部寄存器或全量审计不可行，则回退到核心所有权；
    5. **锁定**：核心撤销所有 VM 对 SMMU MMIO 的写访问，随后 `TLBI` + `DSB`/`ISB`，并实测验证写访问确实触发 fault——此后运行期无任何 VM（包括被攻破的特权 VM）能改 SMMU 寄存器；锁定成功后核心才加载/切换到 Linux 服务 VM，映射 PCIe ECAM/MMIO 并启用设备；Linux 服务 VM 不获得可写 SMMU MMIO。
核心不包含 SMMU 驱动，只保留对 SMMU MMIO 映射的控制权（几行映射配置）+ 全量审计算法。
+ **证据口径（Phase 1）**：窗口度量、窗口内只有无中断 EL1 shim 运行的论证、窗口内越权流表项的审计捕获、锁定后写 fault 实测、shim→Linux 切换顺序均是五步的验收证据，不改变上述顺序。
+ **后果**：核心 TCB 显著缩小，SMMU 驱动复杂度（stream table、errata workaround）被挡在认证核心之外；安全论证新增一条分支——"特权 VM 在配置窗口期行为正确 + 全量审计通过 + 锁定生效（含写 fault 实测）"。窗口期论证需说明：窗口如何缩短、服务 VM 在窗口期的度量/受限手段（Phase 1 为无中断 EL1 shim）、审计失败的处置（拒绝进入锁定 → 停机或回退核心所有权）、Linux 服务 VM 不在窗口内。运行期若需动态 SMMU 操作（静态车载系统通常不需要），走 hypercall 门控转发（核心持最小"命令转发器"）这一中间地带。直通 VM 先于特权 VM 启动时的 SMMU 启动状态约束见 ADR-010。本决策的可验证假设清单见「安全概念」SA-003-1/2/3。
+ **备选**：核心所有权（seL4 模式）——保留为 Phase 2 回退；hypercall 门控转发——运行期动态需求的中间地带。
+ **M4 实现备注（Phase 1，2026-12-20）**：
    * QEMU `virt` 的 `iommu=smmuv3` 只有一个 MMIO 窗（0x09050000/0x20000），覆盖 PCIe root complex；M4 配置流表为线性 64 项，service host SID（0x8/0x10/0x18）为 stage-2 STE（锁定 root 固定于 0x4F100000）、其余 abort。program-then-lock 的完整五步、全量审计与 host PCIe DMA 的 stage-2 翻译均已验证；Phase 2 真板按 SA-003 重新枚举攻击面并落地硬件语义。
    * 五步记录：映射（shim stage-2 只映射 SMMU MMIO；其他 VM 不映射）；配置（`crates/smmu-shim` 搬运构建期流表并编程，`HVC #2` 通知）；审计（EL2 读回全部 64 项 + 21 个寄存器，与构建期表哈希/状态哈希及只读 ID 快照比对）；枚举（QEMU 单 MMIO 窗、无 EL3/别名/power/clock/reset，记 N/A）；锁定（服务 VM 切到 locked stage-2：PCIe ECAM/MMIO 映射、SMMU MMIO `Access::None`；`TLBI`+`DSB/ISB`；shim 随后写 SMMU 触发 stage-2 fault 并验证状态不变，再切 Linux）。
    * 证据：`EVID-M4-SMMU-WINDOW`（窗口度量 `window_ticks`）、`EVID-M4-SA003-1`（`sa003` 注入越权流表项被审计拒绝）、`EVID-M4-SA003-3`（锁定后写 fault + `state_unchanged=1`）、`EVID-M4-PCIE`（service Linux PCIe 枚举与 virtio-pci 绑定）。控制接口按 ADR-008 登记（capability=服务 VM 的 shim 角色；调用者=无中断 EL1 shim；失败语义=`HVC #3` 或审计失败停机；证据 ID 同上）。
    * 边界：QEMU 无 EL3/安全固件、单 MMIO 窗、无 power/clock/reset 寄存器，Phase 2 真板必须重新枚举；shim→Linux 切换前 host PCIe 数据面未启用，Linux 不获得可写 SMMU MMIO，其 DT 不含 SMMU 节点/iommu-map。
    * **4-VM 基线复核（2026-12-26，重构批次 2）**：按 `primacy → service → guest1 → guest2` 重排后，`service` 为 index 1/pCPU1，SMMU 坐标与两阶段语义保持不变：`[smmu] base=0x09050000/0x20000`、`stream_table_base=0x66000000`（64 项×64 B=4096 B）、`[shim] load_offset=entry_offset=0x08000000`（shim 入口 `0x60000000`）、service `ram_base=0x58000000`/Linux 入口 `0x58000000`/DTB `0x67ffe000`/`descriptor_base=0x65000000`/`uart_base=0x0a001000`/`uart_irq=33`、`[pcie] host_vm=service`、legacy INTx SPI 35..38。`tools/test-smmu.py` 现从所选场景配置推导 service index/入口（分别取 shim 入口与 Linux 入口）/UART/pCPU、`far` 与表项数，并断言启动日志偏序、`audit ok entries=64 registers=21`、`table_hash`/`state_hash`、`lock ok`（`pcie_mapped=1`、`smmu_mmio=AccessNone`、`window_ticks=`）、`lock probe fault`（`write=1`、`far=0x9050020`、`state_unchanged=1`）、`shim->linux switch`、顺序 `audit < lock < probe < switch < [service] linux booted`、PCIe/virtio 绑定与 guest DT/驱动无 SMMU 节点；SA-003 模式断言审计拒绝且不进入 Linux，并断言 `ids=1`（ID 快照未变）、`registers=1`、`table_hash=0`、`state_hash_ok=0`。五步语义、审计比较、锁定后写探测与 stage-2 映射规则未改。
    * **证据命令更新（批次 2）**：原 `EVID-M4-SMMU-WINDOW`、`EVID-M4-SA003-1`、`EVID-M4-SA003-3`、`EVID-M4-S2-STE`、`EVID-M4-PCIE`、`EVID-M4-HOST-DATA` 追溯 ID 全部保留，执行命令统一为 `make test SCENARIO=qemu-4vm-smmu-pcie` 与 `make test SCENARIO=qemu-4vm-smmu-audit-reject`（原 `tools/test-m4.py normal|sa003`、`make test-m4` 为历史命令，不删除）。

## ADR-004：设备接口采用 SOAFEE/GENIVI AVP 规范的 virtio-mmio 模型
+ **状态**：已裁决（只读映射 + 写 trap 方案）
+ **摘要**：guest 的设备寄存器页只读映射，写操作经 stage-2 fault 由核心转发给服务 VM；virtqueue 共享内存直通，核心不解析 virtio 语义。
+ **背景**：行业收敛方向是"接口收敛、实现分散"；AVP 规范（2025-02）定义了存储、通信、图形、音频、CAN、GPIO、传感器、看门狗等 virtio 设备接口，是 SOAFEE 生态的事实合同。Murus 只实现 AVP 的**设备子集**（Phase 1：存储、网络、vsock 起步）；IOMMU、USB、摄像头、媒体编解码、加密/TEE/RPMB 等 AVP 设备类别在后续阶段按需实现，不代表不打算支持。
+ **决策**：virtio-mmio + AVP 规范作为对外设备接口合同。Phase 0 仅预留接口层，Phase 1 实现 blk/net/vsock 后端（由特权服务 VM 承载）。"接口层"实际横跨三个角色，明确如下：
    1. **Guest 侧**：virtio-mmio 前端驱动，由 guest OS 自带标准生态实现；
    2. **Hypervisor 核心**：最小转发管线——**寄存器页以只读方式映射进 guest stage-2；guest 写寄存器触发 stage-2 permission fault，由 EL2 转发给服务 VM；virtqueue 共享内存读写直通；doorbell 写天然走 trap**（AArch64 stage-2 已映射的页不会因普通访问自动 trap，只有未映射或权限 fault 才 trap，因此"映射"与"陷阱"必须按本语义统一，两者不再矛盾）。核心**不解析 virtio 语义**：只做寄存器窗口的读写转发与 doorbell 注入，不解析 feature/queue 语义（语义全部在服务 VM）；
    3. **特权服务 VM**：真正的设备实现（寄存器语义模拟、virtqueue 处理、后端硬件驱动），基于 Linux 的 vhost/QEMU/crosvm 生态。
+ **服务 VM 的宿主访问设备**：服务 VM 的 NIC/blk/vsock 宿主后端可以由 QEMU PCIe 设备承担，并必须置于 SMMUv3 之后；这些是服务 VM 的宿主访问路径，不是 guest 的 virtio-pci 接口，不改变本 ADR 的 guest virtio-mmio 合同。Phase 1 在 M4 落地；按 ADR-003，SMMU 配置窗口内服务 VM 只运行无中断 EL1 shim，Linux 服务 VM 在锁定后才加载并启用这些 PCIe 设备。
+ **安全依赖链边界**（约束条款）：virtio 后端只服务 QM guest（IVI 等）与安全 guest 的 QM 部分（日志、调试、OTA）；**安全 guest 的安全相关设备（传感器、显示、执行器）必须走 SMMU 直通，不得经由服务 VM 的 virtio 后端**——否则 Linux 服务 VM 的复杂度会被拖入安全论证。服务 VM 在安全论证中的唯一安全相关活动是 ADR-003 的启动期 SMMU 配置（限定在 program-then-lock 框架内）。
+ **服务 VM 资源预算**（Linux 裁剪量级）：无显示/GPU/Android 框架，仅设备模拟后端、宿主 PCIe 设备驱动 + 极简用户态（musl + busybox，无 systemd）；预期内存 128–256 MB、1 个小核（A55/A510 级）、启动 ~1 s（Phase 2 真板目标；QEMU TCG 只记录实测）——四个 VM 中最小，约占舱驾 SoC 内存 1–3%。启动顺序约束：IVI 设备可用性依赖服务 VM 就绪（静态分区 + 并行启动下可控）。
+ **后果**：与 SOAFEE 生态对齐，采纳者的 guest 可复用成熟 virtio 驱动；代价是设备模型实现工作量后置到 Phase 1。显示例外见 ADR-009（显示合层不走通用 virtio 后端）。共享寄存器页的 cache/ordering、写转发失败语义、所有权边界的可验证假设见「安全概念」SA-004-1/2/3。
+ **备选**：私有 para-virtual 接口——无生态、无驱动复用，放弃。

+ **M3 实现状态（2026-12-20）**：`crates/hv-core/src/virtio.rs` 已建立每设备 4 KiB 共享页：owner stage-2 **只读**（写全部 trap 到 EL2，符合 prompt M3 的只读映射要求）、服务 VM canonical 可写、服务通知 alias 只读；所有映射为 Device-nGnRnE，服务 VM 通过 alias 写 `InterruptStatus` 转发中断。owner 的读直接来自只读寄存器页；EL2 只把 owner 的原始寄存器写应用到共享页，并通过服务 mailbox 通知服务 VM；feature 选择、队列配置、virtqueue 消费与设备语义全部由服务 VM 维护（`service_show_queue` 向 guest 暴露每队列视图）。启动时 EL2 依据构建期配置写入静态设备身份、feature 初值与配置空间，这些值不随 guest 写回而变化，也不构成运行期 feature/queue 解析。此前记录的 EL2 镜像 `DeviceFeaturesSel`/`QueueSel` 偏差已消除。共享页属性/权限/失败语义的证据见 AOU-020、AOU-022。

## ADR-005：语言与工具链——Rust（no_std）+ Ferrocene 合格子集 + 明确 panic 策略
+ **状态**：已裁决（核心禁 alloc；Miri/Kani 范围已限定）
+ **摘要**：核心只用 no_std 且禁用动态分配，内存全部静态分配/池化——项目决策（简化 TCB 与认证证据），不是 Ferrocene 限制；服务 VM 与 guest 不受限。
+ **背景**：Rust 提供内存安全的构造性证据与长期维护性；Ferrocene 提供经 ISO 26262 鉴定的 rustc 工具链（编译器工具置信度 TCL3/ASIL D；core 库子集自 26.02 起 ASIL B/SIL2；alloc 子集等级需按证书确认，不默认 ASIL D），但其合格子集（Language Specification）对语言特性有限制。若现在不遵守子集，日后将写出无法认证的代码。
+ **决策**：
    1. 核心全部 no_std，**禁用 std 与 alloc（动态分配）**——所有内存静态分配/池化。这是项目决策（简化 TCB、避免 alloc 子集等级与认证 allocator 的额外证据义务），不是 Ferrocene 限制。服务 VM 与 Linux guest 不受此限（它们不在认证核心内）；
    2. 从第一天遵守 Ferrocene 语言子集（以子集允许的特性为准，不为便利引入受限特性）；
    3. panic 策略：无 unwind；panic handler = 记录状态 + 进入安全态（wfi/复位），该策略本身写入安全手册；
    4. unsafe 圈禁于 hv-core 与 platform-qemu-virt crate（guest-stub 为 `#![forbid(unsafe_code)]`，无任何 Rust unsafe），开启 `deny(unsafe_op_in_unsafe_fn)`；**unsafe 约束以落点清单为准**——`tools/unsafe-inventory.tsv` 逐处登记分类与论证指针（# Safety / 需求 ID / 注入用例号），CI 用 `tools/unsafe_check.py` 断言源码扫描落点集合（`tools/unsafe_sites.py --sites`）与清单**集合相等**（新增/删除未登记即失败），并断言落点只出现在白名单 `ALLOWED_CRATES = {hv-core, platform-qemu-virt}` 内；cargo-geiger 仅作交叉核对、不作阈值判据（其 README 声明「not meant to advise directly whether code is truly insecure」，且对无 Rust unsafe 的 guest-stub 报 `0/0` 是正确值，不配当红线）。**Miri + Kani 只覆盖可执行的纯逻辑（页表构建器、布局校验、状态机）**——Miri 不能执行 MMIO/inline asm/平台寄存器访问，Kani 对 inline asm 与平台代码同样受限；MMIO/汇编路径用代码审计、单元测试、故障注入 poka-yoke 覆盖，不承诺 Miri/Kani 全覆盖。
+ **后果**：认证工具链路径可行、内存安全证据构造性生成；代价是语言特性受限、unsafe 论证义务集中在少数模块。
+ **备选**：C（生态成熟但证据成本高、维护性差）；Rust 全特性（日后无法认证）——均放弃。

## ADR-006：安全定位——certification-ready 证据包，而非宣称 ASIL 认证
+ **状态**：已裁决
+ **摘要**：交付 certification-ready 证据管线（需求追踪、覆盖率、故障注入、安全手册骨架、AoU 模板、GSN 骨架）与 LTS 冻结分支，供采纳者 fork-and-certify，不宣称 ASIL 认证。
+ **背景**：认证按"冻结配置"取证，开源按"持续演化"生存，二者本质冲突；上游开源项目通常不持有覆盖所有配置的证书（持有者是其认证过的商业变体或特定冻结配置）。但行业存在真实空缺：没有开源 Hypervisor 把认证证据管线作为一等公民交付。
+ **决策**：项目交付 certification-ready 资产，与代码同等地位：需求追踪框架（需求 ID 嵌入测试名、自动生成追踪矩阵）、覆盖率管线（MC/DC 就绪）、故障注入框架（注入 guest 故障验证遏制行为）、安全手册骨架、AoU 假设清单模板、GSN 安全案例骨架。提供 LTS 冻结分支，供采纳者 fork-and-certify。本项目不宣称 ASIL 认证——证据包是给采纳者对冻结 fork 取证的起点。后续（Phase 1 末起）还应补充：安全计划、Item Definition、HARA、TARA（ISO 21434）、依赖/许可证策略、SBOM、可复现构建、工具鉴定计划。
+ **后果**：差异化定位成立（证据管线是护城河）；fork-and-certify 被设计为预期使用方式而非风险；代价是工具链工程投入大于 Hypervisor 本体投入。
+ **备选**：宣称"ASIL-D 设计"——误导且不可辩护，放弃。

## ADR-007：开发平台策略——QEMU 先行（单核→多核参考形态），RK3588S 真板跟进
+ **状态**：已裁决
+ **摘要**：QEMU 先行做机制验证（Phase 0 单核双 VM，Phase 1 SMP + 4-VM 参考形态与边缘超配），RK3588S 真板 Phase 2 跟进；直接真板开发路线放弃。
+ **背景**：QEMU 支撑 CI、社区贡献与验证，避免真板 errata 与硬件调试开销吞噬精力；4-VM 参考形态与 QM 边缘超配涉及新的机制面（SMP、TDM 预算执行），必须在真板前于 QEMU 完成验证。真板选择以“已持有 + 启动链开放 + 可拿 EL2”为最高优先级。
+ **决策**：
    1. Phase 0：QEMU virt 单核双 VM（机制原型）；Phase 1：QEMU SMP + 4-VM 参考配置 + 边缘超配验证；
    2. Phase 2 真板第一目标：**ROC-RK3588S-PC（RK3588S：4×Cortex-A76 + 4×Cortex-A55，Mali-G610，6 TOPS NPU）**——已持有；启动链开放（TF-A + U-Boot，可在 EL2 交接镜像）；**CPU/GIC/UART 等基础外设 mainline 支持较好；DC/GPU/NPU/摄像头/编解码依赖 vendor BSP 与固件，Phase 2 必须把 BSP 版本、ATF/U-Boot、errata、blob 许可列入预算**；CPU/GPU/NPU 规格与满配 RK3588 一致（S 版仅精简 PCIe/显示/网口等接口）；同代存在车规变体 RK3588M，**但其 AEC-Q100/温度等级未经核验，不写"已车规"类结论**；
    3. 定位：RK3588S 为**开发平台**（验证架构、流程与性能），非车规 SoC——生产形态目标仍为车规平台（i.MX8M 系列、TI AM62x、瑞萨 R-Car 白盒 SDK），后续按采纳者需求追加 platform crate。
+ **后果**：迭代快、可自动化、真板移植成本后置（errata 风险亦后置，Phase 2 预算显式预留）；开发平台与生产平台分离——架构与流程验证不被车规 SoC 获取难度阻塞，但 Phase 2 结论需在车规平台上复核。
+ **备选**：直接真板开发——调试效率低，放弃；先车规平台后开发平台——获取成本与调试门槛高，放弃。
+ **2026-12-26 追加说明（QEMU 产品形态定位）**：QEMU 不是一次性的演示替身，而是与真实产品配对、长期存在的验证/预览产品形态。除 SoC 寄存器/pinmux/时钟/复位、真实外设与 vendor 固件等具体硬件差异隔离在 `platform-*` crate 外，核心逻辑、配置解析与校验、启动/绑定/调度、stage-2、vGIC/vTimer、virtio 转发边界、SMMU program-then-lock、console/输入路由与真实 guest 镜像应尽可能共用同一代码路径；不得为 QEMU 另写简化的“仅 QEMU”产品逻辑。新功能默认需要提供 QEMU 可验证路径；单物理 UART 目标形态与 4-VM 通用基线见 ADR-016。

## ADR-008：范围纪律——明确不做清单
+ **状态**：已裁决
+ **摘要**：不做动态调度、overcommit、live migration、多核负载均衡与 x86；hypercall 面保持 capability 风格最小集，新增即评审；恢复与更新限定静态预配置 + 整体切换 + 快速重启。
+ **决策**：不做动态调度、overcommit、live migration、多核负载均衡、x86 支持；hypercall 面保持 capability 风格最小集合（按需新增，新增即评审）。**任何新增 hypercall 必须带：capability（权限对象）、调用者、失败语义、证据 ID**——否则“最小集”会随时间膨胀。
+ **故障恢复与更新边界**（不做项对应的正面形态，2026-11-25 讨论确定）：静态分区哲学下，“恢复”与“更新”的允许形态是**静态预配置 + 整体切换 + 快速重启**，禁止形态是**运行期迁移/换二进制**：

| 诉求 | 边界 |
| --- | --- |
| 硬件救核（lockstep 锁步核/安全岛/spare core） | 兼容——SoC 硬件层特性，对 Hypervisor 透明，无需软件参与 |
| 核故障检测与遏制 | 支持——EL2 监控 RAS/watchdog/故障中断，检测到安全核失效即复位到安全态（ADR-005 的 panic 语义） |
| 预配置降级模式 | 支持——启动配置静态定义“正常/降级”两套，核故障后整体切换 + 快速重启；不做运行期救核迁移（与 ADR-001 固定 TDM 预算冲突，换核即免干扰论证重做） |
| 分区重启（单 VM 复位重建） | 支持——静态分区基础设施，其他 VM 不受影响 |
| guest 内 OTA（A/B 分区、原子切换、失败回滚） | 支持——guest 层自管 + Hypervisor 提供分区复位，GB 44496 的法规形态 |
| VM 热迁移 / Hypervisor live-update | 不做——运行期换资源映射/二进制 = 冻结配置的证据链断裂；Hypervisor 更新走**冷更新 + A/B 双镜像 + 快速重启（冷启动 <100 ms）+ 回滚**；Rust-Shyper 式 live-update 无认证包袱，与 Murus 定位相反，仅作对照 |


+ **后果**：范围可控，可认证性不被破坏，性能预算可测量。
+ **备选**：无——此条为负向约束，违反任一即退出车载定位。

## ADR-009：显示所有权与单屏合层策略（DC 直通仪表 VM + 硬件多平面合层）
+ **状态**：已裁决（方案 A：DC 硬件多平面合成；仪表 VM 不读 Android 像素）
+ **摘要**：DC 直通仪表 VM，Android 只写自己的 framebuffer，仪表只配置平面（地址/格式/z 序）不读 Android 像素；Android 失效时安全内容照常显示。
+ **背景**：舱驾一体参考形态为 4 VM：特权 Linux 服务 VM + 仪表 VM（ASIL-B）+ Android IVI VM（QM）+ ADAS VM（混合关键性，安全通道直通）。当全舱只有一块屏幕时（大屏化趋势），仪表安全内容与 IVI 画面必须合层显示——这是显示路径安全论证的核心场景。多屏反而是简单情况：每块屏幕的 DC 分别直通给对应 VM。"共享 framebuffer 合成"与"DC 多平面"是两种不同架构（前者仪表合成器读 Android 像素再合成，后者仪表只配置平面），本条裁决选后者。
+ **决策**（单屏方案，方案 A：DC 硬件多平面）：
    1. **DC 直通给仪表 VM**：显示控制器是安全显示路径的终点，归仪表 VM 所有；其他 VM 的 stage-2 不含 DC MMIO 映射，物理上无法接触显示输出；
    2. **GPU 直通给 Android VM**：Android 是 GPU 大户；仪表 UI 刻意保持简单（指针、速度数字、警告灯），CPU 渲染进自己的平面即可，无需 GPU；
    3. **共享 framebuffer 由 Hypervisor 分配**：Android 的 GPU 渲染结果落于 Hypervisor 分配的共享 framebuffer 区，作为 DC 平面 1（z 序在下）的扫描源——**Android 只写、DC 只读；仪表 VM 只拿到平面配置权（地址、格式、z 序），不拿 Android 缓冲的读权限**，仪表合成器不读 Android 像素；
    4. **合层由 DC 硬件完成，配置权归仪表 VM**：DC 多平面硬件合成——平面 1（Android 画面，z 序在下）+ 平面 2（仪表安全内容，z 序在上）。合成器角色归仪表 VM：安全内容的合成本身是安全相关功能，应住在安全 VM（它负责配置两个平面的地址/格式/z 序，不做像素搬运）；
    5. **同步机制**（Phase 2 实测选型，二选一或组合）：dma-buf fence / 共享计数器 / 双缓冲——明确谁 signal、谁 wait、超时如何降级；
    6. **格式与 cache 约束**（Phase 2 核验）：linear vs AFBC/tiled；stride、像素格式、色彩空间；DC 是否支持 Android GPU 的输出格式（不支持时需 GPU 写回 linear）；framebuffer cache 属性（non-cacheable/coherent）、SMMU 映射权限、fanout；
    7. **帧活性监控**：仪表 VM 通过共享计数器/fence 检测 Android 掉帧/死机（**不读 Android 像素**）；掉帧/死机时安全内容照常扫描输出，必要时退化到静态安全层。
+ **安全论证抓手**：平面隔离（Android 只能污染自己的平面内存，stage-2 强制；DC 寄存器对其不可达）+ 仪表 VM 对 Android 缓冲只配置不读取（不引入"读恶意像素"攻击面）+ z 序保证（安全内容永远在上层）+ 帧活性降级。三者合起来，仪表 ASIL-B 的论证**不依赖"Android 行为正常"这一假设**。此模式与 QNX 座舱的行业标准做法一致。
+ **后果**：显示后端（合成器）归仪表 VM 而非服务 VM——对 ADR-004 的补充：显示是"仪表 VM 拥有的硬件功能 + 面向 Android 的画面共享接口"，不是通用 virtio 后端；仪表 VM 因此承担显示服务器职责（合理归属，因为安全内容合成属于安全相关功能）。多屏部署下该策略自然退化为逐屏直通。DC/GPU 的 DMA 侧 SMMU 约束（平面隔离成立的硬性前提）见「安全概念」SA-009-1/2/3。**若 SA-009-1 不成立（DC 无法做 SMMU stage-2 细粒度 DMA 限制），方案 A 回退为「静态 DC 配置归 Hypervisor」（启动时写入平面基址/格式/z 序 + 锁定，DC 不再直通任何 VM）——该回退已采纳为 SA-009-1 的默认失效路径（2026-11-25）。**
+ **平台依赖**：依赖 SoC DC 的多平面硬件合成能力，且简单 overlay 平面可独立静态配置（安全子集论证的前提，见 ADR-010）——Phase 2 核验 RK3588S VOP3 的多平面能力。
+ **备选**：Android 独占屏幕 + 仪表并入 Android + 外部 ASIL MCU 驱动独立安全显示区——低成本的"仪表并入 Android"路线，与 4 VM 分离架构冲突，放弃；virtio-gpu 模拟合层——性能与实时性不可接受，放弃。

**2026-12-24 追加更正（ASIL-D 目标）**：原文“仪表 VM（ASIL-B）”是历史表述，保留不改写。自 2026-12-24 起 4-VM 参考配置的 `primacy`（原“仪表 VM”）安全目标提升为 ASIL-D（安全目标，非认证状态）；仪表 OS/显示栈选型属于集成方事项、不是 Murus 范围；原文 ASIL-B Linux 兜底候选需在 ASIL-D 目标下由集成方重估。详见 ADR-017。


## ADR-010：启动时序与早期显示策略（仪表关键路径不经过服务 VM）
+ **状态**：已裁决（阶段 0 仅非安全显示；SMMU 启动优先 B/C）
+ **摘要**：安全警告灯归仪表 VM，早期固件显示仅限非安全内容；SMMU 启动优先“核心写最小流表”或“先配 SMMU 再启仪表”，不留 DMA 裸奔窗口。
+ **背景**：典型 OEM 要求点火后 1–2 秒内显示关键警告灯。直通架构下，仪表显示依赖的只有 CPU 核、自身内存、DC——均为 Hypervisor 静态分配，服务 VM 与 Android 不在仪表的关键路径上（静态分区 + 直通的架构红利）。仪表 OS 选型（RTOS vs Linux）受到启动时序的硬约束。
+ **决策**：
    1. **分阶段显示**：阶段 0（可选）固件级早期显示，**内容限定为非安全 splash/便利信息（QM，在安全论证之外）；安全相关警告灯（制动、电池、转向等）一律不在阶段 0 承诺，归阶段 1 仪表 VM 负责**；阶段 1 静态安全层——预置位图的警告灯/车速框直接 blit 到 overlay 平面，仅依赖 Hypervisor + 仪表 VM 自身；阶段 2 完整动态 UI + CAN 实时数据；
    2. **仪表 VM 自包含约束**：字体、警告灯位图、UI 资源全部预置于仪表 VM 自身内存分区，早期显示不得通过 virtio 从服务 VM 获取资源——防止服务 VM 被拉回关键路径；
    3. **启动顺序策略**：Hypervisor 就绪后优先启动仪表 VM；服务 VM 与 Android 并行启动（不同核、静态分配），不做串行依赖——VM 启动不得串行经过特权 VM，内核需原生支持任意启动顺序（每 VM 独立启动配置 + 并行启动能力）；
    4. **SMMU 启动状态约束**（直通 VM 先于特权 VM 启动的成立条件）：直通设备的 DMA（如 DC 读 framebuffer）需要 SMMU 流可用，而 SMMU 配置责任归特权 VM（ADR-003）——三种解法择一：A. 启动期默认 bypass（隔离生效前窗口内仅可信 VM 活跃、无不可信 DMA 源，安全论证关闭该窗口；仅在 boot chain 能证明"窗口内所有 bus master 都可信且无恶意 DMA"时可用）；B. **核心从静态配置写最小流表项**（早期 VM 设备的静态初始化，区别于通用 SMMU 驱动）；C. **特权 VM 先配置 SMMU 再启动仪表**（警告灯上屏推迟至 ~1.5 s，预算变紧）。**裁决：优先 B 或 C，A 仅作兜底**，Phase 2 实测后从 B/C 中定案。B/C 的取舍依据 bus master 清单（见下）与 SMMU 寄存器的 EL2 可达性（若 SMMU 受 EL3 控制，B 不可行，C 成为唯一选项）；Phase 1 QEMU 中服务 VM 的无中断 EL1 配置 shim 可视为 C 的 Phase 1 形态（ADR-003），B/C 最终取舍仍留 Phase 2；
    * **4-VM 重排复核（2026-12-26，批次 2）**：启动组仍为单一 `boot_group`，不引入等待就绪/分阶段；`primacy`（index 0/pCPU0、stub）先于 `service`（index 1/pCPU1）进入，`guest1`（index 2/pCPU2）与 `guest2`（index 3/pCPU3，2 vCPU/TDM）只在 `service` 之后启动、两者相互无严格先后。`primacy` 自包含、不映射/不编程 SMMU MMIO、不依赖直通 DMA 或 SMMU bypass、启动路径不经过 `service`，且 `service` 的 shim 窗口只在 pCPU1，不阻塞其他 pCPU 上的 `primacy`/`guest`；Phase 1 的 C 形态与 Phase 2 B/C 定案不变。
    5. **bus master 清单**（Phase 2 逐项核验默认状态/配置者/窗口关闭点）：BootROM、U-Boot、DC、GPU、NPU、ISP、USB、PCIe、eMMC、以太网、DSP、安全固件——仅说"没有不可信 VM"不足够，固件自身的 DMA 同样要枚举；
    6. **仪表 OS 选型约束**：RTOS 路线警告灯上屏 ~0.9–1.2 s，从容达标；Linux 路线 ~1.6–2.3 s，需极简裁剪（initramfs、fastboot）才可压进 2 s——启动时序是"仪表用什么 OS"问题里最硬的工程约束。
+ **时间预算**（保守估算，Phase 2 实测校准）：

| 路径 | 固件 | Hypervisor | 仪表 VM | DC/面板初始化 | 警告灯上屏时刻 |
| --- | --- | --- | --- | --- | --- |
| RTOS 仪表 | ~400 ms | ~100 ms（项目冷启动 KPI） | ~200 ms | ~200 ms | ~0.9–1.2 s |
| 精简 Linux 仪表 | ~400 ms | ~100 ms | ~800 ms–1.5 s | ~300 ms | ~1.6–2.3 s |


+ **后果**：Hypervisor"冷启动 <100 ms"KPI 直接服务于该链路，成为硬指标；安全论证的起点定义为"仪表 VM 接管显示时"（阶段 0 固件显示仅限非安全内容，不进入安全论证——该边界由阶段 0 的内容限定保证，而非仅靠 QM 标签）；服务 VM 的启动速度不再影响任何安全功能。
+ **后续阶段关注**：发动机点火瞬间电压跌落（crank 场景）导致的显示复位问题，属电源管理与快速恢复范畴，Phase 2 起处理，SoC 选型时留意低电压显示保持能力。
+ **备选**：仪表早期显示经由服务 VM 中转——把服务 VM 拉回关键路径，否定；阶段 1 静态安全层由 Hypervisor 承担——向 TCB 引入显示代码，与分离内核哲学冲突，否定。

**2026-12-24 追加更正（ASIL-D 目标）**：原文“仪表 VM（ASIL-B）”是历史表述，保留不改写。自 2026-12-24 起 4-VM 参考配置的 `primacy`（原“仪表 VM”）安全目标提升为 ASIL-D（安全目标，非认证状态）；仪表 OS/显示栈选型属于集成方事项、不是 Murus 范围；原文 ASIL-B Linux 兜底候选需在 ASIL-D 目标下由集成方重估。详见 ADR-017。


## ADR-011：项目名与许可证——Murus，Apache-2.0
+ **状态**：已采纳
+ **摘要**：项目定名 Murus，核心代码统一 Apache-2.0；AVP 中文版（CC BY-NC-SA）独立存放 `docs` 仓库，GPL 模块单独仓库，Ferrocene 不 vendor。
+ **背景**：项目名与许可证此前为待决项（旧文档曾倾向 BSD-3-Clause 或 MIT/Apache-2.0 双许可）。项目名影响 crate 命名、仓库地址与文档标题，必须在 Phase 0 前定稿；许可证决定第三方组件能否混入同一仓库。
+ **决策**：
    1. **项目名 Murus**（拉丁语"墙"，与分离内核/隔离边界的隐喻一致）；仓库名不加 `murus-` 前缀：`murus`（核心）、`review`、`guests`、`service-vm`、`manifest`、`docs`；GitHub 组织 `MurusHV`、Gitee 组织 `murus`；
    2. **crate 命名**：`murus` 在 crates.io 已被占用（tmux 插件管理器），但本项目不发布 crate，内部 Cargo package 沿用 `murus-*` 前缀（如 `murus-hv-core`、`murus-platform-qemu-virt`）；若未来要发布，沿用该前缀；GitHub org、域名、商标发布前单独复查；
    3. **许可证 Apache-2.0**：核心/平台/服务用户态/证据工具统一 Apache-2.0；根目录放 `LICENSE`、`NOTICE`；每个源文件加 SPDX 头；用 REUSE 或 cargo-deny 做合规检查；
    4. **许可边界**：AVP 中文整理版是 CC BY-NC-SA 4.0 衍生作品（原 AVPS 正文前言声明 BY-NC-SA；官方页脚版权字符串误写 CC-BY-SA，以正文前言为准），**不得并入 Apache-2.0 仓库**，独立放 `docs` 仓库并保留署名、非商业性使用与相同方式共享；Linux 内核模块 GPL-2.0-only 单独仓库；TF-A（BSD-3-Clause）、U-Boot（GPL-2.0+）走 third_party 或补丁；Ferrocene（MIT/Apache-2.0）不 vendor。
+ **后果**：命名与许可风险清零，Phase 0 可直接建仓；fork-and-certify 采纳者的许可证义务简单清晰。
+ **备选**：BSD-3-Clause（Gunyah 先例，但生态协同面窄于 Apache-2.0）；MIT/Apache-2.0 双许可（增加合规维护面，无必要）；GPL（与商业化采纳者冲突）——均放弃。

---

## 安全概念：Phase 1 关键假设清单（SA-003 / SA-004 / SA-009）
> 说明：本节把 ADR-003/004/009 中「安全论证依赖、但尚未被代码或硬件证实」的命题显式写成**可验证假设（Safety Assumption，SA）**，对应《核查报告-2026-11-24》§14.4 的三条设计残余风险。每条假设含 **断言 / 论证依据 / 验证方法 / 验证阶段 / 失效处置** 五要素。约定：Phase 1 = QEMU 原型（算法与故障注入可验）；Phase 2 = 真板（硬件行为必须实测）。「失效处置」是假设不成立时的回退路径，不等于当前已失败。
>

### SA-003：SMMU program-then-lock 的窗口期与锁定可信
**SA-003-1　窗口期服务 VM 行为受限（可信且可度量）**

+ **断言**：从 SMMU MMIO 映射进服务 VM 的 EL1 配置 shim 的 stage-2，到核心完成全量审计并锁定（撤销写访问）之间的窗口内，只有该 shim 运行；shim 只「搬运」构建期生成的静态 SMMU 配置，不自主调度、不写预期之外的 stream entry；Linux 服务 VM 不在窗口内。
+ **论证依据**：审计只能检测「已写入的内容与预期不符」，无法阻止「审计之后、锁定之前再次写入」；若窗口内服务 VM 可自主写 SMMU，隔离在锁定前即被破坏，因此窗口期必须是单线程、无中断、无调度的配置 shim，且 Linux/用户态/设备驱动均不运行。
+ **验证方法（Phase 1）**：窗口内运行无中断 EL1 shim（no_std、单线程、IRQ 屏蔽、无调度、无堆分配），输入是构建期产物而非现场计算；度量窗口长度（映射→锁定的指令/事务数）并断言窗口内只有 shim（Linux 未加载、无中断抢占、无其他可用设备）；记录 shim→Linux 的切换时间点；故障注入——让 shim 在窗口内写一个越权 stream entry，验证核心全量审计捕获并拒绝进入锁定（停机或回退）。
+ **验证阶段**：Phase 1 原型验证「搬运正确性 + 审计捕获 + 锁定生效」；Phase 2 真板复核窗口期攻击面。
+ **失效处置**：若窗口无法缩短到可论证、或无法证明窗口内服务 VM 无自主调度，回退核心所有权（seL4 模式，ADR-003 备选）。

**SA-003-2　全量审计覆盖所有影响隔离的 SMMU 状态**

+ **断言**：审计覆盖全部 stream table entry、SMR、TCU（含多级表）、全部寄存器与别名寄存器，且**覆盖服务 VM 自己的设备项**（防止窗口内给自己设备开全内存 DMA）。
+ **论证依据**：任一遗漏的 stream entry/别名寄存器都可能构成「给某设备开全内存 DMA」的旁路。
+ **验证方法**：构建期生成预期配置哈希的枚举源 = 同一份 SoC 静态设备拓扑 + SMMU 数据手册；提供「覆盖矩阵」证明审计读取了手册列出的每个影响隔离的寄存器/表项；别名寄存器通过遍历 SMMU MMIO 区间的已知别名地址集覆盖。
+ **验证阶段**：Phase 1 用 QEMU SMMUv3 模型验证审计算法与哈希比对；Phase 2 真板核对别名与 EL3 持有。
+ **失效处置**：若 Phase 2 发现 EL3/安全固件持有部分 SMMU 寄存器、EL2 无法读全部状态，则全量审计不可行，回退核心所有权。

**SA-003-3　锁定不可绕过（写 fault 实测 + 间接通道已枚举）**

+ **断言**：锁定后无任何 VM 能改 SMMU 寄存器——直接 MMIO 写触发 stage-2 permission fault（实测），且不存在 MMIO 别名、secure/EL3、power/clock/reset 等间接改写通道。
+ **论证依据**：直接撤销写访问是必要条件而非充分条件；别名或 reset/power 寄存器可能绕过。
+ **验证方法**：锁定后注入一次写 SMMU MMIO 的尝试，断言触发 fault 且 SMMU 状态未变；枚举 SoC 所有可映射到 SMMU 寄存器的间接通道并在锁定前关闭/由核心独占。
+ **验证阶段**：Phase 1 验证「直接写 fault」；Phase 2 真板枚举别名/power/clock/reset/EL3。
+ **失效处置**：发现无法关闭的间接通道，则把该通道寄存器也纳入核心只读/独占映射，或回退核心所有权。

### SA-004：virtio-mmio 只读映射 + 写 trap 的共享寄存器页语义
**SA-004-1　共享寄存器页的 stage-2 属性与 cache/ordering 一致**

+ **断言**：同一物理 virtio-mmio 寄存器页，在 guest stage-2 中只读映射、在服务 VM stage-2 中可写映射，且**两处均为 Device 内存（non-cacheable、强序）**；guest 读该页读到的永远是「服务 VM 最近写入的设备寄存器值」，无陈旧 cache 行、无撕裂。
+ **论证依据**：MMIO 寄存器页必须按 Device 内存映射；否则 guest 读命中陈旧 cache，或观察到服务 VM 写与 guest 读之间的乱序/撕裂。
+ **验证方法（Phase 1）**：QEMU + 一个最小 virtio 设备验证——服务 VM 写寄存器值 → guest 读同地址 → 断言读到新值；连续读写压测无撕裂；对映射属性做静态断言（页表属性 = Device-nGnRnE）。
+ **验证阶段**：Phase 1。
+ **失效处置**：若平台 cache 属性无法统一（罕见），改为「服务 VM 写后显式 DSB、guest 读前显式 DSB」，并写入 platform crate 注释与安全手册。

**SA-004-2　写转发的失败/超时语义已定义**

+ **断言**：guest 写寄存器触发 stage-2 permission fault → EL2 记录写地址/值 → 转发服务 VM；服务 VM 未就绪/超时/崩溃时，转发有确定失败语义（丢弃 + 错误计数 + guest 侧复位），guest 不挂死、核心不 panic、不泄漏状态。
+ **论证依据**：写 trap 把一次 guest MMIO 写变成跨 VM 往返；服务 VM 不可用时转发必失败，必须有确定语义，否则 guest 设备驱动永久等待。
+ **验证方法**：故障注入——服务 VM 停机后让 guest 写设备寄存器，断言 guest 收到明确失败/设备 reset、核心不 panic；超时路径单独单测。
+ **验证阶段**：Phase 1。
+ **失效处置**：采用「doorbell/寄存器写 fire-and-forget + 错误计数 + guest 超时复位」的简化语义，避免把重试状态机引入 TCB。

**SA-004-3　共享页所有权边界清晰（guest 只读 / 服务 VM 可写 / 其余无映射）**

+ **断言**：该寄存器页 stage-2 归属为 guest 只读、服务 VM 可写、其余 VM 无映射；核心转发路径对每次写访问校验来源（仅限该 guest 的该设备区间），不存在越权转发。
+ **论证依据**：若有 VM 能映射该页或伪造转发请求，隔离与设备模型同时被破坏。
+ **验证方法**：静态检查 stage-2 构建器输出的「每页 owner + 权限矩阵」；动态注入非法 VM 写，断言 fault 且不转发。
+ **验证阶段**：Phase 1。
+ **失效处置**：权限矩阵由配置验证器强制（ADR-002），越权配置在启动期被拒绝。

### SA-009：显示平面隔离的 DMA 侧约束（DC 与 GPU 的 SMMU 限制）
**SA-009-1　DC 的 DMA 读被 SMMU 限制到共享 framebuffer**

+ **断言**：DC 作为 bus master，其 SMMU stream 的 stage-2 只映射 Android 共享 framebuffer（平面 1 源）与仪表自身平面（平面 2 源），不含仪表 VM 内存分区其余部分或其他任何 VM 内存——即使被攻破的仪表 VM 把 DC 扫描基址指向任意 IPA，DC 的 DMA 读也会被 SMMU 拒绝，读不到越权内存。
+ **论证依据**：「仪表 VM 只配置不读 Android 像素」只约束 CPU stage-2，DC 是独立 DMA master，其读不受 CPU stage-2 限制；若 DC 流配置错误，被攻破的仪表 VM 可让 DC 扫描任意内存并显示，把任意内存内容变成可见信息——破坏机密性与平面隔离。
+ **验证方法（Phase 2 真板）**：配置 DC 的 SMMU 流仅允许 framebuffer 区域；让仪表 VM 故意把 DC 基址指向越权 IPA，断言 DC 读被 SMMU fault 拦截（屏不显示越权内容 + fault 计数）。
+ **验证阶段**：Phase 2 真板（RK3588S VOP3/MMU-600）；Phase 1 在安全概念中列为硬性前提（不进 TCB，进 AoU）。
+ **失效处置**（若 SoC DC 不支持对自身 DMA 做 SMMU stage-2 细粒度限制，方案 A 不成立，按优先级备案）：
    1. **静态 DC 配置归 Hypervisor（****✅**** 已采纳为默认失效路径，2026-11-25）**：DC 不再直通任何 VM——启动时由 Hypervisor（或 EL3 固件）一次性写入平面基址/格式/z 序（指向固定 framebuffer carveout），随后锁定 DC MMIO 写访问；仪表 VM 与 Android 只写各自 framebuffer 的像素内容、不再编程 DC。保留 DC 硬件多平面合成（零拷贝、硬件合层），同时堵死「被攻破的仪表 VM 重编程 DC 读任意内存」泄密通道；TCB 只增加一个「静态显示配置 + 锁定」小模块（固定寄存器写 + 锁定，非完整显示驱动），与 ADR-003「核心写最小 SMMU 流表」、ADR-010「核心写最小流表」同一模式。
    2. **仪表 VM 独占显示 + 受限 copy 通道**：无额外硬件，但把 Android 像素 copy/解析放上安全路径、需软件合成，牺牲 ADR-009 追求的零拷贝/硬件合层（即「仪表合成器读 Android 画面」方案 B 的受控版）。
    3. **外部 ASIL MCU 驱动安全显示**：行业标准「安全岛」，最强隔离，代价是额外硬件与 BOM。
+ **失效处置第 1 档对两侧 guest 的驱动影响**（2026-11-25 定论）：相比方案 A，第 1 档**不新增**任何 guest 定制，反而减负——
    - **仪表 VM**：方案 A 需 DC/VOP 驱动（编程平面基址/格式/z 序，Rockchip VOP 寄存器组复杂）；第 1 档退化为 framebuffer 写者（往固定内存刷像素），安全关键代码更小。自研 bare-metal Rust 栈从零写且写得更少；Zephyr+LVGL 的 `flush` 回调指向固定地址即可，LVGL 本体零改动、省掉 VOP 驱动移植。
    - **Android VM**：方案 A 里 Android 本就不拥有 DC（DC 直通仪表 VM），所以「渲染到固定 framebuffer、不编程扫描输出」在两种方案下完全相同，第 1 档对 Android **零新增**改动。Android 唯一共有的工作是显示栈顶层从「真 KMS/VOP 扫描输出」换成「渲染到 framebuffer」——用 mainline `simplefb`/`virtio-gpu`/`drm_fbdev_emulation`/render-node 的标准配置（GPU 驱动与 SurfaceFlinger 不动），属平台配置而非定制驱动，虚拟化 Android（云手机/模拟器）已有成熟先例。
    - **净结论**：第 1 档只是把「DC 编程」从仪表 VM 驱动搬进 Hypervisor 静态配置，仪表 VM 因此省掉 DC 驱动，Android 无新增成本。

**SA-009-2　Android GPU 的 DMA 写被限制到共享 framebuffer**

+ **断言**：Android GPU 的 SMMU stream stage-2 只映射 Android 自身内存 + 共享 framebuffer 写区，不含仪表 VM 内存/安全 VM 内存——即使 Android 被攻破，GPU 也无法 DMA 写仪表平面。
+ **论证依据**：若 GPU 可写仪表平面内存，Android 就能伪造安全内容/覆盖警告灯，平面隔离失效。
+ **验证方法（Phase 2 真板）**：Android 侧尝试让 GPU 写越权 IPA，断言 SMMU fault 拦截。
+ **验证阶段**：Phase 2 真板。
+ **失效处置**：同 SA-009-1；GPU 的 SMMU 流隔离是 QM 大客户端与安全 VM 共存于一块屏幕的 DMA 防火墙，必须成立。

**SA-009-3　同步/帧活性监控不读像素，掉帧判定不依赖 Android 可信**

+ **断言**：仪表 VM 对 Android 帧活性的监控只经共享计数器/fence（元数据），不读 Android 像素；掉帧/死机判定基于仪表侧独立超时计时器，不依赖 Android 主动上报。
+ **论证依据**：一旦仪表 VM 读 Android 像素，就引入「解析恶意像素」攻击面；掉帧检测若依赖 Android 主动 signal，被攻破的 Android 可谎报「正常」。
+ **验证方法**：Phase 2 实测超时降级路径；代码审计确认监控路径无对 Android framebuffer 的读；Phase 1 在 QEMU 验证「计数器/fence 协议」纯逻辑。
+ **验证阶段**：Phase 2（Phase 1 验证协议纯逻辑）。
+ **失效处置**：掉帧检测用仪表侧独立 watch，超时即降级到静态安全层（阶段 1 位图）。

---

## Phase 2 定案项（硬件核验门）
> 以下各项的架构决策均已作出，仅待 Phase 2 真板实测确认——不是开放设计问题。
>

1. **ADR-003 的最终裁决**：已裁决为"Phase 1 服务 VM 方案原型 + Phase 2 真板攻击面分析后定案"；Phase 2 依据：SMMU 受 EL3 控制程度、全量审计可行性、bus master 清单；回退方案：核心所有权（seL4 模式）；
2. **ADR-009 的平台依赖核验**：核验 RK3588S VOP3 多平面硬件合成能力（Phase 2 硬性核验项）；同步机制（fence/计数器/双缓冲）与格式/cache 约束 Phase 2 实测选型；**SA-009-1 失效处置已定**（2026-11-25）——若 DC 无法做 SMMU stage-2 细粒度 DMA 限制，回退第 1 档「静态 DC 配置归 Hypervisor（启动写入 + 锁定）」，已采纳为默认失效路径；
3. **ADR-010 的 SMMU 启动方案**：已裁决为优先 B（核心写最小流表）或 C（先配 SMMU 再启仪表），Phase 2 实测定案，A（默认 bypass）仅作兜底；
4. **仪表 OS 选型**（Phase 2 真板阶段定案，候选分层）：
    - 行业标准答案：QNX OS for Safety（ASIL-D 认证、Screen 图形栈）——闭源昂贵，定位为"目标 guest 兼容性"而非开发选项；
    - 开源首选：Zephyr + LVGL（Zephyr 目标 IEC 61508 SIL3/SC3，但 scope 待定、认证尚未完成；LVGL Safe 声称 ASIL-B，目前 v0.1.0 preview 尚未鉴定——两者均**不能写成"已获批准/认证推进中"**，生产级需集成方主导鉴定；本田/瑞萨/NXP 等参与，含 Rust 支持路线）；
    - 项目原生路线：自研 bare-metal Rust 安全显示栈（ADR-009/010 已将安全显示压缩为"静态 overlay + 帧活性 + CAN 数据"极小子集；与 ADR-005 Rust 栈同构，DC 子集驱动由 platform crate 承担；无先例）；
    - 兜底：ASIL-B 认证 Linux（EB corbos Linux / Red Hat IVOS，2026-10 有量产级仪表展示）——启动时序压不住时启用；
    - 决策点：SoC 厂商安全显示 SDK 覆盖 RTOS 则走 Zephyr + LVGL，否则自研 Rust 最小栈。


## ADR-012：M5 TDM 边缘超配与 platform trait 首次冻结（2026-12）

- **背景**：M5 要求固定 4-VM 基线（5 vCPU / 4 pCPU）验证静态 TDM 预算执行、测量边缘超配，并冻结 platform trait；M4 的 SMMU 原型与 4-VM 配置同时落地。
- **决定**：
  1. 固定参考配置 `crates/platform-qemu-virt/config/m5.toml`：仪表/ADAS/服务 VM 独占 pCPU0–2，Android Linux 替代 VM 的 2 vCPU 在 pCPU3 上按 `period_us=2000`、每槽 `budget_us=1000` 静态分时；安全 vCPU 永不入表。
  2. TDM 调度器按槽位选择 vCPU，并在每次切换末尾以槽位预算重装 CNTHP；测量用 `tdm_measure` 记录 `CNTPCT_EL0`，报告脚本产出预算偏差/抖动分布；QEMU TCG 数字仅作指示，不作为真板实时性结论（AOU-027/028）。
  3. platform trait 以 `platform-trait-1.0.0` 冻结：`Platform` 方法集 + `El2Irq` 枚举；允许带默认方法/枚举变体的最小演化；`tools/check-platform-boundary.py` 在 CI 静态断言 platform 只引用 `Platform`/`El2Irq`/`config`/`boot`。
  4. 需求追踪工具 `tools/traceability.py` 作为 M5 交付，生成 `doc/traceability-report.md`；当前覆盖 90 个 `# Examples` 公共项（25 doctest + 65 书面豁免），未覆盖即 CI 失败。
- **后果**：M5 验收以 QEMU 机制与报告证据为准；真实 guest/真板时延与性能留 Phase 2 复核。EL2 对 owner virtio 页只做原始写转发与服务 mailbox 通知（owner 读为只读直接映射）；feature/queue 语义由服务 VM 维护（ADR-004 的 M3 实现偏差已消除）。M5 的 vCPU 分时复用由 EL1 FP helper 保存/恢复 guest FP 上下文（AOU-029）。
- **证据**：`doc/m5-tdm-report.md`、`doc/platform-trait-freeze.md`、`doc/architecture-freeze.md`、`doc/phase2-preflight.md`、`tools/test-m5.py`、`.github/workflows/ci.yml`。

## ADR-013：通用 IPC——静态共享通道 + HVC #4 doorbell（2026-12）

- **背景**：Phase 0 的共享内存 IPC 桩只预留了每 VM 的 IPC 区域；Phase 1 要求升级为 doorbell/事件机制，同时不能把通用的、会随业务增长的解析逻辑放进 EL2 TCB。
- **决定**：
  1. 通用 IPC 采用配置期静态声明的单向通道（`[[ipc]]`：name/from/to/base/irq），每个通道 8 KiB，sender 与 receiver 映射 Normal ReadWrite，其它 VM 不映射。
  2. 门铃使用 `HVC #4`，x0 为 channel index；EL2 仅做 capability 校验（调用者必须为配置的 sender）、禁止目标 halted 和 pending bit 合并，不解析共享区内容。接收方在下一次 EL2 进入时获得配置的虚拟 IRQ。
  3. 共享区布局与环形读写协议由 guest 侧约定（`crates/hv-core/src/ipc.rs` 给出常量）；失败语义见 AOU-030；遵循 ADR-008 的 capability/调用者/失败语义/证据 ID 四要素。
  4. guest descriptor 在固定 `0x100` 处携带每 VM 的端点表（计数 + `{ring_base, channel_and_role, irq}` 数组），旧 `0x18`/`0x30`/`0x38` 填首个端点；bare-metal stub 与 Linux 驱动都按端点表发现本 VM 的多条收发通道。该扩展不改变 `HVC #4` 语义、通道上限或环形布局。
- **后果**：IPC 不扩大 EL2 的语义解析面，也不引入动态资源分配；代价是通道静态、每通道一个 sender、无端到端流控，sender 需遵守环形索引约定。IPC 是 M3 的代码骨架与独立验证路径，不替代 virtio 的寄存器页转发模型；vhost/virtio 仍由服务 VM 实现。
- **备选**：SGI 中断直接通知（需要目标核绑定与 EL2 路由，扩展性差）；共享内存轮询（无事件、浪费预算）；virtio-vsock 作为唯一 IPC（把通用服务通信绑死在 virtio 语义上）。
- **证据**：`crates/hv-core/src/ipc.rs`、`crates/hv-core/src/config.rs`（`IpcChannel`/验证）、`crates/guest-stub/src/entry.s`、`crates/platform-qemu-virt/config/qemu-4vm-ipc.toml`、`tools/test-ipc.py`、`make test SCENARIO=qemu-4vm-ipc`；Linux 端点见 ADR-014/AOU-031。

## ADR-014：Linux VM IPC 端点发现与驱动边界（M3）

- **背景**：M3 已将 Linux 作为 ADAS/service guest 运行；通用 IPC 的 bare-metal 实现（ADR-013）只有 stub 能直接调用 `HVC #4`，Linux 需要可发现、可测试、且不扩大 EL2 语义面的入口。
- **决定**：
  1. 复用 ADR-013 的静态 `[[ipc]]` 通道与 8 KiB 共享区；host 构建期 DTB 为每个端点生成 `murus,ipc` 节点（reg/channel-id/role/interrupts），EL2 不解析 DTB。
  2. Linux 使用 built-in platform 驱动（`drivers/misc/murus-ipc.c` + `include/uapi/linux/murus_ipc.h`），暴露 `/dev/murus-ipcN`；sender 经 ioctl 执行 `HVC #4` doorbell，receiver 以虚拟 IRQ 和 ACK 配合；共享区布局/环形协议仍由 guest 约定。
  3. 驱动随 6.18.68 目标 patch queue 构建（`CONFIG_MURUS_IPC=y`），静态测试程序 `murus-ipc-test` 进 initramfs/rootfs 与 artifact lock；统一验收配置为 `qemu-4vm-ipc.toml`（`primacy` stub + `service` Linux + `guest1`/`guest2` Linux，6 条静态单向通道），测试程序枚举本 VM 全部端点并按通道/角色/对端输出可机判结果。
- **后果**：Linux 与 bare-metal 共用同一 capability/失败语义（AOU-030），EL2 不解析 payload；新增一个内核补丁队列项和 DT ABI（AOU-031）。代价是内核需 rebuilt/revalidated，且通道仍为静态、单 sender。
- **备选**：把 IPC 实现为 virtio-vsock 设备（会把通用 IPC 绑定到 virtio 语义且扩大 device 配置面）；用户态直接映射物理地址（不可行且绕过 capability 校验）；运行时动态创建通道（违反静态配置/EL2 最小语义原则）。
- **证据**：`guests/kernel/driver/murus-ipc.c`、`guests/kernel/patches/0001-murus-ipc.patch`、`guests/include/linux/murus_ipc.h`、`guests/tests/murus-ipc-test.c`、`murus/tools/test-ipc.py`、`make test SCENARIO=qemu-4vm-ipc`。


## ADR-015：Phase 1 交互式 console——平台原语 + 可选配置（2026-12）

- **背景**：Phase 1 的 M3/M4/M5 已让 Linux 成为可用的开发 guest，但 `make run` 只展示 stub VM 的标签行，Linux 的 `ttyAMA0` 没有用户可控的交互入口；文档中的 QEMU 路由又被误解为「一个 VM 必须绑定一个独立 TCP 端口」。用户在 Phase 1 收尾时明确要求交互 console 必需，同时不能改变已冻结的 VM 隔离、调度与 EL2 语义边界。
- **决定**：
  1. 交互 console 作为 **platform 可选能力**：platform trait 追加 `console_read`、`console_write`、`set_log_paused`、`set_console_focus`（全部默认实现，`platform-trait-1.1.0`），由平台实现字节 I/O，EL2 只保存焦点/暂停状态并路由。
  2. QEMU 保持两条物理串口：UART0 输出 hypervisor 日志；UART1 作为所有 VM 虚拟 UART 的共享后端并暴露为 TCP chardev。EL2 在 UART1 上游做 mux 状态机：`console_escape`（默认 `Ctrl-A`）后 `0` 回日志、`N` 聚焦 VM N-1、`p` 暂停/恢复日志、`?` 帮助；焦点不影响调度/绑定。
  3. 默认配置仍为纯 stub 场景；`m3-console.toml` 显式启用 `console_shell=true` 与 console 配置，`make console` 使用它。CI/回归默认使用 raw stdio，避免 mux 转义污染断言；`make test-console` 覆盖聚焦、暂停、双 VM shell。
  4. service VM 的登录/提示符由 guest 侧初始化脚本决定；console 不改变 PSCI/shutdown、安全路径或 FP 策略。Phase 1 的配置矩阵把该场景独立列出，不视为 M1–M3 验收的默认输出。
- **后果**：用户可以在 Phase 1 的 Linux guest 中交互调试；额外复杂度仅限 platform 字节接口与 EL2 mux 状态，无动态配置/解析负载。代价是 console 只在带 `console_shell` 的 Linux 配置中有 shell，stub 默认配置仍无 shell；独立 TCP per VM 留作后续扩展而非验收要求。
- **备选**：每 VM 一个 TCP server（QEMU 仅两条物理串口，会增加平台配置复杂度）；只用 QEMU monitor 发字符（没有 EL2 mux，无法满足串口焦点语义）；把 console 塞进服务 VM 用户态（安全 VM 日志路径依赖服务 VM 存活，违反 Phase 1 约束）。
- **证据**：`crates/platform-qemu-virt/src/uart.rs`、`crates/hv-core/src/platform.rs`、`crates/hv-core/src/boot.rs`、`crates/platform-qemu-virt/config/m3-console.toml`、`tools/test-console.py`、`make console`/`make test-console`、`doc/platform-trait-freeze.md` 1.1.0。
- **2026-12-26 追加更正（批次 4，当前口径）**：下文更正替代本文旧配置/目标/连接/退出说明；历史正文保留不改。
  1. 双 UART 语义：UART0 是完整日志通道（EL2 日志 + 所有 VM 带 `[vmname]` 标签的输出，含焦点 VM 镜像行）；UART1 只输出焦点 VM 原始字节流与 `[murus-console]` 控制消息，非焦点 VM 不向 UART1 输出；`log-only` 时 UART1 只有控制消息、所有 guest 行带标签进 UART0。前缀 + `p` 只暂停/恢复 UART0 日志中的 guest 行，不影响 EL2 日志与焦点 VM 的 UART1 交互流；前缀 + `?` 显示各 VM `rx-dropped` 与 `tx-dropped`；双按前缀向焦点 guest 发送字面前缀字节；前缀 + `0`/`1..n` 对应 log-only 与配置中的通用 VM 名。
  2. 4-VM 通用基线：console 场景为 `qemu-4vm-console`（`primacy` stub + `service`/`guest1`/`guest2` Linux），所有入口/配置/场景命名以 `scenarios.json` 为单一真值；不再保留 `m3-console.toml`、`make console`、`make test-console`。焦点列表、帮助与状态输出均从配置读取通用 VM 名。
  3. escape 前缀可配置：默认 `0x01`（Ctrl-A），通过 `[hypervisor] console_escape` 或构建期 `CONSOLE_ESCAPE` 覆盖（`make run`/`make test` 入口支持，接受 `0x1d`、`Ctrl-]`、`^]` 等）；允许非打印控制字节，拒绝 `0x00`、可打印字节以及 CR/LF/TAB/退格/ESC/Ctrl-C/Ctrl-D/Ctrl-Q/Ctrl-S/Ctrl-Z；非法值在配置生成阶段报错并列出允许范围与示例。`console_help`、`unknown command`、`no such VM`、焦点与状态提示始终显示当前生效前缀名称；`Plan:`/启动日志打印实际前缀字节与按键名。
  4. QEMU 兼容与退出：`make run SCENARIO=qemu-4vm-console` 使用可移植的 `-monitor stdio`；当前终端是 QEMU monitor，输入 `quit` 回车退出 QEMU，不再使用 `Ctrl-A x`/`Ctrl-C` 退出说法。QEMU mux escape 经 `-echr` 设为与 EL2 前缀不同的字节（默认 `0x1d`，EL2 前缀为 `0x1d` 时改用 `0x02`），EL2 前缀只从 `nc`/TCP console 通道消费，不会被 QEMU monitor 吞掉。CI 固定 QEMU 10.2.1、开发机 11.1.3；本机仅可用 11.1.3 的实测记录见批次 4 报告。
  5. 连接方式：统一 `nc 127.0.0.1 4444`（`CONSOLE_PORT`/`--console-port` 覆盖端口），不再要求额外串口转发工具；终端行规程/回显问题可用 `stty raw -echo` 后 `nc`、结束再 `stty sane`，不回退安装串口工具。
  6. 交互 tty 与日志：guest init 的交互 shell 取得控制终端（`setsid -c`/`cttyhack`），消除 `can't access tty; job control turned off` 并验证 Ctrl-C/作业控制；DTB bootargs 移除 `keep_bootcon`（保留 `earlycon`），测试断言每个 Linux VM 的 `Freeing unused kernel memory` 只出现一次（同一 printk 不重复）。
  7. 测试与演化：`qemu-4vm-console` 与 `qemu-4vm-single-uart` 自动化参数化 escape，覆盖默认 `0x01` 与至少一个非默认值（如 `0x1d`）下的焦点、`p`、`?`、双前缀字面量、log-only 与输入透传；单 UART 目标形态见 ADR-016。`platform-trait-1.2.0` 仅追加带默认实现的 `console_output_dropped`，既有签名/语义不变。
  8. 追加证据：`tools/test-console.py`、`tools/test-single-uart.py`、`tools/testlib.py`、`scenarios.json`、`crates/platform-qemu-virt/config/qemu-4vm-console.toml`、`crates/platform-qemu-virt/config/qemu-4vm-single-uart.toml`、`make test SCENARIO=qemu-4vm-console`、`make test SCENARIO=qemu-4vm-single-uart`、`docs/murus-refactor/run/04-report.md`。


## ADR-016：物理 UART 目标形态与 QEMU 4-VM 通用基线（2026-12-26）

- **状态**：已裁决（重构批次 4）
- **背景**：QEMU 双 PL011 只是让 hypervisor 日志与 VM 控制台可同时观测的测试夹具，不应固化为架构模型。真板通常只有单物理 UART（甚至不引出），单通道必须同时承载 EL2/VM 带标签日志、输入 escape mux 与有界丢弃计数；同时 QEMU 各场景需要统一为 4-VM 通用基线，但核心与配置校验器不能因此收窄为固定数量/固定名称。
- **决定**：
  1. **QEMU 双串口只是夹具**：`qemu-4vm-console` 用 UART0 完整日志 + UART1 焦点控制台验证双通道语义；目标架构支持单物理 UART。
  2. **单 UART 目标形态在 QEMU 上先验证**：新增 `qemu-4vm-single-uart`（单 chardev，`-monitor none`），EL2 日志与全部 VM 带 `[vmname]` 标签的日志在同一通道输出；输入 escape mux 使用可配置前缀（默认 Ctrl-A）；焦点只影响输入路由与焦点 VM 输出形态，不改变调度/绑定；焦点 VM 输出原始流，非焦点 VM 输出带标签行，控制消息带 `[murus-console]` 前缀，`log-only` 时全部带标签。
  3. **输出非阻塞与有界**：单 UART 的 guest/控制输出先进入静态有界 TX 环（无堆分配），由 EL2 定时器路径调用平台 `console_read` 时非阻塞排空，不在 timer/调度路径忙等硬件 FIFO；环满丢弃并计数，`?`/状态显示 `tx-dropped`；guest RX 丢弃按 VM 显示 `rx-dropped`。
  4. **实现边界**：单/双 UART 差异收敛在 `platform-qemu-virt` 接线层，核心 mux/焦点/日志状态机与配置解析保持与串口数量无关；`Platform` trait 仅按 `platform-trait-1.1.0` EVOLUTION 追加带默认实现的 `console_output_dropped`，冻结版本因此升为 `platform-trait-1.2.0`，既有签名/语义不变。
  5. **QEMU 工作形态统一 4 VM**：所有 QEMU 配置/场景使用 `primacy`/`service`/`guest1`/`guest2` 4-VM 通用基线；但 `murus-hv-core`、`murus-config` 与校验器保留任意 VM 数量的通用能力（不同数量合法/非法夹具继续保留），4 只是 QEMU 夹具而非核心限制。
  6. **真板生产化留 Phase 2**：每 VM 静态有界环形缓冲与时间戳、溢出丢弃计数、服务 VM 经 vsock/virtio-console 聚合落盘、安全 VM 日志采集不依赖服务 VM 存活、生产配置可禁用交互输入、物理 UART IP/时钟/波特率/pinmux 归 platform crate；本 ADR 只保留方向与约束，不提前实现。
- **后果**：Phase 1 在 QEMU 上验证单 UART 共享通道、标签、escape、阻塞边界与有界丢弃，降低 Phase 2 真板首次验证风险；QEMU 双串口场景继续作为定位夹具。代价是平台层需维持单/双两种接线和 TX 环状态，测试需同时覆盖两种模式与至少两个 escape 前缀。
- **备选**：继续只保留双 UART 场景（把单 UART 推迟到真板，风险后置，否决）；用服务 VM 用户态聚合所有日志（安全 VM 日志依赖服务 VM 存活，违反约束，否决）；为单 UART 在核心增加专用路径（破坏核心与串口数量无关原则，否决）。
- **证据**：`crates/platform-qemu-virt/src/lib.rs`、`crates/platform-qemu-virt/src/uart.rs`、`crates/platform-qemu-virt/config/qemu-4vm-single-uart.toml`、`crates/platform-qemu-virt/config/qemu-4vm-console.toml`、`crates/hv-core/src/platform.rs`、`crates/hv-core/src/boot.rs`、`tools/test-single-uart.py`、`tools/test-console.py`、`tools/testlib.py`、`scenarios.json`、`make test SCENARIO=qemu-4vm-single-uart`、`make test SCENARIO=qemu-4vm-console`。


## ADR-017：ASIL-D 仪表准入的虚拟化不变量（2026-12）
+ **背景**：2026-12-24 起，4-VM 参考配置中 `primacy`（仪表位）的安全目标由 ASIL-B 提升为 ASIL-D（[`project-vision.md`](project-vision.md) 4-VM 表）。Murus 是面向车载 ARM 的 Type-1 静态分区 Hypervisor；其职责边界仅在于**虚拟化设计不阻碍 ASIL-D 仪表**，仪表 OS/显示栈的认证选型属于集成方决策，不在本 ADR 范围。ASIL-D 仪表能否准入，取决于一组虚拟化不变量是否被架构硬性保障；本项目要求在 Phase 1 的 QEMU 工作形态内即可验证这些不变量，避免 Phase 2 真板阶段出现结构性返工。ADR-006（不宣称 ASIL 认证）不变：本 ADR 定义的是"不阻碍"的设计门槛，不是认证结论。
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
| INV-6 | **失效出口确定**：EL2 自身失效（panic/abort、嵌套/意外 EL2 异常、SMMU 审计失败等）记录证据后按平台出口策略确定性进入安全态（生产构建经 `platform_exit(status!=0)` 走 PSCI `SYSTEM_RESET` 整机复位，`test-run` 走 semihosting 退出；不得 panic 后继续执行）；guest 侧同步故障只遏制故障 VM；Phase 1 不自动重启 VM、无 EL2 主动看门狗（外部安全机制联动归平台/AoU） | `qemu-4vm-nested-el2-fault` 场景；代码审查；`AOU-009`/`EVID-NO-WATCHDOG` 按实现追加更正 | 机制已满足；2026-12-27 批次 7 完成文档口径对齐：`AOU-009`/`EVID-NO-WATCHDOG` 已按 Phase 1 生产出口（平台整机复位、EL2 无主动看门狗）追加更正；guest 异步故障见 INV-9 |
| INV-7 | **中断语义可界**：安全 VM 的虚拟中断优先级与抢占语义由 guest 可配置的 GIC 优先级与 `ICH_VMCR_EL2` 优先级掩码决定（取消注入点硬编码优先级），待注入队列按优先级出队且溢出可观测；通用 SPI/SGI 注入可用（SPI 按 `[[irq]]` 路由；SGI 经唯一新增 hypercall `HVC #6`，仅同 VM 内跨 vCPU 投递，per-vCPU 虚拟中断状态用静态池）；虚拟 UART RX 注入已有 `console_inject_rx` 仅核验 | 新增 `qemu-4vm-irq` 场景（路线 A：Linux 占位 + virtio-mmio，需 guest 工件，CI 归 `qemu-guest-scenarios`）：vGIC 优先级/抢占、通用 SPI 注入与跨 vCPU SGI 注入（`guest2` 2 vCPU@TDM 双向）断言，以事件顺序与状态（`ICC_IAR1` 顺序、LR 状态、维护中断/EOI 行为）可机判，不以 QEMU TCG 墙钟为判据 | 已满足（Phase 1 QEMU 级；批次 6 `qemu-4vm-irq` 实跑）：vGIC 优先级/抢占、通用 SPI/SGI 注入（`HVC #6`）可机判；虚拟 UART RX 注入已接入统一优先级来源仅核验，未重做；完整嵌套/异常路径仍留 Phase 2 |
| INV-8 | **产品路径一致**：安全 VM 的虚拟化逻辑与 QEMU 验证路径共享同一代码面；QEMU 专用分支不得绕过产品逻辑；QEMU 产品形态须能同时承载全部定义功能（不以“每个功能一个版本/配置”替代） | 代码审查；platform 边界检查；重构契约（2026-12-22 重构交接包，随仓库留档作历史记录，不构成长期规范）§1 第 5 条「最大代码面共享」与「产品形态完整性」；产品形态累积参考场景 `qemu-4vm-full`（同一 4-VM 配置/同一份 hypervisor 同时启用 4-VM/TDM + IPC + virtio + SMMU/PCIe + console；例外：批次 6 的 `qemu-4vm-irq` 使用独立配置 `qemu-4vm-irq.toml` 做中断不变量专项验证，不要求把其设备组合并入 `qemu-4vm-full`） | 已满足（重构契约固化；产品形态完整性由批次 5 的 `qemu-4vm-full` 累积场景验证，单一功能配置仅作定位/回归分解） |
| INV-9 | **异步故障单 VM 遏制**：guest 侧 SError/FIQ（及可归因于单个 VM 的未预期异常）确定性终止故障 VM（记录证据 + halted）并继续调度其它 VM，不得触发整机复位；EL2 自身/嵌套异常仍走 INV-6 的确定性安全出口 | `qemu-4vm-vm-fault-isolation`（真实 lower-EL 异常路径，不以代码审查替代）；受影响场景回归 | 已满足（Phase 1 QEMU 级；批次 7 `qemu-4vm-vm-fault-isolation` 实跑）：lower-EL FIQ/SError 经 `hv_async_handler` 记录证据并 halt 整个 VM，其它 VM 继续调度；EL2/嵌套异常仍走 INV-6 的确定性安全出口 |
| INV-10 | **复位/重建状态一致**：任何 VM 复位/重建路径（PSCI `SYSTEM_RESET`、外部重启命令、故障后重启）必须使目标 VM 的 EL2 维护状态一致清零/重建（partition、镜像/DTB、descriptor、上下文/vGIC/FP/`cntvoff`、IPC pending、virtio pending、console RX）；SMMU owner 还须清 `SMMU_LOCKED`/`SMMU_PROBE_DONE`/审计快照并重走 program-then-lock 五步（或确定性拒绝重启直到支持）；不得破坏其它 VM | `qemu-4vm-vm-restart`（含 SMMU owner 路径、外部命令与非法/陈旧命令）；主机单测；受影响场景回归 | 已满足（Phase 1 QEMU 级；批次 7 `qemu-4vm-vm-restart` 实跑）：`reset_vm` 清分区/镜像/descriptor/上下文/vGIC/FP/cntvoff/IPC/virtio/console pending；SMMU owner 复位清 lock/probe/审计寄存器快照并重跑 program-then-lock 五步 |


3. **门禁与文档固化**：[`phase2-preflight.md`](phase2-preflight.md) 增加「ASIL-D 仪表准入不变量」对照表并逐项登记检查结果（INV-7 从"Phase 2 前置"改列为"Phase 1 收尾批次 6"；INV-9/INV-10 与 ADR-018 外部重启接口列为"Phase 1 收尾批次 7"，并在 `qemu-4vm-vm-fault-isolation`/`qemu-4vm-vm-restart` 通过后登记证据）；[`architecture-freeze.md`](architecture-freeze.md)、`doc/phase1-audit.md` 追加说明（不改写历史）；[`project-vision.md`](project-vision.md) 4-VM 表以**追加日期更正**方式注明 `primacy`（原“仪表 VM”）安全目标为 ASIL-D（安全目标、非认证状态；保留原文 ASIL-B 与历史称呼不改写），并注明仪表 OS 选型为集成方事项、非 Murus 范围；[`architecture-decisions.md`](architecture-decisions.md) 中 ADR-009/ADR-010 的"仪表（ASIL-B）"表述只追加更正说明、不改写原文。
4. **INV-7 纳入 Phase 1 收尾的必做补项**，不并入 2026-12-22 的 1–5 重构批次（其契约是"重构入口/4-VM 通用形态/console/文档收口，不是开启新功能阶段"）；作为重构完成后的独立批次 6 实施，范围仅限 vGIC 优先级/抢占与通用 SPI/SGI 注入（含优先级来源取消对 `0xA0` 的硬编码并接入 guest GIC 优先级与 VPMR、待注入队列按优先级出队且溢出可观测、host SPI 转发记账泛化与 `[[irq]]` 目标 vCPU 语义、并补齐静态 per-vCPU 虚拟中断状态（编译期常量容量、不引入 alloc）；SGI 注入经唯一新增 hypercall `HVC #6`（仅同 VM 内跨 vCPU 投递，ABI/状态码见批次 6，验收须由 2 vCPU@TDM 的 `guest2` 双向覆盖）；`qemu-4vm-irq` 激励源为 Linux 占位载荷 + 至少两个 virtio-mmio 设备（不启用 PCIe/SMMU），需 guest 工件，CI 归 `qemu-guest-scenarios`；虚拟 UART RX 注入已有 `console_inject_rx`，仅核验不重做；需求/E1/AOU/证据/文档同步），不改调度/TDM 算法、不修改 `HVC #0`–`#5`、除 `HVC #6` 外不新建 hypercall、不改 SMMU 五步与 stage-2 规则。
5. **Phase 2 真板证据门**（不构成 Phase 1 QEMU 阻塞，但必须在 Phase 2 闭合）：真板 SMMU 攻击面枚举与锁定窗口裁决；EL2 WCET 与中断延迟真板实测（QEMU TCG 仅指示，AOU-028）；DC 直通/合层与 SA-009-1..3 验证；平台安全机制（watchdog/RAS/复位）与安全手册；安全岛真实传输接口（mailbox/共享内存+SPI 或 SCMI/EL3 转发）、安全岛决策/认证/FTTI 与自动恢复策略；正式的安全概念/HARA/FMEA/FTA 不在本 ADR 内。
6. **INV-9/INV-10 与外部安全岛重启命令接口纳入 Phase 1 收尾的必做补项（批次 7）**：恢复由平台/集成方或安全岛决定，Murus 不实现安全岛决策/看门狗/自动重启策略；但单 VM 重启入口必须在 hypervisor 侧——除已有 guest 自复位 PSCI `SYSTEM_RESET` 外，按 ADR-018 以**平台事件通道**（`Platform` trait EVOLUTION 扩展，不新增 guest hypercall）接收外部安全岛/平台的单 VM 重启命令，经校验后调用与 INV-10 一致的重建路径，并向平台发布 VM 故障/停机/重启状态供安全岛决策；Phase 1 在 QEMU 上以平台夹具验证共享 EL2 路径，真板传输与安全岛事项留 Phase 2。批次 7 同时补齐 INV-9（guest 侧 SError/FIQ 仅遏制故障 VM，不整机复位）、INV-10（`reset_vm` 状态清除与 SMMU owner 重建一致性）与 `qemu-4vm-vm-fault-isolation`/`qemu-4vm-vm-restart` 场景，不改调度/TDM 算法与 SMMU 五步顺序（仅允许复位后按原顺序重建）、不修改 `HVC #0`–`#5` 与批次 6 的 `HVC #6`；详见批次 7 范围（故障遏制、复位一致性与外部重启接口）与 ADR-018（2026-12-27 合入）。
+ **后果**：
    - 正面：Phase 1 QEMU 成为"对 ASIL-D 仪表结构不阻碍"的可验证基线，真板阶段只剩平台/时序证据，不出现架构返工；不变量可由配置校验、场景断言与门禁机判，不依赖人工记忆。
    - 代价：补齐 INV-7 是对已冻结 vGICv3 语义的增量（`ICH_LR` 优先级/抢占位、维护中断与注入路径、通用 SPI/SGI 注入、唯一新增 hypercall `HVC #6` 与静态 per-vCPU 虚拟中断状态），需同步需求 ID/E1/AOU/证据与文档；批次 7 补齐 INV-9/INV-10 与 ADR-018 平台事件通道需按平台 trait EVOLUTION 规则演进并同步 `platform-trait-freeze.md`、复位依赖的资源清理与 QEMU 夹具；[`phase2-preflight.md`](phase2-preflight.md) 未勾选项需拆分（INV-7 归批次 6，INV-9/INV-10 与外部重启接口归批次 7，其余留 Phase 2）；仪表 OS 选型从 Murus 事项中除名。
    - ASIL-D 的系统性证据（MC/DC、独立性 I3、工具鉴定、Ferrocene `core` 子集仅认证到 ASIL-B 等）仍是后续事项，本 ADR 不代替之。
+ **备选**：
    - 只在 Phase 2 前置清单里记录不变量——太晚，结构性约束在真板才暴露需返工；不采用。
    - 把"仪表 OS/显示栈需换 ASIL-D 候选"也写进本 ADR——越出 Murus 职责，不采用（仅在 [`project-vision.md`](project-vision.md) 标注归属）。
    - 把不变量合并进 ADR-006/009/010——会改写历史 ADR 的理由段落，违反文档纪律；不采用（历史 ADR 只追加更正）。
- **2026-12-27 追加实现说明（批次 6，INV-7 回填）**：vGIC 注入优先级改为从目标 vCPU 的 `GICD_IPRIORITYR`/`GICR_IPRIORITYR0` 读取（未实现位默认 `0xA0`），待注入队列按数值优先级出队并保留显式溢出计数（容量仍为编译期 `MAX_PENDING`，不引入动态分配）；每个 vCPU 使用静态池维护 LR 归属、待注入队列与 SGI pending；通用 SPI 转发按 `[[irq]]` 路由的目标 vCPU 检查使能并记账；`SGI` 注入仅通过唯一新增 hypercall `HVC #6`（同 VM 目标 vCPU 索引 + INTID 0..=15；越界/INTID>15 返回 `INVALID`，目标未 live 返回 `NOT_READY` 且不改状态），`HVC #0`–`#5` 与 IPC ring 布局未改。`qemu-4vm-irq`（路线 A：Linux 占位 + virtio-mmio，`guest2` 2 vCPU@TDM）以 `ICC_IAR1` 事件顺序、LR/EOI 状态、逐 VM 日志与 HVC #6 正负例机判，不以 QEMU TCG 墙钟为判据；虚拟 UART `console_inject_rx` 仅核验接入统一优先级来源。证据见 `docs/murus-refactor/run/06-report.md`、`make test SCENARIO=qemu-4vm-irq`（本机 QEMU 11.1.3；CI 10.2.1 以 CI 日志为准）。
- **2026-12-27 追加实现说明（批次 7，INV-9/INV-10 回填）**：INV-9 的 lower-EL FIQ/SError 由 `hv_async_handler` 归因到当前 VM，记录 `[Murus] guest async fault vm=<n> name="<name>" kind=<fiq|serror> core=<n> esr=<...> elr=<...> far=<...> intid=<...>` 并 halt 整个 VM（全部 vCPU 不再调度），发布 `vm-state state=guest-fault`，不调用 `p.exit(3)`/整机复位；同步 guest fault、EL2/嵌套异常与 test-run 语义保持不变。平台侧 `platform-qemu-virt` 按 GICv3 Group0 开启 FIQ 路由（`GICD_CTLR` bit0、`ICC_IGRPEN0_EL1`、`ICC_IAR0`/`ICC_EOIR0`），仅用于真实 lower-EL 异步故障夹具，既有 Group1 路由/中断语义未变。INV-10 的 `reset_vm` 清空分区/镜像/DTB 或 shim 入口与描述符、全部 vCPU 上下文/FP/cntvoff、vGIC 寄存器与每 vCPU pending/SGI、console RX 与焦点、IPC pending、virtio 每 VM pending/残余 drop 队列、并复位 SMMU owner 的 `SMMU_LOCKED`/`SMMU_PROBE_DONE`/审计寄存器快照，重走补丁锁五步（枚举→审计→lock→锁后写 probe `state_unchanged=1`→切 Linux）；SMMU ID 复核对不上时确定性拒绝。ADR-018 的实现：`Platform` trait 按 EVOLUTION 追加 `poll_platform_command`、`publish_vm_state`、`wait_for_idle` 默认实现（`platform-trait-1.3.0`）；配置新增静态 `restart_allowlist`（默认空，校验器拒绝未知/重复 VM 名，`ErrorCode::RestartAllowlist`=0x02C）；`qemu-4vm-full.toml` 仅允许 `service`/`guest1`；QEMU 夹具控制/状态区不映射任何 guest stage-2，命令在 EL2 定时器/空闲安全点有界轮询，经共享的 `evaluate_command`（目标存在、动作、静态允许列表、seq 单调、目标已 halted）校验后调用同一 `reset_vm`，非法/陈旧/重复命令确定性拒绝且不影响运行 VM；状态发布 `[Murus] vm-state vm=<name> state=<state> reason=<reason> seq=<n>` 与 `[Murus] external restart ...`，EL2 不内建看门狗/健康策略/自动重启。主机单测覆盖命令校验/允许列表/seq 幂等/复位状态清理；新增场景 `qemu-4vm-vm-fault-isolation` 与 `qemu-4vm-vm-restart`。
+ **证据**：[`project-vision.md`](project-vision.md)（4-VM 表，2026-12-24 更正）、[`architecture-decisions.md`](architecture-decisions.md)（ADR-004/006/008/009/010 追加说明）、[`architecture-freeze.md`](architecture-freeze.md)（已冻结「SMP 与固定绑定…安全 vCPU 不进入 TDM」）、[`phase2-preflight.md`](phase2-preflight.md)（「Phase 2 前置清单」「ASIL-D 仪表准入不变量」「Phase 1 遗留/已知偏差」）、[`aou-assumptions.md`](aou-assumptions.md)（AOU-027/028/009/017）、重构契约（2026-12-22 重构交接包，历史记录，不构成长期规范）§1 第 5 条/§2.1、ADR-018（2026-12-27 合入；外部安全岛重启命令接口）与批次 7 范围（故障遏制、复位一致性与外部重启接口）。

## ADR-018：外部安全岛单 VM 重启命令接入（平台事件通道）（2026-12）

- **状态**：已裁决并实施（2026-12-27 批次 7 合入）
- **背景**：ADR-008 已裁决“分区重启（单 VM 复位重建）属于静态分区基础设施，其他 VM 不受影响”，ADR-017 INV-6/INV-9/INV-10 要求故障遏制与复位一致性。但 Phase 1 此前单 VM 重启入口只有 guest 自发的 PSCI `SYSTEM_RESET`：一旦 VM 因故障被 EL2 `halted`（崩溃），该 VM 自身无法再发起复位，只能整机复位，进而破坏其它 VM（尤其安全 VM）的连续性。真实车载场景中，**恢复决定由安全岛做出、hypervisor 负责执行**；Murus 不实现安全岛的健康策略、看门狗或认证事项，但必须在 EL2 侧提供一个**平台/安全岛可下达单 VM 重启命令并读回 VM 状态**的接口。
- **决定**：
  1. **通道选型：平台事件通道，不是 guest hypercall**。按 `doc/platform-trait-freeze.md` 的 EVOLUTION 规则扩展 `Platform` trait（新增带默认实现的方法；不得改变既有签名/语义），由具体 `platform-*` crate 负责硬件传输（真板：安全岛 mailbox/共享内存 + SPI，或经 EL3/SCMI 通知；QEMU：平台夹具）。`hv-core` 只消费平台规范化后的静态命令结构（`PlatformCommand { action, target_vm, seq }`，Phase 1 仅 `RestartVm`），不感知 MMIO/邮箱细节，也不含安全岛策略。**分层与“锁定什么/不锁定什么”**：锁定的是一套 **EL2 与平台之间的软件契约**——①`Platform` trait 的 EVOLUTION 扩展（平台如何向 EL2 通知命令、如何读写控制区/状态区），②`hv-core` 的规范化命令结构、校验/执行/状态语义（本 ADR 决定 2–4，含静态允许列表、`seq` 幂等、INV-10 重建与状态发布）——这是 `hv-core`、QEMU 平台夹具与未来真板 `platform-*` 的共同对接面，Phase 1 必须定稿并写入 `platform-trait-freeze.md`；**不锁定的是安全岛到平台的具体物理传输与硬件通知形式**（mailbox+共享内存+SPI、SCMI、EL3 转发等由 `platform-*` 在 Phase 2 决定并补时序/认证证据），但任何传输实现都必须接入同一契约并共用 `hv-core` 产品路径。换言之：命令规则与平台事件接口属于 EL2 软件契约（接入 `hv-core`/`Platform` trait，不是 guest hypercall 面），传输实现与命令源可信性属于 `platform-*`/平台/AoU。
  2. **安全与隔离边界**：平台控制区/邮箱不得映射进任何 guest 的 stage-2，不存在 guest 可达路径（不新增 guest hypercall：`HVC #0`–`#5` 与批次 6 的 `HVC #6` 语义均不变）；仅 EL2 与平台可见。EL2 校验：目标 VM 存在于静态配置、动作受支持、目标在构建期静态“允许外部重启”列表内（默认全拒绝）、序号 `seq` 单调/幂等；非法/陈旧/重复命令确定性拒绝并记录，不得影响运行中的其它 VM。处理路径无动态分配、有界、不忙等；命令执行点不得对其它 VM 的调度/时间预算造成无界阻塞。
  3. **执行语义**：只调用经 INV-10 加固的同一重置/重建路径；重建后按该 VM 的配置重新走正常启动流程——`service` 作为 SMMU owner 时必须清 `SMMU_LOCKED`/`SMMU_PROBE_DONE`/审计快照并重走 program-then-lock 五步；若 Phase 1 暂不能保证 SMMU owner 安全重建，则配置/命令校验必须确定性拒绝重启该 VM 并记录，不得静默破坏其 SMMU 状态。重启不改变其它 VM 的 stage-2、vCPU、调度预算或设备通路。EL2 不内建自动重启、看门狗或健康策略（决定权在安全岛/平台，且受 FTTI/认证约束）。
  4. **状态闭环（出站）**：EL2 将各 VM 的关键状态（正常运行/guest 故障/停机/外部重启受理/完成/失败 + 序号）发布到平台可读状态区或通过 `Platform` 接口暴露，供安全岛读取并决策；故障证据日志仍保留。安全岛读取、决策、认证、FTTI 属平台/AoU，不在 Murus 范围。
  5. **Phase 分层**：**Phase 1（QEMU 产品形态）**实现上述平台契约、静态配置允许列表、EL2 校验/执行/状态发布，以及 `platform-qemu-virt` 的夹具接线（模拟安全岛命令源，明确为测试夹具而非架构模型），由共享的 EL2 产品逻辑处理；自动化测试优先采用确定性平台夹具/事件路径向控制区投递命令（若采用 gdb 投递，场景元数据与 `make help` 须标注“需 gdb”并由 CI 保证 aarch64 gdb 可用），但必须走共享的 EL2 产品事件处理/校验/复位/状态发布路径，不得以 test-only 开关或直接调用内部函数绕过；新增场景 `qemu-4vm-vm-restart`（复用 `qemu-4vm-full.toml`，需 guest 工件 + QEMU `iommu=smmuv3`/虚拟 PCIe，CI 归 `qemu-guest-scenarios`）验证已停机 VM 的外部重启、状态上报、非法/陈旧命令拒绝与复位一致性。**Phase 2（真板）**由 `platform-*` 实现真实安全岛传输（mailbox+SPI / SCMI / EL3 转发等）并补齐时序/FTTI/安全手册证据；安全岛本身（谁决策、如何表决、如何认证）不在 Murus 范围。
- **备选**：
  - **新增 guest hypercall 让某个 guest（如服务 VM 或安全 VM）重启其它 VM**——guest 一律不可信且服务 VM 故障时无法自救，还会扩大 guest 攻击面并违背最小 hypercall 面约束；不采用。
  - **仅允许整机冷复位**——会破坏其它安全 VM 的连续运行，与 ADR-008“其他 VM 不受影响”的分区重启支持冲突；不采用。
  - **仅依赖 guest 自发 PSCI `SYSTEM_RESET`**——已崩溃/`halted` 的 VM 无法发起，真实车载无法恢复单 VM；不采用。
  - **让 EL2 内建看门狗/健康监控并自动重启**——与安全岛职责重叠、AoU 不清，且 QEMU 无对应硬件；不采用（EL2 只执行平台/安全岛下达的已决定命令）。
  - **仅走 EL3 专属 SMC**——可作为真板平台实现细节之一，但会强制依赖 EL3 固件形态；不作为核心必经通道（核心只依赖 `Platform` EVOLUTION 契约）。
- **后果**：
  - 正面：补上“安全岛决策、hypervisor 执行”之间的缺口，崩溃 VM 可在不影响其它 VM 的前提下被外部重启；不扩大 guest hypercall 面；平台差异锁定在 `platform-*`；QEMU 产品形态可验证共享 EL2 路径。
  - 代价：需要按 EVOLUTION 规则演进 `Platform` trait 并同步冻结记录、平台边界检查与配置校验；重启正确性依赖 INV-9/INV-10 先补齐（尤其 `reset_vm` 对 SMMU owner 与各 pending 状态的一致性）；真板传输/时序/安全岛侧证据留 Phase 2。
- **2026-12-27 实现说明（批次 7）**：`Platform` trait 追加带默认实现的 `poll_platform_command`（默认 `None`）、`publish_vm_state`（默认空）、`wait_for_idle`（默认单次 `wfi`），冻结版本升为 `platform-trait-1.3.0`；`Config` 新增静态 `restart_allowlist`（默认空，校验器以 `ErrorCode::RestartAllowlist`=0x02C 拒绝未知名/重复项，“允许集合”为空时一切外部重启请求被拒绝）。纯逻辑 `hv-core/src/lifecycle.rs` 负责 `evaluate_command`（未知动作、目标不存在、不在允许列表、seq 非单调/重复/为 0、目标未 halted 均确定性拒绝）与状态/原因稳定编码；`boot.rs` 的定时器与空闲安全点轮询平台命令，受理后走与 PSCI `SYSTEM_RESET` 相同的 INV-10 `reset_vm` 路径，并发布 `[Murus] vm-state vm=<name> state=<state> reason=<reason> seq=<n>`（主机可机判）及 `[Murus] external restart accepted|rejected|completed vm=<name> idx=<n> action=<n> seq=<n>`（拒绝时附 `reason=<...>`；目标不存在时 `vm=?`）。`platform-qemu-virt` 提供非 guest 映射的夹具控制区/状态区（`fixture.rs`，gdb/测试可读写；明确为 QEMU 仿真夹具而非架构模型），测试经该夹具投递命令，仍走共享 EL2 校验/复位/状态发布路径；`qemu-4vm-full.toml` 启用最小允许列表（`service`、`guest1`），`primacy` 不在列表内作为负例，生产配置默认空。`qemu-4vm-vm-restart` 覆盖合法重启、未允许目标/未知动作/重复与陈旧 seq 拒绝、SMMU owner 复位后五步重现与 `state_unchanged=1`、其它 VM 不重启且功能保持；`qemu-4vm-vm-fault-isolation` 覆盖 INV-9 真实 lower-EL FIQ 故障遏制。EL2 仍不含看门狗/健康策略/自动重启。
- **证据**：ADR-008（分区重启支持）、ADR-017 INV-6/INV-9/INV-10、`doc/platform-trait-freeze.md`（EVOLUTION 记录，`platform-trait-1.3.0`）、`doc/phase2-preflight.md`（批次 7 收口与 Phase 2 证据门）、`crates/hv-core/src/lifecycle.rs`、`crates/platform-qemu-virt/src/fixture.rs`、`crates/platform-qemu-virt/config/qemu-4vm-full.toml`、`tools/test-vm-restart.py`、`tools/test-vm-fault-isolation.py`、`qemu-4vm-vm-fault-isolation`/`qemu-4vm-vm-restart` 场景证据与 `AOU`/`EVID` 条目。
