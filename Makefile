# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
# Murus Phase 0 — top-level Makefile.
#
# Targets:
#   make build      build the hypervisor (release, aarch64-unknown-none)
#   make run        run interactively in QEMU (prints the EL2 banner and switch
#                   lines forever; quit with Ctrl-A x)
#   make test       run host-side unit tests (cargo test -p murus-hv-core)
#   make debug      suspend QEMU and start a GDB stub (localhost:1234)
#   make test-run   deterministic run: exit via semihosting after N switches
#                   and assert TEST PASS
#   make clean      remove build artifacts
#
# Environment: `cargo`/`rustc` live in `~/.cargo/bin` (not on the default PATH).
# GNU Make runs a recipe command with no shell metacharacters through an execvp
# fast path using Make's own process environment, so `export PATH` only affects
# commands that actually run through a shell. CARGO and QEMU must therefore be
# absolute paths rather than relying on `export PATH`.

# ---- Toolchain (absolute paths; see execvp note above) ----------------------
export PATH := $(HOME)/.cargo/bin:$(PATH)

TARGET        := aarch64-unknown-none
CARGO         := $(HOME)/.cargo/bin/cargo
QEMU_HOME     := $(HOME)/.local/qemu/bin/qemu-system-aarch64
QEMU          := $(shell if [ -x "$(QEMU_HOME)" ]; then echo "$(QEMU_HOME)"; else command -v qemu-system-aarch64; fi)

# Hypervisor ELF and QEMU arguments (per doc/prompt-phase0.md).
#
# The `-m` argument is the single source of truth for guest RAM: it is derived
# from `RAM_SIZE_MIB` in crates/platform-qemu-virt/src/memory.rs (C2), so it can
# never drift from the hypervisor's view of RAM. If the constant is renamed or
# removed, the `ifeq` guard below fails the build loudly.
RAM_MIB := $(shell sed -n 's/^const RAM_SIZE_MIB: u64 = \([0-9][0-9]*\);.*/\1/p' \
	crates/platform-qemu-virt/src/memory.rs)
ifeq ($(strip $(RAM_MIB)),)
$(error failed to derive RAM_MIB from crates/platform-qemu-virt/src/memory.rs)
endif

KERNEL        := target/$(TARGET)/release/murus
QEMU_ARGS     := -M virt,virtualization=on,gic-version=3 \
                 -cpu cortex-a72 \
                 -m $(RAM_MIB) \
                 -kernel $(KERNEL) \
                 -nographic

.PHONY: all build run test debug test-run clean

all: build

build:
	$(CARGO) build --release --target $(TARGET)

# Interactive run: prints switch lines until the user quits QEMU with Ctrl-A x.
run: build
	$(QEMU) $(QEMU_ARGS)

# Host-side unit tests (stage-2 builder, partition, VM, scheduler, IPC).
test:
	$(CARGO) test -p murus-hv-core

# GDB debugging: QEMU suspends and listens on localhost:1234; connect with
# `gdb-multiarch` from another terminal.
debug: build
	$(QEMU) $(QEMU_ARGS) -s -S

# Deterministic run: build with the `test-run` feature so `boot::run` exits via
# semihosting SYS_EXIT after TEST_SWITCHES(=12) context switches, ending QEMU
# with the guest's exit code; 0 = TEST PASS. `make run`/`make build` remain
# feature-free and run forever (B5: separate termination for run vs test-run).
test-run:
	$(CARGO) build --release --target $(TARGET) \
		-p murus-platform-qemu-virt --features test-run
	$(QEMU) $(QEMU_ARGS) \
		-semihosting-config enable=on,target=native

clean:
	$(CARGO) clean
