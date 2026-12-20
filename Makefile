# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
# Murus Phase 1 — top-level Makefile.
#
# Targets:
#   make build      build the hypervisor (release, aarch64-unknown-none)
#   make run        run in QEMU (prints the EL2 banner and switch lines to
#                   stdout, VM output to target/murus-vm-uart.log)
#   make test       run host-side tests (murus-hv-core + murus-config fixtures)
#   make debug      suspend QEMU and start a GDB stub (localhost:1234)
#   make test-run   deterministic run: exit via semihosting after N switches
#                   and assert TEST PASS
#   make test-inject build with test-run and assert an injected stage-2 fault
#                   surfaces as TEST FAIL (needs an aarch64-capable gdb;
#                   auto-detected, or pass GDB=/path/to/gdb)
#   make test-inject-nested inject a fault while the vGIC maintenance handler
#                   runs and assert the nested EL2 path exits 5 deterministically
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
# from `RAM_SIZE_MIB` in crates/platform-qemu-virt/src/memory.rs (C2) via
# tools/ram_mib.sh, so it can never drift from the hypervisor's view of RAM. If
# the constant is renamed or removed, the script exits 1 and the `ifeq` guard
# below fails the build loudly.
RAM_MIB := $(shell tools/ram_mib.sh)
ifeq ($(strip $(RAM_MIB)),)
$(error failed to derive RAM_MIB from crates/platform-qemu-virt/src/memory.rs)
endif

KERNEL        := target/$(TARGET)/release/murus
# VM virtual-UART output is routed to the second PL011 (UART1) through its own
# shared chardev; hypervisor logs stay on UART0/stdio.
VM_UART_LOG   := $(CURDIR)/target/murus-vm-uart.log
QEMU_ARGS     := -M virt,virtualization=on,gic-version=3 \
                 -cpu cortex-a72 -smp 4 \
                 -m $(RAM_MIB) \
                 -kernel $(KERNEL) \
                 -display none -monitor none \
                 -serial stdio -serial file:$(VM_UART_LOG)

.PHONY: all build run test debug test-run test-inject test-inject-nested test-m3 test-m3-sa004 test-m4 test-m4-sa003 test-m5 test-ipc test-ipc-linux clean

all: build

build:
	$(CARGO) build --release --target $(TARGET) -p murus-platform-qemu-virt

# Interactive run: prints switch lines until the user quits QEMU with Ctrl-A x.
run: build
	rm -f $(VM_UART_LOG)
	$(QEMU) $(QEMU_ARGS)

# Host-side unit tests (stage-2 builder, partition, VM, scheduler, IPC,
# configuration parser/validator and negative fixtures).
test:
	$(CARGO) test -p murus-hv-core
	$(CARGO) test -p murus-config

# GDB debugging: QEMU suspends and listens on localhost:1234; connect with
# `gdb-multiarch` from another terminal.
debug: build
	$(QEMU) $(QEMU_ARGS) -s -S

# Deterministic run: build with the `test-run` feature so `boot::run` exits via
# semihosting SYS_EXIT after every active core reaches TEST_SWITCHES(=12)
# rounds, ending QEMU with the guest's exit code; 0 = TEST PASS. `make run`/`make build` remain
# feature-free and run forever (B5: separate termination for run vs test-run).
test-m5:
	python3 tools/test-m5.py boot
	python3 tools/test-m5.py tdm
	python3 tools/test-m5.py test-run

test-ipc:
	python3 tools/test-ipc.py

# Linux VM IPC: host-generated DTB endpoints, built-in platform driver and a
# static guest smoke-test binary. Requires M3 guest artifacts with the driver.
test-ipc-linux:
	python3 tools/test-linux-ipc.py

test-run:
	$(CARGO) build --release --target $(TARGET) \
		-p murus-platform-qemu-virt --features test-run
	rm -f $(VM_UART_LOG)
	$(QEMU) $(QEMU_ARGS) \
		-semihosting-config enable=on,target=native

# Fault-injection regression (N-6/N-24): the script builds with test-run itself
# and asserts that an injected stage-2 fault surfaces as `TEST FAIL` with QEMU
# exit code 4 (and not `TEST PASS`). Requires gdb-multiarch (CI installs it).
test-inject:
	tools/inject-stage2-fault.sh

# Nested-EL2 regression (N-25/N-26): inject an EL2 fault from inside the vGIC
# maintenance interrupt handler and assert the nested path logs and exits 5.
test-inject-nested:
	tools/inject-el2-nested.sh

# M3 end-to-end tests. They require the sibling guests/service-vm build outputs
# in ../tarball/m3 (Image + initramfs + rootfs); CI builds those first.
test-m3:
	python3 tools/test-m3.py normal

test-m3-sa004:
	python3 tools/test-m3.py sa004

# M4 end-to-end tests: QEMU virt with iommu=smmuv3 and host PCIe devices for
# the service VM (needs the M3 guest artifacts in ../tarball/m3).
test-m4:
	python3 tools/test-m4.py normal

test-m4-sa003:
	python3 tools/test-m4.py sa003

clean:
	$(CARGO) clean
