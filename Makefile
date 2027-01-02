# SPDX-FileCopyrightText: 2026 Murus contributors
# SPDX-License-Identifier: Apache-2.0
# Murus top-level Makefile.
#
# Top-level actions only:
#   make help                 scenario list and plans from scenarios.json
#   make build                release hypervisor (aarch64-unknown-none)
#   make run [SCENARIO=...]   interactive QEMU run (default qemu-4vm)
#   make test [SCENARIO=...]  host unit tests, or one automated QEMU scenario
#   make check                local host-side gates
#   make debug [SCENARIO=...] QEMU paused with a gdb stub on localhost:1234
#   make clean                remove build output
#
# `make run` / `make debug` use the scenario metadata for their QEMU arguments;
# `make test SCENARIO=<name>` runs the scenario's script. Scenario metadata is
# the single source of truth (scenarios.json, read via tools/scenario.py).

export PATH := $(HOME)/.cargo/bin:$(PATH)

TARGET := aarch64-unknown-none
CARGO  := $(HOME)/.cargo/bin/cargo
PYTHON ?= python3
SCENARIO ?=

.PHONY: help build run test check debug clean python-check

# tools/ use `from __future__ import annotations`, which requires Python >= 3.7
# (3.6 fails with "future feature annotations is not defined"). Check before any
# target that runs the Python tooling so the error names the interpreter.
python-check:
	@$(PYTHON) -c 'import sys; sys.exit(0 if sys.version_info >= (3, 7) else "murus: $(PYTHON) is Python %d.%d, but Python >= 3.7 is required by tools/; set PYTHON=/path/to/python3, e.g. make PYTHON=/usr/bin/python3 help" % sys.version_info[:2])'

help: python-check
	$(PYTHON) tools/scenario.py help

build: $(if $(strip $(SCENARIO)),python-check)
	$(if $(strip $(SCENARIO)),MURUS_CONFIG=$$($(PYTHON) tools/scenario.py config $(SCENARIO)),) $(CARGO) build --release --target $(TARGET) -p murus-platform-qemu-virt

run: python-check
	$(PYTHON) tools/scenario.py run $(SCENARIO)

ifeq ($(strip $(SCENARIO)),)
test:
	$(CARGO) test -p murus-hv-core
	$(CARGO) test -p murus-config
else
test: python-check
	$(PYTHON) tools/scenario.py test $(SCENARIO)
endif

debug: python-check
	$(PYTHON) tools/scenario.py debug $(SCENARIO)

# Host-side gates available on this machine. CI-only tools (cargo-deny,
# cargo-geiger, REUSE) are invoked when installed and reported as SKIP when
# absent; build-and-test installs them and runs the same gates.
# tools/check-rename.py is the batch-5 machine truth check for role names,
# connection scheme, UART escape, configs, scenarios, CI and docs.
check: python-check
	$(CARGO) fmt --all -- --check
	$(CARGO) clippy --target $(TARGET) -p murus-hv-core -p murus-platform-qemu-virt -p murus-guest-stub -p murus-smmu-shim --lib --bins -- -D warnings
	$(CARGO) clippy -p murus-hv-core --all-targets -- -D warnings
	$(CARGO) clippy -p murus-config --all-targets -- -D warnings
	$(CARGO) test -p murus-hv-core
	$(CARGO) test -p murus-config
	$(CARGO) test --doc --workspace
	$(PYTHON) tools/scenario.py help >/dev/null
	$(PYTHON) tools/check-rename.py
	$(PYTHON) tools/check-docs-commands.py
	$(PYTHON) tools/traceability.py --check
	$(PYTHON) tools/check-platform-boundary.py
	tools/fp-audit.sh
	$(PYTHON) tools/unsafe_check.py
	@if command -v cargo-deny >/dev/null 2>&1; then \
	  if ! cargo deny check; then \
	    mkdir -p target/cargo-home; \
	    rm -rf target/cargo-home/advisory-dbs; \
	    cp -R "$${HOME}/.cargo/advisory-dbs" target/cargo-home/ 2>/dev/null || true; \
	    CARGO_HOME="$(CURDIR)/target/cargo-home" cargo deny --offline check; \
	  fi; \
	else echo 'SKIP cargo deny: cargo-deny not installed'; fi
	@if command -v cargo-geiger >/dev/null 2>&1; then cargo geiger --manifest-path "$(CURDIR)/crates/guest-stub/Cargo.toml"; else echo 'SKIP cargo geiger: cargo-geiger not installed'; fi
	@if command -v reuse >/dev/null 2>&1; then reuse lint; else echo 'SKIP REUSE lint: reuse not installed'; fi

clean:
	$(CARGO) clean
