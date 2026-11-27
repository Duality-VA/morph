# Implementation Plan: Plugin Rendering, Actions and Scrapers (MOR-21)

## Overview

This plan implements slices P5 and P6 of `docs/specs/plugin.md` §20 in the
existing `plugin-host` crate, against [`requirements.md`](requirements.md)
(Requirements 1–27, Additions C-1…C-54) and [`design.md`](design.md)
(decisions S1–S15, Properties 1–14). `plugin.md` wins over all three documents.
MOR-19 decisions N1–N23 and MOR-20 decisions M1–M12 still hold.

- P5: `init`, `render` and `update`; `ui.*`, `action.*` and `fmt.*`; the
  Converter from Lua definitions to `view_model::node::ViewNode`; action
  delivery and routing.
- P6: scraper declarations, scrape jobs, field validation, the in-memory cache,
  progress, and (gated) worker priority scheduling.

Every task leaves the workspace compiling and `cargo test --workspace` green.
Decision logic (instance lifecycle, render pacing, delivery, scrape planning,
counters, cache, scheduling) is plain Rust and is tested without Lua first; the
Lua side is tested through fixtures and the `test-hooks` feature. Tests sort
collections before asserting unless order is the assertion. No `unwrap()` /
`expect()` on filesystem results, plugin values, or Caller input.

Two coordination points applied:

- **Task 16 (priority scheduling) was gated on the maintainer approving the
  amendment of plugin-runtime R5.9** (R1.7, design S7). The approval was
  recorded on 2026-11-27, so the task was implemented.
- **Task 2.2 (`view_model::value`) waited for a check against the MOR-24
  worktree** (coordination K-1, design S11). MOR-24 adds no scraped value type,
  so `view_model::value` is used.

Nothing from the requirements' out-of-scope table is planned: no Iced
rendering, no templates or primitives UI, no failure card or diagnostics panel,
no app wiring, no shipped plugins, no disk cache.

### MOR-21 acceptance criteria → tasks

| MOR-21 acceptance criterion | Tasks |
|---|---|
| Every `ui.*` constructor has a conversion test | 7.1, 7.6 |
| Unknown element type fails the definition and names the element | 6.2, 7.6 |
| Unknown property only warns | 6.2, 7.6 |
| Two templates, duplicate id, 5,001 nodes, depth 33, text over 4 KiB rejected with `Protocol` | 6.3, 7.6, 6.8 |
| Raising `render` and `render` over 50 ms leave the host alive and the instance failed | 9.2, 10.2, 10.3 |
| `host.open` / `host.select` reach the host; custom action reaches `update` with current `data` | 11.1, 11.2 |
| A stale action is dropped | 11.1, 11.2 |
| First render before any scrape batch completes | 13.4, 13.10, 13.11 |
| With a slow scraper, an `update` is served within one batch | 13.4, 13.11 |
| Undeclared field, wrong type, oversize value dropped with a diagnostic | 13.2, 13.11 |
| Changing a file's `modified` rescrapes that entry only | 13.10, 13.11 |
| Navigating away cancels the remaining batches | 13.9, 13.11 |
| After 20 consecutive failures scraping stops; status in `data.scrape` | 13.4, 13.6, 13.11 |
| Property: arbitrary Lua values never panic the converter | 6.6, 6.10 |
| Property: arbitrary scraper results never panic field validation | 13.3 |
| Property: arbitrary action payloads routed correctly or dropped by 4 KiB | 6.9, 11.3 |
| Golden `ViewNode` JSON test for a fixture plugin | 6.5, 15 |
| Renders coalesced to at most 10 per second | 9.3, 10.1, 10.4 |
| fmt, clippy, test on Linux and Windows | 18 |

## Tasks

- [x] 1. Update the story and the MOR-19 slice map
  - In `docs/jira_stories/MOR-21-plugin-rendering-actions-and-scrapers.md`, replace "Add the P5 and P6 tasks to `.kiro/specs/plugin-runtime/`" with a link to `.kiro/specs/plugin-render-actions-scrapers/` as the home of the P5 and P6 tasks
  - In `.kiro/specs/plugin-runtime/design.md`, link `.kiro/specs/plugin-render-actions-scrapers/` from the P5 and P6 rows of both slice tables and name MOR-21 as the owner, as the P3 and P4 rows link to `plugin-data-bridge`
  - Confirm with `git check-ignore -v .kiro .kiro/specs/plugin-render-actions-scrapers/design.md` that nothing under `.kiro/` is ignored, and `git status` that no `.kiro/` file was moved or deleted
  - Check that no criterion contradicts `plugin.md`; record any `plugin.md`/`view.md` conflict in the requirements "Open questions" (the `update`-raises conflict with `view.md` §5.2 is already there)
  - _Requirements: 1.1, 1.2, 1.3, 1.5, 1.6, 1.8_

- [x] 2. Add the `view-model` dependency and the scraped value type
  - [x] 2.1 Add `view-model` to `plugin-host` and enforce the new edge
    - In `crates/plugin-host/Cargo.toml`, add `view-model.workspace = true` under `[dependencies]`; add nothing else
    - In `crates/view-model/tests/dependency_direction.rs`, assert the direct normal dependencies of `plugin-host` are exactly `engine-core`, `mlua`, `thiserror`, `toml`, `tokio`, `view-model`; assert the `plugin-host` closure has no `view-host`, `iced*`, `app`, `engine-fs-local`, `engine-platform-linux` or `engine-platform-windows`; keep every existing assertion; print the dependency path to a forbidden crate on failure
    - In the same change, update `.kiro/steering/tech.md` so it states without condition that `plugin-host` depends on `engine-core` and `view-model`, and `docs/specs/plugin.md` §7.3 so it states that `plugin-host` uses `view_model::filter::name_matches`
    - Confirm with `cargo tree -p plugin-host -e normal --depth 1` and that the root `Cargo.toml` `members` list is unchanged
    - _Requirements: 1.4, 2.1, 2.2, 2.3, 2.5, 2.9, 2.10_
  - [x] 2.2 Add `crates/view-model/src/value.rs` with `FieldValue` (gated on the K-1 check)
    - Variants `Text(String)`, `Number(f64)`, `Bool(bool)`, `Time(i64)`, `List(Vec<String>)`; derive `Debug, Clone, PartialEq`; module and variant doc comments state the `plugin.md` §9.1 limits
    - Add `pub mod value;` to `crates/view-model/src/lib.rs`; change no existing item; record the addition in the requirements "Coordination with MOR-23 and MOR-24" table as confirmed
    - _Requirements: 2.8_

- [x] 3. Close the follow-ups from MOR-20 and MOR-22
  - [x] 3.1 Use `view_model::filter::name_matches` for the name filter in `crates/plugin-host/src/model.rs`
    - Remove the local lowercase `needle`; call `name_matches(display_name, query)` for every entry
    - Update any MOR-20 test that expected an untrimmed query or whole-string lowercasing; add unit tests for `Σ` matching `ΑΣ` and ` read ` matching `Readme.md`
    - _Requirements: 24.1, 26.10_
  - [x] 3.2 Carry view icons as `IconName`
    - In `crates/plugin-host/src/view.rs`, change `ViewInfo.icon` to `view_model::icon::IconName`
    - In `crates/plugin-host/src/contract.rs`, resolve a valid `icon` string with `IconName::from_name`; an unknown name gives `IconName::Views` and one warning Diagnostic naming the View_Address and the value; a missing `icon` gives `IconName::Views` with no Diagnostic
    - Update `crates/plugin-host/tests/contract.rs` (the `icon.as_deref()` assertion) and add a fixture view with an unknown icon name
    - _Requirements: 24.2, 24.3, 24.5_
  - [x] 3.3 Add `SessionId` conversions in `crates/plugin-host/src/session.rs`
    - `impl From<SessionId> for view_model::action::SessionId` and the reverse, copying the text unchanged and never validating
    - _Requirements: 24.4, 24.6_
  - [x] 3.4 Property tests for the filter and the id conversion in `crates/plugin-host/tests/bridge_properties.rs`
    - **Property 13: The name filter is `name_matches`**
    - **Validates: Requirements 24.1, 26.10**
    - **Property 14: Session id conversion is lossless**
    - **Validates: Requirements 24.4, 24.6**

- [x] 4. Extend the budgets
  - [x] 4.1 Add the phase rows and the `CallMeter` in `crates/plugin-host/src/budget.rs`
    - Rows: `Init`, `Render`, `Update` 50 ms wall clock, no instruction limit; `ScrapeWants` 100,000 instructions and 2 ms; `ScrapeRun` 20 ms
    - `CallMeter` with `paused`, `fs_spent`, `read_bytes`, `read_exceeded`; `BudgetGuard::enter` takes a fresh meter and the hook trips the wall clock when `now - paused >= deadline`
    - Unit tests for the new rows and for a paused interval moving the deadline
    - _Requirements: 3.1, 3.2, 3.3, 3.6, 3.7_
  - [x] 4.2 Use the meter in `crates/plugin-host/src/fs_api.rs` and `crates/plugin-host/src/sandbox.rs`
    - `SandboxContext` carries `Rc<CallMeter>`; `wait` adds the blocked time to `paused` and `fs_spent`, and waits at most `min(2 s, 2 s - fs_spent)`
    - Once `fs_spent` reaches 2 s, every later `fs.*` in the same call returns `Timeout` without spawning a task
    - In `ScrapeRun`, `fs.read` adds returned bytes to `read_bytes`; the read that would cross 4 MiB, and every later read in the same `run`, returns `TooLarge` and sets `read_exceeded`
    - _Requirements: 3.4, 3.5, 3.8, 21.1_
  - [x] 4.3 Extend `crates/plugin-host/tests/budget.rs`
    - With a fake Vfs that delays each call by 100 ms, an `update`-phase `test_call` that makes three `fs.stat` calls (300 ms blocked) does not breach its 50 ms budget
    - Once a call's `fs.*` time totals 2 s, the next call returns `Timeout` and the fake Vfs records no further call
    - _Requirements: 26.16_

- [x] 5. Checkpoint: dependency, follow-ups and budgets
  - Run `cargo test -p plugin-host -p view-model` and `cargo clippy --workspace --all-targets -- -D warnings`; ask the user if questions arise

- [x] 6. Build the Converter
  - [x] 6.1 Add `crates/plugin-host/src/convert/source.rs` with the `Source` trait and both adapters
    - `Shape`, `Source::{shape, get, index, keys}`; `MluaSource` over `mlua::Value` using `raw_get` and `pairs` only (M5); `OwnedSource` over an owned tree with `Other` leaves and back-references for cycles
    - A Lua memory error while reading becomes a `ReadError`
    - Unit test: a table with a counting `__index` and `__pairs` metatable is read with the counter staying at 0
    - _Requirements: 10.1_
  - [x] 6.2 Add `crates/plugin-host/src/convert/action.rs`: Action_Table conversion, `action_size`, `action_to_lua`
    - Keys, values, depth 8, finite numbers, UTF-8 without replacement, `Action::new` for the `type` (C-14, C-37); `action_size` per C-15; the 4,096-byte drop with a warning keeps the Element (R14.3)
    - Unit tests on both sides of 4,096 bytes and depth 8, a cyclic action table, and tables shaped like `action.open` / `action.select` results converting to exactly `Action::open` / `Action::select`
    - _Requirements: 14.1, 14.2, 14.3, 14.4, 14.6, 15.3_
  - [x] 6.3 Add the element rules in `crates/plugin-host/src/convert/{mod,elements,path}.rs`
    - Pre-order walk that stops at the first rejection (C-34); `ElementPath` rendering per C-35
    - Table 11.1 properties in table order, tokens through `from_name`, integral floats (C-8), length check before `from_utf8_lossy` (C-33), unknown and non-sequence keys warn without reading values, sequence part read until the first nil
    - `container` / `scrollable` exactly one child; button label-or-icon (C-36); `progress` NaN rejected and `Fraction::from_f64` otherwise; `select` value cleared with a warning; element ids through `ElementId::new`
    - Template rules: second template rejected, `FieldRef` parsing, column width and align defaults, `name` moved or inserted first with a warning, empty `columns` rejected, groups copied in order through `SessionId::new`
    - Budgets: 5,001st Element, level 33, strings over 4,096 bytes, duplicate element ids with both paths; only Elements count (C-13)
    - Return `Converted { node, warnings }` or `Rejection { path, message }`
    - _Requirements: 10.2, 10.3, 10.4, 10.5, 10.6, 10.7, 10.8, 10.12, 10.13, 11.1, 11.2, 11.3, 11.4, 11.5, 11.6, 11.7, 11.8, 11.9, 11.10, 11.11, 12.1, 12.2, 12.3, 12.4, 12.5, 12.6, 12.7, 12.8, 13.1, 13.2, 13.3, 13.4, 13.5, 13.7_
  - [x] 6.4 Unit tests for the element rules in `crates/plugin-host/src/convert/tests.rs`
    - One test per Table 11.1 row with required-only and full properties over `OwnedSource`; each rejection rule with its expected Element_Path; each warning with its key
    - _Requirements: 10.2, 10.3, 10.4, 10.5, 10.6, 11.1, 12.1, 13.1, 13.2, 13.3, 13.4_
  - [x] 6.5 Add `crates/plugin-host/src/print.rs` behind `test-hooks`
    - `definition(&ViewNode) -> TestValue` producing a Definition the Converter accepts unchanged; `canonical_json(&ViewNode) -> String` with sorted keys, Lua spellings for enums, two-space indent and `\n` line ends
    - Export from `lib.rs` only under `test-hooks`
    - _Requirements: 26.6_
  - [x] 6.6 Property test for Converter totality in `crates/plugin-host/src/convert/tests.rs`
    - **Property 1: The Converter is total**
    - Generators cover cycles, `Other` leaves, NaN, non-UTF-8 strings, arbitrary keys, and sizes on both sides of every limit; at least 256 cases
    - **Validates: Requirements 10.10, 26.11**
  - [x] 6.7 Property test for the printer round trip in `crates/plugin-host/src/convert/tests.rs`
    - **Property 2: Valid ViewNodes round-trip through the printer**
    - **Validates: Requirements 10.11, 26.11**
  - [x] 6.8 Property test for the definition limits in `crates/plugin-host/src/convert/tests.rs`
    - **Property 3: Definition limits are exact**
    - **Validates: Requirements 10.12, 12.1, 13.1, 13.2, 13.3, 13.4, 13.7, 26.3**
  - [x] 6.9 Property test for action tables in `crates/plugin-host/src/convert/tests.rs`
    - **Property 4: Actions round-trip and the size rule is exact**
    - The Lua round trip uses a plain `mlua::Lua` in the unit test (S15)
    - **Validates: Requirements 14.3, 14.4, 14.5, 26.13**
  - [x] 6.10 Lua-backed variant of Property 1 in `crates/plugin-host/src/convert/tests.rs`
    - Build real Lua values (metatables, functions, cycles) from the same generator; assert `MluaSource` and `OwnedSource` give equal results; 64 cases
    - **Validates: Requirements 10.1, 10.10**

- [x] 7. Add the `ui`, `action` and `fmt` namespaces
  - [x] 7.1 Add `crates/plugin-host/src/ui_api.rs` with `ui.*` and `action.*`
    - Outside `render`: `nil, { code = "NotAvailable", message }` without checking arguments (C-27); message names `namespace.name` and the phase
    - `ui.<type>`: raw shallow copy into a new metatable-free table with `type` set; `divider` and `spacer` accept no argument; others raise for a non-table
    - `action.open(id)` and `action.select(ids)`: string / gapless string sequence, raising otherwise (C-38); new plain tables
    - _Requirements: 4.2, 4.5, 4.6, 4.7, 9.1, 9.2, 9.3, 9.4, 9.5, 9.7, 9.8, 15.1, 15.2, 15.4, 15.5_
  - [x] 7.2 Add `crates/plugin-host/src/fmt_api.rs` and `RuntimeConfig::zone`
    - `fmt.size`, `fmt.date`, `fmt.relative`, `fmt.count` over `view_model::format`; argument rules of R17.5–R17.7; `NotAvailable` during `Load`
    - `RuntimeConfig::zone: Option<Arc<dyn ZoneOffsets + Send + Sync>>`, UTC when `None`, cloned into every `SandboxContext`
    - _Requirements: 4.3, 17.1, 17.4, 17.5, 17.6, 17.7_
  - [x] 7.3 Install the namespaces in `crates/plugin-host/src/sandbox.rs`
    - `ui`, `action`, `fmt` locked like `log` and `host`: reading an unknown key or assigning any key raises naming the namespace and key; `ui.image` and `ui.tooltip` are not defined
    - _Requirements: 4.1, 4.4, 9.6_
  - [x] 7.4 Write `crates/plugin-host/tests/phase_api.rs`
    - Through `test_call`, call every `ui.*`, `action.*` and `fmt.*` function with valid arguments in all seven phases; assert `NotAvailable` exactly where R4.2 and R4.3 require it, and a value elsewhere
    - _Requirements: 4.8, 26.9_
  - [x] 7.5 Property test for `fmt.*` in `crates/plugin-host/tests/fmt_properties.rs`
    - **Property 6: `fmt.*` agrees with `view_model::format`**
    - Run with UTC and with `FixedOffset::new(60)`
    - **Validates: Requirements 17.2, 17.3, 26.14**
  - [x] 7.6 Write `crates/plugin-host/tests/convert.rs` through the real Lua path
    - Add a `test-hooks` helper `Runtime::test_convert(plugin, function)` that calls a plugin function in the `render` phase and returns the converted ViewNode or the rejection plus the recorded Diagnostics
    - Fixtures under `crates/plugin-host/tests/fixtures/render/convert/`: every constructor with required-only and full properties, compared with ViewNodes built from `view-model` constructors; unknown type; unknown property (warns once across two conversions); two templates; duplicate id; 5,000 and 5,001 Elements; depth 32 and 33; a cyclic definition; texts of 4,096 and 4,097 bytes
    - _Requirements: 26.1, 26.2, 26.3_

- [x] 8. Checkpoint: Converter and Lua APIs
  - Run `cargo test -p plugin-host` and `cargo clippy -p plugin-host --all-targets -- -D warnings`; ask the user if questions arise

- [x] 9. Extend the protocol and the worker
  - [x] 9.1 Add the request payloads and replies in `crates/plugin-host/src/protocol.rs`
    - `Request::Init(InitRequest)`, `Render(RenderRequest)`, `Update(UpdateRequest)`, `Scrape(ScrapeBatch)` with private fields and no public constructor; `ScrapeBatch::empty()` only under `test-hooks` (S13)
    - `Reply::{Initialised, Rendered, Updated, Scraped, Skipped}`, `StateChange`, `SkipReason`; crate-private `Message::EndInstance(ViewInstanceId)`
    - Add `ViewInstanceId` in `crates/plugin-host/src/instance.rs` and export it
    - Migrate `crates/plugin-host/tests/load.rs` and `crates/plugin-host/tests/shutdown.rs` from `Request::Init` to `Request::Scrape(ScrapeBatch::empty())`
    - _Requirements: 25.5_
  - [x] 9.2 Handle `Init`, `Render`, `Update` and `EndInstance` in `crates/plugin-host/src/worker.rs`
    - `WorkerInstance` with the View_State registry key and the warning set; `Init` builds `ctx` with `Bridge::build_ctx` and keeps the first return value (C-4)
    - `call_view` helper: phase, budget row, classification of return / raise / breach per the design table; `render` and `update` set `data.now` from one clock read
    - `render` result → Converter → `Reply::Rendered` or `Protocol` with one error Diagnostic; warnings deduplicated per instance (C-10)
    - `update`: Action → fresh Lua table, first non-nil value replaces the state, raise keeps it with an error Diagnostic and `Updated{Raised}`; no state copy (C-31)
    - Requests for an ended instance → `Skipped{Cancelled}` without Lua; `EndInstance` drops the state
    - Failure reasons: one line, at most 256 bytes, no paths (C-32)
    - _Requirements: 5.2, 5.3, 5.4, 6.3, 6.4, 6.8, 6.9, 6.11, 7.2, 7.3, 7.4, 7.5, 7.9, 8.2, 8.6, 10.3, 10.9_
  - [x] 9.3 Add `crates/plugin-host/src/schedule.rs` with the render pacer and use it in the worker loop
    - Park a Render that is not due (100 ms after the instance's previous `render` start, or `test_render_spacing`); use `recv_timeout` while one is parked and the queue is empty; a newer Render supersedes a parked or queued one with `Skipped{Superseded}`
    - Keep MOR-19 FIFO order for everything else (task 16 changes it after approval)
    - Unit tests with a fake clock for parking, due times and supersession
    - _Requirements: 6.5, 6.6_

- [x] 10. Drive View_Instances from the Runtime
  - [x] 10.1 Implement the pure instance transitions in `crates/plugin-host/src/instance.rs`
    - `InstanceState`, `RenderState`, and the transition table of the design: start on a new Active_View, keep on re-choosing the same view (C-28), `Init` → Render at once, dirty flag while a Render is outstanding, discard `Rendered` with an old Render_Id, fail on `Init`/`Render` errors and `Update` budget errors, never fail on a raising `update`
    - Unit tests for each row of the transition table
    - _Requirements: 5.1, 5.6, 5.7, 5.8, 5.9, 6.1, 6.2, 6.7, 6.10, 8.1, 8.3, 8.7_
  - [x] 10.2 Wire instances into `crates/plugin-host/src/location.rs` and `crates/plugin-host/src/runtime.rs`
    - `decide`, `choose_view`, reload and `close_location` start and end instances; `Shared.live_instance`; per-plugin `pending` map from `Seq` to instance and request kind
    - `observe` handles `Initialised`, `Rendered`, `Updated`, `Skipped` and error Responses; reports `Rendered` and `ViewFailed`; drops results of ended instances silently
    - `ClearFields` on a view change within one plugin; Snapshot otherwise; a failed reload ends the instance and starts none (R8.8)
    - Change `add_child_page`, `collapse`, `set_selection`, `set_filters` and `choose_view` to return `Vec<LocationEvent>`; tag every event with the session and instance
    - A rejected Definition reports no ViewNode, whole or partial, and fails the instance
    - _Requirements: 5.1, 5.4, 5.5, 6.8, 8.1, 8.2, 8.4, 8.5, 8.8, 13.6, 25.1, 25.2, 25.6_
  - [x] 10.3 Write `crates/plugin-host/tests/render.rs` with fixtures under `crates/plugin-host/tests/fixtures/render/`
    - `init` → first ViewNode; a Data change re-renders; a raising `render`, a looping `render`, a looping `update`, and a `render` allocating over 64 MiB each produce one `ViewFailed` with id, address and phase and one error Diagnostic, keep the plugin loaded, and a second fixture plugin still answers `Matches` within 5 seconds
    - Retry by reload starts a new instance with a fresh id and calls `init` again
    - _Requirements: 26.4_
  - [x] 10.4 Property test for render pacing in `crates/plugin-host/src/instance.rs` and `crates/plugin-host/src/schedule.rs`
    - **Property 11: Render pacing keeps the rate and the last change**
    - Drive `RenderState` and the pacer together with a fake clock
    - **Validates: Requirements 6.5, 6.6, 6.10**

- [x] 11. Deliver and route actions
  - [x] 11.1 Add `crates/plugin-host/src/delivery.rs` with `decide` and `Runtime::deliver_action`
    - Checks in the order of R16.9; `Dropped(Stale)` without a Diagnostic; `Err(Protocol)` for a failed instance; size over 4,096 dropped with a warning; `host.open` for a known id → `OpenRequested`; `host.select` → `set_selection` path, `SelectionChanged`, render; `Rejected` → warning; plugin actions → `Update`, or `NoUpdate` with one info Diagnostic per instance (C-5), or `DataWithheld` (C-30)
    - Updates are sent in delivery order and never coalesced (C-40); export `Delivery`, `ActionOutcome`, `DropReason`
    - _Requirements: 7.1, 7.6, 7.7, 7.8, 16.1, 16.2, 16.3, 16.4, 16.5, 16.6, 16.7, 16.9, 16.10, 25.3_
  - [x] 11.2 Write `crates/plugin-host/tests/actions.rs`
    - `host.open` reaches the Caller and sends no `Update`; `host.select` reaches the Caller without unknown ids; a custom action reaches `update` with the current Data; ended instance and older Render_Id are stale with no Diagnostic; 4,097 bytes dropped with a warning; exactly 4,096 bytes delivered
    - _Requirements: 26.5_
  - [x] 11.3 Property test for routing in `crates/plugin-host/src/delivery.rs`
    - **Property 5: Every delivered action has exactly one destination**
    - **Validates: Requirements 16.8, 16.9, 26.13**

- [x] 12. Checkpoint: rendering and actions end to end
  - Run `cargo test -p plugin-host` and `cargo clippy --workspace --all-targets -- -D warnings`; ask the user if questions arise

- [x] 13. Implement scrapers
  - [x] 13.1 Validate scraper declarations in `crates/plugin-host/src/scrape/spec.rs` and `crates/plugin-host/src/contract.rs`
    - Raw access; check `version`, `fields`, `wants`, `run` in that order and report only the first failure (C-43, C-44); unknown keys warn; `ScraperSpec` kept in `ViewSlot` and next to `ViewInfo` in `Shared.views`; no `scrape` key → no Scraper
    - Fixtures and assertions added to `crates/plugin-host/tests/contract.rs`
    - _Requirements: 18.1, 18.2, 18.3, 18.4, 18.5, 18.6_
  - [x] 13.2 Validate scraped fields in `crates/plugin-host/src/scrape/fields.rs`
    - Generic over `Source`; raw access (C-46); rules of R20.3 including integral floats for `time` (C-47); exactly one drop reason per dropped key; `ScrapedValue` keeps integers apart from floats (S11) and converts to `FieldValue` for the Caller
    - _Requirements: 20.2, 20.3, 20.4_
  - [x] 13.3 Property test for field validation in `crates/plugin-host/src/scrape/fields.rs`
    - **Property 7: Field validation is total and sound**
    - **Validates: Requirements 20.2, 20.3, 20.7, 26.12**
  - [x] 13.4 Plan scrape jobs in `crates/plugin-host/src/scrape/job.rs`
    - Candidate order C-19; `add`, `remove`, `rescrape`; `next_batch` returns 1–25 items and never while a batch, Render or Update is outstanding (S6) or after a stop; batches carry `consecutive_failures` and `runs_left` (S8)
    - `apply(report)`: counters, `done`/`total`, `stopped` with `failures` winning a tie (C-51), cache stores and events as effects
    - _Requirements: 19.2, 19.3, 19.7, 19.9, 21.3, 21.4, 21.5, 21.7_
  - [x] 13.5 Property test for batch coverage in `crates/plugin-host/src/scrape/job.rs`
    - **Property 8: Scrape batches cover each candidate at most once**
    - **Validates: Requirements 19.1, 19.2, 19.3, 19.7, 19.9, 19.10**
  - [x] 13.6 Property test for scrape counters in `crates/plugin-host/src/scrape/job.rs`
    - **Property 9: Scrape counters stop exactly at their limits**
    - **Validates: Requirements 21.3, 21.4, 21.5, 21.8**
  - [x] 13.7 Add the scrape cache in `crates/plugin-host/src/scrape/cache.rs`
    - Key (View_Address, `EntryId`, size, modified, version); 50,000 entries; least recently used evicted; failures not stored (C-52); no disk writes
    - _Requirements: 22.1, 22.2, 22.4, 22.5, 22.6_
  - [x] 13.8 Property test for the cache in `crates/plugin-host/src/scrape/cache.rs`
    - **Property 10: The scrape cache is bounded and hits only on stored keys**
    - **Validates: Requirements 22.2, 22.4, 22.8**
  - [x] 13.9 Run batches on the worker in `crates/plugin-host/src/scrape/run.rs`, `crates/plugin-host/src/worker.rs` and `crates/plugin-host/src/bridge.rs`
    - Per item: check `live_instance` (S9), `wants` if unknown under its row (C-20), cache hit written without `run`, `run` under its row with a fresh `CallMeter`, validation, fields table cleared and refilled in place; stop at the batch's failure and run limits
    - `Reply::Scraped` with per-item outcomes; entries that left Data are reported for the cache only (C-48)
    - Bridge: `DataUpdate::Scrape(Option<ScrapeProgress>)`, `DataUpdate::ClearFields`, Snapshot with per-entry fields and `scrape = nil` for views without a Scraper (S12)
    - _Requirements: 19.4, 19.5, 19.6, 19.8, 20.1, 20.5, 20.8, 20.9, 21.1, 21.2, 22.7_
  - [x] 13.10 Drive scrape jobs from `crates/plugin-host/src/location.rs`
    - Start after the first reported ViewNode; feed cache lookups into batches; add, remove and rescrape candidates from pages, child pages, watch events, filters and collapses; send `Scrape` progress to Data; report `Fields` and `ScrapeProgress`; mark the render dirty after each batch; cancel on instance end
    - _Requirements: 19.1, 19.6, 19.7, 20.6, 21.5, 21.6, 22.3_
  - [x] 13.11 Write `crates/plugin-host/tests/scrape.rs` with fixtures under `crates/plugin-host/tests/fixtures/scrape/`
    - No `Scrape` before the first ViewNode report; with a fake Vfs whose `read` takes 15 ms, an `Update` delivered during a batch is served before the next batch starts
    - An undeclared field, a wrong type and a 1,025-byte `text` are dropped with warnings; 1,024 bytes kept
    - A watch event changing one file's modified time causes exactly one further `run`, for that entry; revisiting a scraped folder calls `run` for no unchanged entry
    - Closing the location answers queued batches as cancelled and calls no further `run`
    - 20 consecutive failures stop with `data.scrape.stopped = "failures"`; 19 failures then a success do not; 5,000 `run` calls with a trivial scraper stop with `stopped = "limit"`
    - _Requirements: 26.8_

- [x] 14. Handle Data_Withheld
  - [x] 14.1 Gate instances on Data_Withheld in `crates/plugin-host/src/location.rs`
    - Report `DataWithheld` once per crossing from the call that caused it, with count and cap; send no `Init`, `Render`, `Update` or `Scrape` while it holds; on shrinking report `DataRestored`, send the Snapshot with fields, `Init` if it never completed, then `Render`, and resume scraping after the next ViewNode
    - _Requirements: 25.4, 25.7, 25.8, 25.9_
  - [x] 14.2 Write `crates/plugin-host/tests/withheld.rs`
    - With `test_data_entry_cap` and one entry over the cap, no `Init`, `Render`, `Update` or `Scrape` is sent and the event carries the count and cap; back at the cap, `init` (if needed) then `render` run
    - _Requirements: 26.18_

- [x] 15. Golden test
  - Fixture plugin under `crates/plugin-host/tests/fixtures/golden/` that does not read `data.now`; a fake provider folder with fixed names, sizes and modified times; UTC zone
  - `crates/plugin-host/tests/golden.rs` renders it and compares `print::canonical_json` byte for byte with `crates/plugin-host/tests/golden/<view>.json`, showing a diff on mismatch
  - _Requirements: 26.7_

- [x] 16. Priority scheduling on the worker (approved 2026-11-27)
  - [x] 16.1 Change the pick rule in `crates/plugin-host/src/schedule.rs`
    - Shutdown first, answering every other queued request with `Protocol` before its own reply; one FIFO for Interactive and Control; Background only when that FIFO is empty; a due parked Render joins at its original arrival
    - Update `.kiro/specs/plugin-runtime/requirements.md` R5.9 to point at the approved amendment
    - Before starting, confirm the approval is recorded in the requirements "Amendments to earlier specs" table
    - _Requirements: 1.7, 23.1, 23.2, 23.3, 23.5_
  - [x] 16.2 Property test for scheduling in `crates/plugin-host/src/schedule.rs`
    - **Property 12: The worker never starts Background work while foreground work waits**
    - **Validates: Requirements 23.1, 23.2, 23.4, 23.5, 26.14**

- [x] 17. Checkpoint: everything wired
  - Run `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`; confirm the public API of `plugin-host` names no `mlua` type (`cargo doc -p plugin-host` and a grep of the public signatures); ask the user if questions arise
  - _Requirements: 2.4, 2.6, 2.7_

- [x] 18. Quality gates and story closure
  - On Linux: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, all exiting 0 at the same commit
  - Commit and push, then `node tests/windows/windows-test.mjs test` (no `--trash`; MOR-21 changes no Windows trash code); fall back to `./tests/vm/windows/vm.sh test` only if the `windows` machine is unreachable
  - Report each gate with command, platform, Windows route, commit and exit status; re-run every gate after any later change
  - Tick the MOR-21 story's acceptance criteria that were observed, and link the spec from the story
  - _Requirements: 1.2, 26.15, 26.17, 27.1, 27.2, 27.3, 27.4, 27.5, 27.6_

## PR-13 review round (2026-11-27)

The PR-13 review (comment 911941781, verdict request changes) found eight
blocking defects and a should-fix list. Every item was fixed in this round;
the tasks above are untouched, and this section records the deltas.

- [x] B1: `request_render` after every Data change — `add_page`,
      `apply_event` (both arms), `add_child_page`, `collapse`, `set_filters`
      (`location.rs`). Test: `pr13_findings::a_data_change_schedules_a_render`,
      `a_filter_change_schedules_a_render`.
- [x] B2: `ui.spacer` and `ui.divider` copy a table argument (R9.2), nil and
      missing stay empty (R9.3), no raise for wrong types (R9.8). Test:
      `pr13_findings::spacer_grows_and_divider_accepts_a_table`.
- [x] B3: `action.select` checks its keys by collecting and sorting them, never
      by walking a plugin-chosen index range (R15.4). Test:
      `pr13_findings::action_select_keys_are_checked_without_walking_the_range`.
- [x] B4: `withheld` and `withheld_reported` reset in `open_location` and
      `close_location`. Test: `withheld::a_session_that_starts_over_the_cap_waits_and_the_next_session_is_clean`.
- [x] B5: capping no longer overwrites the instance phase; a Failed_Instance
      stays failed across withheld and restore (R25.8, R8.3). Test:
      `withheld::a_failed_instance_stays_failed_across_withheld_and_restore`.
- [x] B6: `set_filters` returns the `refresh_visible` events (R25.1). Test:
      `withheld::set_filters_reports_withheld_and_restored_events`.
- [x] B7: `ScrapeJob` gained a started state set at the first ViewNode;
      `sync`, `add`, `remove` and `rescrape` no-op before it. Test:
      `scrape::no_scrape_request_before_the_first_view_node_under_a_data_change`
      (verified to fail against the pre-fix code).
- [x] B8: `reload` clears the worker's `WorkerInstance`. Test:
      `pr13_findings::a_late_scrape_for_a_reloaded_instance_is_answered_cancelled`.
- [x] Converter: the inserted `name` column is width 3 (R12.4); nested faults
      name `columns[i]`, `options[i]`, `groups[i]` and `sort.by` exactly
      (R10.6, R12.2); `Vec::with_capacity` is capped by the Element budget;
      `type` obeys the 4,096-byte limit before reaching any path or message;
      an integral float such as `1e300` is reported as written; warning
      reasons are stable identifiers with the variable part in a `detail`
      field, so C-10 deduplication holds between renders. Test:
      `convert::nested_faults_name_their_entry_and_the_type_limit_holds`.
- [x] Actions: `action_size` and `action_to_lua` are iterative, so a
      Caller-built Action of any nesting depth cannot overflow the worker
      stack; a failed `send_update` refuses with `RuntimeError::Protocol`
      instead of reporting a Stale drop; the routing property uses the
      generated action type and asserts no host or rejected action reaches
      `update` (`delivery.rs`). Tests: `delivery`, `actions` (Rejected,
      UnknownEntry, NoUpdate, failed-instance refusal, newer Render_Id,
      4,097-byte warning).
- [x] Instances: exactly one error Diagnostic per Failed_Instance — the
      Worker records it with the traceback where it answers the failing
      request, `fail_instance` records none; late success answers for a failed
      instance are discarded (R8.2, R8.3); a stale `Init` answers cancelled
      without running Lua (R6.8, `live_instance` check); queued Renders
      collapse to the newest per instance (R6.6, `schedule::collapse_renders`);
      a memory breach inside `update` is `Budget { Memory }` (R3.6). Tests:
      `render`, `schedule::only_the_newest_queued_render_survives_per_instance`,
      `pr13_findings::an_init_budget_breach_fails_the_instance`.
- [x] Scrapers: a cache hit neither adds to nor resets the consecutive-failure
      count (R21.3, `ScrapeResult::cached`); `done` and `total` come from the
      same sets an entry leaves with, so `done ≤ total` always (R21.5, R21.8);
      a repeat rescrape cannot queue a candidate twice (R19.10); fields
      settled for an entry without an Entry_Table are kept for the next
      Snapshot (R20.9); the 5,000-`run` cap counts the whole
      Location_Session (R21.4, C-50), test-overridable for `test-hooks`; the
      cache is also bounded by 64 MiB of scraped bytes (C-55). Tests:
      `scrape::fields_settled_while_withheld_reach_the_restored_snapshot`,
      `the_run_limit_counts_the_whole_location_session`, job and cache unit
      tests.
- [x] Tests that were missing: worker parking with the real 100 ms spacing
      (`render::the_worker_parks_a_render_until_the_spacing_passes`); shutdown
      ordering, one Response per Request with `Stopped` last
      (`shutdown::shutdown_answers_every_queued_request_before_its_own_reply`);
      scraper declaration validation with a malformed fixture
      (`scrape::broken_scrape_declarations_skip_only_their_view`); `wants`
      and `run` budget breaches end to end
      (`scrape::wants_and_run_budget_breaches_are_scrape_failures`); the R21.3
      and R21.4 stop diagnostics
      (`scrape::the_failure_stop_is_recorded_once`, `five_thousand_run_calls_stop_with_the_limit`).
- [x] Record: R23's heading no longer says "needs approval" (approved
      2026-11-27); R6.5 and R6.10 say the Worker "starts" `render` calls;
      the stale `InitRequest.session` field, the false `MatchesRequest` doc
      claim, the stale `lib.rs` and `ViewSlot` doc comments, and four unused
      `allow(dead_code)`s are gone; `FieldValue`'s openness is recorded as
      Open question 7.

Two should-fix items were checked and left as they are: the `Notes` table
wording of C-50 already says "per location session", which the code now
matches, and a failed `send_update` cannot be produced through the public API
in a test (no route ends a single live worker), so its refusal path is
covered by review only.

### Second round (comment 912275607)

- [x] The flaky `wants_and_run_budget_breaches_are_scrape_failures` is fixed at
      the cause: the test-visible `wants` and `run` counters now tick after the
      call is answered, next to the warning write, so the counter means "the
      call ran and was answered"; the test also polls for the warning itself
      with the deadline instead of breaking on the counter. A green suite no
      longer depends on scheduling.
- [x] `fmt.date`, `fmt.relative`, `fmt.size` and `fmt.count` reject a float of
      exactly 2^63: `i64::MAX as f64` rounds up to 2^63, so the upper bound is
      now exclusive against the Lua integer range of R17.5. Test:
      `fmt_properties::a_float_at_two_to_the_sixty_third_is_rejected`.
- [x] One `ACTION_SIZE_LIMIT` constant: `delivery.rs` imports the one in
      `convert/action.rs` instead of defining a second.

## Notes

- Every task is required, including all fourteen property tests.
- Each task references the requirements it satisfies; property tests name their design property.
- Task 16’s plugin-runtime R5.9 amendment was approved on 2026-11-27 and implemented. Task 2.2 was checked against MOR-24 and is settled.
- The design's "Requirements feedback" asks to change "send" to "start" in R6.5 and R6.10. Task 9.3 and 10.1 implement the "start" reading.
- Checkpoints stop for review before the next layer builds on the previous one.
- New modules each add one `mod` line to `crates/plugin-host/src/lib.rs` (and, for task 13, to `crates/plugin-host/src/scrape/mod.rs`); those are the only files tasks in one wave may both touch.

## Task Dependency Graph

Tasks in the same wave are independent of each other and touch different files
(apart from the `mod` lines in `lib.rs` and `scrape/mod.rs`). Property tests that share a file sit in
separate waves.

```json
{
  "waves": [
    { "id": 0, "tasks": ["1", "2.1"] },
    { "id": 1, "tasks": ["2.2", "3.1", "3.3", "4.1"] },
    { "id": 2, "tasks": ["3.2", "4.2"] },
    { "id": 3, "tasks": ["3.4", "4.3"] },
    { "id": 4, "tasks": ["5"] },
    { "id": 5, "tasks": ["6.1"] },
    { "id": 6, "tasks": ["6.2"] },
    { "id": 7, "tasks": ["6.3"] },
    { "id": 8, "tasks": ["6.4", "6.5", "7.1", "7.2"] },
    { "id": 9, "tasks": ["6.6", "7.3"] },
    { "id": 10, "tasks": ["6.7", "7.4"] },
    { "id": 11, "tasks": ["6.8", "7.5"] },
    { "id": 12, "tasks": ["6.9", "7.6"] },
    { "id": 13, "tasks": ["6.10"] },
    { "id": 14, "tasks": ["8"] },
    { "id": 15, "tasks": ["9.1"] },
    { "id": 16, "tasks": ["9.2", "10.1"] },
    { "id": 17, "tasks": ["9.3"] },
    { "id": 18, "tasks": ["10.2"] },
    { "id": 19, "tasks": ["10.3", "10.4", "11.1"] },
    { "id": 20, "tasks": ["11.2", "11.3"] },
    { "id": 21, "tasks": ["12"] },
    { "id": 22, "tasks": ["13.1", "13.2", "13.4", "13.7"] },
    { "id": 23, "tasks": ["13.3", "13.5", "13.8"] },
    { "id": 24, "tasks": ["13.6", "13.9"] },
    { "id": 25, "tasks": ["13.10"] },
    { "id": 26, "tasks": ["13.11"] },
    { "id": 27, "tasks": ["14.1"] },
    { "id": 28, "tasks": ["14.2", "15"] },
    { "id": 29, "tasks": ["16.1"] },
    { "id": 30, "tasks": ["16.2"] },
    { "id": 31, "tasks": ["17"] },
    { "id": 32, "tasks": ["18"] }
  ]
}
```
