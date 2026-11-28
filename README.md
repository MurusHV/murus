<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# Murus

Murus 是一个面向车载 ARM 平台的 **Type-1（裸机、EL2 常驻）Hypervisor**，采用**静态分区分离内核**路线，以 Rust `no_std` 实现，许可证 [Apache-2.0](./LICENSE)。

本仓库当前处于 **Phase 0**：在 QEMU（aarch64 `virt` 机型）上验证「EL2 启动 + 静态分区双 VM + 最小虚拟化核心」这条最小架构链路的可行性，**不实现设备虚拟化**。长期目标是 certification-ready 的开源项目（对齐 [Ferrocene](https://ferrocene.dev/) 认证子集，见 [`doc/ferrocene-certified-subset.md`](./doc/ferrocene-certified-subset.md)）。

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
| `make clean` | 清理构建产物 |

`make run` 的预期输出：

```
[Murus] Type-1 hypervisor booting (Phase 0)
[Murus] running at EL2 on aarch64
[Murus] entering VM0 (timer-driven preemption every 1ms)
[hypercall] vm0 LOG 0x50001000
[switch 1] vm=0 counter=66
[hypercall] vm1 LOG 0x60001000
[switch 2] vm=1 counter=61896
...
[Murus] TEST PASS (switches = 12)
```

### 静态审计：fp-audit

hypervisor 运行在 EL2，只要自身**一条 FP/SIMD 指令都不执行**，客户机浮点上下文（V0–V31、FPCR、FPSR）在「陷入 EL2 → 返回客户机」期间天然保持，无需在 trap 路径上保存/恢复。`tools/fp-audit.sh` 反汇编最终 ELF 的**可执行段**，保证 0 条 FP/SIMD/SVE 指令（退出码 0）：

```sh
tools/fp-audit.sh        # 自动扫描 target/ 下的 aarch64 ELF
tools/fp-audit.sh -v path/to/kernel.elf
```

## 目录结构

```
Cargo.toml             # Cargo workspace（resolver = "2"）
Makefile               # build/run/test/debug/test-run/clean
rust-toolchain.toml    # 锁定 rustc 1.99.1（对齐 Ferrocene 26.11）
LICENSE / NOTICE       # Apache-2.0
crates/
  hv-core/             # 架构层：入口、stage-2、VM、上下文切换、调度、IPC、Platform trait
  platform-qemu-virt/  # 平台层：PL011、GICv3、EL2 定时器、内存布局常量；产出最终镜像
  guest-stub/          # 嵌入的 EL1 bare-metal stub（单独 ELF，include_bytes! 嵌入）
doc/                   # 架构决策、认证子集、需求规范、AoU 假设、调研
  requirements.md      # 需求编号规范 + doc-comment 模板 + 状态机约定
  aou-assumptions.md   # AoU（环境/硬件假设）清单
tools/
  fp-audit.sh          # FP/SIMD 反汇编硬门禁
  ferrocene-check.sh   # Ferrocene 订阅者自检脚本（非本项目 CI 硬性验收）
lab/                   # 探索性实验（hello-aarch64 等，非交付物）
sources/               # 调研期间抓取的资料（非交付物）
```

## Phase 0 范围声明

**已实现：**

* EL2 启动入口（`CurrentEL` 自检，非 EL2 停机）+ BSS 清零 + 栈初始化；
* stage-2 页表（4KB 颗粒、32 位 IPA、2 级 walk、2MB block 恒等映射，构建器为可主机侧单元测试的纯函数）；
* 静态分区双 VM（VM0 @ 0x50000000 / VM1 @ 0x60000000，各 256MB），guest 二进制 `include_bytes!` 嵌入并在启动时加载；
* EL1 guest 上下文保存/恢复（`ERET` 进入 guest，`hvc` 主动陷入）；
* 最小 GICv3（物理侧，仅 CPU0）+ EL2 物理定时器 `CNTHP`（PPI 26）驱动 1ms 时间片轮转；
* 固定轮转调度 + 每次切换打印 `[switch N] vm=... counter=...`；
* 共享内存 IPC 桩（环形缓冲 + 读写索引的常量布局，未实现协议）；
* PL011 轮询串口、semihosting `SYS_EXIT` 确定性退出、`TEST PASS`。

**明确不做（Phase 0 非目标）：**

virtio 设备与后端、SMMU/IOMMU、多核 SMP、真板移植、动态分配器（`alloc`）、声明式配置格式与验证器、自动化需求追踪矩阵工具、Linux guest、**vGIC / vTimer（guest 虚拟中断投递，移到 Phase 1）**、GICv4 特性、性能基准套件。

## 文档

* 需求编号规范、doc-comment 模板、需求状态机与变更管理约定 → [`doc/requirements.md`](./doc/requirements.md)
* AoU（环境/硬件假设）清单 → [`doc/aou-assumptions.md`](./doc/aou-assumptions.md)
* 架构决策记录（ADR） → [`doc/architecture-decisions.md`](./doc/architecture-decisions.md)
* 项目愿景与路线图 → [`doc/project-vision.md`](./doc/project-vision.md)
* Ferrocene 认证子集 → [`doc/ferrocene-certified-subset.md`](./doc/ferrocene-certified-subset.md)
* 开发过程记录（QEMU 参数结论、EL2 自检结果、GICv3 要点、Phase 1 待修问题） → [`NOTES.md`](./NOTES.md)

## 贡献

见 [`CONTRIBUTING.md`](./CONTRIBUTING.md)。分支模型采用 git-flow（`main` + `develop` + `feature/release/hotfix`），详见同文件。
