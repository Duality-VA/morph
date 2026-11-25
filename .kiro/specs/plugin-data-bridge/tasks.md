# Implementation Plan: Plugin Data Bridge and View Selection (MOR-20)

## Overview

This plan implements slices P3 and P4 of `docs/specs/plugin.md` §20 in the
existing `plugin-host` crate, against [`requirements.md`](requirements.md)
(Requirements 1–18, Additions B-1…B-23) and [`design.md`](design.md)
(decisions M1–M12, Properties 1–9). `plugin.md` wins over all three documents.
MOR-19 decisions N1–N23 still hold.

- P3: Session_Ids, the Entry_Model and filters, Entry_Tables, `ctx` and `data`,
  incremental updates, and `fs.list` / `fs.stat` / `fs.read`.
- P4: the plugin module contract, the View_Registry, `matches` scoring, the
  view-choice policy, and per-folder memory for the session.

Every task leaves the workspace compiling and `cargo test --workspace` green.
Decision logic (model, projection, ids, scores, choice) is plain Rust and is
tested without Lua first; the Lua mirror is tested through the `test-hooks`
feature. Tests sort collections before asserting unless order is the assertion.
No `unwrap()` / `expect()` on filesystem results, plugin values, or Caller input.

Nothing from the requirements' out-of-scope table is planned: no `init`,
`render`, `update`, actions, scrapers, `view-model`, Iced work, or app wiring.

### MOR-20 acceptance criteria → tasks

| MOR-20 acceptance criterion | Tasks |
|---|---|
| Entry table for a file, folder, link, dotfile, several extensions | 4.1, 4.2 |
| Unissued id gives `OutOfScope` from every `fs.*` | 12.2, 12.4 |
| Read over 1 MiB gives `TooLarge` | 12.2, 12.4 |
| Stalled provider gives `Timeout` after 2 s; thread recovers | 12.3, 12.4 |
| `fs.list` pages 10,000 entries, each once | 12.2, 12.4 |
| `fs.*` from `matches`, `init`, `render` gives `NotAvailable` | 12.2, 12.4 |
| Raising `matches` scores 0 and logs | 11.1, 11.4 |
| Equal scores resolve by sorted address under any load order | 11.2, 11.4 |
| Remembered choice beats score; lost view reported | 11.2, 11.3, 11.4 |
| Property: incremental updates equal fresh projection | 9.5 |
| fmt, clippy, test on Linux and the Windows VM | 15 |

## Tasks

- [x] 1. Update the story and the MOR-19 slice map
  - In `docs/jira_stories/MOR-20-plugin-data-bridge-and-view-selection.md`, link `.kiro/specs/plugin-data-bridge/`, replace "Add the P3 and P4 tasks to `.kiro/specs/plugin-runtime/`" with the new spec location, and record that calling `init` moves to MOR-21
  - In `docs/jira_stories/MOR-21-plugin-rendering-actions-and-scrapers.md`, confirm `init` is listed in its scope (it is) and add a note that MOR-20 builds `ctx`
  - In `.kiro/specs/plugin-runtime/design.md`, add a link to `.kiro/specs/plugin-data-bridge/` in the P3 and P4 rows of the slice map
  - _Requirements: 1.1, 1.2, 1.3, 1.4_

- [x] 2. Add dependency features
  - In `crates/plugin-host/Cargo.toml`, change `tokio` features to `["sync", "rt"]` (M6); add no other normal dependency
  - Add dev-dependencies `engine-fs-local = { workspace = true, features = ["testing"] }` and `tokio = { workspace = true, features = ["rt-multi-thread", "macros"] }`
  - Confirm with `cargo tree -p plugin-host -e normal` that normal dependencies are exactly `engine-core`, `mlua`, `thiserror`, `toml`, `tokio`, and that no crate was added to the workspace
  - _Requirements: 16.1, 16.2, 16.3_

- [x] 3. Add the id and view types
  - [x] 3.1 Add the `session` module with `LocationSessionId`, `SessionId`, and the allocator
    - One `u64` counter per Runtime; Session_Ids are `e` + lowercase hex, cursor tokens `c` + hex; never reused
    - `SessionId::new` and `as_str`; doc comments say wrapping a string does not make it valid
    - Unit tests: prefixes, uniqueness over 10,000 allocations, length ≤ 24, ASCII alphanumeric only
    - _Requirements: 4.4, 4.5_
  - [x] 3.2 Add the `view` module with `ViewId`, `ViewAddress`, `ViewInfo`, `OfferedView`, `LostView`, `LostReason`, `ViewChoice`
    - `ViewId` validation: 1–64 chars of `[a-z0-9-]` (B-2), crate-private constructor
    - `ViewAddress` formats as `<plugin-id>.<view-id>` and orders by its string bytes
    - Unit tests for the charset, the length bounds, and address ordering
    - _Requirements: 2.4, 3.1, 3.2_
  - [x] 3.3 Export the new public types from `lib.rs` with contract doc comments
    - _Requirements: 15.3, 16.4_

- [x] 4. Implement the projection
  - [x] 4.1 Add the `projection` module with `EntryRecord`, `project`, and `ext_of`
    - Kind mapping with a wildcard arm to `"other"`; `ext` for `File` and `Symlink` only (B-8); `size` only for files, saturating to `i64::MAX`; timestamps via `Timestamp` milliseconds; no `accessed_at`
    - Unit tests: `Report.TAR.GZ` → `"gz"`, `.bashrc` → `""`, `.config.json` → `"json"`, `notes.` → `""`, a folder `v1.2` → `""`, `ÄBC.MD` → `"md"`
    - _Requirements: 5.1, 5.2, 5.3, 5.4, 5.5, 5.6, 5.7, 5.8_
  - [x] 4.2 Write `crates/plugin-host/tests/projection.rs` for a file, a folder, a link, a dotfile, and a name with several extensions, built from `engine-core` `Entry` values
    - _Requirements: 17.1_
  - [x] 4.3 Property test for the projection in `crates/plugin-host/tests/bridge_properties.rs`
    - **Property 1: Projection is total and follows the ext rule**
    - **Validates: Requirements 5.3, 5.4, 5.5, 17.13**

- [x] 5. Implement the entry model and filters
  - [x] 5.1 Add the `model` module with `EntryModel` and `Filters`
    - Slots plus `HashMap<EntryId, usize>`; upsert replaces in place, new ids append, removal tombstones, compaction preserves order when tombstones exceed half (B-10)
    - `apply(&ChangeEvent)` implements the `engine.md` §4.6 table; `RescanRequired` clears
    - `visible(&Filters)` applies the hidden rule and the lowercase substring name filter (B-11); empty filter matches all
    - Children storage keyed by folder Session_Id, in page order
    - Unit tests for each event kind, rename order, rescan, hidden toggle, and the filter on non-ASCII names
    - _Requirements: 6.1, 6.2, 6.3, 6.4, 6.6, 6.7, 9.3, 9.4, 9.5, 9.6_
  - [x] 5.2 Add the `IdTable` to `session` and to `Shared`
    - `by_id`, `by_entry`, `cursors` (capped at 1,024, oldest evicted, M3), `show_hidden`, and `IdRecord { path, kind, depth }`
    - Replacing the table on a new session drops every earlier id
    - _Requirements: 4.2, 4.3, 4.6, 4.7_
  - [x] 5.3 Property test for the apply rule in `crates/plugin-host/tests/bridge_properties.rs`
    - **Property 2: The entry model follows the engine apply rule**
    - Compare with a `BTreeMap<EntryId, Entry>` reference and a reference order list
    - **Validates: Requirements 6.2, 9.3, 9.4, 9.5, 9.6**

- [x] 6. Checkpoint: pure model
  - Run `cargo test -p plugin-host` and `cargo clippy -p plugin-host --all-targets -- -D warnings`; ask the user if questions arise

- [x] 7. Validate the module contract and publish the registry
  - [x] 7.1 Add the `contract` module
    - Raw access only (`raw_get`, `raw_len`, `pairs`); `views` missing, not a sequence, or empty → `RuntimeError::Load` (B-1)
    - Per view: required and optional keys and types (R2.3–R2.6), `title` ≤ 128 and `icon` ≤ 64 characters (B-3), unknown keys warn, duplicates keep the first (B-4)
    - Diagnostics name the plugin, the position, the id when valid, the key, and the rule; phase `Load`
    - Returns worker-local `ViewSlot`s holding `RegistryKey`s and the `ViewInfo` list
    - _Requirements: 2.1, 2.2, 2.3, 2.4, 2.5, 2.6, 2.7, 2.8, 2.9, 2.10, 2.11_
  - [x] 7.2 Wire the contract into `worker::load_fresh` and add `Shared.views`
    - Validate after `load_entry` and before `LoadStatus::Loaded`; a contract failure follows the existing `fail` path
    - `set_status` to `Failed` or `Stopped` clears the plugin's views; a successful reload replaces them
    - `Runtime::views()` returns the registry sorted by address
    - _Requirements: 3.2, 3.3, 3.4, 3.5_
  - [x] 7.3 Add contract fixtures under `crates/plugin-host/tests/fixtures/bridge/` and write `crates/plugin-host/tests/contract.rs`
    - Fixtures: no `views`, empty `views`, non-sequence `views`, each required key missing, wrong types, unknown key, duplicate id, two valid views, and a view table whose metatable counts `__index` and `__pairs` calls
    - Assert the metamethod counter stays at 0 (M5), the registry after reload and after a failed reload, and that the existing fixtures under `tests/fixtures/` still load (add `views` to any fixture that now fails B-1, or move it to a contract-free directory)
    - _Requirements: 17.8, 2.10, 3.3, 3.4_

- [x] 8. Extend the protocol and add test hooks
  - [x] 8.1 Change `protocol`
    - `Request::Matches(MatchesRequest)` with private fields (M8); `Reply::Scored(ScoreReport)`; crate-private `Message { Request(Envelope), Data(DataUpdate), Test(TestCall) }` (M1)
    - The worker applies `Message::Data` in arrival order before taking the next Request (M2)
    - Update `tests/load.rs` and `tests/shutdown.rs`, which send `Request::Matches` as an unsupported kind, to send `Request::Init` instead
    - _Requirements: 15.3, 15.4_
  - [x] 8.2 Add the `matches` row to `PHASE_LIMITS`: 1,000,000 instructions and 10 ms
    - _Requirements: 13.3_
  - [x] 8.3 Add the test hooks behind `test-hooks`
    - `TestValue` with sorted table pairs; `Runtime::test_call(plugin, phase, function)`, `Runtime::test_data(plugin)`, `Runtime::test_table_identity(plugin, id)` over `Message::Test` with a `std::sync::mpsc` reply
    - `test_call` uses the phase's budget row or the `Load` row when the phase has none
    - _Requirements: 17.7_

- [x] 9. Build the data bridge
  - [x] 9.1 Add the `bridge` module: worker-side Ctx and Data builders and `DataUpdate` application
    - Per-id Entry_Table cache in the registry; `Upsert` overwrites scalars in place and keeps `fields`; `data.entries` is an array of references, rebuilt on `ResetVisible`, appended on `AppendVisible` (M4)
    - Raw writes only; `data.scrape = { done = 0, total = 0 }`; `data.now` set on every update; `Release` drops `data`
    - A memory error while applying an update drops `data` and records an error diagnostic (M7)
    - _Requirements: 7.1, 7.2, 7.3, 7.4, 7.6, 8.1, 8.2, 8.3, 8.4, 8.5, 8.6, 8.7, 8.8, 9.7_
  - [x] 9.2 Add the `location` module: `open_location`, `close_location`, `add_page`, `apply_event`, `add_child_page`, `collapse`, `set_selection`, `set_filters`, `resolve`
    - Issue ids through the `IdTable`; compute deltas (`Upsert` + `AppendVisible` for append-only pages, `Upsert`/`Drop` + `ResetVisible` otherwise) and send them only to the active plugin's worker (B-13)
    - Track Sample_Ready (200 visible entries or last page, B-12) and keep the sample records
    - Reject a page for another folder, a child page for an unknown, non-folder, or deeper-than-16 folder, and calls with no open session with `RuntimeError::Protocol`
    - `open_location` clears the name filter and keeps show-hidden; selection drops ids not in the model or expanded children
    - Document which calls take Session_Ids and which take engine values, and that the Caller lists with `include_hidden = true` (B-9)
    - _Requirements: 4.1, 4.2, 4.3, 4.6, 6.1, 6.5, 6.6, 9.1, 9.2, 9.4, 9.6, 9.9, 9.10, 9.11, 9.12, 15.2, 15.3, 15.4, 15.6, 15.7_
  - [x] 9.3 Document Data as read-only in the `data` doc comments and in `.kiro/steering/plugin-boundary.md` (pending B-14)
    - _Requirements: 8.9_
  - [x] 9.4 Write `crates/plugin-host/tests/data_bridge.rs`
    - Through `test_data`: paging, hidden toggle, name filter, rescan with `loading`, children add and collapse, selection pruning on `Removed`, and `test_table_identity` unchanged for an untouched entry after a `Modified` of another
    - Until view choice exists (task 11), make the plugin active with a crate-internal test-hook setter
    - _Requirements: 6.3, 6.5, 6.6, 8.6, 9.6, 9.7, 9.11, 9.12_
  - [x] 9.5 Property test for incremental Data in `crates/plugin-host/tests/bridge_properties.rs`
    - **Property 3: Incremental Data equals a fresh projection**
    - 64 cases; compare `test_data` after the generated sequence with `test_data` of a second plugin given one `Snapshot` of the final state
    - **Validates: Requirements 8.2, 8.3, 8.4, 9.1, 9.7, 9.8, 17.12**
  - [x] 9.6 Property test for Session_Ids in `crates/plugin-host/tests/bridge_properties.rs`
    - **Property 4: Session ids are stable within a session and unique across sessions**
    - **Validates: Requirements 4.3, 4.4, 4.5, 17.14**
  - [x] 9.7 Property test for selection in `crates/plugin-host/tests/bridge_properties.rs`
    - **Property 9: Selection is always within the model**
    - **Validates: Requirements 9.4, 9.12**

- [x] 10. Checkpoint: data bridge
  - Run `cargo test -p plugin-host` and `cargo clippy -p plugin-host --all-targets -- -D warnings`; ask the user if questions arise

- [x] 11. Implement `matches` and view choice
  - [x] 11.1 Handle `Request::Matches` in the worker
    - Build a fresh `ctx` per request; call each view's `matches` under its own `matches` budget (M9); `normalise` booleans, clamp numbers with a warning, NaN and other types to 0 with an error (B-21)
    - A raise or budget breach scores 0 with an error diagnostic and traceback; the plugin stays `Loaded`
    - Reply `Scored(ScoreReport)` tagged with the session
    - _Requirements: 7.5, 13.1, 13.3, 13.4, 13.5, 13.6, 13.7, 13.8_
  - [x] 11.2 Add the `choice` module: `ScoreBoard` and the pure `choose`
    - Offered = score > 0, sorted by `(score desc, address asc)` with `f64::total_cmp`; remembered wins when offered; `lost` with `Missing`, `PluginFailed`, or `NotOffered` (B-22); memory kept
    - An error response or a dead worker scores that plugin's views 0
    - _Requirements: 14.1, 14.2, 14.3, 14.4, 14.7, 14.8_
  - [x] 11.3 Wire scoring into the Runtime
    - At Sample_Ready send `Matches` to every plugin with registered views; `observe` updates the board, drops replies of ended sessions, and on completion chooses, sends a `Snapshot` to the active plugin and `Release` to the previous one, and returns `LocationEvent::ViewChosen` (M11, B-23)
    - `choose_view` checks the address is offered, sets the Active_View, records View_Memory (Runtime lifetime only), and moves Data
    - `offered_views`; after a reload of a plugin while a session is open, re-send `Matches` and, for the active plugin, a fresh `Snapshot` (M12)
    - Remove the crate-internal active-plugin setter from task 9.4 and switch those tests to the real choice
    - _Requirements: 8.1, 13.1, 13.2, 14.1, 14.5, 14.6, 14.9, 15.2, 15.5_
  - [x] 11.4 Write `crates/plugin-host/tests/view_choice.rs`
    - Raising `matches` and an endless `matches` each score 0 with a diagnostic; ties resolve by sorted address with fixture plugin ids chosen so discovery order differs from address order; remembered view beats a higher score; removing the remembered plugin's root and restarting, and failing its reload, each report the lost view and reason; `choose_view` of an unoffered view → `Protocol`
    - _Requirements: 17.9, 17.10, 17.11, 14.6_
  - [x] 11.5 Property test for score normalisation in `crates/plugin-host/tests/bridge_properties.rs`
    - **Property 7: Score normalisation is total and bounded**
    - **Validates: Requirements 13.4, 13.5, 13.6**
  - [x] 11.6 Property test for view choice in `crates/plugin-host/tests/bridge_properties.rs`
    - **Property 8: View choice is deterministic and respects memory**
    - **Validates: Requirements 14.2, 14.3, 14.4, 14.7, 17.10**

- [x] 12. Implement the Fs_Api
  - [x] 12.1 Add `FsAccess` and `RuntimeConfig::fs: Option<FsAccess>` (M10), with a `Debug` impl that prints the provider id only
    - _Requirements: 15.1_
  - [x] 12.2 Add the `fs_api` module and install `fs` in `sandbox::build`
    - Locked table like `log`; phase check (`NotAvailable` outside `update` and `scrape.run`), argument checks that raise (B-17), scope checks (`OutOfScope`, links B-16, `NotDirectory`, `TooLarge`) before any Vfs call
    - `list`: `limit` default 500, max 1,000 (B-18); host cursor tokens (B-19); `include_hidden = show_hidden`, `follow_symlinks = false`; issue ids at `depth + 1`; return `{ entries, cursor }`
    - `stat`: fresh Entry_Table; `read`: `bytes, eof` (B-20), `max_bytes` default 1 MiB
    - Engine errors map to variant names with a wildcard `"Internal"`; messages `fs.<fn>(<id>): <code>` with no engine text (B-15); `fs = None` → `Unsupported`
    - _Requirements: 10.1, 10.2, 10.3, 10.4, 10.5, 10.6, 10.7, 10.8, 10.11, 11.1, 11.2, 11.3, 11.4, 11.5, 11.6, 12.1, 12.2, 12.3, 12.4, 12.5, 12.6_
  - [x] 12.3 Bridge `fs.*` to the async Vfs
    - Spawn on `FsAccess::handle`, wait with `recv_timeout(2 s)`, `abort()` on timeout, record a warning, return `Timeout`
    - _Requirements: 10.9, 10.10_
  - [x] 12.4 Write `crates/plugin-host/tests/fs_api.rs` with `tests/support/` helpers
    - `FakeVfs` built from `engine-fs-local`'s `FakePlatform` and `LocalFs`; `StalledVfs` whose futures never complete
    - Through `test_call` under `Update`: unissued and ended-session ids give `OutOfScope` from all three functions; links give `OutOfScope`; `max_bytes` over 1 MiB gives `TooLarge`; a 10,000-entry folder pages to exhaustion with each entry once (sorted); the stalled Vfs gives `Timeout` in 2 s (assert ≥ 2 s and < 3 s) and a following `fs.stat` on the fake succeeds
    - Through `test_call` under `Load`, `Matches`, `Init`, `Render`: each function gives `NotAvailable` and the fake records no call
    - Error messages contain no fixture path
    - _Requirements: 17.2, 17.3, 17.4, 17.5, 17.6, 17.15, 10.4_
  - [x] 12.5 Property test for scope in `crates/plugin-host/tests/bridge_properties.rs`
    - **Property 5: Ids the Runtime did not issue are out of scope**
    - **Validates: Requirements 4.6, 10.6, 17.2**
  - [x] 12.6 Property test for paging in `crates/plugin-host/tests/bridge_properties.rs`
    - **Property 6: Paging covers every entry exactly once**
    - **Validates: Requirements 11.3, 11.5, 11.7**

- [x] 13. Checkpoint: scoring and fs
  - Run `cargo test -p plugin-host` and `cargo clippy -p plugin-host --all-targets -- -D warnings`; ask the user if questions arise

- [x] 14. Measure the Lua cost of Data
  - Add an `#[ignore]` test in `crates/plugin-host/tests/data_bridge.rs` that builds Data for 10,000 and 50,000 entries and reports `Lua::used_memory` per entry
  - Record the numbers and a proposed cap in the design's open question 1, and ask the user to decide before MOR-21
  - _Requirements: 8.1_

- [x] 15. Final checkpoint: quality gates
  - Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` on Linux
  - Run `./tests/vm/windows/vm.sh test` in the Windows VM (see `docs/references/windows-test-environment.md` first)
  - Report each observed result; ask the user if questions arise
  - _Requirements: 18.1, 18.2, 18.3_

## Notes

- Every task is required, including all nine property tests.
- Each task references the requirements it satisfies; property tests name their design property.
- Checkpoints stop for review before the next layer builds on the previous one.

## Task Dependency Graph

Tasks in the same wave are independent of each other and touch different files.
Property tests share `bridge_properties.rs`, so they sit in separate waves.

```json
{
  "waves": [
    { "id": 0, "tasks": ["1", "2"] },
    { "id": 1, "tasks": ["3.1", "3.2", "4.1"] },
    { "id": 2, "tasks": ["3.3", "4.2", "5.1"] },
    { "id": 3, "tasks": ["4.3", "5.2"] },
    { "id": 4, "tasks": ["5.3"] },
    { "id": 5, "tasks": ["6"] },
    { "id": 6, "tasks": ["7.1"] },
    { "id": 7, "tasks": ["7.2"] },
    { "id": 8, "tasks": ["7.3", "8.2"] },
    { "id": 9, "tasks": ["8.1"] },
    { "id": 10, "tasks": ["8.3"] },
    { "id": 11, "tasks": ["9.1"] },
    { "id": 12, "tasks": ["9.2"] },
    { "id": 13, "tasks": ["9.3", "9.4"] },
    { "id": 14, "tasks": ["9.5"] },
    { "id": 15, "tasks": ["9.6"] },
    { "id": 16, "tasks": ["9.7"] },
    { "id": 17, "tasks": ["10"] },
    { "id": 18, "tasks": ["11.1", "11.2"] },
    { "id": 19, "tasks": ["11.3"] },
    { "id": 20, "tasks": ["11.4", "11.5"] },
    { "id": 21, "tasks": ["11.6", "12.1"] },
    { "id": 22, "tasks": ["12.2"] },
    { "id": 23, "tasks": ["12.3"] },
    { "id": 24, "tasks": ["12.4"] },
    { "id": 25, "tasks": ["12.5"] },
    { "id": 26, "tasks": ["12.6"] },
    { "id": 27, "tasks": ["13"] },
    { "id": 28, "tasks": ["14"] },
    { "id": 29, "tasks": ["15"] }
  ]
}
```
