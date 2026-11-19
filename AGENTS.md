# AGENTS.md

## References

- [docs/references/](docs/references/) — project references and supporting documentation.
- [Collaboration guide](docs/references/collaboration-guide.md) — read before substantive
  explanations or reviews: domain background, explanation rules, filesystem glossary.
- [Windows test environment](docs/references/windows-test-environment.md) — read
  **before running Windows tests** or touching `tests/vm/`: a provisioned Windows VM
  already exists on this host, with the toolchain, accounts, golden image and
  known-failing tests recorded. Do not rebuild it.

## Windows tests

**Only relevant on a Linux host.** This harness exists for one reason: Linux cannot
run Windows binaries natively. If the current environment *is* Windows — the
maintainer develops on Windows, see `.kiro/steering/tech.md` — then all of this is
unnecessary: run `cargo test --workspace` in the repository and you are testing on
the real thing. No VM, no QEMU, no `vm.sh`, no provisioning.

Check with `uname -s`: `Linux` means use the harness below; `MINGW*`, `MSYS*`,
`CYGWIN*` or PowerShell's `$env:OS = Windows_NT` means just run cargo. `Darwin`
(macOS) supports neither — it has no KVM, so Windows verification there needs a
real Windows machine or CI.

On Linux, everything needed is already installed: KVM, QEMU, a golden Windows
image and `tests/vm/windows/vm.sh`. Use it — do not re-provision, do not install
another hypervisor, and do not attempt to cross-run the suite instead.

```bash
./tests/vm/windows/vm.sh status     # is the VM up, what ran last
./tests/vm/windows/vm.sh test       # full suite; exits non-zero on failure
./tests/vm/windows/vm.sh test -p engine-fs-local   # fast loop while iterating
```

`make test-windows-vm` (with `ARGS="…"`), `make vm-status` and `make vm-down`
forward to the same script. The environment is Linux-host-only and is deliberately
outside `make test`; see the reference above for the invariants that keep it working
(never boot the golden image directly, never use a shared folder, run as the
standard user, stop the VM to free 8 GiB of RAM).
