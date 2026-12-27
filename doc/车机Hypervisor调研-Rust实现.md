<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# 车机 Hypervisor 调研：必要性、Rust 的边界与设计取舍

> **定位**：为"用 Rust 从零构建车机（智能座舱 / 舱驾一体）Type-1 Hypervisor"提供一份启发式调研，重点不是罗列项目，而是把几个容易含混的判断拆开、给出反例与条件。
>
> **证据分级**：**A** 同行评审论文 / 标准规范；**B** 官方文档与官方仓库源码（本文所引代码均来自 2026-11 快照）；**C** 厂商公开材料（自测数据，未经独立复现）；**D** 本文的架构推理——凡标 D 者均为待实证的判断，不应直接写进设计规格；未标注者默认为 A/B。

---

## 0. 结论摘要

1. **"物理多 OS + 共享内存"不是伪方案**：共享外设可静态切分、无共享加速器、资源可加和时，AMP 的 TCB 更小、时序更可预测，Hypervisor 反而是负收益。
2. **Hypervisor 的不可替代性来自四件事**：可运行时重配的仲裁（stage-2 / 能力 / IRQ 路由）、可复用的设备抽象（VirtIO）、单一可认证的仲裁者、可恢复的故障域（重启/迁移/回滚单个 VM）。
3. **共享内存只解决数据通路**，不解决调度干扰、带宽与 cache 争抢、外设归属、故障传播、生命周期。Zshm 的通知路径仍由 Hypervisor 转发 [citation:18]——共享内存跑到最后，往往还是要请回一个小 Hypervisor。
4. **Rust 的收益不在"内存安全"**，而在三处编译器可强制的纪律：共享状态必须过锁/原子、跨核对象用 `Arc`、锁序用 trait。代价是 teardown、跨核协议、MMIO/页表仍是人工正确性——287 个 `unsafe` 块正说明收益集中在管理面。
5. **"资源固定、不需要超配与迁移"**：安全分区上成立（ZVM 默认 1:1 绑核 [citation:12]），座舱 QM 域不成立——ZVM 已把"客户 OS 数 > 物理核数"做成产品特性 [citation:10]。
6. **迁移的价值在容错与维护，不在负载均衡**；同 SoC 内只能救核级故障。

---

## 1. 车机 Hypervisor 的必要性辨析

### 1.1 把问题问对

"不用 Hypervisor，多个 OS 物理分区运行 + 共享内存通信，是否可行？"这个问题里藏着一个错误前提：**隔离是由 Hypervisor 提供的**。实际上，隔离的第一提供者是硬件——每个核的 MMU/MPU、SMMU/IOMMU、地址防火墙（如 TZASC）、GIC 的中断路由与亲和性配置。Hypervisor 只是这些硬件的**可编程仲裁层**。

因此真正的问题是：**这些硬件仲裁接口，是否需要在一个特权层里被重新编程？** 如果答案是"上电时配一次、之后永不改变"，那么静态分区 + AMP 完全可以，且 TCB 更小；如果答案是"运行时要改"，那么你迟早会写出一个 Hypervisor——只是可能写得很糟。

### 1.2 物理分区方案成立的五个前提

| # | 前提 | 若不成立会发生什么 |
|---|---|---|
| 1 | 所有共享外设可静态切分（每个 OS 拥有独立的控制器实例或独立通道） | 两个 OS 争同一个 MAC/显示控制器，静态方案无解 |
| 2 | 不存在必须共享的加速器（GPU / NPU / ISP / DSP） | 座舱渲染与 ADAS 推理无法同时进行，或必须二选一 |
| 3 | 各 OS 的最坏情况资源可加和，且 ≤ 硬件资源 | 需要超配，超配需要调度器，调度器就是 Hypervisor |
| 4 | 不需要 OS 级故障恢复（或可接受整机/分区复位） | 仪表崩了要复位整机，ASIL 目标无法达成 |
| 5 | 可接受每个 OS 各自维护同一设备的驱动并通过认证 | N 个 OS × M 个设备 = N×M 份驱动证据 |

五条全成立时，**AMP 是正确的工程选择**，此时引入 Hypervisor 只会增加一层 TCB 与一次 EL2 切换。Jailhouse 正是这一路线的极致，其设计目标明确写着"favor simplicity over features, establish a minimal code base, and minimise hypervisor activity"[citation:5]。

### 1.3 五个维度上的不可替代性

**空间隔离**：物理分区的隔离依赖一个不可撤销的启动配置；Hypervisor 提供的是**可撤销、可按页、可按 VM 重配**的映射。Rust-Shyper 通过配置 stage-2 页表，在保持隔离的同时实现虚拟机间共享内存 [citation:4]；Gunyah 把内存抽象为对象、跟踪所有权划分，并把内存分区列为基本安全特性 [citation:6]。差别不在"隔离强度"，而在"隔离的可编程性"——共享内存的授予与回收、设备热插拔、VM 重启都要求隔离关系能在运行时改变。

**时间隔离**：必须说句公道话——**静态绑核的时间隔离强于任何调度器**。ZVM 默认给每个客户 OS 独占一颗物理核 [citation:12]，Jailhouse 干脆不在 Hypervisor 内做 vCPU 时间复用 [citation:5]。Hypervisor 提供的不是"更强的时间隔离"，而是"在必须共享时，把干扰变成可计量、可预算的干扰"。

**故障域控制**：物理分区把崩溃限制在自己的核上，但恢复手段只剩看门狗与复位；Hypervisor 可以捕获 stage-2 abort / SError，单独重启 VM、下线故障核、甚至迁移。Rust-Shyper 把迁移与热更新定位为"运行时容忍硬件故障、动态修复 Hypervisor bug" [citation:2]，ZVM 用 RTOS 快照回滚做到微秒级恢复 [citation:11]。但**这是双刃剑**：Hypervisor 自身故障会让所有 VM 一起死，这是 AMP 不会有的共因失效。正因如此，"Hypervisor 必须小且可验证"不是美学偏好，而是故障域论证的前提。

**资源仲裁**：这是最硬的一条。共享内存能传数据，但不能决定"谁先用 GPU""OTA 时谁让出总线"。Gunyah 的做法值得抄：能力（capability）作为访问控制令牌，资源管理器（RM）作为独立特权 VM 承担策略，Hypervisor 只保留机制，从而 "ensure that the hypervisor layer itself remains small and secure and to maintain a separation of policy and mechanism"[citation:6]。

**标准化设备虚拟化与认证合规**：VirtIO 1.2 是 OASIS 委员会规范 [citation:17]，价值不在性能，而在**把"设备"变成可复用的软件契约**：一个后端 + N 个标准前端，前端在 Linux/Android/QNX/Zephyr 上都已存在。这与认证直接相关：ISO 26262 的 freedom from interference 要求对共存软件做干扰分析；物理分区下干扰通道散落在 N 个 OS 的共享内存协议与各自驱动里，Hypervisor 方案则把分析对象收敛为"分区机制"这一个安全元素，可一次认证、多次复用。评估也给出同向结论：safety、OTA、security、硬件效率等 must-have 指标上 hypervisor-based 整体优于 middleware-based [citation:1]；商用侧 QNX Hypervisor 宣称应用开销 <2%，EB Corbos 已获 ASIL-B [citation:1]。

但必须给反例：**认证一个 Hypervisor 极其昂贵**，且它会是系统中 ASIL 最高的组件。若只有两个分区、外设完全可分，"硬件防火墙 + 两个独立 OS"的路径可能更短。开源方案也不占优：[citation:1] 指出 Xen、KVM 在 safety、低延迟与合规上落后，扣 15 分，"以当前状态不可用"。

### 1.4 共享内存解决了什么、没解决什么

共享内存（含 ivshmem、Zshm、Gunyah 的 share-memory 能力）解决的是**数据搬运的拷贝成本与延迟**。它没有解决：

- **CPU 调度干扰**：共享内存不产生调度器。共享一个核时，谁先跑仍由某个调度器决定；各占一核时，它只是"跨核队列"。
- **带宽与 cache 争抢**：绑核不等于绑带宽。共享区本身还会成为 cache line 乒乓与 false sharing 的热点，把"通信优化"变成"干扰源"。这类隔离需要 MPAM/CAT 一类硬件 QoS，**Hypervisor 默认也不提供**——这是行业话术里最常见的过度承诺（D，需实证）。
- **外设访问冲突**：共享内存不能虚拟化 GPU，也不能把一颗摄像头分给两个 OS。
- **故障传播阻断**：环被写坏不触发异常、只产生脏数据；加校验、序列锁、超时又会吃掉低延迟优势。
- **生命周期**：谁先启动、谁重启对方、升级时谁停谁，协议管不了。

Zshm 的设计恰好证明了这一点：它放弃 IVSHMEM 的 PCI 路径以规避 MSI 抖动与代码冗余，采用无锁的"消息组 + 槽位标记环"，但**通知仍由 ZVM 转发**，Hypervisor 不搬运数据 [citation:18]。也就是说，最快的共享内存方案并不是"去掉 Hypervisor"，而是"把 Hypervisor 缩小到只做通知"。

### 1.5 决策规则

把 1.2 的五条做成检查表：**全成立 → AMP + 共享内存，并记录"隔离不可运行时变更"；任一不成立 → Hypervisor 开始产生净收益**。车机上第 2 条（共享 GPU/NPU）与第 4 条（故障恢复）几乎总被打破，这就是"舱驾一体"必然走向虚拟化的原因——不是因为虚拟化更先进，而是**共享加速器与混合关键性同时存在**。

---

## 2. Rust 在车机 Hypervisor 中的优势与边界

### 2.1 编译期数据竞争消除：从"约定"到"类型"

Hypervisor 里三类状态天然被多核并发访问：vCPU 上下文、页表、中断路由表。C 里它们的正确性靠注释与 review；Rust 里必须塞进 `Mutex`/`RwLock`/原子类型，否则连编译都过不了——`&mut` 的独占性与 `Send/Sync` 的自动推导，把"能否跨核共享"变成了类型属性。

Rust-Shyper 是典型样本：VM 接口表是 `[Mutex<VmInterface>; 8]` 静态数组，跨核操作把 `Arc<Vm>` 塞进 IPI 消息（`IpiVmmPercoreMsg { vm: Arc<Vm>, ... }`），接收核因此不可能观察到已释放的 VM [citation:3]。这不是笼统的"内存安全"，而是**把跨核所有权转移写进了函数签名**。

但边界要说清：Rust 消除的是 data race（未定义行为），不是 **logical race**。"先查 `VmState` 再用 VM"之间的 TOCTOU、非法状态迁移，编译器一概不管。要真正获益，需用 typestate 把 `Vm<Creating> → Vm<Running> → Vm<Stopped>` 编码进类型——Rust-Shyper 目前仍是运行期枚举判断，这是可改进点。

### 2.2 资源生命周期建模：`Arc` 能保证的与 teardown 保证不了的

所有权确实能消掉两类经典 bug：use-after-free 与 double-free（`PageFrame` 的 `Drop` 只释放一次 [citation:3]）。`DeviceRef<'a, T>` 更典型：用 `PhantomData<&'a T>` 把 MMIO 指针的生命周期写进类型，且不实现 `Drop`；但构造函数 `new` 仍是 `unsafe`，有效性由调用者承诺 [citation:3]。

但**"资源生命周期可被类型系统编码"只在单对象粒度成立**。看 `vmm_remove_vm` 的销毁路径：vCPU → 接口复位 → 内存清零归还 → 直通中断解绑 → 异步任务清理 → virtio NIC 移除 → 移出 VM 表 → 配置移除 → unilib 清理 [citation:3]。这是**手写的、顺序敏感的、跨核的** teardown 协议：每个核要收到 `VmmRemoveCpu` 才拆自己的 vCPU。Rust 保证每一步内存安全，但**不保证清单完整、顺序正确、跨核同步**；漏一步是泄漏或悬空中断，顺序错一步就是"先释放内存再解绑设备"。

这正是 Rust 在资源管理上的真实边界：**它给线性的对象所有权，不给事务性的多资源生命周期**。补法只能靠设计：把每个 VM 的资源收进 `VmResources` 束、用它的 `Drop` 固定顺序；或用引用计数 + 状态机把"最后一个核离开"作为释放前提。这是自研项目最值得投入的方向（D）。

### 2.3 锁序与死锁：KMutex 的可迁移经验

KVM 的 Rust 化工作（KrustVM）给出了目前最可操作的两个机制 [citation:7][citation:8]：

1. `pub fn lock(&mut self) -> Guard<'_, Self>`：guard 借走 mutex 的 `&mut`，在 guard 存活期间无法再次 `lock()`，**自死锁在类型层面不可表达**。作者的原话是："`&mut` will force Rust compiler to check if the Guard has not been dropped, no one can access KMutex"。
2. 手工设计锁序图，用 `CanGet*` trait 为每类锁编码"允许在谁之后获取"，图无环，因此"all locks will be forced in order"。

启发很直接：**锁序写成 trait 约束，而不是注释**。但边界同样要标：跨核 IPI 的等待环不在锁序图里；新增锁若忘了加 trait bound，检查会静默失效；VM teardown 恰恰最难——它要同时满足"释放顺序""跨核同步""不阻塞实时核"。KMutex 只解决最基础的一层。

### 2.4 代价：no_std、分配器、FFI 与 unsafe 的真实占比

- **工具链与分配器**：Rust-Shyper 锁定 `nightly-2023-11-09`，用 `alloc` + `spin` + `buddy_system_allocator`，堆仅 4 MB，耗尽时走一条把镜像尾部并入堆的 "rescue" 路径 [citation:3]。对要维护 10–15 年的车机项目，"锁 nightly + 依赖特定 allocator 行为"本身就是供应链风险；热路径本应零分配，而 `Vec`/`Box` 让误分配极易发生，Rust 不提供"分配预算"的静态检查。
- **FFI**：与 C 的 BSP/TF-A/OP-TEE 复用不可避免。运行时开销接近零，但**安全声明的边界会停在 FFI 上**：跨过去的每个指针都是信任边界，`bindgen` 产物天然 unsafe。
- **unsafe 的真实占比**：本仓库 `src/` 下有 **287 个 `unsafe {}` 块，另有 35 个 `unsafe fn` 与 17 个 `unsafe impl`**（本文统计），集中在页表、寄存器读写、GIC、MMIO 与启动代码——恰恰是隔离机制的核心。正确表述不是"Rust 写的 Hypervisor 没有内存安全 bug"，而是"**管理面（VM 生命周期、调度、设备模型、IPC）是安全的，架构面仍需人工审计**"。用 `DeviceRef`、`EmuDev` trait、`Arc<dyn EmuDev>` 把 unsafe 关进小盒子 [citation:3]，这个手法比语言本身更值得借鉴。
- **原型迭代**：借用检查器与"VM ↔ 设备 ↔ vCPU"的环形引用天然冲突，解法（`Arc/Weak`、索引 arena、`unsafe` 逃逸）各有代价。Rust-Shyper 的异步任务模型（`Future` + `Pin<Box<dyn Future>>` + 自定义 `Wake`）能在 no_std 下落地，说明抽象可用；**但它也会掩盖问题**：该仓库的 `impl Wake for AsyncTask` 至今是 `todo!()`，executor 靠显式调用推进 [citation:3]——类型系统不会告诉你"唤醒路径没实现"。

### 2.5 证据与认证：Rust 不是银弹，但工具链已经可用

选型动机来自一个可核验的对比：作者团队用 MISRA 2004 / ISO-17961 / CERT 扫描其 C 基线 SyberX，报出指针解引用未判空 133 项、参数类型不兼容 57 项、格式字符串无效 60 项；而 Rust-Shyper 的 clippy 只有 3 项次要问题 [citation:4]。性能也没崩：OS 基本性能达原生 95%、处理器与内存 93%、I/O 90% [citation:4]。这是**单项目、单平台**对照，不能当普适结论，但足以说明"安全与性能的取舍没有想象中尖锐"。

认证侧的关键进展是 Ferrocene：TÜV SÜD 认证的 Rust 工具链，覆盖 ISO 26262 ASIL D，core 库认证子集为 ASIL B [citation:16]。它解决"编译器要不要做 tool qualification"，没解决 `unsafe` 验证、并发协议正确性、以及"Rust 无正式规范"带来的标准符合性论证。**Rust 让认证变可行，但没有让认证变简单。**

---

## 3. 车机 Hypervisor 的设计取舍：逐条回应"资源固定"的直觉

> 用户判断："车机不需要虚拟出多余物理 CPU 的虚拟 CPU，VMs 的资源相对固定，应该没有需要物理资源在 VMs 间迁移。"

### 3.1 判断拆解

这句话其实是三个独立命题：(a) vCPU 数不需要超过物理核数；(b) 资源分配在设计阶段固定；(c) 不需要 VM 迁移。三者的成立条件不同，必须分开回答。

### 3.2 合理之处：安全分区确实应该"固定"

对仪表、ADAS 这类 ASIL 分区，静态绑核是正确做法：它消除了调度干扰，让 WCET 分析可行，也简化了认证。ZVM 默认 1:1 静态绑核、每个客户 OS 独占一颗物理核 [citation:12]，Jailhouse 干脆不做 vCPU 时间复用 [citation:5]，都是同一逻辑。**在安全域上，用户的判断应当被采纳为默认策略**；任何"动态调度"都必须先证明它不破坏时间可预测性。

### 3.3 需补充之处："固定"是策略，不是机制

- **SMP guest 天然需要调度**：给 Android 4 个 vCPU 但要跑 8 个，或给 8 核 guest 只分 2 个物理核，都需要调度器。
- **异构核**：big.LITTLE 下"vCPU 绑到哪类核"本身就是调度决策。
- **空闲让出**：即使 1:1 绑核，vCPU 空转也白烧一颗核，需要 WFI/yield 路径。
- **"客户 OS 数 > 物理核数"已产品化**：ZVM-RK3588 v2.0 明确列出"vCPU 超映射：支持客户 OS 数量超过物理 CPU 核数"[citation:10]。

结论：**机制必须支持超配与调度，策略上可以对安全域关闭它**。把"我不需要"直接实现成"我没有"，后续加 QM 域时无处落脚。

### 3.4 反例一：舱驾一体的相位差是超配的真实动机

座舱与智驾在同一 SoC 上，负载在时间上**互补**而非叠加：泊车/充电时智驾算力闲置、座舱娱乐满载，高速巡航时反过来。按"最坏情况加和"静态分配，SoC 必须按两个峰值之和选型；允许模式切换时重配，则可按"两个峰值的较大者"选型——这是 BOM 与功耗的直接成本。

这条推理是 **D 级**：公开文献无定量收益；且它成立的前提是"模式切换有明确、可认证的边界"（例如仅在车速为 0 且 ADAS 处于 standby 时允许重配）。做不到这个边界，超配就会把 QM 域的抖动带进 ASIL 域。**建议做成"准入控制 + 模式机"，而不是通用负载均衡。**

### 3.5 反例二：迁移的价值在容错，但同 SoC 内价值有限

Rust-Shyper 把 VM 迁移定位为"运行时容忍硬件故障" [citation:2]，确实回应了"车规需要容错"的直觉。但要追问三次：

1. **迁到哪？** 同 SoC 内从坏核迁到好核只能处理 core-local fault；内存控制器、互联、SoC 级故障必须靠第二颗 SoC——那是板级冗余，不是 Hypervisor 特性。
2. **状态集完整吗？** 迁移要枚举寄存器、GIC 状态、virtio 队列、定时器、DMA 上下文。Rust 能帮你把状态收进一个结构体，但"是否完整"仍需人工审计；漏一项就是迁移后的静默错误。
3. **有没有更便宜的手段？** 多数车机功能冷重启 VM 即可；只有仪表/ADAS 这类"连续状态不可丢"的分区才需要 live migration。

Rust-Shyper 自身也暴露了代价：VM 迁移与热更新在 QEMU 与 ROC-RK3588S-PC 上**不被支持**，仅在 TX2/Pi4 可用 [citation:3]；迁移依赖脏页跟踪、页表权限改写与 MVM 侧用户态网络服务 [citation:4]。**迁移是平台特性，不是语言特性。**

### 3.6 其他关键取舍

**中断延迟 vs 吞吐**：直通延迟最低，但设备被单个 guest 独占、难迁移，且必须配 SMMU 否则 DMA 可越界；vGIC 注入在 GICv3/v4 下成本可控；virtio/mediated 最灵活但路径最长。量级参考：ZVM 内置 VirtIO 后端吞吐损耗 <5%、端到端中断 <8–10 µs [citation:10][citation:12]；Rust-Shyper 对 RTVM 用 GIC 直通、对 GVM 用异步任务队列 + IPI 转发 [citation:4]。**原则是"按分区定策略"**：实时分区直通 + SMMU + 独占核，通用分区 virtio，共享设备 mediated 并给延迟预算。

**静态 vs 动态调度**：Jailhouse 用"无调度器"换极简与近零开销 [citation:5]；ZVM 用"RTOS 原生 + 独占核"补上外设虚拟化与工具链 [citation:11]；KVM 的 TCB 是**整个 Linux 内核** [citation:7]，ASIL 语境下不可接受。车机的合理区间在 Jailhouse 与 ZVM 之间：**机制上支持调度，策略上默认不调度**；[citation:15] 也提醒 Hypervisor 层调度的可调度性本身并非确定。

**TCB vs 功能**：Gunyah 的"策略/机制分离"可复用——Hypervisor 只做机制，资源管理器作为独立 VM 承担策略 [citation:6]，代价是 RM 成为新单点。建议 TCB 定在 1 万行量级——低于 ZVM 核心的 <4 万行 [citation:11] 与 Rust-Shyper `src/` 的约 3.1 万行 [citation:3]，管理面全部移出 TCB。

---

## 4. 行业现状与代表性项目

### 4.1 结构化对比

| 项目 | 语言 | 定位 | 车机相关性 | 值得借鉴的设计点 | 可改进 / 质疑之处 |
|---|---|---|---|---|---|
| **Rust-Shyper** | Rust | 嵌入式 Type-1，支持 VM 迁移与 Hypervisor 热更新 | 高（直接参考） | 小 TCB；`Arc` 跨核传递；`DeviceRef` 生命周期；async 任务模型处理 mediated I/O；迁移 + 热更新 | 无 ISO 26262 适配证据；迁移仅 TX2/Pi4 可用，RK3588/QEMU 不支持 [citation:3]；MVM 依赖 Linux 内核模块，Linux 进入管理路径；async executor 靠显式调用推进，`Wake::wake` 仍为 `todo!()` |
| **Gunyah** | C | Qualcomm Type-1，EL2 独立于 OS | 极高（Qualcomm 平台自研） | 能力（capability）访问控制；RM 独立 VM，策略/机制分离；RT round-robin + proxy scheduling；message queue / doorbell / virtio MMIO | 公开文档有限；汽车平台上的具体 VM 划分（SA8295 等）属未公开的 BSP/项目配置，本文不臆测；C 实现的 safety 论证成本高 |
| **ZVM** | C（Zephyr RTOS） | RTOS 原生嵌入式实时虚拟化 | 高（国产车机/工控） | 无 Dom0、全栈 EL2；核心 <4 万行、总体 <10 万行；1:1 绑核 + vCPU 超映射；Zshm 无锁共享内存；VisualZVM 工具链；自动测试 | C 语言安全边界；生态与 OS 支持面较窄；认证状态公开信息不足；性能数字均为厂商自测（C 级） |
| **Jailhouse** | C | 静态分区，Linux root cell 引导 | 中（部分车机/工业） | 极简、无调度、直接分配、近零开销；"simple over features" | 灵活性差；启动依赖 Linux；静态空间隔离在实践中存在配置副作用，需系统化验证 [citation:13] |
| **Xen / KVM 车规尝试** | C | 通用 Hypervisor | 低–中 | VirtIO 生态、设备模型、工具链成熟 | TCB 过大（KVM = 整个 Linux 内核 [citation:7]）；评估中 safety/低延迟/合规落后，扣 15 分，当前状态不可用 [citation:1] |
| **QNX Hypervisor**（补充） | C | 商用实时 Hypervisor | 极高（量产座舱） | ASIL 认证产品化路径；应用开销 <2% [citation:1] | 闭源、授权成本高；不可作为 Rust 项目的直接实现参考 |
| **OpenVMM / OpenHCL**（补充） | Rust | 模块化 VMM，面向云与机密计算 | 低（方法参考） | 证明 Rust 可构建生产级 VMM；模块化设备模型、VM 生命周期抽象 | 面向服务器/paravisor，非实时；功能面巨大，TCB 与车机需求不匹配 |

### 4.2 文字分析

**Gunyah 的位置**：公开材料能确认——Qualcomm 的 Type-1 Hypervisor，运行在 EL2、不依赖低特权 OS，源码公开；支持自主 RT round-robin 与 owner-VM 通过 hypercall"捐赠"时间片的 proxy scheduling，提供 message queue、doorbell、virtio MMIO、共享内存四种 VM 间通信 [citation:6]。实现不可直接复用（C、许可非标准），但**三个结构值得抄**：capability 作为唯一资源句柄（无路径查找，安全分析更简单）、RM 与 Hypervisor 分离、proxy scheduling 把"是否让出 CPU"交给 guest。

关于 SA8295 这类座舱平台的具体 VM 划分（几个 VM、谁跑 QNX/Android、GPU 如何切分），**公开技术资料有限**，这些信息通常存在于 Qualcomm 的 BSP 文档与 OEM/Tier1 项目配置中，建议通过 Qualcomm 官方文档或行业报告进一步确认；本文不给出具体核数、内存划分或 VM 数量。

**OpenVMM 的位置**：Rust 写的模块化 VMM，重心是 OpenHCL paravisor [citation:14]。它证明 Rust 能承载生产级 VMM 的复杂度，也证明"paravisor"这种夹层是可行的产品形态；但它面向云与机密计算，调度、延迟、TCB 目标与车机不同，只能作为 Rust 工程实践参考。

**横向观察**：Rust-Shyper 证据最完整但平台最弱，ZVM 工程完整度最高但语言最传统，Gunyah 架构最干净但最不透明，Jailhouse 最简单但最不灵活。**没有一个是"车机 Rust Hypervisor"的现成答案**。

---

## 5. 论文参考与关键节选

> 说明：Rust-Shyper 与 SoCC'24 两篇论文的正文在付费墙后，以下节选分别来自**作者公开的项目 README / 报告材料 / 作者团队制作的技术幻灯片**，已在每条注明来源与位置；未获取正文的部分不做转述式"引用"。

### 5.1 Rust-Shyper（必选）

- **标题**：Rust-Shyper: A reliable embedded hypervisor supporting VM migration and hypervisor live-update
- **作者**：Ce Mo, Lei Wang, Siran Li, Keyang Hu, Bo Jiang（北京航空航天大学 SCSE；华为资助）
- **venue / 年份**：Journal of Systems Architecture, Vol. 142, 2023（DOI: 10.1016/j.sysarc.2023.102948）
- **链接**：[doi.org/10.1016/j.sysarc.2023.102948](https://doi.org/10.1016/j.sysarc.2023.102948) ；ACM DL 记录 [citation:9]：[dl.acm.org/doi/10.1016/j.sysarc.2023.102948](https://dl.acm.org/doi/10.1016/j.sysarc.2023.102948)
- **相关性**：目前少数同时具备"Rust 实现 + Type-1 嵌入式定位 + VM 迁移 + Hypervisor 热更新"的公开工作，是本文第二、三部分最重要的对照物。

> "Rust-Shyper is an embedded type-1 hypervisor built with Rust, which has both high performance and high reliability. Designed for embedded platform, Rust-Shyper provides a small TCB and ensures isolation between different VMs. ... We have proposed low overhead VM migration and hypervisor live-update mechanisms to enable Rust-Shyper to tolerate hardware faults at runtime and dynamically fix hypervisor bugs."
>
> —— 项目 README，Introduction 节

> "面向服务的虚拟化方案 KVM、Xen：……使用传统 C 语言编程实现，难以保障内存安全。"
>
> "嵌入式虚拟化方案 Xvisor、ACRN、Jailhouse：……使用传统 C 语言编程实现，难以保障内存安全。"
>
> —— 王雷《基于 Rust 的嵌入式虚拟机监视器及热更新技术》报告，第 5 页"主流虚拟化方案介绍"

> "Rust-clippy 扫描结果：3 项（均为次要）"；对照 "SyberX MISRA_2004 扫描：S_30_06 指针解引用未判空 133 项、S_26_04 参数类型不兼容 57 项、CERT-5.44 无效格式字符串 60 项"
>
> —— 同上报告，第 23 页"代码可靠性验证"（表格数据摘录，非逐字连续引用）

### 5.2 Evaluating Hardware Abstraction Layer Concepts for Software Defined Vehicles（必选）

- **标题**：Evaluating Hardware Abstraction Layer Concepts for Software Defined Vehicles: Insights into Applicability and Effectiveness
- **作者**：Akshay Narla, Johannes Stümpfle, Souvik Saha, Nasser Jazdi, Michael Weyrich
- **venue / 年份**：2025 IEEE International Automated Vehicle Validation Conference (IAVVC)；arXiv:2607.00039（2026-06-29 提交）
- **链接**：[arXiv:2607.00039](https://arxiv.org/abs/2607.00039)
- **相关性**：给出了"hypervisor-based vs middleware-based"的系统性评估框架与结论，是第一部分"必要性"论证的核心外部证据。

> "Findings reveal that while middleware-based HALs offer portability and modularity, hypervisor-based approaches better support safety, OTA readiness, and hardware efficiency."
>
> —— Abstract

> "Hypervisor-based methods generally outperformed middleware-based approaches in must-have criteria such as safety, OTA features, security, and hardware efficiency. However, open-source hypervisors like Xen and KVM lag in safety, low latency, and compliance, causing a 15-point reduction, making them incompatible in their current state."
>
> —— Section V（Discussion）

### 5.3 Securing a Multiprocessor KVM Hypervisor with Rust（必选，KVM Rust 化 / KMutex）

- **标题**：Securing a Multiprocessor KVM Hypervisor with Rust
- **作者**：Yu-Hsun Chiang, Wei-Lin Chang, Shih-Wei Li, Jan-Ting Tu（台湾大学）
- **venue / 年份**：ACM Symposium on Cloud Computing (SoCC) 2024（DOI: 10.1145/3698038.3698562）
- **链接**：[doi.org/10.1145/3698038.3698562](https://doi.org/10.1145/3698038.3698562)
- **相关性**：提出 KMutex 与 Safe Pointer，把锁序与裸指针访问纳入 Rust 类型系统，并以此重写 KVM 核心（KrustVM/Rcore），是第二部分"锁序与死锁"的直接依据。

> "designed KMutex to avoid self-deadlocks and ensure lock ordering"
>
> "`&mut` will force Rust compiler to check if the Guard has not been dropped, no one can access KMutex"
>
> "the graph has no loop, so all locks will be forced in order"
>
> —— 作者团队技术幻灯片（SoCC '24 论文配套，Challenge 1 / KMutex 节）

> "Challenge 3: big TCB of KVM — since KVM uses Linux kernel functionality like scheduling vCPUs, the TCB is the whole kernel."
>
> —— 同上，Challenge 3 节

### 5.4 Look Mum, no VM Exits! (Almost)（补充，静态分区基准）

- **标题**：Look Mum, no VM Exits! (Almost)
- **作者**：Ralf Ramsauer, Jan Kiszka, Daniel Lohmann, Wolfgang Mauerer
- **venue / 年份**：OSPERT 2017（arXiv:1705.06932）
- **链接**：[arXiv:1705.06932](https://arxiv.org/abs/1705.06932)
- **相关性**：Jailhouse 的设计论文，是"静态分区 + 直接分配"路线的原始论证，用于对照第一、三部分的取舍。

> "Our design goals favour simplicity over features, establish a minimal code base, and minimise hypervisor activity."
>
> "The hypervisor establishes isolated domains that directly access physical resources without the need for emulation or paravirtualisation."
>
> —— Abstract

### 5.5 Deterministic and Reliable Software-Defined Vehicles（可选）

- **标题**：Deterministic and Reliable Software-Defined Vehicles: key building blocks, challenges, and vision
- **作者**：Pedro Veloso Teixeira, Duarte Raposo, Rui Lopes, Susana Sargento
- **venue / 年份**：Computer Communications（期刊版）；arXiv:2407.17287（2024）
- **链接**：[arXiv:2407.17287](https://arxiv.org/abs/2407.17287)
- **相关性**：提出"hypervisor configurator"作为 SDV 愿景架构的组件之一，并指出 Hypervisor 层调度本身的不确定性，可用于第三部分"静态 vs 动态"的讨论。

> "a vision architecture towards improved services development and orchestration is presented, focusing on: ... c) a hypervisor configurator; ..."
>
> —— 摘要 / 愿景架构节

> "Virtualization with real-time performance: since schedulability at hypervisor level is not deterministic [19]."（[19] 为原文引注编号，非本文编号）
>
> —— 挑战一节

---

## 6. 对 Rust 车机 Hypervisor 设计者的启发清单

1. **先画资源矩阵，再谈隔离**：把 core / memory / cache / 带宽 / 中断 / 每类外设列成矩阵，逐项标注"由谁仲裁、能否运行时改变、失败模式"，由它决定静态分区与 Hypervisor 的边界，也就是 TCB 边界。
2. **默认 1:1 绑核，把超配做成显式策略插件**：安全域永久关闭超配；QM 域允许"客户 OS 数 > 物理核数"，但必须过准入控制（模式机 + 预算），并给每次重配留出可认证的切换边界。
3. **用 typestate 建模 VM 生命周期，用 RAII 资源束封装 teardown**：把 `Vm<Creating>/<Running>/<Stopped>` 写进类型；把内存、IRQ、设备、异步任务收进一个按固定顺序 `Drop` 的资源束，跨核拆除用"最后一个核离开才释放"的引用计数协议。
4. **锁序用 trait 编码，跨核等待单独证明**：照搬 KMutex 的 `lock(&mut self) -> Guard<'_, T>` 与 `CanGet*` 锁序图；把 IPI 等待环排除在普通锁序之外，单独用状态机/超时证明无死锁。
5. **unsafe 收敛到三类，并前置认证路线**：页表遍历、MMIO/系统寄存器、上下文切换；每类写清安全前提，其余代码禁止 unsafe。用 Miri 覆盖纯逻辑、Kani 覆盖关键不变量；选 Ferrocene 或等效合格工具链，锁定 core 子集与 unsafe 白名单，TCB 目标 1 万行量级。
6. **设备虚拟化按分区分层，并给每层定延迟预算**：实时分区直通 + SMMU + 独占核；通用分区 virtio（后端在 Hypervisor 内，不放 Dom0）；共享设备 mediated + 优先级。直通必须默认开 SMMU，否则隔离论证不成立。
7. **把共享内存当"一条受仲裁的 IPC 通道"而不是架构**：无锁 ring + Hypervisor 只转发通知 + 每通道配额与背压；为共享区加校验/序列号，明确"脏数据不触发异常"这一失效模式。
8. **迁移只做窄用例，先做 cold restart**：明确状态集清单与完整性审计方法；优先覆盖"双 SoC 失效切换 / OTA 前迁出 / RAS 下线核"；同 SoC 负载均衡不是合理目标。

---

## 参考文献

1. Narla, A., Stümpfle, J., Saha, S., Jazdi, N., Weyrich, M. *Evaluating Hardware Abstraction Layer Concepts for Software Defined Vehicles: Insights into Applicability and Effectiveness.* 2025 IEEE IAVVC. arXiv:2607.00039. https://arxiv.org/abs/2607.00039
2. Mo, C., Wang, L., Li, S., Hu, K., Jiang, B. *Rust-Shyper: A reliable embedded hypervisor supporting VM migration and hypervisor live-update.* Journal of Systems Architecture 142 (2023) 102948. https://doi.org/10.1016/j.sysarc.2023.102948
3. Rust-Shyper 源码仓库（openeuler-mirror/rust_shyper，含 README 与 `src/`、`doc/`）. https://github.com/openeuler-mirror/rust_shyper
4. 王雷. *基于 Rust 的嵌入式虚拟机监视器及热更新技术*（报告 PDF，仓库 `doc/` 目录）. https://github.com/openeuler-mirror/rust_shyper/blob/master/doc/%E5%9F%BA%E4%BA%8ERust%E7%9A%84%E5%B5%8C%E5%85%A5%E5%BC%8F%E8%99%9A%E6%8B%9F%E6%9C%BA%E7%9B%91%E8%A7%86%E5%99%A8%E5%8F%8A%E7%83%AD%E6%9B%B4%E6%96%B0%E6%8A%80%E6%9C%AF%EF%BC%88%E7%8E%8B%E9%9B%B7%EF%BC%89.pdf
5. Ramsauer, R., Kiszka, J., Lohmann, D., Mauerer, W. *Look Mum, no VM Exits! (Almost).* OSPERT 2017. arXiv:1705.06932. https://arxiv.org/abs/1705.06932
6. Qualcomm. *Gunyah Hypervisor* 内核文档（RFC PATCH 08/34，LWN 归档）与源码仓库. https://lwn.net/ml/all/20250424141341.841734-9-karim.manaouil@linaro.org/ ；https://github.com/quic/gunyah-hypervisor
7. Chiang, Y.-H., Chang, W.-L., Li, S.-W., Tu, J.-T. *Securing a Multiprocessor KVM Hypervisor with Rust.* SoCC '24. https://doi.org/10.1145/3698038.3698562
8. 同 [7] 作者团队技术幻灯片. https://www.oscommunity.cn/2024/12/10/20241210-paper_pre01/slide.pdf
9. Rust-Shyper ACM DL 记录（与 [2] 同一工作）. https://dl.acm.org/doi/10.1016/j.sysarc.2023.102948
10. ZVM-RK3588 v2.0 发行版说明（vCPU 超映射、Zshm <4 µs、延迟增幅 <2%）. https://esnl.hnu.edu.cn/zvm/zvm-releases/rk3588.html
11. ZVM 技术解读：虚拟化栈最小化（无 Dom0、代码规模）. https://esnl.hnu.edu.cn/zvm/features/lightweight.html
12. ZVM 系统设计解析及典型 Hypervisor 对比（1:1 绑核、VirtIO 后端内置、中断 <10 µs）. https://esnl.hnu.edu.cn/info/1002/2980.htm
13. de Bonfils Lavernelle, J., Bonnefoi, P.-F., Gonzalvo, B., Sauveron, D. *Assessment of spatial isolation in Jailhouse: Towards a generic approach.* Computer Networks (2024). https://doi.org/10.1016/j.comnet.2024.110402
14. Microsoft. *OpenVMM / OpenHCL.* https://github.com/microsoft/openvmm
15. *Deterministic and Reliable Software-Defined Vehicles: key building blocks, challenges, and vision.* arXiv:2407.17287. https://arxiv.org/abs/2407.17287
16. Ferrocene（TÜV SÜD 认证 Rust 工具链，ISO 26262 ASIL D）. https://ferrocene.dev/
17. OASIS. *Virtual I/O Device (VIRTIO) v1.2*, Committee Specification, 2022. https://www.oasis-open.org/2022/07/18/virtual-i-o-device-virtio-v1-2-from-virtio-tc-approved-as-a-committee-specification/
18. ZVM 技术解读：Zshm 共享内存通信（无锁槽位标记环、ZVM 转发通知、时延数据）. https://esnl.hnu.edu.cn/zvm/features/zshm-comm.html
