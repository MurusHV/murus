#!/bin/sh
# 编译并在 QEMU（aarch64）上运行。用法：./run.sh
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"

cargo build --release

QEMU_BIN="${QEMU:-}"
if [ -z "$QEMU_BIN" ]; then
    if command -v qemu-system-aarch64 >/dev/null 2>&1; then
        QEMU_BIN=$(command -v qemu-system-aarch64)
    elif [ -x "$HOME/.local/qemu/bin/qemu-system-aarch64" ]; then
        QEMU_BIN="$HOME/.local/qemu/bin/qemu-system-aarch64"
    elif [ -x /opt/local/bin/qemu-system-aarch64 ]; then
        QEMU_BIN=/opt/local/bin/qemu-system-aarch64
    else
        echo "找不到 qemu-system-aarch64；可用 QEMU=/path/to/qemu-system-aarch64 ./run.sh 指定" >&2
        exit 1
    fi
fi

echo "==> $QEMU_BIN"
exec "$QEMU_BIN" \
    -M virt \
    -cpu cortex-a53 \
    -m 128M \
    -nographic \
    -semihosting \
    -kernel target/aarch64-unknown-none/release/hello-aarch64
