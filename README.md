<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# Murus

Murus 是一个面向车载 ARM 平台的 **Type-1（裸机、EL2 常驻）Hypervisor**，采用**静态分区分离内核**路线，以 Rust `no_std` 实现，许可证 [Apache-2.0](./LICENSE)。

本仓库当前处于 **Phase 1（M1–M5 已完成）**：在 QEMU（aarch64 `virt` 机型，`-smp 4`）上验证配置驱动的多 VM 分区隔离、构建期配置验证器、定稿 guest 镜像格式、每 VM 虚拟 PL011 与 VM 标签汇聚日志、真实关机/复位路径、每核调度与 PSCI、vGICv3/vTimer 虚拟中断、Linux guest 的 GICv3/DTB 引导，以及 virtio-mmio（blk/net/vsock）经服务 VM 的转发链和 QEMU 上的确定性验收测试；M4 的宿主 PCIe/SMMU program-then-lock 与 M5 的 4-VM/TDM 边缘超配、platform trait 冻结已落地（QEMU 级验证，真板留 Phase 2）。长期目标是 certification-ready 的开源项目（对齐 [Ferrocene](https://ferrocene.dev/) 认证子集，见 [`doc/ferrocene-certified-subset.md`](./doc/ferrocene-certified-subset.md)）。

版本号以 `Cargo.toml` 的 `[workspace.package] version` 与 git tag 为准；`main` 只接收 `release/*` 与 `hotfix/*` 的合并，日常开发在 `develop`（流程见 [`CONTRIBUTING.md`](./CONTRIBUTING.md)）。

## 架构一句话图

```
+----------------------------------------------------------------------------------+
|  guest-stub (EL1) × N（默认 3：instrument / adas / service）                       |
|  分区 base/size、UART MMIO、入口描述符均由构建期配置声明；各自计数器/日志互不串扰     |
+----------------------------------------------------------------------------------+
        ^ ERET 进入                 ^ 定时器中断陷入 / 虚拟 UART trap
+----------------------------------------------------------------------------------+
|  murus-hv-core（架构层，板级无关）                                                |
|    配置校验快照、stage-2 构建器、动态 VM 数、EL1 上下文、调度、                    |
|    虚拟 PL011 trap 模拟、Platform trait                                           |
+----------------------------------------------------------------------------------+
|  murus-platform-qemu-virt（平台层，QEMU virt）                                    |
|    PL011 UART0=hypervisor / UART1=共享 VM 后端、GICv3、EL2 定时器、              |
|    构建期 `murus-config` 生成配置快照 + 嵌入镜像                                   |
+----------------------------------------------------------------------------------+
|  QEMU virt (aarch64, EL2, GICv3, PL011×2)                                        |
+----------------------------------------------------------------------------------+
```

crate 边界原则：`murus-hv-core` **不包含任何 MMIO 地址与平台寄存器细节**，板级信息全部由 `murus-platform-qemu-virt` 通过 `Platform` trait 注入。

## 构建与运行

> 前置：`cargo`/`rustc` 1.99.1（`aarch64-unknown-none`）位于 `~/.cargo/bin`；`clang` 用于汇编 guest-stub/smmu-shim 的 EL1 入口；QEMU 位于 `~/.local/qemu/bin/qemu-system-aarch64`（或 PATH 上）；Linux 工件还需要 `guests`/`service-vm` 与交叉/musl 工具链，详见 [`doc/toolchain-setup.md`](./doc/toolchain-setup.md)。Makefile 会探测常见路径，通常无需手工改 PATH。

先看三层命令：`make run` / `make console` 交互运行；`make test`、门禁命令验证宿主侧逻辑；`make test-*` 是 QEMU 端到端验收。下表优先列出语义名，括号内是兼容旧名：

| 命令 | 作用 | 前置与预期 |
| --- | --- | --- |
| `make build` | 构建 hypervisor（`aarch64-unknown-none`，release） | 只构建 hypervisor，不需要 Linux 工件 |
| `make run` | QEMU 交互运行默认 3 个 bare-metal stub VM | 与 `make test-*` 使用相同 QEMU 参数；QEMU 的串口 mux 接收 `Ctrl-A` 前缀，`Ctrl-A x` 退出；默认 stub 不含 shell |
| `make console` | 启动带 Linux 交互 shell 的 3 VM 场景（`m3-console.toml`） | 需 `../tarball/m3`；告警/控制台日志写到 `target/murus-hv-uart.log`，VM UART1 监听 `127.0.0.1:4444`；`make` 窗口是 QEMU monitor，`Ctrl-A x` 退出 QEMU（`Ctrl-C` 也可）；另开终端执行 `socat -,raw,echo=0 tcp:127.0.0.1:4444`，再用 `Ctrl-A 2`（ADAS）/`Ctrl-A 3`（service）聚焦；服务 VM shell 需要按一次 Enter 才显示提示符；`Ctrl-A 0` 只看日志，`Ctrl-A p` 暂停日志，`Ctrl-A ?` 查看帮助 |
| `make test-console` | 自动化 ADAS/service 交互 console 验收 | 需要 `../tarball/m3`，无需人工操作 |
| `make test` | 主机侧单元测试（`murus-hv-core` + `murus-config` 负向配置夹具） | 不需要 QEMU；`murus-config` 含 15 个非法/合法配置夹具 |
| `make test-run`（`test-smoke`） | 确定性运行：每个活跃核完成 12 轮切换后 semihosting 退出并输出 `TEST PASS` | QEMU；VM 串口写入 `target/murus-vm-uart.log`，启动日志含 `[vgic maint]`、三核 `[switch]` 与 VM 标签的 `psci`/`smc`/`guest`/`vtimer` |
| `make test-inject`（`test-stage2-fault`） | 用 gdb 破坏 VM0 计数器基址，断言 stage-2 fault 被隔离并输出 `TEST FAIL (vm halted = 0x1, …)`，QEMU 退出码 4 | 需要 aarch64 gdb，自动探测或 `GDB=/path/to/gdb` 指定 |
| `make test-inject-nested`（`test-nested-el2-fault`） | 嵌套 EL2 trap 路径故障注入，QEMU 退出码 5 | 同上 |
| `make test-ipc` | 通用 IPC 端到端：两个 bare-metal VM 经 8 KiB 静态共享通道与 `HVC #4` doorbell，sender 发送 `ping`，receiver 输出 `ipc recv ping` | QEMU；纯 stub 场景，不依赖 Linux 工件 |
| `make test-ipc-linux` | Linux VM 通用 IPC：host DTB 声明 `murus,ipc` 端点，内置驱动暴露 `/dev/murus-ipcN`，ADAS sender 与 service receiver 完成 `send PASS`/`recv PASS` | 需要 `../tarball/m3` |
| `make test-linux-virtio`（`test-m3`） | Linux + virtio 端到端：ADAS Linux 挂载 virtio-blk rootfs，net/vsock 内部往返 | 需要 sibling `guests`/`service-vm` 构建产物在 `../tarball/m3` |
| `make test-service-fault-isolation`（`test-m3-sa004`） | 服务故障隔离：共享页压测、服务 VM 停机 drop、越权 alias 写触发 guest fault | 需要 `../tarball/m3` |
| `make test-smmu-pcie`（`test-m4`） | M4：`iommu=smmuv3` 下服务 VM shim 配置→EL2 审计/锁定→锁定后写 fault→Linux 启动、PCIe 枚举与 host blk/net/serial 数据面 | 需要 QEMU `iommu=smmuv3` 与 `../tarball/m3` |
| `make test-smmu-audit-reject`（`test-m4-sa003`） | 审计失败注入：shim 写入越权流表项，EL2 拒绝锁定，服务 Linux 不进入 | 同上 |
| `make test-4vm`（`test-m5`） | 4 VM / TDM：boot、测量与确定性运行；`test-4vm-smp`、`test-tdm-budget`、`test-4vm-deterministic` 可单独运行 | 需要 `../tarball/m3`；测量数字仅 QEMU TCG 指示性数据 |
| `make debug` | QEMU 挂起并启动 GDB stub（`localhost:1234`） | 人工调试用 |
| `make clean` | 清理构建产物 | 不删除 Git 工件 |
| `make test-list` | 列出所有测试目标与语义别名 | 查看 `Makefile` 的 help 输出 |

QEMU 是 **Phase 1 的可复现参考平台**（提供 GICv3、SMMUv3 与虚拟化扩展），不是交付目标，也不是 Murus 对真板的架构假设。当前开发机使用 QEMU 11.1.3，CI 使用 Ubuntu 26.04 的 QEMU 10.2.1 并断言该上游版本；版本差异由 `test-*` 功能验收和启动时断言暴露。详见 [`doc/toolchain-setup.md`](./doc/toolchain-setup.md)。

### 跨仓库与 Linux guest 工件

Phase 1 的完整验收不只需要本仓库。六个仓库的检出与分支关系见 [`manifest`](https://github.com/MurusHV/manifest)（`repo init -u https://gitee.com/murus/manifest.git -b develop`，GitHub 镜像 `https://github.com/MurusHV/manifest.git`）；各仓库默认使用 `develop`，历史评审交付包 `review` 固定在 `main`。

构建顺序如下（在工作区根目录执行）：

```sh
# 工具链：Rust 1.99.1 + aarch64-unknown-none、aarch64-linux-gnu-gcc、aarch64-linux-musl-gcc、QEMU、内核构建依赖
# 具体版本与本地布局见 doc/toolchain-setup.md
guests/scripts/build-all.sh          # 构建 musl BusyBox / murus-service / 测试 / rootfs / initramfs / Linux Image / guest-linux.img / lock
make -C murus build                  # 构建 hypervisor
make -C murus test-m3                # 需要 ../tarball/m3 的 guest 工件
make -C murus test-m4                # 需要 QEMU iommu=smmuv3 与 guest 工件
make -C murus test-m5                # 4 VM / TDM
```

- `guests`：内核、BusyBox、initramfs/rootfs 与端到端 guest 测试，说明见 [`guests/README.md`](https://github.com/MurusHV/guests)。
- `service-vm`：服务 VM 的静态用户态与后端 daemon，说明见 [`service-vm/README.md`](https://github.com/MurusHV/service-vm)。
- 工件输出到工作区根的 `tarball/m3/`（不进入 Git），内核/BusyBox 源 tarball 也缓存在 `tarball/`，可预置以支持离线构建；`build-all.sh` 依赖同级的 `service-vm` 仓库，缺少它会失败。
- CI 会在全新 runner 上安装固件、交叉/musl 工具链并重新构建这些工件；本地缺少 `../tarball/m3` 时，`test-m3`/`test-m4`/`test-m5` 会明确报错而不是跳过。

### 配置夹具与里程碑关系

| 场景 | 配置文件（`crates/platform-qemu-virt/config/`） | 入口 |
| --- | --- | --- |
| 默认 3 stub / M1-M2 | `default.toml` | `make run`、`test-run` |
| M3 Linux + virtio | `m3.toml` | `test-linux-virtio` |
| M3 服务故障隔离 | `m3-sa004.toml` | `test-service-fault-isolation` |
| M3 交互 console | `m3-console.toml` | `make console`、`test-console` |
| M4 SMMU + host PCIe | `m4.toml` | `test-smmu-pcie` |
| M4 审计失败注入 | `m4-sa003.toml` | `test-smmu-audit-reject` |
| M5 4 VM / TDM | `m5.toml` | `test-4vm` |
| M5 预算测量 | `m5-measure.toml` | `test-tdm-budget` |
| bare-metal IPC | `ipc.toml` | `test-ipc` |
| Linux IPC | `ipc-linux.toml` | `test-ipc-linux` |

这些是**里程碑夹具**，不是自动叠加的产物。特别是 `m5.toml`（4 VM、5 vCPU、TDM）刻意不包含 M4 的 SMMU/PCIe host 设备，避免把尚未组件化的 Phase 2 合并场景提前硬编码；M4 的 SMMU 隔离与 M5 的 TDM 分时分别由各自验收覆盖。Phase 2 的累积参考配置与硬件后端边界见 [`doc/phase2-preflight.md`](./doc/phase2-preflight.md)。`guests` 工件由 sibling 仓库构建，缺失时相关目标会明确报错而不是静默跳过。

当前 `guests`、`service-vm`、`manifest`、`docs` 是 Phase 1 新增仓库，首个发布前工作分支只有 `develop`；`review` 的评审交付固定在 `main`。新增仓库的 `main` 治理流程见 [`CONTRIBUTING.md`](./CONTRIBUTING.md)：从首个稳定 `develop` 提交创建共享历史的 `main`（不是孤立空提交），保留 `main` 为受保护分支，并在 GitHub/Gitee 双远端同步；仓库清单与检出一致性由 `manifest/default.xml` 和 workspace 脚本负责。当前已补齐 `origin`（Gitee fetch + 双平台 pushurl）与命名 `gitee`/`github` 远端。

`make run` 的预期输出（计数器与 CNTPCT 数值随运行时刻变化）：

```
[Murus] Type-1 hypervisor booting
[Murus] running at EL2 on aarch64
[Murus] config name="default" hash=0x… vms=3 smp=1
[Murus] vm0 name="instrument" entry=0x50000000 uart=0xa000000 pcpu=0
[Murus] vm1 name="adas" entry=0x51000000 uart=0xa001000 pcpu=1
[Murus] vm2 name="service" entry=0x52000000 uart=0xa002000 pcpu=2
[Murus] entering VM0 (timer-driven preemption every 1ms)
[switch 1] vm=0 counter=… cntpct=0x… reload=0x0..0x0
[switch 2] vm=1 counter=… cntpct=0x… reload=0x…..
[switch 3] vm=2 counter=… cntpct=0x… reload=0x…..
...
```

VM 的串口输出走第二个 PL011（由 `-serial file:target/murus-vm-uart.log` 提供），每行带配置声明的 VM 标签：

```
[instrument] guest
[adas] guest
[service] guest
```

`[switch N]` 行最多保留最近 64 次切换（环形覆盖），这是有意的有界日志设计；行字段：`vm`（刚被切出的 VM）、`counter`（该 VM 计数器读数）、`cntpct`（切换时刻 `CNTPCT_EL0`）、`reload`（上一次切换时 `CNTHP_CVAL_EL2` 重装前后的物理计数器读数，`before..after`）。`make run` **不会**打印 `TEST PASS` 也不会自行退出；`TEST PASS` 只出现在 `make test-run` 的确定性运行里（12 次切换后 semihosting `SYS_EXIT(0)`）。

### 交互式 console 怎么用

`make console` 与 `make run` 演示的是**不同场景**：`make run` 运行默认 3 个 bare-metal stub，只用于观察切换与 VM 标签，不含 shell；`make console` 运行 `m3-console.toml` 中带 Linux 的 3 VM 场景，并打开 EL2 的 UART 多路复用状态机。QEMU 只创建两条串口：UART0 是 hypervisor 日志，UART1 汇集所有 VM 的虚拟 UART。`make console` 把 UART0 写到 `target/murus-hv-uart.log`，把 UART1 暴露为 TCP 端口；连接方式：

```sh
make console CONSOLE_PORT=4444
# 另开终端：
socat -,raw,echo=0 tcp:127.0.0.1:4444
```

在 VM UART 终端里先按 `Ctrl-A`，再按：`2` 聚焦 ADAS、`3` 聚焦 service、`0` 回到只显示日志、`p` 暂停日志、`?` 显示帮助。焦点只影响 EL2 路由到 UART1 的字符，不改变 VM 调度。当前焦点与日志暂停状态保存在 EL2 的 console 状态里，VM 退出或重启不会清空；ADAS 与 service 的 shell 已随 `guests` 的 M3 工件提供，service shell 可能需要先按 Enter。

**退出与串口说明**：`make console` 的运行窗口连接的是 QEMU monitor，`Ctrl-A x` 或 `Ctrl-C` 退出 QEMU；VM 控制台所在的 `socat`/`nc` 终端里，`Ctrl-A` 归 EL2 焦点 mux 使用，不能用 `Ctrl-A x` 退出 QEMU。guest shell 执行 `exit` 后，init 会重新拉起交互 shell，不会让 VM 失去控制台。QEMU 参考形态保留两条串口：UART0 是 hypervisor 日志，UART1 是 VM 控制台；这是交接文档第 7 条允许/采用的参考平台实现，真板的生产方向仍是单物理 UART 上的 escape mux。

## 质量门禁

CI（[`.github/workflows/ci.yml`](./.github/workflows/ci.yml)）与本机命令一一对应，全部通过才允许合并：

| 门禁 | 命令 | 判据 |
| --- | --- | --- |
| 构建 | `make build` | 交叉编译零警告（`missing_docs` 由 workspace lints 强制） |
| 主机单元测试 + 配置负向夹具 | `cargo test -p murus-hv-core`、`cargo test -p murus-config` | 全部通过（stage-2/调度/配置验证/镜像格式与 15 个非法/合法配置夹具） |
| doctest | `cargo test --doc --workspace` | 25 项示例全部通过 |
| Clippy（交叉） | `cargo clippy --target aarch64-unknown-none -p murus-hv-core -p murus-platform-qemu-virt -p murus-guest-stub -p murus-smmu-shim --lib --bins -- -D warnings` | rc=0 |
| Clippy（主机） | `cargo clippy -p murus-hv-core --all-targets -- -D warnings`、`cargo clippy -p murus-config --all-targets -- -D warnings` | rc=0 |
| FP/SIMD 静态审计 | `tools/fp-audit.sh` | 可执行段 0 条 FP/SIMD/SVE，rc=0 |
| 集成测试 | `make test-run` | `TEST PASS (switches = 12)`，3 个 VM 的日志标签均出现，QEMU 退出码 0 |
| 故障注入回归 | `make test-inject` | `guest fault` + `TEST FAIL (vm halted = 0x1…)`，QEMU 退出码 4 |
| 许可证/依赖策略 | `cargo deny check`（[`deny.toml`](./deny.toml)） | advisories/bans/licenses/sources 全 ok |
| unsafe 落点清单 | `python3 tools/unsafe_check.py` | 源码扫描落点与 [`tools/unsafe-inventory.tsv`](./tools/unsafe-inventory.tsv) 集合相等（当前 287 处） |
| unsafe 圈禁 | `cargo geiger --manifest-path "$PWD/crates/guest-stub/Cargo.toml" --output-format Json` | 递归取全部 `forbids_unsafe` 均为 `true` |
| 许可合规 | `python3 -m reuse lint` | 全部文件带 SPDX 头与版权信息，rc=0 |

E1 文档覆盖口径（`grep` 计数与本机等价复现命令）见 [`doc/requirements.md`](./doc/requirements.md) §6。

## 静态审计：fp-audit

hypervisor 运行在 EL2，只要自身**一条 FP/SIMD 指令都不执行**，则必须明确客户机 FP/SIMD 策略。该策略随 Phase 1 演进：M1 采用 **deny-and-hide**（AOU-013，已 retired）；M3/M4 在静态 1:1 绑定前提下按 AOU-019 直接放行 guest FP；M5 引入 TDM 后，分时 vCPU 的 `q0–q31`/`FPCR`/`FPSR` 由 EL1 的 FP helper 保存/恢复，经 `HVC #5` 进入，EL2 自身仍不执行任何 FP/SIMD 指令（AOU-029）。详见 [`doc/aou-assumptions.md`](./doc/aou-assumptions.md)。`tools/fp-audit.sh` 反汇编最终 ELF 的**可执行段**，保证 0 条 FP/SIMD/SVE 指令（退出码 0）：

```sh
tools/fp-audit.sh        # 自动扫描 target/ 下的 aarch64 ELF
tools/fp-audit.sh -v path/to/kernel.elf
```

## 目录结构

```
Cargo.toml             # Cargo workspace（resolver = "2"，版本与 lints 单源）
Cargo.lock             # 运行时 crate 零第三方依赖；host 配置工具依赖锁定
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
  hv-core/             # 架构层：配置校验/镜像格式、入口、stage-2、VM、上下文切换、调度、虚拟 UART 模拟
  platform-qemu-virt/  # 平台层：PL011（UART0/共享 UART1）、GICv3、EL2 定时器；默认配置在 config/default.toml
  guest-stub/          # 嵌入的 EL1 bare-metal stub（描述符驱动、虚拟 PL011 输出）
  smmu-shim/           # 服务 VM 的无中断 EL1 SMMU 配置 shim（no_std/无堆）
  config-tool/         # host 构建期工具：TOML 配置解析/验证、镜像包装、生成 const 配置快照
doc/                   # 设计、需求、决策、认证与调研文档（见下节）
tools/
  fp-audit.sh              # FP/SIMD 反汇编硬门禁
  ferrocene-check.sh       # Ferrocene 订阅者自检脚本（非本项目 CI 硬性验收）
  inject-stage2-fault.sh   # 故障注入回归（gdb 破坏 guest 计数器基址）
  inject-el2-nested.sh     # 嵌套 EL2 trap 故障注入（维护中断处理路径）
  ram_mib.sh               # 从 RAM_SIZE_MIB 派生 QEMU -m 值（单一真值）
  unsafe_sites.py          # unsafe 落点扫描探针（--sites / --density）
  unsafe-inventory.tsv     # unsafe 落点清单（分类 + 论证指针）
  unsafe_check.py          # 探针与清单的集合相等校验（CI 硬门）
```

## Phase 1 范围声明

**M1 已实现：**

* 声明式 TOML 配置（默认 3 个 stub VM，内存分区、stage-2 属性、中断路由/virtio/MMIO/TDM/启动组的最小 schema）与构建期验证器；配置生成 const 快照/镜像并在启动日志打印配置哈希；非法配置启动即失败并给出稳定错误码（无部分启动）；
* 负向配置夹具与主机集成测试（`crates/config-tool/tests/fixtures/`，14 个非法用例 + 1 个合法 3-VM 用例（共 15 个夹具）），CI 执行；
* guest 镜像定稿格式（magic/版本/对齐/大小上限/CRC-32），支持 bare-metal 载荷与 Linux 类型标记；加载校验失败按 VM 配置错误路径拒绝启动；
* 配置驱动的 VM 数/分区/调度器（不再硬编码双 VM 或 `VM0/VM1` 分区常量）；默认 3 个 VM 的 QEMU 集成测试与日志标签断言；
* 每 VM 独立虚拟 PL011（MMIO trap 模拟，TX + 控制寄存器最小集）与共享 UART1 后端，输出前加配置声明的 VM 标签；hypervisor 自身日志走 UART0/stdio；
* guest 入口描述符（magic/vm_index/counter/ipc/virtual UART/stack）；stub 通过虚拟 PL011 打印；
* FP/SIMD 策略：M1 采用 deny-and-hide（AOU-013，现 retired），M3/M4 静态 1:1 绑定按 AOU-019 直接放行；M5 TDM vCPU 分时由 EL1 FP helper 保存/恢复 `q0–q31`/`FPCR`/`FPSR`（AOU-029），EL2 始终保持 fp-audit 0 命中；hypervisor 级真实 `PSCI SYSTEM_OFF/RESET` 退出路径，semihosting 仅用于 `test-run` 的确定性 `TEST PASS`；
* 故障隔离、切换计数、`test-inject` 回归与全部既有质量门禁继续通过。

**M2 已实现：**

* SMP：`-smp 4`，逐核 GICR/EL2 定时器/vGIC/调度器初始化，主核经 PSCI `CPU_ON` 启动次核；默认三 VM 绑定 pCPU 0/1/2；
* guest PSCI 子集与 vGICv3（ICH L/R 注入、EOI 位、维护中断与已完成 LR 清理、每 VM 溢出队列）、每 VM `CNTVOFF` vTimer 与 guest stub 虚拟定时器测试；
* 嵌套 EL2 trap：每核嵌套深度检测、确定性报告与退出 5，维护中断路径故障注入 `make test-inject-nested`；
* CI 增加 M2 断言（`[vgic maint]`、核 0/1/2、`psci`/`smc`/`vtimer`），负向配置夹具纳入 `make test`/CI。

**M3 已实现：**

* 构建期 DTB：`config-tool/src/dtb.rs` 生成每个 Linux VM 的设备树并以 const 嵌入；Linux 入口 x0 指向分区顶部 DTB，不再写入口描述符；
* GICD/GICR 最小模拟（`vgic_mmio.rs`）让 Linux 完成 GICv3 初始化，配合 vGIC L/R 注入与 vTimer PPI 27；
* virtio-mmio 共享寄存器页：owner 只读（写全部 trap 到 EL2）、服务 VM canonical 可写、通知 alias 只读，全部 Device-nGnRnE；服务 VM 通过 alias 写 `InterruptStatus` 注入 owner IRQ；
* 服务 VM 后端与服务 VM Linux：ADAS 以 virtio-blk ext2 rootfs 启动，net/vsock 走内部 loopback/echo 后端；服务 VM 停机时 owner 写被丢弃并计数（SA-004-2），非法 VM 写触发 fault（SA-004-3）；
* guest 构建链位于 sibling repos `guests`/`service-vm`；`tools/test-m3.py normal`/`sa004` 与 CI `m3-end-to-end` 验收；SA-004 压测、drop 与越权写均有断言；
* 服务 VM 用户态为 **musl 静态**（`busybox`、`murus-service`、`vsock-test`）；CI 安装 aarch64 musl 工具链，`guests/artifacts.lock` 记录 musl 工件哈希；
* 通用 IPC：`[[ipc]]` 静态单向共享通道（8 KiB）、`HVC #4` doorbell、per-VM pending 合并与虚拟 IRQ 注入；bare-metal sender/receiver 测试与 host 验证；能力/失败语义见 AOU-030、ADR-013；
* Linux VM 通用 IPC：host DTB 为每个端点生成 `murus,ipc` 节点，内置驱动 `guests/kernel/driver/murus-ipc.c` 暴露 `/dev/murus-ipcN`，发送方经 HVC #4 门铃、接收方由虚拟 IRQ 驱动；`make test-ipc-linux` 验收；内核补丁队列包含 `0001-murus-ipc.patch`；见 AOU-031、ADR-014；
* 文档：AOU-019..022、AOU-030/031、ADR-004/013/014、NOTES §7、E1 计数 89 段。

**M5 已实现：**

* 4-VM 参考配置（5 vCPU / 4 pCPU）：Android Linux 替代 VM 以 2 vCPU@pCPU3 按 2000us 周期、1000us/槽静态 TDM 运行，其余 VM 独占 pCPU0–2；
* 每 vCPU 上下文、`VMPIDR`/GICR/DT CPU 节点展开、PSCI CPU_ON，以及 TDM 槽位调度与每预算 CNTHP 重装；
* `tools/test-m5.py`（boot/tdm/test-run）；TDM 预算/抖动测量报告见 `doc/m5-tdm-report.md`（QEMU TCG 指示性数据）；
* 平台契约冻结 `doc/platform-trait-freeze.md`、架构定型声明、`tools/check-platform-boundary.py`、需求追踪 `tools/traceability.py`（89 项全部覆盖）；
* 文档：AOU-027/028、NOTES §8、requirements E1（25 doctest/64 降级/89 段）、CI 夜间与 M5 验收。

**M5 最小运行示例：**

```sh
# 4 VM / 5 vCPU，Android 替代 VM 的两个 vCPU 固定在 pCPU3 上按 2000us 周期、1000us/槽运行
make test-4vm
# 单独看预算测量（数字随 QEMU TCG 负载变化）
make test-tdm-budget
```

`test-4vm` 默认需要 `../tarball/m3` 与 CI 同源的 guests 工件；`test-4vm-deterministic` 断言确定性切换与 TDM 预算路径。M5 测试不会启动 M4 的 SMMU/PCIe host 设备，原因见上面的配置夹具说明。

**M4 已实现（QEMU smmuv3 机制原型）：**

* `-M virt,virtualization=on,gic-version=3,iommu=smmuv3` 平台配置与 M4 参考配置 `crates/platform-qemu-virt/config/m4.toml`（service VM + ADAS Linux + instrument stub）；服务 VM 宿主设备 `virtio-blk-pci`、`virtio-net-pci`、`virtio-serial-pci`（Unix chardev）全部置于 SMMUv3 之后；QEMU 11.1.3 无 `vhost-vsock-pci`；
* 两阶段服务 VM 启动：`crates/smmu-shim`（no_std、单线程、IRQ 屏蔽、无堆）先运行，搬运构建期静态流表并编程 SMMUv3，经 `HVC #2` 通知 EL2；EL2 全量审计（全部流表项 + 21 个寄存器 + 只读 ID 快照与状态哈希）通过后才锁定并切换到 Linux 服务 VM；审计失败拒绝锁定且不进入 Linux；
* program-then-lock 五步：仅 shim stage-2 映射 SMMU MMIO；配置完成后审计；枚举 QEMU 可见通道（单 MMIO 窗；EL3/别名/power/clock/reset 记 N/A）；锁定切到 locked stage-2（PCIe ECAM/MMIO 映射、SMMU MMIO 为 `Access::None`）并 `TLBI`+`DSB/ISB`；shim 随后实测一次 SMMU 写触发 stage-2 fault，EL2 断言 SMMU 状态未变后切换到 Linux（x0=DTB）；
* PCIe FDT 节点仅在锁定后的 service Linux DT 中出现（3 个 ranges、7 cells/window）；guest DT 不含 SMMU 节点或 iommu-map；host PCIe legacy INTx 映射 SPI 35..38；
* `tools/test-m4.py normal`（五步、锁定后写 fault、shim→Linux 顺序、service Linux PCIe 枚举/绑定、host virtio-blk 出 `[vda]`）与 `sa003`（注入越权流表项，审计捕获并拒绝锁定）；Makefile `test-m4`/`test-m4-sa003`、CI `m4-end-to-end` job；
* 宿主数据面：`service-vm/daemon/murus-service.c` 通过 host ext2 块设备、socket netdev、Unix chardev（作为 vsock 宿主桥等价物）提供后端；`make test-m4` 验证 ADAS rootfs 挂载、net/vsock 端到端、host blk/net/serial 枚举；virtio feature 与控制队列（MAC、MTU、FLUSH/CONFIG_WCE/DISCARD/WRITE_ZEROS）已补齐最小需求。
* 文档：AOU-023..026、ADR-003 M4 实现备注、NOTES §8、E1 计数 89 段（25 doctest + 64 降级）、unsafe 清单 287 处。

**M4 已知边界（如实记录）：**

* host PCIe SID（0x8/0x10/0x18）使用 stage-2 STE：指向链接期固定在 0x4F100000 的 locked stage-2 root（S2VMID 3、40-bit PA），其余 SID 为 abort；构建期流表与锁定 root 地址一致。宿主 PCIe DMA 经服务 VM 的 stage-2 翻译，`make test-m4 normal` 覆盖 stage-2 下的 blk/net/serial 数据面；
* 宿主数据面已通过 `make test-m4` 端到端验证：service Linux 绑定 host `virtio-blk-pci`/`virtio-net-pci`/`virtio-serial-pci`，ADAS virtio-net 经 socket netdev 连通、virtio-vsock 经串行 chardev 宿主桥连通、rootfs 挂载成功；QEMU 11.1.3 无 `vhost-vsock-pci`，使用等价串行通道；
* 锁定后 SMMU MMIO 在服务 VM stage-2 为 `Access::None`（写/读均陷入 EL2 并作为 guest fault 记录），shim 的写探测由 EL2 捕获并验证状态未变；host PCIe DMA 已由 stage-2 STE 翻译，QEMU 模型与 Phase 2 真板的差异见 AOU-023；

**已知缺口 / 后续（Phase 1 之后的真实缺口）：**

* QEMU 11.1.3 的 SMMUv3 模型仅覆盖 Phase 1 所需的静态流表/stage-2 子集，Phase 2 真板必须重新枚举 EL3/别名/power 通道（AOU-023、AOU-026）；
* 本机缺少可用的 aarch64 gdb（gdb-multiarch 的 Python 动态库缺失），标准 `test-inject`/`test-inject-nested` 脚本未复跑；已用 LLDB 对 QEMU gdbstub 做等价注入，验证 stage-2 fault（退出码 4）与 nested EL2 fault（退出码 5）路径；CI 配置了 gdb-multiarch 与这两个脚本。

## 文档

* 变更记录（按版本归档） → [`CHANGELOG.md`](./CHANGELOG.md)
* 需求编号规范、doc-comment 模板、需求状态机与变更管理约定、E1 覆盖表 → [`doc/requirements.md`](./doc/requirements.md)
* AoU（环境/硬件假设）清单 → [`doc/aou-assumptions.md`](./doc/aou-assumptions.md)
* 架构决策记录（ADR） → [`doc/architecture-decisions.md`](./doc/architecture-decisions.md)
* 项目愿景与路线图 → [`doc/project-vision.md`](./doc/project-vision.md)
* Ferrocene 认证子集 → [`doc/ferrocene-certified-subset.md`](./doc/ferrocene-certified-subset.md)
* 工具链安装与版本锁定记录 → [`doc/toolchain-setup.md`](./doc/toolchain-setup.md)
* 依赖与许可证清单（M1 host 构建工具） → [`doc/dependencies.md`](./doc/dependencies.md)
* 开发过程记录（QEMU 参数结论、EL2 自检结果、GICv3 要点、Phase 1 待修问题） → [`NOTES.md`](./NOTES.md)
* Phase 0 任务提示词 → [`doc/prompt-phase0.md`](./doc/prompt-phase0.md)
* Phase 1 任务提示词 → [`doc/prompt-phase1.md`](./doc/prompt-phase1.md)
* 背景调研：车机 Hypervisor 的 Rust 实现取舍 → [`doc/车机Hypervisor调研-Rust实现.md`](./doc/车机Hypervisor调研-Rust实现.md)
* 背景调研：车载 Hypervisor 生态为何分散 → [`doc/hypervisor-ecosystem-fragmentation.md`](./doc/hypervisor-ecosystem-fragmentation.md)
* 背景调研：车载功能安全认证的成本与商业现实 → [`doc/functional-safety-certification.md`](./doc/functional-safety-certification.md)
* 历史文档：文档核查报告（2026-11-24） → [`doc/核查报告-2026-11-24.md`](./doc/核查报告-2026-11-24.md)；调研写作提示词 → [`doc/prompt.md`](./doc/prompt.md)

## 贡献

见 [`CONTRIBUTING.md`](./CONTRIBUTING.md)。分支模型采用 git-flow（`main` + `develop` + `feature/release/hotfix`），详见同文件。
