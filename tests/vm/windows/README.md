# Windows test VM

Runs the Rust test suite on a real Windows kernel from a Linux host, headless,
in a disposable QEMU virtual machine.

**This is the fallback.** From a Linux host, Windows tests run first on the
developer's Windows machine through `hc`, in a session that can be watched live:
`node tests/windows/windows-test.mjs test` (see
`docs/references/windows-test-environment.md`). Use this VM when that machine is
unreachable or a clean machine matters.

**Linux host only.** It needs KVM (`/dev/kvm`) and QEMU; there is no macOS or
Windows-host path. This is not part of `make test`, because `make test` must
stay runnable everywhere.

**If you are on Windows, none of this is needed** — the host already *is* Windows,
so `cargo nextest run --workspace` tests the real thing. The VM exists only to give
a Linux host the Windows behaviour it cannot otherwise execute.

## Why a VM at all

`cargo check --target x86_64-pc-windows-gnu` (the CI step, `Makefile:check-windows`)
type-checks Windows code but never *runs* it. Cross-compiled test binaries are
not a substitute:

- Rust build scripts and proc macros are compiled for the *host*, so a
  cross-build is not the same build a Windows machine performs.
- The interesting Windows behaviour is runtime behaviour: NTFS semantics,
  reparse points, attribute bits, `MAX_PATH`, `OsString` encoding.
- The default Windows toolchain is `x86_64-pc-windows-msvc`; the cross shell
  produces `-gnu`. Different ABI, different linker, different answer.

`Cargo.toml` builds `mlua` with `vendored` Lua, which needs a C compiler, so the
MSVC toolchain has to exist in the guest. That is why the toolchain lives in
the VM rather than being cross-built on the host.

## Layout

```text
tests/vm/windows/
├── unattend/autounattend.xml   Windows 11 Pro answer file (installs unattended)
├── seed/                       files packed onto the seed ISO
│   ├── provision.ps1           one-time in-guest provisioning (admin, manual)
│   ├── provision.cmd           wrapper: -ExecutionPolicy Bypass
│   └── authorized_keys         public key for the `dev` account (safe to commit)
├── vm.sh                       the entry point: status/test/up/down/logs/show/doctor
├── mkseed.sh                   build $VM/iso/seed.iso from seed/ + unattend/
├── boot-install.sh             one-time: boot the installer (needs a display)
├── boot-provision.sh           one-time: boot for provisioning (NIC + display)
├── boot-headless.sh            boot on a throwaway overlay, no display
├── stop-vm.sh                  ACPI powerdown and wait
├── run-tests.sh                compatibility wrapper for `vm.sh test`
└── vm-keys.sh                  type into the guest over the QEMU monitor
```

Guest images live **outside** the repo, at `~/VMs/morph-windows` by default
(`VM=...` overrides). The 60 GB image must not be committed; only these scripts
are.

```text
~/VMs/morph-windows/
├── base.qcow2      golden image: Windows + toolchain, never booted directly
├── run.qcow2       throwaway overlay; delete to return to the golden state
├── OVMF_VARS.fd    UEFI variable store (boot entries, Secure Boot state)
├── iso/            win11.iso, seed.iso
├── tpm/            swtpm state (same TPM identity across boots)
└── logs/           qemu-*.log, test-*.log
```

## Daily use

Everything goes through `vm.sh`; `make` forwards to it.

```bash
./tests/vm/windows/vm.sh status              # state, image ages, last run
./tests/vm/windows/vm.sh test                # full workspace (boots on demand)
./tests/vm/windows/vm.sh test -p engine-fs-local    # fast loop
./tests/vm/windows/vm.sh test --fresh        # pristine machine, full rebuild
./tests/vm/windows/vm.sh show                # formatted summary of the last run
./tests/vm/windows/vm.sh logs 5              # recent runs, newest first
./tests/vm/windows/vm.sh ssh                 # a shell in the guest
./tests/vm/windows/vm.sh doctor              # host prerequisites
```

Equivalent `make` targets: `test-windows-vm` (with `ARGS="..."`), `vm-status`,
`vm-up`, `vm-down`, `vm-doctor`.

`vm.sh test` boots the VM if needed, packs `HEAD` into a git bundle, scp's it in,
fetches it into the guest clone, runs `cargo test --no-fail-fast`, and prints a
per-target summary with the failing test names. It stays on plain `cargo test` on
purpose: it reads that per-target output, and it is the fallback path rather than
the daily loop, so `docs/references/testing.md` applies to `make test` and the `hc`
harness, not to this script. It exits non-zero when anything failed, so
`make test-windows-vm && git push` is a safe gate. Full logs land in
`$VM/logs/test-*.log`.

The overlay is **reused** between runs so `target/` stays warm; `--fresh` throws
it away for a machine in the golden state. The first run after `--fresh`
recompiles everything (expect 10–20 minutes); later runs are incremental. The VM
is left running after a test run — `vm.sh down` frees its 8 GB of RAM and keeps
the warm overlay for next time.

## One-time setup (already done on this machine)

1. `sudo pacman -S --needed qemu-desktop edk2-ovmf swtpm xorriso wimlib`
2. Download the Windows 11 x64 ISO to `$VM/iso/win11.iso`.
3. `bash tests/vm/windows/mkseed.sh`
4. `bash tests/vm/windows/boot-install.sh` — installs Windows unattended.
5. `bash tests/vm/windows/boot-provision.sh` — log on as `setup`, run
   `D:\provision.cmd` from the seed CD. Installs OpenSSH, Developer Mode, long
   paths, VS Build Tools and Git.
6. Over SSH as `dev`, install rustup:
   `rustup-init.exe -y --default-toolchain stable-x86_64-pc-windows-msvc`
7. Shut down cleanly (`make vm-down`), then the current `base.qcow2` is the
   golden image.

## Things that cost time to discover

- **The Windows ISO is pure UDF.** `xorriso -ls` shows only `README.TXT` and
  extracting `/sources/install.wim` fails. Use `7z`/`bsdtar`, which read UDF.
- **`-device tpm-tis,tpmdev=tpm0`** — QEMU 11 requires the backend to be named.
- **LabConfig bypasses belong in the `windowsPE` pass**, not `specialize`: the
  hardware check runs in WinPE, before specialize is ever read.
- **QEMU sendkey key names**: the spacebar is `spc`, not `space`
  (`invalid parameter: space`). Verifying key names beats assuming.
- **`nc -N`** — without it `nc` never exits after stdin ends, so a keystroke
  sequence silently stops mid-way.
- **The `dev` profile is `C:\Users\dev.MORPH-W11`**, not `C:\Users\dev`:
  Windows appends the computer name for unattend-created accounts.
- **A standard user cannot `shutdown /s` over SSH** — Windows strips the
  privilege from network logons. `stop-vm.sh` sends ACPI `system_powerdown`
  instead.
- **No shared folders.** virtiofs/9p/vboxsf do not support reparse points or
  Windows attribute bits, and parts of the suite exercise exactly those. Code
  is transferred as a git bundle and tested on the guest's own NTFS volume.
- **Run cargo through cmd.exe, not PowerShell.** PowerShell converts every
  stderr line of a native command into an error record (`cargo : …`,
  `At line:1 char:124`, `CategoryInfo …`), which pollutes the log and reorders
  it against stdout. cmd.exe is the guest's default SSH shell and passes both
  streams through cleanly.
- **`set VAR=value && …` in cmd swallows the trailing space** — use
  `set "VAR=value"` or cargo sees `--color never ` with a space and errors out.
- **Result lines can precede their target banner.** cargo writes `Running …` to
  stderr (unbuffered) and the harness summary to stdout (buffered), so
  `vm.sh`'s log parser attaches an orphaned result to the next target instead
  of assuming order.
- **Developer Mode is on** (needed for unprivileged symlinks), which on Windows
  11 24H2+ makes non-elevated symlinks *untrusted mount points*: traversing one
  returns `ERROR_UNTRUSTED_MOUNT_POINT` (os error 448). That is a property of
  the environment, not a code bug — but it is why symlink tests can fail here
  and pass elsewhere.
