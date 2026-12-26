<!-- SPDX-FileCopyrightText: 2026 Murus contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->
# toolchain-setup.md
> 本文记录本机为 **Ferrocene 26.11.0 认证基线（Rust 1.99.1）** 所做的工具链安装、版本锁定与交叉编译验证，便于在其他开发机复现，也作为环境侧的审计记录。
>
> 基线依据见 [ferrocene-certified-subset.md](./ferrocene-certified-subset.md) §2.3、§3.4 与 §6；Phase 0 的完整要求见 [prompt-phase0.md](./prompt-phase0.md)。两态构建（开发用普通 rustc、认证检查用 Ferrocene）见 subset 文档第 7 节。

## 1. 结论速览

| 项 | 值 |
| --- | --- |
| 主机 | Intel Mac（`x86_64-apple-darwin`，macOS 12 / Apple Clang 14） |
| rustup | 1.29.3 |
| 编码基线工具链（开发用） | `1.99.1-x86_64-apple-darwin`（`rustc 1.99.1 (58cf8f9c3 2026-10-13)`） |
| 全局默认工具链 | `stable` = 1.100.0（保持不变，不影响其他项目） |
| 仓库内生效工具链 | 由仓库根 `rust-toolchain.toml` 覆盖为 1.99.1 |
| 交叉编译 target | `aarch64-unknown-none`（**项目基线，唯一可认证目标**）、`aarch64-unknown-none-softfloat`（仅 lab 实验，不在 Ferrocene 支持列表） |
| 认证构建环境 | 本机**不做**认证构建：需 `x86_64-unknown-linux-gnu` 主机 + 订阅版 Ferrocene 26.11.x（见 subset 文档 §3.4） |
| LLVM 工具 | 1.99.1 自带 `llvm-tools-preview`（`rust-objcopy` / `llvm-objdump` / `llvm-cov` 等） |
| 模拟器 | QEMU 11.1.3（`~/.local/qemu/bin/qemu-system-aarch64`，aarch64-softmmu，TCG） |
| Ferrocene 源码 | `ferrocene/`，已检出 `release/1.99`，`src/version = 1.99.1`，`ferrocene/version = 26.11.0`，本地 tag `26.11` |

## 2. 安装命令（复现用）

```sh
export PATH="$HOME/.cargo/bin:$PATH"

rustup toolchain install 1.99.1 \
  --profile default \
  --component llvm-tools-preview \
  --target aarch64-unknown-none,aarch64-unknown-none-softfloat
```

- `--profile default` 带入 rustc / cargo / rust-docs / rustfmt / clippy；
- 两个 aarch64 target 都装，但**只有 `aarch64-unknown-none` 是认证目标**（`-softfloat` 变体不在
  Ferrocene 支持列表内，见 subset 文档 §3.4）；softfloat 仅保留给 lab 里已有的实验程序；
- **不需要** `aarch64-elf-gcc`：`aarch64-unknown-none*` 是内置 target，链接器用 rustup 自带的
  `rust-lld`，`llvm-tools-preview` 提供 ELF→bin 与反汇编工具。

## 3. 版本锁定：仓库根 `rust-toolchain.toml`

```toml
[toolchain]
channel = "1.99.1"
profile = "default"
components = ["rustfmt", "clippy", "llvm-tools-preview"]
targets = ["aarch64-unknown-none", "aarch64-unknown-none-softfloat"]
```

效果（任何在该仓库目录下执行的 `cargo` / `rustc`）：

```
$ rustup show active-toolchain
1.99.1-x86_64-apple-darwin (overridden by '/Users/aningsk/work/Hypervisor/rust-toolchain.toml')
$ rustc --version
rustc 1.99.1 (58cf8f9c3 2026-10-13)
```

仓库外仍是全局默认的 1.100.0。`targets` / `components` 字段让新机器 clone 后首次编译时
rustup 自动补齐组件，不依赖手工 `rustup target add`。

> 副作用：`ferrocene/`（编译器源码）位于本仓库内，在其中直接跑 `cargo` 也会被解析到 1.99.1。
> 将来若要构建 Ferrocene 工具链本身，需按它自己的 bootstrap 流程使用专用工具链，
> 可在该目录临时 `rustup override set <bootstrap-toolchain>` 覆盖。

## 4. 交叉编译验证（1.99.1 实测）

在 `lab/hello-aarch64`（`no_std`、`panic=abort`、rust-lld + `linker.ld`）：

```sh
cargo build --release                                   # aarch64-unknown-none（.cargo/config.toml 默认）
cargo build --release --target aarch64-unknown-none-softfloat
```

两个产物均为 `ELF 64-bit LSB executable, ARM aarch64, statically linked`。

QEMU 实测输出（同一份二进制分别以 EL1 / EL2 启动）：

```
[hello-aarch64] Rust bare-metal is running on QEMU virt (aarch64)
[hello-aarch64] output via PL011 UART @ 0x0900_0000
[hello-aarch64] CurrentEL = EL1        # ./run.sh  （-M virt -cpu cortex-a53）
[hello-aarch64] CurrentEL = EL2        # ./run-hyp.sh（-M virt,virtualization=on,gic-version=3 -cpu max）
[hello-aarch64] exiting through ARM semihosting (SYS_EXIT)
```

softfloat 产物同样在 `run-hyp.sh` 下跑到 EL2，说明 lab 的交叉编译链路可用——
但该 target **不可用于认证交付**（不在 Ferrocene 支持列表）：`./run-hyp.sh target/aarch64-unknown-none-softfloat/release/hello-aarch64`。

> 期间修掉了 lab 的一个配置缺陷：`.cargo/config.toml` 原来只给 `aarch64-unknown-none`
> 配了 `-Tlinker.ld`，用 softfloat target 时链接器找不到 `__stack_top`；已为
> `aarch64-unknown-none-softfloat` 补上同样的 rustflags（Cargo 的 `[target.*]` 不支持通配符）。

## 5. llvm-tools 不在 PATH（rustup 不为它建代理）

`~/.cargo/bin` 里没有 `rust-objcopy`：rustup 只对 rustc/cargo/rustfmt/clippy 等建代理，
llvm-tools 的二进制留在工具链 sysroot 内。因此不要按旧习惯直接写 `rust-objcopy`，用：

```sh
TOOL_BIN="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin"
"$TOOL_BIN/rust-objcopy" -O binary <elf> <bin>
"$TOOL_BIN/llvm-objdump" -d <elf>
"$TOOL_BIN/llvm-cov" ...
```

上面的 `$(rustc ...)` 会自动解析到仓库锁定的 1.99.1（在仓库内执行时），工具版本与编译器一致。
Phase 0 的 Makefile 建议把 `TOOL_BIN` 做成变量，避免硬编码路径。

## 6. 环境侧的已知细节

1. **PATH**：交互式 zsh 已在 `~/.zshrc` 里 `export PATH="$HOME/.cargo/bin:$PATH"`；
   非登录/非交互 shell（如脚本）不读该文件，需自行 export。
2. **Ferrocene 白名单与规范的路径**：相对本仓库根是 `ferrocene/ferrocene/doc/`
   （`ferrocene/` 下还有一层 `ferrocene/` 产品目录），即
   `ferrocene/ferrocene/doc/symbol-report.csv`（release/1.99 快照 8957 行）。
   [ferrocene-certified-subset.md](./ferrocene-certified-subset.md) 中的路径按此已校正。
3. **白名单条目带 turbofish**：泛型类型上的关联函数写作 `core::option::Option::<T>::unwrap`，
   简写 `core::option::Option::unwrap` 匹配不到；查询务必用全限定名（见 subset 文档 §3.2 的注意）。
4. **不需要 nightly**：1.99.1 稳定版即可；Phase 0 明确不要求 nightly 特性。
5. **两态构建与认证入口**：每个 crate 根有 `#![cfg_attr(ferrocene, deny(warnings))]` /
   `#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]`，cfg 由该 crate 的 `build.rs`
   试编译探测后自动打开（模板 `lab/hello-aarch64/build.rs`）。认证检查统一走
   `tools/ferrocene-check.sh`（普通 rustc 下退出码 3；漏配 crate 根退出码 5；
   softfloat 目标退出码 4）。**不要用 `RUSTFLAGS` 传 `--cfg ferrocene`**：它会覆盖
   `.cargo/config.toml` 的 target rustflags，丢掉 `-Tlinker.ld`（详见 subset 文档 §7）。
6. **认证构建只能在 x86_64 Linux 上做**：`x86_64-apple-darwin` 的 Ferrocene 支持已在 25.08 移除，
   本机 Intel Mac 即便订阅也拿不到可用二进制；需 CI runner / Linux 容器 / 虚拟机。
7. **反汇编审计**：构建后跑 `tools/fp-audit.sh`（在产物目录直接跑，自动扫 `./target` 与仓库根
   `target` 的最终 ELF；也可显式传 ELF 路径）。退出码：0 = 无 FP/SIMD；1 = 命中（逐条打印地址与
   指令）；2 = 用法错误 / 找不到产物 / 不是 ARM64 ELF。为什么需要它、三条判定规则与"`u8` 循环被
   自动向量化成 NEON"的实测，见 subset 文档 §3.5。
8. **QEMU 不在 PATH**：用 `~/.local/qemu/bin/qemu-system-aarch64`，lab 的脚本已内置该回退路径。

## 7. Phase 1 跨仓库构建工具链（2026-12 补充）

Phase 1 的 M3/M4/M5 验收需要同时构建 `guests` 与 `service-vm`，而上文 §1–§6 只覆盖 hypervisor 的 Rust 工具链。当前完整依赖如下：

| 组件 | 要求 | 用途/说明 |
| --- | --- | --- |
| Rust | 1.99.1，`aarch64-unknown-none` target | hypervisor、SMMU shim、guest-stub；由仓库根 `rust-toolchain.toml` 锁定 |
| GNU binutils/GCC | `aarch64-linux-gnu-gcc`（当前实测 GCC 15.2） | Linux 内核；可用 `~/.local/aarch64-unknown-linux-gnu/bin` |
| clang | 宿主机 `clang`（Ubuntu 包 `clang`） | 汇编 `guest-stub`/`smmu-shim` 的 EL1 入口（`entry.s`）；因为全部 Rust 侧启用 `forbid(unsafe_code)`，不能用 `global_asm!` |
| musl 交叉工具链 | `aarch64-linux-musl-gcc`（musl 1.2.5） | 静态 `busybox`、`murus-service`、guest 测试程序；CI 通过 `guests/scripts/install-musl-toolchain.sh` 从 Alpine v3.20 安装 musl 1.2.5 sysroot 并生成 `aarch64-linux-musl-gcc` 包装器 |
| Linux kernel | 6.18.68 源 tarball；`bc flex bison libssl-dev libelf-dev` | 内核 + `murus-ipc` 模块；tarball 缓存在工作区 `tarball/` |
| BusyBox | 1.36.1 源 tarball，配置在 `service-vm/busybox/murus-busybox.config` | 静态 initramfs/rootfs 用户态；CI 下载固定 tarball |
| QEMU | 本地实测 11.1.3；CI 使用 Ubuntu 26.04 apt 包（当前 10.2.1，并在 workflow 中断言上游版本） | **Phase 1 的可复现参考平台**，不是交付目标；`aarch64-softmmu`、`-M virt,virtualization=on,gic-version=3`，M4 需 `iommu=smmuv3`；版本差异以功能验收为准 |
| 其他工具 | `make`、`python3`、`cpio`、`xz`、`e2fsprogs`（`mke2fs`）、`dtc` | guest 镜像、rootfs、initramfs、构建期 DTB 校验 |

工作区约定：

- 六个仓库（`murus`、`guests`、`service-vm`、`manifest`、`docs`、`review`）按 `manifest/default.xml` 存放在同一工作区；`murus` 是 hypervisor 仓库，guest 与 service 的构建脚本在各自的 sibling 仓库中。
- `guests/scripts/build-all.sh` 是 guest 工件入口：依次构建 `murus-service`（调用 `../service-vm/scripts/build-service.sh`）、BusyBox、rootfs、initramfs、内核与 `guest-linux.img`，并在 `tarball/m3/SHA256SUMS` 生成校验清单（SHA256SUMS 是构建产物、不提交 Git）。内核与 BusyBox tarball 缓存在工作区根 `tarball/`，产物写入 `tarball/m3/`（均不提交 Git）。
- `guests/scripts/build-all.sh` 将用户态与内核的交叉编译器分开：用户态（`murus-service`、BusyBox、测试程序）使用 `USER_CROSS_COMPILE`，内核使用 `KERNEL_CROSS_COMPILE`（默认 `aarch64-linux-gnu-`）。脚本会优先探测 `aarch64-linux-musl-gcc`（同时检查 `PATH` 与 `/opt/musl/bin`）作为用户态编译器；也可以在需要时显式覆盖。要得到符合验收要求的静态用户态，必须让 musl 工具链可用。镜像校验由 `guests/scripts/verify-artifacts.py` 完成，内核配置/补丁与模块在 `guests/kernel/` 中维护。
- 需工件场景的 Makefile 入口依赖 `../tarball/m3/`。在 clean machine 上不要只构建 `murus`：先执行 `guests/scripts/build-all.sh`，或先按 `guests/README.md` 准备固定 tarball 和工具链。`murus/doc/toolchain-setup.md`（本节）、`murus/doc/phase1-audit.md` 与 `manifest/README.md` 共同记录这条链路。

本地 macOS 验证环境曾使用：

```sh
export PATH="$HOME/.cargo/bin:$HOME/.local/aarch64-unknown-linux-gnu/bin:/opt/musl/bin:$HOME/.local/aarch64-linux-musl-cross/bin:$HOME/.local/qemu/bin:$PATH"
```

注意：CI 的 QEMU 版本与本地验证版本可以不同，CI 的安装与测试命令以 `.github/workflows/ci.yml` 和 `guests/README.md` 为准；不要把本机路径硬编码进交付脚本。QEMU 仅承担 Phase 1 虚拟化/IOMMU 机制参考，真板端口与 SMMU 攻击面在 Phase 2 重新枚举（见 `doc/architecture-freeze.md`）。

## 更新记录（仓库发布前核对，2026-12-03）

本文是**当时的安装与验证记录**，保留原文以保证审计可追溯。以下几处与当前仓库状态不同，以本节为准：

1. **softfloat 目标已移除**：根 `rust-toolchain.toml` 的 `targets` 现已只有 `aarch64-unknown-none`，`.cargo/config.toml` 也已删除 `[target.aarch64-unknown-none-softfloat]` 段。理由见 §2 与 `ferrocene-certified-subset.md` §3.4：该变体不在 Ferrocene 认证列表内，且 Phase 0 基线明确用 hard-float；`tools/ferrocene-check.sh` 对 softfloat 产物仍以退出码 4 拒绝。§2 的 `rustup target add` 命令与 §4 的 softfloat 实测因此仅作历史记录。
2. **`ferrocene/` 已移出本仓库**：编译器源码现位于工作区顶层（与 `murus/` 并列），不再随代码仓库分发；§3 关于「在其中直接跑 `cargo` 会被解析到 1.99.1」的提示仍适用于该目录本身。
3. **`lab/hello-aarch64` 已移出本仓库**：探索性原型现位于工作区顶层 `lab/`，属非交付素材；文中的「模板 `lab/hello-aarch64/build.rs`」指该原型的 build.rs，其 Ferrocene 探测逻辑已复制进 `crates/*/build.rs`。
4. **QEMU 路径探测**：Makefile 与 `tools/inject-stage2-fault.sh` 已内置 `~/.local/qemu/bin/qemu-system-aarch64` 的优先探测与 PATH 回退，不再依赖 lab 脚本。
