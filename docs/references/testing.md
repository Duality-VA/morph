# Testing Reference

**Status:** Living document
**Last updated:** 2026-11-30

How the test suite runs on a developer machine, which runner each environment uses,
and what to know before typing a `cargo test` flag from memory. Read this before
changing how tests run, before adding a test that must not run alongside another,
and before "fixing" a harness that still uses plain `cargo test`.

Two abbreviations: **CI** (Continuous Integration — the automated pipeline in
`.github/workflows/ci.yml` and `bitbucket-pipelines.yml`), and **nextest**
(`cargo-nextest`, a runner that replaces the part of `cargo test` that executes
test binaries). nextest is not a different test framework: the same `#[test]`
functions run, and a test that passes under one passes under the other.

## The rule

Run `make test`. Locally it uses nextest when installed and plain `cargo test` when
it is not, and it runs the doctests either way.

```bash
make test                                  # workspace + doctests
make test ARGS="-p engine-fs-local"        # one crate: the fast loop
make test-windows ARGS="-p engine-fs-local" # the same crate on the Windows machine
```

`ARGS` is appended to the runner's arguments, so `-p`, `-E`, `--release`,
`--run-ignored all` and `--no-capture` work there. Neither runner is given
`--workspace` by the recipe: the root manifest is virtual, so both select every
member by default, and appending `-p <crate>` narrows it. Passing `--workspace
together with `-p` undoes that — cargo reports a conflict, nextest quietly selects
everything. The doctest step always covers the whole workspace, even when `ARGS`
narrows the test run: doctests are cheap once built, and a package-scoped doctest
step would quietly skip the three examples that exist.

## Where each runner is used

| Surface | Runner | Why |
| --- | --- | --- |
| `make test`, and anything an agent runs by hand | `cargo nextest run --workspace` + `cargo test --doc --workspace` | Fast; the local loop is where the time is spent |
| `node tests/windows/windows-test.mjs test` (`make test-windows`, `make test-windows-trash`) | `cargo nextest run` on the Windows machine, plain `cargo test` if the machine lacks nextest | Same suite, same speed argument; the batch file decides, and the report says which ran |
| `tests/vm/windows/vm.sh test` (`make test-windows-vm`) | plain `cargo test` | It parses cargo's per-target output, and it is the fallback path rather than the daily loop |
| CI (GitHub Actions, Bitbucket Pipelines) | plain `cargo test --workspace --locked` | Nothing to install; the pipeline is not the bottleneck |

A change to the local loop does not change CI or the VM harness. Leave both alone
unless the story says otherwise.

## What changes between the runners

Same tests, different flags. The full list is `cargo nextest run --help`; these are
the ones this repository actually uses.

| `cargo test` | `cargo nextest run` |
| --- | --- |
| `cargo test -p engine-fs-local` | `cargo nextest run -p engine-fs-local` |
| `cargo test some_name` | `cargo nextest run some_name` (substring, like cargo's) |
| `cargo test -- --nocapture` | `cargo nextest run --no-capture` (this also runs tests serially) |
| `cargo test -- --ignored` | `cargo nextest run --run-ignored all` |
| `cargo test -- --test-threads=1` | `cargo nextest run -j 1` |
| `cargo test --test recycle_bin` | `cargo nextest run -E 'binary(=recycle_bin)'` |
| `cargo test --doc` | *no equivalent* — run it separately |
| `cargo test` (keeps going after a failing test binary) | `cargo nextest run --no-fail-fast` — nextest **stops at the first failure** by default |

`cargo nextest list` prints every test it would run, with the binary each belongs
to; it answers "does that test exist and what is it called" without running
anything.

## Why: measurements

Measured on the maintainer's Linux machine (AMD Ryzen 7 7800X3D, 16 threads, 30 GB,
warm `target/`, 2026-11-30). Three runs of each, identical tree.

| Run | `cargo test --workspace` | `cargo nextest run --workspace` |
| --- | --- | --- |
| 1 | 172.0 s | 49.6 s |
| 2 | 173.7 s | 49.4 s |
| 3 | 172.1 s | 49.4 s |
| Tests | 1703 (1700 + 3 doctests) | 1700, 6 skipped, 121 binaries |

**3.5x faster**, and the reason is scheduling, not a faster test binary:

- `cargo test` runs one test binary at a time. The binaries' own times add up to
  169.9 s against 172 s of wall clock: effectively one core busy.
- nextest runs one process per test, across all cores. The tests' own times add up
  to 272.7 s against 49.6 s of wall clock: 5.5x parallelism. The extra ~103 s over
  cargo's 169.9 s is what a process per test costs (~60 ms each), and it is spread
  over 16 cores, so ~6 s of wall clock.

**The floor is one test, not the runner.** `engine-fs-local::watch_properties
a_stalled_consumer_receives_one_rescan_and_no_duplicates` takes 48.5 s on its own —
98% of the nextest wall time. Nothing about the runner gets `make test` below ~50 s
until that test is shortened or split. That is the next win, not the runner.

For one crate the gap narrows for the same reason:

| Run | `cargo test -p engine-fs-local` | `cargo nextest run -p engine-fs-local` |
| --- | --- | --- |
| 1 | 79.0 s | 48.9 s |
| 2 | 78.6 s | 48.7 s |

One test by name is the other way round, because nextest pays a process and a run
set-up for it: `cargo test -p engine-core normalise` takes 87 ms and
`cargo nextest run -p engine-core normalise` takes 235 ms. Both are noise next to
the numbers above, and neither is worth optimising.

## The gap: doctests

nextest does not run doctests, and there is no plan to (nextest-rs/nextest#16 is
open; the Rust doctest harness is not exposed to third-party runners). Without the
extra step, `make test` would silently stop covering these three examples:

- `crates/engine-fs-local/src/testing/contract.rs:225`
- `crates/engine-fs-local/src/testing/fake.rs:57`
- `crates/engine-fs-local/src/testing/fixture.rs:97`

So `make test` runs `cargo test --doc --workspace` after the nextest run, and only
if that run passed. That step costs **10.5 s warm** (10.495 s and 10.471 s
measured): rustdoc compiles a doctest binary for every crate, including the seven
with no doctests, and does not cache it the way cargo caches test binaries. It is
not free, and it is why the honest total is ~60 s rather than ~50 s.

`make test` is therefore ~60 s against `cargo test --workspace`'s ~172 s: still
2.9x, slightly less than the runner-only number, and the doctests stay covered.

## Test groups: suites that must not overlap

nextest gives every test its own process. That is where the speed comes from, and
it is also the one way a suite can regress without a test changing:

> A `static Mutex` that serialises two tests works because they share a process.
> Under nextest each test takes its own copy of that mutex in its own process, so
> it guards nothing.

`crates/engine-platform-windows/tests/recycle_bin.rs` is the case in this
repository: eight tests that rewrite the user's machine-wide Recycle Bin registry
settings, formerly serialised by `static RECYCLE_BIN: Mutex<()>`. The replacement
is a nextest test group in `.config/nextest.toml`:

```toml
[test-groups.recycle-bin]
max-threads = 1

[[profile.default.overrides]]
filter = 'binary(recycle_bin)'
test-group = 'recycle-bin'
```

The filter selects the whole test binary; `max-threads = 1` runs its tests one at a
time, across processes, which is what the mutex could no longer do. A new suite
that changes a machine-wide setting gets a group of its own — not a `Mutex`, and not
a `--test-threads` flag, which does not exist in nextest's vocabulary.

The Reader suites (`plugin-host/tests/reader_props.rs` and `readers.rs`) have a
group with `max-threads = 2` for a different reason: each parses many files and
holds the reader pool's threads, so running every case at once makes the rest of
the machine wait. It is a load limit, not a correctness one.

The thumbnail tests under `crates/app/src/thumbs.rs` use a second `max-threads = 2`
group for the same load reason: each decodes PNG or JPEG pixels in memory, and
the property test inserts tens of megabytes of RGBA.

## Environment-gated suites

These are `#[ignore]`d or gated by a variable, so the default run does not touch
them. The reason string on each `#[ignore]` says how to run it.

| Suite | Gate | Run it with |
| --- | --- | --- |
| Windows Recycle Bin (`engine-platform-windows/tests/recycle_bin.rs`) | `MORPH_WINDOWS_TRASH_TESTS=1` | `make test-windows-trash` |
| Linux Trash (`engine-platform-linux/tests/linux_trash.rs`) | none; each test re-runs its own binary with `MORPH_TRASH_CHILD=1` | `cargo nextest run -p engine-platform-linux` |
| Keychain (`ai-host/tests/keychain.rs`) | `MORPH_KEYCHAIN_TESTS=1` | `MORPH_KEYCHAIN_TESTS=1 cargo nextest run -p ai-host` |
| Cross-volume (`MORPH_XVOL_DIR`) | points at a directory on a second volume | `MORPH_XVOL_DIR=/mnt/other cargo nextest run -p engine-platform-linux --run-ignored all` |
| Release-only performance budgets (`view-host/tests/performance.rs`, `template_performance.rs`) | `#[ignore]` | `cargo nextest run -p view-host --release --run-ignored all --no-capture` |
| Lua `Data` cost (`plugin-host/tests/data_bridge.rs`) | `#[ignore]` | `cargo nextest run -p plugin-host --run-ignored all --no-capture` |

The Trash suites re-run their own test binary. That still works under nextest: the
binary is libtest-compatible, and nextest leaves subprocesses alone.

## Exit codes

`make test` returns 0 when everything passed and non-zero when anything did not, so
`make test && git push` is a safe gate. The runners' own codes appear in logs the
`hc` harness collects:

| Code | nextest | cargo test |
| --- | --- | --- |
| 0 | all tests passed | all tests passed |
| 4 | no test matched the filter | — |
| 100 | at least one test failed | — |
| 101 | the build failed | the build or a test failed |

The `hc` harness passes `--no-tests=pass` so a mistyped filter cannot masquerade as
a failure, and its report spells 100 and 101 out.

Progress and hang reporting also differ. `.config/nextest.toml` marks a test slow
after 60 s without output and terminates it after four such periods, with its output
captured and the rest of the run continuing. Plain `cargo test` has no equivalent:
a hung test hangs the run.

nextest also **stops at the first failing test** and says how many were not run.
That is useful on a red run (the failure is at the end of the log, and the rest is
noise) and unhelpful when several tests are broken: add `--no-fail-fast` through
`ARGS` to see them all. `cargo test` finishes the test binary it is in and then
stops, so its behaviour sits between the two.

## Writing a test that works under both runners

- **Do not depend on another test having run first**, in the same binary or in
  another. Each test starts from a fresh process under nextest; under `cargo test`
  they share one, so an order dependency passes locally and fails in CI, or the
  reverse.
- **Do not rely on a process-local lock for mutual exclusion** (see test groups).
- **Do not assume the working directory or environment is reset** — it is inherited
  either way, but a test that mutates a variable it did not set is a landmine in
  both.
- **Do expect a heavier per-test startup cost** (~60 ms). A thousand trivial tests
  pay ~60 s of CPU across the run; that is the trade the numbers above already
  include.
- **Sort before asserting**, as always: nothing about the runner changes OS ordering.

## What to remember

1. `make test` is the command. nextest when present, `cargo test` when not, plus
   `cargo test --doc --workspace` for the doctests.
2. nextest is 3.5x faster because it runs a process per test across all cores; the
   remaining floor is one 48.5 s test, not the runner.
3. A `static Mutex` cannot serialise two tests under nextest. Ask for a test group
   in `.config/nextest.toml`.
4. Doctests are outside nextest's reach and cost ~10.5 s. Never drop the step to
   make the number look better.
5. CI and the QEMU VM harness deliberately still run plain `cargo test`.
