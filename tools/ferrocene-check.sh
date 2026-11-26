#!/usr/bin/env bash
# 用 Ferrocene 工具链验证「只使用认证子集」。
#
# 背景：ferrocene::unvalidated lint 与 #[ferrocene::prevalidated] 属性是 Ferrocene 对
# rustc 的补丁，普通 rustc（含官方 1.99.1）不认识：裸写会得到
#   error[E0710]: unknown tool name `ferrocene`
# 所以源码中的标注全部用自定义 cfg `ferrocene` 门控（见 crate 根的
# `#![cfg_attr(ferrocene, deny(warnings))]` /
# `#![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]` 与
# doc/ferrocene-certified-subset.md §7）。
#
# cfg 由各 crate 的 build.rs 试编译探测后自动打开，**不用 RUSTFLAGS**：
# RUSTFLAGS 会整体覆盖 .cargo/config.toml 里的 [target.*] rustflags，
# 把 -Tlinker.ld 之类的链接参数丢掉（实测链接期报 undefined symbol: __stack_top）。
#
# 本脚本的职责：
#   1. 探测当前 rustc 是否带 Ferrocene 补丁（能编译 ferrocene::unvalidated）；
#      否 → 明确报错退出码 3，提示必须使用 Ferrocene 认证工具链，绝不静默跳过检查；
#   2. 是 → 设 FERROCENE_REQUIRED=1（build.rs 探测失败即 panic，杜绝静默关闭）
#      后执行 cargo（默认 build --release）。
#
# 退出码：0 正常；1 探测出现意外失败；2 找不到 Cargo.toml；3 编译器不是 Ferrocene；
#         4 指定了 softfloat 目标；5 有 crate 根漏配认证 cfg_attr。
#
# 用法（在 Cargo workspace 根目录执行）：
#   tools/ferrocene-check.sh                              # cargo build --release
#   tools/ferrocene-check.sh test                        # 主机侧单元测试
#   tools/ferrocene-check.sh build --release --target aarch64-unknown-none
#
# 认证构建的硬性前提（doc/ferrocene-certified-subset.md §3.4）：
#   * Ferrocene 26.11.x 二进制（订阅版 tarball；自行编译源码不构成认证物项）；
#   * 在 x86_64-unknown-linux-gnu 主机上执行；
#   * 目标必须是 aarch64-unknown-none（软浮点变体不在 Ferrocene 支持列表内）。

set -euo pipefail

# 默认在 Cargo workspace 根执行；也允许在已经有 Cargo.toml 的子目录（如 lab）里直接跑。
invoked_from=$PWD
repo_root=$(cd "$(dirname "$0")/.." && pwd)
if [ ! -f "$invoked_from/Cargo.toml" ] && [ -f "$repo_root/Cargo.toml" ]; then
    cd "$repo_root"
fi

# 非交互 shell（脚本、CI）通常不带 rustup 的 bin 目录，先补 PATH。
if ! command -v rustc >/dev/null 2>&1; then
    for dir in "${CARGO_HOME:-}" "$HOME/.cargo/bin"; do
        if [ -n "$dir" ] && [ -d "$dir" ]; then
            PATH="$dir:$PATH"
        fi
    done
    export PATH
fi

if ! command -v rustc >/dev/null 2>&1; then
    echo "error: rustc 不在 PATH（需要 rustup 安装的 1.99.1 或 Ferrocene 工具链）" >&2
    exit 2
fi

if [ ! -f Cargo.toml ]; then
    echo "error: 当前目录（$(pwd)）与仓库根都没有 Cargo.toml；请在 Cargo workspace 根执行。" >&2
    echo "       Phase 0 骨架尚未建立时，可先在 lab 里试：" >&2
    echo "       (cd lab/hello-aarch64 && ../../tools/ferrocene-check.sh)" >&2
    exit 2
fi

for arg in "$@"; do
    case "$arg" in
        *softfloat*)
            echo "error: '$arg' 不是 Ferrocene 认证目标：aarch64-unknown-none-softfloat" >&2
            echo "       不在 Ferrocene 支持列表内（35 个受支持目标中只有 aarch64r82/aarch64v8r" >&2
            echo "       有 softfloat 变体）。Hypervisor 基线请用 aarch64-unknown-none。" >&2
            exit 4
            ;;
    esac
done

probe_dir=$(mktemp -d)
trap 'rm -rf "$probe_dir"' EXIT

cat >"$probe_dir/probe.rs" <<'RS'
#![warn(ferrocene::unvalidated)]
fn main() {}
RS

if ! rustc --edition 2021 "$probe_dir/probe.rs" -o "$probe_dir/probe" >"$probe_dir/log" 2>&1; then
    if grep -qE 'E0710|unknown tool name .ferrocene.' "$probe_dir/log"; then
        {
            echo "error: 当前编译器不支持 ferrocene::unvalidated"
            echo "       $(rustc --version -v | head -1)（$(command -v rustc)）"
            echo "       这是普通 rustc，没有 Ferrocene 的认证补丁。"
            echo "       认证子集检查必须在 Ferrocene 26.11.x 工具链下执行（订阅版二进制 +"
            echo "       x86_64-unknown-linux-gnu 主机，目标 aarch64-unknown-none）。"
            echo "       参见 doc/ferrocene-certified-subset.md §7 与 §3.4。"
        } >&2
        exit 3
    fi
    echo "error: 探测 ferrocene lint 时出现意外失败：" >&2
    cat "$probe_dir/log" >&2
    exit 1
fi

echo "==> 编译器支持 ferrocene::unvalidated：$(rustc --version)"

# 编译器支持 ≠ 每个 crate 都开了检查：build.rs 探测只作用于"有 build.rs 的 crate"，
# 新加的 crate 若忘了复制 build.rs / crate 根 cfg_attr，认证作业会静默漏检。
# 这里按 cargo metadata 列出所有 crate 根，逐个确认带 deny 标注。
if ! crate_roots=$(cargo metadata --no-deps --format-version 1 2>/dev/null \
    | grep -o '"src_path":"[^"]*"' | sed 's/.*:"//; s/"$//'); then
    crate_roots=""
fi
if [ -z "$crate_roots" ]; then
    echo "warning: 无法通过 cargo metadata 枚举 crate 根，跳过 crate 根认证标注检查" >&2
else
    missing=""
    for root in $crate_roots; do
        case "$root" in
            */build.rs|*/tests/*|*/benches/*|*/examples/*) continue ;;
        esac
        if ! grep -q 'cfg_attr(ferrocene, deny(ferrocene::unvalidated))' "$root"; then
            missing="$missing
  $root"
        fi
    done
    if [ -n "$missing" ]; then
        echo "error: 以下 crate 根缺少 Ferrocene 认证标注（两态构建不完整）：$missing" >&2
        echo "       每个 crate 根需要：" >&2
        echo '         #![cfg_attr(ferrocene, deny(warnings))]' >&2
        echo '         #![cfg_attr(ferrocene, deny(ferrocene::unvalidated))]' >&2
        echo "       以及同名 build.rs（模板见 lab/hello-aarch64/build.rs）。" >&2
        echo "       参见 doc/ferrocene-certified-subset.md §7。" >&2
        exit 5
    fi
fi

# 不再注入 RUSTFLAGS（会覆盖 .cargo/config.toml 的 target rustflags）。
# 认证模式由 build.rs 的 rustc-cfg=ferrocene 打开；FERROCENE_REQUIRED=1 让 build.rs
# 在探测失败时直接 panic，保证"认证构建"不会在普通 rustc 上静默降级。
export FERROCENE_REQUIRED=1

if [ "$#" -eq 0 ]; then
    set -- build --release
fi

echo "==> cargo $*"
echo "    FERROCENE_REQUIRED=1（认证 lint：deny(warnings) + deny(ferrocene::unvalidated)）"
exec cargo "$@"
