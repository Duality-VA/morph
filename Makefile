# This is a Makefile, not a shell script, but pi-lens classifies the filename
# `Makefile` as shell (`kind: "shell"`) and runs shellcheck over the whole file.
# The three codes below are all make-syntax misreads it produces that way:
#   SC2046  $(VAR) is a make expansion, not command substitution to quote
#   SC2035  flags `NIX ?= nix` because it is parsed as a glob
#   SC2016  make variables inside single quotes are expanded by make first
# Silencing them file-wide keeps the useful part: genuine shell mistakes inside
# recipe bodies are still reported.
# shellcheck disable=SC2046,SC2035,SC2016
# shellcheck shell=bash
SHELL := bash
.DEFAULT_GOAL := help

APP := morph
DIST := dist
TARGET_LINUX := x86_64-unknown-linux-gnu
TARGET_WINDOWS := x86_64-pc-windows-gnu
NIX ?= nix
CARGO ?= cargo

.PHONY: help dev check check-windows fmt fmt-check clippy test test-windows-vm vm-status vm-up vm-down vm-doctor build build-linux build-windows run nix-build nix-check package package-linux package-windows clean

help:
	@printf '%s\n' \
		'Morph development targets:' \
		'' \
		'  make dev              Enter the Nix development shell' \
		'  make check            Type-check the workspace' \
		'  make check-windows    Type-check the Windows target (cross)' \
		'  make fmt              Format Rust sources' \
		'  make fmt-check        Check formatting' \
		'  make clippy           Run Clippy with warnings as errors' \
		'  make test             Run workspace tests (nextest: all cores)' \
		'  make test-windows-vm  Run tests on Windows in a local QEMU VM' \
		'                        ARGS="-p engine-fs-local" for a fast loop' \
		'  make vm-status        Windows VM state and the last run' \
		'  make vm-up            Boot the Windows test VM (headless)' \
		'  make vm-down          Shut the Windows test VM down' \
		'  make vm-doctor        Check Windows VM host prerequisites' \
		'  make build-linux      Build the Linux binary' \
		'  make build-windows    Cross-build the Windows binary' \
		'  make run              Run the app' \
		'  make nix-build        Build the Linux package with Nix' \
		'  make nix-check        Evaluate the flake' \
		'  make package-linux    Create a Linux tarball' \
		'  make package-windows  Create a Windows zip' \
		'  make package          Create both packages' \
		'  make clean            Remove build and package output'

dev:
	$(NIX) develop

check:
	$(CARGO) check --workspace

check-windows:
	$(NIX) develop .#cross -c $(CARGO) check --workspace --target $(TARGET_WINDOWS)

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all -- --check

clippy:
	$(CARGO) clippy --workspace --all-targets -- -D warnings

# cargo-nextest runs every test as its own process and schedules all test
# binaries concurrently across every core. Plain `cargo test` runs one test
# binary at a time, which leaves cores idle while a long test finishes.
# Falls back to cargo test when nextest is not installed (in the Nix dev
# shell it is: flake.nix adds pkgs.cargo-nextest).
test:
	if $(CARGO) nextest --version >/dev/null 2>&1; then \
		$(CARGO) nextest run --workspace; \
	else \
		echo 'cargo-nextest not found; falling back to plain cargo test'; \
		$(CARGO) test --workspace; \
	fi

# The Windows suite needs a real Windows kernel, so it runs in a local QEMU VM
# (tests/vm/windows/README.md). Linux host only: it needs KVM.
# Pass cargo arguments through ARGS, e.g. `make test-windows-vm ARGS="-p engine-fs-local"`.
# Everything else is in tests/vm/windows/vm.sh — run it with `help` for subcommands.
test-windows-vm:
	bash tests/vm/windows/vm.sh test $(ARGS)

vm-status:
	bash tests/vm/windows/vm.sh status

vm-up:
	bash tests/vm/windows/vm.sh up

vm-down:
	bash tests/vm/windows/vm.sh down

vm-doctor:
	bash tests/vm/windows/vm.sh doctor

build: build-linux

build-linux:
	$(CARGO) build --release

build-windows:
	$(NIX) develop .#cross -c $(CARGO) build --release --target $(TARGET_WINDOWS)

run:
	$(CARGO) run -p $(APP)

nix-build:
	$(NIX) build .#default

nix-check:
	$(NIX) flake check

package: package-linux package-windows

package-linux: nix-build
	mkdir -p $(DIST)/linux
	tar -C result/bin -czf $(DIST)/linux/$(APP)-linux-x86_64.tar.gz $(APP)

package-windows: build-windows
	mkdir -p $(DIST)/windows
	$(NIX) develop .#cross -c bash -c 'cd target/$(TARGET_WINDOWS)/release && zip -j "$(CURDIR)/$(DIST)/windows/$(APP)-windows-x86_64.zip" $(APP).exe'

clean:
	$(CARGO) clean
	rm -rf $(DIST) result
