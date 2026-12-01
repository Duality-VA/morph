# MOR-26 completion report

Story: MOR-26, "Integration: shipped plugins and POC acceptance".
Requirements: `.kiro/specs/plugin-runtime/requirements.md` 18–31.

This page records observed results only. A step that was not run is written as
`not observed`; nothing is pre-filled with an expected result.

The story is **not accepted yet**: Requirements 28.1, 28.3, 28.5–28.11 and 28.16 need
a person at the window, and they stay `not observed` here rather than being claimed as
passed.

## POC acceptance (Requirement 28)

| Step | Platform | Date | Result |
|---|---|---|---|
| 28.1 real window, real folder, real files | — | — | not observed (manual) |
| 28.2 default-explorer is a Lua plugin discovered and loaded through the Runtime; Global_Scan_Test passes | Windows, Linux | 2026-11-30 | observed: `shipped_plugins` (8 tests) and `global_scan` (33 tests) pass; the `golden` target (12 tests, 5 shipped-golden comparisons), notes examples (28) and notes properties (7) also pass |
| 28.3 notes is a separate plugin and `cards` looks different | — | — | not observed (manual) |
| 28.4 engine-core and Discovery/Worker/Sandbox source scan | Windows | 2026-11-30 | observed: `boundary_scan` (4 tests) passes |
| 28.5 multi-select with keyboard and pointer in the four views | — | — | not observed (manual) |
| 28.6–28.10 copy/cut/paste, rename, new folder, Trash, permanent delete from the Frame | — | — | not observed (manual) |
| 28.11 the same operations with each view active | — | — | not observed (manual) |
| 28.12 automated parts on Windows and Linux | Windows, Linux | 2026-11-30 | observed: full workspace suite on both; Windows 1533 passed, Fedora 45 1541 passed, 0 failed on either |
| 28.13 Recycle Bin `--trash` decision | — | — | not run: the change touches no Windows trash code |
| 28.14–28.15 recording of every step and platform | — | — | this table |
| 28.16 clean checkout launches with `cargo run -p morph` | — | — | not observed (manual) |

## Gates (Requirement 31)

| Gate | Platform | Result |
|---|---|---|
| `cargo fmt --all` (no diff) | Windows | observed 2026-11-30: exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Windows | observed 2026-11-30: exit 0 (two pre-existing `engine-platform-linux` manifest warnings, not compiler lints) |
| `cargo test --workspace` | Windows | observed 2026-11-30: exit 0; 128 e2e, 160 plugin-host library tests, 207 view-host, every target green |
| 31.3 the golden, global-scan, boundary-scan, boundary and selection tests run in `cargo test --workspace` | Windows and Linux | observed: `--list` lists them; the workspace run passed |
| 31.4 the Performance_Check is ignored by default; the README and module docs give the literal scoped command | Windows and Linux | observed: `readme_claims` (7 tests); the plain workspace run reports 8 ignored, 2 of them the `shipped_performance` target |
| 31.6 the shipped plugins and Demo_Fixtures add no crate or dependency; only the app's `iced_test` dev-dependency (N25) | Windows | observed by the `Cargo.toml` diff |
| 31.7 `.kiro/` and every file under it are tracked | Windows | observed: 66 files tracked, `git check-ignore` reports none |
| the same three gates | Linux | observed 2026-11-30 (Fedora 45): `cargo test --workspace` exit 0, 1541 passed, 0 failed, 8 ignored; the reviewer's independent Linux run also had `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` at exit 0 |

Automated acceptance (33.2), Windows and Linux: `plugin-host` (global scan 33, goldens 12,
shipped plugins 8, notes examples 28, notes properties 7, fixtures 5, attributes 4),
`engine-core` boundary scan (4), and the `morph` e2e filter for the boundary (5) and
selection (7) tests. The full e2e target (128) was run by the workspace gate. The
Performance_Check is listed by `--list` and ignored by a plain run.

## Performance (Requirement 26)

| Check | Measured | Budget | Platform |
|---|---|---|---|
| first content after the first listing page, 10,000 entries | 14.321 ms | 100 ms | Windows, release |
| scroll frame, 10,000-entry `default-explorer.details` table | 0.464 ms median | 16 ms | Windows, release |

Command: `cargo test --release -p morph --test shipped_performance -- --ignored`.
The values above were read with `-- --ignored --nocapture`; the README gives the
literal scoped command. The budgets are the `docs/specs/view.md` §8.1 targets and are
unchanged. The values were produced on a 12th Gen Intel Core i7-12700H with 15.6 GB of
RAM, Windows 11.

## Task 24.2: the dev-dependency is dev-only

- `cargo tree -p morph -e normal -i iced_test` prints "nothing to print".
- `cargo tree -p morph -e dev -i iced_test` prints `iced_test v0.14.0` under `morph`.
- The workspace `Cargo.toml` was not edited; it already pins `iced_test = "0.14.0"`.

N25 records the decision: a test-only dev-dependency, outside Requirement 31.6's
plugins-and-fixtures scope.

## Property-test evidence (Requirement 30)

`docs/references/property-test-evidence.md` names `each_candidate_appears_in_one_batch`
in `crates/plugin-host/src/scrape/job.rs` (MOR-21, Property 8), shrunk to
`snapshots = [[10], [], [10]]`, and fixed in `793279b`.

## Decisions

- **Shipped plugins are not copied into release or package builds.** Requirement 29.7
  puts the copy step out of scope, so a release build or `make package` finds
  `default-explorer` and `notes` only when a `plugins/` directory sits beside the
  executable or they are installed in the per-user plugin directory (README, "Where
  plugins are looked up"). Accepted for the POC: the plugins are exercised by the debug
  build and the automated suite, which is what the acceptance run covers.

## Deviations

- Task 29.1 says to drive the driver's `next_message`/`receive` directly. Those
  are private to the e2e support module, so the Performance_Check reuses the
  driver's `AppState`/`RunnerCtx` and runs `morph::update::update` plus
  `morph::command::run` itself, taking the clock at the first
  `Msg::Reply(Reply::Listed { .. })`. Requirement 26.3's first-listing-page
  instant is still the start of the measurement.
- The boundary test reads the view area through the public `ViewArea::state(&frame)`
  (`ViewAreaState::NoViews`) because `ActiveView` is private; the selection test
  reads the public `AppState.active_view` and `AppState.offered`. Requirement
  25.1's state is still observed.
