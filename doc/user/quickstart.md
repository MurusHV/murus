<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# 快速开始

## 前置

- Rust：`rust-toolchain.toml` 固定 1.99.1（Ferrocene 基线），`cargo` 在 `~/.cargo/bin`。
- clang：`guest-stub`/`smmu-shim` 的 EL1 入口汇编要求 clang 兼容汇编器（`cc` 仅在本身是 clang 时接受）。
- Python 3、GNU make、QEMU：开发机实测 11.1.3；CI 断言 10.2.1。控制台连接用 `nc`，建议配合 `stty raw -echo; stty opost onlcr` / `stty sane`（见 [console.md](console.md)）。
- 故障注入场景另需 aarch64 gdb（CI 装 `gdb-multiarch`）。
- 需 Linux guest 工件的场景：在同级检出 `guests`、`service-vm`，并在工作区根执行一次
  `guests/scripts/build-all.sh`（musl 工具链见 [murus-archive/design/toolchain-setup.md](https://github.com/MurusHV/docs/blob/develop/murus-archive/design/toolchain-setup.md)）。

```sh
guests/scripts/build-all.sh      # 仅需工件场景：生成 tarball/artifacts/ 与 SHA256SUMS（不提交 Git）
```

## 命令语义

所有命令在 `murus/` 下执行。`make run` 只构建 hypervisor（不构建 guest 工件）；
`make test SCENARIO=<name>` 运行 `scenarios.json` 指定的测试脚本。

| 命令 | 做什么 / 构建什么 | 不做什么 | 前置 | 连接 / 退出 | 期望输出与日志 | 限制 / 失败下一步 |
| --- | --- | --- | --- | --- | --- | --- |
| `make help` | 从 `scenarios.json` 打印场景、布局、配置与判据 | 不构建、不启动 QEMU | Python 3 | 无 | 场景列表/计划 | 与文档不符时以 `scenarios.json` 为准 |
| `make build` | 交叉编译 release hypervisor（`aarch64-unknown-none`）；带 `SCENARIO` 时按该场景配置构建 | 不构建 guest 工件、不启 QEMU | Rust 工具链 | 无 | 零警告构建；产物 `target/aarch64-unknown-none/release/murus-hv` | 编译失败先查 `rust-toolchain.toml` |
| `make check` | fmt、clippy、host 单测、doctest、场景元数据、`check-rename.py`、`check-docs-commands.py`、追溯、平台边界、FP、unsafe、可选 deny/geiger/REUSE | 不启 QEMU、不建 guest 工件 | Rust、Python、`sh`；可选工具缺省打印 `SKIP` | 无，退出码 0 为通过 | 各门禁 PASS/汇总 | 优先修第一处失败；可选工具以 CI 为准 |
| `make test` | 主机单测：`murus-hv-core` 与 `murus-config` | 不建 guest 工件、不启 QEMU | Rust | 无 | cargo test 汇总 | 见 cargo 输出 |
| `make test SCENARIO=<name>` | 用该场景配置构建 hypervisor 并跑其脚本断言 | 不自动重建 guest 工件、不检查工件新鲜度 | 按场景见 [scenarios.md](scenarios.md)；需 gdb 的场景另见前置 | 脚本判据决定退出码（故障注入场景按文档期望非零） | 脚本打印 PASS/FAIL 与日志尾部；日志在 `target/test-<name>-logs/` | 先看末尾 20 行与 `doc/user/troubleshooting.md` |
| `make run` | 按场景配置构建 hypervisor 并交互启动 QEMU（默认 `qemu-4vm`） | 不建 guest 工件 | 同场景；console 场景用 `stty raw -echo; stty opost onlcr; nc 127.0.0.1 4444; stty sane` | QEMU monitor/console 退出；见 [console.md](console.md) | 启动打印配置/工件/连接/日志路径；日志 `target/murus-hv-uart.log`、`target/murus-vm-uart.log` | 限制：QEMU 结果只作机制验证；失败查 artifacts 与 QEMU 版本 |
| `make debug` | 构建后以 gdb stub 暂停启动 QEMU（`localhost:1234`） | 不建 guest 工件 | aarch64 gdb | gdb 连接后退出/继续 | 打印连接提示 | gdb 环境见 troubleshooting |
| `make clean` | 删除 cargo 构建输出 | 不删 `tarball/artifacts/` 工件 | Rust | 无 | 命令成功 | 需要时再跑 `build-all.sh` |

## 角色与配置

4-VM 布局：`primacy`（安全 VM，pCPU0 独占）、`service`（服务 VM，pCPU1 独占）、
`guest1`（通用 VM，pCPU2 独占）、`guest2`（通用 Linux VM，2 vCPU，pCPU3 TDM）。
`primacy` 安全目标为 ASIL-D（安全目标，非认证状态）。配置真值在
`crates/platform-qemu-virt/config/qemu-4vm*.toml`；`qemu-4vm-full` 是 QEMU 产品形态
累积参考配置。`[[boot_group]]` 目前只在配置/校验/生成层与 DTB 中存在；运行时按
VM 索引和固定 PSCI 顺序启动，不消费 `boot_group` 做分阶段启动（该能力待 Phase 2）。

### 角色期望

以下映射只是当前验证形态的占位期望，不是真实车上 OS/产品交付，也不是 Murus 的 OS 选型：

| 通用角色 | 对应业务位（占位期望） | 当前承载 |
| --- | --- | --- |
| `primacy` | 仪表 / 安全显示位 | 安全目标 ASIL-D（安全目标，非认证状态）；OS/显示栈由集成方选型 |
| `guest1` | ADAS 位 | 通用 Linux guest，virtio/SMMU 数据面验证 |
| `guest2` | Android 位 | 通用 Linux guest，2 vCPU / TDM 验证 |

仪表位历史上曾称 ASIL-B；2026-12-24 更正为 ASIL-D 安全目标，详见 ADR-017 与
[`murus-archive/design/project-vision.md`](https://github.com/MurusHV/docs/blob/develop/murus-archive/design/project-vision.md) 的追加更正。

## 日志位置

- 交互运行：`target/murus-hv-uart.log`（EL2/UART0）、`target/murus-vm-uart.log`（VM/UART1）。
- 自动场景：`target/test-<scenario>-logs/`（各脚本的 hv/vm UART 及 console 记录）。
- guest 工件与校验清单：`tarball/artifacts/`、`tarball/artifacts/SHA256SUMS`（构建产物，不提交 Git）。

## 下一步

- 选场景与判据：见 [scenarios.md](scenarios.md)。
- 连接 console 与 escape：见 [console.md](console.md)。
- 失败排查：见 [troubleshooting.md](troubleshooting.md)。
