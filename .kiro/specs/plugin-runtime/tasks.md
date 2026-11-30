# Implementation Plan: Plugin Runtime (MOR-19)

## Overview

This plan implements slices P1 and P2 of `docs/specs/plugin.md` §20 in the
existing `plugin-host` crate, against the approved
[`requirements.md`](requirements.md) (Requirements 1–17, Additions A-1…A-20) and
[`design.md`](design.md) (decisions N1–N23, Properties 1–10). `plugin.md` wins
over all three documents. Its decisions D1–D12 are settled.

- P1: manifest parsing, validation and serialisation, discovery, diagnostics.
- P2: one named worker thread per plugin, the sequence-numbered request
  protocol, the Lua sandbox with a Rust-side restricted `require`, execution
  budgets, reload, shutdown, and the worker panic boundary.

Every task leaves the workspace compiling and `cargo test --workspace` green.
Language: Rust (edition 2024), `mlua` 0.12 with Lua 5.4. Fixtures live under
`crates/plugin-host/tests/fixtures/`; tests copy a fixture into a temporary
directory before changing files or creating links. Tests sort collections before
asserting, except where order is the assertion (ring order, Seq order). No
`unwrap()` / `expect()` on filesystem results, plugin values, or manifest text;
`clippy::unwrap_used` and `clippy::expect_used` are denied outside tests.

Tasks 1–15 plan nothing from the requirements' out-of-scope table: no data
bridge, view registry, view choice, `render` / `update` execution, view
definitions, scrapers, Iced work, plugin-root choice, app wiring, or shipped
plugins.

Tasks 16–34 extend the plan to slices P7 and P8 (Requirements 18–31, Jira MOR-26): the shipped
`default-explorer` and `notes` plugins, the demo fixtures, the golden, scan, boundary, selection,
and performance tests, the README, the property-test evidence, and the acceptance run. Every
task from 16 on leaves the workspace compiling and `cargo test --workspace` green; the
Performance_Check is ignored by default and is built, not run, by that command.

### MOR-19 and MOR-26 acceptance criteria → tasks

| Acceptance criterion | Tasks |
|---|---|
| `.kiro/specs/plugin-runtime/` and `.kiro/steering/plugin-boundary.md` match `plugin.md` | 3, 4.1, 4.2 |
| Manifest unit tests: invalid TOML, missing field, `id` mismatch, bad charset, wrong API major, unknown key (warning only) | 5.1–5.5 |
| Valid, invalid and duplicate plugin: valid loads, others diagnosed, startup completes | 6.1–6.3, 9.2, 9.5, 9.3, 13.7 |
| Sandbox lacks `io`, `os`, `debug`, `coroutine`, `dofile`, `loadfile`, `load` | 10.1, 10.4 |
| `require("../x")`, an absolute path and a C module are refused | 10.3, 10.5 |
| Infinite loop, memory bomb and raising entry script each diagnosed; host and other plugins keep working | 9.4, 9.5, 11.1–11.4 |
| Reload discards module-level state (counter restarts) | 13.1, 13.5 |
| Shutdown joins every plugin thread; no thread left behind | 13.4, 13.6 |
| Property test: valid manifests round-trip | 5.4, 14.1 |
| Property test: arbitrary manifest text never panics the parser | 5.3, 14.2 |
| fmt, clippy and test pass on Linux and on Windows | 15 |
| MOR-26: `default-explorer` package, three views, `matches` returns 1, README | 18.1–18.3 |
| MOR-26: global-name scan of the shipped Lua (defence in depth), `_G` / `_ENV` ban | 19.1–19.4, 22.5 |
| MOR-26: `engine-core` and Discovery / Worker / Sandbox source scan | 23.1, 23.2 |
| MOR-26: `notes` package, `matches` 60 at half `.md` | 20.1, 20.2, 22.4 |
| MOR-26: `notes` scraper (front matter, excerpt, 8 KiB, tag limits) | 21.1–21.7 |
| MOR-26: `cards` view, by-tag grouping, buttons through `update` | 22.1–22.3 |
| MOR-26: demo fixtures, line endings pinned | 16.1, 16.2, 17.1–17.3 |
| MOR-26: golden `ViewNode` JSON for the five shipped documents | 25.1–25.3 |
| MOR-26: boundary test (no default explorer, frame keeps working) | 27.1, 27.2 |
| MOR-26: automatic selection, switcher order, session choice | 28 |
| MOR-26: performance check, 10,000 entries, release-only | 24.1, 24.2, 29.1, 29.2, 34.3 |
| MOR-26: POC acceptance on Linux and Windows | 33.1–33.4 |
| MOR-26: README status, getting started, release limitation | 31.1–31.3, 33.4 |
| MOR-26: property-test evidence | 32.1–32.3 |
| MOR-26: fmt, clippy, and test pass on Linux and Windows | 26, 30, 34.1–34.4 |

## Tasks

- [x] 1. Add runtime dependencies and wiring
  - Add `mlua` (`lua54`, `vendored`), `toml`, `thiserror` to `plugin-host`
  - Add `proptest` as a dev-dependency in `plugin-host`
  - Pin every third-party version once in the workspace and reference it with `workspace = true`
  - `tokio` was deferred and is added by task 2
  - Confirm `cargo check --workspace` passes
  - _Requirements: 15.1_

- [x] 2. Add `tokio` to `plugin-host`
  - In `crates/plugin-host/Cargo.toml` add `tokio = { workspace = true, default-features = false, features = ["sync"] }`, using the workspace pin (1.54); enable no other feature
  - Confirm the dependency list is exactly `engine-core`, `mlua`, `thiserror`, `toml`, `tokio` (all `workspace = true`) plus dev-dependencies, with no `iced`, `view-host`, `app`, `engine-fs-local`, or platform crate (`cargo tree -p plugin-host -e normal`)
  - Confirm `cargo check --workspace` passes and no crate was added to the workspace
  - _Requirements: 15.1, 15.2, 15.7, 5.3_

- [x] 3. Sync the plugin-runtime spec with `plugin.md`
  - [x] 3.1 Rewrite `requirements.md` for the view-area-only model, P1 + P2 scope, Additions A-1…A-20
    - Done and approved before this plan
    - Amended after approval: A-18, A-19, A-20 and the MOR-25 out-of-scope row
    - _Requirements: 1.1, 1.4_
  - [x] 3.2 Rewrite `design.md` covering P1–P6 with later-story ownership, review notes 1–4, A-9 values, decisions N1–N23
    - Done and approved before this plan
    - Amended after approval: worker exit guard (N21), case-exact paths (N22), hung-share deferral (N23)
    - _Requirements: 1.1, 1.4_
  - [x] 3.3 Rewrite `tasks.md` for P1 + P2 only
    - This document; none of the obsolete tasks survive
    - _Requirements: 1.1, 1.4_

- [x] 4. Rewrite the plugin-boundary steering
  - [x] 4.1 Rewrite `.kiro/steering/plugin-boundary.md` to state the `plugin.md` rules for plugin authors
    - Keep the existing `fileMatch` front matter for `plugins/**/*.lua`, `crates/plugin-host/**/*.rs`, and `crates/view-host/**/*.rs` unchanged
    - Cover, with section references to `plugin.md`: package layout and manifest (§5), module shape (§6), id-based data access (§7), templates and token-styled primitives (§10.1), `action.open` and `action.select` as the only host actions (§10.2), API and phase tables (§11), the Sandbox (§12), and the Budgets (§14)
    - Describe only `plugin.md` constructs; point to `plugin.md` instead of restating long tables
    - _Requirements: 1.2, 1.3, 1.4_
  - [x] 4.2 Cross-check the spec and steering against `plugin.md`
    - Search `requirements.md`, `design.md`, `tasks.md`, and `plugin-boundary.md` for superseded constructs (a prefetch declaration in the view table, a session object API, path-taking filesystem calls, list widgets outside the §10 templates, Lua functions attached to widgets, budgets other than §14 and A-9, error variants other than the six of §15, plugins owning or changing the frame) and fix any hit in the steering file; report any hit in the spec documents to the maintainer instead of editing them
    - Confirm D1–D12 are referenced as settled
    - Confirm the Kiro metadata directory stays tracked: `git ls-files` lists the spec, steering, and hook files, and `git check-ignore` reports none of them as ignored
    - _Requirements: 1.1, 1.4, 1.5_

- [x] 5. Model, parse, and serialise the manifest
  - [x] 5.1 Add the error and phase types and the crate lints
    - `error` module: `RuntimeError` with exactly `Manifest { path, reason }`, `Load { plugin, message }`, `Api { plugin, function, message }`, `Budget { plugin, phase, kind }`, `Protocol { plugin, message }`, `Data(#[from] engine_core::EngineError)`; derive `thiserror::Error` with the messages from design "Error Handling", each naming its plugin or path
    - `budget` module (types only for now): `Phase { Load, Matches, Init, Render, Update, ScrapeWants, ScrapeRun }` and `BudgetKind { Instructions, WallClock, Memory }` with `Display` using the Lua-facing names (`load`, `scrape.run`, `wall clock`, …)
    - `lib.rs`: `#![forbid(unsafe_code)]`, `#![deny(missing_docs)]`, `clippy::unwrap_used` / `clippy::expect_used` denied outside `cfg(test)`; module declarations; crate doc comment stating the boundary (no `mlua` type in the public API)
    - Unit tests for each variant's `Display` text
    - _Requirements: 10.1, 10.2, 10.3, 10.4, 10.6, 15.3, 15.4, 15.5_
  - [x] 5.2 Implement `PluginId`, `API_MAJOR`, and the crate-private field validators in `manifest`
    - `PluginId` (no public constructor; `as_str`, `Display`, `Ord` by bytes); `pub const API_MAJOR: &str = "1"`
    - Validators returning a reason string: id (1–64 chars of `a-z 0-9 -`, reason names the value and the broken rule), hand-written SemVer 2.0.0 (N17), `api_version` (ASCII digits, no leading zero), entry syntax (N12: `/`-separated; reject empty, leading `/`, any `\` or `:`, empty / `.` / `..` segments; build the native path with `PathBuf::push` and require every `Component::Normal` and `!is_absolute()`)
    - Unit tests in the module: boundary lengths 64 / 65, uppercase, `_`, SemVer leading zeros, pre-release and build metadata, `"1.0"`, `"01"`, `"2"`, entry cases `../x`, `/x`, `a\b`, `C:x`, `a//b`, `./a`
    - _Requirements: 2.5, 2.8, 2.9, 2.10, 2.11, 15.6_
  - [x] 5.3 Implement `parse_manifest(path, text) -> Result<ParsedManifest, RuntimeError>`
    - Parse into `toml::Table`, extract fields by hand (no `deny_unknown_fields`); required string fields `id`, `name`, `version`, `api_version`, `entry`; optional string `description`; non-empty `name`
    - Fixed check order so the first offending field is reported; missing or non-string field → reason names the field; `api_version` mismatch → reason names the declared major and `API_MAJOR`
    - Invalid TOML → reason "invalid TOML" with the parser message and line:column from the error span, without the source snippet (N16)
    - One `UnknownKey` warning per extra key, sorted by key
    - `Manifest` with private fields and accessors including `entry_path()` built with `std::path`; doc comments on every public item; no panic path for any input
    - _Requirements: 2.1, 2.2, 2.3, 2.4, 2.7, 2.13, 2.14, 11.8_
  - [x] 5.4 Implement `serialize_manifest(&Manifest) -> String`
    - Fields in order `id`, `name`, `version`, `api_version`, `entry`, `description`; values formatted with `toml::Value::String(..).to_string()`; `description` omitted when `None`; infallible
    - _Requirements: 3.1, 3.2, 3.3_
  - [x] 5.5 Write the manifest unit tests in `crates/plugin-host/tests/manifest.rs`
    - Invalid TOML (reason has line:column and does not contain a marker string from the invalid line), each missing required field, non-string field, bad `id` character, `id` too long, empty `name`, non-SemVer `version`, malformed `api_version`, wrong API major (reason names both majors), unsafe `entry`, unknown key accepted with exactly one warning
    - Serialiser examples: with and without `description`, quotes, backslashes, non-ASCII
    - The `id` ≠ directory case is tested through discovery in 6.4 and 9.5
    - _Requirements: 16.1, 2.3, 2.4, 2.5, 2.7, 2.8, 2.9, 2.10, 2.11, 2.13, 3.1_

- [x] 6. Implement discovery
  - [x] 6.1 Implement `discover(roots: &[PathBuf]) -> Discovery`
    - Add the `Diagnostic` record and `Severity { Info, Warning, Error }` to the `diagnostics` module (fields per design "Data Models"; `plugin`, `view`, and `phase` optional)
    - For each caller-supplied root in order: a missing root → info runtime diagnostic naming the path; an unreadable root or `plugin.toml` → runtime diagnostic with the path and the OS error message; each immediate subdirectory with `plugin.toml` is a candidate, others are ignored
    - Parse each manifest; a rejected manifest → runtime diagnostic naming the `plugin.toml` path and the reason; `id` ≠ directory name → rejected with a reason naming both
    - Entry containment stage 2: canonicalise the plugin directory and the entry target, require a regular file whose canonical path `starts_with` the canonical directory (follows symlinks, Windows junctions and reparse points); otherwise reject with a reason naming `entry`
    - `DiscoveredPlugin { manifest, dir, warnings }`; doc comment states the function is blocking and must not run on the UI thread; no hard-coded plugin locations
    - _Requirements: 4.1, 4.2, 4.3, 4.4, 4.5, 4.12, 2.6, 2.12_
  - [x] 6.2 Implement duplicate resolution and ordering
    - A pure, `#[doc(hidden)]` planning function over `(root index, directory name, manifest result)` candidates that keeps the first candidate per id in root order, records one duplicate-id runtime diagnostic naming both `plugin.toml` paths per extra candidate, and sorts the accepted plugins by id in ascending byte order, independent of enumeration order
    - `discover` calls it after scanning
    - _Requirements: 4.7, 4.8_
  - [x] 6.3 Add the discovery fixtures under `crates/plugin-host/tests/fixtures/`
    - `discovery/primary/valid/` (returns `{ views = {} }`), `discovery/primary/invalid-manifest/`, `discovery/primary/id-mismatch/`, `discovery/primary/unknown-key/`, `discovery/primary/duplicate-id/`, and `discovery/secondary/duplicate-id/`
    - Each plugin has a `plugin.toml` and an `init.lua`
    - _Requirements: 16.11, 16.2_
  - [x] 6.4 Write discovery tests in `crates/plugin-host/tests/discovery.rs`
    - Valid, invalid, id-mismatch, unknown-key and duplicate fixtures: accepted ids sorted; runtime diagnostics name the expected paths and reasons; unknown-key warnings returned on the `DiscoveredPlugin`
    - Missing root → info diagnostic; empty root list → no plugins; stray subdirectory without `plugin.toml` → no diagnostic
    - Unreadable `plugin.toml` on Linux (`chmod 000`, skipped when running as root) → diagnostic with the OS message
    - Entry escaping through a link created at test time in a temp copy (`std::os::unix::fs::symlink` on Linux; `symlink_dir` or a `mklink /J` junction on Windows) is rejected
    - _Requirements: 4.2, 4.3, 4.4, 4.5, 4.7, 4.8, 2.6, 2.12, 16.12_

- [x] 7. Implement the diagnostics store
  - [x] 7.1 Add the ring buffer, caps, and store to `diagnostics`
    - `Ring` of capacity 200 (`VecDeque`, `pop_front` when full); `DiagnosticStore` with one ring per known plugin and one runtime ring of the same shape
    - Constructor caps `message` and `traceback` at 4,096 bytes on a UTF-8 character boundary and sets `truncated`
    - Owned snapshot functions (oldest first) returning `Vec<Diagnostic>` with no Lua types; poisoned locks recovered with `PoisonError::into_inner`
    - _Requirements: 11.1, 11.2, 11.5, 11.6, 11.7_
  - [x] 7.2 Write unit tests for the ring and the caps
    - Capacity 200 eviction order; truncation of a multi-byte character across the 4,096-byte boundary; traceback capped by the same rule
    - _Requirements: 11.1, 11.5, 11.6_

- [x] 8. Checkpoint: manifest, discovery, and diagnostics
  - Ensure all tests pass, ask the user if questions arise.

- [x] 9. Implement the worker thread and request protocol
  - [x] 9.1 Add the `protocol` module
    - Public: `Seq` (private `u64`, `get`), `Request { Load, Matches, Init, Render, Update, Scrape(ScrapeBatch), Reload, Shutdown }`, `ScrapeBatch` (private, `empty()`), `Response { plugin, seq, result: Result<Reply, RuntimeError> }`, `#[non_exhaustive] Reply { Loaded, Reloaded, Stopped }`
    - Private: `Envelope { seq, request }`, `RequestClass { Interactive, Background, Control }`, `Queued { arrival, class, envelope }`
    - Doc comments state that payloads of the unit variants are added by later stories
    - _Requirements: 5.4, 15.3, 15.5_
  - [x] 9.2 Add the `Runtime` handle in `runtime`
    - `RuntimeConfig { plugin_roots }`, `PluginInfo`, `LoadStatus { Loading, Loaded, Failed { reason }, Stopped }`, `Responses = tokio::sync::mpsc::UnboundedReceiver<Response>`
    - `Runtime::start`: run `discover`, register a ring per accepted plugin and copy its unknown-key warnings in as warning diagnostics, spawn workers with `std::thread::Builder::new().name(id)` in id order (spawn error → `Failed` plus diagnostic), send `Load` with Seq 1 in id order, then wait on the status `Condvar` until no plugin is `Loading` (N15); every worker exit notifies it through `ExitGuard` (N21)
    - `plugins()` sorted by id; `send()` assigns a strictly increasing per-plugin Seq and never blocks; unknown plugin, stopped, or terminated worker → `RuntimeError::Protocol` naming the plugin, without blocking; `diagnostics(id)`, `runtime_diagnostics()`, `live_workers()`
    - Doc comments mark `start` as blocking and not for the UI thread
    - _Requirements: 4.6, 4.9, 4.10, 4.11, 5.1, 5.2, 5.3, 5.7, 5.10, 5.12, 10.5, 11.7_
  - [x] 9.3 Implement the worker loop in `worker`
    - Create `ExitGuard { plugin, shared }` as the first statement of the worker closure; its `Drop` marks a plugin that is not `Failed` or `Stopped` as `Failed` ("worker panicked outside the request boundary" when `std::thread::panicking()`, else "worker exited unexpectedly"); order: set the status under the status lock and release it, then record the error diagnostic under the diagnostics lock without holding the status lock, then always call `status_changed.notify_all()` with no lock held; locks use `unwrap_or_else(PoisonError::into_inner)`; `Drop` never panics (N21)
    - Block on `rx.recv()` when the local queue is empty; drain `try_recv()` into the local queue tagged with class and arrival index; pick the lowest arrival index (FIFO, N1); handle one request to completion before the next
    - Update status and diagnostics before sending the single `Response` carrying the plugin id and Seq; ignore a send error when `Responses` was dropped
    - `Matches`, `Init`, `Render`, `Update`, `Scrape(_)` → `RuntimeError::Protocol` naming the kind as not supported yet, running no Lua; `Load` when a state is loaded → `Protocol`, state kept (A-10); channel disconnect → drop state and exit
    - `mlua::Lua` and `RegistryKey` stay inside `worker` / `sandbox` on the worker thread
    - _Requirements: 5.1, 5.5, 5.6, 5.8, 5.9, 6.7, 4.10, 5.11_
  - [x] 9.4 Implement the `Load` handler
    - Add `sandbox::build` with `Lua::new_with(STRING | TABLE | MATH | UTF8, LuaOptions::new().catch_rust_panics(false))` (completed in task 10)
    - Repeat entry containment at load time, read the entry file (refuse files over 1 MiB with `RuntimeError::Load` naming the file and the limit, A-19 / N13), load it with chunk name `@<entry>` and `ChunkMode::Text`, require a table result, keep it as a `RegistryKey`; no per-view validation (MOR-20)
    - After canonical containment, compare the canonical path relative to the plugin directory with the `entry` components byte-for-byte; a letter-case mismatch → `RuntimeError::Load` naming both spellings (A-20 / N22)
    - Syntax error, raised error, non-table result, or missing entry → `RuntimeError::Load` naming the cause, error diagnostic with phase `Load` and the Lua traceback where one exists, status `Failed`
    - _Requirements: 6.1, 6.2, 6.3, 6.4, 6.8, 6.9, 6.10_
  - [x] 9.5 Write load and protocol tests in `crates/plugin-host/tests/load.rs`
    - Fixtures `raises`, `syntax-error`, `returns-number`, and `entry-case` (`entry = "Init.lua"`, file `init.lua`) under `tests/fixtures/load/`
    - `#[cfg(windows)]` test: `entry-case` → `RuntimeError::Load` naming both spellings; a fixture whose `init.lua` exceeds 1 MiB is generated at test time in a temp copy → `RuntimeError::Load` naming the limit
    - Discovery acceptance: `Runtime::start` over the `discovery/primary` and `discovery/secondary` roots returns; `valid` is `Loaded`; the invalid and duplicate candidates each have a runtime diagnostic; the unknown-key plugin has a warning diagnostic in its own buffer
    - Each failing entry script → `Load` response with `RuntimeError::Load`, an error diagnostic, status `Failed`; `valid` loaded alongside them still answers requests
    - Unsupported kinds → `Protocol` naming the kind, and the worker answers a following request; Seqs strictly increase per plugin; repeated `Load` → `Protocol`; `start` with no valid plugin returns with an empty list
    - Sort plugin and diagnostic lists before asserting
    - _Requirements: 16.2, 16.5, 16.12, 4.6, 4.10, 5.6, 5.7, 5.8, 5.9, 6.4, 6.7, 6.8, 6.9, 6.10_

- [x] 10. Build the sandbox, host API, and restricted `require`
  - [x] 10.1 Complete `sandbox::build`
    - Open only `STRING | TABLE | MATH | UTF8` (no `PACKAGE`, `COROUTINE`, `IO`, `OS`, `DEBUG`), so no `package` table, `package.path`, `package.cpath`, `package.searchers`, `package.preload`, or `package.loadlib` exists
    - Remove `dofile`, `loadfile`, `load`, `collectgarbage`, `rawset`, `rawget`, `warn` from `_G`; also remove `string.dump` (A-18 / N7)
    - _Requirements: 7.1, 7.2, 7.3, 7.4, 7.6, 7.7_
  - [x] 10.2 Implement `host_api`: `print`, `log`, `host`
    - `print(...)`: `tostring` of each argument joined by `\t`, recorded as an info diagnostic; nothing written to stdout
    - `log.info` / `log.warn` / `log.error`: `tostring(msg)` with severity info / warning / error
    - `host.api_version = "1"`; `host.platform` = `"linux"` / `"windows"` by `cfg!`, `std::env::consts::OS` elsewhere
    - `log` and `host` with locked metatables: indexing a missing key and assigning a field each raise a catchable error naming it; the host never reads `host` back
    - Diagnostics carry the worker's current phase, so entry-script output is tagged `Load`; all identifiers snake_case
    - _Requirements: 7.5, 11.2, 11.3, 11.4, 12.1, 12.2, 12.3, 12.4, 12.5_
  - [x] 10.3 Implement the Rust-side `require`
    - Validate the Module_Name: dot-separated, non-empty segments over `A-Z a-z 0-9 _ -`; failure → catchable error naming the module
    - Per-state cache in the Lua registry (not `_G`); cached value returned without re-running; "loading" mark → catchable cyclic-require error
    - Map segments with `PathBuf::push`, `.lua` on the last; canonicalise and require a regular file under the canonical plugin directory; then compare the canonical relative path with the requested components byte-for-byte and raise a catchable error naming the Module_Name and the on-disk spelling on a letter-case mismatch (A-20 / N22); missing file → "module not found" naming the module; outside or non-regular → error naming the module
    - Refuse a file over 1 MiB with a catchable error naming the Module_Name and the limit, checked from metadata before reading (A-19); load with chunk name `@<relative path>` and `ChunkMode::Text`; pass only the module name to the chunk; run inside the current call; cache `true` for a `nil` result
    - Route the entry script through the same contain/read/load steps
    - _Requirements: 8.1, 8.2, 8.3, 8.4, 8.5, 8.6, 8.7, 8.8, 8.9, 8.10, 7.6, 15.6_
  - [x] 10.4 Write sandbox tests in `crates/plugin-host/tests/sandbox.rs`
    - Fixture `sandbox/sandbox-probe` logs `type(x)` for `io`, `os`, `debug`, `coroutine`, `dofile`, `loadfile`, `load`, `package`, `string.dump`, `collectgarbage`, `rawset`, `rawget`, `warn`, and for `string`, `table`, `math`, `utf8`, `print`, `log`, `host`
    - Assert `nil` for every forbidden name and `table` / `function` for the provided ones; `host.api_version == "1"`; `host.platform` matches the build target; `print` output appears as an info diagnostic tagged `Load`; `host.x = 1`, `host.nope`, and `log.nope()` each raise a catchable error naming the field
    - _Requirements: 16.3, 7.1, 7.2, 7.3, 7.4, 7.5, 7.7, 12.1, 12.2, 12.3, 12.4_
  - [x] 10.5 Write require tests in `crates/plugin-host/tests/require.rs`
    - Fixture `require/require-ok`: `require("views.cards")` twice; the module's counter runs once
    - Fixture `require/require-escape`: `pcall(require, …)` for `"../x"`, an absolute path, a drive-prefixed path, `"lfs"`, `"socket.core"`, and a missing module; each caught, each message names the module
    - Containment through a link to a directory outside the plugin, created at test time in a temp copy (symlink on Linux; `symlink_dir` or a `mklink /J` junction on Windows), is refused
    - Fixture `require/require-case`: `pcall(require, "Views.Cards")` with file `views/cards.lua`; a `#[cfg(windows)]` test asserts the error names both spellings (skipped elsewhere by `cfg`; Linux behaviour is the existing missing-module case)
    - A module over 1 MiB, generated at test time in a temp copy, is refused with a catchable error naming the limit
    - _Requirements: 16.4, 8.1, 8.2, 8.3, 8.4, 8.5, 8.6, 8.7, 8.9, 8.10_

- [x] 11. Enforce execution budgets
  - [x] 11.1 Implement the limit table and `BudgetGuard` in `budget`
    - `PhaseLimits { instructions, wall_clock }`; `PHASE_LIMITS` with only the `Load` row (10,000,000 instructions, 250 ms, A-9 / N9); `MEMORY_LIMIT_BYTES = 64 MiB`; `HOOK_INTERVAL = 10_000`
    - `BudgetGuard::enter(lua, phase)` resets count and start time, installs `every_nth_instruction(HOOK_INTERVAL)`; the hook adds 10,000, checks count and deadline, trips a sticky `Option<BudgetKind>` and returns the budget error on every later firing; `Drop` removes the hook
    - A request whose phase has no row → `RuntimeError::Protocol` without running Lua
    - _Requirements: 9.1, 9.3, 9.4, 9.5, 9.8, 6.6_
  - [x] 11.2 Close the escape routes in the sandbox
    - `set_memory_limit(MEMORY_LIMIT_BYTES)` in `sandbox::build`
    - Wrap `pcall` / `xpcall` so a tripped guard re-raises the budget error, and a caught Lua memory error trips the guard with `BudgetKind::Memory` (N8)
    - _Requirements: 9.2, 9.5, 9.6_
  - [x] 11.3 Run `Load` under the guard and classify outcomes
    - Tripped guard → `RuntimeError::Budget { plugin, phase: Load, kind }` whatever error came back; otherwise walk the `mlua::Error` chain (including `CallbackError` causes): memory error → `Budget { kind: Memory }`, syntax or runtime error → `Load`
    - On breach record an error diagnostic naming the phase and the limit, set `Failed`, drop the state
    - _Requirements: 6.5, 9.5, 9.6, 9.7, 8.8_
  - [x] 11.4 Write budget tests in `crates/plugin-host/tests/budget.rs`
    - Fixtures under `tests/fixtures/budget/`: `infinite-loop`, `pcall-loop`, `memory-bomb`, `require-loop`
    - Each produces `RuntimeError::Budget` with phase `Load` and the expected kind (instructions or wall clock for loops, memory for the bomb) plus an error diagnostic; `raises` (from 9.5) produces a diagnostic in the same run
    - Afterwards the Runtime answers requests and `valid`, loaded alongside them, answers `Reload` with `Ok(Reloaded)`
    - Idle check: wait longer than 250 ms between two `Reload`s of `valid`; both succeed
    - _Requirements: 16.5, 9.1, 9.2, 9.5, 9.6, 9.7, 9.8, 6.5, 8.8_

- [x] 12. Checkpoint: worker, sandbox, and budgets
  - Ensure all tests pass, ask the user if questions arise.

- [x] 13. Implement reload, the panic boundary, and shutdown
  - [x] 13.1 Implement the `Reload` handler in `worker`
    - Drop the current Lua state, build a fresh sandbox, re-run the entry script named by the manifest accepted at discovery (no re-read of `plugin.toml`), under the `Load` budget row
    - Failure → reported as in `Load`, status `Failed`, no previous state kept; the diagnostics ring is untouched
    - _Requirements: 13.1, 13.2, 13.3, 13.4, 13.6, 11.9_
  - [x] 13.2 Add the `test-hooks` feature and the per-request panic boundary
    - Cargo feature `test-hooks` (off by default) and a self dev-dependency `plugin-host = { path = ".", features = ["test-hooks"] }`; `RuntimeConfig::test_hooks` exists only with the feature
    - With feature and flag on, install `__test.panic()` (calls `panic!`) and `__test.thread_name()`; add a test-hooks-only process-wide counter of running worker threads
    - Wrap each request in `catch_unwind(AssertUnwindSafe(..))`; on a panic send `Protocol { message: "worker panicked: <payload>" }` for the in-flight Seq, record an error diagnostic with the phase, set `Failed`, drop the state inside a second `catch_unwind`, exit the thread (N5)
    - With the feature, add `RuntimeConfig::test_faults: BTreeMap<String, TestFault>` and `TestFault { PanicBeforeLoop, ExitBeforeLoop }`; the worker checks it right after creating `ExitGuard` and before the request loop (`PanicBeforeLoop` → `panic!` outside the per-request `catch_unwind`; `ExitBeforeLoop` → return without answering `Load`); neither touches Lua (N21)
    - _Requirements: 5.11, 16.8, 15.4, 4.10_
  - [x] 13.3 Implement `Runtime::reload` with worker respawn
    - For a live worker, same as `send(plugin, Request::Reload)`
    - For a worker that finished after a panic: join the old handle and record the outcome as a diagnostic, spawn a new worker with the same name, send `Reload` with the next Seq (Seq counters survive respawn) (A-17)
    - _Requirements: 13.5, 5.7, 5.11, 5.12_
  - [x] 13.4 Implement shutdown and `Drop`
    - `shutdown(self) -> ShutdownReport`: set every worker's `shutting_down` flag, send `Shutdown` to every live worker, then join all; a joined thread that panicked → `JoinOutcome::Panicked` and a diagnostic; report `live_workers == 0`
    - Worker side: queued non-`Shutdown` requests after the flag is set → `Protocol("runtime is shutting down")` without running Lua (N2); `Shutdown` → send `Ok(Stopped)`, drop state, exit; status `Stopped`
    - A call in flight ends through its budget before the join (bound per design review note 4)
    - `impl Drop for Runtime` performs the same shutdown when `shutdown` was not called; doc comments state the latency bound and that the shell must not call it on the UI thread
    - _Requirements: 14.1, 14.2, 14.3, 14.4, 14.5, 5.12_
  - [x] 13.5 Write reload tests in `crates/plugin-host/tests/reload.rs`
    - Fixture `reload/counter`: a module-level counter incremented at load and logged with `log.info`; it logs 1 after load and 1 again after `Reload`
    - Reload ignores a modified `plugin.toml` in a temp copy; a reload whose entry now raises leaves the plugin `Failed`; another plugin's counter is unaffected; diagnostics from before the reload are still present; `Load` on the loaded `counter` → `Protocol` and the counter is not reset
    - _Requirements: 16.6, 13.1, 13.2, 13.3, 13.4, 13.6, 11.9, 6.7_
  - [x] 13.6 Write shutdown tests in `crates/plugin-host/tests/shutdown.rs` and `crates/plugin-host/tests/shutdown_drop.rs`
    - `shutdown()` returns one `JoinRecord` per spawned worker and `live_workers == 0`; `send` after shutdown of a plugin's worker → `Protocol` without blocking
    - Shutdown while `infinite-loop` is reloading returns after the load budget, not indefinitely
    - In `shutdown_drop.rs` (its own process, so no other test changes the counter): dropping a Runtime without `shutdown` brings the test-hooks worker counter to zero
    - _Requirements: 16.7, 14.1, 14.2, 14.3, 14.4, 14.5, 5.12_
  - [x] 13.7 Write panic and thread-name tests in `crates/plugin-host/tests/panic.rs`
    - Fixture `panic/panic` calls `pcall(__test.panic)` during load and then returns a table; fixture `panic/thread-probe` logs `__test.thread_name()`
    - The panicking plugin's `Load` response has its Seq and `RuntimeError::Protocol`; a panic diagnostic is in its buffer; status `Failed`; a second plugin still answers `Reload` with `Ok(Reloaded)`
    - After replacing `init.lua` in the temp copy, `reload` respawns the worker and answers `Ok(Reloaded)`; `shutdown()` reports every join with `live_workers == 0`
    - `thread-probe` logs its plugin id, which differs from the test thread's name
    - Start cannot hang: temp copies of `valid` under three ids, two faulted (one per `TestFault`); run `Runtime::start` on a helper thread that sends its result over a std channel and wait with `recv_timeout(Duration::from_secs(10))`, so a regression fails instead of hanging; assert `start` returned, both faulted plugins `Failed` with an error diagnostic naming the reason, the unfaulted one `Loaded` and answering `Reload`, no response for the faulted plugins' Load Seq and `Protocol` from a later `send` to them, and `shutdown()` with a join record per worker (`PanicBeforeLoop` → `JoinOutcome::Panicked`) and `live_workers == 0`
    - _Requirements: 16.8, 5.2, 5.10, 5.11, 13.5, 4.10, 14.5_

- [x] 14. Write the property-based tests
  - Use `proptest` with at least 100 cases per property; tag each test `// Feature: plugin-runtime, Property N: <title>`; commit `*.proptest-regressions` files
  - [x] 14.1 Property test for manifest round trip in `crates/plugin-host/tests/properties.rs`
    - **Property 1: Manifest round trip**
    - Generators include optional `description`, quotes, backslashes, non-ASCII `name` / `description`
    - **Validates: Requirements 3.1, 3.2, 3.3, 2.1, 16.9**
  - [x] 14.2 Property test for parser totality in `crates/plugin-host/tests/properties.rs`
    - **Property 2: Parser totality**
    - **Validates: Requirements 2.14, 2.3, 16.10**
  - [ ]* 14.3 Property test for discovery planning in `crates/plugin-host/tests/properties.rs`
    - **Property 3: Discovery planning is ordered and first-wins**
    - Drives the `#[doc(hidden)]` planner from 6.2 with shuffled candidate orders
    - **Validates: Requirements 4.7, 4.8, 4.9, 2.6**
  - [ ]* 14.4 Property test for the path validators in the `sandbox` module's unit tests
    - **Property 4: Path validators never yield an escaping path**
    - Covers the module-name validator and mapping and the manifest `entry` validator
    - **Validates: Requirements 8.1, 8.2, 8.3, 2.11**
  - [ ]* 14.5 Property test for field validation in `crates/plugin-host/tests/properties.rs`
    - **Property 5: Field validation matches the manifest rules**
    - **Validates: Requirements 2.2, 2.4, 2.5, 2.7, 2.8, 2.9, 2.10**
  - [ ]* 14.6 Property test for unknown keys in `crates/plugin-host/tests/properties.rs`
    - **Property 6: Unknown keys only warn**
    - **Validates: Requirements 2.13**
  - [ ]* 14.7 Property test for protocol ordering in `crates/plugin-host/tests/properties.rs`
    - **Property 7: Protocol ordering and one response per request**
    - Exactly 100 cases; each case starts a Runtime over fixture plugins and shuts it down
    - **Validates: Requirements 5.6, 5.7, 5.8, 5.9**
  - [ ]* 14.8 Property test for the diagnostic ring in the `diagnostics` module's unit tests
    - **Property 8: Diagnostic ring keeps the newest 200**
    - **Validates: Requirements 11.1, 11.6**
  - [ ]* 14.9 Property test for message truncation in the `diagnostics` module's unit tests
    - **Property 9: Message truncation is a maximal char-boundary prefix**
    - **Validates: Requirements 11.5**
  - [ ]* 14.10 Property test for Lua output in `crates/plugin-host/tests/properties.rs`
    - **Property 10: Lua output reaches the buffer faithfully**
    - **Validates: Requirements 7.5, 11.3, 11.4**

- [x] 15. Run the quality gates and report observed results
  - Run `cargo fmt --all` (must leave no diff), `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`; fix every failure in code, never by weakening a test or a lint
  - Windows: run all three directly with cargo on the Windows development machine (no VM needed there)
  - Linux: take the result from the `linux` job of `.github/workflows/ci.yml` (which also runs a `windows` job), or from a Linux host; on a Linux host, also run `./tests/vm/windows/vm.sh test` as the strict Windows standard-user check, because the GitHub Windows runner is an administrator
  - Confirm the `plugin-host` public API exposes no `mlua` type, the crate has no `unsafe`, and `cargo tree -p plugin-host -e normal` lists only the allowed dependencies
  - The completion report states each gate's observed result and the platform it ran on, and names any gate not run; nothing is claimed that was not observed
  - _Requirements: 17.1, 17.2, 17.3, 15.1, 15.3, 15.4_

- [ ] 16. Pin line endings and binary files for the demo fixtures and the shipped goldens
  - [ ] 16.1 Extend `.gitattributes` with the final rule order from the design (N28)
    - Keep the existing first rule and its comment unchanged; add `crates/plugin-host/tests/golden/shipped/*.json text eol=lf` directly under it, because `golden/*.json` matches only one directory level
    - Add the demo block in this order: `tests/fixtures/demo/** text eol=lf`, then one `binary` line per binary extension the fixtures use: `tests/fixtures/demo/**/*.png binary`, `tests/fixtures/demo/**/*.pdf binary`, `tests/fixtures/demo/**/*.zip binary` (later lines win, so every `binary` line must follow the text rule)
    - If task 17.1 commits another binary extension, add its `binary` line in 17.1 and keep the order
    - Files changed: `.gitattributes`
    - _Requirements: 23.8, 24.10_
  - [ ] 16.2 Write the portable attribute check in `crates/plugin-host/tests/repo_attributes.rs`
    - Plain Rust: run `git check-attr text eol diff -- <paths>` with `std::process::Command` from the Repository_Root (`CARGO_MANIFEST_DIR/../..`), so it works on Linux and Windows; paths need not exist, so the check does not depend on the fixtures being committed yet
    - If the Repository_Root has no `.git` entry (a source archive), print the reason and return; if `git` cannot be run inside a work tree, fail the test
    - Tests: `golden_shipped_json_is_pinned_to_lf` (a `golden/shipped/*.json` path and an existing `golden/view.json` path both report `text` set and `eol: lf`), `demo_text_fixtures_are_pinned_to_lf` (`.md`, `.txt`, `.rs` paths under `tests/fixtures/demo/`), `demo_binary_fixtures_are_marked_binary` (`.png`, `.pdf`, `.zip` report `text: unset` and `diff: unset`), `binary_rules_follow_the_demo_text_rule` (reads `.gitattributes`, asserts the text-rule line precedes every `binary` line)
    - Sort the parsed attribute lines before asserting
    - _Requirements: 23.8, 24.10_

- [ ] 17. Add the demo fixtures
  - [ ] 17.1 Create the Mixed_Fixture in `tests/fixtures/demo/mixed/`
    - Seven top-level entries: `bundle.zip` (an empty-archive ZIP, 22 bytes), `logo.png` (a 1×1 PNG), `main.rs`, `readme.txt`, `report.pdf` (a minimal `%PDF-1.4` stub), `todo.md`, and the directory `sub/` holding `inner.txt`
    - That is at least one subdirectory and five file types (archive, image, source code, text, PDF), with one `.md` among seven entries, so `notes.cards` scores 0 here
    - Original text only, LF line endings, no native absolute path, no third-party content
    - _Requirements: 23.1, 23.2, 23.5_
  - [ ] 17.2 Create the Notes_Fixture in `tests/fixtures/demo/notes/`
    - Six or more `.md` files and nothing else: at least three with YAML front matter holding a `title` and `tags` (cover an inline list, a block list, and a scalar tag), one with no front matter, and at least two sharing the tag `rust`; add one file whose `title:` is empty so the entry-name fallback is exercised by the goldens
    - Each file stays well under 8 KiB; original text, LF endings, no native absolute path
    - _Requirements: 23.1, 23.3, 23.5_
  - [ ] 17.3 Write `crates/plugin-host/tests/demo_fixtures.rs`
    - Tests: `demo_fixtures_total_under_256_kib` (23.4), `mixed_fixture_has_a_subdirectory_four_types_and_fewer_than_half_markdown` (23.2), `notes_fixture_holds_only_markdown_with_the_required_front_matter` (23.3: at least six `.md`, at least three with `title` and `tags`, one without front matter, two sharing a tag), `demo_fixtures_contain_no_native_absolute_path` (23.5: scans the text files for `/home/`, `/Users/`, and drive-letter paths), `no_ignore_rule_excludes_a_demo_fixture` (23.6: `git check-ignore -q` exits 1 for every fixture file, with the same `.git` guard as 16.2)
    - Walk directories with `std::fs::read_dir`, sort names before asserting, and build paths with `std::path`
    - Constraint carried to tasks 25 and 28: tests that use these fixtures take size and modification time from a Page_Description or do not assert on them (23.7)
    - _Requirements: 23.1, 23.2, 23.3, 23.4, 23.5, 23.6, 23.7_

- [ ] 18. Build the default-explorer package
  - [ ] 18.1 Create the plugin in `plugins/default-explorer/`
    - Files: `plugin.toml` (`id = "default-explorer"`, `entry = "init.lua"`, `api_version = "1"`), `init.lua` (requires the three view modules and returns `{ views = { details, tree, icons } }`), `views/details.lua`, `views/tree.lua`, `views/icons.lua`; delete the placeholder `plugins/default-explorer/.gitkeep`
    - Views `details` / `Details`, `tree` / `Tree`, `icons` / `Icons`; each has `id`, `title`, `icon` (a name from the closed `IconName` set), `matches` returning 1 for every Location, `init`, and `render`; no `update`, no `scrape`
    - `details` renders `ui.table` with the columns `name`, `size`, `kind` (label `Type`), `modified` in that order, with no `type` field reference and no `fmt.*` call; `tree` renders `ui.tree`; `icons` renders `ui.grid`
    - Use only constructs `plugin.md` §10–§11 define: check each property name against `crates/plugin-host/src/convert/elements.rs` and add no API, action type, or manifest key
    - Lua style from the steering: `local` everywhere, four-space indent, snake_case, a one-line comment above every public helper, no metatable tricks
    - _Requirements: 18.1, 18.3, 18.4, 18.5, 18.6, 18.7, 18.8_
  - [ ] 18.2 Write `plugins/default-explorer/README.md`
    - Describe the three Views and state that the plugin uses only the Public_API
    - _Requirements: 18.9_
  - [ ] 18.3 Write `crates/plugin-host/tests/shipped_plugins.rs` for the default explorer
    - Load the plugin from the Repository_Root's `plugins/` through `discover` and `Runtime::start`, the path a third party takes
    - Tests: `default_explorer_manifest_passes_discovery_with_no_diagnostics` (18.2: accepted, no warning, no runtime diagnostic naming it), `default_explorer_declares_the_three_views` (18.3: addresses and titles from `Runtime::views()`), `default_explorer_matches_scores_one_for_every_view` (18.7: scores from the `ViewChoice` as `view_choice.rs::open_and_score` reads them), `details_view_declares_the_four_columns` (18.4: render and read the table columns; the `kind` column labelled `Type`), `details_view_makes_no_fmt_call` (18.8: scan `views/details.lua` for `fmt.`), `tree_and_icons_render_their_templates` (18.5, 18.6), `default_explorer_readme_states_public_api_only` (18.9)
    - _Requirements: 18.2, 18.3, 18.4, 18.5, 18.6, 18.7, 18.8, 18.9_

- [ ] 19. Build the global-name scan for shipped Lua
  - [ ] 19.1 Write the Lua lexer and scope resolver in `crates/plugin-host/tests/lua_scan/mod.rs`
    - Test-support code only: no production file, no new dependency, no new crate; `crates/plugin-host/tests/global_scan.rs` declares it with `mod lua_scan;` and carries one smoke test so the module compiles under `cargo test --workspace`
    - Public surface: `scan(source: &str) -> ScanReport` listing global reads, global writes, and banned identifiers (`_G`, `_ENV`), each with its 1-based line
    - Lexing: skip `--` comments and `--[==[ ]==]` long comments; skip `'` and `"` strings with escapes (`\z`, `\x`, `\u{}`, `\ddd`, backslash-newline) and `[==[ ]==]` long strings; read decimal, exponent, and hex (including hex floats) numbers so `e`, `p`, and hex digits never become identifiers; keep line counts correct across long strings and CRLF
    - Scoping (design "Global scan method"): `local`, `local function` (visible in its own body), function parameters including `...`, implicit `self` of a `:` method, `for` control variables, `repeat ... until` whose condition sees the body's locals, and `do` / `while` / `if` blocks; a `local x = x` initialiser reads the outer name; the head of `a.b.c` or `a:b` is a read, member names are not globals; `function name()` writes a global; a bare field name before `=` in a table constructor is not a read
    - Lua 5.4 forms the design does not list but the lexer needs to stay correct: `goto name` and `::name::` labels are not globals, and `<const>` / `<close>` attributes parse; record this as a lexer addition, not a plugin API
    - _Requirements: 19.3, 19.4, 19.5, 19.8_
  - [ ] 19.2 Add the lexer cases to `crates/plugin-host/tests/global_scan.rs`
    - Tests, each over an in-memory Lua snippet: `comments_and_long_strings_hide_names`, `string_escapes_do_not_end_a_string_early`, `numeric_forms_do_not_leak_identifiers`, `local_names_are_not_globals`, `function_parameters_are_local_to_the_body`, `local_function_is_visible_in_its_own_body`, `local_initialiser_reads_the_outer_name`, `for_control_variables_are_scoped_to_the_loop`, `repeat_until_condition_sees_body_locals`, `shadowing_ends_with_the_block`, `method_and_dotted_function_names_read_the_head_only`, `table_constructor_field_names_are_not_reads`, `global_assignment_is_reported_as_a_write`, `reads_inside_function_bodies_are_collected`, `goto_and_labels_are_not_globals`, `attributes_const_and_close_parse`, `underscore_g_and_env_are_banned_with_line`, `line_numbers_survive_long_strings_and_crlf`
    - `reads_inside_function_bodies_are_collected` is the case that makes 19.4 observable: the global is used only inside a function that never runs at load
    - _Requirements: 19.3, 19.4, 19.5, 19.8_
  - [ ] 19.3 Add the API_Allowlist and its sandbox pin to `crates/plugin-host/tests/global_scan.rs`
    - Allowlist constants: the namespaces of `plugin.md` §11 (`fs`, `ui`, `action`, `fmt`, `log`, `host`), the host-installed `require` and `print`, the base-library names the sandbox keeps (`assert`, `error`, `getmetatable`, `ipairs`, `next`, `pairs`, `pcall`, `rawequal`, `rawlen`, `select`, `setmetatable`, `tonumber`, `tostring`, `type`, `xpcall`, `_VERSION`), and the libraries `string`, `table`, `math`, `utf8`; `_G` and `_ENV` are not in it
    - Tests: `allowlist_names_exist_in_the_sandbox` (a probe plugin written to a `tempfile` directory at test time logs `type(name)` for every Load-phase allowlist name through `Runtime::start`; each is non-nil), `allowlist_excludes_removed_and_banned_names` (none of `dofile`, `loadfile`, `load`, `collectgarbage`, `rawset`, `rawget`, `warn`, `io`, `os`, `debug`, `coroutine`, `package`, `_G`, `_ENV` is allowed; the probe sees `dofile`, `loadfile`, `load`, `collectgarbage`, `rawset`, `rawget`, `warn`, `io`, `os`, `debug`, `coroutine`, and `package` as nil, while `_G` is present but not in the allowlist); the phase-gated namespaces `fs`, `ui`, `action`, `fmt` are pinned to `plugin.md` §11 by the constant only
    - _Requirements: 19.1, 19.4_
  - [ ] 19.4 Add the scan over `plugins/default-explorer/` to `crates/plugin-host/tests/global_scan.rs`
    - Walk the plugin with `std::fs::read_dir` (sorted, `std::path`), scan every `.lua` file, and fail naming the file, the global, and the line
    - Tests: `default_explorer_reads_only_allowlisted_globals` (19.2, 19.3; asserts that `init.lua` and the three view modules were scanned so an empty directory cannot pass), `default_explorer_assigns_no_global` (19.5), `default_explorer_names_neither_g_nor_env` (19.8), `a_global_outside_the_allowlist_is_reported_with_file_and_line` (19.3: an in-memory source through the same reporting function proves the message format)
    - _Requirements: 19.2, 19.3, 19.4, 19.5, 19.8_

- [ ] 20. Build the notes package and its `matches`
  - [ ] 20.1 Create `plugins/notes/` with the manifest, entry script, and the `cards` view's `matches`
    - Files: `plugin.toml` (`id = "notes"`), `init.lua` (returns `{ views = { cards } }`), `views/cards.lua` with `id = "cards"`, `title = "Notes"`, `icon = "note"`, `matches`, `init`, and a minimal `render` (one `ui.grid` showing the entry name) so the view registers; tasks 21.1 and 22.1 extend this file
    - `matches` returns 60 when `#ctx.sample > 0` and `md * 2 >= #ctx.sample` (entries with `ext == "md"`), else 0, and makes no `fs` call
    - _Requirements: 20.1, 20.3, 20.4, 20.5, 20.6_
  - [ ] 20.2 Write the notes test support, the manifest and `matches` examples, and Property 11
    - Create `crates/plugin-host/tests/notes_support/mod.rs` (a directory with `mod.rs`, so Cargo does not treat it as a test target): start a `Runtime` over the Repository_Root's `plugins/notes`, build a `FakePlatform` from fixture bytes, and read scores and scraped fields back the way `view_choice.rs` and `scrape.rs` do
    - Create `crates/plugin-host/tests/notes_examples.rs` with `notes_manifest_passes_discovery_with_no_diagnostics` (20.2), `notes_declares_one_view_cards_titled_notes` (20.3), `matches_scores_60_at_exactly_half_markdown` (20.4), `matches_scores_0_below_half_markdown` (20.5), `matches_scores_0_for_an_empty_sample` (20.6)
    - Create `crates/plugin-host/tests/notes_plugin.rs` with the property test below, at least 100 cases, tagged `// Feature: plugin-runtime, Property 11: Notes matches is a half-md threshold`; commit any `*.proptest-regressions` file
    - **Property 11: Notes matches is a half-md threshold** (`notes_matches_is_a_half_md_threshold`)
    - **Validates: Requirements 20.7, 20.4, 20.5, 20.6**
    - _Requirements: 20.2, 20.3, 20.4, 20.5, 20.6_

- [ ] 21. Build the notes scraper
  - [ ] 21.1 Write the scraper and `plugins/notes/views/front_matter.lua`
    - `front_matter.lua` is a pure module loaded with `require("views.front_matter")`; `cards.lua` gains `scrape = { version, fields = { title = "text", tags = "list", excerpt = "text" }, wants, run }` (check the declaration shape against `crates/plugin-host/src/scrape/spec.rs`)
    - `wants` returns true only for file entries whose `ext` is `md` and makes no `fs` call; `run` reads the first 8,192 bytes with `fs.read(entry.id, { max_bytes = 8192 })` and returns `nil` on `nil, err`
    - Parse per the design algorithm: drop one leading BOM, drop an incomplete trailing UTF-8 sequence, split on LF or CRLF without keeping CR, read front matter only when a closing `---` line is inside the read, accept `tags` as inline list, block list, or scalar, omit an empty `title`, drop empty and over-1,024-byte tags and keep the first 32, build the `excerpt` from the first paragraph with heading markers removed and cut at 1,024 bytes on a character boundary; never raise
    - Uses only `string`, `utf8`, `fs.read`, and `log.*`
    - _Requirements: 21.1, 21.2, 21.3, 21.4, 21.5, 21.6, 21.7, 21.8, 21.9, 21.10, 21.11, 21.12_
  - [ ] 21.2 Add the scraper examples to `crates/plugin-host/tests/notes_examples.rs`
    - Tests: `scraper_declares_title_tags_excerpt_and_a_version` (21.1), `wants_accepts_only_markdown_files_and_makes_no_fs_call` (21.2), `run_reads_at_most_8_kib` (21.3: a 20 KiB file with a sentinel after byte 8,192 that must not appear), `front_matter_title_and_tags_in_three_spellings` (21.4, 21.5), `crlf_and_bom_are_tolerated` (21.4), `empty_title_omits_the_field` (21.6), `excerpt_is_the_first_paragraph_without_heading_markers` (21.7), `unclosed_front_matter_is_treated_as_body` (21.8), `incomplete_utf8_tail_is_dropped` (21.9), `malformed_or_empty_input_returns_partial_or_nil` (21.10), `a_read_error_returns_nil_without_raising` (21.11), `oversize_tags_are_dropped_and_the_first_32_kept` (21.12)
    - _Requirements: 21.1, 21.2, 21.3, 21.4, 21.5, 21.6, 21.7, 21.8, 21.9, 21.10, 21.11, 21.12_
  - [ ] 21.3 Property test for scraper robustness in `crates/plugin-host/tests/notes_plugin.rs`
    - **Property 12: Notes scraper never raises and conforms to its field types** (`scraper_never_raises_and_conforms_to_field_types`)
    - Generators: arbitrary bytes, invalid UTF-8, truncated multi-byte tails, CRLF, a leading BOM, absent or malformed front matter
    - **Validates: Requirements 21.13, 21.9, 21.10, 21.11**
  - [ ] 21.4 Property test for tag spellings in `crates/plugin-host/tests/notes_plugin.rs`
    - **Property 13: Tag spellings are equivalent** (`tag_spellings_are_equivalent`)
    - **Validates: Requirements 21.14, 21.5**
  - [ ] 21.5 Property test for line endings and BOM in `crates/plugin-host/tests/notes_plugin.rs`
    - **Property 14: CRLF and BOM do not change the fields** (`crlf_and_bom_do_not_change_the_fields`)
    - Input of at most 4 KiB with no CR and no leading BOM
    - **Validates: Requirements 21.15, 21.4, 21.7**
  - [ ] 21.6 Property test for the tag filter in `crates/plugin-host/tests/notes_plugin.rs`
    - **Property 15: Tag list is filtered, not truncated, and capped at 32** (`tag_list_is_filtered_not_truncated_and_capped`)
    - Tags of 0 to 1,100 bytes, 0 to 40 tags
    - **Validates: Requirements 21.16, 21.12**
  - [ ] 21.7 Property test for the title invariant in `crates/plugin-host/tests/notes_plugin.rs`
    - **Property 16: Title is present only when non-empty** (`title_is_present_only_when_non_empty`)
    - **Validates: Requirements 21.17, 21.6**

- [ ] 22. Build the notes cards view
  - [ ] 22.1 Complete `plugins/notes/views/cards.lua` with `render`, `update`, and the by-tag grouping
    - `init` returns `{ group = "tag" }`; `render` returns a `ui.column` of a `ui.row` holding two `ui.button`s, `by tag` and `no grouping` (the active one `primary`, the other `secondary`), above one `ui.grid` showing `title`, `excerpt`, and `tags`
    - The buttons carry plain actions such as `{ type = "group", by = "tag" }`, routed to `update`, which sets `state.group = action.by` and returns it; `action.open` and `action.select` are the only host actions used
    - By-tag: each entry with a non-empty tag joins exactly one group, that of its first tag in ascending byte order, with the exact tag text as group `id` and `title`; groups are listed in ascending byte order; untagged entries are in no group; the `groups` list is always passed in this state, empty until a tag is known; the no-grouping state passes no `groups` property
    - Tokens only: no literal colour or pixel size; verify property names against `crates/plugin-host/src/convert/elements.rs` and add no API, primitive, or action type
    - _Requirements: 22.1, 22.2, 22.3, 22.4, 22.5, 22.6, 22.7, 22.8, 22.9, 22.10, 22.11, 22.12_
  - [ ] 22.2 Add the cards examples to `crates/plugin-host/tests/notes_examples.rs`
    - Tests: `cards_open_grouped_by_tag_with_the_by_tag_button_primary` (22.2, 22.3), `pressing_no_grouping_rerenders_without_a_groups_property` (22.5: deliver the button's action with `Runtime::deliver_action`, `delivery.rs`), `pressing_by_tag_returns_to_grouped_cards` (22.4), `the_grouping_choice_survives_scrape_batches` (22.6), `cards_without_fields_show_in_other_until_scraped` (22.9), `rust_and_rust_form_two_groups` (22.11), `a_tag_spelled_other_is_an_ordinary_group` (22.12), `cards_use_no_host_action_but_open_and_select` (22.7: scan `views/cards.lua` for `action.` calls), `cards_name_no_literal_colour_or_pixel_size` (22.8: scan the source for hex colours and pixel sizes)
    - _Requirements: 22.1, 22.2, 22.3, 22.4, 22.5, 22.6, 22.7, 22.8, 22.9, 22.11, 22.12_
  - [ ] 22.3 Property test for the by-tag partition in `crates/plugin-host/tests/notes_plugin.rs`
    - **Property 17: By-tag grouping partitions the tagged entries** (`by_tag_grouping_partitions_the_tagged_entries`)
    - Render the view for generated entries with tag lists, then pass the `groups` through `view_model::group::resolve` (`plugin-host` already depends on `view-model`) and check each tagged entry is in exactly one group, untagged entries fall into the trailing `Other` group, and group ids ascend in byte order
    - **Validates: Requirements 22.13, 22.10, 22.11, 22.12**
  - [ ] 22.4 Write `plugins/notes/README.md`
    - Describe the `cards` View, the front matter it reads (`title`, `tags`), and the 8 KiB read limit
    - Add `notes_readme_describes_the_view_the_front_matter_and_the_read_limit` to `crates/plugin-host/tests/shipped_plugins.rs`
    - _Requirements: 20.8_
  - [ ] 22.5 Extend the global scan to `plugins/notes/` in `crates/plugin-host/tests/global_scan.rs`
    - Tests: `notes_reads_only_allowlisted_globals`, `notes_assigns_no_global`, `notes_names_neither_g_nor_env`, using the scanner and allowlist from 19.1 and 19.3; assert `init.lua`, `views/cards.lua`, and `views/front_matter.lua` were scanned
    - _Requirements: 19.6, 19.8_

- [ ] 23. Write the Boundary_Scan_Test in `crates/engine-core/tests/boundary_scan.rs`
  - [ ] 23.1 Scan `crates/engine-core/src/` for plugin ids and content-type terms
    - Standard library only (no new `engine-core` dependency); find the Repository_Root from `CARGO_MANIFEST_DIR`; walk `src/` with `std::fs::read_dir`, sorted; skip `#[cfg(test)]` modules and do not scan `crates/engine-core/tests/` or any manifest
    - Fail on a whole-word, ASCII-case-insensitive match of `default-explorer`, `notes`, `front_matter`, `markdown`, or `tag`, naming file and line
    - Tests: `engine_core_src_names_no_plugin_id_or_content_term`, `the_scan_ignores_cfg_test_modules` (synthetic text), `the_scan_matches_whole_words_only_and_ignores_case` (synthetic text: `Tag` matches, `stage` does not)
    - _Requirements: 28.4_
  - [ ] 23.2 Scan the Discovery, Worker, and Sandbox sources for `default-explorer`
    - Scan `crates/plugin-host/src/discovery.rs`, `worker.rs`, and `sandbox.rs`, ignoring `#[cfg(test)]` modules, and fail naming file and line when the text `default-explorer` appears
    - Test: `discovery_worker_and_sandbox_do_not_name_default_explorer`
    - _Requirements: 19.7, 19.9, 28.4_

- [ ] 24. Add the `iced_test` dev-dependency to the app (design N25)
  - [ ] 24.1 Add `iced_test.workspace = true` to `[dev-dependencies]` in `crates/app/Cargo.toml`
    - Design N25 records this as accepted: a test-only dev-dependency for the `morph` package, added for the Performance_Check in task 29; it ships no code and adds no crate to the workspace. Requirement 31.6 restricts the shipped plugins and the Demo_Fixtures, not the test harness, and the maintainer accepted that reading when N25 was resolved
    - Do not edit the workspace `Cargo.toml`: it already pins `iced_test = "0.14.0"` and `view-host` already uses it. crates.io lists 0.14.0 as the newest `iced_test` release, matching `iced = "0.14.0"`; re-check crates.io when the task runs and use no version copied from memory
    - Files changed: `crates/app/Cargo.toml`, `Cargo.lock`
    - _Requirements: 26.4, 31.6_
  - [ ] 24.2 Prove the dependency is dev-only and builds
    - Run `cargo check -p morph --tests`; `cargo tree -p morph -e normal -i iced_test` lists nothing; `cargo tree -p morph -e dev -i iced_test` lists `morph`; `git diff --stat` shows only `crates/app/Cargo.toml` and `Cargo.lock`
    - Run `cargo test -p morph --test e2e` and confirm the existing e2e tests still pass
    - First consumer: `crates/app/tests/shipped_performance.rs` (task 29.2); record the command outputs in the completion report (task 33.1)
    - _Requirements: 26.4, 31.6_

- [ ] 25. Build the shipped-view goldens
  - [ ] 25.1 Add the golden harness in `crates/plugin-host/tests/golden_support/mod.rs` and wire it into `crates/plugin-host/tests/golden.rs`
    - Keep the existing fixture test in `golden.rs` unchanged; add `mod golden_support;` and `mod support;` (as `scrape.rs` does), and keep the helpers in `golden_support/` so the file stays small
    - `PageDescription`: a list of records (name, kind, size, modification time in milliseconds) that builds the `DirectoryPage` fed to `Runtime::add_page`, as `golden.rs::entry` does today; sizes and times come from it, never from a directory listing
    - Fixture `Vfs`: a `FakePlatform` (`engine_fs_local::testing`) built from the committed bytes of a `tests/fixtures/demo/<folder>` directory with `.file(path, bytes)`, so `fs.read` returns the committed bytes; wrap it with `support::Harness::fake` and pass `harness.access` as `RuntimeConfig::fs`
    - Name check: `assert_names_match_folder(description, folder)` lists the folder, sorts the names, and compares only names (not sizes or times)
    - Compare and update: `check_golden(name, node)` writes the file when `MORPH_UPDATE_GOLDEN` is set (LF endings) and otherwise compares `plugin_host::print::canonical_json` output with the committed file after normalising only a CRLF checkout; on a difference it fails naming the first differing path, derived from the key nesting of the canonical printer's indentation, with no new dependency
    - Self-tests in `golden_support`: `a_difference_names_the_changed_node_path` (24.4), `the_update_switch_writes_instead_of_comparing` (24.7, with the switch passed as a parameter and a `tempfile` target)
    - _Requirements: 24.1, 24.2, 24.4, 24.5, 24.7, 24.11_
  - [ ] 25.2 Add the three default-explorer goldens to `crates/plugin-host/tests/golden.rs`
    - Page_Description `MIXED_PAGE`: the seven entries of task 17.1, with sizes and times written in the test
    - Tests: `mixed_page_description_names_match_the_fixture_folder` (24.11), `shipped_default_explorer_details_matches_golden`, `shipped_default_explorer_tree_matches_golden`, `shipped_default_explorer_icons_matches_golden`; select `tree` and `icons` with `Runtime::choose_view` and wait for the `LocationEvent::Rendered` of that view, as the existing test waits
    - Expected files in `crates/plugin-host/tests/golden/shipped/`: `default-explorer-details.json`, `default-explorer-tree.json`, `default-explorer-icons.json`; create them by setting `MORPH_UPDATE_GOLDEN` in the environment (`$env:MORPH_UPDATE_GOLDEN=1` in PowerShell, `MORPH_UPDATE_GOLDEN=1` in a POSIX shell) and running `cargo test -p plugin-host --test golden`, then read the diff and confirm it holds no native path and no machine-dependent time before committing
    - _Requirements: 24.1, 24.2, 24.5, 24.6, 24.8, 24.9, 24.11_
  - [ ] 25.3 Add the two notes goldens to `crates/plugin-host/tests/golden.rs`
    - Page_Description `NOTES_PAGE`: the entries of task 17.2; the `FakePlatform` serves the committed bytes so the scraper reads real front matter; wait for the scraper to finish (the `test_worker_stats(&plugin).run` count `scrape.rs` uses) before taking the last `Rendered` node
    - Tests: `notes_page_description_names_match_the_fixture_folder` (24.11), `shipped_notes_cards_by_tag_matches_golden`, `shipped_notes_cards_no_grouping_matches_golden` (reached by delivering the `no grouping` button's action with `Runtime::deliver_action`), `by_tag_golden_groups_are_sorted_and_partition_the_tagged_entries` (24.3: structural check on the node), `shipped_golden_directory_holds_exactly_the_five_files` (24.9: sorted names)
    - Expected files: `notes-cards-by-tag.json` and `notes-cards-no-grouping.json` in `crates/plugin-host/tests/golden/shipped/`, created and reviewed as in 25.2
    - _Requirements: 24.1, 24.2, 24.3, 24.5, 24.6, 24.8, 24.9, 24.11_

- [ ] 26. Checkpoint - shipped plugins, fixtures, scans, and goldens
  - Ensure all tests pass, ask the user if questions arise.

- [ ] 27. Add the boundary test over the app wiring
  - [ ] 27.1 Add the demo support to the e2e harness
    - Create `crates/app/tests/e2e/support/demo.rs` and add `pub mod demo;` to `crates/app/tests/e2e/support/mod.rs`: `demo_platform()` builds a `FakePlatform` from the committed bytes of `tests/fixtures/demo/mixed` and `tests/fixtures/demo/notes` under `home/` (sorted, `std::path`), `repo_plugins()` returns the Repository_Root's `plugins/` from `CARGO_MANIFEST_DIR`, and `copy_dir` copies a plugin into a `tempfile` directory
    - Pass `repo_plugins()` as the explicit plugin root, so the tests do not depend on the `debug_assertions` search path of `config.rs`
    - _Requirements: 25.5, 27.7_
  - [ ] 27.2 Write `crates/app/tests/e2e/boundary.rs` and declare it in `crates/app/tests/e2e/main.rs`
    - Roots go through `HeadlessDriver::with_plugins` / `over_platform`, which set `Startup.plugin_dirs`, the override `plugin_directories` honours; only the roots differ from the product wiring, and the repository's `plugins/default-explorer/` is never touched: the test copies `plugins/notes` into a temporary directory
    - Tests: `without_the_default_explorer_the_mixed_fixture_shows_no_views` (25.1: view area `ActiveView::NoViews`, set in `crates/app/src/update/views.rs`), `an_empty_plugin_root_shows_no_views_in_every_location` (25.2), `the_frame_keeps_working_while_no_views_are_available` (25.3: path bar, places, toolbar, and status bar through the helpers `navigation_rules.rs` and `scenario_navigation.rs` use), `navigation_completes_while_no_views_are_available` (25.4: navigate, Back, Forward, Up; assert `state.location`), `the_boundary_test_leaves_the_repository_plugins_in_place` (25.6)
    - Do not assert on modification times (23.7)
    - _Requirements: 25.1, 25.2, 25.3, 25.4, 25.5, 25.6_

- [ ] 28. Test automatic view selection, switcher order, and session choice with the shipped plugins
  - Write `crates/app/tests/e2e/selection.rs` and declare it in `crates/app/tests/e2e/main.rs`; boot `HeadlessDriver::over_platform(demo_platform(), vec![repo_plugins()])` so the Runtime loads both shipped plugins and no stand-in
  - Code exercised: `crates/plugin-host/src/choice.rs` (`choose`, score descending then `ViewAddress` ascending) and `crates/plugin-host/src/location.rs` (`choose_view`, `choice_for`, and the per-Location `memory` map)
  - Already covered, not repeated: the switcher order and a remembered view with the two-views fixture (`crates/app/tests/e2e/views.rs`), the address tie-break with fixture plugins (`crates/plugin-host/tests/view_choice.rs`), and the choice properties in `choice.rs` unit tests. This task adds only the shipped-plugin cases and the cross-Location case
  - Tests: `the_notes_fixture_selects_notes_cards` (27.1), `the_mixed_fixture_selects_details` (27.2), `the_switcher_lists_cards_then_details_icons_tree_for_the_notes_fixture` (27.3), `a_chosen_view_is_remembered_after_leaving_and_returning` (27.4, 27.5), `a_choice_in_one_location_leaves_other_locations_unchanged` (27.6), `selection_runs_on_the_shipped_plugins` (27.7: the loaded plugin ids are exactly `default-explorer` and `notes` from `plugins/`)
  - _Requirements: 27.1, 27.2, 27.3, 27.4, 27.5, 27.6, 27.7_

- [ ] 29. Write the release-only Performance_Check in `crates/app/tests/shipped_performance.rs`
  - [ ] 29.1 Build the harness and measure first content time
    - Reuse the e2e driver without a new accessor or hook: `#[allow(dead_code, reason = "the e2e support module is shared")] #[path = "e2e/support/mod.rs"] mod support;`, which keeps the module at the crate root so `crate::support` paths still resolve; if the target is not auto-discovered next to the explicit `[[test]] e2e` entry, add a `[[test]]` entry for `shipped_performance` to `crates/app/Cargo.toml` and change no dependency
    - Large_Fixture: a `FakePlatform` with 10,000 files generated in memory (`FakePlatform::builder().files(dir, names)`), no file on disk, no committed entry, no assertion on entry order
    - `first_content_10000_under_100ms_budget`: open the Large_Fixture with `default-explorer.details`, with the default render spacing; record the `Instant` when the driver feeds back the app's first `Reply::Listed` message (`Msg::Reply(Reply::Listed { .. })` from `crates/app/src/message.rs`; drive `next_message`/`receive` directly rather than `wait_until`), then poll until `AppState::template` is `Some` and `display().entry_ids` is non-empty, and compare the elapsed time with the 100 ms budget of `view.md` §8.1; do not measure from the call that opens the Location, which would include the listing latency
    - A shared `report(name, value, unit, budget)` prints the value, unit, budget, build profile (`cfg!(debug_assertions)`), and `std::env::consts::OS`, and fails with the measured value and the budget listed; the budget is never changed
    - `#[ignore = "release-only performance budget: cargo test --release -p morph --test shipped_performance -- --ignored"]`; the module docs give the same literal command and never the bare `cargo test --release -- --ignored`
    - _Requirements: 26.1, 26.2, 26.3, 26.5, 26.6, 26.8, 26.9, 31.4_
  - [ ] 29.2 Measure scroll frame time on the shipped `details` definition
    - `scroll_frame_10000_details_under_16ms_budget`: obtain the `default-explorer.details` `ViewNode` by rendering the shipped plugin through the Runtime as `golden.rs` does, then `view_host::template::config_from(&node)`, an `EntryStore` of 10,000 entries from `FixtureStore`, and `TemplateState::create`; draw one frame per scroll offset with the procedure of `scroll_frame_10000_under_budget` in `crates/view-host/tests/template_performance.rs` (`Assets::load`, `iced_test` headless renderer, `user_interface`); do not use the private `TemplateSpec` and do not use that test's synthetic table
    - Same `#[ignore]` reason and `report` helper as 29.1; compare with the 16 ms budget of `view.md` §8.1
    - `cargo test --workspace --no-run` must compile this target; the measured values are recorded only when task 34.3 runs it
    - _Requirements: 26.2, 26.4, 26.5, 26.6, 26.9, 31.4_

- [ ] 30. Checkpoint - boundary, selection, and performance targets
  - Ensure all tests pass, ask the user if questions arise.

- [ ] 31. Update the root README
  - [ ] 31.1 Update "Project status" and "Getting started" in `README.md`
    - "Project status": what the app does now, the two shipped plugins, and the platforms on which it was observed; until task 33.4 records an observation, write each capability as planned, and never claim an unobserved one
    - "Getting started": prerequisites, build and launch commands for Linux and Windows, and `cargo run -p morph` (debug profile) as the launch command for the shipped plugins; the scoped release command `cargo test --release -p morph --test shipped_performance -- --ignored` for the Performance_Check
    - State that the timeline plugin, the demo video, the GitHub mirror, and the submission write-up are not part of this change
    - _Requirements: 29.1, 29.2, 29.3, 29.4, 31.4_
  - [ ] 31.2 Add links and the known limitation to `README.md`
    - Link `plugins/default-explorer/README.md`, `plugins/notes/README.md`, and `docs/specs/plugin.md`
    - Known limitation: release builds (`cargo build --release -p morph`) and `make package` contain no shipped plugins, because the repository `plugins/` path is searched in debug builds only and the package holds only the binary; such a build finds them only when a `plugins/` directory sits beside the executable; a copy step is not part of this change
    - _Requirements: 29.5, 29.7_
  - [ ] 31.3 Write `crates/plugin-host/tests/readme_claims.rs`
    - Tests: `readme_links_the_plugin_readmes_and_the_plugin_spec` (29.5), `readme_lists_the_release_and_package_limitation` (29.7: mentions `cargo build --release -p morph` and `make package`), `readme_gives_the_scoped_performance_command` (31.4: contains the literal command, never the bare `cargo test --release -- --ignored`), `performance_test_docs_give_the_scoped_command` (31.4, 26.9: scans `crates/app/tests/shipped_performance.rs` for the literal command in the module docs and the `#[ignore]` reason, and for the absence of the bare form)
    - _Requirements: 29.5, 29.7, 31.4, 26.9_

- [ ] 32. Record the property-test evidence
  - [ ] 32.1 Write `docs/references/property-test-evidence.md`
    - Inspect the committed `proptest-regressions` files (for example `crates/view-model/proptest-regressions/group.txt`, `crates/plugin-host/proptest-regressions/scrape/job.txt`, `crates/plugin-host/proptest-regressions/delivery.txt`), `git log`, and spec notes for MOR-17 to MOR-25
    - For the named case give: the test's file and name, the shrunk failing input `proptest` printed, the defect, the fixing commit, the unit tests that existed then, and which evidence source confirmed it (regression file, commit history, spec notes, or a replay in a temporary `git worktree` at the pre-fix commit, leaving the main working tree untouched)
    - List each candidate whose evidence cannot be confirmed as unconfirmed and do not use it as the named case; if no case is confirmed, state that none was found
    - _Requirements: 30.1, 30.2, 30.3, 30.4_
  - [ ] 32.2 List the evidence file in `docs/references/README.md` and link it from `AGENTS.md`
    - Add one entry to `docs/references/README.md` and one bullet to the "References" section of `AGENTS.md`, in the existing style
    - _Requirements: 30.5_
  - [ ] 32.3 Add the listing check to `crates/plugin-host/tests/readme_claims.rs`
    - Test: `evidence_file_is_listed_in_references_readme_and_agents` (30.5): the file exists, `docs/references/README.md` names it, and `AGENTS.md` links it
    - _Requirements: 30.5_

- [ ] 33. Run the POC acceptance and start the completion report
  - [ ] 33.1 Create `docs/references/mor-26-completion-report.md`
    - Sections: the Acceptance_Run steps of requirement 28 (one row per step, platform and date columns), the gates of requirement 31, the Performance_Check values with the machine that produced them, the property-test evidence file name, the task 24.2 command outputs, and the N25 decision
    - Fill each row with the observed result, or write `not observed` when the step was not run; never write an expected result; list the report in `docs/references/README.md`
    - _Requirements: 28.14, 28.15, 26.7, 30.1, 31.5_
  - [ ] 33.2 Run the automated Acceptance_Run parts on both platforms
    - Windows: run directly with cargo (`cargo test -p plugin-host --test global_scan --test golden --test shipped_plugins --test demo_fixtures --test repo_attributes`, `cargo test -p engine-core --test boundary_scan`, `cargo test -p morph --test e2e -- boundary:: selection::`); Linux: the same commands, as task 15 did (WSL2 or the CI `linux` job)
    - Run `node tests/windows/windows-test.mjs test --trash` only if the change touches `engine-platform-windows/src/trash*.rs`, `recycle_policy.rs`, the Trash path of `engine-fs-local/src/ops/`, or `recycle_bin.rs`; check with `git diff --name-only`, tell the developer first, and record the decision
    - Record each result with platform and date, or `not observed`
    - _Requirements: 28.2, 28.3, 28.4, 28.12, 28.13, 28.14, 28.15_
  - [ ] 33.3 Record the manual Acceptance_Run steps the maintainer performs
    - Steps: build and launch from a clean checkout with `cargo run -p morph` (29.6, 28.16); the window opens a real folder and lists real files (28.1); the notes folder opens as `cards` and looks different from the three default-explorer views (28.3); multi-select with keyboard and pointer in `details`, `tree`, `icons`, and `cards` (28.5); copy, cut, paste, rename, new folder, Trash, and permanent delete from the Frame while each of the four views is active (28.6 to 28.11)
    - An agent cannot operate the window: record only what the maintainer reports, per platform and date, and write `not observed` for the rest
    - _Requirements: 28.1, 28.3, 28.5, 28.6, 28.7, 28.8, 28.9, 28.10, 28.11, 28.14, 28.15, 28.16, 29.6_
  - [ ] 33.4 Update the README status to match the observations
    - Change `README.md` "Project status" so each capability and platform reads as working only where 33.2 or 33.3 observed it, and as planned otherwise
    - _Requirements: 29.1, 29.4_

- [ ] 34. Run the quality gates and finish the completion report
  - [ ] 34.1 Windows gates
    - Run `cargo fmt --all` (no diff), `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` directly with cargo; fix failures in code, never by weakening a test or a lint; record each result
    - _Requirements: 31.1, 31.2, 31.5_
  - [ ] 34.2 Linux gates
    - The same three commands on Linux (WSL2 with the tree on the Linux filesystem, or the CI `linux` job); record each result with platform and date, or `not observed`
    - _Requirements: 31.1, 31.5_
  - [ ] 34.3 Release-profile Performance_Check
    - Run `cargo test --release -p morph --test shipped_performance -- --ignored`; record each measured value, its unit, its budget, and the machine; list any missed budget with its value and leave the budget unchanged; write `not observed` if it was not run
    - _Requirements: 26.5, 26.6, 26.7, 31.5_
  - [ ] 34.4 Confirm the scope gates and finalise the report
    - `cargo test --workspace -- --list` includes the golden, global-scan, boundary-scan, boundary, and selection tests, and the Performance_Check's `#[ignore]` reason plus the plain `cargo test --workspace` summary show it ignored, not run (31.3, 31.4); `git diff` of every `Cargo.toml` against the commit before task 16 shows only the task 24.1 dev-dependency, reported under N25 (31.6); `git ls-files .kiro` lists the spec, steering, and hook files and `git check-ignore` reports none of them (31.7)
    - Complete `docs/references/mor-26-completion-report.md`; nothing is claimed that was not observed
    - _Requirements: 31.3, 31.4, 31.5, 31.6, 31.7_

## Notes

- Tasks marked `*` are optional. Test sub-tasks that an MOR-19 acceptance criterion requires (5.5, 6.4, 9.5, 10.4, 10.5, 11.4, 13.5–13.7, 14.1, 14.2) are deliberately not optional.
- Task 3 is complete: `requirements.md` and `design.md` were rewritten and approved before this plan, and this file replaces the obsolete `tasks.md`.
- N7 and N13 are now in `requirements.md` as A-18 and A-19, and the case rule as A-20; N1 still needs an R5.9 amendment in MOR-21. All additions still need `plugin.md` review (see `docs/specs/proposals/plugin-freedom-v1.md`).
- Protection against hung network-share plugin roots, including runtime `require` source reads, is deferred to MOR-25 (N23); no task here.
- `Phase` values beyond `Load` exist in the enum but have no budget row; MOR-20 and MOR-21 add rows and executions.
- Every task leaves `cargo check --workspace` and `cargo test --workspace` green.
- The optional property tasks 14.3-14.10 were cut; the two required properties (14.1, 14.2) are implemented in `tests/properties.rs`.
- Task 15 is complete with observed results. Windows, 2026-11-24, direct cargo on the maintainer's machine: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` all exited 0. Linux, 2026-11-24, WSL2 Ubuntu (kernel 6.18, non-root user) with the tree copied to the Linux filesystem: the same three commands all exited 0, including the `#[cfg(unix)]` tests (chmod 000 manifest, Unix symlink escape, case-sensitive `require`/entry).
- Tasks 16–34 implement slices P7 and P8 of `plugin.md` §20 (Jira MOR-26, Requirements 18–31) against the Properties 11–17 and decisions N24–N29 of `design.md`. They add no runtime API: the shipped plugins use only the `plugin.md` §11–§12 Public_API, and no task edits `docs/specs/plugin.md`.
- No MOR-26 test or property sub-task is marked `*`: each is the observable form of a criterion in Requirements 18–31 (for example 20.7, 21.13–21.17, 22.13, 24, 25, 27, 28.4). The `*` convention above applies to properties no criterion requires.
- Tasks 33 and 34 record observed results. A step that was not run is written as `not observed`; nothing is pre-filled, and the requirements, design, and this file carry no measured value.
- Task 24 implements design N25 (`iced_test` as an app-only dev-dependency), which is accepted. It is the only `Cargo.toml` change in tasks 16–34.
- Deviations from `design.md`, kept deliberately: the notes example tests live in `notes_examples.rs` and the notes properties in `notes_plugin.rs`, with shared helpers in `notes_support/` (tasks 20.2–22.3); the Lua lexer lives in `tests/lua_scan/mod.rs` and also handles `goto`, labels, and attributes, which the design does not list (task 19.1).
- Requirements 28.5 to 28.11 (multi-select and the Frame file operations in the four shipped views) are to be observed in the Acceptance_Run (task 33.3; not observed yet); the design plans no automated test for them.
- Sources of truth for the existing helpers these tasks reuse: `crates/plugin-host/tests/golden.rs`, `crates/plugin-host/tests/support/mod.rs` (`Harness`), `crates/plugin-host/tests/view_choice.rs`, `crates/plugin-host/tests/scrape.rs`, `crates/app/tests/e2e/support/driver.rs` (`HeadlessDriver`), `crates/app/tests/e2e/views.rs`, and `crates/view-host/tests/template_performance.rs`.

## Task Dependency Graph

```json
{
  "waves": [
    { "id": 0, "tasks": ["2", "4.1"] },
    { "id": 1, "tasks": ["4.2", "5.1"] },
    { "id": 2, "tasks": ["5.2"] },
    { "id": 3, "tasks": ["5.3"] },
    { "id": 4, "tasks": ["5.4"] },
    { "id": 5, "tasks": ["5.5", "6.1"] },
    { "id": 6, "tasks": ["6.2", "6.3"] },
    { "id": 7, "tasks": ["6.4", "7.1"] },
    { "id": 8, "tasks": ["7.2"] },
    { "id": 9, "tasks": ["8"] },
    { "id": 10, "tasks": ["9.1"] },
    { "id": 11, "tasks": ["9.2"] },
    { "id": 12, "tasks": ["9.3"] },
    { "id": 13, "tasks": ["9.4"] },
    { "id": 14, "tasks": ["9.5", "10.1"] },
    { "id": 15, "tasks": ["10.2"] },
    { "id": 16, "tasks": ["10.3"] },
    { "id": 17, "tasks": ["10.4", "10.5", "11.1"] },
    { "id": 18, "tasks": ["11.2"] },
    { "id": 19, "tasks": ["11.3"] },
    { "id": 20, "tasks": ["11.4"] },
    { "id": 21, "tasks": ["12"] },
    { "id": 22, "tasks": ["13.1"] },
    { "id": 23, "tasks": ["13.2"] },
    { "id": 24, "tasks": ["13.3"] },
    { "id": 25, "tasks": ["13.4"] },
    { "id": 26, "tasks": ["13.5", "13.6", "13.7"] },
    { "id": 27, "tasks": ["14.1", "14.4", "14.8"] },
    { "id": 28, "tasks": ["14.2", "14.9"] },
    { "id": 29, "tasks": ["14.3"] },
    { "id": 30, "tasks": ["14.5"] },
    { "id": 31, "tasks": ["14.6"] },
    { "id": 32, "tasks": ["14.7"] },
    { "id": 33, "tasks": ["14.10"] },
    { "id": 34, "tasks": ["15"] },
    { "id": 35, "tasks": ["16.1", "18.1", "18.2", "19.1", "20.1", "23.1", "24.1"] },
    { "id": 36, "tasks": ["16.2", "17.1", "17.2", "18.3", "19.2", "20.2", "21.1", "23.2", "24.2"] },
    { "id": 37, "tasks": ["17.3", "19.3", "21.2", "21.3", "22.1", "25.1"] },
    { "id": 38, "tasks": ["19.4", "21.4", "22.2", "22.4", "25.2"] },
    { "id": 39, "tasks": ["21.5", "22.5", "25.3"] },
    { "id": 40, "tasks": ["21.6"] },
    { "id": 41, "tasks": ["21.7"] },
    { "id": 42, "tasks": ["22.3"] },
    { "id": 43, "tasks": ["26"] },
    { "id": 44, "tasks": ["27.1", "29.1"] },
    { "id": 45, "tasks": ["27.2", "29.2"] },
    { "id": 46, "tasks": ["28"] },
    { "id": 47, "tasks": ["30"] },
    { "id": 48, "tasks": ["31.1", "32.1"] },
    { "id": 49, "tasks": ["31.2", "32.2"] },
    { "id": 50, "tasks": ["31.3"] },
    { "id": 51, "tasks": ["32.3"] },
    { "id": 52, "tasks": ["33.1"] },
    { "id": 53, "tasks": ["33.2"] },
    { "id": 54, "tasks": ["33.3"] },
    { "id": 55, "tasks": ["33.4"] },
    { "id": 56, "tasks": ["34.1"] },
    { "id": 57, "tasks": ["34.2"] },
    { "id": 58, "tasks": ["34.3"] },
    { "id": 59, "tasks": ["34.4"] }
  ]
}
```
