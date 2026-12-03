<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# Murus

Murus 是一个面向车载 ARM 平台的 **Type-1（裸机、EL2 常驻）Hypervisor**，采用**静态分区分离内核**路线，以 Rust `no_std` 实现，许可证 [Apache-2.0](./LICENSE)。

本仓库当前处于 **Phase 0**：在 QEMU（aarch64 `virt` 机型）上验证「EL2 启动 + 静态分区双 VM + 最小虚拟化核心」这条最小架构链路的可行性，**不实现设备虚拟化**。长期目标是 certification-ready 的开源项目（对齐 [Ferrocene](https://ferrocene.dev/) 认证子集，见 [`doc/ferrocene-certified-subset.md`](./doc/ferrocene-certified-subset.md)）。

版本号以 `Cargo.toml` 的 `[workspace.package] version` 与 git tag 为准；`main` 只接收 `release/*` 与 `hotfix/*` 的合并，日常开发在 `develop`（流程见 [`CONTRIBUTING.md`](./CONTRIBUTING.md)）。

## 架构一句话图

```
+-------------------------------------------------------------+
|  guest-stub (EL1)          guest-stub (EL1)                 |
|  VM0 @ 0x50000000          VM1 @ 0x60000000                 |
|  （各自独立分区 + 计数器）   （各自独立分区 + 计数器）          |
+-------------------------------------------------------------+
        ^  ERET 进入             ^  ERET 进入
        |  hvc / 定时器中断陷入   |  hvc / 定时器中断陷入
+-------------------------------------------------------------+
|  murus-hv-core（架构层，板级无关）                            |
|    入口、stage-2 页表构建器、VM 抽象、EL1 上下文切换、调度、    |
|    IPC 布局、Platform trait                                  |
+-------------------------------------------------------------+
|  murus-platform-qemu-virt（平台层，QEMU virt 板级）           |
|    PL011、GICv3（物理侧）、EL2 物理定时器、内存布局常量        |
+-------------------------------------------------------------+
|  QEMU virt (aarch64, EL2, GICv3, PL011)                     |
+-------------------------------------------------------------+
```

crate 边界原则：`murus-hv-core` **不包含任何 MMIO 地址与平台寄存器细节**，板级信息全部由 `murus-platform-qemu-virt` 通过 `Platform` trait 注入。

## 构建与运行

> 前置：`cargo`/`rustc` 位于 `~/.cargo/bin`（见 [`doc/toolchain-setup.md`](./doc/toolchain-setup.md)）；QEMU 位于 `~/.local/qemu/bin/qemu-system-aarch64`（或 PATH 上）。Makefile 已按绝对路径探测，无需手动改 PATH。

| 命令 | 作用 |
| --- | --- |
| `make build` | 构建 hypervisor（`aarch64-unknown-none`，release） |
| `make run` | QEMU 交互运行：打印 EL2 banner + 双 VM 调度行，Ctrl-A 后按 `x` 退出 |
| `make test` | 主机侧单元测试（`cargo test -p murus-hv-core`） |
| `make debug` | QEMU 挂起并启动 GDB stub（`localhost:1234`） |
| `make test-run` | 确定性运行：切换 12 次后 semihosting 退出并输出 `TEST PASS`（CI 用） |
| `make test-inject` | 故障注入回归：用 gdb 破坏 VM0 的计数器基址，断言 stage-2 fault 被隔离并输出 `TEST FAIL (vm halted = 0x1, …)`、QEMU 以 guest 退出码 4 结束（需 aarch64 版 gdb，自动探测或 `GDB=/path/to/gdb` 指定） |
| `make clean` | 清理构建产物 |

`make run` 的预期输出（计数器与 CNTPCT 数值随运行时刻变化）：

```
[Murus] Type-1 hypervisor booting (Phase 0)
[Murus] running at EL2 on aarch64
[Murus] entering VM0 (timer-driven preemption every 1ms)
[hypercall] vm0 LOG 0x50001000
[switch 1] vm=0 counter=461088 cntpct=0x23258f reload=0x0..0x0
[hypercall] vm1 LOG 0x60001000
[switch 2] vm=1 counter=397404 cntpct=0x25f4a2 reload=0x25f1d8..0x25f1df
...
```

`[switch N]` 行字段：`vm`（刚被切出的 VM）、`counter`（该 VM 计数器读数）、`cntpct`（切换时刻 `CNTPCT_EL0`）、`reload`（上一次切换时 `CNTHP_CVAL_EL2` 重装前后的物理计数器读数，`before..after`）。`make run` **不会**打印 `TEST PASS` 也不会自行退出；`TEST PASS` 只出现在 `make test-run` 的确定性运行里（12 次切换后 semihosting `SYS_EXIT(0)`）。

## 质量门禁

CI（[`.github/workflows/ci.yml`](./.github/workflows/ci.yml)）与本机命令一一对应，全部通过才允许合并：

| 门禁 | 命令 | 判据 |
| --- | --- | --- |
| 构建 | `make build` | 交叉编译零警告（`missing_docs` 由 workspace lints 强制） |
| 单元测试 | `cargo test -p murus-hv-core` | 24 项通过（stage-2 构建器、调度、布局、IPC 等纯函数） |
| doctest | `cargo test --doc --workspace` | 19 项示例全部通过 |
| Clippy（交叉） | `cargo clippy --target aarch64-unknown-none --workspace --lib --bins -- -D warnings` | rc=0 |
| Clippy（主机） | `cargo clippy -p murus-hv-core --all-targets -- -D warnings` | rc=0 |
| FP/SIMD 静态审计 | `tools/fp-audit.sh` | 可执行段 0 条 FP/SIMD/SVE，rc=0 |
| 集成测试 | `make test-run` | `TEST PASS (switches = 12)`，QEMU 退出码 0 |
| 故障注入回归 | `make test-inject` | `guest fault` + `TEST FAIL (vm halted = 0x1…)`，QEMU 退出码 4 |
| 许可证/依赖策略 | `cargo deny check`（[`deny.toml`](./deny.toml)） | advisories/bans/licenses/sources 全 ok |
| unsafe 落点清单 | `python3 tools/unsafe_check.py` | 源码扫描落点与 [`tools/unsafe-inventory.tsv`](./tools/unsafe-inventory.tsv) 集合相等（当前 61 处） |
| unsafe 圈禁 | `cargo geiger --manifest-path "$PWD/crates/guest-stub/Cargo.toml" --output-format Json` | 递归取全部 `forbids_unsafe` 均为 `true` |
| 许可合规 | `python3 -m reuse lint` | 全部文件带 SPDX 头与版权信息，rc=0 |

E1 文档覆盖口径（`grep` 计数与本机等价复现命令）见 [`doc/requirements.md`](./doc/requirements.md) §6。

## 静态审计：fp-audit

hypervisor 运行在 EL2，只要自身**一条 FP/SIMD 指令都不执行**，客户机浮点上下文（V0–V31、FPCR、FPSR）在「陷入 EL2 → 返回客户机」期间天然保持，无需在 trap 路径上保存/恢复。`tools/fp-audit.sh` 反汇编最终 ELF 的**可执行段**，保证 0 条 FP/SIMD/SVE 指令（退出码 0）：

```sh
tools/fp-audit.sh        # 自动扫描 target/ 下的 aarch64 ELF
tools/fp-audit.sh -v path/to/kernel.elf
```

## 目录结构

```
Cargo.toml             # Cargo workspace（resolver = "2"，版本与 lints 单源）
Cargo.lock             # 仅含本 workspace 的 3 个 crate（零第三方依赖）
CHANGELOG.md           # 按版本归档的变更记录
Makefile               # build/run/test/debug/test-run/test-inject/clean
rust-toolchain.toml    # 锁定 rustc 1.99.1（对齐 Ferrocene 26.11）
.cargo/config.toml     # 交叉目标 rustflags（static relocation）
LICENSE                # 符号链接 → LICENSES/Apache-2.0.txt
LICENSES/              # REUSE 许可全文
NOTICE                 # 版权与第三方声明
REUSE.toml             # REUSE 注解（Cargo.lock 等生成文件）
deny.toml              # cargo-deny 策略（许可证白名单、advisory 策略）
.github/workflows/     # CI（构建、测试、门禁、审计）
crates/
  hv-core/             # 架构层：入口、stage-2、VM、上下文切换、调度、IPC、Platform trait
  platform-qemu-virt/  # 平台层：PL011、GICv3、EL2 定时器、内存布局常量；产出最终镜像
  guest-stub/          # 嵌入的 EL1 bare-metal stub（entry.s 汇编 + Rust panic 占位）
doc/                   # 设计、需求、决策、认证与调研文档（见下节）
tools/
  fp-audit.sh              # FP/SIMD 反汇编硬门禁
  ferrocene-check.sh       # Ferrocene 订阅者自检脚本（非本项目 CI 硬性验收）
  inject-stage2-fault.sh   # 故障注入回归（gdb 破坏 guest 计数器基址）
  ram_mib.sh               # 从 RAM_SIZE_MIB 派生 QEMU -m 值（单一真值）
  unsafe_sites.py          # unsafe 落点扫描探针（--sites / --density）
  unsafe-inventory.tsv     # unsafe 落点清单（分类 + 论证指针）
  unsafe_check.py          # 探针与清单的集合相等校验（CI 硬门）
```

## Phase 0 范围声明

**已实现：**

* EL2 启动入口（`CurrentEL` 自检，非 EL2 打印错误并以退出码 2 停机）+ BSS 清零 + 栈初始化；
* stage-2 页表（4KB 颗粒、32 位 IPA、2 级 walk、2MB block 恒等映射，构建器为可主机侧单元测试的纯函数；`MemAttr[3:0]` 按 Arm DDI 0487 Table D8-96 直接编码，RAM 用 Normal WB）；
* 静态分区双 VM（VM0 @ 0x50000000 / VM1 @ 0x60000000，各 256MB；分区内偏移：代码 `+0x0`、计数器 `+0x1000`、共享 IPC 区 `+0x2000`、EL1 栈顶 `+0x8000`），guest 二进制 `include_bytes!` 嵌入并在启动时加载；
* EL1 guest 上下文保存/恢复（`ERET` 进入 guest，`hvc` 主动陷入）；
* 最小 GICv3（物理侧，仅 CPU0）+ EL2 物理定时器 `CNTHP`（PPI 26）驱动 1ms 时间片轮转，每次切换都重装绝对到期时间（`CNTHP_CVAL_EL2`）；
* 固定轮转调度 + 每次切换打印 `[switch N] vm=… counter=… cntpct=… reload=…`；
* hypercall：`hvc #0` 主动让出、`hvc #1` 日志；未知立即数返回错误值而不终止整机；
* 故障隔离：guest 触发同步异常时按分区终止该 VM 并继续调度（`TEST FAIL` + 退出码 4；全部 VM 终止时退出码 5），并提供 `make test-inject` 回归用例；
* 共享内存 IPC 桩（环形缓冲 + 读写索引的常量布局，未实现协议）；
* PL011 轮询串口、semihosting `SYS_EXIT` 确定性退出、`TEST PASS`；
* 工程质量门禁：workspace 级 `missing_docs`、clippy（交叉/主机）、doctest、FP/SIMD 静态审计、`cargo deny`、REUSE 合规、unsafe 落点清单集合相等。

**明确不做（Phase 0 非目标）：**

virtio 设备与后端、SMMU/IOMMU、多核 SMP、真板移植、动态分配器（`alloc`）、声明式配置格式与验证器、自动化需求追踪矩阵工具、Linux guest、**vGIC / vTimer（guest 虚拟中断投递，移到 Phase 1）**、GICv4 特性、性能基准套件。

## 文档

* 变更记录（按版本归档） → [`CHANGELOG.md`](./CHANGELOG.md)
* 需求编号规范、doc-comment 模板、需求状态机与变更管理约定、E1 覆盖表 → [`doc/requirements.md`](./doc/requirements.md)
* AoU（环境/硬件假设）清单 → [`doc/aou-assumptions.md`](./doc/aou-assumptions.md)
* 架构决策记录（ADR） → [`doc/architecture-decisions.md`](./doc/architecture-decisions.md)
* 项目愿景与路线图 → [`doc/project-vision.md`](./doc/project-vision.md)
* Ferrocene 认证子集 → [`doc/ferrocene-certified-subset.md`](./doc/ferrocene-certified-subset.md)
* 工具链安装与版本锁定记录 → [`doc/toolchain-setup.md`](./doc/toolchain-setup.md)
* 开发过程记录（QEMU 参数结论、EL2 自检结果、GICv3 要点、Phase 1 待修问题） → [`NOTES.md`](./NOTES.md)
* Phase 0 任务提示词 → [`doc/prompt-phase0.md`](./doc/prompt-phase0.md)
* 背景调研：车机 Hypervisor 的 Rust 实现取舍 → [`doc/车机Hypervisor调研-Rust实现.md`](./doc/车机Hypervisor调研-Rust实现.md)
* 背景调研：车载 Hypervisor 生态为何分散 → [`doc/hypervisor-ecosystem-fragmentation.md`](./doc/hypervisor-ecosystem-fragmentation.md)
* 背景调研：车载功能安全认证的成本与商业现实 → [`doc/functional-safety-certification.md`](./doc/functional-safety-certification.md)
* 历史文档：文档核查报告（2026-11-24） → [`doc/核查报告-2026-11-24.md`](./doc/核查报告-2026-11-24.md)；调研写作提示词 → [`doc/prompt.md`](./doc/prompt.md)

## 贡献

见 [`CONTRIBUTING.md`](./CONTRIBUTING.md)。分支模型采用 git-flow（`main` + `develop` + `feature/release/hotfix`），详见同文件。
