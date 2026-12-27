<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# Phase 0 任务提示词（prompt-phase0.md）
> 使用方式：将本文件内容（不含本行说明）粘贴到新会话中，作为生成 Phase 0 Cargo workspace 骨架的任务说明。项目背景与决策见同目录 [project-vision.md](./project-vision.md) 与 [architecture-decisions.md](./architecture-decisions.md)。
>

---

## 任务
为我搭建一个车载 Rust Type-1 Hypervisor 项目的 **Phase 0 Cargo workspace 骨架**：在 QEMU（aarch64 virt 机型）上实现 EL2 启动、静态分区双 VM、最小虚拟化核心，并配齐构建/运行/测试/CI 设施。

项目定位：面向车载 ARM 平台的 Type-1（裸机、EL2 常驻）Hypervisor（项目名 **Murus**，许可证 Apache-2.0），静态分区分离内核路线，Rust no_std 实现，长期目标是 certification-ready 的开源项目。本阶段只验证架构可行性，不实现设备虚拟化。

## 必须遵守的既定决策（摘自 ADR）
1. 静态分区分离内核：核心只做 CPU/内存/中断隔离与固定分区调度；不做动态调度、overcommit、live migration；
2. 平台适配 = 声明式配置 + platform crate + 配置验证器；**Phase 0 配置以 Rust const 形式表达即可**，声明式格式与验证器留待 Phase 1；
3. Rust no_std、**禁用 alloc（动态分配），全部内存静态分配/池化**（ADR-005 裁决：核心禁 alloc，不是 Ferrocene 限制）；禁止 unwind；panic handler = 记录状态 + 进入安全态（wfi 死循环，可带串口输出）；
4. unsafe 圈禁于 arch/platform 模块，开启 `#![deny(unsafe_op_in_unsafe_fn)]`；
5. 遵守 Ferrocene 语言子集（不用受限特性；以稳定版 Rust 特性为准，nightly 特性除非必要否则不用）；接口白名单与查找方法见 [ferrocene-certified-subset.md](./ferrocene-certified-subset.md)；
6. 代码注释与标识符用英文（开源惯例）；文档（README、本文档类）用中文或中英双语。
7. **Ferrocene-ready 标注**：每个 crate 根放置 `#![cfg_attr(ferrocene, deny(warnings))]` 与 `#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]`，并配同名 `build.rs` 试编译探测 `ferrocene` cfg（模板 `lab/hello-aarch64/build.rs`）；项目**不订阅** Ferrocene，但保留该机制，使任何持有订阅的采纳者可直接编译并通过子集检查（见 [ferrocene-certified-subset.md](./ferrocene-certified-subset.md) §7）。

## 技术要求
### 构建与运行环境
+ 目标三元组：`aarch64-unknown-none`**（hard-float）**——这是 Ferrocene 26.11 的 A 系列裸机认证目标（`aarch64-unknown-none-softfloat` 不在认证目标清单内）；核心代码禁用 FP/SIMD 指令，靠 `fp-audit` 反汇编硬门禁保障（见测试与 CI 节），而不是靠 softfloat 变体；`-C target-cpu` 默认不设置（= generic ARMv8-A，即认证配置），仅 Cortex-A53 可显式设置，RK3588S 的 A76/A55 核必须保持 generic 基线（详见 [ferrocene-certified-subset.md](./ferrocene-certified-subset.md) §3.4）；
+ 工具链：**锁定 rustc 1.99.1**（对齐 Ferrocene 26.11 基线，依据见 [ferrocene-certified-subset.md](./ferrocene-certified-subset.md)；仓库根放置 `rust-toolchain.toml` 且 `channel = "1.99.1"`；不要求 nightly）；链接脚本用 `-C link-arg=-T...` 方式传入；
+ QEMU：`qemu-system-aarch64`，机型 `-M virt`；
+ 需要提供 Makefile（或等价脚本）目标：`make build` / `make run` / `make test` / `make debug`（GDB 端口）。

### EL2 启动要求
+ QEMU 使用 `-machine virt,virtualization=on` 启动，CPU 复位于 EL2（使用 `-cpu cortex-a72`）；
+ 入口处**自检当前异常级别**（读 `CurrentEL`），非 EL2 则打印错误并停机——这是明确的健壮性要求；
+ 启动流程：入口汇编（初始化栈、BSS 清零）→ 跳入 Rust `kernel_main`；
+ 串口：virt 机型 pl011，地址 0x09000000，实现最小轮询输出驱动；
+ 内存：RAM 基址 0x40000000；链接脚本将镜像置于 RAM 内即可（QEMU 对 ELF 镜像按 ELF 入口跳转）。

### 虚拟化核心（本阶段最小集）
1. **stage-2 页表**：为每个 VM 预构建静态 stage-2 翻译（恒等映射各自内存分区，4KB 颗粒即可），配置以下寄存器并说明 4KB 颗粒 + 2GB RAM 下的输入地址大小/级数与是否用 2MB block 映射（性能）；页表内存由谁分配、是否静态（本项目：静态预留）；页表构建器做成**可主机侧单元测试的纯函数**（输入：分区描述；输出：页表字节数组）。寄存器清单：
    - `VTCR_EL2`：T0SZ、SL0、TG0、PS、IRGN0、ORGN0、SH0、VS、HA/HD（按需）；
    - `VTTBR_EL2`：BADDR、VMID（VMID 分配策略与切换时 TLB 失效策略）；对齐要求；起始级；
    - `HCR_EL2`：VM、RW、IMO/FMO/AMO、TGE=0、E2H=0（Type-1 典型）；
    - `MAIR_EL2`：**本阶段不配置**——`MAIR_EL2` 只提供 EL2 自己 stage-1 翻译的属性编码（`HCR_EL2.E2H=0` 且 `SCTLR_EL2.M=0`，EL2 无 stage-1）；stage-2 描述符的 `MemAttr[3:0]` 是 **Table D8-96 直接编码**（`0b1111`=Normal WB 供 RAM、`0b0000`=Device-nGnRnE 供 MMIO），**不是 MAIR 索引**（`VTCR_EL2.DS` 属 FEAT_LPA2、cortex-a72 无此特性该位 RES0，且 DS 只影响输出地址/shareability 编码、与 MemAttr 无关）、S2AP、XN、AF；
    - TLB 失效：每次 stage-2 修改后 `TLBI VMALLS12E1`/`TLBI IPAS2E1` + `DSB ISH` + `ISB`；
2. **最小 GICv3**（物理侧，不含 vGIC）：仅初始化 CPU0 的 redistributor 与 distributor，使能 EL2 物理定时器中断（`CNTHP` PPI，需配置 `HCR_EL2` 相关陷阱位与 `CNTHP_CTL_EL2`）；补 `ICC_SRE_EL2`（使能 EL2 系统寄存器接口）、`ICC_*` 系统寄存器、`GICR_WAKER`、优先级/group、EOImode 配置；GIC 代码放 platform crate；
3. **虚拟定时器（Phase 0 范围收窄）**：`CNTHP_EL2` 产生周期中断驱动时间片轮转（建议 1ms）；切换时保存/恢复 guest 的 `CNTV_CTL_EL0`/`CNTV_CVAL_EL0`（或采用 offset 方式，二选一并说明理由）。**guest 的虚拟定时器中断投递（vTimer + vGIC）不做**——没有 vGIC 就无法投递虚拟中断，该项整体移到 Phase 1（`ICH_*` 寄存器、LR 注入、维护中断一并延后），vision 路线图已同步；
4. **上下文切换**：保存/恢复 EL1 guest 状态，寄存器清单（在实现文档中标注每项归属：每 VM 必存/必恢复、Hypervisor 全局、硬件自动保存）：
    - 通用：x0–x30、SP_EL0、SP_EL1、ELR_EL1、SPSR_EL1；
    - 翻译/内存：SCTLR_EL1、TCR_EL1、TTBR0_EL1、TTBR1_EL1、MAIR_EL1、VBAR_EL1、CPACR_EL1、MDSCR_EL1；
    - 线程/调试：TPIDR_EL0、TPIDR_EL1、TPIDRRO_EL0、OSLAR_EL1（若用）；
    - 定时器：CNTV_CTL_EL0、CNTV_CVAL_EL0、CNTV_TVAL_EL0、CNTKCTL_EL1；
    - 中断：ICC_*（若 trap 到 EL2）；ICH_*（Phase 1 vGIC 时再补）；
    - 客户机 FP/SIMD 状态（FPCR、FPSR、V0–V31）：Phase 0 的 guest stub 不使用 FP，故不保存；Phase 1 接 Linux/Android guest 时必须保存/恢复（或用 `CPTR_EL2.TFP` 策略），并确保不谎报 ID 寄存器、按需屏蔽 SVE（见 [ferrocene-certified-subset.md](./ferrocene-certified-subset.md) §3.5）；
    - Hypervisor 自身：ELR_EL2、SPSR_EL2、SP_EL2（不要和 guest 的 EL1 状态混）；  
通过 `ERET` 进入 guest；guest 以 `hvc` 主动陷入（本阶段仅需 1–2 个 hypercall 桩：`PSCI-style yield` 或 `LOG`）；
5. **两个 guest**：bare-metal 最小 EL1 stub（汇编或 Rust 均可），各自在独立内存分区运行、各自维护一个计数器；guest 二进制以 `include_bytes!` 嵌入 Hypervisor 镜像并在启动时加载到分区地址；**guest 不直接访问串口**（串口归 Hypervisor），其"输出"通过写入各自分区内的计数器区域体现；
6. **共享内存 IPC 桩**：仅为每个 VM 预置一块共享内存区域并定义常量布局（环形缓冲 + 读写索引），不实现完整协议——目的是把 ADR-001 的 IPC 路径在内存布局上先落位；
7. **调度**：固定轮转（VM0 → VM1 → VM0…），每次切换 Hypervisor 在串口打印一行：当前 VM 编号 + 该 VM 计数器值。**注意：此 1ms 轮转为原型脚手架机制**，目的是在单核 QEMU 上验证调度/上下文切换基础设施；生产模型的 CPU 分配是固定时间预算表（1:1 绑定为常态，超配仅限 QM vCPU 固定分时，安全 vCPU 永不参与分时，见 ADR-001）。

### Workspace 结构（建议）
```plain
Cargo.toml            # workspace
Makefile
link.ld               # 链接脚本
README.md             # 项目简介 + 构建运行说明（中文/双语）
crates/
  hv-core/            # 架构无关核心：入口、VM 抽象、stage-2 构建器、上下文切换、调度
  platform-qemu-virt/ # qemu virt 平台：pl011、GICv3、定时器、内存布局常量
  guest-stub/         # 嵌入的 EL1 guest stub（单独 ELF，最终嵌入镜像）
```

crate 边界原则：`hv-core` 不直接包含任何 MMIO 地址与平台寄存器细节；`platform-qemu-virt` 实现 hv-core 定义的 platform trait（本阶段 trait 可以粗糙，Phase 1 再定稿）。

### 测试与 CI
+ **主机侧单元测试**（`cargo test` 在 x86 主机直接跑）：stage-2 页表构建器（分区→页表字节的一致性）、内存分区布局校验、panic 策略相关的纯逻辑；
+ **确定性退出**（CI 前提，QEMU 不会自己退出）：
    - `make run`：交互式运行（人肉观察），不用于 CI；
    - `make test-run`：Hypervisor 在 N 次（≥10）时间片切换后通过 semihosting `SYS_EXIT` 退出（QEMU 已开 `-semihosting`），或写一个 MMIO 退出设备；退出前串口输出 `TEST PASS`；
    - CI 执行 `timeout 30s make test-run`（Linux）或 Python `subprocess.run(..., timeout=30)`（macOS 无 `timeout` 命令），断言：EL2 banner、至少 10 次切换、两个 VM 计数器均增长、无异常/panic 输出；
+ **fp-audit 硬门禁**：`tools/fp-audit.sh` 当前扫描最终 ELF 全部段（`llvm-objdump -d`）；Phase 0 实现时应收敛为只扫 `.text`/可执行段（`--section=.text` 或覆盖多个 `.text.*`），避免数据段被误反汇编成假 FP 指令，保留"全 ELF 扫描"作为补充；退出码 0 才通过；
+ **CI**：GitHub Actions workflow：安装 `qemu-system-arm` 与 `aarch64-unknown-none` target → `cargo test`（主机侧）→ `make test-run` 集成断言（30s 超时）；
+ **Ferrocene 策略（不订阅，保持 Ferrocene-ready）**：项目**不订阅** Ferrocene，Phase 0 用普通 rustc 1.99.1 开发；但每个 crate 根带 `#![cfg_attr(ferrocene, deny(warnings))]` + `#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]` 与 `build.rs` 探测（模板 `lab/hello-aarch64/build.rs`），保证代码随时可被订阅者用 Ferrocene 编译并通过子集检查；`tools/ferrocene-check.sh` 保留给订阅者自检，**不作为本项目 CI 硬性验收**（认证构建需 x86_64 Linux + 订阅版，本机 Intel Mac 无法跑，见 [ferrocene-certified-subset.md](./ferrocene-certified-subset.md) §3.4 与 §7）；
+ **doctest 与 no_std 共存**：`#![no_std]` crate 的 doctest 在 host 上可能缺 `std`/入口而链接失败。方案：`#![cfg_attr(not(any(test, doctest)), no_std)]`，doctest 用 `std` 或 `no_run`/`ignore`；或单独建 `hv-core-tests` host crate 承载纯函数测试；文档示例尽量 `no_run` 并注明"示例不参与目标构建"；
+ 覆盖率（llvm-cov/cargo-llvm-cov）与 clippy 可配置进 CI，但本阶段不作为硬性验收。

## 文档计划：与代码同步的证据骨架
原则：认证证据链必须与代码同生命周期管理，但文档分"稳定层"与"易变层"——Phase 0 只建前者，把 Phase 1+ 的代码演进交给"追加/退休"机制消化，避免文档重写。

### 本阶段必须建立（稳定层，后续不会重写）
1. **需求编号规范 + doc-comment 需求模板**（借鉴 Ferrocene 认证库模式）：
    - 函数级需求 = 该函数的 doc-comment；模块级需求 = 模块 doc-comment；
    - 需求 ID = 模块路径（编译器保证唯一，无需人工编号）；
    - 需求状态机：`draft → approved → retired`；PR 合并即 approved；需求变更时旧需求 retired、新需求重新 approved，**永不删除**（变更历史即审计证据）；
    - doc-comment 必须包含：行为描述、示例（doctest）、安全说明（unsafe 时）、panic 说明；
    - 交付物：`doc/requirements.md`（编号规范 + doc-comment 模板 + 状态机约定）。
2. **AoU 假设清单初版**（`doc/aou-assumptions.md`）：记录对**环境/硬件**的承诺——EL2 首个启动并独占 stage-2 控制、QEMU virt 硬件前提（GIC 版本、无 errata 假设）、启动时序、外部 watchdog 等。假设针对环境而非内部设计，Phase 1+ 代码演进不影响其稳定性；每条假设预留证据 ID 字段（证据 Phase 1 后再填）。
3. **文档变更管理约定**：文档与代码同 PR 变更；需求状态机规则；changelog 规范（并入 `doc/requirements.md`）。
4. `rust-toolchain.toml`：锁定 `channel = "1.99.1"`（版本锁定依据见 [ferrocene-certified-subset.md](./ferrocene-certified-subset.md)），确保任何开发机版本一致。

### 刻意推迟（本阶段不写，避免重写）
+ 详细设计文档、FMEA/FTA 详细表、完整测试规格 → 等 Phase 1 架构定型后（Phase 1 末/Phase 2 初）；
+ 覆盖率报告等证据类产物：只"重新生成"，不手写，无重写问题；
+ 自动化需求追踪矩阵工具（自动生成需求-测试追溯报告）：Phase 1。

### 验收挂钩
+ CI 强制 `missing_docs` lint 与 doctest：文档与代码脱节时构建直接失败，把"文档义务"变成编译器可强制的东西；
+ 本阶段文档交付物列入验收标准（见下）。

## 验收标准（硬性）
1. `make run` 交互式运行完成：打印 EL2 启动 banner → 周期性打印双 VM 调度行（含计数器递增）→ 可 Ctrl-C 终止；`make test-run` 确定性退出：N 次切换后 semihosting 退出并输出 `TEST PASS`；
2. `cargo test` 全绿（页表构建器等主机侧测试）；
3. `make debug` 可挂 GDB 断点在 `kernel_main`（Linux CI/容器用 `gdb-multiarch`；macOS 用 `lldb` 或 Docker；验收环境以 Linux CI 为准）；
4. 代码中不存在 `#![allow(unsafe_op_in_unsafe_fn)]` 之类的豁免；unsafe 代码全部位于明确标注的模块；
5. README 包含：架构一句话图（核心/平台/guest 关系）、构建运行命令、目录结构说明、Phase 0 范围声明（含明确不做清单）；
6. 文档骨架齐备：`doc/requirements.md`（需求编号规范 + doc-comment 模板 + 状态机约定）、`doc/aou-assumptions.md`（AoU 假设清单初版）、`rust-toolchain.toml` 存在；CI 中 `missing_docs` lint 与 doctest 强制通过；
7. `fp-audit` 硬门禁通过：`.text` 段扫描 0 条 FP/SIMD 指令，退出码 0；串口输出含 `TEST PASS`。

## 非目标（本阶段明确不做）
virtio 设备与后端、SMMU/IOMMU、多核 SMP、真板移植、动态分配器（`alloc`）、声明式配置格式与验证器、自动化需求追踪矩阵工具（需求编号规范与 doc-comment 模板属本阶段范围，见文档计划）、Linux guest、**vGIC/vTimer（guest 虚拟中断投递，移到 Phase 1）**、GICv4 特性、性能基准套件（留下手工 `CNTPCT_EL0` exit/注入延迟测量钩子，输出指示性数字，不做基准套件）。

## 已知坑（请实现时注意）
+ QEMU `-machine virt` 的默认 GIC 版本与 redistributor 地址需实测确认（必要时加 `gic-version=3` 显式指定）；
+ `-kernel` 传 ELF 时 QEMU 按 ELF 入口跳转，无需对齐 Linux Image 头部约定；
+ `aarch64-unknown-none` 需 `rustup target add`；链接脚本路径传递注意相对路径；
+ guest stub 若用 Rust 编写，需独立 no_std target 且避免任何运行时初始化（无 std、无 alloc、无 unwinding）。

## 完成后的交付物
1. 上述 workspace 全部代码与配置（含 `rust-toolchain.toml`）；
2. README（含需求规范说明或指向 `doc/requirements.md`）；
3. `doc/requirements.md`：需求编号规范 + doc-comment 模板 + 需求状态机与变更管理约定；
4. `doc/aou-assumptions.md`：AoU 假设清单初版（每条假设含证据 ID 占位）；
5. 一份简短的 `NOTES.md`：记录 QEMU 启动参数结论、EL2 自检结果、GICv3 初始化要点、以及"本阶段发现的需要在 Phase 1 修正的架构问题"清单。

