# hello-aarch64 — 最小 aarch64 裸机程序（Rust + QEMU virt）

在 Intel Mac 上交叉编译 aarch64 裸机可执行文件，并在 QEMU 的 `virt` 机器上运行。

## 一、编译侧：不需要 aarch64 交叉 GCC

`aarch64-unknown-none` 这个内置 target 自带：

- `core` / `compiler_builtins`（`rust-std` 组件里的 no_std 部分）
- 链接器 `rust-lld`（LLD 本身就支持多架构，不需要 `aarch64-elf-gcc`）
- `llvm-tools-preview` 提供的 `rust-objcopy` / `llvm-objdump` / `llvm-nm`（做裸二进制、反汇编）

需要的 rustup 组件：

```sh
rustup target add aarch64-unknown-none aarch64-unknown-none-softfloat
rustup component add llvm-tools-preview
```

> 国内网络加镜像：`export RUSTUP_DIST_SERVER=https://mirrors.tuna.tsinghua.edu.cn/rustup`
> `softfloat` 变体仅供实验：它不在 Ferrocene 支持的目标列表内（见
> [doc/ferrocene-certified-subset.md](../../doc/ferrocene-certified-subset.md) §3.4），
> 认证交付必须用 `aarch64-unknown-none`。

## 二、构建

```sh
cargo build --release
```

产物 `target/aarch64-unknown-none/release/hello-aarch64`：

```
ELF 64-bit LSB executable, ARM aarch64, statically linked
start address: 0x0000000040080000
```

裸二进制（某些引导方式需要）：

```sh
# rustup 不会为 llvm-tools 在 ~/.cargo/bin 建代理，直接从工具链 sysroot 取（随仓库锁定的 1.99.1 解析）
TOOL_BIN="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin"
"$TOOL_BIN/rust-objcopy" -O binary \
  target/aarch64-unknown-none/release/hello-aarch64 target/hello-aarch64.bin
```

## 三、运行

```sh
./run.sh          # 普通裸机：-M virt -cpu cortex-a53，起在 EL1
./run-hyp.sh      # Hypervisor：-M virt,virtualization=on,gic-version=3 -cpu max，起在 EL2
```

预期输出（`./run.sh` / `./run-hyp.sh` 仅 `CurrentEL` 不同）：

```
[hello-aarch64] Rust bare-metal is running on QEMU virt (aarch64)
[hello-aarch64] output via PL011 UART @ 0x0900_0000
[hello-aarch64] CurrentEL = EL1        # run-hyp.sh 下为 EL2
[hello-aarch64] exiting through ARM semihosting (SYS_EXIT)
```

## 四、Ferrocene 认证 lint 的两态构建（本 lab 的示范）
源码里的认证标注全部由自定义 cfg `ferrocene` 门控，普通 rustc 1.99.1 下自动关闭，
换 Ferrocene 时由 `build.rs` 试编译探测后自动打开：

```rust
#![cfg_attr(ferrocene, deny(warnings))]
#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]
```

```sh
cargo build --release              # 普通 rustc：成功，认证 lint 关闭（build.rs 打一条提示）
../../tools/ferrocene-check.sh     # 认证入口：非 Ferrocene 编译器时退出码 3
RUSTFLAGS="--cfg ferrocene" cargo build --release   # 反例：E0710/E0433，且会丢链接参数
```

机制、`prevalidated`/`allow` 的写法、CI 落地见
[doc/ferrocene-certified-subset.md](../../doc/ferrocene-certified-subset.md) 第 7 节。

## 五、反汇编审计：确认产物不碰 FP/SIMD

```sh
cargo build --release
../../tools/fp-audit.sh -v        # 自动扫 target/ 下的最终 ELF；退出码 0 = 干净
../../tools/fp-audit.sh target/aarch64-unknown-none/release/hello-aarch64   # 也可显式传文件
```

本 lab 产物实测 106 条指令、0 条 FP/SIMD。判定规则与"`u8` 循环被自动向量化成 NEON"的实测见
[doc/ferrocene-certified-subset.md](../../doc/ferrocene-certified-subset.md) §3.5。

## 六、本机已安装的 QEMU（不是 MacPorts）

QEMU 装在 **`~/.local/qemu`**（`bin/qemu-system-aarch64`，版本 11.1.3），只编了 `aarch64-softmmu`
一个 target、纯 TCG，不依赖 `/opt/local`，也不需要 sudo。

| 组件 | 版本 | 位置 |
| --- | --- | --- |
| qemu | 11.1.3（aarch64-softmmu，TCG） | `~/.local/qemu/bin/qemu-system-aarch64` |
| glib | 2.88.3 | `~/.local/qemu/lib` |
| pixman | 0.46.4 | 同上 |
| pcre2 | 10.46 | 同上 |
| libffi | 3.6.0 | 同上 |
| libfdt (dtc) | 1.7.2 | 同上 |
| ninja / meson / pkg-config | 1.13.1 / 1.11.1 / 0.29.2 | 同上 |

构建源码留在 `~/.local/src`。为在 Apple Clang 14（本机 CLT 版本）下编译，对 QEMU 11 做了两处最小改动：

1. `meson.build` 的编译器版本检查：Apple Clang 门槛 15 → 14（Apple Clang 14 即 LLVM 14，已满足其对其他 Clang 的 10.0 要求）；
2. `hw/arm/fsl-imx8mm.c`、`hw/arm/fsl-imx8mp.c` 中函数内 `static const struct` 初始化引用了另一个
   static 数组成员，Clang 14 不接受（GCC 扩展）；去掉 `static` 即可。这两块与 `virt` 无关。

> MacPorts 那条路没走通：它的 postinstall 卡在 `port selfupdate` 的 rsync（`rsync.macports.org`
> 国内不通），且 `packages.macports.org` 没有 darwin_21 的二进制包，只能全量源码编译几十个依赖 +
> 全 target 的 QEMU。`port` 本体已装好，安装器可以直接取消，不影响 `~/.local/qemu`。

想把 QEMU 加进 PATH：

```sh
echo 'export PATH="$HOME/.local/qemu/bin:$PATH"' >> ~/.zshrc
```

## 七、跑 Hypervisor 时要注意的

- **`virtualization=on` 是必须的**：QEMU 的 `virt` 机器默认 `virtualization=off`（源码里 `vms->virt = false`），
  不开的话 CPU 没有 EL2，guest 从 EL1 起，`hvc` 之类直接不可用。
- 开了之后 `hw/arm/boot.c` 选“最高可用 EL”启动：无 EL3 时即 **EL2**（`-cpu max,secure=on` 才会到 EL3）。
- **GIC 用 `gic-version=3`**：vGIC 的 ICH_* 系统寄存器、维护中断都依赖 GICv3；`-cpu max` 比具体型号给的功能多。
  `-cpu cortex-a53`（与 Ferrocene 唯一允许的 `-C target-cpu=cortex-a53` 对齐）在 `virtualization=on` 下同样从 EL2 复位，本 lab 实测可用。
- **PSCI 会被 QEMU 关掉**：启动到 EL2 且用 HVC 做 PSCI conduit 时，QEMU 把 `psci-conduit` 置为 disabled
  （HVC 归 guest hypervisor 自己用），所以别指望 QEMU 帮你做 CPU_ON/SYSTEM_OFF，得自己实现。
- 调试：`run-hyp.sh` 里加 `-s -S`，另开终端 `aarch64-elf-gdb -ex "target remote :1234"`。

## 布局约定

| 项 | 值 |
| --- | --- |
| 内核加载地址 | `0x4008_0000`（QEMU virt RAM 从 `0x4000_0000` 开始） |
| 栈顶 | `0x4018_0000`（栈向下增长） |
| UART | PL011 `0x0900_0000`（`virt` 机器的串口） |
| 退出方式 | ARM semihosting `SYS_EXIT`（AArch64：x1 指向 `{0x20026, status}` 参数块），需 `-semihosting` |

换 `-M virt` 的内存大小或在真实硬件上跑时，记得同步改 `linker.ld` 里的地址。
