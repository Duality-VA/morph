# Windows Test Environment

**Status:** Living document
**Last updated:** 2026-11-26

How Windows tests run from the Linux development host. There are two Windows
machines, in this order of preference:

1. **The developer's Windows machine, through `hc`** (herdr-core). The default.
   Tests run in a terminal the developer can watch live from herdr.
2. **A provisioned QEMU VM on the Linux host.** The fallback, for when the
   Windows machine is unreachable or a clean machine matters. **Do not
   re-provision it.** Building it costs an hour of downloads and installation.

Read this before running Windows tests or touching `tests/windows/` or `tests/vm/`.

## Does this apply to me?

| Host you are running on | What to do |
| --- | --- |
| **Windows** | Nothing in this document applies. The host *is* Windows: `cargo nextest run --workspace` then `cargo test --doc --workspace` in the repository is the entire procedure, which is what `make test` does. This is the maintainer's normal setup. |
| **Linux** | Use `tests/windows/windows-test.mjs` (the `hc` path); fall back to `tests/vm/windows/vm.sh`. Linux cannot execute Windows binaries natively. |
| **macOS** | Neither is set up: no `hc` machine and no KVM. Windows verification needs a real Windows machine or CI. |

Check with `uname -s` (`Linux`, `Darwin`, `MINGW64_NT-*`, `MSYS_NT-*`,
`CYGWIN_NT-*`) or, in PowerShell, `$env:OS -eq 'Windows_NT'`.

## Windows tests: the dev machine through `hc`

### What is there

| Property | Value |
| --- | --- |
| `hc` machine | `windows` (`hc machine ls`), reached over SSH as `cryonb@100.121.123.2` |
| Session | the live terminal in the herdr space `morph` on that machine (pwsh), found by name, never by address |
| Operating system | Windows 11, build 26200 |
| Toolchain | rustc and cargo 1.100.0, `stable-x86_64-pc-windows-msvc`; Git for Windows; `cargo-nextest` for the test runs, with plain `cargo test` as the fallback |
| Account | `cryonb`, a member of Administrators; `hc` processes run at **medium integrity** (not elevated), so symlink behaviour matches a standard user |
| Scope | `D:\Projects`. The repository is `D:\Projects\morph`, a clone of `origin` |
| Tool state | `D:\Projects\.morph-test\` (runner and job files), `D:\Projects\logs\<id>.log` |
| Local log copies | `target/windows-test/<id>.log` |

`MORPH_WINDOWS_MACHINE` and `MORPH_WINDOWS_SESSION` override the machine and
session names; `--session ADDR` picks a terminal explicitly.

### How to run tests

```bash
node tests/windows/windows-test.mjs status                  # machine, session, both commits, last job
node tests/windows/windows-test.mjs test -p engine-fs-local  # fast loop
node tests/windows/windows-test.mjs test                    # full workspace, before handing off
node tests/windows/windows-test.mjs run -- cargo clippy --workspace --all-targets -- -D warnings
node tests/windows/windows-test.mjs show [ID] [--raw]        # summary or full log of a job
node tests/windows/windows-test.mjs logs                    # recent jobs
node tests/windows/windows-test.mjs screen                  # what the session shows now
```

`make` equivalents: `test-windows` (with `ARGS="…"`), `test-windows-trash`,
`windows-status`.

`test` does four things:

1. **Sync.** On Windows: `git fetch origin`, then check out the local branch and
   fast-forward it to the local `HEAD`. A commit that is not on `origin` is
   refused with the `git push` to run; uncommitted local changes are not tested.
2. **Job.** Writes `D:\Projects\.morph-test\jobs\<id>.cmd` (working directory,
   `cargo` and `cargo-nextest` on `PATH`, `CARGO_TERM_COLOR=never`, the Recycle Bin
   gate, then `cargo nextest run`; a `nextest --version` probe at the top of the file
   sends it to plain `cargo test` on a machine where nextest is missing) and the
   runner `run.ps1` from `tests/windows/`.
3. **Session.** Types `& 'D:\Projects\.morph-test\run.ps1' -Id <id>` into the
   `morph` session. The output appears in that pane and in
   `D:\Projects\logs\<id>.log`, which ends with `=== END <id> exit <code>`,
   also when someone presses Ctrl+C (`exit interrupted`).
4. **Report.** Waits for that line, copies the log to `target/windows-test/`, and
   prints a per-binary summary with failing test names. The first summary line names
   the runner that actually ran, because the batch file falls back on its own.

Exit codes: 0 passed, 1 failed, 2 tool or usage error, 3 still running after
`--minutes` (default 60). `--no-wait` starts a job and returns; `wait [ID]`
collects it. The runner's own code is in the log, and the report prints what it
means: 100 is failing tests, 101 is a failed build, 4 is a run that matched no test
(the harness passes `--no-tests=pass`, so a mistyped filter does not become one).
A nextest log is summarised from its per-test lines, so the time shown beside each
binary is its slowest test, not a total; a cargo test log keeps its per-target
times. `show` and `wait` read logs already on disk, including ones written before
the harness moved to nextest, and parse either shape.

### Rules

1. **Stay inside `D:\Projects`.** `--cwd` is resolved against it and must stay in
   it; commands naming an absolute path, UNC path, `..` escape or profile
   variable (`%USERPROFILE%`, `%TEMP%`, …) outside it are refused. That is a
   guardrail, not a sandbox: do not reach around it with raw `hc exec`, `hc send`
   or `hc file` calls elsewhere on the machine.
2. **One job at a time.** The session is shared with a person. The tool refuses
   to start while the session's shell has a child process running, and `hc send`
   waits for any half-typed line.
3. **Push before testing.** Code reaches Windows through `origin`, never by
   copying files.
4. **Leave a dirty clone alone.** If `D:\Projects\morph` has uncommitted changes,
   `sync` stops; tell the developer instead of discarding them.

### The Recycle Bin group

`crates/engine-platform-windows/tests/recycle_bin.rs` rewrites the user's
per-volume Recycle Bin settings (restored in a drop guard) and recycles real
items. With Explorer's "display delete confirmation dialog" setting on, the
shell call blocks on a dialog until a person answers it at the desktop. The file
is gated by `MORPH_WINDOWS_TRASH_TESTS=1`:

- `test` clears the variable; the summary lists `recycle_bin` as `skip`.
- `test --trash` (`make test-windows-trash`) sets it and, without other test
  arguments, runs only the Recycle Bin binary: `-p engine-platform-windows -E
  binary(=recycle_bin)` under nextest, or `-p engine-platform-windows --test
  recycle_bin` if the machine has no nextest and the job falls back.

nextest runs every test in its own process, so the `Mutex` in that file — which
serialised the eight tests when one process ran them on threads — serialises
nothing. The `recycle-bin` test group in `.config/nextest.toml` replaces it: it is
filtered to that binary and given `max-threads = 1`. A new suite that changes a
machine-wide setting during a test needs the same treatment.

Run the group only when a change touches Windows trash behaviour:
`engine-platform-windows/src/trash.rs`, `trash_error.rs`, `recycle_policy.rs`,
the Trash path in `engine-fs-local/src/ops/`, or `recycle_bin.rs` itself. Tell
the developer first: someone may need to be at the machine.

## Fallback: the QEMU VM

A Windows VM on the Linux development host, already built and provisioned. Use
it when the `windows` machine is unreachable, or to reproduce a result on a
clean machine. It is headless: there is no live view, only the log afterwards.
Unlike the dev machine it sets `MORPH_WINDOWS_TRASH_TESTS=1` on every run,
because nobody is asked and no dialog can appear.

### Why it exists

`make test` runs on Linux. `cargo check --target x86_64-pc-windows-gnu` only
*type-checks* the Windows target — it never executes a test. The interesting
Windows behaviour is runtime behaviour:

- NTFS semantics, reparse points, attribute bits, `MAX_PATH` (the 260-character
  path ceiling), `OsString` encoding with unpaired surrogates.
- The Windows toolchain is `x86_64-pc-windows-msvc` by default; a cross build
  from Linux produces `-gnu`. Different linker, different ABI.

`Cargo.toml` builds `mlua` with `vendored` Lua, which compiles C. On Windows that
needs the MSVC toolchain present *inside* the guest, which is why the whole
toolchain lives in the VM instead of being cross-built on the host.

### Where things live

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

### The guest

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

### How to run VM tests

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
`cmd.exe`, and prints a per-target summary. It stays on plain `cargo test`: it
parses that output, and it is the fallback path rather than the daily loop. Exit
code is non-zero when anything failed. Full logs:
`~/VMs/morph-windows/logs/test-*.log`.

### Invariants — things that break the environment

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

### Reading a failure

The suite must pass on both platforms before a change is handed off. A failure
on either Windows machine is a failure in the tree at HEAD — diagnose it as you
would a Linux failure. Both environments are known healthy: never re-provision,
reset, or "fix the VM" (or the dev machine) to make a test pass.

### Not set up yet

- No machine-readable report (JUnit/XML); logs are plain text.
- Run provenance (guest Windows build, `rustc` version, commit) is not recorded
  in the log.
- No CI wiring. Bitbucket Cloud's hosted runners are Linux-only; making this
  automatic needs a self-hosted Windows runner on this host.
- The golden image is not versioned or labelled.
- `tests/vm/` is new: if it is not committed yet in your session, that is why
  `git status` shows it as untracked.
