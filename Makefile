SHELL := bash
.DEFAULT_GOAL := help

APP := morph
DIST := dist
TARGET_LINUX := x86_64-unknown-linux-gnu
TARGET_WINDOWS := x86_64-pc-windows-gnu
NIX ?= nix
CARGO ?= cargo

.PHONY: help dev check check-windows fmt fmt-check clippy test build build-linux build-windows run nix-build nix-check package package-linux package-windows clean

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
		'  make test             Run workspace tests' \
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

test:
	$(CARGO) test --workspace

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
