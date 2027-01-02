<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# Murus

**Murus 是一个用 Rust 编写的车载 Type-1 Hypervisor**，运行在 ARMv8-A 的 EL2。它把一颗 SoC 的 CPU 核、内存、中断和设备访问静态划分给多个虚拟机（VM），让安全关键域和通用域在同一颗芯片上共存，同时保留清晰的隔离边界和可追溯的证据。

当前代码完成 **Phase 1（QEMU 4-VM 参考形态，M1–M5）**、2026-12-22 重构批次 1–7 与 **Phase 1.5 的 4-VM 独立系统镜像（ADR-019 / M6–M9）**；真板平台、真实安全岛与车规认证属于 Phase 2。当前交付是 **QEMU 参考实现**，不是可装车的车机产品。

本文件是项目入口：先说明 Murus 是什么、为什么做、怎么工作，再给出最小运行路径。使用细节见 [`doc/user/`](./doc/user/)，完整文档地图见 [`doc/README.md`](./doc/README.md)。

## Murus 是什么

Hypervisor（虚拟机监控器）是运行在硬件和客户机操作系统之间的隔离层。**Type-1** 指它直接运行在处理器虚拟化扩展上，不需要先启动一个宿主操作系统。在 ARM 上，Murus 运行于 EL2，客户机的内核运行在 EL1。

对不熟悉虚拟化的读者，可以把它理解为一块 SoC 上的“隔断”：每个 VM 在独立的 CPU 时间、内存和中断环境中运行，任何跨 VM 的内存访问、设备访问或中断投递都必须经过 hypervisor 显式放行。

Murus 当前提供：

- **静态分区**：每个 vCPU 绑定到指定物理核（pCPU），需要多个 vCPU 的通用 VM 使用固定时间预算的 TDM；
- **硬件隔离**：stage-2 页表隔离内存，SMMU 约束外设 DMA，vGIC/vTimer 管理虚拟中断和定时器；
- **设备共享**：guest 使用 virtio 前端，服务 VM 提供后端，设备通知经 hypervisor 转发；
- **独立系统镜像**：4 个 VM 各自使用独立构建/包装的镜像，经静态 staging 区装载并由 EL2 启动期校验；hypervisor ELF 不再内嵌 guest 镜像；
- **认证就绪的工程方式**：声明式配置、构建期校验、需求与测试的双向追踪、故障注入和可追溯证据；
- **QEMU 参考形态**：4 个 VM 的完整组合，用于验证产品形态的代码路径与组合不退化。

## 为什么需要 Murus

现代汽车电子正在从“多个物理 ECU 盒子”走向“一颗 SoC 承载多个域”。智驾、座舱和基础服务共享 CPU、内存、网络与存储，但安全关键功能仍然要求：**通用域的崩溃、越界访问或错误 DMA，不能延迟、阻塞或破坏安全域**。这种免干扰（freedom from interference）不能只靠软件约定，需要硬件隔离、hypervisor 强制执行，以及一套能被人和工具检查的论证。

Murus 的设计判断是：

- **静态分区优先于通用调度**：固定 pCPU 绑定和固定 TDM 预算牺牲了部分灵活性，换取可预测性和更小的认证论证面；项目明确不做动态调度、超分（overcommit）、live migration 和多核负载均衡；
- **内存安全前置**：hypervisor 核心用 Rust `no_std` 编写，`unsafe` 被限制在明确的架构/平台边界，工具链按 Ferrocene 基线约束，目标是把一部分安全证据从“事后测试”前移到编译期；
- **证据与代码同等重要**：需求编号进入模块和测试，测试可生成追踪矩阵，故障注入、平台边界检查和 unsafe 清单都进入门禁；认证准备不是交付后再补的材料；
- **接口跟随行业收敛**：设备模型以 virtio 和 SOAFEE/GENIVI 的 AVP（Automotive Virtual Platform Specification）接口为合同，平台差异隔离在 `platform-*` crate，不进入 hypervisor 核心策略；
- **QEMU 先行**：先在 QEMU virt 上固化机制、场景和证据，再走向真板；这条路线避免把“能启动”误当成“已证明隔离”。

## Murus 怎么工作

Murus 的核心思路是**配置先行，EL2 执行**：

1. **构建期**：`murus-config` 解析声明式 TOML，检查 VM 的 CPU 绑定、内存区间、staging 镜像区间、TDM 预算、设备与中断配置；通过校验后，把配置编译进 hypervisor。各 VM 镜像在构建期包装为 MURU 格式，由 QEMU 加载器（真板由引导器）预置到静态配置的 staging 区；hypervisor ELF 不再内嵌 guest 镜像。
2. **启动期**：Murus 从 EL2 启动，先校验全部 VM（含 shim）的 staging 镜像，再按配置建立 VM、stage-2 页表和 vGIC/vTimer 状态，把各 vCPU 绑定到 pCPU，然后进入客户机；校验失败整机拒绝启动。冷启动、PSCI `CPU_ON` 二次拉起、`reset_vm` 重建与 SMMU 锁定后的现场装载共用同一套镜像校验/装载 helper（冷启动、重置与 SMMU 路径校验并拷贝；CPU_ON 只重新校验，不覆盖运行中的 VM 内存）。
3. **运行期**：客户机处理自己的业务；只有发生异常陷入、中断、VM 切换、设备通知或跨 VM 访问时，才进入 EL2。越界内存访问、未授权 MMIO 和错误 DMA 会在这里变成可观测的 fault，而不是影响其他 VM 的任意行为。

当前的 4-VM 参考配置如下（`qemu-4vm` / `qemu-4vm-full`；全 stub 冒烟与含 Linux 占位 guest 的产品形态场景共用这个角色划分）：

| VM | 角色（验证占位） | vCPU / pCPU | 说明 |
| --- | --- | --- | --- |
| `primacy` | 安全关键域 | 1 / pCPU0 独占 | stub；安全目标是 ASIL-D，当前不是认证状态 |
| `service` | 服务域、设备后端 | 1 / pCPU1 独占 | Linux；提供 virtio/SMMU 后端与审计通路 |
| `guest1` | 通用负载（智驾占位） | 1 / pCPU2 独占 | Linux（产品形态场景） |
| `guest2` | 通用负载（座舱占位） | 2 / pCPU3 TDM | Linux；2 个 vCPU 静态分时 |

表中的“智驾/座舱”只是当前验证形态的占位映射，不是 Murus 对车载 OS 或产品形态的选型。`qemu-4vm-full` 是启用了 TDM、IPC、virtio、SMMU/PCIe 与 console 的产品形态累积参考场景；单功能配置用于定位和回归分解。

含 Linux 的配置按 VM 角色选择独立镜像：`service`/`guest1`/`guest2`
分别使用 `service-linux.img`/`guest1-linux.img`/`guest2-linux.img`，
`primacy` 在 10 份配置中是 `primacy-stub.img`；`qemu-4vm-irq` 的
primacy 需要运行 Linux IRQ 自测，使用 `guest1-linux.img`。
`qemu-4vm.toml` 保持 4 个 stub，使用构建生成的 `guest-stub.mimg`。

### 仓库结构

| 路径 | 内容 |
| --- | --- |
| `crates/hv-core` | 平台无关的 hypervisor 核心：VM 与调度、stage-2、vGIC/vTimer、IPC、SMMU 状态机等 |
| `crates/platform-qemu-virt` | QEMU virt 平台适配与 `qemu-4vm*.toml` 参考配置 |
| `crates/config-tool` | 构建期 TOML 解析、校验与代码生成（`murus-config`） |
| `crates/guest-stub`、`crates/smmu-shim` | 免工件冒烟用的 guest 桩；服务 VM 的 SMMU 初始化 shim |
| `doc/user/`、`tools/`、`scenarios.json` | 用户文档、场景测试与门禁工具、场景真值 |

## 怎么运行 Murus

### 前置

- **主机**：Linux 或 macOS；本机开发环境实测 QEMU 11.1.3，CI 固定并断言 10.2.1。
- **Rust**：`rust-toolchain.toml` 固定 1.99.1（Ferrocene 基线），`cargo` 在 `~/.cargo/bin`。
- **基础工具**：Python 3、GNU make、QEMU（`qemu-system-aarch64`）。
- **clang**：`guest-stub` / `smmu-shim` 的 EL1 入口汇编要求 clang 兼容汇编器；仅装普通 GCC `cc` 不够。
- **Linux guest 场景**：与 `murus` 同级检出 `guests` 和 `service-vm`，并在工作区根执行一次 `guests/scripts/build-all.sh`（脚本不依赖当前目录，也可在 `murus/` 下调用）；该命令生成 `../tarball/artifacts/` 与 `SHA256SUMS`（构建产物，不提交 Git）。musl 交叉工具链与 guest 工件构建链见 [toolchain-setup.md](https://github.com/MurusHV/docs/blob/develop/murus-archive/design/toolchain-setup.md)。
- **故障注入场景**：另需 aarch64 gdb（CI 使用 `gdb-multiarch`）。

### 最短路径：先确认 hypervisor 能启动

以下命令都在 `murus/` 下执行。`qemu-4vm-smoke` 不需要 guest 工件：

```sh
make help                                  # 从 scenarios.json 列出场景与判据
make test SCENARIO=qemu-4vm-smoke          # 4 VM 全 stub 冒烟，期望 TEST PASS
```

`make help` 才是可执行场景的单一真值；`make test` 会在失败时打印日志尾部，日志在 `target/test-<scenario>-logs/`。

### 完整产品形态：构建 guest 工件后验证组合

```sh
# 在工作区根（与 murus/ 同级）执行一次；也可在 murus/ 下调用 ../guests/scripts/build-all.sh
guests/scripts/build-all.sh

# 回到 murus/
make test SCENARIO=qemu-4vm-full          # TDM + IPC + virtio + SMMU/PCIe + console
```

`make build` 只交叉编译 hypervisor，不构建 guest 工件；`make run` / `make test SCENARIO=<scenario>` 也不会自动重建 guest 工件。需要 Linux guest 的场景必须先把 `tarball/artifacts/` 准备好。

### 交互 console

`qemu-4vm-console` 也需要 guest 工件。先在一个终端启动：

```sh
make run SCENARIO=qemu-4vm-console
```

再开一个终端连接 console。`stty raw -echo` 关闭本终端的行缓冲、回显和信号处理，避免 escape 前缀或控制字符被本地终端吞掉；`stty opost onlcr` 单独恢复输出侧的 CR/LF 转换，使只发送 LF 的输出（如 primacy 裸机 stub 的心跳）也能回到行首，macOS 上尤其需要；`nc` 结束后用 `stty sane` 恢复终端：

```sh
stty raw -echo; stty opost onlcr; nc 127.0.0.1 4444; stty sane
```

端口默认是 4444，可用 `CONSOLE_PORT` 覆盖（例如 `CONSOLE_PORT=5555 make run SCENARIO=qemu-4vm-console`，连接时也改用 5555）。运行 QEMU 的第一个终端同时是 QEMU monitor，输入 `quit` 退出 QEMU；退出连接后若第二个终端仍处于 raw 模式，可在其中手动执行 `stty sane`。console 焦点、escape 前缀和日志开关见 [`doc/user/console.md`](./doc/user/console.md)。

### 其他常用命令

| 命令 | 作用 |
| --- | --- |
| `make check` | 主机门禁：fmt、clippy、单测、doctest、场景元数据、追溯、平台边界、FP/unsafe 等；不启动 QEMU，也不构建 guest 工件 |
| `make test` | 只跑主机单元测试（`murus-hv-core` 与 `murus-config`） |
| `make build` | 交叉编译 release hypervisor（`aarch64-unknown-none`） |
| `make debug SCENARIO=<scenario>` | 以 gdb stub 暂停启动 QEMU（需要 aarch64 gdb） |
| `make clean` | 删除 Cargo 构建输出，不删除 `tarball/artifacts/` |

`make check` 在缺少 `cargo-deny`、`cargo-geiger` 或 `reuse` 时会打印 `SKIP`；PR 前以 CI 或安装工具后的完整结果为准。每个命令的构建范围、连接方式、日志和失败后下一步，见 [`doc/user/quickstart.md`](./doc/user/quickstart.md)。

## 当前状态

- Phase 1（M1–M5）已完成：QEMU 4-VM 参考形态可运行；2026-12-22 重构的批次 1–7 已完成，覆盖 SMMU、IPC 多端点、console/单 UART、CI 与文档收口、中断准入（INV-7）、故障遏制（INV-9）、复位一致性（INV-10）和外部单 VM 重启接口（ADR-018）。
- Phase 1.5（M6–M9，2026-12-31 收口）已完成：4 个 VM 各自独立的角色镜像（`primacy-stub.img`/`service-linux.img`/`guest1-linux.img`/`guest2-linux.img`）经静态 staging 区装载，hypervisor ELF 由 12,781,480 字节降至 290,328 字节（约 97.73%）；冷启动、PSCI `CPU_ON`、`reset_vm` 与 SMMU 锁定后装载共用镜像校验/装载 helper；11 份含 Linux 配置已切到角色镜像，22 个 QEMU 场景通过（含 staging 缺陷拒绝、重载拒绝与 staging 不映射证据）。真板引导器/保留内存/安全启动链与真板实测数字保持「真板待验」。
- 目前可验证的能力包括：4-VM 启动与切换、5 vCPU / 4 pCPU 的固定 TDM、stage-2 故障隔离、SMMU/PCIe、virtio blk/net/serial、6 条 IPC 通道、双 UART 与单 UART console、故障注入与单 VM 重启、4 个 VM 各自独立的角色镜像与 staging 校验/重载证据。
- CI 有两个逻辑 job：`build-and-test`（所有 PR/push/手动/nightly，运行主机门禁与免工件场景）和 `qemu-guest-scenarios`（push `develop`/nightly/手动，构建一次 guest 工件后运行全部需工件场景）。
- Phase 2 仍待完成：真板平台（含 RK3588S 目标）、真实安全岛传输/认证、安全手册与证据包、自动恢复策略。登记见 [`phase2-preflight.md`](https://github.com/MurusHV/docs/blob/develop/murus-archive/design/phase2-preflight.md)。

## 范围与限制

- 当前是 **QEMU 验证/预览形态**，不是可量产或可装车的产品；QEMU 上的结果只说明机制与组合关系，不等同于真板实时性结论。
- 除明确的 Linux guest 场景外，guest 内容是占位镜像；角色到车载业务位的映射只是验证占位，不代表 OS/显示栈选型。
- ASIL-D 是安全目标，不是认证状态；安全 VM 的 OS 和显示栈由集成方选择，属于 Murus 范围之外。
- Murus 只做静态分区和固定 TDM，不做动态调度、overcommit、live migration、多核负载均衡或 x86；这是项目定位，不是待补功能。
- 工具链当前按 Ferrocene 基线约束，但“可认证/认证就绪”不等于已经取得任何车规证书；真板工作、SMMU 真板攻击面、真实用户态集成和认证证据包的最终状态属于 Phase 2。

## 文档地图

- **使用者**：
  - [`doc/user/quickstart.md`](./doc/user/quickstart.md)：命令语义、构建范围、前置、运行连接、期望输出、日志位置和失败后的下一步；
  - [`doc/user/scenarios.md`](./doc/user/scenarios.md)：全部场景、配置、工件依赖与断言；
  - [`doc/user/console.md`](./doc/user/console.md)：UART、console 焦点、escape 与退出；
  - [`doc/user/troubleshooting.md`](./doc/user/troubleshooting.md)：常见失败与定位。
- **开发与贡献**：
  - [`CONTRIBUTING.md`](./CONTRIBUTING.md)：分支模型、提交约定、门禁与 CI 的对应关系；
  - [`NOTES.md`](./NOTES.md)：架构要点与 Phase 1 实测记录（含历史细节）；
  - [`CHANGELOG.md`](./CHANGELOG.md)：版本、命令/配置改名与迁移对照；
  - [工具链与 guest 工件构建链](https://github.com/MurusHV/docs/blob/develop/murus-archive/design/toolchain-setup.md)。
- **设计与认证证据**：设计、需求、认证证据、审计、调研、阶段提示词与重构交接包已迁往 docs 仓库 `murus-archive/`，索引见 [`murus-archive/README.md`](https://github.com/MurusHV/docs/blob/develop/murus-archive/README.md)。

## 许可与作者

Murus 主仓的代码与文档以 Apache-2.0 发布，见 [`LICENSE`](./LICENSE)。

Murus contributors：Aningsk、DeepSeek
