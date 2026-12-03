<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# 车载 Hypervisor 生态为何如此分散
> 研究对象限定：车载系统、ARM 架构、Type-1 Hypervisor。本文整理该生态分散的结构性原因。
>

## 一句话结论
车载 Hypervisor 生态的分散是**结构性**的，由三重因素共同决定：

1. **硬件耦合最深**——Hypervisor 要管理的恰恰是每个 SoC 最无法标准化的部分；
2. **认证按"具体配置"取证**——统一方案省不掉最大的成本（认证本身）；
3. **价值链三层卡位**——SoC 厂商、Tier-1、OEM 都有自研动机。

而且"统一"正在以另一种方式发生：**接口层（virtio 虚拟平台）在收敛，实现层不会**。

---

## 1. 硬件耦合：Hypervisor 是离硬件最近、最难标准化的软件
OS 能统一（如 Linux），是因为它的抽象对象是 ISA——AArch64 一个 ISA 跑遍所有 SoC。而 Hypervisor 要管理的恰恰是每个 SoC 最不一样的部分：CPU 虚拟化扩展、GIC 中断控制器、SMMU/IOMMU、timer/reset/功耗管理。

### 1.1 架构统一，但实现"菜单化"
ARM 的虚拟化机制在 ISA 层面是统一的（ARM ARM 定义了 EL2、stage-2 翻译、vGIC、虚拟定时器、陷阱控制，一份手册管所有实现者）。但虚拟化能力不是一次性定义死的，而是**跨版本累积的一组可选扩展**，每个 SoC 厂商按成本与定位挑选子集：

| 扩展 | 引入版本 | 作用 |
| --- | --- | --- |
| 基础虚拟化（EL2 + stage-2） | ARMv8.0 | 基本虚拟化能力 |
| VHE | ARMv8.1 | 内核直接跑在 EL2，免去 EL1↔EL2 跳转 |
| Secure EL2（S-EL2） | ARMv8.4 | 安全世界内的虚拟化隔离 |
| NV（嵌套虚拟化） | ARMv8.4 | 虚拟机内再跑 Hypervisor |
| RME/CCA（R-EL2） | ARMv9.2 | 机密计算 Realm 隔离（版本号待核，以 Arm ARM 原文为准） |


有无 VHE、有无 S-EL2、有无 RME，是三个完全不同的 Hypervisor 设计空间——这是"实现细节不同"的第一层含义。

### 1.2 系统 IP 差异：GIC 与 SMMU
CPU 核是 ARM 的，但**中断控制器和 IOMMU 是 SoC 中独立的 IP 块**，由各家拼装，版本跨度极大——而这两者恰是 Hypervisor 最难写的部分：

+ **GIC**：GICv2 的虚拟化支持是"补丁式"的（split distributor）；GICv3 才有原生 vCPU 接口；GICv4 支持 vLPI 直投递。中断虚拟化的硬件能力差出一个时代，Hypervisor 的中断路由代码每个平台都要适配。
+ **SMMU**：SMMUv2 与 SMMUv3 的命令队列、stage-2 设备隔离机制完全不同，是设备直通隔离的根基。

### 1.3 IMPLEMENTATION DEFINED 角落与 errata
架构手册中大量行为标注为 IMPLEMENTATION DEFINED（陷阱行为、异常综合征等），实现者可以自决。更实际的是 **errata**：Linux/KVM 维护着成百上千条 `ARM64_ERRATUM_*` 工单，每条对应某个核型号的具体硬件 bug（stage-2 翻译、TLBI 广播、缓存一致性、GIC 行为等），不同核型号需要不同 workaround 路径。同一个 ISA，跑在不同核型号上，Hypervisor 底层路径就是不一样。

### 1.4 EL2 的"所有权"是厂商决策，不是架构问题
架构只说 EL2 是 Hypervisor 特权级，**没说谁住在里面**：

+ 高通量产手机 SoC 的 EL2 被自家 Gunyah 占据（hyp 分区受 XBL 签名校验，外部无法替换）；
+ 三星、英伟达各有自家 monitor 常驻 EL2；
+ 车载 SoC 有的把 EL2 完整交给 OEM 的 Hypervisor，有的只开放一层 "hyp call" 接口。

### 1.5 设备直通加深绑定
车载场景大量使用**设备直通（pass-through）**而非虚拟化设备，进一步把 Hypervisor 与具体硅片焊死。因此"Hypervisor 的可移植层"正是它自己要做的工作——这是实现层无法像 OS 那样标准化的根本技术原因。

---

## 2. 认证经济学：统一方案省不掉最大的成本
这是最关键的经济原因。ISO 26262 ASIL 的 safety case 是针对"**特定硬件版本 + 特定软件版本 + 特定配置**"的证据链：

+ 统一/开源的 Hypervisor 只能省**实现成本**（几万行代码的工程投入）；
+ 省不掉**认证成本**——数百万美元量级、以年计的取证、测试、评估过程；
+ 认证完成后任何改动都可能触发重新取证，切换成本极高 → 每个平台形成事实上的私有生态。

Linux 统一的逻辑是"一份内核、全民复用"。Hypervisor 世界里，复用价值被认证成本大幅稀释：复用了代码，仍需按自己的平台配置重新认证。Intel 的 ACRN 已证明：开源能解决实现成本，但解决不了"按配置认证"这一碎片化根源。

---

## 3. 价值链三层卡位，人人都有自研动机
Hypervisor 是**隔离边界**——谁拥有它，谁就拥有集成点、安全责任划分权和跨域通信（共享内存/virtio）的裁决权。车载供应链三层各有动机：

| 玩家 | 动机 | 代表 |
| --- | --- | --- |
| SoC 厂商 | 证明硅片虚拟化能力、锁定客户 | 高通 Gunyah、NVIDIA DRIVE OS 内置 Hypervisor |
| Tier-1 | 掌握集成业务、提供 safety case | ETAS、EB corbos、OpenSynergy COQOS、QNX、Green Hills |
| OEM | 去黑盒化、摆脱绑架、自主掌握安全论证 | 蔚来 SkyOS-H 等自研或深度定制 |


三方动机叠加，"每个有实力的玩家都搞一个"成为必然。软件定义汽车时代，OEM 尤其不愿把整个安全论证外包给一个黑盒。

---

## 4. 自研门槛"低得诱人"
车载主流是**静态分区** Hypervisor，核心仅几万行 C：

+ EL2 上下文切换 + stage-2 页表 + vGIC + vTimer + 共享内存 IPC；
+ 数据中心虚拟化最难的部分（overcommit、live migration、ballooning、NUMA 调度）**全都不需要**。

因此"不算小的公司"都能自研一个能跑通的版本，进一步加剧分散。但真正难的部分——全 IP 驱动隔离、安全认证、性能调优、长期维护——是外界看不见的，造成"看起来谁都能做，所以大家都做了"的错觉。

---

## 5. 与数据中心的需求分叉，没有收敛拉力
| 维度 | 数据中心 | 车载 |
| --- | --- | --- |
| 优化目标 | 利用率、弹性、迁移 | 确定性、冷启动、静态划分 |
| 关键需求 | overcommit、live migration | ASIL-D 与 QM 同 SoC 共存、故障隔离 |
| 收敛结果 | KVM/Xen/ESXi 少数方案 | 方案百花齐放 |


两个世界的目标函数没有交集，也就没有互相收敛的力量。

---

## 6. 标准化努力为什么只收敛接口
SOAFEE/GENIVI 的 Automotive Virtual Platform Specification（2025-02）是标准化的现实落点：它统一的是**虚拟平台接口**（virtio 化的存储、通信、图形、音频、CAN、GPIO、传感器、看门狗），而不是 Hypervisor 实现。其中 "Virtualization Implementation Designs" 一节明确承认 Hypervisor 内部设计路线无法统一：

+ "模拟器 + 硬件虚拟化"路线（KVM/QEMU 式）；
+ "分离内核"路线（最小 Hypervisor，其余功能委托给特权 VM）；
+ "RTOS 即 Hypervisor"路线。

连标准化组织都选择**绕开实现、只统一接口**，这正是"实现层为什么无法统一"的权威注脚。其他标准化尝试同理：virtio（OASIS）统一 guest 接口而非实现；AGL/SOAFEE/AUTOSAR AP 规范上层接口，刻意不规定 Hypervisor；ISO 26262/21434 是过程标准，不指向具体实现。

---

## 7. 历史类比：Linux 为什么统一了而 Hypervisor 没有
Linux 统一的条件：单内核 + 庞大开源社区 + 无认证语境。

Hypervisor 世界：开源有 KVM、Xen、ACRN、Gunyah、Jailhouse、Xvisor、Rust-Shyper（Rust 系新近出现，尚无车载认证导向者），商业有 QNX、Green Hills、COQOS、EB corbos——每一个又被绑死在特定 SoC 与认证配置上。

不是"没有 Linux"，而是"**几十个 Linux，各自焊死在特定硬件 + 认证组合上**"。

---

## 8. 判断：接口收敛，实现分散
+ **接口层在收敛**：virtio 虚拟平台（SOAFEE/GENIVI AVP 规范）、QM 侧 KVM 系。
+ **实现层长期分散**：ASIL 侧大概率保持"每平台每配置一个认证过的 Hypervisor"的稳态。
+ 剧本与 AUTOSAR 相同：规范统一接口，CP 实现多家并存。

只要认证经济学不改变，分散就不会改变。

---

## 附：主流方案速览
| 类别 | 项目 | 类型 | 说明 |
| --- | --- | --- | --- |
| 开源 | Qualcomm Gunyah | Type-1, ARM64 | 2023 年前后公开（仓库 2021-03 创建，2023-09 已有公开 commit），BSD-3-Clause；高通 SoC 通用 Type-1，车载是主要场景之一，代码可读性高 |
| 开源 | Xen on ARM64 | Type-1 | 最成熟的开源 Type-1，EPAM 维护汽车构建 |
| 开源 | ACRN | Type-1, x86-only | Intel 主导，依赖 VT-x/VT-d，无 ARM 支持 |
| 开源 | Jailhouse | Type-1.5 | Linux 引导的静态分区，不面向安全认证 |
| 开源 | seL4 | 形式化验证分离内核 | 支持 ARM64，正确性证明的最高参照物 |
| 开源 | Rust-Shyper（北航/openEuler） | Type-1, ARM64/RISC-V64 | Rust 实现、MulanPSL-2.0；嵌入式混合关键性定位（VM 迁移/热更新），支持 QEMU/Jetson TX2/ROC-RK3588S-PC；未涉足车载认证与 AVP 对齐 |
| 商业 | QNX Hypervisor | Type-1 | 座舱仪表 + IVI 融合主流 |
| 商业 | Green Hills Multivisor | Type-1 | ADAS/安全域 |
| 商业 | OpenSynergy COQOS | Type-1 | 车载 Hypervisor |
| 商业 | EB corbos Hypervisor | Type-1 | Elektrobit/Continental |


## 参考资料
+ Automotive Virtual Platform Specification（GENIVI / SOAFEE Members，2025-02）：[官方 readthedocs](https://automotive-virtual-platform-specification.readthedocs.io/en/latest/)；本地英文 PDF 副本：[automotive-virtual-platform-specification-readthedocs-io-en-latest.pdf](./automotive-virtual-platform-specification-readthedocs-io-en-latest.pdf)；中文整理版（非官方译文）见 [automotive-virtual-platform-specification-zh.md](./automotive-virtual-platform-specification-zh.md)
+ Qualcomm Gunyah：[github.com/quic/gunyah-hypervisor](https://github.com/quic/gunyah-hypervisor)（BSD-3-Clause，默认分支 develop）
+ Xen on ARM（EPAM 汽车构建）：[xenproject.org](https://xenproject.org/)
+ ACRN：[projectacrn.org](https://projectacrn.org/)
+ Rust-Shyper（北航/openEuler）：[atomgit.com/openeuler/rust_shyper](https://atomgit.com/openeuler/rust_shyper)（MulanPSL-2.0；原 gitee 仓库已迁移至 AtomGit）
+ 本文"按配置认证""价值链卡位""Gunyah 代码可读性"等分析性结论可对照上述来源核验。

