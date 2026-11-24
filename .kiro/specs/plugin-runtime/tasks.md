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

Nothing from the requirements' out-of-scope table is planned here: no data
bridge, view registry, view choice, `render` / `update` execution, view
definitions, scrapers, Iced work, plugin-root choice, app wiring, or shipped
plugins.

### MOR-19 acceptance criteria → tasks

| MOR-19 acceptance criterion | Tasks |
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

## Notes

- Tasks marked `*` are optional. Test sub-tasks that an MOR-19 acceptance criterion requires (5.5, 6.4, 9.5, 10.4, 10.5, 11.4, 13.5–13.7, 14.1, 14.2) are deliberately not optional.
- Task 3 is complete: `requirements.md` and `design.md` were rewritten and approved before this plan, and this file replaces the obsolete `tasks.md`.
- N7 and N13 are now in `requirements.md` as A-18 and A-19, and the case rule as A-20; N1 still needs an R5.9 amendment in MOR-21. All additions still need `plugin.md` review (see `docs/specs/proposals/plugin-freedom-v1.md`).
- Protection against hung network-share plugin roots, including runtime `require` source reads, is deferred to MOR-25 (N23); no task here.
- `Phase` values beyond `Load` exist in the enum but have no budget row; MOR-20 and MOR-21 add rows and executions.
- Every task leaves `cargo check --workspace` and `cargo test --workspace` green.
- The optional property tasks 14.3-14.10 were cut; the two required properties (14.1, 14.2) are implemented in `tests/properties.rs`.
- Task 15 is complete with observed results. Windows, 2026-11-24, direct cargo on the maintainer's machine: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` all exited 0. Linux, 2026-11-24, WSL2 Ubuntu (kernel 6.18, non-root user) with the tree copied to the Linux filesystem: the same three commands all exited 0, including the `#[cfg(unix)]` tests (chmod 000 manifest, Unix symlink escape, case-sensitive `require`/entry).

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
    { "id": 34, "tasks": ["15"] }
  ]
}
```
