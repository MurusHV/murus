# Murus Phase 0 —— 顶层 Makefile
#
# 目标：
#   make build      构建 hypervisor（release，aarch64-unknown-none）
#   make run        在 QEMU 中交互运行（打印 EL2 banner 与调度行，Ctrl-A x 退出）
#   make test       运行主机侧单元测试（cargo test -p murus-hv-core）
#   make debug      在 QEMU 中挂起并启动 GDB stub（localhost:1234）
#   make test-run   确定性运行：切换 N 次后 semihosting 退出并断言 TEST PASS
#   make clean      清理构建产物
#
# 环境：本机 `cargo`/`rustc` 位于 `~/.cargo/bin`（不在默认 PATH）。注意 GNU Make
# 对「无 shell 元字符的简单命令」会走 execvp 快路径、直接用 Make 进程自身的
# 环境 PATH（`export PATH` 只对经 shell 运行的 recipe 生效），因此 CARGO/QEMU 必须
# 解析为绝对路径，不能依赖 `export PATH`。

# ---- 工具链（绝对路径，规避 Make execvp 快路径的 PATH 问题）---------------
export PATH := $(HOME)/.cargo/bin:$(PATH)

TARGET        := aarch64-unknown-none
CARGO         := $(HOME)/.cargo/bin/cargo
QEMU_HOME     := $(HOME)/.local/qemu/bin/qemu-system-aarch64
QEMU          := $(shell if [ -x "$(QEMU_HOME)" ]; then echo "$(QEMU_HOME)"; else command -v qemu-system-aarch64; fi)

# Hypervisor ELF 与 QEMU 参数（与 doc/prompt-phase0.md 一致）
KERNEL        := target/$(TARGET)/release/murus
QEMU_ARGS     := -M virt,virtualization=on,gic-version=3 \
                 -cpu cortex-a72 \
                 -m 2G \
                 -kernel $(KERNEL) \
                 -nographic

.PHONY: all build run test debug test-run clean

all: build

build:
	$(CARGO) build --release --target $(TARGET)

# 交互运行：一直打印调度行，直到用户用 Ctrl-A x 退出 QEMU。
run: build
	$(QEMU) $(QEMU_ARGS)

# 主机侧单元测试（stage-2 构建器、分区、VM、调度器、IPC）。
test:
	$(CARGO) test -p murus-hv-core

# GDB 调试：QEMU 挂起并监听 localhost:1234，另开终端 `gdb-multiarch` 连接。
debug: build
	$(QEMU) $(QEMU_ARGS) -s -S

# 确定性运行：hypervisor 切换 TEST_SWITCHES(=12) 次后通过 semihosting SYS_EXIT
# 退出，QEMU 以 guest 的退出码结束；0 = TEST PASS。
test-run: build
	$(QEMU) $(QEMU_ARGS) \
		-semihosting-config enable=on,target=native

clean:
	$(CARGO) clean
