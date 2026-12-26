<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# Murus

Murus 是一个面向车载 ARM 平台的 **Type-1（裸机、EL2 常驻）Hypervisor**，采用**静态分区分离内核**路线，以 Rust `no_std` 实现，许可证 [Apache-2.0](./LICENSE)。

本仓库当前处于 **Phase 1 已完成**：在 QEMU（aarch64 `virt` 机型，`-smp 4`）上验证配置驱动的多 VM 分区隔离、构建期配置验证器、定稿 guest 镜像格式、每 VM 虚拟 PL011 与 VM 标签汇聚日志、真实关机/复位路径、每核调度与 PSCI、vGICv3/vTimer 虚拟中断、Linux guest 的 GICv3/DTB 引导，以及 virtio-mmio（blk/net/vsock）经服务 VM 的转发链和 QEMU 上的确定性验收测试；宿主 PCIe/SMMU program-then-lock 与 4-VM/TDM 边缘超配、platform trait 冻结已落地（QEMU 级验证，真板留 Phase 2）。长期目标是 certification-ready 的开源项目（对齐 [Ferrocene](https://ferrocene.dev/) 认证子集，见 [`doc/ferrocene-certified-subset.md`](./doc/ferrocene-certified-subset.md)）。

版本号以 `Cargo.toml` 的 `[workspace.package] version` 与 git tag 为准；`main` 只接收 `release/*` 与 `hotfix/*` 的合并，日常开发在 `develop`（流程见 [`CONTRIBUTING.md`](./CONTRIBUTING.md)）。

## 架构一句话图

```
+----------------------------------------------------------------------------------+
|  guest-stub (EL1) × N（默认 4：primacy / service / guest1 / guest2）                       |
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

顶层动作只有 `make help` / `build` / `run` / `test` / `check` / `debug` / `clean`；全部场景清单、布局、配置、前置条件与成功判据只有 `scenarios.json` 一份真值，`make help` 与每次 `Plan:` 都由它生成：

| 命令 | 作用 | 前置与预期 |
| --- | --- | --- |
| `make help` | 列出顶层动作与全部场景元数据 | 与 `scenarios.json` 一致；不维护第二份场景清单 |
| `make build` | 构建 hypervisor（`aarch64-unknown-none`，release） | 只构建 hypervisor；可用 `SCENARIO=<name>` 选择配置 |
| `make run [SCENARIO=<name>]` | QEMU 交互运行；省略场景默认 `qemu-4vm`（4 个 bare-metal stub） | 先打印 `Plan:`；交互 console 的连接与退出方式按场景不同（见下文）；默认 stub 不含 shell |
| `make test` | 主机侧单元测试（`murus-hv-core` + `murus-config` 非法/合法配置夹具） | 不需要 QEMU；保留不同 VM 数量的边界样例 |
| `make test SCENARIO=<name>` | QEMU 自动化场景 | 先打印 `Plan:`；guest 工件缺失时在 cargo 前报出缺失路径与 `guests/scripts/build-all.sh`，不会自动重建 |
| `make check` | 聚合主机侧门禁（fmt/clippy/单测/doctest/追溯/边界/fp-audit/unsafe/REUSE/deny/geiger） | 本地可执行部分；CI 接线批次 5 统一 |
| `make debug [SCENARIO=<name>]` | QEMU 挂起并启动 GDB stub（`localhost:1234`） | 人工调试用 |
| `make clean` | 清理构建产物 | 不删除 Git 工件 |

QEMU 是 **Phase 1 的可复现参考平台**（提供 GICv3、SMMUv3 与虚拟化扩展），不是交付目标，也不是 Murus 对真板的架构假设。当前开发机使用 QEMU 11.1.3，CI 使用 Ubuntu 26.04 的 QEMU 10.2.1 并断言该上游版本；版本差异由场景验收和启动时断言暴露。详见 [`doc/toolchain-setup.md`](./doc/toolchain-setup.md)。

### 跨仓库与 Linux guest 工件

Phase 1 的完整验收不只需要本仓库。六个仓库的检出与分支关系见 [`manifest`](https://github.com/MurusHV/manifest)（`repo init -u https://gitee.com/murus/manifest.git -b develop`，GitHub 镜像 `https://github.com/MurusHV/manifest.git`）；各仓库默认使用 `develop`，历史评审交付包 `review` 固定在 `main`。

构建顺序如下（在工作区根目录执行）：

```sh
# 工具链：Rust 1.99.1 + aarch64-unknown-none、aarch64-linux-gnu-gcc、aarch64-linux-musl-gcc、QEMU、内核构建依赖
# 具体版本与本地布局见 doc/toolchain-setup.md
guests/scripts/build-all.sh          # 构建 musl BusyBox / murus-service / 测试 / rootfs / initramfs / Linux Image / guest-linux.img / lock
make -C murus build                  # 构建 hypervisor
make -C murus test SCENARIO=qemu-4vm-virtio          # 需要 ../tarball/m3 的 guest 工件
make -C murus test SCENARIO=qemu-4vm-smmu-pcie       # 需要 QEMU iommu=smmuv3 与 guest 工件
make -C murus test SCENARIO=qemu-4vm-tdm             # 4 VM / TDM
```

- `guests`：内核、BusyBox、initramfs/rootfs 与端到端 guest 测试，说明见 [`guests/README.md`](https://github.com/MurusHV/guests)。
- `service-vm`：服务 VM 的静态用户态与后端 daemon，说明见 [`service-vm/README.md`](https://github.com/MurusHV/service-vm)。
- 工件输出到工作区根的 `tarball/m3/`（不进入 Git），内核/BusyBox 源 tarball 也缓存在 `tarball/`，可预置以支持离线构建；`build-all.sh` 依赖同级的 `service-vm` 仓库，缺少它会失败。
- CI 会在全新 runner 上安装固件、交叉/musl 工具链并重新构建这些工件；本地缺少 `../tarball/m3` 时，需要工件的场景会在 `Plan:` 后、cargo 前明确报错而不是跳过。

### 场景与配置

场景、4-VM 布局、使用配置、QEMU 参数、是否需 guest 工件/gdb、预计耗时与成功判据由 [`scenarios.json`](./scenarios.json) 单一维护；`make help` 和每个场景的 `Plan:` 都从这里生成，不在 README 或 Makefile 注释中另列清单。配置文件全部位于 `crates/platform-qemu-virt/config/`，名称统一为 `qemu-4vm.toml`、`qemu-4vm-virtio.toml`、`qemu-4vm-service-fault-isolation.toml`、`qemu-4vm-console.toml`、`qemu-4vm-single-uart.toml`、`qemu-4vm-smmu-pcie.toml`、`qemu-4vm-smmu-audit-reject.toml`、`qemu-4vm-ipc.toml`、`qemu-4vm-tdm.toml`、`qemu-4vm-tdm-budget.toml` 与累积参考 `qemu-4vm-full.toml`；`qemu-4vm-full` 本批只建立骨架，完整组合验收留批次 5。

`make run SCENARIO=qemu-4vm` 的预期输出（计数器与 CNTPCT 数值随运行时刻变化）：

```
[Murus] Type-1 hypervisor booting
[Murus] running at EL2 on aarch64
[Murus] config name="default" hash=0x… vms=4 smp=1
[Murus] vm0 name="primacy" entry=0x50000000 uart=0xa000000 pcpu=0
[Murus] vm1 name="service" entry=0x58000000 uart=0xa001000 pcpu=1
[Murus] vm2 name="guest1" entry=0x68000000 uart=0xa002000 pcpu=2
[Murus] vm3 name="guest2" entry=0x78000000 uart=0xa003000 pcpu=3
[Murus] entering VM0 (timer-driven preemption every 1ms)
[switch 1] vm=0 counter=… cntpct=0x… reload=0x0..0x0
[switch 2] vm=1 counter=… cntpct=0x… reload=0x…..
[switch 3] vm=2 counter=… cntpct=0x… reload=0x…..
...
```

VM 的串口输出走第二个 PL011（由 `-serial file:target/murus-vm-uart.log` 提供），每行带配置声明的 VM 标签：

```
[primacy] guest
[service] guest
[service] guest
```

`[switch N]` 行最多保留最近 64 次切换（环形覆盖），这是有意的有界日志设计；行字段：`vm`（刚被切出的 VM）、`counter`（该 VM 计数器读数）、`cntpct`（切换时刻 `CNTPCT_EL0`）、`reload`（上一次切换时 `CNTHP_CVAL_EL2` 重装前后的物理计数器读数，`before..after`）。`make run SCENARIO=qemu-4vm` **不会**打印 `TEST PASS` 也不会自行退出；`TEST PASS` 只出现在 `make test SCENARIO=qemu-4vm-smoke` 的确定性运行里（12 次切换后 semihosting `SYS_EXIT(0)`）。

### 交互式 console 怎么用

`make run SCENARIO=qemu-4vm-console` 与 `make run SCENARIO=qemu-4vm` 演示的是**不同场景**：`make run SCENARIO=qemu-4vm` 运行默认 4 个 bare-metal stub，只用于观察切换与 VM 标签，不含 shell；`make run SCENARIO=qemu-4vm-console` 运行 `qemu-4vm-console.toml` 中带 Linux 的 4 VM 场景，并打开 EL2 的 UART 多路复用状态机（`primacy` stub + `service`/`guest1`/`guest2` Linux，通用名从配置读取）。

双 UART 场景（`qemu-4vm-console`）的语义：

- UART0 是完整日志通道：EL2 日志 + 所有 VM 带 `[vmname]` 标签的输出（包括当前焦点 VM 的镜像行）。
- UART1 是交互控制台通道：只输出焦点 VM 的原始字节流与 `[murus-console]` 控制消息，非焦点 VM 不向 UART1 输出。`make run` 把 UART0 写入 `target/murus-hv-uart.log`，把 UART1 暴露为 TCP 端口。

连接方式统一使用 `nc`（端口可用 `CONSOLE_PORT` 或 `--console-port` 覆盖）：

```sh
make run SCENARIO=qemu-4vm-console CONSOLE_PORT=4444
# 另开终端：
nc 127.0.0.1 4444
```

如果本机终端行规程会拦截 `Ctrl-C`/回显异常，可在 `nc` 前把终端切到 raw 模式（不必额外安装串口工具）：

```sh
stty raw -echo
nc 127.0.0.1 4444
# 结束 nc 后恢复终端：
stty sane
```

在 VM UART 终端（`nc` 连接）里先按当前 escape 前缀（默认 `Ctrl-A`），再按：`1` 聚焦 `primacy`、`2` 聚焦 `service`、`3` 聚焦 `guest1`、`4` 聚焦 `guest2`、`0` 回到只显示日志（log-only）、`p` 暂停/恢复 UART0 日志中的 guest 行、`?` 显示帮助与各 VM RX 丢弃计数、双按前缀向焦点 guest 发送字面前缀字节。焦点只影响输入路由与输出形态，不改变 VM 调度或绑定；当前焦点与暂停状态保存在 EL2，VM 退出或重启不会清空。`p` 不影响 EL2 日志，也不影响焦点 VM 在 UART1 的交互流。guest shell 执行 `exit` 后，init 会重新拉起交互 shell，不会让 VM 失去控制台。

**escape 前缀可配置**：默认是 `Ctrl-A`（`0x01`，配置项 `[hypervisor] console_escape`），构建期可用 `CONSOLE_ESCAPE` 覆盖，例如：

```sh
make run SCENARIO=qemu-4vm-console CONSOLE_ESCAPE=0x1d      # 或 Ctrl-]、^]
make test SCENARIO=qemu-4vm-console CONSOLE_ESCAPE=0x1d
```

该覆盖会重新编译 hypervisor，`Plan:` 与启动日志会打印实际生效的前缀字节和按键名。只允许非打印控制字节（`0x01..=0x1f` 中排除 `0x00`、`Ctrl-C`、`Ctrl-D`、退格 `0x08`、TAB、LF、CR、`Ctrl-Q`、`Ctrl-S`、`Ctrl-Z`、ESC）；非法值在配置生成阶段报错并列出允许范围与示例。`console_help`、`unknown command`、`no such VM`、焦点/状态提示都使用实际配置的前缀名称，而不是写死 `Ctrl-A`。

**QEMU monitor 与退出**：`make run SCENARIO=qemu-4vm-console` 的当前终端连接的是 QEMU monitor（`-monitor stdio`），它与 `nc` 里的 guest console 是两个不同通道；在 monitor 中输入 `quit` 并回车退出 QEMU。QEMU 的 mux escape 通过 `-echr` 设为与 EL2 前缀不同的字节（默认 `0x1d`，前缀为 `0x1d` 时改用 `0x02`），因此不会抢走 EL2 前缀；EL2 前缀只在 `nc`/TCP console 通道中被消费。不要把 `Ctrl-C` 当作 QEMU 退出键。

单 UART 目标形态场景（`qemu-4vm-single-uart`）使用同一个 `nc` 连接命令（QEMU monitor 关闭，`-monitor none`）：只有一条物理 UART，EL2 日志、所有 VM 的带标签日志与输入 escape mux 共享同一通道；焦点 VM 输出原始流，非焦点 VM 输出带标签行，`log-only` 时全部带标签。guest/控制输出先进入静态有界 TX 环（由 EL2 定时器路径非阻塞排空，不在 timer/调度路径忙等 FIFO），`?` 状态中可见 `tx-dropped` 丢弃计数。

QEMU 参考形态保留两条串口只是测试夹具（ADR-016）；真板的生产方向仍是单物理 UART 上的 escape mux 与静态有界缓冲。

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
| 集成测试 | `make test SCENARIO=qemu-4vm-smoke` | `TEST PASS (switches = 12)`，4 个 VM 的日志标签均出现，QEMU 退出码 0 |
| 故障注入回归 | `make test SCENARIO=qemu-4vm-stage2-fault` | `guest fault` + `TEST FAIL (vm halted = 0x1…)`，QEMU 退出码 4（需 aarch64 gdb；缺失时按 Plan 报出） |
| 许可证/依赖策略 | `cargo deny check`（[`deny.toml`](./deny.toml)） | advisories/bans/licenses/sources 全 ok |
| unsafe 落点清单 | `python3 tools/unsafe_check.py` | 源码扫描落点与 [`tools/unsafe-inventory.tsv`](./tools/unsafe-inventory.tsv) 集合相等（当前 287 处） |
| unsafe 圈禁 | `cargo geiger --manifest-path "$PWD/crates/guest-stub/Cargo.toml" --output-format Json` | 递归取全部 `forbids_unsafe` 均为 `true` |
| 许可合规 | `python3 -m reuse lint` | 全部文件带 SPDX 头与版权信息，rc=0 |

E1 文档覆盖口径（`grep` 计数与本机等价复现命令）见 [`doc/requirements.md`](./doc/requirements.md) §6。

## 静态审计：fp-audit

hypervisor 运行在 EL2，只要自身**一条 FP/SIMD 指令都不执行**，则必须明确客户机 FP/SIMD 策略。该策略随 Phase 1 演进：早期采用 **deny-and-hide**（AOU-013，已 retired）；静态 1:1 绑定前提下按 AOU-019 直接放行 guest FP；引入 TDM 后，分时 vCPU 的 `q0–q31`/`FPCR`/`FPSR` 由 EL1 的 FP helper 保存/恢复，经 `HVC #5` 进入，EL2 自身仍不执行任何 FP/SIMD 指令（AOU-029）。详见 [`doc/aou-assumptions.md`](./doc/aou-assumptions.md)。`tools/fp-audit.sh` 反汇编最终 ELF 的**可执行段**，保证 0 条 FP/SIMD/SVE 指令（退出码 0）：

```sh
tools/fp-audit.sh        # 自动扫描 target/ 下的 aarch64 ELF
tools/fp-audit.sh -v path/to/kernel.elf
```

## 目录结构

```
Cargo.toml             # Cargo workspace（resolver = "2"，版本与 lints 单源）
Cargo.lock             # 运行时 crate 零第三方依赖；host 配置工具依赖锁定
CHANGELOG.md           # 按版本归档的变更记录
Makefile               # help/build/run/test/check/debug/clean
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
  platform-qemu-virt/  # 平台层：PL011（UART0/共享 UART1）、GICv3、EL2 定时器；默认配置在 config/qemu-4vm.toml
  guest-stub/          # 嵌入的 EL1 bare-metal stub（描述符驱动、虚拟 PL011 输出）
  smmu-shim/           # 服务 VM 的无中断 EL1 SMMU 配置 shim（no_std/无堆）
  config-tool/         # host 构建期工具：TOML 配置解析/验证、镜像包装、生成 const 配置快照
doc/                   # 设计、需求、决策、认证与调研文档（见下节）
tools/
  fp-audit.sh              # FP/SIMD 反汇编硬门禁
  ferrocene-check.sh       # Ferrocene 订阅者自检脚本（非本项目 CI 硬性验收）
  test-stage2-fault.py     # 故障注入回归（gdb 破坏 guest 计数器基址）
  test-nested-el2-fault.py # 嵌套 EL2 trap 故障注入（维护中断处理路径）
  ram_mib.sh               # 从 RAM_SIZE_MIB 派生 QEMU -m 值（单一真值）
  unsafe_sites.py          # unsafe 落点扫描探针（--sites / --density）
  unsafe-inventory.tsv     # unsafe 落点清单（分类 + 论证指针）
  unsafe_check.py          # 探针与清单的集合相等校验（CI 硬门）
```

## Phase 1 范围声明

**基础能力已实现：**

* 声明式 TOML 配置（默认 4 个 stub VM，内存分区、stage-2 属性、中断路由/virtio/MMIO/TDM/启动组的最小 schema）与构建期验证器；配置生成 const 快照/镜像并在启动日志打印配置哈希；非法配置启动即失败并给出稳定错误码（无部分启动）；
* 负向配置夹具与主机集成测试（`crates/config-tool/tests/fixtures/`，14 个非法用例 + 1 个合法 3-VM 用例（共 15 个夹具）），CI 执行；
* guest 镜像定稿格式（magic/版本/对齐/大小上限/CRC-32），支持 bare-metal 载荷与 Linux 类型标记；加载校验失败按 VM 配置错误路径拒绝启动；
* 配置驱动的 VM 数/分区/调度器（不再硬编码双 VM 或 `VM0/VM1` 分区常量）；默认 4 个 VM 的 QEMU 集成测试与日志标签断言；
* 每 VM 独立虚拟 PL011（MMIO trap 模拟，TX + 控制寄存器最小集）与共享 UART1 后端，输出前加配置声明的 VM 标签；hypervisor 自身日志走 UART0/stdio；
* guest 入口描述符（magic/vm_index/counter/ipc/virtual UART/stack）；stub 通过虚拟 PL011 打印；
* FP/SIMD 策略：早期采用 deny-and-hide（AOU-013，现 retired），静态 1:1 绑定按 AOU-019 直接放行；TDM vCPU 分时由 EL1 FP helper 保存/恢复 `q0–q31`/`FPCR`/`FPSR`（AOU-029），EL2 始终保持 fp-audit 0 命中；hypervisor 级真实 `PSCI SYSTEM_OFF/RESET` 退出路径，semihosting 仅用于 `test-run` 的确定性 `TEST PASS`；
* 故障隔离、切换计数、故障注入场景回归与全部既有质量门禁继续通过。

**调度/vGIC/vTimer 已实现：**

* SMP：`-smp 4`，逐核 GICR/EL2 定时器/vGIC/调度器初始化，主核经 PSCI `CPU_ON` 启动次核；默认三 VM 绑定 pCPU 0/1/2；
* guest PSCI 子集与 vGICv3（ICH L/R 注入、EOI 位、维护中断与已完成 LR 清理、每 VM 溢出队列）、每 VM `CNTVOFF` vTimer 与 guest stub 虚拟定时器测试；
* 嵌套 EL2 trap：每核嵌套深度检测、确定性报告与退出 5，维护中断路径故障注入 `make test SCENARIO=qemu-4vm-nested-el2-fault`；
* CI 增加 vGIC 断言（`[vgic maint]`、核 0/1/2、`psci`/`smc`/`vtimer`），负向配置夹具纳入 `make test`/CI。

**Linux guest 数据面已实现：**

* 构建期 DTB：`config-tool/src/dtb.rs` 生成每个 Linux VM 的设备树并以 const 嵌入；Linux 入口 x0 指向分区顶部 DTB，不再写入口描述符；
* GICD/GICR 最小模拟（`vgic_mmio.rs`）让 Linux 完成 GICv3 初始化，配合 vGIC L/R 注入与 vTimer PPI 27；
* virtio-mmio 共享寄存器页：owner 只读（写全部 trap 到 EL2）、服务 VM canonical 可写、通知 alias 只读，全部 Device-nGnRnE；服务 VM 通过 alias 写 `InterruptStatus` 注入 owner IRQ；
* 服务 VM 后端与服务 VM Linux：guest1 以 virtio-blk ext2 rootfs 启动，net/vsock 走内部 loopback/echo 后端；服务 VM 停机时 owner 写被丢弃并计数（SA-004-2），非法 VM 写触发 fault（SA-004-3）；
* guest 构建链位于 sibling repos `guests`/`service-vm`；`tools/test-virtio.py` 与 `tools/test-service-fault-isolation.py` 验收；SA-004 压测、drop 与越权写均有断言（需求 ID 保留）；
* 服务 VM 用户态为 **musl 静态**（`busybox`、`murus-service`、`vsock-test`）；CI 安装 aarch64 musl 工具链，`guests/artifacts.lock` 记录 musl 工件哈希；
* 通用 IPC：`[[ipc]]` 静态单向共享通道（8 KiB）、`HVC #4` doorbell、per-VM pending 合并与虚拟 IRQ 注入；bare-metal sender/receiver 测试与 host 验证；能力/失败语义见 AOU-030、ADR-013；
* Linux VM 通用 IPC：host DTB 为每个端点生成 `murus,ipc` 节点，内置驱动 `guests/kernel/driver/murus-ipc.c` 暴露 `/dev/murus-ipcN`，发送方经 HVC #4 门铃、接收方由虚拟 IRQ 驱动；`make test SCENARIO=qemu-4vm-ipc` 验收；内核补丁队列包含 `0001-murus-ipc.patch`；见 AOU-031、ADR-014；
* 文档：AOU-019..022、AOU-030/031、ADR-004/013/014、NOTES §7、E1 计数 89 段。

**4-VM/TDM 已实现：**

* 4-VM 参考配置（5 vCPU / 4 pCPU）：guest2 Linux 占位以 2 vCPU@pCPU3 按 2000us 周期、1000us/槽静态 TDM 运行，其余 VM 独占 pCPU0–2；
* 每 vCPU 上下文、`VMPIDR`/GICR/DT CPU 节点展开、PSCI CPU_ON，以及 TDM 槽位调度与每预算 CNTHP 重装；
* `tools/test-tdm.py`（boot/tdm/test-run/test-run 子场景）；TDM 预算/抖动测量报告见 `doc/m5-tdm-report.md`（QEMU TCG 指示性数据）；
* 平台契约冻结 `doc/platform-trait-freeze.md`、架构定型声明、`tools/check-platform-boundary.py`、需求追踪 `tools/traceability.py`（89 项全部覆盖）；
* 文档：AOU-027/028、NOTES §8、requirements E1（25 doctest/64 降级/89 段）、CI 夜间与 4-VM/TDM 验收。

**4-VM/TDM 最小运行示例：**

```sh
# 4 VM / 5 vCPU，guest2 的两个 vCPU 固定在 pCPU3 上按 2000us 周期、1000us/槽运行
make test SCENARIO=qemu-4vm-tdm
# 单独看预算测量（数字随 QEMU TCG 负载变化）
make test SCENARIO=qemu-4vm-tdm-budget
```

`qemu-4vm-tdm` 默认需要 `../tarball/m3` 与 CI 同源的 guests 工件；`qemu-4vm-tdm-deterministic` 断言确定性切换与 TDM 预算路径。TDM 场景不会启动 SMMU/PCIe host 设备，原因见上面的配置夹具说明。

**SMMU/PCIe 已实现（QEMU smmuv3 机制原型）：**

* `-M virt,virtualization=on,gic-version=3,iommu=smmuv3` 平台配置与 SMMU/PCIe 参考配置 `crates/platform-qemu-virt/config/qemu-4vm-smmu-pcie.toml`（service Linux + guest1 Linux + primacy stub）；服务 VM 宿主设备 `virtio-blk-pci`、`virtio-net-pci`、`virtio-serial-pci`（Unix chardev）全部置于 SMMUv3 之后；QEMU 11.1.3 无 `vhost-vsock-pci`；
* 两阶段服务 VM 启动：`crates/smmu-shim`（no_std、单线程、IRQ 屏蔽、无堆）先运行，搬运构建期静态流表并编程 SMMUv3，经 `HVC #2` 通知 EL2；EL2 全量审计（全部流表项 + 21 个寄存器 + 只读 ID 快照与状态哈希）通过后才锁定并切换到 Linux 服务 VM；审计失败拒绝锁定且不进入 Linux；
* program-then-lock 五步：仅 shim stage-2 映射 SMMU MMIO；配置完成后审计；枚举 QEMU 可见通道（单 MMIO 窗；EL3/别名/power/clock/reset 记 N/A）；锁定切到 locked stage-2（PCIe ECAM/MMIO 映射、SMMU MMIO 为 `Access::None`）并 `TLBI`+`DSB/ISB`；shim 随后实测一次 SMMU 写触发 stage-2 fault，EL2 断言 SMMU 状态未变后切换到 Linux（x0=DTB）；
* PCIe FDT 节点仅在锁定后的 service Linux DT 中出现（3 个 ranges、7 cells/window）；guest DT 不含 SMMU 节点或 iommu-map；host PCIe legacy INTx 映射 SPI 35..38；
* `tools/test-smmu.py`（正常与 audit 注入子模式；断言更新留批次 2）；
* 宿主数据面：`service-vm/daemon/murus-service.c` 通过 host ext2 块设备、socket netdev、Unix chardev（作为 vsock 宿主桥等价物）提供后端；`make test SCENARIO=qemu-4vm-smmu-pcie` 验证 guest1 rootfs 挂载、net/vsock 端到端、host blk/net/serial 枚举；virtio feature 与控制队列（MAC、MTU、FLUSH/CONFIG_WCE/DISCARD/WRITE_ZEROS）已补齐最小需求。
* 文档：AOU-023..026、ADR-003 SMMU/PCIe 实现备注、NOTES §8、E1 计数 89 段（25 doctest + 64 降级）、unsafe 清单 287 处。

**SMMU/PCIe 已知边界（如实记录）：**

* host PCIe SID（0x8/0x10/0x18）使用 stage-2 STE：指向链接期固定在 0x4F100000 的 locked stage-2 root（S2VMID 3、40-bit PA），其余 SID 为 abort；构建期流表与锁定 root 地址一致。宿主 PCIe DMA 经服务 VM 的 stage-2 翻译，`make test SCENARIO=qemu-4vm-smmu-pcie normal` 覆盖 stage-2 下的 blk/net/serial 数据面；
* 宿主数据面已通过 `make test SCENARIO=qemu-4vm-smmu-pcie` 端到端验证：service Linux 绑定 host `virtio-blk-pci`/`virtio-net-pci`/`virtio-serial-pci`，guest1 virtio-net 经 socket netdev 连通、virtio-vsock 经串行 chardev 宿主桥连通、rootfs 挂载成功；QEMU 11.1.3 无 `vhost-vsock-pci`，使用等价串行通道；
* 锁定后 SMMU MMIO 在服务 VM stage-2 为 `Access::None`（写/读均陷入 EL2 并作为 guest fault 记录），shim 的写探测由 EL2 捕获并验证状态未变；host PCIe DMA 已由 stage-2 STE 翻译，QEMU 模型与 Phase 2 真板的差异见 AOU-023；

**已知缺口 / 后续（Phase 1 之后的真实缺口）：**

* QEMU 11.1.3 的 SMMUv3 模型仅覆盖 Phase 1 所需的静态流表/stage-2 子集，Phase 2 真板必须重新枚举 EL3/别名/power 通道（AOU-023、AOU-026）；
* 本机缺少可用的 aarch64 gdb（gdb-multiarch 的 Python 动态库缺失），`qemu-4vm-stage2-fault` / `qemu-4vm-nested-el2-fault` 场景本轮已按场景脚本真实执行并通过（本机 gdb 发现路径见 `make help` 与 `Plan:`）；CI 接线留批次 5。

## 文档

* 变更记录（按版本归档） → [`CHANGELOG.md`](./CHANGELOG.md)
* 需求编号规范、doc-comment 模板、需求状态机与变更管理约定、E1 覆盖表 → [`doc/requirements.md`](./doc/requirements.md)
* AoU（环境/硬件假设）清单 → [`doc/aou-assumptions.md`](./doc/aou-assumptions.md)
* 架构决策记录（ADR） → [`doc/architecture-decisions.md`](./doc/architecture-decisions.md)
* 项目愿景与路线图 → [`doc/project-vision.md`](./doc/project-vision.md)
* Ferrocene 认证子集 → [`doc/ferrocene-certified-subset.md`](./doc/ferrocene-certified-subset.md)
* 工具链安装与版本锁定记录 → [`doc/toolchain-setup.md`](./doc/toolchain-setup.md)
* 依赖与许可证清单（主机构建工具） → [`doc/dependencies.md`](./doc/dependencies.md)
* 开发过程记录（QEMU 参数结论、EL2 自检结果、GICv3 要点、Phase 1 待修问题） → [`NOTES.md`](./NOTES.md)
* Phase 0 任务提示词 → [`doc/prompt-phase0.md`](./doc/prompt-phase0.md)
* Phase 1 任务提示词 → [`doc/prompt-phase1.md`](./doc/prompt-phase1.md)
* 背景调研：车机 Hypervisor 的 Rust 实现取舍 → [`doc/车机Hypervisor调研-Rust实现.md`](./doc/车机Hypervisor调研-Rust实现.md)
* 背景调研：车载 Hypervisor 生态为何分散 → [`doc/hypervisor-ecosystem-fragmentation.md`](./doc/hypervisor-ecosystem-fragmentation.md)
* 背景调研：车载功能安全认证的成本与商业现实 → [`doc/functional-safety-certification.md`](./doc/functional-safety-certification.md)
* 历史文档：文档核查报告（2026-11-24） → [`doc/核查报告-2026-11-24.md`](./doc/核查报告-2026-11-24.md)；调研写作提示词 → [`doc/prompt.md`](./doc/prompt.md)

## 贡献

见 [`CONTRIBUTING.md`](./CONTRIBUTING.md)。分支模型采用 git-flow（`main` + `develop` + `feature/release/hotfix`），详见同文件。
