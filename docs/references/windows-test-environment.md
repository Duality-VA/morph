# Windows Test Environment

**Status:** Living document
**Last updated:** 2026-11-19

A Windows virtual machine (VM) on the Linux development host, already built and
provisioned, used to run the Rust test suite on a real Windows kernel. Read this
before running Windows tests or touching anything under `tests/vm/`.

**Do not re-provision it.** Building it costs an hour of downloads and
installation. It exists; use it.

## Does this apply to me?

| Host you are running on | What to do |
| --- | --- |
| **Windows** | Nothing in this document applies. The host *is* Windows: `cargo test --workspace` in the repository is the entire procedure — no VM, no QEMU, no provisioning, no `vm.sh`. This is the maintainer's normal setup. |
| **Linux** | Use this harness. It exists only because Linux cannot execute Windows binaries natively. |
| **macOS** | Neither: it has no KVM, so this harness cannot run there. Windows verification needs a real Windows machine or CI. |

Check with `uname -s` (`Linux`, `Darwin`, `MINGW64_NT-*`, `MSYS_NT-*`,
`CYGWIN_NT-*`) or, in PowerShell, `$env:OS -eq 'Windows_NT'`.

## Why it exists

`make test` runs on Linux. `make check-windows` only *type-checks* the
`x86_64-pc-windows-gnu` target — it never executes a test. The interesting
Windows behaviour is runtime behaviour:

- NTFS semantics, reparse points, attribute bits, `MAX_PATH` (the 260-character
  path ceiling), `OsString` encoding with unpaired surrogates.
- The Windows toolchain is `x86_64-pc-windows-msvc` by default; the cross shell
  in the flake produces `-gnu`. Different linker, different ABI.

`Cargo.toml` builds `mlua` with `vendored` Lua, which compiles C. On Windows that
needs the MSVC toolchain present *inside* the guest, which is why the whole
toolchain lives in the VM instead of being cross-built on the host.

## Where things live

| Path | What |
| --- | --- |
| `tests/vm/windows/vm.sh` | the entry point: `status`, `test`, `up`, `down`, `logs`, `show`, `ssh`, `doctor`, `reset` |
| `tests/vm/windows/README.md` | operational detail and the list of gotchas already paid for |
| `tests/vm/windows/unattend/`, `seed/` | the unattended install answer file and the one-time provisioning script |
| `~/VMs/morph-windows/base.qcow2` | **golden image** — provisioned Windows. Never booted directly. |
| `~/VMs/morph-windows/run.qcow2` | throwaway overlay on top of the golden image; deleted by `--fresh` |
| `~/VMs/morph-windows/OVMF_VARS.fd` | UEFI variable store (boot entries) |
| `~/VMs/morph-windows/tpm/` | software TPM state (same TPM identity across boots) |
| `~/VMs/morph-windows/iso/` | `win11.iso` (installer) and `seed.iso` (answer file + provisioning) |
| `~/VMs/morph-windows/logs/` | `qemu-*.log` and `test-*.log` — full test output |
| `~/.ssh/morph-win-vm` | host private key for the guest `dev` account |

The 68 GB (32 GB of real data) image is deliberately outside the repository.

## The guest

| Property | Value |
| --- | --- |
| Operating system | Windows 11 Pro, build 26300, computer name `MORPH-W11` |
| Firmware / chipset | UEFI via `edk2-ovmf` (`OVMF_CODE.4m.fd`), QEMU `q35`, software TPM 2.0 (`swtpm`) |
| Resources | 4 vCPU, 8 GiB RAM, 64 GiB NTFS system volume |
| Storage / network | SATA + AHCI with inbox drivers; `e1000e` NIC on QEMU user-mode NAT (`hostfwd tcp::2222-:22`) |
| `setup` account | Administrators, password `morph-setup-1` — used only for provisioning |
| `dev` account | standard user, password `morph-dev-1` — **the account tests run as** |
| `dev` profile | `C:\Users\dev.MORPH-W11` (Windows appends the computer name for unattend-created accounts) |
| Repo in guest | `C:\Users\dev.MORPH-W11\work\morph`, refreshed from a git bundle on every run |

Installed and configured inside the guest:

| Component | Version / state |
| --- | --- |
| Rust (rustup) | rustup 1.29.3, `stable-x86_64-pc-windows-msvc`, rustc + cargo 1.100.0 |
| VS Build Tools 2022 | 17.14.45, `VCTools` workload — provides the MSVC linker |
| Git for Windows | 2.56.0 |
| OpenSSH Server | service `sshd`, automatic start, key auth for `dev` |
| Developer Mode | enabled (grants the symlink privilege to standard users) |
| Long paths | `LongPathsEnabled = 1` in `HKLM\SYSTEM\CurrentControlSet\Control\FileSystem` |
| Defender | build/work tree excluded from real-time scanning |

Passwords are plain text in `unattend/autounattend.xml` **on purpose**: this is a
disposable local VM with no network exposure beyond the host's loopback. Never
reuse them anywhere real.

## How to run tests

```bash
./tests/vm/windows/vm.sh status                  # is it up? what ran last?
./tests/vm/windows/vm.sh doctor                  # host prerequisites broken?
./tests/vm/windows/vm.sh test -p engine-fs-local # fast loop (~1 min warm)
./tests/vm/windows/vm.sh test                    # full workspace, before pushing
./tests/vm/windows/vm.sh test --fresh            # pristine machine (10–20 min rebuild)
./tests/vm/windows/vm.sh show                    # formatted summary of the last run
```

`make` equivalents: `test-windows-vm` (with `ARGS="…"`), `vm-status`, `vm-up`,
`vm-down`, `vm-doctor`.

`vm.sh test` boots the VM on demand, packs `HEAD` into a git bundle, copies it in,
fetches it into the guest clone, runs `cargo test --no-fail-fast` through
`cmd.exe`, and prints a per-target summary. Exit code is non-zero when anything
failed. Full logs: `~/VMs/morph-windows/logs/test-*.log`.

## Invariants — things that break the environment

1. **Never boot `base.qcow2` directly.** It is the golden image; booting it
   mutates it. Every run goes through `run.qcow2`. To get a clean machine,
   delete the overlay (`vm.sh reset` or `test --fresh`).
2. **Never put the repository on a shared folder** (virtiofs, `vboxsf`, SMB).
   Those filesystems do not support reparse points or Windows attribute bits,
   and the suite exercises exactly those. Code arrives as a git bundle.
3. **Tests run as the standard user `dev`, not as an administrator.** Running
   elevated makes symlink creation always succeed, which *masks* the failures
   this environment exists to find.
4. **`--fresh` is expensive** (10–20 minutes, full rebuild). Use it to reproduce
   a reviewer's clean-machine result, not for ordinary iteration.
5. **Stop the VM when not testing** — it holds 8 GiB of RAM:
   `vm.sh down`. The overlay keeps its warm `target/`, so the next run is still
   incremental.
6. **One run at a time.** Host port 2222 and the monitor socket are fixed.
7. The `dev` account cannot `shutdown /s` over SSH (Windows strips the privilege
   from network logons); use `vm.sh down`, which sends an ACPI power-button press.

## Reading a failure

The suite must pass on both platforms before a push. A failure in the guest
is a failure in the tree at HEAD — diagnose it as you would a Linux failure.
The environment is pre-provisioned and known healthy: never re-provision,
reset, or "fix the VM" to make a test pass.

## Not set up yet

- No machine-readable report (JUnit/XML); logs are plain text.
- Run provenance (guest Windows build, `rustc` version, commit) is not recorded
  in the log.
- No CI wiring. Bitbucket Cloud's hosted runners are Linux-only; making this
  automatic needs a self-hosted Windows runner on this host.
- The golden image is not versioned or labelled.
- `tests/vm/` is new: if it is not committed yet in your session, that is why
  `git status` shows it as untracked.
