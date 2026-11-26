#!/bin/sh
# 以 Hypervisor 方式启动：虚拟机进入 EL2、GICv3（含 vGIC 虚拟化扩展）。
#
# 用法：./run-hyp.sh [payload.elf]
#   -S 让 QEMU 停在复位状态等你接调试器；-s 打开 gdb stub（localhost:1234）
#   调 hypervisor 时常用：./run-hyp.sh -S 然后另开终端 aarch64-elf-gdb -ex "target remote :1234"
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"

PAYLOAD="${1:-target/aarch64-unknown-none/release/hello-aarch64}"

QEMU_BIN="${QEMU:-}"
if [ -z "$QEMU_BIN" ]; then
    if command -v qemu-system-aarch64 >/dev/null 2>&1; then
        QEMU_BIN=$(command -v qemu-system-aarch64)
    else
        QEMU_BIN="$HOME/.local/qemu/bin/qemu-system-aarch64"
    fi
fi

exec "$QEMU_BIN" \
    -M virt,virtualization=on,gic-version=3 \
    -cpu max \
    -smp 2 \
    -m 2G \
    -nographic \
    -semihosting \
    -kernel "$PAYLOAD"
