# AGENTS.md

## References

- [docs/references/](docs/references/) — project references and supporting documentation.
- [Collaboration guide](docs/references/collaboration-guide.md) — read before substantive
  explanations or reviews: domain background, explanation rules, filesystem glossary.
- [Testing](docs/references/testing.md) — read before running or changing how tests
  run: nextest as the default runner and `cargo test` as the fallback, the doctest
  step, the argument mapping, and the test groups that keep machine-wide suites serial.
- [Windows test environment](docs/references/windows-test-environment.md) — read
  **before running Windows tests** or touching `tests/windows/` or `tests/vm/`: how
  Windows tests reach the developer's Windows machine through `hc`, the Recycle Bin
  test group, and the QEMU VM fallback with its invariants. Do not rebuild the VM.
- [Property-test evidence](docs/references/property-test-evidence.md) — the property
  test from MOR-17 to MOR-25 that caught a defect the unit tests missed, with the
  shrunk input and fixing commit, plus the candidates that remain unconfirmed.

## Plugin development

- [Plugin development skill](.kiro/skills/morph-plugin-development/SKILL.md) — read
  before writing or changing a Lua view plugin: the package layout, the full API by
  phase, every `ui.*` element and token, templates, scrapers, worked examples (a
  git-aware Project view and a Bills ledger) and an offline checker
  (`scripts/check.lua`). It needs no in-app assistant or API key.
- When a layout needs something the API lacks, add a reusable, domain-neutral
  capability (a `view-model` type, the `plugin-host` converter, the `view-host`
  renderer, and `docs/specs/plugin.md` / `view.md`), then update the skill in the
  same change. Never hardcode a view in Rust.
- The only bundled plugin is `plugins/default-explorer`. User plugins live in
  `~/.config/morph/plugins` (Linux) or `%APPDATA%\morph\plugins` (Windows).

## Local tests

Run `make test`. It runs `cargo nextest run --workspace` and then
`cargo test --doc --workspace`, and falls back to plain `cargo test --workspace`
when nextest is not installed. Do not substitute `cargo test --workspace` for a
full check by hand: it runs one test binary at a time and takes about three and a
half times as long (172 s against 50 s on a 16-thread machine).

`make test ARGS="-p engine-fs-local"` is the fast loop for one crate. Read
[Testing](docs/references/testing.md) before using other `cargo test` flags: some
spell differently, and the doctest step always covers the whole workspace.

CI and the QEMU VM harness still run plain `cargo test`; leave them alone in a
change that only touches the local loop.

## Windows tests

**Only relevant on a Linux host.** Linux cannot run Windows binaries natively, so
the tests run on a Windows machine. If the current environment *is* Windows (the
maintainer develops on Windows, see `.kiro/steering/tech.md`), none of this applies:
run `cargo test --workspace` in the repository and you are testing on the real thing.

Check with `uname -s`: `Linux` means use the tooling below; `MINGW*`, `MSYS*`,
`CYGWIN*` or PowerShell's `$env:OS = Windows_NT` means just run cargo. `Darwin`
(macOS) has neither `hc` set up nor KVM; Windows verification there needs a real
Windows machine or CI.

### Default: the Windows dev machine, through `hc`

The developer's Windows machine is the `hc` machine `windows`. Tests run inside its
live terminal in the herdr space `morph`, so the developer can watch them while they
run; the tool waits for the end, copies the log back and prints a summary.

```bash
node tests/windows/windows-test.mjs status                 # machine, session, both commits
node tests/windows/windows-test.mjs test -p engine-fs-local # fast loop while iterating
node tests/windows/windows-test.mjs test                   # full workspace before handing off
node tests/windows/windows-test.mjs run -- cargo clippy --workspace --all-targets -- -D warnings
node tests/windows/windows-test.mjs show                   # summary of the last job
```

`make test-windows` (with `ARGS="…"`) and `make windows-status` forward to it.

- **Scope is `D:\Projects`.** Jobs run in `D:\Projects\morph` by default; `--cwd` must
  stay inside `D:\Projects`, and the tool refuses commands that name paths outside it.
  Do not use `hc exec`, `hc send` or `hc file` on that machine outside `D:\Projects`.
- **Code arrives through git.** `test` fetches from `origin` on Windows and checks out
  the local branch at the local `HEAD`. Commit and push first; uncommitted local
  changes are not tested. A Windows clone with uncommitted changes is left alone.
- **One job at a time.** The tool refuses to start while the session is running
  something. Exit codes: 0 passed, 1 failed, 2 tool error, 3 still running
  (collect it later with `wait ID`).

### The Recycle Bin group: only when needed

`crates/engine-platform-windows/tests/recycle_bin.rs` rewrites the user's Recycle
Bin settings and can open a confirmation dialog on the Windows desktop that a person
must answer, possibly while the developer is away from the machine. It is gated by
`MORPH_WINDOWS_TRASH_TESTS=1`, which `test` does **not** set: the summary shows the
target as `skip`.

Run it with `node tests/windows/windows-test.mjs test --trash` (or
`make test-windows-trash`) **only** when a change touches Windows trash behaviour:
`engine-platform-windows/src/trash*.rs`, `recycle_policy.rs`, the Trash path of
`engine-fs-local/src/ops/`, or `recycle_bin.rs` itself. Tell the developer before
starting it, since someone may need to be at the machine.

### Fallback: the local QEMU VM

When the `windows` machine is unreachable, or a result must come from a clean
machine, use the provisioned VM. Do not re-provision it, install another hypervisor, or cross-run
the suite instead.

```bash
./tests/vm/windows/vm.sh status     # is the VM up, what ran last
./tests/vm/windows/vm.sh test       # full suite; exits non-zero on failure
```

`make test-windows-vm` (with `ARGS="…"`), `make vm-status` and `make vm-down`
forward to the same script. The VM sets `MORPH_WINDOWS_TRASH_TESTS=1` on every run:
it has no one to ask and no dialog to answer. See the reference above for the
invariants that keep it working (never boot the golden image directly, never use a
shared folder, run as the standard user, stop the VM to free 8 GiB of RAM).
