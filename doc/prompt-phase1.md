<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# Phase 1 任务提示词（prompt-phase1.md）
> 使用方式：将本文件内容（不含本行说明）粘贴到新会话中，作为生成 Phase 1 QEMU 多核参考形态的任务说明。项目背景与决策见同目录
[project-vision.md](./project-vision.md) 与
[architecture-decisions.md](./architecture-decisions.md)；Phase 0 现状以本仓库代码与
[NOTES.md](../NOTES.md) 为准，认证子集口径见
[ferrocene-certified-subset.md](./ferrocene-certified-subset.md)。Phase 1 工作量预期 2 人 × 4–6 个月，本文件按 M1–M5 五个里程碑组织，每个里程碑可独立会话执行（粘贴对应章节）。
>

---

## Agent 执行约定（每个会话开始时执行）
1. **先读材料**：本文件对应里程碑章节；[project-vision.md](./project-vision.md)、[architecture-decisions.md](./architecture-decisions.md)、[NOTES.md](../NOTES.md)、[README.md](../README.md)、[requirements.md](./requirements.md)、[ferrocene-certified-subset.md](./ferrocene-certified-subset.md)；[review/open-items.md](../../review/open-items.md)、[review/method/code-review-strategy.md](../../review/method/code-review-strategy.md)；AVPS 条款见本地 [automotive-virtual-platform-specification-zh.md](../../references/automotive-virtual-platform-specification-zh.md)（独立 `docs` 仓库为正本，本地整理版用于离线核对）。若这些材料互相冲突，停止并提问，不得自行选边。
2. **先跑基线**：在改动前运行 `make build`、`make test-run`、`make test-inject`、`cargo test -p murus-hv-core`、`cargo clippy --target aarch64-unknown-none --workspace --lib --bins -- -D warnings`、`tools/fp-audit.sh`、`python3 tools/unsafe_check.py`、`cargo deny check`、`python3 -m reuse lint`，记录结果；基线不绿则不进入实现，先报告。
3. **一次一个工作包**：只做当前里程碑/工作包列出的内容；不得顺手修改无关 ADR、guest 镜像、平台 crate 或 CI。需要跨出范围时先提问。
4. **停止条件**：遇到与 ADR/SA 冲突、缺少 guest 镜像/工具链、SMMU 窗口无法证明、QEMU 实测与文档不符、需要新增 hypercall 或远端仓库操作时，停止并报告；不要猜测或伪造证据。
5. **交付报告**：写明工作包、改动文件、运行的命令与结果、验收证据/日志路径、与计划的偏差、未解决项和下一步；不要把“已设计”写成“已验证”。
6. **提交粒度**：一个 git commit 只对应一项独立的修改（一个工作包或一个明确理由）；不要把无关改动、纯格式化或顺手修复混入同一提交，本地可连续提交；
7. **推送节奏**：push 不要求每次 commit 后执行，只在需要 GitHub CI 验证、重大节点完成等场景统一推送；创建组织/仓库、git push、修改远端配置仍须用户明确授权。push 前报告分支、远端与待推送 commits；没有凭据或授权时报告阻塞，不反复尝试。

## 已确认的启动决策（2026-12-19）
以下为 Phase 1 的固定决策，后续里程碑不得重新争论；若实现中发现不可行，按“停止条件”升级，而不是静默改变。

| 决策 | 已确认内容 |
| --- | --- |
| 里程碑 | M1 配置驱动多 VM → M2 SMP+vGIC/vTimer → M3 Linux guest+virtio+服务 VM 基础 → M4 服务 VM PCIe+SMMU 五步 → M5 4-VM+TDM+platform trait 冻结；M3 依赖 M1+M2，M4 依赖 M3，M5 依赖 M4 |
| VM 角色 | M1/M2：仪表 stub + ADAS stub + 服务 VM stub；M3：仪表 stub + ADAS Linux 替代 + 服务 VM Linux 基础；M4：保持 3 VM，接入服务 VM 宿主 PCIe/SMMU；M5：加入 Android Linux 替代，成为 4 VM；服务 VM、ADAS、Android 均使用 Linux 替代镜像，开发机不要求 Android 构建环境或真实 Android 用户态；4-VM 参考表的 VM/vCPU/pCPU 绑定为固定基线，RAM 数值可在 2GB 总预算内微调 |
| 仓库命名 | 仓库名不加 `murus-` 前缀：`murus`、`review`、`guests`、`service-vm`、`manifest`、`docs`；GitHub 组织 `MurusHV`、Gitee 组织 `murus`；Cargo package 名仍可用 `murus-*`，但“仓库名 ≠ crate 名” |
| 依赖政策 | 运行时 crate（hv-core、platform-qemu-virt、guest-stub 等）不引入第三方依赖；host 构建工具（配置解析/CRC/DTB 生成等）允许使用经审计、锁定版本、许可证合规的依赖；运行时只接收构建期生成的 const 数据 |
| SMMU 窗口 | M4 服务 VM 先运行无中断的 EL1 配置 shim（no_std、单线程、IRQ 屏蔽、无调度），只搬运静态 SMMU 配置；shim 报告完成后核心审计并锁定，之后才加载/切换到 Linux 服务 VM、映射 PCIe ECAM/MMIO 并启用设备 |
| TDM 格式 | 每个分时 pCPU 一个 `period_us`，`slots` 为有序的 `{vm, vcpu, budget_us}`；`sum(budget_us) <= period_us`，剩余时间内核 idle；安全 vCPU 不得出现在 slots；槽位不重叠、vm/vcpu 必须存在；M1 验证器与 M5 测量共用此格式 |

## 任务
在 Phase 0 单核双 VM 机制原型的基础上，把 Murus 推进到 **QEMU 多核 4-VM 参考形态**（按 RK3588S 8 核预算映射到 QEMU 4 核，见
[project-vision.md](./project-vision.md) 4-VM 参考配置表）：

1. **配置驱动内核**：声明式配置格式 + 配置验证器 v1（ADR-002 三件套），把 Phase 0 硬编码的分区/VM/调度改为配置驱动；
2. **SMP**：QEMU `-smp 4`，QEMU PSCI（SMC conduit）启动 secondary、对 guest 提供 PSCI 模拟、每核 GIC、每核调度、固定 vCPU↔pCPU 绑定；
3. **vGIC/vTimer**：guest 虚拟中断投递（ICH_* LR 注入、维护中断、溢出排队）与虚拟定时器；
4. **virtio 转发链**：guest 前端 → 核心最小转发（只读映射 + 写 trap）→ Linux 服务 VM 后端，Phase 1 设备子集 blk/net/vsock（AVPS 条款）；
5. **SMMU program-then-lock 原型**（ADR-003）：在 QEMU SMMUv3 模型上按「映射→配置→全量审计→枚举验证→锁定」执行完整五步；服务 VM 的 NIC/blk/vsock 宿主后端经 PCIe 设备置于 SMMU 后；
6. **QM 边缘超配验证**：5 vCPU on 4 核的 TDM 预算正确性 + Linux guest 抖动测量；
7. **platform trait 最小集 Phase 1 末冻结**（ADR-002）。

## 必须遵守的既定决策（摘自 ADR）
1. 静态分区分离内核 + **固定时间预算表（TDM budget table）**：每个 vCPU 的时间预算在启动配置中静态确定、运行期不可变；1:1 绑定（vCPU↔物理核独占）为生产常态；超配时**仅 QM vCPU（Android 的 2 个 vCPU）参与固定时间片分时，安全 vCPU（仪表/ADAS）永不参与分时**——这是免干扰论证的硬性前提（ADR-001）；
2. 平台适配三件套：声明式配置 + 每 SoC 一个 platform crate + 配置验证器；platform crate 只依赖 hv-core 公开导出的最小 trait 集与配置类型，**不得反向依赖核心内部类型**；trait 最小集在 Phase 1 结束时首次冻结并记录版本（ADR-002）；
3. SMMU 编程责任归特权服务 VM，program-then-lock 五步（映射→配置→全量审计→枚举验证→锁定）；**Phase 1 在 QEMU 按服务 VM 方案执行完整五步（枚举限于 QEMU 可见通道），Phase 2 真板攻击面分析后最终裁决**，保留核心所有权回退；核心不含 SMMU 驱动，只保留 MMIO 映射控制 + 全量审计算法（ADR-003）；
4. virtio-mmio 三角色：guest 前端（标准生态驱动）/ 核心最小转发（**寄存器页以只读方式映射进 guest stage-2，guest 写触发 stage-2 permission fault 由 EL2 转发服务 VM；virtqueue 共享内存读写直通；doorbell 写天然走 trap；核心不解析 virtio 语义**）/ 服务 VM 后端（Linux 的 vhost/QEMU/crosvm 生态）；服务 VM 自身的宿主访问设备（NIC/blk/vsock 后端）使用 PCIe 设备并置于 SMMUv3 后，guest 前端仍是 virtio-mmio；virtio 后端只服务 QM guest 与安全 guest 的 QM 部分，安全 guest 的安全设备必须走 SMMU 直通（ADR-004）；
5. Rust no_std、**禁用 alloc**（全部内存静态分配/池化）、panic=abort + 记录状态进入安全态、unsafe 圈禁于 arch/platform 模块且 `deny(unsafe_op_in_unsafe_fn)`、从第一天遵守 Ferrocene 语言子集（ADR-005）；
6. 不做动态调度/overcommit/live migration/多核负载均衡/x86；hypercall 面保持 capability 风格最小集，**任何新增 hypercall 必须带 capability、调用者、失败语义、证据 ID 四要素**；恢复与更新限定静态预配置 + 整体切换 + 快速重启（ADR-008）；
7. 每 VM 独立启动配置 + 并行启动能力，VM 启动不得串行经过特权 VM（ADR-010）；
8. QEMU 先行：Phase 1 全部验证在 QEMU virt 上完成，真板（RK3588S）留 Phase 2；ADAS/Android 位置用 Linux 实例占位（保持 vCPU 数/内存/绑定方式不变），性能与抖动数字标注「占位 guest 测得」（ADR-007 + project-vision）；
9. 工具链锁定 rustc 1.99.1（仓库根 `rust-toolchain.toml` 已锁）、目标 `aarch64-unknown-none`、`fp-audit` 硬门禁保持（hypervisor 自身 0 条 FP/SIMD/SVE 指令）；Ferrocene-ready 标注（crate 根 `cfg_attr` + `build.rs` 探测）保持；认证构建仍不在本项目 CI（见
[ferrocene-certified-subset.md](./ferrocene-certified-subset.md) §7）；
10. 代码注释与标识符用英文；文档用中文或中英双语；需求 doc-comment 四要素与状态机、E1 覆盖表、unsafe 落点清单等 Phase 0 门禁约定全部延续（
[requirements.md](./requirements.md)）；

## Phase 0 现状与 Phase 1 必须处理的遗留项
Phase 0 已交付（详见
[README.md](../README.md)）：EL2 启动自检、stage-2（4KB 颗粒、32 位 IPA、2 级 walk、2MB block）、双 stub VM 轮转、最小 GICv3（物理侧、单核）、`CNTHP` 1ms 时间片、hypercall 桩、IPC 内存布局桩、CI 与 fp-audit 等门禁。


[NOTES.md](../NOTES.md) §4 列出 9 项 Phase 1 待修项，本阶段全部处理，映射如下（里程碑划分见下节）：

| 遗留项 | 处理里程碑 |
| --- | --- |
| 1. guest FP/SIMD 上下文缺失 | M1 |
| 2. vGIC/vTimer 整体缺失 | M2 |
| 3. stage-2 只有 2MB block、无细粒度/MMIO 映射 | M1 + M3 |
| 4. 多核 SMP（GIC 只初始化 CPU0） | M2 |
| 5. EL2 嵌套 trap（trap 中再 trap）未处理 | M2 |
| 6. guest 访问 `ICC_*` 的 trap 策略（`ICH_HCR_EL2`） | M2 |
| 7. 定时器虚拟化模型未定稿（offset vs 重装 CVAL） | M2 |
| 8. semihosting 退出是调试机制，无生产关机/复位路径 | M1 |
| 9. guest 镜像格式与加载校验未定稿 | M1 |


另：review 台账不排期项「3 VM 编译期实验」（
[open-items.md](../../review/open-items.md) §3）在 M1 的配置驱动下自然解决（VM 数量由配置定义，不再硬编码两个）。

## 里程碑划分（M1–M5）
每个里程碑结束时必须保持：CI 全绿 + QEMU 可交互运行 + 确定性测试退出（`TEST PASS`）+ 该里程碑验收项通过。按 M1→M2→M3→M4→M5 顺序推进；M3 依赖 M1+M2 全部完成（配置与虚拟中断缺一不可），M4 依赖 M3，M5 依赖 M4。

| 里程碑 | 内容 | 主要验收 |
| --- | --- | --- |
| M1 配置驱动多 VM 内核 | 声明式配置 + 验证器 v1；分区/VM/中断由配置驱动（Phase 1 先落 3 个 stub VM：仪表/ADAS/服务；4-VM 基线在 M5 加入 Android Linux 替代）；stage-2 细粒度映射（4KB Level-3、Device-nGnRnE MMIO 区）；guest 镜像格式定稿（magic/对齐/大小上限/校验）；per-VM 虚拟 UART 与日志路由；FP/SIMD 上下文保存恢复；真实复位/关机路径（semihosting 仅留 CI）；TDM 预算表最小格式定稿 | 验证器拒绝非法配置样例集（含 TDM 格式/预算非法，进 CI）；≥3 VM 配置跑通（每 VM 有独立虚拟 UART，共享后端输出可按 VM 标签区分）；现有 stub 门禁全绿 |
| M2 SMP + vGIC/vTimer | QEMU `-smp 4`；QEMU PSCI（SMC）启动 secondary + 对 guest 的 PSCI 模拟（HVC/SMC 陷阱）；每核 GIC redistributor + 每核调度；vGICv3（ICH_* LR 注入、维护中断、溢出排队）；虚拟定时器（CNTVOFF 或 CVAL 重写，二选一论证）；嵌套 trap 栈策略 | 多核多 VM 并行轮转；guest 收到虚拟定时器中断且无栈重入问题；维护中断路径故障注入通过 |
| M3 Linux guest + virtio 转发链 + 服务 VM 基础 | 仪表 stub + ADAS Linux 替代 + 服务 VM Linux 基础；Linux guest 引导（DT、initramfs）；virtio-mmio 转发链（blk/net/vsock）；服务 VM 宿主 PCIe/SMMU 不在本里程碑：blk 用 RAM 盘，net/vsock 先走服务 VM 内部回环/文件后端；服务 VM 自有 rootfs 构建纳入 `guests`/`service-vm` | guest 经 virtio-blk 挂载 RAM 盘根文件系统；guest↔服务 VM 的 net/vsock 请求到达内部后端；服务 VM 停机故障注入有确定失败语义；不要求外部网络/宿主 vsock；SA-004-1/2/3 验证 |
| M4 服务 VM 宿主 PCIe 设备与 SMMU program-then-lock | 服务 VM Linux（M3 基础）接入宿主 PCIe 设备（NIC/blk/vsock 后端置于 SMMUv3 后）；两阶段启动：先无中断 EL1 配置 shim，后 Linux；SMMU 完整五步（QEMU 级枚举）+ SA-003-1/2/3、SA-004-1/2/3 验证 | 宿主 PCIe 设备端到端：guest virtio-net 外部连通、vsock 与宿主通信、blk 经宿主后端；SMMU 五步验证记录齐备；锁定后写 fault；shim→Linux 切换顺序与窗口证据 |
| M5 4-VM 参考配置与 TDM 边缘超配 | 加入 Android Linux 替代，成为 4 VM；TDM 预算执行与边缘超配（5 vCPU on 4 核）抖动测量；platform trait 冻结定稿 | 4-VM 跑通 + 边缘超配测量报告 + TDM 预算符合性 + platform trait 冻结记录 |


## 技术要求
### 构建与运行环境
+ 沿用 Phase 0：rustc 1.99.1（`rust-toolchain.toml` 已锁）、`aarch64-unknown-none`、`qemu-system-aarch64`、Makefile 目标 `make build/run/test/debug/test-run/test-inject`；
+ QEMU 新参数：M2 起 `-smp 4`；M4 起在 `-machine virt,virtualization=on,gic-version=3` 基础上加 `iommu=smmuv3`，并为服务 VM 提供 PCIe 宿主设备（NIC/blk/vsock 后端）；
+ 内存：RAM 仍 2GB（`0x40000000` 起），4-VM 分区由配置定义（参考配置见 M5 节），`tools/ram_mib.sh` 单一真值机制延续；
+ CI 验收环境以 Linux（Ubuntu CI runner）为准；本机环境差异（QEMU 路径、gdb-multiarch 等）按 Phase 0 Makefile 的绝对路径探测模式处理；**CI 必须固定 QEMU 版本或使用固定版本的容器镜像**，PR 跑快速门禁、nightly 跑全量（含 Linux guest 启动与 TDM 长测），并在报告中记录 QEMU/宿主版本；
+ QEMU 为纯 TCG 软件模拟（Intel Mac 无 aarch64 硬件加速，MTTCG 多线程模拟为默认）：`-smp 4` 在双核宿主机上可行但整体偏慢（Linux guest 启动以分钟计），CI 超时与 TDM/抖动测量的数值预期按 TCG 环境校准、测量报告标注宿主环境；服务 VM 的 ~1s 启动预算是 Phase 2 真板目标，QEMU TCG 下只记录实测值，不作为硬性验收门槛；**Phase 1 只需 4 核**——8 核是 RK3588S 真板形态（Phase 2），不在 QEMU 模拟；
+ guest 侧构建（Linux 内核、busybox、initramfs）统一在 Linux 环境完成（CI runner 或容器），macOS 开发机只消费构建产物；
+ **依赖政策**：运行时 crate（hv-core、platform-qemu-virt、guest-stub 等）不引入第三方依赖；host 构建工具（配置解析/CRC/DTB 生成等）允许使用经审计、锁定版本、许可证合规的依赖，必须锁定 `Cargo.lock`、纳入许可证/来源清单；运行时只接收构建期生成的 const 数据。

### 声明式配置与配置验证器 v1（M1）
+ 格式：自定义文本格式（推荐 TOML 或等价的可哈希、可 diff 格式；DT 不强制，但 M3 需按配置生成 guest DTB）；配置解析/DTB 生成在 host 构建工具完成，构建期编译进镜像（const 数据），运行时核心不引入 TOML/DTB 解析依赖；启动日志打印配置哈希；
+ 配置内容（最小集）：VM 清单（vCPU 数、pCPU 绑定、内存分区、stage-2 属性）、中断路由（SPI→vCPU/核）、virtio 设备清单（寄存器页地址、virtqueue 共享区、doorbell）、TDM 预算表、直通 MMIO 区间、启动组（并行启动分组，ADR-010）；
+ 验证器 v1：构建期/启动期校验全部合法性——分区互不重叠且对齐、不越 RAM、寄存器页与 RAM/其他设备不重叠、pCPU 绑定唯一、TDM 预算表合法（见下方最小格式；安全 vCPU 永不参与分时）、中断路由无冲突、guest 镜像大小/对齐符合定稿格式；能编译期查的用 const 断言；**非法配置必须启动即失败并给出可定位的错误码，不得部分启动**；
+ 负向测试进 CI：构造一组非法配置样例（重叠分区、越界、非法绑定、安全 vCPU 分时、TDM 预算超 period、镜像超限等），断言验证器逐一拒绝；
+ 范围收窄：Phase 0 的「VM 数 = 2」硬编码与调度器单例全部配置化；VM 数 ≥3 的配置通过 CI 测试。

**TDM 预算表最小格式（M1 定稿，M1 验证器与 M5 测量共用）**：

```toml
[[tdm.pcpu]]
pcpu = 3
period_us = 10000
slots = [
  { vm = "android", vcpu = 0, budget_us = 5000 },
  { vm = "android", vcpu = 1, budget_us = 5000 },
]
```

约束：每个分时 pCPU 一个 `period_us`；`slots` 按调度顺序排列，每项为 `{vm, vcpu, budget_us}`；`sum(budget_us) <= period_us`，剩余时间内核 idle；安全 vCPU 不得出现在 `slots`；槽位不重叠、引用的 vm/vcpu 必须存在；同一个 vCPU 最多出现在一个槽位。M1 可先用测试夹具验证格式，M5 的 4-VM 参考配置必须满足该格式。

### guest 镜像格式与加载校验（M1）
+ 定稿镜像格式：magic 头（防误载）、版本号、对齐要求、大小上限、内容校验（CRC-32 或等价的无密钥哈希）；加载时校验失败 = 该 VM 配置错误 → 启动失败（走验证器错误码路径）；
+ 支持两类 guest 载荷：bare-metal EL1 镜像（现有 stub 模式）与 Linux kernel `Image`（+ 可选 initramfs 载荷；DT 由 hypervisor 按配置生成，见 M3）；
+ guest 入口约定：EL1、stage-2 已就绪、`x0` = DTB 地址（Linux）或分区描述（stub）、各自分区内的计数器/日志区沿用 Phase 0 观察机制。

### guest 内核、根文件系统与第三方组件仓库（M1 起）
+ guest 内核版本：所有 Linux guest 统一用 mainline LTS（2026-12 时点取最新 LTS **6.18 系**，备选 6.12 系——两者 EOL 均为 2028-12；**选定后即锁定、暂不跟随上游演进**），共用同一镜像与 defconfig（Android 位置仅 vCPU 数不同）；`virtio-mmio` 驱动 5.10 与 6.x 均内建，无需内核补丁即可驱动 Phase 1 设备；
+ RK3588S 的 5.10 vendor BSP 内核留 Phase 2 真板（Rockchip BSP 与 mainline 分叉属预期，Phase 1 测的是 hypervisor 机制、不依赖 guest 内核版本）；如需提前磨合，M5 可选做一次 5.10 镜像的兼容冒烟（非硬性验收）；
+ 服务 VM 根文件系统：busybox + musl、无 systemd，initramfs 形态；构建脚本化并纳入 `guests` 仓库；
+ 第三方组件仓库（许可边界，ADR-011 决策 4）：Linux 内核（GPL-2.0-only）与 busybox（GPL-2.0）**不得混入 Apache-2.0 的 murus 仓库**；**GitHub 组织 `MurusHV`、Gitee 组织 `murus`，双平台同步托管**，组织下仓库名不加 `murus-` 前缀（仅核心仓叫 `murus`）：`murus`、`review`、`guests`、`service-vm`、`manifest`、`docs`（CC BY-NC-SA 材料）；Cargo package 名仍可用 `murus-*`，但“仓库名 ≠ crate 名”；每仓库 `origin` 配置多 pushurl（`git remote set-url --add --push origin <另一平台 URL>`），一次 `git push origin --follow-tags` 同时推两边，推送后对**两个远端**都执行 `git ls-remote` 验证分支与 tag 到达；国内日常拉取走 Gitee，GitHub 作镜像与海外可达性兜底；
+ Linux 内核**不建 git 仓库**（Gitee 各档位单仓上限 ≤3GB、装不下完整历史 2.4–4.6GB，且本项目对内核修改少、暂不跟随版本演进）：锁定版本以 **tarball 形式**管理——构建脚本记录下载地址（kernel.org 或国内镜像如 TUNA/USTC）+ SHA-256 + 对应上游 tag（provenance 三要素），开发机/CI 用同一缓存；本工作区与 `murus/` 同级的 `tarball/` 目录已存放 `linux-6.18.68.tar.xz`（对应 Linux 6.18.68；其他需要下载的代码 tarball 也统一放在这里，构建前优先校验复用）；内核修改以 patch 文件序列 + defconfig 文本放 `guests` 仓库（git 跟踪、带序号与说明、构建时按序 apply，构建产物 kernel Image/initramfs 以哈希校验引用）；**切换 fork 模型的触发条件**：patch 数量显著增多（约 >5）或开始跟随上游版本时再评估——shallow fork 可双平台各放一份（Gitee 500MB 仅容 shallow、贴边），完整历史 fork 只能 GitHub 单边托管；
+ busybox：与内核同模型、**不 fork**（预期零源码修改、仅 `.config` 定制）：官方 release tarball + SHA-256 + 自维护 defconfig 放 `service-vm` 仓库，构建时解压、应用配置；服务 VM 的自有代码（initramfs 清单、后端进程）与镜像组装脚本放 `guests`/`service-vm`（Apache-2.0）；
+ repo manifest：`manifest` 仓库 `default.xml` 统一管理各 git 仓库与 revision（`upstream` 属性标记 fork 基线），里程碑打 tag 锁定，`repo init -u` + `repo sync` 复现完整工作区（开发机/CI 同源）；manifest 声明 gitee 与 github 两个 `<remote>`、默认 fetch 走 Gitee（GitHub 作备选镜像）；内核 tarball 由 `guests` 构建脚本按 SHA-256 拉取校验、不进入 manifest；
+ 建 fork 的统一判据：只有预期源码修改显著（patch 数量 >5）的组件才建 fork 仓库（双平台同步推送）；仅定制配置的组件一律 tarball + SHA-256 + 配置/patch 队列。Zephyr/U-Boot/TF-A（Phase 2 引入）按同一判据处理；体积约束仍适用（完整历史 fork 只能 GitHub 单边托管，Gitee 各档位放不下）。
+ 仪表 VM（Phase 1）：继续用 EL1 bare-metal stub，**不引入 Zephyr**——仪表 OS 选型是 Phase 2 定案项（ADR-010，候选含 Zephyr+LVGL，决策点取决于 SoC 厂商安全显示 SDK）。

### per-VM 虚拟 UART 与日志路由（M1 起步，M3 完善）
+ 虚拟 UART：hypervisor 为每个 VM 提供一个虚拟 PL011（MMIO trap 模拟，与 vGIC distributor 模拟同模式），最小语义即可（TX 为主 + 控制寄存器最小集）；guest 的 DT `stdout-path` 指向它（Linux guest 用 `earlycon`/`ttyAMA` 输出）；每个 VM 的虚拟 UART 实例由配置声明；
+ **2026-12-21 Phase 1 收尾补充（用户要求，ADR-015）**：`make console` 必须提供可交互的 Linux VM 串口控制台；平台接口提供字节输入/输出，EL2 对 UART1 做焦点/日志暂停 mux，`m3-console.toml` 启用，测试配置保持 raw stdio。
+ QEMU 后端路由：platform crate 把虚拟 UART 接到 QEMU chardev。Phase 1 采用共享后端：hypervisor 自身日志 → UART0/stdio；所有 VM 的虚拟 UART 汇聚到 UART1 的同一个 chardev，输出前加配置声明的 VM 标签；每个 guest 仍拥有独立虚拟 PL011，互不串扰。QEMU virt 只提供 1–2 个 PL011 后端（第二个需显式设置 chardev），因此不要求“每 VM 一个独立 TCP server 端口”；每 VM 独立 TCP/多路复用是后续扩展，不是 Phase 1 验收项；
+ 生产形态方向（Phase 2 真板，Phase 1 只预留接口）：真板通常只有一个调试 UART（甚至无引出）——每 VM 日志写入 hypervisor 侧环形缓冲（静态分配、固定大小、带时间戳），服务 VM 经 vsock/virtio-console 聚合落盘（日志是 QM 活动，不进安全路径）；单物理 UART 上做 mux 协议（escape 序列切换焦点 VM）；**安全 VM 的日志采集不依赖服务 VM 存活**（环形缓冲直写，服务 VM 只负责搬运）；
+ 观察机制升级：Phase 0 的「guest 经计数器区域体现输出」被虚拟 UART 取代（guest-stub 升级为串口输出 + 虚拟中断处理）。

### FP/SIMD 上下文与复位/关机路径（M1）
+ guest FP 状态：上下文切换保存/恢复 `FPCR/FPSR/V0–V31`（每 VM 独立）；或 `CPTR_EL2.TFP` 懒保存策略，二选一并说明理由（TFP 策略下首次访问 trap 的开销要实测记录）；
+ 不得谎报 ID 寄存器：guest 看到的 `ID_AA64PFR0_EL1` FP 位与所选策略一致；SVE 按需屏蔽：由 `CPTR_EL2` 的 SVE trap 位（`TZ`/`ZEN`，取决于 VHE）和/或 ID 寄存器报告无 SVE 实现，不能把 guest 可改的 `CPACR_EL1.ZEN` 当作唯一手段；fp-audit 门禁保持 0 命中（hypervisor 自身仍一条 FP/SIMD 都不执行）；
+ AOU-007（guest 不用 FP）在 M1 验收后标记 retired，由新的 FP 上下文需求取代（`aou-assumptions.md` 状态机）；
+ 复位/关机路径：guest 级 `PSCI SYSTEM_OFF/RESET`（M2 实现 PSCI 模拟后接入）→ 该 VM 分区复位重建（其他 VM 不受影响，ADR-008）；hypervisor 级关机/复位提供确定路径（退出码区分正常/异常）；**semihosting 仅保留给 CI 的确定性 **`TEST PASS`** 退出**（NOTES §4 第 8 项）。

### SMP（M2）
+ QEMU `-smp 4`：QEMU virt 在 `virtualization=on` 下选择 SMC 作为 PSCI conduit，并把非 primary 核置为 `start-powered-off`；primary（`MPIDR_EL1.Aff0=0`）在 EL2 初始化完成后通过 SMC 调用 QEMU PSCI `CPU_ON` 依次启动 secondary。secondary 经同一 ELF 入口进入 hypervisor 的 spin pen 等待配置派发；不能假设所有核上电后自动执行。入口分流要在设栈之后进行（沿用 Phase 0「栈先于自检」的教训）；
+ 每核初始化：EL2 栈、`VBAR_EL2`、`ICC_SRE_EL2`、GIC redistributor（QEMU 每核帧地址 = GICR 基址 + 核号 × 0x20000）、`CNTHP` PPI、`SCTLR_EL2`（沿用 Phase 0 显式清零约定）；
+ PSCI 模拟（对 guest）：HVC 通道的 PSCI v1.x 最小集——`PSCI_VERSION`、`PSCI_FEATURES`、`CPU_ON`、`CPU_OFF`、`AFFINITY_INFO`、`SYSTEM_OFF`、`SYSTEM_RESET`（`CPU_SUSPEND` 可返回 `NOT_SUPPORTED`）；SMC 通道经 `HCR_EL2.TSC` 陷阱转发到同一实现；每个 hypercall 按 ADR-008 四要素登记；QEMU 给 hypervisor 的 SMC PSCI 与 hypervisor 给 guest 的 PSCI 是两个层次，不能混用；
+ 每核调度器：调度状态每核独立（当前 VM、TDM 预算、切换计数）；跨核共享状态最小化并显式论证（全局只读配置、每核可写区）；stage-2 修改后的 TLB 失效用 `TLBI VMALLS12E1`（inner shareable）+ 必要时跨核同步；
+ SPI 路由：`GICD_IROUTER` 按配置把 SPI（virtio doorbell 等）路由到目标核；PPI 每核独立；核间通知（如需）用 SGI，固定绑定下优先避免跨核消息。

### vGIC / vTimer（M2）
+ vGICv3 最小实现（GICv3 架构硬件辅助路线）：
    - CPU interface 虚拟化：`ICH_HCR_EL2.En=1` 使能虚拟 CPU interface，并设置 `HCR_EL2.IMO=1`（物理 IRQ 在 EL2 接管；FIQ 若使用则设 `FMO=1`）；guest 访问 `ICC_*` 直接作用于虚拟 interface（架构设计如此，无需逐条 trap）；EL2 用 `ICH_*_EL2`（`ICH_HCR_EL2`/`ICH_VMCR_EL2`/`ICH_LR*_EL2`/`ICH_MISR_EL2`/`ICH_ELRSR_EL2` 等）控制虚拟 interface，EL1 的 `ICV_*` 访问是 guest 侧别名，EL2 代码不能使用；
    - LR 注入：`ICH_VMCR_EL2`（VPMR/VBPR）+ `ICH_LR*_EL2`（State、vINTID、pINTID、HW bit、优先级、Group）；虚拟定时器等硬件背靠背中断用 HW bit；
    - 维护中断（`ICH_MISR_EL2`，PPI INTID 25；QEMU 由 `include/hw/arm/bsa.h` 的 `ARCH_GIC_MAINT_IRQ` 确认，接线与使能按 QEMU 实测复核）驱动 LR 回收与 vIRQ 溢出排队；LR 数量有限（QEMU cortex-a72 默认 4 条；实现按 `ICH_VTR_EL2.num_LRs` 读取，不硬编码），溢出时软件队列 + 维护中断重灌；
    - EOImode 选择（推荐 split EOI）与 guest 的 `ICC_CTLR_EL1` 配置兼容；`ICH_ELRSR` 轮询路径齐全；
    - distributor/redistributor MMIO 模拟：Linux guest 必需（GICD/GICR 寄存器语义经 stage-2 trap 模拟）；stub 阶段可先落地 `ICH_*_EL2` 路线再补 MMIO 模拟；
+ 虚拟定时器：`CNTVOFF_EL2` offset 方案与按 guest 重装 `CNTV_CVAL` 方案**二选一并定稿**（NOTES §4 第 7 项），结论写入实现文档与 ADR 增量；guest 的 `CNTV_CTL_EL0/CNTV_CVAL_EL0` 访问不 trap（EL2 直接读写 guest 虚拟定时器）；guest 的物理定时器访问按 `CNTHCTL_EL2.EL1PCEN` 策略 trap 到 EL2 并拒绝或映射；
+ guest 收到虚拟定时器中断 = M2 的最小可验收信号；虚拟中断投递经 ICH_LR 注入 → ERET 时硬件拉线，全链路不经过物理 distributor；
+ 嵌套 trap：维护中断可能在 trap 处理中到达——EL2 栈策略定稿（保留栈顶重入语义或显式嵌套深度处理），并配故障注入用例（NOTES §4 第 5 项）。

### virtio 转发链与服务 VM（M3）
+ 链路角色（ADR-004）：
    1. guest 前端：Linux 上游 virtio-mmio 驱动，DT 描述设备节点（中断号、寄存器页地址）；
    2. 核心转发：virtio-mmio 寄存器页以**只读 + Device-nGnRnE** 映射进 guest stage-2；guest 写寄存器 → stage-2 permission fault（EC=0x24）→ 解析写宽度（1/2/4/8 字节）与地址 → 通知服务 VM；virtqueue 共享内存 RAM 属性读写直通；doorbell 写天然走 trap；核心**不解析 feature/queue 语义**，转发失败走确定语义（丢弃 + 错误计数 + guest 侧复位，SA-004-2）；
    3. 服务 VM：Linux（128–256MB、1 vCPU、musl + busybox、无 systemd）+ 设备模拟进程（virtio-mmio 寄存器语义 + virtqueue 处理；可参考 crosvm 的 virtio 设备实现）；**M3 的后端只使用服务 VM 内部资源**：blk = RAM 盘，net/vsock = 服务 VM 内部回环/文件后端（不接宿主）；宿主 PCIe 设备在 M4 接入（见下节）。服务 VM 是交付物的一部分（ADR-001 后果）；
+ Phase 1 设备子集与 AVPS 条款（AVPS 中文整理版按 ADR-011 存于独立 `docs` 仓库、不随本仓库分发；条款编号见下）：
    - blk：AVPS-STOR-1~5（`FLUSH`/`CONFIG_WCE`/`DISCARD`/`WRITE_ZEROS` 特性标志必须支持）；
    - net：AVPS-NET-1/4/5/6（`MTU`/`MAC`/`CTRL_MAC_ADDR` 特性必须支持）；每 VM 显式、跨重启稳定的 MAC 由配置指定；
    - vsock：AVPS-NET-8/9（VM 间 / VM-服务 VM 通信，`AF_VSOCK`）；
+ SA-004-1/2/3 的验证方法全部落地（QEMU 为界）：寄存器页属性静态断言（Device-nGnRnE）+ 读写一致性压测（SA-004-1）；服务 VM 停机故障注入 → guest 收到确定失败语义、核心不 panic（SA-004-2）；stage-2 权限矩阵检查 + 越权写注入不转发（SA-004-3）；
+ 共享内存 IPC（Phase 0 的桩）升级为 doorbell/事件机制：virtio doorbell 即其中一种，hypercall 门铃路径按 ADR-008 四要素登记。

### 服务 VM 宿主 PCIe 设备与 SMMU program-then-lock（M4，QEMU smmuv3）
+ 服务 VM 的宿主访问设备（ADR-004）：blk/net/vsock 的宿主后端由 QEMU PCIe 设备承担（`virtio-blk-pci`/`virtio-net-pci`/`virtio-serial-pci` + Unix socket chardev 等等价 PCIe 方案；本机 QEMU 11.1.3 无 `vhost-vsock-pci`），全部置于 `iommu=smmuv3` 之后；shim 的 stage-2 需要映射 SMMUv3 MMIO（shim 不使用中断），其他 guest 无此映射；Linux 服务 VM 在锁定后只获得 PCIe ECAM/MMIO 和自身 PCIe 设备（不获得可写 SMMU MMIO，也不得探测/重配 SMMU）。这些是服务 VM 的宿主访问路径，不是 guest 的 virtio-pci 接口；guest 前端仍为 virtio-mmio，由服务 VM 转发服务。QEMU 的 machine-wide SMMUv3 只覆盖 PCIe root complex，guest 的 virtio-mmio 不在此路径上；
+ **两阶段启动（Phase 1 定稿）**：服务 VM 镜像包含 EL1 配置 shim 载荷与 Linux 载荷。核心先加载 shim（no_std、单线程、IRQ 屏蔽、无调度、无堆分配，只搬运构建期静态 SMMU 配置镜像）；shim 完成后通过受控 hypercall/消息通知核心“配置完成”；核心全量审计并锁定后，才加载/切换到 Linux 服务 VM、映射 PCIe ECAM/MMIO 并启用设备。**Linux 服务 VM 不在窗口内运行**。该控制接口按 ADR-008 四要素登记；
+ QEMU 开启 `-machine virt,virtualization=on,gic-version=3,iommu=smmuv3`，并为服务 VM 提供 PCIe 宿主设备；验证 program-then-lock 完整五步（ADR-003）：
    1. **映射**：启动时只把 SMMUv3 MMIO 映射进服务 VM 的 shim stage-2，其他 guest 无映射；PCIe ECAM/MMIO 在锁定后才映射；QEMU SMMUv3 是 machine-wide，只覆盖 PCIe root complex；guest 的 virtio-mmio 设备不在此路径上，其隔离仍依赖 stage-2；
    2. **配置**：shim 搬运构建期生成的静态 SMMU 配置镜像（不做现场计算，SA-003-1），在启用自身 PCIe 设备前完成流表配置；静态流表覆盖服务 VM 自身 PCIe 设备（NIC/blk/vsock 宿主后端）的 stream ID；
    3. **全量审计**：核心以只读映射读回全部流表项、全部 SMMU 寄存器和别名寄存器，与构建期预期哈希比对（覆盖矩阵来自同一份静态设备拓扑，SA-003-2）；
    4. **枚举验证**：锁定前枚举 QEMU 可见的间接改 SMMU 通道（MMIO 别名、secure/EL3 通道、power/clock/reset 语义），记录已检查项与 N/A 项；QEMU 模型无 EL3/安全固件时明确标注；Phase 2 真板补全攻击面枚举；
    5. **锁定**：撤销全部 VM 对 SMMU MMIO 的写访问 → `TLBI` + `DSB/ISB` → 实测注入一次写访问，断言触发 fault 且 SMMU 状态未变（SA-003-3）；锁定成功后加载/切换到 Linux 服务 VM，映射 PCIe ECAM/MMIO 并启用设备；
+ 证据口径：窗口（SMMU 映射→锁定）长度度量、窗口内只有 shim 运行的论证（单线程、无中断抢占）、窗口内越权流表项被审计捕获并拒绝进入锁定（停机或回退）、锁定后写 fault 实测，均是五步的验收证据，不改变上述顺序；shim→Linux 的切换顺序与时间点也要记录；
+ 边界声明（如实记录进 AoU 与 NOTES）：QEMU smmuv3 模型是功能子集（命令队列/stage-2 语义覆盖有限），原型验证「审计与锁定机制」，不替代 Phase 2 真板的攻击面分析、别名/EL3/power/clock/reset 通道枚举（SA-003 的失效处置与回退路径不变）；
+ 服务 VM 的 PCIe 设备（NIC/blk/vsock 宿主后端）经 SMMUv3 转换；guest 的 virtio-mmio 设备经服务 VM 转发，不在此 SMMU 路径上。这是 ADR-004 的接口边界，不是把 guest 设备改成 virtio-pci。

### 4-VM 参考配置与 TDM 边缘超配（M5）
+ QEMU 4 核映射（project-vision.md 表；**固定参考配置**：VM/vCPU/pCPU 绑定关系不得违反，RAM 数值可在 2GB 总预算内微调）：

| VM | vCPU | pCPU | RAM（示例） | guest | 关键性 |
| --- | --- | --- | --- | --- | --- |
| 仪表 VM | 1 | pCPU0 独占 | 128MB | EL1 stub（可升级为带虚拟中断的 stub） | ASIL-B |
| ADAS VM | 1 | pCPU1 独占 | 256MB | Linux 占位 | 混合 |
| 服务 VM | 1 | pCPU2 独占 | 256MB | Linux（virtio 后端 + PCIe 宿主设备） | QM |
| Android VM | 2 | pCPU3 分时 | 1GB | Linux 占位（2 vCPU） | QM |


   安全 vCPU（仪表/ADAS）1:1 绑定、永不参与分时；Android 的 2 vCPU 在 pCPU3 上按 TDM 预算分时；**服务 VM、ADAS VM、Android VM 均使用 Linux 替代镜像**（开发机无 Android 构建环境，Android 与 Linux 在虚拟化机制层同质，Phase 2 换真实 guest 复核；不要求真实 Android 用户态）；

+ TDM 预算表：按 M1 最小格式（每分时 pCPU 一个 `period_us` + 有序 `{vm, vcpu, budget_us}` 槽位；`sum(budget_us) <= period_us`，安全 vCPU 不入表）；每 vCPU 时间预算静态配置、运行期不可变；调度器执行预算并记录实际分配（每次切换 `CNTPCT_EL0` 时间戳）；
+ 边缘超配验证（5 vCPU on 4 核）：TDM 预算正确性（实际 vs 预算偏差报告）；Linux guest 抖动测量（调度延迟/中断延迟分布，p50/p99/最大值）；数字标注「占位 guest 测得」（Phase 2 真板以真实 guest 复核）；测量工具 = `CNTPCT_EL0` 时间戳记录 + 报告脚本，**不是**性能基准套件；
+ 交付物：边缘超配测量报告（预算符合性表 + 抖动分布 + exit/注入延迟指示性数字）。

### platform trait 冻结与定稿（M5）
+ 在 SMMU 原型与 4-VM 配置落地后，冻结 platform trait 最小集：stable 契约清单（每项：签名、语义、调用上下文）、允许演化的部分、版本号与 changelog 条目（ADR-002「Phase 1 结束时首次冻结并记录版本」）；
+ 冻结时点做一次「核心-平台反向依赖」检查：platform crate 不得引用 hv-core 非公开类型；把检查做成 CI 可执行的静态断言。

### 测试与 CI
+ 沿用 Phase 0 全部门禁：`make build/test-run/test-inject`、`cargo test`（主机侧）、doctest、clippy（交叉/主机）、fp-audit、`cargo deny`、REUSE、unsafe 落点清单集合相等；
+ 新增 CI 用例：负向配置验证（非法配置样例集逐一被拒）；SMP 确定性运行（`-smp 4`、N 次预算切换后 semihosting 退出 `TEST PASS`，断言每核有调度活动）；virtio 端到端（guest 经 virtio-blk 读盘成功、virtio-net 收发包）；SA-004-2 服务 VM 停机故障注入；SA-003-3 锁定后写 fault 注入；SMMU 五步记录与枚举验证（含 N/A 项）；服务 VM 宿主 PCIe 设备（NIC/blk/vsock）端到端；vGIC 维护中断路径故障注入；
+ 主机侧纯函数测试沿用：配置验证器、stage-2 细粒度构建器（4KB/Device 属性）、TDM 预算表校验、镜像格式解析/校验、PSCI 状态机、vGIC LR 分配与溢出队列——全部可主机侧单测；
+ 确定性退出：semihosting 仅保留给 CI 的 `TEST PASS`；生产形态的关机/复位路径（M1）与 CI 退出机制分离，二者都要有测试。

## 文档计划：证据骨架的 Phase 1 增量
原则沿用 Phase 0：「稳定层不重写、易变层追加/退休」，本阶段文档义务如下：

1. requirements.md 机制延续：所有新增模块/函数按四要素 doc-comment + 状态机落需求；E1 覆盖表随 pub 项变化同步更新（§6 对账口径保持机器可判）；CHANGELOG 按 release 记录新增/变更/退役的需求 ID 集合；
2. aou-assumptions.md 增量：AOU-004（单核）→ M2 验收后 retired，由 SMP 多核假设替代；AOU-007（guest 不用 FP）→ M1 验收后 retired；新增至少：多核拓扑与 GIC redistributor 布局、QEMU smmuv3 模型边界、Linux guest 的 DT/定时器约定、虚拟定时器语义（offset 或重装的定稿结论）；每条带证据 ID；
3. **自动化需求追踪矩阵工具**（Phase 0 推迟项，本阶段交付）：需求 ID（模块路径）→ 测试（doctest/单元测试名）的自动追溯报告生成脚本 + CI 挂钩，输出「每个需求 ID 至少被一个测试覆盖」的报告，未覆盖需求 CI 报警；
4. ADR 增量（Phase 1 末一并落档）：定时器虚拟化方案定稿、vGIC 路线定稿、TDM 预算表定稿、virtio 设备清单与转发链边界、SMMU 完整五步与 QEMU 枚举结果（不改变 ADR-003 的 Phase 2 裁决结构）、platform trait 冻结版本；
5. 详细设计文档、FMEA/FTA 详表、完整测试规格：Phase 1 末架构定型后起笔、Phase 2 初完成（prompt-phase0 文档计划的口径），本阶段末只需产出「架构定型声明」（哪些机制已冻结、哪些留 Phase 2 实测）；
6. NOTES.md 追加 Phase 1 实测结论：SMP 启动路径、QEMU smmuv3 模型行为与边界、SMMU QEMU 级枚举结果、服务 VM PCIe 宿主设备路径、virtio 写 trap 实测开销、vGIC 维护中断实测、边缘超配测量数字摘要——供 Phase 2 直接复用。

## 验收标准（硬性）
1. （M1/M5）配置验证器 v1 拒绝全部非法配置样例（负向测试进 CI），M1 起合法 3-VM 配置通过，M5 合法 4-VM 配置通过；配置哈希打印于启动日志；
2. （M5）QEMU `-smp 4` 下 4-VM 参考配置跑通：仪表 stub + ADAS/Android Linux 替代 + 服务 VM 按绑定关系运行，每核有调度活动；确定性运行 `TEST PASS`（CI）；
3. （M2）vGIC/vTimer：guest（stub 与 Linux）收到虚拟定时器中断并稳定运行；维护中断路径故障注入通过；无栈重入/嵌套 trap 问题（NOTES §4 第 5 项闭合）；
4. （M3/M4）virtio 转发链：M3 guest 经 virtio-blk 挂载 RAM 盘根文件系统，guest↔服务 VM 的 net/vsock 请求到达内部后端；M4 guest virtio-net 与外部连通、vsock 与宿主通信、blk 经宿主 PCIe 后端；服务 VM 的 NIC/blk/vsock 宿主访问后端经 PCIe 设备置于 SMMU 后且端到端可用；SA-004-1/2/3 验证记录齐备；
5. （M4）SMMU 原型：五步（映射→配置→全量审计→枚举验证→锁定）在 QEMU smmuv3 上执行完毕，QEMU 可见通道枚举有记录（N/A 项明确标注）；窗口内只有无中断 EL1 shim（Linux 不在窗口内），锁定时序之后才加载 Linux 并映射 PCIe ECAM/MMIO；SA-003-1/2/3 的 Phase 1 验证方法全部有记录（窗口度量、审计捕获注入、锁定后写 fault 实测）；
6. （M5）边缘超配测量报告交付：TDM 预算符合性 + Linux guest 抖动分布（标注「占位 guest 测得」）+ exit/注入延迟指示性数字；
7. FP/SIMD：Linux guest 运行稳定，guest FP 状态策略定稿且不谎报 ID 寄存器；fp-audit 仍 0 命中；
8. Phase 0 全部门禁保持通过（missing_docs/clippy/doctest/deny/REUSE/unsafe 落点清单），E1 覆盖表与新代码对账一致；
9. 需求追踪矩阵工具可运行：全部需求 ID 有测试覆盖或显式豁免，CI 报警机制生效；
10. platform trait 冻结文档交付（stable 契约清单 + 版本号 + 反向依赖检查 CI 化）；
11. 文档增量齐备：AoU retired/新增条目、ADR 增量、NOTES.md Phase 1 实测结论、架构定型声明。

## 非目标（本阶段明确不做）
GICv4 直接注入与 ITS/MSI 直通；guest 侧 virtio-pci 前端/设备接口（服务 VM 自身的宿主 PCIe 设备不在此列）；真板移植与 vendor BSP；DC/GPU/NPU/传感器直通与显示合层（Phase 2）；SMMU 真板攻击面分析与别名/EL3 通道枚举（Phase 2；Phase 1 仅做 QEMU 可见通道枚举）；性能基准套件（仅指示性测量）；动态调度/overcommit/live migration/多核负载均衡/x86；QEMU 之外的虚拟平台集成（crosvm/KVM）；仪表 OS 选型（Phase 2 定案项）；安全手册骨架与 HARA/TARA（Phase 3 起）。

## 已知坑（请实现时注意）
+ QEMU smmuv3 模型是功能子集：命令队列与 stage-2 语义覆盖有限，且只挂在 PCIe root complex（machine-wide，不覆盖 guest 的 virtio-mmio 设备）；无 EL3/安全固件，QEMU 可见枚举之外的通道必须标 N/A 并在 Phase 2 真板补全；原型结论不得外推真板（ADR-003 Phase 2 复核）；模型行为实测后记入 AoU 与 NOTES；
+ 服务 VM 自身的宿主 PCIe 设备必须在 SMMU 窗口内完成流表配置，且窗口内只能运行无中断 EL1 shim；shim 完成并经核心审计/锁定后，才加载 Linux 服务 VM、映射 PCIe ECAM/MMIO 并启用设备（否则自身 DMA 可能未经隔离）；本机 QEMU 11.1.3 无 `vhost-vsock-pci`/`vhost-user-vsock-pci`，vsock 宿主桥采用 `virtio-serial-pci` + Unix socket chardev 等等价 PCIe 方案，并在验证记录中写明实际设备组合；服务 VM 的 PCIe 设备不是 guest 的 virtio-pci 前端；
+ 服务 VM 两阶段启动：配置阶段是无堆分配、单线程、IRQ 屏蔽的 EL1 shim；shim→Linux 的切换必须由核心审计/锁定驱动，不能把 Linux 启动、设备驱动或服务 VM 用户态进程放进 SMMU 窗口；shim 的“配置完成”控制接口按 ADR-008 四要素登记，并记录切换时间点；
+ virtio 写 trap 是一次 guest MMIO 写 = stage-2 fault 往返：解析 ESR（EC=0x24、DFSC）与 ISS 的写宽度（1/2/4/8 字节、SRT/WnR），漏掉宽度语义会静默转发错误数据；
+ 嵌套 trap（NOTES §4 第 5 条）：vGIC 维护中断可在 trap 处理中到达，EL2 栈策略必须定稿，否则 Phase 0 的「栈顶重置」约定会在重入时破坏返回地址；
+ GICR 每核帧地址：QEMU 是「基址 + 核号 × 0x20000」连续布局（NOTES §3 的 SGI 偏移双重累加坑勿重犯）；真板不一定连续，platform crate 按配置取址；
+ QEMU virt 配 `virtualization=on` 且 `-kernel` 为 ELF 时，PSCI conduit 为 SMC，非 primary 核 `start-powered-off`，不会自动从同一入口跑起来；primary 必须在 EL2 初始化后用 SMC `CPU_ON`（QEMU PSCI）启动 secondary；secondary 经同一 ELF 入口进入 spin pen，`MPIDR_EL1.Aff0` 非 0，入口自检与分流要在设栈之后进行。PSCI 被禁用且非 Linux 镜像时 QEMU 才让所有核从入口复位——本项目的参数组合不属于此情形；
+ Linux guest 的 DT 内容（memory 节点、GICv3 维护中断号、virtio-mmio 节点、chosen/stdout、定时器）必须与 stage-2 配置一致；服务 VM 的 DT 必须包含 PCIe 与其宿主 PCIe 设备，但**不得登记会被 Linux SMMU 驱动探测/写入的 SMMU 设备**（Linux 服务 VM 不获得可写 SMMU MMIO）；确需暴露 SMMU 节点时按 QEMU 实测限定只读且不触发写；由验证器交叉校验，不一致启动即失败；
+ `CNTFRQ_EL0` 对 guest 直接可读（QEMU 11.1.3 cortex-a72 为 62.5MHz，仍按寄存器实际读取，不硬编码）；guest 期望的时钟源与 CNTVOFF/CVAL 方案要匹配，否则 Linux 时钟漂移；
+ 服务 VM 根文件系统（busybox/musl、无 systemd）构建与启动时间纳入报告：~1s 是 Phase 2 真板目标，QEMU TCG 下只记录实测值、不作为硬性验收门槛；服务 VM 崩溃不得拖累安全 guest（静态分区下各自独立，但要做一次显式故障注入验证）；
+ fp-audit 保持对新增路径（vGIC/转发/审计）的覆盖：任何新模块引入 FP 指令都会红门禁；
+ Phase 0 的 GIC 初始化顺序与坑（GICD_CTLR 位布局、GICR_SGI 偏移、VBAR `:lo12:`）在多核初始化时逐核重演，直接复用 NOTES.md 的结论表。

## 完成后的交付物
1. Phase 1 全部代码与配置（M1–M5），含 4-VM 参考配置样例、非法配置测试集、guest 组件仓库（内核与 busybox 的 tarball 校验记录/配置/patch 序列、initramfs 构建脚本）与 repo manifest（`manifest`）；服务 VM 两阶段 shim 与 Linux 载荷的镜像清单；
2. 边缘超配测量报告（TDM 预算符合性 + 抖动分布 + 指示性延迟数字）；
3. SA-003/SA-004 验证记录（每条假设的验证方法执行结果与证据指针）；
4. platform trait 冻结文档（stable 契约清单 + 版本）；
5. 需求追踪矩阵工具 + CI 挂钩；
6. 文档增量：aou-assumptions.md（retired/新增）、ADR 增量（定时器虚拟化/vGIC/TDM/virtio 清单/SMMU 原型结论）、requirements.md E1 表更新、NOTES.md Phase 1 实测结论、架构定型声明；
7. 简短的 Phase 2 前置清单：真板核对项（SMMU 攻击面、DC 多平面核验、bus master 清单）与「Phase 1 发现的需要在 Phase 2 处理的架构问题」。

## 2026-12-26 重构批次 4 更正与补充（不修改上文历史正文）

+ 交互 console 已统一为 4-VM 通用基线场景 `qemu-4vm-console`（`primacy` stub + `service`/`guest1`/`guest2` Linux）；旧 `m3-console.toml`/`make console`/`make test-console`/`test-console` 仅作历史记录，当前入口为 `make run/test SCENARIO=qemu-4vm-console`。
+ 双 UART 语义已按总纲 §3.1 明确：UART0 完整日志（含焦点 VM 镜像行），UART1 仅焦点 VM 原始流与 `[murus-console]` 控制消息；`p` 只暂停 UART0 guest 行；`?` 显示各 VM `rx-dropped` 与 `tx-dropped`；双按前缀发送字面字节；`0`/`1..n` 使用配置中的通用 VM 名。
+ escape 前缀默认 Ctrl-A（`0x01`），经 `[hypervisor] console_escape` 或构建期 `CONSOLE_ESCAPE` 覆盖；允许非打印控制字节，拒绝 NUL/可打印/CR/LF/TAB/退格/ESC/Ctrl-C/Ctrl-D/Ctrl-Q/Ctrl-S/Ctrl-Z；所有核心提示/帮助/错误文案随生效前缀显示。
+ 连接统一 `nc 127.0.0.1 4444`（`CONSOLE_PORT` 覆盖），不依赖额外串口转发工具；QEMU `make run` 当前终端是 monitor，输入 `quit` 退出，`-echr` 与 EL2 前缀不同，EL2 前缀只在 `nc` 通道消费。
+ 交互 shell 通过 guest init 取得控制终端（`setsid -c`/`cttyhack`），消除 `can't access tty`；DTB 移除 `keep_bootcon` 并断言同一 printk 只出现一次。
+ 新增单物理 UART 目标形态场景 `qemu-4vm-single-uart`（EL2 与所有 VM 带标签日志、输入 mux、静态有界 TX 环与丢弃计数同通道）；双串口仅测试夹具，见 ADR-016；`platform-trait-1.2.0` 追加 `console_output_dropped`。
+ 证据与限制：QEMU 11.1.3 本机实测；CI 固定 10.2.1 待 CI 复跑；详见 `docs/murus-refactor/run/04-report.md`。
