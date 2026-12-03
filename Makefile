# This is a Makefile, not a shell script, but pi-lens classifies the filename
# `Makefile` as shell (`kind: "shell"`) and runs shellcheck over the whole file.
# The three codes below are all make-syntax misreads it produces that way:
#   SC2046  $(VAR) is a make expansion, not command substitution to quote
#   SC2016  make variables inside single quotes are expanded by make first
#   SC1036  `$$(mktemp -d)` is make escaping, not a shell PID plus parens
#   SC1088  the same `$$(` misread stops shellcheck's parser
#   SC2034  `$${fresh}` looks like an unused variable after the same misread
# Silencing them file-wide keeps the useful part: genuine shell mistakes inside
# recipe bodies are still reported.
# shellcheck disable=SC2046,SC2016,SC1036,SC1088,SC2034
# shellcheck shell=bash
SHELL := bash
.DEFAULT_GOAL := help

APP := morph
CARGO ?= cargo

# Long local jobs yield to the desktop: they are CPU-niced and put in the
# lowest best-effort I/O class, so a rebuild does not stall the UI. The probes
# are harmless when a tool is absent (macOS, for example). Set LOCAL_JOB= to
# disable, or IONICE='ionice -c3' for idle-only I/O.
IONICE ?= $(shell command -v ionice >/dev/null 2>&1 && printf 'ionice -c2 -n7')
NICE ?= $(shell command -v nice >/dev/null 2>&1 && printf 'nice -n 10')
LOCAL_JOB ?= $(IONICE) $(NICE)

.PHONY: help check fmt fmt-check clippy test test-windows test-windows-trash windows-status test-windows-vm vm-status vm-up vm-down vm-doctor build run run-fresh demo-fixtures package clean

help:
	@printf '%s\n' \
		'Morph development targets:' \
		'' \
		'  make check            Type-check the workspace' \
		'  make fmt              Format Rust sources' \
		'  make fmt-check        Check formatting' \
		'  make clippy           Run Clippy with warnings as errors' \
		'  make test             Run workspace tests + doctests (nextest: all cores)' \
		'                        ARGS="-p engine-fs-local" for a fast loop' \
		'                        Long jobs yield to the desktop (LOCAL_JOB= disables)' \
		'  make test-windows     Run tests on the Windows dev machine (hc session)' \
		'                        ARGS="-p engine-fs-local" for a fast loop' \
		'  make test-windows-trash  Recycle Bin tests only; may need you at the machine' \
		'  make windows-status   Windows machine, session, commits and last job' \
		'  make test-windows-vm  Fallback: run tests in the local QEMU VM' \
		'  make vm-status        Windows VM state and the last run' \
		'  make vm-up            Boot the Windows test VM (headless)' \
		'  make vm-down          Shut the Windows test VM down' \
		'  make vm-doctor        Check Windows VM host prerequisites' \
		'  make build            Build the release binary for this machine' \
		'  make run              Run the app' \
		'  make run-fresh        Run the app with a fresh config and data dir' \
		'  make package          Release binary + plugins zip for this OS, into dist/' \
		'  make demo-fixtures    Materialise tests/fixtures/demo/projects (no git)' \
		'  make clean            Remove build and package output'

check:
	$(LOCAL_JOB) $(CARGO) check --workspace

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all -- --check

clippy:
	$(LOCAL_JOB) $(CARGO) clippy --workspace --all-targets -- -D warnings

# cargo-nextest runs every test as its own process and schedules all of them
# concurrently across every core. Plain `cargo test` runs one test binary at a
# time and the tests inside it on threads, so one slow test leaves the other
# cores idle. On a 16-thread machine the workspace goes from ~172s to ~50s,
# and that floor is one 48s test, not the runner (docs/references/testing.md).
#
# nextest does not run doctests, and never will (nextest-rs/nextest#16). So
# `cargo test --doc` runs beside it, or the three examples in engine-fs-local stop
# being tested. That step is not free: rustdoc rebuilds a doctest binary per crate
# every time, 10.5s warm, which is why the honest total is ~60s, not ~50s.
#
# Falls back to plain cargo test when nextest is not installed, which is the
# case in CI and in a fresh clone (`cargo install cargo-nextest` adds it).
#
# Neither runner needs `--workspace` here: the root manifest is virtual, so both
# select every member by default and ARGS can simply be appended. Do not add
# `--workspace` to the recipe: `--workspace -p crate` selects everything, which
# silently turns the one-crate loop into a full run.
test:
	if $(CARGO) nextest --version >/dev/null 2>&1; then \
		$(LOCAL_JOB) $(CARGO) nextest run $(ARGS) && $(LOCAL_JOB) $(CARGO) test --doc --workspace; \
	else \
		echo 'cargo-nextest not found; falling back to plain cargo test'; \
		$(LOCAL_JOB) $(CARGO) test $(ARGS); \
	fi

# Windows tests need a real Windows kernel. The default is the developer's
# Windows machine, reached through hc: the run happens in the visible "morph"
# session, so it can be watched live (docs/references/windows-test-environment.md).
# Pass cargo arguments through ARGS, e.g. `make test-windows ARGS="-p engine-fs-local"`.
# Everything else is in tests/windows/windows-test.mjs — run it with `help`.
test-windows:
	node tests/windows/windows-test.mjs test $(ARGS)

test-windows-trash:
	node tests/windows/windows-test.mjs test --trash $(ARGS)

windows-status:
	node tests/windows/windows-test.mjs status

# Fallback when the Windows machine is unavailable: a local QEMU VM
# (tests/vm/windows/README.md). Linux host only: it needs KVM.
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

build:
	$(LOCAL_JOB) $(CARGO) build --release

demo-fixtures:
	node tests/fixtures/demo/materialise.mjs

run:
	$(CARGO) run -p $(APP)

# Each run gets a brand-new config and data directory, so no settings, keys,
# plugins or chats from ~/.config/morph (or the data dir) are reused.
run-fresh:
	fresh=$$(mktemp -d); \
	printf 'Using fresh config and data in %s\n' "$${fresh}"; \
	$(CARGO) run -p $(APP) -- --config-dir "$${fresh}" --data-dir "$${fresh}/data"

# The release files for THIS operating system, into dist/ (not committed):
# the binary and morph-plugins.zip. Run the same command on the Windows machine
# for the Windows binary (scripts/package.mjs).
package:
	node scripts/package.mjs

clean:
	$(CARGO) clean
	rm -rf dist
