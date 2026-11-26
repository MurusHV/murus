# 车载虚拟平台规范（Automotive Virtual Platform Specification, AVPS）中文整理
> **来源**:SOAFEE 成员(GENIVI 遗产)  
**版本日期**:2025 年 2 月 14 日  
**原文地址**:[https://automotive-virtual-platform-specification.readthedocs.io/en/latest/](https://automotive-virtual-platform-specification.readthedocs.io/en/latest/)  
**开发仓库**:[https://gitlab.com/soafee/hypervisor-wg/avps](https://gitlab.com/soafee/hypervisor-wg/avps)  
**问题反馈**:[https://gitlab.com/soafee/hypervisor-wg/avps/-/issues](https://gitlab.com/soafee/hypervisor-wg/avps/-/issues)  
**许可证**:[CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/legalcode.en)(知识共享 署名-非商业性使用-相同方式共享 4.0 国际,禁止商业使用,衍生作品须相同方式共享并署名;依据原 PDF 第 1 章正文前言)  
**主编**:Adam Lackorzynski(adam.lackorzynski@soafee.io)
>
> 本文档为英文原版 PDF 的中文整理版(整理基准:官方 readthedocs 最新版,版本 2.0.90 线,整理日期 2026-11;需求条目以官方原文为准,本次整理未逐条对照校验需求完整性)。保留原规范章节结构与需求条款编号(AVPS-XXX-N),讨论部分做要点提炼,便于对照原规范查阅。
>
> **许可声明**:本中文整理版是官方 AVPS 的衍生作品。原作品许可证以 **PDF 第 1 章正文前言** 为准:CC BY-NC-SA 4.0(署名-非商业性使用-相同方式共享 4.0 国际);官方页脚/脚注链接写作 "CC-BY-SA 4.0" 系上游笔误,此处按正文的 NC 口径从严执行(建议向 SOAFEE 确认)。本整理版沿用 CC BY-NC-SA 4.0,**禁止商业使用**,不得并入 Apache-2.0 代码仓库,应独立存放(如 murus-docs)并保留署名与来源链接。
>

---

## 目录
1. 前言
2. 介绍
    - 2.1 规范大纲
    - 2.2 硬件考虑
    - 2.3 硬件设备与直通(Pass-Through)
    - 2.4 虚拟化实现设计
    - 2.5 草案规范状态
3. 车载虚拟平台
    - 3.1 架构
    - 3.2 规范一致性
    - 3.3 硬件中的虚拟化支持
    - 3.4 硬件仿真
4. 需求(Requirements)—— 核心章节
    - 4.1 通用系统(Guest 启动)
    - 4.2 存储 / 块设备
    - 4.3 通信网络(标准网络 / VSock / Wi-Fi / TSN)
    - 4.4 图形(2D / 3D / 帧缓冲合成 / 安全渲染)
    - 4.5 音频
    - 4.6 IOMMU 设备
    - 4.7 USB
    - 4.8 车载网络(CAN / LIN / FlexRay / CAN-XL / MOST)
    - 4.9 看门狗(Watchdog)
    - 4.10 电源与系统管理
    - 4.11 GPIO
    - 4.12 传感器
    - 4.13 摄像头
    - 4.14 媒体编解码器
    - 4.15 加密与安全特性(随机数 / TEE / RPMB / 加密加速)
    - 4.16 补充虚拟设备类别(文本控制台 / 文件系统虚拟化)
    - 4.17 需求编号规则说明
5. 参考文献
6. 待办事项(Todo)
7. 贡献者指南

---

## 1. 前言
+ 本作品基于 [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/legalcode.en) 许可证发布(依据原 PDF 第 1 章正文前言;官方页脚/脚注链接的 "CC-BY-SA" 系上游笔误)。本中文整理版为衍生作品,沿用同一许可证:署名、非商业性使用、相同方式共享,**禁止商业使用**。
+ 文档起源于 GENIVI(后更名为 [COVESA](https://covesa.global));GENIVI 重组后,Hypervisor 工作组解散, AVPS 2.0 是 COVESA Hypervisor 工作组发布的最后一个版本。
+ 之后在 SOAFEE(嵌入式边缘可扩展开放架构)下重新成立了 Hypervisor 工作组, AVPS 正式移交至该工作组,继续推进跨虚拟化解决方案的互操作性定义。
+ 文档使用 RST 编写、[Sphinx](https://www.sphinx-doc.org/en/master/usage/installation.html) 构建(`make html` / `make latexpdf`)。
+ 贡献需按《贡献者指南》签署开发者证书([DCO](https://developercertificate.org/))。

---

## 2. 介绍
### 规范定位
本规范定义了一组**虚拟设备驱动 API 及其他需求**,这些 API 构成虚拟机(VM)与虚拟化层(即 Hypervisor 或虚拟化"宿主系统")之间的接口。API 与相关需求共同定义了一个**虚拟平台(Virtual Platform)**,多个互不相同的实现均可与该规范兼容。

**核心背景**:

+ 汽车系统软件栈有特殊需求,来自 IT/服务器整合领域的既有虚拟化标准有时需要增补;嵌入式领域虚拟化仍处早期阶段,上游项目(如本规范重度依赖的 VIRTIO)已开始提供支持。
+ 在汽车行业建立共享虚拟平台定义的好处:
    - 简化 Hypervisor Guest 在不同 Hypervisor 环境间的迁移;
    - 逐步简化遗留系统在新虚拟化环境中的复用;
    - OS 内核(如 Linux)中面向 Hypervisor 接口的设备驱动无需为每个 Hypervisor 单独维护;
    - 提供跨 Guest OS 共享实现、跨不同许可证模型 Hypervisor 共享实现的潜力。
+ 类比:OCI 对 Linux 容器成功起到了类似作用;标准化 Hypervisor 运行时环境可让合规的 Guest 虚拟机以更少的集成工作量运行。
+ Hypervisor 可以宣称符合本规范,同时保留本地优化与竞争优势。

### 2.1 规范大纲
+ 每个领域分为两部分:**讨论(Discussion)部分**(非规范性,给出背景、理由与现状综述)与**需求(Requirements)部分**(规范性)。
+ 只有需求部分是规范性内容(一致性判定依据,见 3.2 节)。

### 2.2 硬件考虑
+ 目标:**与硬件选型无关、与处理器架构无关**。
+ 面向**硬件虚拟化**:宿主(Hypervisor)与 Guest 使用相同 CPU 指令集,Guest 代码由处理器直接执行,仅按处理器架构规定由 Hypervisor 拦截,不涉及跨架构仿真。(注意区分字节码解释器——Java/WebAssembly 等也常被称为"虚拟机"。)
+ 部分引用的外部规范由特定硬件厂商(如 Arm®)发布,但 AVPS 只选取其中架构依赖不强的部分来定义虚拟硬件接口,使其可在任意硬件架构的虚拟平台上实现。
+ 难以硬件无关的领域:可信/安全计算模式访问(方法依赖硬件)、电源管理、以虚拟化支持为卖点的杂项硬件特性。
+ VM 内程序应能直接执行进入安全执行模式的 CPU 指令(如 SMC 调用),迁移到虚拟平台后无需修改即可使用 TEE。

### 2.3 硬件设备与直通(Pass-Through)
虚拟机获得硬件设备访问权的三种基本方式:

1. **设备仿真(Emulation)**:Hypervisor 对 Guest 呈现完整的虚拟设备模型, Guest 可继续使用原有驱动;但性能通常较差且实现工作量大。
2. **虚拟化感知接口(Paravirtualization,以 VIRTIO 为代表)**:Hypervisor 提供专为性能设计的虚拟设备,Guest 需要专用驱动,但每个设备类别(网络、块存储等)只需一个驱动,具体硬件映射由 Hypervisor 完成,VM 因此与底层硬件解耦。
3. **直通(Pass-Through)**:VM 直接访问硬件设备,无需仿真或驱动开发,但一个设备只能被一个 VM 独占。

**直通的要点**:

+ 直通一般无性能损失,还可降低实现复杂度;本规范偶尔建议用直通处理某些特性。
+ 目前尚无(也几乎没有推进中的)配置直通的标准方法——AVPS 只有一般性建议,可移植性问题留作未来工作。
+ 本规范将直通解释为:允许 VM 内代码直接操作真实硬件(如经内存映射寄存器或专用 CPU 指令)。
+ **注意**:即使不需要多 VM 共享,直接暴露寄存器有时也不安全——同一寄存器中不同 bit 可能控制互不相关的硬件功能,无法在 VM 间安全切分。此时必须由 Hypervisor 中介(mediated)访问,即使没有并发共享,也仍属虚拟化(半虚拟化),不建议称为"直通"。此类"伪直通"接口同样鼓励标准化。

### 2.4 虚拟化实现设计
各种虚拟化方案的内部设计差异很大,本规范不偏袒任何一类,常见形态包括:

+ 从硬件平台仿真器出发、加入原生 CPU 指令虚拟化的 Hypervisor;
+ 单一组件(名为"Hypervisor")实现整个虚拟平台的简单模型;
+ **分离内核(Separation Kernel)风格**:Hypervisor 本身极简,只负责 VM 的隔离与调度,其余平台 API 由特权或专用 VM 实现;
+ 存在多特权级("domains")的命名体系(在"用户态 < OS 内核 < Hypervisor"模型之外附加的层级);
+ **RTOS 内核兼作 Hypervisor**:以 RTOS 内核为基础,同时充当面向 Guest 内核的 Hypervisor。

本规范聚焦于 **Guest VM(OS 内核)与其所运行虚拟平台之间的 API**;讨论部分中"Hypervisor 实现某特性"应宽泛理解,可等价于由某种 VM 委派实现。

### 2.5 草案规范状态
以下情形暂不设立正式需求(但保留讨论章节,便于后续推进):

+ 上游 VIRTIO 已有提案但未获批、仍在激烈讨论中,工作组选择等待其稳定;
+ 主题复杂、尚需研究,该领域虚拟设备实现可能尚不存在,暂采用直通方案;
+ 属重大创新领域,实现者希望暂不受需求约束;
+ 单纯因工作组时间/资源不足尚未覆盖(欢迎贡献者参与)。

存在后续工作潜力的章节会显式标注 **"Todo: Potential for future work exists here."**

---

## 3. 车载虚拟平台
本章关键字 MUST / MUST NOT / REQUIRED / SHALL / SHALL NOT / SHOULD / SHOULD NOT / RECOMMENDED / MAY / OPTIONAL 均按 [RFC 2119](https://datatracker.ietf.org/doc/html/rfc2119) 解释。

### 3.1 架构
+ 适用对象:车辆内部的任何计算机系统,即电子控制单元(ECU)。
+ 目前对高层系统架构无其他假设。

### 3.2 规范一致性
+ **可选特性 vs. 可选需求**:规范旨在最大化兼容性。多数章节的表述是"**若**实现了该特性,则必须按下述方式实现"——特性本身可选,但一旦实现,就必须遵守规范要求,不得以不兼容的替代方式实现(除非在规范方式之外_额外_提供)。
+ 部分特性被列为强制(mandatory):终端产品可自由取舍特性,但虚拟平台实现若要宣称遵循本规范,则这些特性必须存在并已实现、由平台提供给其买家/用户。

### 3.3 硬件中的虚拟化支持
+ 鼓励使用硬件虚拟化支持(中断/定时器、性能监控、GPU 等),但不得与标准 API 冲突;有疑问时以本规范为准,可在规范方式之外提供额外替代。
+ 优化的硬件支持可用于"API 之下"(虚拟平台组件内部实现),与规范 API 不冲突。
+ 若硬件虚拟化支持与标准 API 冲突,强烈鼓励提交社区讨论以影响未来版本:可能通过协作调整 API 以利用硬件优化;若不可行,规范也可明确记录可接受的替代方案,避免未经文档化的非标准优化损害可移植性。

### 3.4 硬件仿真
+ 虚拟平台可因多种原因仿真硬件特性(如硬件缺少显式支持时,仿真可能是实现设备共享的唯一途径)。
+ 能力较弱的硬件上,Hypervisor 可能需要仿真其他硬件上才有的特性;性能通常较低,但只要能与本规范定义虚拟平台达成语义兼容,仍有利于可移植性与集成。

---

## 4. 需求(Requirements)
### 4.1 通用系统
#### 4.1.1 Guest 虚拟机启动
**讨论要点**:

+ 启动协议是 OS 内核在(虚拟)硬件上启动的约定方式,通常通过设备树(Device Tree)向 OS 传递可用硬件信息;Hypervisor 以抽象/独立方式提供基础服务(实时时钟、唤醒原因、核使能等)。
+ 非 PC 领域,启动细节传统上高度硬件/平台相关。
+ Arm® 的 **EBBR**(Embedded Base Boot Requirements,嵌入式基础启动需求)规范提供了可在虚拟平台实现的启动协议框架,通过 UEFI API 子集实现;对可用 OS 而言是稳定基础(Android 亦可用 UEFI 启动,故 EBBR 同样适用)。
+ 两类启动信息处理方式:
    1. **静态设置**:Hypervisor 将设备暴露在静态定义的地址上,系统集成者可在编译期把相关设备纳入 Guest,间接配置 Hypervisor;适用于小型专用 OS、不处理平台信息的 RTOS、AUTOSAR® Classic 等预编译配置软件栈。
    2. **动态设置**:Hypervisor 决定设备位置并在 Guest 启动时通知(如动态生成设备树);更灵活、无需易出错的 Guest 重配置,但要求 Guest 能在启动时处理该信息(通常只有 Linux 等通用 OS 具备)。
+ 两种情况下,设备树(Device Tree)都是描述硬件/内存映射最流行、最合适的方式——它是人可读的规范,可直接纳入系统架构文档。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-GEN-1 | 支持动态启动协议的虚拟平台**必须**实现 EBBR(的强制部分)。 |
| AVPS-GEN-2 | EBBR 允许选择 ACPI 或 Device Tree 实现,可按所选硬件架构与场景择优。 |
| AVPS-GEN-3 | 对不支持动态启动协议的系统,虚拟硬件**仍应**以设备树格式描述,以便 Guest-VM 与 Hypervisor 实现方基于该正式描述达成一致。 |


### 4.2 存储 / 块设备
**讨论要点**:

+ 存储数据需满足高等级安全/功能安全需求(隔离、访问限制);VIRTIO 块设备层提供共享块设备与存储空间隔离的基础设施,实际设备访问由 Hypervisor 控制。
+ VIRTIO 偏向通用性而非硬件特定特性,对持久存储(如 Flash)的鲁棒性与耐久性需求存在问题。三个相关场景:对 Guest OS 透明的特性(FTL 在驱动内实现);经驱动扩展/变通实现的特性(如可靠写 vs. 普通写);需要扩展 VIRTIO Block 驱动标准的特性。
+ **典型车载持久性需求**:
    1. **立即持久化**:特定数据项(或存储区域/路径)保证在合理有界时间内写入持久内存(即"写穿 Write Through 模式"相对于"缓存模式"),需考虑 Flash 擦写寿命(磨损)限制。
    2. **突然掉电的数据完整性**:数据不得"半写"或损坏,可借助日志(journaling)在下次启动时识别半写数据并回滚到先前稳定状态;须与第 1 条结合评估。(有的系统提供电源即将失效的硬件预警信号,可在电容维持的极短时间内执行关键数据紧急写穿。)
    3. **Flash 寿命**:读写周期上限必须保证硬件不失效,整车硬件寿命通常要求 10-15 年以上。
+ 写缓存(WCE)两种用法:WCE=on(设备置于写穿模式);WCE=off(驱动在 BLK_WRITE 后跟随 BLK_SYNC;Linux 中 O_SYNC 打开、FUA(Forced Unit Access)标志确保直写持久存储)。结论:VIRTIO 不会比原生行为更差。
+ VIRTIO 不提供 Total Blocks Written 等 S.M.A.R.T. 磁盘健康信息——工作组认为从虚拟平台 API 中省略宿主相关信息是合适的(避免安全风险,如恶意程序探测磁盘磨损行为、VM 窥探其他 VM 活动)。
+ 注:UFS 支持多 LUN(provisioning),eMMC 不支持;PCIe NVMe SSD 可配置多个 namespace;可将分区映射到 LUN/namespace(部分优化为写穿、部分优化平均性能)。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-STOR-1 | 平台**必须**按 Virtio 规范 [VIRTIO] 实现虚拟块设备。 |
| AVPS-STOR-2 | 平台**必须**支持 VIRTIO_BLK_F_FLUSH 特性标志。 |
| AVPS-STOR-3 | 平台**必须**支持 VIRTIO_BLK_F_CONFIG_WCE 特性标志。 |
| AVPS-STOR-4 | 平台**必须**支持 VIRTIO_BLK_F_DISCARD 特性标志。 |
| AVPS-STOR-5 | 平台**必须**支持 VIRTIO_BLK_F_WRITE_ZEROS 特性标志。 |


### 4.3 通信网络
#### 4.3.1 标准网络
**讨论要点**:

+ "标准网络"指非汽车专用、非特定用途的网络,如今几乎总在以太网族(802.xx 标准)内,通常基于 IP(个别以其他方式模拟该层,如 vsock 不使用 IP 寻址);物理层通常是某种以太网/Wi-Fi 变体或透明暴露类似 socket 接口的其他传输。
+ 现有虚拟化标准:VIRTIO-net(L2,以太网/MAC 地址);VIRTIO-vsock(L4,自带 socket 类型,剥离 IP 栈,主要用于 Host(HV)与 VM 通信)。
+ 虚拟网络接口应以 OS 常规接口概念暴露给 Guest 用户态(即显示为网络设备),尽量减少因虚拟化引入的自定义代码。
+ MTU 因实际网络而异;有特性标志让网络设备声明其最大(建议)MTU, Guest 应用可据此避免消息分段。
+ Guest 可能需要自定义 MAC 地址(如桥接设备对外暴露 Guest MAC 的场景); Hypervisor 必须能为每个 VM 设置显式的、跨重启稳定的 MAC 地址;Guest 应能自行设置 MAC(出于安全考虑 Hypervisor 可拒绝)。
+ 卸载(offloading)等特性属优化,不作硬性要求。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-NET-1#1 | 若平台实现虚拟网络,**必须**使用 VIRTIO-net。 |
| AVPS-NET-2#2 | Hypervisor **必须**能够将任意物理网络接口专用于并暴露给一个虚拟机(直通)。 |
| AVPS-NET-3 | 已移除(REMOVED)。 |
| AVPS-NET-4#1 | VIRTIO-net 实现**必须**支持 VIRTIO_NET_F_MTU 特性。 |
| AVPS-NET-5#1 | VIRTIO-net 实现**必须**支持 VIRTIO_NET_F_MAC 特性。 |
| AVPS-NET-6#1 | VIRTIO-net 实现**必须**支持 VIRTIO_NET_F_CTRL_MAC_ADDR 特性。 |
| AVPS-NET-7 | Hypervisor **可(MAY)**实现白名单或其他方式,限制 VM 修改 MAC 地址的能力。 |


#### 4.3.2 VSock 与 VM 间网络
**讨论要点**:

+ VSock 是"虚拟"(人造)socket 类型:不实现以太网上典型完整网络栈的所有层,而是直接提供 VM 之间(或 VM 与 Hypervisor 之间)的简化网络通信,同时保留 socket 抽象,更高层网络协议应可不变地实现。
+ 使用 VIRTIO-vsock 时,每个 VM 有逻辑 ID 但通常不自知(典型用例:VM 内运行代理、代表 HV 执行任务)。
+ 用户态程序使用 vsock 几乎透明,但需打开特殊 socket 类型(AF_VSOCK),即需编写虚拟化场景专用代码,系统设计者应谨慎权衡以最大化可移植性。
+ 不同 Hypervisor 存在多种命名的 vsock 传输变体,驱动实现各异;VIRTIO-vsock 将其锁定为一种方法。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-NET-8 | 虚拟平台**必须**能够配置虚拟 VM 间网络接口(通过 VSOCK 或提供可桥接的其他虚拟网络接口)。 |
| AVPS-NET-9 | 若平台实现 VSOCK,**必须**在驱动与 Hypervisor 之间使用 VIRTIO-vsock 要求的 API。 |


#### 4.3.3 Wi-Fi
+ Wi-Fi 额外引入网络 ID(SSID)、密码与认证信息、信号强度、偏好频段等特性;虚拟化 Wi-Fi 硬件尚无统一路线,需更多讨论。
+ 可能的系统设计:仅向一个 VM 暴露 Wi-Fi 并由其充当其他 VM 的网关/路由器;在以太网层共享 Wi-Fi 接口(连接 AP、SSID/认证处理由 Hypervisor 或指定 VM 完成);虚拟化 Wi-Fi 硬件(利用可同时连接多个 AP 的硬件能力,如 Broadcom、Qualcomm 等厂商的方案)。相关提案:MAC-VTAP(控制 MAC 地址从 Host 到 VM 的直通)。

**AVPS 需求条款**:暂无(Todo——待 Wi-Fi 硬件能力、优选系统设计、虚拟平台接口标准进一步研究后制定)。

#### 4.3.4 时间敏感网络(TSN)
+ TSN 为以太网增加时间敏感通信能力:预留保证带宽、评估跨交换机最大时延、为网络包附加细粒度时间戳;是此前 AVB 标准的演进。
+ 部分特性在极低层实现(如时间戳在以太网硬件内完成以获得所需精度),对虚拟平台 API 可能无需改动;而保证带宽协商等高层监控/协商协议是否受虚拟化影响仍需研究。
+ 未来规范可能要求 Hypervisor 提供虚拟以太网交换机并实现 TSN 协商协议及虚拟低层机制(如 Qbv 门控列表)——仅当需从 VM 使用 TSN 特性时才必要。

**AVPS 需求条款**:暂无(Todo——后续版本补充)。

### 4.4 图形
#### 4.4.1 引言
GPU 是多 VM 共享硬件场景中最先被考虑、也最具挑战的功能。2D 编程 API 相对稳定;3D 编程标准与 GPU 特性(尤其内置虚拟化支持)演进迅速。

#### 4.4.2 2D 模式 GPU 设备(VIRTIO-GPU)
**讨论要点**:

+ VIRTIO-GPU 适用于 2D 图形(如今更多只使用其 3D 模式)。
+ 非加速 2D 模式不支持资源到资源的 DMA 传输,只支持向资源的 DMA;资源最初是简单 2D 资源(宽、高、格式 + 标识符),Guest 必须为资源附加后备存储(backing store)才能进行 DMA 传输。
+ 附加缓冲区时使用像素格式、尺寸等元数据注册 stride;非常规屏幕分辨率下可能未对齐,需要自定义 stride 匹配。

**AVPS 需求条款(2D 图形)**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-GFX-1 | 设备 ID **必须**按 [VIRTIO-GPU] 第 5.7.1 章要求设置。 |
| AVPS-GFX-2 | virtqueue **必须**按 [VIRTIO-GPU] 第 5.7.2 章要求建立。 |
| AVPS-GFX-3 | [VIRTIO-GPU] 5.7.3 章所述 VIRTIO_GPU_F_VIRGL 标志**必须不**置位。 |
| AVPS-GFX-4 | [VIRTIO-GPU] 5.7.3 章所述 VIRTIO_GPU_F_EDID 标志**必须**置位并支持,以便 Guest 利用显示尺寸计算 DPI 值。 |
| AVPS-GFX-5 | 实现**必须**使用 [VIRTIO-GPU] 第 5.7.4 章的设备配置布局;**不得**触碰保留结构字段(该字段用于 3D 模式)。 |
| AVPS-GFX-6#1 | 实现**必须**支持 [VIRTIO-GPU] 第 5.7.6 章的设备操作概念(命令集与操作流程);**必须**支持 scatter-gather 操作(5.7.6.1);**必须**能对客户端附加资源执行 DMA 操作(5.7.6.1)。 |
| AVPS-GFX-7 | [VIRTIO-GPU] 第 5.7.7 章所述 VGA 兼容性为可选。 |


#### 4.4.3 3D 模式 GPU 设备
**讨论要点**:

+ 3D API 持续演进,且业界希望利用现代 SoC 的硬件虚拟化支持获得更好的隔离与更高性能。
+ **GPU 虚拟化输入需求(系统设计考量清单)**:安全(Security)、功能安全(Safety)、策略/QoS/性能隔离/资源预留、电源管理、启动流程、Hypervisor 实现、可移植性(软硬件升级应便捷高效、组件可独立升级)、代码许可。
+ **硬件模块**:(GP)GPU、帧缓冲合成、IOMMU/GIC ITS(设备内存隔离、设备 MSI 隔离处理)。
+ **安全性**:每个队列对需挂接 IOMMU 单元;分区 vs. 隐蔽信道;内存总线隔离。
+ **功能安全**:若涉及安全相关用例,覆盖所有硬件块(GPU、合成、CPU/GIC);请求处理优先级;是否需要图形进度/输出看门狗。
+ **通用硬件虚拟化需求**:多队列分发给客户端;每客户端至少一个设备中断;硬件分区(GPU、DSP 等);队列处理策略/配置;QoS/队列调度(隐蔽信道 vs.分区);每客户端 IOMMU;安全中断(MSI/ITS)。
+ **三种主要虚拟化策略**:
    1. **API 分层**(VIRTIO-GPU + VirGL):性能较低,但到处兼容。Guest 侧用 mesa 库把 OpenGL 命令转换为 Gallium 原始状态经 VIRTIO-GPU 传出;Host 侧 virglrenderer 库再解释为普通 OpenGL 执行,着色器从 TGSI 翻译为 GLSL。新方案 virtio-gpu-rutabaga 可在同一虚拟设备上流式传输多种图形协议(Vulkan、Wayland);基于 Vulkan 的 VIRTIO 方案因使用 SPIR-V 中间语言, Guest 侧实现更简单灵活(仍在进行中,[VIRTIO-VULKAN])。特点:在子系统(VM)中运行硬件驱动,客户端 VM 用通用驱动,较慢但客户端软件硬件无关。
    2. **中介硬件访问(Mediated)**:硬件提供部分支持,Hypervisor 承担较大虚拟化职责。其一用内核 [VFIO Mediated Device(mdev)](https://docs.kernel.org/driver-api/vfio-mediated-device.html) API 把部分宿主硬件暴露给 Guest(适用于无 SR-IOV 原生支持的硬件);其二基于 VIRTIO 向 Guest 暴露原生上下文。两者都要求 Guest 内核认识实际硬件并具备相应驱动。
    3. **硬件虚拟化支持(直通式)**:现代汽车 SoC 内置 GPU 虚拟化特性,允许多系统(VM)访问图形能力同时保证隔离;关键任务(某 VM)不受次要任务(其他 VM)影响。典型硬件特性:内存访问打标(VM ID/OS ID 参与 MMU 地址翻译,保证某 VM 的 GPU 操作只能访问该 VM 内存);GPU 操作中断处理(多个独立中断可分配给特定 VM,或单中断线由 Hypervisor 路由到正确 VM);独立命令队列/输入/管线(供各 VM 使用);GPU 计算核分配策略(基于优先级:高优先级任务可抢占低优先级,灵活但有上下文切换开销;基于分区:把部分计算核专用于特定 VM,保证关键任务可用性)。
+ **通用模型**(图 4.1):每 VM 一个或多个作业队列;每 VM 一个中断队列(硬件不能分离中断时由 Hypervisor 路由,或通知所有 VM 自行查队列——后者有安全弊端);某种按 VM 重要性/优先级/状态分配 GPU 核作业的机制。这些特性足够相似,系统初期规划可硬件无关地进行,并逐步规划基本的 VM 可移植性。
+ 由于图形类汽车系统极可能选择带虚拟化支持的硬件平台,规范最终将完全可移植的 VIRTIO-GPU 方法定为**可选**。
+ **使用硬件虚拟化支持时 Hypervisor/VP 须做的事**:配置 GPU 提供带中断的队列集合;经 Hypervisor 配置把队列分发给 VM;向 Guest 传递(至少)一个设备中断;在 HV(或专用 VM)中运行配置组件;配置队列处理策略(QoS 等)和/或 GPU 资源分区(性能隔离);明确最低策略要求(如不同 VM 的作业是均分调度还是按优先级调度?)。

**AVPS 需求条款(3D 图形)**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-GFX-8 | VIRTIO-GPU 为可选特性。 |
| AVPS-GFX-9 | 若硬件支持图形虚拟化(按上述通用模型),则 VP **应**以促进未来可移植性的 API 实现;特别是完整驱动栈应力求图形软件尽可能独立编写,使每个 VM 表现得如同拥有自己的专用 GPU。 |


#### 4.4.4 帧缓冲 / 合成(Framebuffer / Composition)虚拟化
**讨论要点**:

+ 帧缓冲处理(最终显示画面的合成)可与 3D 对象计算独立。
+ 基本考量:合成必须由硬件提供(纯软件合成太慢);现代硬件通常都具备; GPU 与显示合成器硬件亦可用于无专用合成支持时的合成工作;每个(逻辑)显示需要一个(逻辑)合成引擎。
+ 合成需求:每个客户端/VM 至少一个帧缓冲;帧缓冲与掩码(mask)描述分离;掩码描述必须由 HV 独立控制;掩码规格(8 位 alpha?1 位?);是否支持嵌套合成(允许 Guest 也使用合成引擎,如视频播放、叠加)。
+ 基本设计(图 4.2):VM1 帧缓冲 + Mask1、VM2 帧缓冲 + Mask2 → 客户端合成→ 系统合成(Z 排序、组合 FB1/FB2) → 显示。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-GFX-10 | 虚拟平台**应**支持将各 VM 的图形输出分离到不同输出,并保证 VM 不能查看或修改其他 VM 的输出(安全/功能安全属性)。(仅在硬件支持多显示输出时适用。) |
| AVPS-GFX-11 | 若只有一个输出,**仍应**能够将多个 VM 之一指派到该显示输出,且"其他 VM 不能读取或修改该输出"的保证仍然适用。 |
| AVPS-GFX-12 | 虚拟平台**应**具备将多个 VM 的图形合成为最终输出的能力。(仅在 SoC 具有相应硬件合成支持时适用。) |
| AVPS-GFX-13 | 虚拟平台**应**实现定义图形组合策略(含掩码)的支持,能力随硬件而定。图像组合能力(简单掩码 / alpha 混合 / 其他)**应**遵循硬件能力。 |


#### 4.4.5 附加输出与安全渲染特性
+ 部分硬件平台包含额外帧缓冲与显示输出特性,通常面向"安全渲染":保证安全关键图形(如仪表盘指示灯)一定被正确显示(或显示失败时一定被察觉并上报)。
+ 实现方式举例:校验和随位图数据流转、在管线末端尽可能靠近显示处校验;或更高级的特性可对比实际输出与预期输出(允许细微差异)。
+ 强烈建议虚拟平台实现支持底层硬件安全特性,但因能力高度依赖硬件,本规范不再给出更细需求。

**AVPS 需求条款**:暂无平台需求;每个产品实现应自行仔细规划该领域需求。

### 4.5 音频
**讨论要点**:

+ VIRTIO 规范自 1.2 起支持音频(_VIRTIO-SND_):定义 Hypervisor 如何向 Guest 报告音频能力(输入/输出即麦克风/扬声器能力、发送音频流支持的数据格式)。
+ 采样数据预期为 PCM 格式,细节包括分辨率(位数)、采样率(帧率)、可用声道数等;多数能力按流(stream)独立定义;一个 VM 可向 Hypervisor 打开多个音频流;一个流可含多个声道(交错数据,按事先约定的格式)。
+ 虚拟声卡定义还支持**控制项(controls)**:设置音量、静音/取消静音、切换虚拟声音设备模式/状态;由独立 virtio 特性位保护。
+ 挑战:实时行为、低传输时延、避免缓冲区欠载;某些安全关键音频功能还需要确定的可靠性;不同关键度的音频需分离(有时通过把提示音预载入媒体硬件、经另一事件接口触发实现)。
+ 状态转换可注入流:Start / Stop / Pause / Unpause(Start 表示从缓冲区开始播放采样;Pause 停在当前位置不重置内部状态,Unpause 可继续)。也可从 Guest 获知虚拟声音设备的缓冲区溢出(独立特性位保护)。
+ 生态现状:Linux 的 VirtIO 声音驱动自 v5.13 可用;音频控制支持 2024 年 2 月合入 Linux 内核 sound-next 分支;QEMU 自 8.2 起有后端实现;必要时可把设备仿真卸载到 Hypervisor 无关的独立进程(_VHOST-DEVICE_,基于 Rust)。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| [PENDING] | 若实现虚拟音频,**必须**按 [VIRTIO-SND] 实现 VIRTIO-sound 标准。(待正式编号;另有多项设置/特性标志待评估哪些在汽车平台上为强制。) |


### 4.6 IOMMU 设备
**讨论要点**:

+ MMU 提供虚拟内存与进程间内存保护;IOMMU 为 CPU 核之外的硬件设备提供类似手段:可做 DMA 的设备能自行访问/修改内存,若由不可信软件(不可信 VM)驱动或设备本身不可信,Hypervisor 需要硬件手段约束设备内存访问;对可能故障/行为异常的设备(固件缺陷、电气毛刺)同样有用。IOMMU 是系统中额外的防护线,对安全相关环境尤其有价值(图 4.3:CPU 经 MMU、设备经 IOMMU 访问主存)。
+ 每个 DMA 设备都需一个 IOMMU 单元过滤其内存访问;包括 PCIe 等集成总线,总线上每个可能分给不同不可信 VM 的设备都需要自己的 IOMMU 单元。
+ 虚拟化感知设备(SR-IOV 的 VF 等)每个 VF 需要一个 IOMMU 单元;不感知虚拟化但要在互不信任 VM 间共享的设备必须由 Hypervisor 多路复用:每次切换 VM 时重编程该设备的 IOMMU 设置并重载设备配置,且可能需调整 VM 调度器,等设备真正完成当前 VM 的工作(内存访问)再切换。该切换实现复杂,建议仅用于粗粒度切换场景,或改为在更高层实现设备复用。
+ 平台必须保证:所有可被通用 CPU 上不可信 VM 配置/控制/编程的设备(协处理器、PCIe 设备、DMA 硬件块等),其访问范围被限制在该 VM 有权访问的内存内。
+ **物理上连接到同一 IOMMU 单元(共享同一 IOMMU 上下文)的多个 DMA 设备****不得**分配给不同 VM;若平台存在此类设备且需直通,只能分配给同一 VM 以避免安全问题。
+ **两阶段 IOMMU / Guest 控制 IOMMU 上下文**:基本实现中 IOMMU 对 Guest 透明,仅由 Hypervisor 控制。但 Guest OS 内核自身也可能想用 IOMMU(如 Arm 的 Renesas IPMMU-VMSA、部分 Arm SMMU 提供两阶段地址翻译:stage-1 在 Guest 中做 VA→IPA,stage-2 在 Hypervisor 中做 IPA→PA)。若两阶段控制寄存器在同一 4K 内存页内,需 Hypervisor 拦截并仿真 Guest 对控制寄存器的访问(防止不可信 Guest 禁用 IOMMU 绕过保护或改用其他 VM 的上下文)。若硬件不支持两阶段或 Hypervisor 无相应仿真支持,可向 Guest 提供完全仿真的(虚拟)IOMMU,经 VIRTIO-IOMMU 协议编程——通常比两阶段仿真更受推荐。
+ 两阶段 IOMMU 的用途:Guest 进一步限制设备访问其内存的更小区域(提高软件健壮性、发现 Guest 系统软件缺陷);用物理分散的内存页为设备提供连续内存;支持地址范围受限的设备(如 64 位 Host 上的 32 位设备)。
+ 本规范范围外:Guest 可编程 IOMMU 用于其他混合实现(如 Kata Containers);嵌套虚拟化亦非必需特性。
+ 结论:AVPS 仅对 Guest 重编程 IOMMU 给出**可选**需求(上述用途主要为开发支持、有其他变通、或为嵌套虚拟化所需)。
+ 部分 SoC 另有内存相关安全/功能安全特性:总线主/从设备(如 AXI 与外围总线上的)可被分配到安全组/功能安全组,控制组间内存访问(如只允许实时 CPU 访问 CAN);未来版本可能进一步描述。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-IOMMU-1 | 虚拟化系统**必须**保护系统免受不可信、故障或存在缺陷的设备,或由不可信 VM 驱动的设备的侵害。 |
| AVPS-IOMMU-2 | Guest 可编程 IOMMU 在本规范中为可选特性。 |
| AVPS-IOMMU-3 | 若虚拟平台实现 Guest 控制 IOMMU,则应:使用 [VIRTIO-IOMMU];或(若硬件支持两阶段 IOMMU)虚拟平台可在 Hypervisor 仿真 IOMMU 控制寄存器访问的前提下提供 Guest 对单独 stage 的编程(若这是保证 VM 间完全隔离、避免干扰所必需的)。 |


> Todo:DSP/协处理器章节可能涉及 IOMMU 的额外需求。
>

### 4.7 USB
**讨论要点**:

+ 行业共识:让多个 OS 实例并发访问 USB 硬件非常困难([VIRTIO] 当前版本未提及 USB)。USB 协议有明确的主机(master)/设备(slave)角色,通信只点对点、从不一对多,讨论虚拟设备时必须明确角色。
+ **虚拟化 USB 主机角色**:并发访问主机控制器需要创建多个映射到单一硬件主机端口的虚拟 USB 设备(可假设连接 USB Hub 以挂接多设备,对设备树做分区/过滤使不同虚拟主机只看到子集)。但 USB 主机/设备设计使多软件栈扮演主机角色极其困难(设备枚举/识别过程不能有多个主控)。目前更多是理论探讨,价值存疑。
+ **虚拟化 USB 设备角色**:其一,实现 USB 设备角色的硬件上运行多 VM——近乎无意义,设备功能最好由一个系统(整合系统中的单个 VM)实现,至多直通;其二,多个(USB 主机角色)VM 并发使用同一个实际 USB 设备硬件——同样受限于枚举/识别的单主控需求,实际应共享的是设备高层功能(文件存储、网络等)而非低层硬件交互,实践中单个 VM 在使用期间独占 USB 设备硬件,不支持并发。
+ **用例与方案**:多 VM 需要访问同一 USB 设备确有场景(如一个 USB 存储向多个子系统提供文件:软件/数据更新文件用于多个 VM、媒体文件由一个 Guest 播放而导航数据在另一个 Guest)。当前决定:Hypervisor 只提供 USB 硬件(主机与设备角色)的直通访问。USB On-The-Go 不在范围内(多数汽车系统只实现主机角色;需要设备角色时必有专用端口与单一 OS 实例)。
+ 通用问题:直通/专用访问是固定(系统定义/编译期/启动期)还是可在运行时经 API 请求?VM 在运行时请求 USB 专用访问(acquire/release 协议交替使用)是潜在改进,选型时应考虑,但带来可靠性与"饿死"风险,仅在策略/安全等考量满足时适用。
+ 向多 VM 暴露文件集合不同部分的现实方案:指定一个 VM 为 USB 主控,经 VM 间通信(如 NFS 等网络文件系统)提供文件系统(或部分)访问。
+ **硬件层面**:与其在 SoC 中为 USB 虚拟化内置特殊特性,不如直接提供更多独立 USB 硬件设备(可直通分配给 VM);并发访问设备问题则由软件方案解决更优。

**AVPS 需求条款**(当前有限,预计未来扩充):

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-USB-1 | Hypervisor **必须**向每个 USB 主机控制器提供静态可配置的直通访问。 |
| AVPS-USB-2 | Hypervisor **可(MAY)**可选地提供 API/协议,允许虚拟机在正常运行期间请求 USB 访问。 |


> **警告**:USB 直通的配置尚未标准化,目前视为专有 API——这是未来的改进方向。  
**Todo**:此处存在未来工作潜力。
>

### 4.8 车载网络
本章涵盖 CAN、FlexRay、LIN、MOST 等传统车载网络/总线(非以太网 TCP/IP 风格网络,后者见"标准网络"章节)。

#### 4.8.1 CAN
+ 相关虚拟化工作已有讨论;Virtio-CAN 将纳入 virtio-1.4 规范(参见[规范 git 提交](https://github.com/oasis-tcs/virtio-spec/commit/07bb9f7f642df2ea9ef93ac3e834077038020a1d))。2021 年 4 月正式 VIRTIO-CAN 提案已发至 VIRTIO 开发邮件列表,值得持续跟踪。
+ 与多数车载网络一样,系统很可能把该通信职责分离到多核 SoC 中专门的独立核或单个 VM,由该单点向其他 VM 转发数据。

**AVPS 需求条款**:暂无(尚无被广泛采纳的标准、上游规范未收录、利益相关方尚未就统一标准达成一致);若 VIRTIO-CAN 获得牵引力,需求可能更新。

#### 4.8.2 本地互联网络(LIN)
+ LIN 是基于标准 UART 硬件实现的串行协议,虚拟化中的标准串口处理方式应已足够;同样可采用"专用核/单 VM 集中转发"模式。对 LIN 总线做专门虚拟化似无必要或暂不值得。欢迎设计提案或实践报告以完善本章。

**AVPS 需求条款**:Todo——引用串行设备相关需求(如有)。

#### 4.8.3 FlexRay
+ 工作组尚未研究 FlexRay™;同样可采用"专用核/单 VM 集中转发"模式;对 FlexRay 总线本身做设备虚拟化似无必要或暂不值得。欢迎设计提案或实践报告。

**AVPS 需求条款**:暂无。

#### 4.8.4 CAN-XL
+ CAN-XL 仍在开发中;欢迎与设计方讨论虚拟化设计应如何参与、AVP 如何支持。

**AVPS 需求条款**:暂无。

#### 4.8.5 MOST
+ 面向媒体的系统传输(MOST)工作组尚未研究;欢迎设计提案或实践报告。

**AVPS 需求条款**:暂无。

### 4.9 看门狗(Watchdog)
**讨论要点**:

+ 看门狗通过需软件周期性复位的计数器监督系统运行;软件未能复位则判定系统故障并采取措施(如重启)。看门狗是安全相关系统的关键部分。
+ 虚拟化环境中,Hypervisor 应能监督 Guest 正常工作:向 VM 提供虚拟看门狗设备,观察 Guest 是否定期更新;未更新则采取适当措施(如重启该 VM)。
+ 实现分两部分:Hypervisor 中的设备 + Guest OS 中的驱动。为减少为 OS 添加/修改驱动的麻烦,宜使用 Guest OS 中已有的看门狗驱动。
+ 幸运的是存在标准看门狗设备:Arm 发布的 **SBSA**(Server Base System Architecture)定义了 Arm 系统通用看门狗,Linux 内核已有驱动,Hypervisor 只需提供符合 SBSA 定义的虚拟通用看门狗设备(设备兼容名 "arm,sbsa-gwdt")。
+ 推荐 Hypervisor **不论硬件架构**均按 SBSA 通用看门狗实现。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-WDG-1 | 平台**必须**实现到硬件看门狗的虚拟硬件接口,遵循 Server Base System Architecture 6.0 [SBSA] 所述通用看门狗。 |


### 4.10 电源与系统管理
**讨论要点**:

+ 任务包括:虚拟平台关机与复位;多核 VM 的核使能/禁用;向 Hypervisor 报告性能需求;虚拟平台挂起到 RAM(Suspend-to-RAM);向 Hypervisor 报告次级/间接外设使用(外设时钟、外设电源域)。
+ Hypervisor 负责保持整个系统安全,必须提供仲裁服务:根据系统与其他 Guest 的整体状态拒绝或接受 Guest 请求;拦截电源管理事件(掉电、用户交互等)并按正确顺序安全转发给相关 Guest。
+ 为促进 VM 跨硬件平台可移植,VM 应尽量使用平台无关 API。
+ **Arm 平台**:存在标准化接口(PSCI:挂起/恢复、核使能/禁用、次级核启动、系统复位/断电、核亲和性与状态;SCMI:OS 无关的系统管理接口——电源域管理、系统组件性能管理、时钟管理、传感器管理、复位域管理),其设计允许 Hypervisor 为 Guest 实现这些接口并为多 Guest 仲裁/管理请求。Arm 平台上的 Hypervisor 应向 Guest 提供虚拟 PSCI 与 SCMI 接口。
+ **x86 平台**:虚拟平台通常暴露遵循 ACPI 的虚拟接口。ACPI、PSCI、SCMI 概念相似,但统一接口目前不现实,故本规范按不同硬件平台分别给出需求;目前仅 Arm 架构有硬性需求,x86-64(Intel/AMD)、RISC-V、MIPS、PowerPC、SH(如 V850 微控制器)等架构还需分析。
+ SCMI over VIRTIO 的定义近期已合入规范开发主线([VIRTIO-SCMI]),未来需求可能引用其作为必需支持。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-POW-1 | Arm 架构上兼容的 Hypervisor 在提供此类特性时,**必须**使用 PSCI 与 SCMI([SCMI])实现相应功能,并满足相应规范:   **必需**:VM-Core 开/关 → Arm PSCI;VM-reset、VM-poweroff → Arm PSCI;Idle/sleep 状态 → Arm PSCI;Suspend-to-RAM → Arm PSCI。   **可选**:CPU 性能管理 → Arm SCMI;时钟、电源域、性能域、复位域 → Arm SCMI。   要求的 PSCI 接口版本:v1.1;要求的 SCMI 接口版本:v2.0 或更高。 |


> Todo:其他 CPU 架构存在未来工作潜力。
>

### 4.11 GPIO
**讨论要点**:

+ GPIO 通常由一组可输入/输出模式的引脚组成(输入模式感知状态、输出模式驱动状态),典型用途:按钮/开关感知、驱动 LED,甚至通信协议。硬件上一组引脚构成一个 GPIO 块,由 GPIO 控制器管理。
+ 虚拟化场景:Guest 可能想控制整个 GPIO 块或单个引脚。整块场景:Hypervisor 直通控制器,Guest 直接用相应驱动。引脚共享场景(单块引脚跨多 Guest 共享、或 Guest 只能访问部分引脚):Hypervisor 必须多路复用该块访问。VIRTIO 中存在 GPIO 设备([VIRTIO-GPIO])与后端([VHOST-DEVICE],基于 Rust),支持把宿主 GPIO 的单个引脚复用到多个 Guest。
+ 不推荐用 GPIO 做时间敏感用途(如"bit-banging"),因为这要求 Guest 的特定调度;此类场景虚拟平台应提供其他合适手段实现被 bit-banging 仿真的功能。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-GPIO-1 | Hypervisor(或等效组件)**应**支持对数字通用 I/O 硬件的可配置直通访问。 |
| AVPS-GPIO-2 | 平台**可(MAY)**通过 [VIRTIO](见 [VIRTIO-GPIO])向虚拟平台提供宿主 GPIO 引脚的多路复用访问。 |


### 4.12 传感器
**讨论要点**:

+ 车上的多数"传感器"与电子设备深度集成或挂接在专用 ECU 上,其数据访问已由 ECU/电子设备提供的协议定义,与虚拟平台标准化无关。
+ 但随 SoC 集成度提高,环境光、温度、压力、加速度、IMU 惯性测量单元(旋转)等传感器常直接集成在 SoC 硅片上(与手机 SoC 相似),成为设备共享设置的候选。
+ **SCMI**(System Control Management Interface)规范定义了访问外设硬件的协议,通常从通用 CPU 核经硬件邮箱与系统控制器(负责时钟树、电源调节等的 M3 核)通信。该协议已定义且适合通信,可复用于访问传感器数据(与传感器位置无关)。SCMI 不规定传输方式(建议硬件邮箱但承认可不同)。
+ 实际传感器硬件访问可由专用协处理器或 Hypervisor 实现处理,经通信协议提供数据;不适合虚拟化的传感器考虑硬件直通。
+ SCMI 协议虽非为虚拟传感器而设计,但描述了灵活且合适的传感器抽象,同样适用于电源管理等控制。实际硬件访问实现按 Arm 的抽象定义卸载到"系统控制处理器"(可为专用核或不是)。
+ 基于 SCMI v3 的 IIO(工业 I/O 子系统)驱动已合入 Linux 内核 5.13([SCMI-IIO])。
+ SCMI 3.0 要求时间戳——对传感器数据至关重要,因此传感器接口要求 SCMI 3.0(而非 2.0)。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-SENS-1 | 对需要虚拟化的传感器,**必须**使用 SCMI 协议从传感器子系统向虚拟机暴露传感器数据。传感器接口要求的 SCMI 版本:3.0 [SCMI3]。 |


### 4.13 摄像头
**讨论要点**:

+ 潜在车内架构:独立摄像头 ECU 经网络与主机通信;主机直接连接摄像头传感器;摄像头纯用于物体识别(无需连接驱动用户可见显示的 ECU)。
+ 集成图像处理器与摄像头专用硅片(亦内置于通用 SoC)将增加,以简化智能物体/障碍识别、多摄像头拼接"鸟瞰图"等高级计算。
+ 现有规范:VIRTIO-video 草案只定义编码器/解码器能力;VIRTIO-media 提案把 Linux V4L2 API 暴露给 Guest(适合网络摄像头类应用)。摄像头问题域很宽,社区未必能以单一方案覆盖从简单网络摄像头到移动设备上复杂计算增强传感器的全部范围。
+ 硬件能力差异:不同摄像头硬件的可独立配置项数量不同,部分设置被迫对所有(或分组)摄像头相同;传感器串行接口带宽可能不同(考虑高低分辨率捕获);硬件控制(分辨率、帧率等)有时按组设置。
+ 所有摄像头传感器通常路由到单一 DMA 引擎,半虚拟化方案需提供缓冲区共享机制(与视频编解码共享方式相同)。
+ 图像处理/拼接通常内置于摄像头设备(或 ECU),不太可能被虚拟硬件/Hypervisor 层修改。
+ 无状态(stateless)摄像头允许重配置到单帧粒度,理论上不同 VM 可在共享同一摄像头时使用不同配置;Hypervisor 应尽可能利用该能力提供最灵活的访问。设备不支持无状态模式时,Hypervisor 可仿真该模式,但按真实硬件对单个传感器配置的限制,一次只允许一个或多个客户端访问。
+ 参考:Xen 的摄像头使用以笔记本/工作站网络摄像头为驱动用例(与汽车多摄像头不同),使用 Xen 专用协议(非 VIRTIO 规定),已被 Xen 与 Linux 内核社区接受;写作时前端驱动已创建但尚未合入主线 Linux。
+ 结论:反对在 Hypervisor 层做摄像头能力的高级仿真;Hypervisor 应限制/协商、最终只允许硬件允许的配置能力。

**AVPS 需求条款**:暂无(Todo——尚未见"VIRTIO-camera"类提案启动;存在未来工作潜力)。

### 4.14 媒体编解码器
**讨论要点**:

+ 本章涵盖压缩媒体格式(音视频)编解码硬件支持设备及 VM 共享这些硬件能力的可能性。
+ **两类接口**:有状态(stateful)——用户无需维护额外信息(如下一步要处理的已编码数据量与格式相关元数据),由硬件与驱动内部处理;无状态(stateless)——每一步处理用户都需维护当前操作状态并按帧提供给设备以推进处理管线。例如解码用例中无状态接口要求用户在软件中做大量码流处理(元数据解析),若实际硬件是有状态的,Hypervisor 侧将没有足够数据执行任何真实操作;反之,半虚拟化多媒体设备实现有状态接口时,无论真实硬件是有状态还是无状态,Hypervisor 侧处理数据与解析都无问题。**因此虚拟设备接口应为有状态**,以便在所有硬件变体上实现。
+ 多个提案已提出但未达成共识(问题域很宽,可能按具体需求采用多种方法):
    - **virtio-video**([v8 提案](https://lists.oasis-open.org/archives/virtio-comment/202306/msg00549.html)):简单的有状态接口设备,较直接地映射到宿主 [V4L2 设备 API](https://www.kernel.org/doc/html/v4.9/media/uapi/v4l/v4l2.html);定义命令-响应集以报告/协商能力、码流格式与各种编解码相关设置;规范草案定义编码器与解码器能力;实际编解码由硬件执行;虚拟平台提供多 Guest 并发或仲裁,Hypervisor 可施加资源约束以便更好地在 VM 间共享。
    - **virtio-media**([GitHub](https://github.com/Gnurou/virtio-media)):将 V4L2 API 直接映射到 VirtIO 规范;未正式提规范,但很可能成为 ChromiumOS 未来的采用方案。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| [PENDING] | 若系统要求视频编解码共享,**必须**按 [VIRTIO-X.X] 中规定的 VIRTIO-video 需求实现。(VIRTIO-video 提案尚未获批,故暂无正式需求,可能在后续版本中加入。) |


### 4.15 加密与安全特性
**讨论要点(总述)**:

+ **加密加速器共享**:Arm 上加密加速器硬件通常仅可从 TrustZone 访问且是有状态的,两者都使共享困难。VIRTIO 中存在加密设备(用于建模密码、哈希、MAC、AEAD 的加密加速器)[VIRTIO-CRYPTO]。
+ **RNG 与熵**:优先 VIRTIO-entropy(Linux 实现中称 virtio-rng),简单且跨平台。有些硬件全系统只有一个 RNG 且在 TrustZone 中,调用 TrustZone API 取值不便但别无选择;可实现 VIRTIO-entropy 变通,也可直接调用 TrustZone。虚拟平台一般应通过 OS 首选接口(Linux 的 /dev/random)提供硬件辅助的高质量随机数发生器;实现应包含避免随机数生成侧信道分析的安全分析。

#### 4.15.1 随机数生成
+ 随机数通常由真随机与伪随机组合实现:伪随机算法在软件中实现;"真"随机值可由外部硬件设备或内置硬件(噪声)设备获取随机种子,再由伪随机算法扩展。VIRTIO 规定了 Guest 可用的熵设备。
+ 为支持物理内存布局随机化(如 Linux 所做),内核在启动极早期(任何 VIRTIO 实现运行之前)就需要高质量随机值:设备树描述该随机值的存放位置或直接给出值;内核以此为种子做伪随机计算,决定虚拟内存布局。
+ 传统上要求"真"随机发生器,但对其相比伪随机是否真改善存在大量争论;特别是有害的是:过多进程"耗尽"真随机发生器导致 PRNG 无法可靠播种,应用实际拿到统计上更不随机的数。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-SEC-1 | 虚拟平台**必须**至少提供一个 Guest 可访问的良好熵源。 |
| AVPS-SEC-2 | 熵源**应**按 [VIRTIO] 第 5.4 章 VIRTIO 熵设备实现;具体而言,要求从 VIRTIO 熵设备实现中收到的内容**应**只包含熵。 |
| AVPS-SEC-3 | 虚拟平台**必须**在启动过程中立即可用、并在硬件设备树中以 kaslr-seed 名称描述的高质量随机数种子([DeviceTree-Chosen])。 |


#### 4.15.2 可信执行环境(TEE)
+ Guest 对 TrustZone 及等效 TEE 的访问是高频需求:遗留系统从原生硬件移植到虚拟平台时,软件不应需要显著修改;访问 TEE 应与原生系统**完全一致**,即使用标准访问方法(通常执行特权 CPU 指令,如 Arm 上 SMC 调用、其他架构等效调用)。x86 系统的另一选项是每 Guest 运行一个 OPTEE 实例。理由:为安全精心打造的实现(如多媒体 DRM)不太可能仅为支持虚拟化而重写。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-SEC-4#1 | 对 TrustZone 及等效功能的访问**必须**与原生系统完全一致地工作,使用标准访问方法(Arm 上 SMC 调用、其他架构上等效机制)。 |


#### 4.15.3 重放保护内存块(RPMB)
+ RPMB 允许系统以认证且抗重放的方式向特定内存区域存储数据:先向设备编程认证密钥,密钥用于对重放保护内存区的读写签名 MAC;eMMC、UFS、NVMe SSD 等多个存储设备通过一个或多个 RPMB 区域提供该特性。
+ 不同 Guest 需要各自唯一的严格单调计数器(多 Guest 共享同一机制会导致计数器一次增加超过 1,违反预期);RPMB 密钥不得与多 Guest 共享;RPMB 设备可能定义最大写块尺寸,大数据块需多次写入,使过程不再原子。安全设置实现目前超出本描述范围,似乎需要建立一个可信实体作为访问"服务器",由它访问共享 RPMB 分区。
+ 多数硬件包含两个独立 RPMB 槽,至少可供两个 VM 直接使用,无需实现共享复杂度。
+ 有的平台提供虚拟化 RPMB 支持,有的则用硬件直通向 TEE 提供 RPMB 功能。
+ VIRTIO-RPMB 规范已纳入 VIRTIO 1.2,并有示例后端;但因需要实现通用 Linux RPMB API(现有 RPMB 实现绑定在底层存储设备节点上),采纳进度放缓。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-SEC-5 | 若平台提供虚拟化重放保护,设备**必须**按 VIRTIO-RPMB 中规定的 RPMB 需求实现。 |


#### 4.15.4 加密加速
+ VIRTIO-crypto 标准似乎最初面向实现加密加速的 PCI 扩展卡,但规范足够通用,可支持未来(SoC)嵌入式硬件。
+ 加速目的可为纯加速(客户端持有密钥)或 HSM 目的(密钥隐藏在硬件内)。
+ 实现考量与 RNG 讨论类似:某些 Arm 硬件仅 TrustZone 内提供且为有状态实现;可通过委托 TrustZone 实现 VIRTIO-crypto,故此类平台也作要求,但应理解该特性可能无法并行访问(某 Guest 请求时设备被占用),完整系统设计必须考虑。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-SEC-6 | 若虚拟平台实现加密加速,则**可(MAY)**按 [VIRTIO] 第 5.9 章实现 VIRTIO-crypto([VIRTIO-CRYPTO])。 |
| 附注 | 若硬件合适,此需求未来可能升级为 MUST;对限于单线程使用或有其他限制的硬件平台仍为可选。届时应规定更精确的 VIRTIO 必需特性位列表。 |


### 4.16 补充虚拟设备类别
> Todo:本规范大量讨论 VIRTIO 设备但未涉及传输(transport);需增加 VIRTIO 传输章节。
>

#### 4.16.1 文本控制台
+ 文本控制台虽很少作为汽车系统正常运行的合适接口,但开发用途预期存在;其虚拟接口由 [VIRTIO] 充分定义。
+ 文本控制台常连接可运行命令的 shell;出于安全原因,生产系统配置中必须能够完全关闭文本控制台。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-CON-1 | 控制台的虚拟接口**必须**按 [VIRTIO] 第 5.3 章实现。 |
| AVPS-CON-2 | 为不阻碍高效开发,文本控制台**应**进一步按操作系统常规标准集成,以便接入任何常规开发流程。 |
| AVPS-CON-3 | 出于安全原因,生产系统配置中文本控制台**必须**能够完全关闭;该配置**必须不得**可从任何 Guest 操作系统内修改。 |
| AVPS-CON-4 | 建议在开发阶段引入并记录技术和/或流程相关对策,确保不会忘记禁用这些控制台。 |


#### 4.16.2 文件系统虚拟化
+ 两类特性:Host 到 VM 的文件系统共享;VM 间共享(可由 Hypervisor 功能促成)。
+ "共享文件夹"或整盘直通式的磁盘访问更多见于桌面虚拟化;嵌入式场景价值有限,但 Host 到 VM 共享在向多 Guest 共享**不可变文件系统**时有用(如容器运行时共享多个文件系统层,宿主可借共享同一只读页减少重复)。
+ 工作组认为多数汽车系统最终产品对 Host-VM 磁盘共享需求不大,但仍总结机会以备不时之需:
    - VIRTIO 简略提及 [9pfs](https://www.researchgate.net/publication/228569314_VirtFS--A_virtualization_aware_File_System_pass-through)(源自 Plan9 的协议,QEMU 在 Xen 与 VirtIO 等传输上有支持但未正式标准化)。
    - NFS、SMB/SAMBA 等更高级网络磁盘协议对 HV-VM 边界过重,但较大 Guest 系统(如完整 Linux)可在 VM 内正常 OS 环境中实现——此时 Hypervisor/虚拟平台无需显式实现。
    - VirtIO 1.2 引入新的文件系统设备(_VIRTIO-FS_):目标"在共享目录树的多个虚拟机之间提供本地文件系统语义",采用 VIRTIO 之上的 FUSE 协议(复用成熟稳定接口、保证多 VM 操作同一文件系统时的预期 POSIX 语义);配合共享内存,宿主可在多 VM 间共享内存缓存数据。
    - 可能的新用例:软件更新(下载在具备网络能力的 VM 中完成,数据交给 HV 后由 HV 负责校验软件真实性并执行实际更新)。
+ 文件系统共享是开放设计选择,VM 与 HV 间数据交换也可用其他专用协议替代。

**AVPS 需求条款**:

| 编号 | 需求内容(译文) |
| --- | --- |
| AVPS-FS-5 | 若实现文件系统虚拟化,则 VIRTIO-FS **必须**是受支持的选项之一。 |


### 4.17 需求编号规则说明
+ 需求 ID 结构:`AVPS-<类标识>-<序号>`。类标识如 NET;序号在类内连续且唯一,从 1 开始;**编号从不复用**(两个不同需求不可能有相同 ID)。
+ 需求被修改(任何修改,含编辑性修改)时,新版本追加 `#<修改号>`,修改号从 1 起,每修改一次加 1。
+ 示例:AVPS-NET-3、AVPS-GEN-10、AVPS-GEN-6#3。

---

## 5. 参考文献
| 标签 | 说明 |
| --- | --- |
| [9PFS] | [9PFS - 虚拟化感知的文件系统直通](https://www.researchgate.net/publication/228569314_VirtFS--A_virtualization_aware_File_System_pass-through) |
| [DeviceTree-Chosen] | 如何从固件向 OS 传递显式数据(如 kaslr-seed):[dt-schema](https://github.com/devicetree-org/dt-schema/blob/main/dtschema/schemas/chosen.yaml)、[Linux 细节](https://elixir.bootlin.com/linux/latest/source/Documentation/devicetree/usage-model.rst) |
| [RFC 2119] | [RFC 2119](https://www.ietf.org/rfc/rfc2119.txt)(规范性关键字) |
| [RPMB] | [OPTEE 描述](https://xen-troops.github.io/papers/optee-virt-rpmb.pdf)、[Linaro 信息](https://lists.linaro.org/pipermail/tee-dev/2020-January/001413.html) |
| [SBSA] | [Server Base System Architecture 7.0](https://developer.arm.com/docs/den0029/latest) |
| [SCMI] | [System Control and Management Interface v2.0 或更高](http://infocenter.arm.com/help/index.jsp?topic=/com.arm.doc.den0056b/index.html)(未特别指明时) |
| [SCMI3] | [System Control and Management Interface v3.0](https://developer.arm.com/documentation/den0056/c/?lang=en) |
| [SCMI-IIO] | [SCMI Linux 内核驱动](https://lwn.net/Articles/844752/) |
| [VHOST-DEVICE] | [基于 Rust 的 vhost-user VirtIO 后端(rust-vmm/vhost-device)](https://github.com/rust-vmm/vhost-device/) |
| [VIRTIO] | [OASIS Virtual I/O Device (VIRTIO) 1.3 版](https://docs.oasis-open.org/VIRTIO/VIRTIO/v1.3/VIRTIO-v1.3.html),Committee Specification 01,2023-10-06 发布 |
| [VIRTIO-CRYPTO] | [OASIS Virtio Crypto 章节](https://docs.oasis-open.org/virtio/virtio/v1.3/csd01/virtio-v1.3-csd01.html#x1-4270009) |
| [VIRTIO-FS] | [OASIS Virtio Filesystem 章节](https://docs.oasis-open.org/virtio/virtio/v1.3/csd01/virtio-v1.3-csd01.html#x1-49600011)、[Virtio FS GitLab](https://VIRTIO-fs.gitlab.io/) |
| [VIRTIO-GPIO] | [OASIS Virtio GPIO 章节](https://docs.oasis-open.org/virtio/virtio/v1.3/csd01/virtio-v1.3-csd01.html#x1-66900018) |
| [VIRTIO-GPU] | [OASIS Virtio GPU 章节](https://docs.oasis-open.org/virtio/virtio/v1.3/csd01/virtio-v1.3-csd01.html#x1-3960007) |
| [VIRTIO-IOMMU] | [OASIS Virtio IOMMU 章节](https://docs.oasis-open.org/virtio/virtio/v1.3/csd01/virtio-v1.3-csd01.html#x1-49600011) |
| [VIRTIO-RPMB] | [OASIS Virtio RPMB 章节](https://docs.oasis-open.org/virtio/virtio/v1.3/csd01/virtio-v1.3-csd01.html#x1-51600012) |
| [VIRTIO-SCMI] | [OASIS Virtio SCMI 章节](https://docs.oasis-open.org/virtio/virtio/v1.3/csd01/virtio-v1.3-csd01.html#x1-53100013) |
| [VIRTIO-SMR] | [OASIS Virtio 共享内存区域(Shared Memory Regions)](https://docs.oasis-open.org/virtio/virtio/v1.3/csd01/virtio-v1.3-csd01.html#x1-10200010) |
| [VIRTIO-SND] | [OASIS Virtio Sound 章节](https://docs.oasis-open.org/virtio/virtio/v1.3/csd01/virtio-v1.3-csd01.html#x1-56700014) |
| [VIRTIO-VIRGL] | [非 OASIS 的 VIRTIO-VIRGL 描述](https://github.com/Keenuts/VIRTIO-GPU-documentation/blob/master/src/VIRTIO-GPU.md) |
| [VIRTIO-VULKAN] | [Freedesktop Vulkan 描述](https://gitlab.freedesktop.org/virgl/virglrenderer/-/milestones/2) |


(VIRTIO 各章节链接均指向 OASIS virtio v1.3 csd01 规范文档。)

---

## 6. 待办事项(Todo)汇总
1. **直通设备的时钟与电源**:多数直通设备仍需时钟/电源管理,需新增章节给出直通设备时钟与电源指导。
2. **网络章节**:改进 VSock 章节并引入/描述 VM 间网络交换;Wi-Fi 章节暂无需求(硬件能力、优选设计、标准定义需进一步调研);TSN 需求待后续版本补充。
3. **车载网络**:跟踪 VIRTIO-CAN 提案进展;LIN 需求引用串行设备需求。
4. **IOMMU**:DSP/协处理器章节可能涉及额外 IOMMU 需求。
5. **USB**:USB 直通配置标准化是未来改进方向。
6. **音频**:音频需求待正式编号与最终确定。
7. **摄像头**:"VIRTIO-camera" 类提案尚未启动,暂无需求。
8. **媒体编解码**:需求待编号与最终确定(VIRTIO-video 未获批)。
9. **安全**:评估 RPMB 章节是否覆盖全部实现复杂度,还是把方案留作未知实现细节。
10. **补充设备**:需增加 VIRTIO 传输(transport)章节。
11. **电源管理**:其他 CPU 架构(x86-64、RISC-V、MIPS、PowerPC、SH 等)的需求尚待分析。

---

## 7. 贡献者指南
+ 所有贡献按 [CC BY 4.0](https://spdx.org/licenses/CC-BY-4.0.html)(署名 4.0 国际)许可证进行,被接受的贡献必须使用同一许可证。(注:该条款是原规范《贡献者指南》对**新贡献**的许可约定,不等于文档本身的许可证;文档整体仍为 CC BY-NC-SA 4.0,翻译/整理版不得自行变更原作品的许可证。)
+ **开发者起源证书(DCO)**:提交贡献前需签署 [DCO V1.1](https://developercertificate.org/),在每个 git commit 消息中加入 `Signed-off-by: 真实姓名 <邮箱>`(必须使用真实姓名,不接受化名或匿名)。
+ **发布**:官方 SOAFEE 发布经官方 SOAFEE GitLab 仓库进行。
+ **开发仓库**:[https://gitlab.com/soafee/hypervisor-wg/avps](https://gitlab.com/soafee/hypervisor-wg/avps),经 pull request 提交,需维护者接受。
+ **沟通**:建议经 GitLab 实例或其他社区约定机制;社区资源详见 [https://soafee.io/](https://soafee.io/)。

---

## 附:需求条款总览(快速索引)
| 类别 | 编号 | 关键内容 |
| --- | --- | --- |
| 启动 | AVPS-GEN-1 | 动态启动协议必须实现 EBBR |
| 启动 | AVPS-GEN-2 | EBBR 可选 ACPI 或 Device Tree |
| 启动 | AVPS-GEN-3 | 静态系统仍应以设备树描述虚拟硬件 |
| 存储 | AVPS-STOR-1~5 | VIRTIO 块设备 + FLUSH/WCE/DISCARD/WRITE_ZEROS |
| 网络 | AVPS-NET-1~7 | VIRTIO-net(MTU/MAC/CTRL_MAC_ADDR)、物理网口直通、MAC 白名单 |
| 网络 | AVPS-NET-8~9 | VM 间网络接口、VIRTIO-vsock |
| 图形 2D | AVPS-GFX-1~7 | VIRTIO-GPU 2D(设备 ID/virtqueue/EDID/配置布局/操作/DMA) |
| 图形 3D | AVPS-GFX-8~9 | VIRTIO-GPU 可选;硬件虚拟化支持时用可移植 API |
| 图形合成 | AVPS-GFX-10~13 | 输出隔离、单输出指派、多 VM 合成、合成策略 |
| IOMMU | AVPS-IOMMU-1~3 | 系统防护;Guest 可编程 IOMMU 可选;VIRTIO-IOMMU 或两阶段 |
| USB | AVPS-USB-1~2 | 主机控制器静态直通;运行时资源请求 API 可选 |
| 看门狗 | AVPS-WDG-1 | 按 SBSA 通用看门狗(arm,sbsa-gwdt) |
| 电源 | AVPS-POW-1 | Arm 上 PSCI v1.1 + SCMI v2.0+ |
| GPIO | AVPS-GPIO-1~2 | GPIO 直通;VIRTIO-GPIO 复用可选 |
| 传感器 | AVPS-SENS-1 | SCMI 3.0 |
| 安全 | AVPS-SEC-1~3 | 熵源(至少一个、VIRTIO entropy)、kaslr-seed 种子 |
| 安全 | AVPS-SEC-4 | TEE 访问与原生完全一致(SMC 调用) |
| 安全 | AVPS-SEC-5~6 | VIRTIO-RPMB;VIRTIO-crypto 可选 |
| 控制台 | AVPS-CON-1~4 | VIRTIO 5.3;按 OS 标准集成;生产可关闭且 Guest 不可改 |
| 文件系统 | AVPS-FS-5 | VIRTIO-FS 为必选之一 |


**需求总数统计**:含正式编号条款约 46 条(AVPS-GEN 3 + STOR 5 + NET 9 + GFX 13 + IOMMU 3 + USB 2 + WDG 1 + POW 1 + GPIO 2 + SENS 1 + SEC 6 + CON 4 + FS 1);另有 [PENDING] 待定条款 2 条(音频、媒体编解码);Wi-Fi、TSN、CAN、LIN、FlexRay、CAN-XL、MOST、摄像头等章节暂无需求。

