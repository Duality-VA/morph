# Implementation Plan

Feature: app-shell, Jira MOR-25 "Integration: app shell wiring, end to end".

## Overview

The order follows the dependencies. First come the additive `plugin-host` methods the
Shell needs (Requirement 28) and the bounded Rust-side reads (Requirement 14, OD4), each
with its own tests. Next comes the `crates/app` skeleton: a library plus a binary, the
state types, messages, the `Update_Function`, the Config_Directory startup parameter, the
Engine and Command runner, the Iced window, and the `e2e` test target with its
Headless_Driver and Recording_Vfs. After that the plan adds one feature group at a time,
each building on the previous one: plugin start and the Response_Pump, folder data,
navigation and Places with startup on Home, deleted-Location recovery, hidden and filter,
views and templates, actions and diagnostics, tree expansion, scraped field values,
selection, clipboard, operations, opening files, settings, bounded teardown, and run
instructions. The end-to-end scenarios, `docs/specs/integration.md`, the quality gates and
the developer steps come last.

Every task leaves the workspace compiling with `cargo test --workspace` green. No task
uses a type, function, file or crate that a later task creates. Where a struct or enum
grows later, the earlier task says so (for example "task 2.7 adds `config_dir`"). `Command`,
`Reply`, `Lifecycle` and `Msg` grow by one set of variants per feature task, so the Command
runner never contains an arm for work that does not exist yet. The e2e test modules are the
one exception to "created by the task that fills them": task 2.10 creates every module file
named in this plan as an empty stub and declares it in `crates/app/tests/e2e/main.rs`, so later test
tasks edit only their own file and never share `main.rs`.

Tests that a requirement mandates are required (no `*`). They are the six "FOR ALL"
criteria of `requirements.md` (4.9, 8.14, 9.8, 15.12, 21.6, 23.9; a search for "FOR ALL"
finds exactly these six), the hung-read tests of 3.7 and 14.5, the Recording_Vfs test of
Requirement 25, the E2E_Suite of Requirement 26 and the plugin-host tests of 28.7. Design
Properties 1, 4, 6, 12 and 13 are therefore required. Design Properties 2, 3, 5, 7, 8, 9,
10 and 11 are marked `*` (optional) because none of the criteria they validate is a "FOR ALL"
criterion. Each optional property task names the criteria it would cover and the required
task that covers them instead. Those criteria are still implemented.

| "FOR ALL" criterion | Required test | Task |
|---|---|---|
| 4.9 history bounds and `can_go_*` | Property 1 | 2.4 |
| 8.14 Shell_Entry_List equals a fresh listing | Property 4 | 5.5 |
| 9.8 store ids equal `data.entries` ids | plugin-host property (28.7) and the Shell data-probe test | 1.2, 9.2 |
| 15.12 Selection is a subset of live ids | Property 6 | 14.3 |
| 21.6 scraped values survive every rebuild | Property 13 | 13.2 |
| 23.9 settings round trip | Property 12 | 18.2 |

New crates (`anyhow`, `dirs`, `serde`, `opener`) are added in the task that first uses
them. When that task runs, look up the crate's current version on crates.io. Never copy a
version from memory or from the design. Crates the workspace already pins (`iced`, `tokio`,
`async-trait`, `toml`, `proptest`, `tempfile`) reuse their workspace entry, and `Cargo.toml`
wins over `tech.md`.

The percentage of Requirement 17.7 is computed by `view_host::frame::status`
(`operation_percentage`, which is `pub(crate)`) and rendered by `operation_text`. The
Shell therefore has no percentage helper and adds no `update/progress.rs`. The Shell sends
the raw totals in `HostUpdate::Operation`; the percentage itself is covered by the existing
`operation_text_*` tests in `crates/view-host/src/frame/status.rs` and by the optional
property of task 16.4.

Out of scope, with no task: shipping `default-explorer` and `notes` (MOR-26), persisting
the view choice, the context menu, thumbnails, watching expanded folders, the system
clipboard, drag and drop, tabs, and any Windows watch-closing or `PermissionDenied` retry
code (the case is unreachable, see design.md "Why there is no Windows watch closing").

Tasks 24.1 to 24.6 need the developer, a Windows machine reached through `hc`, a Linux
desktop, or a pushed branch. Each is marked **Not automatable by the agent**.

## Tasks

- [ ] 1. Plugin-host additions for the Shell (Requirements 28 and 14, OD4)
  - [x] 1.1 Add `Runtime::entries()` and `LocationEntries` (`crates/plugin-host/src/location.rs`, `runtime.rs`, `lib.rs`)
    - Public struct `LocationEntries { pub location: Vec<(SessionId, Entry)>, pub children: Vec<(SessionId, Vec<(SessionId, Entry)>)> }`, re-exported at the crate root with a doc comment on every item (the crate denies `missing_docs`)
    - `location` holds every live entry of the open Location_Session in model order; `children` holds one group per expanded folder (from the model's `expanded()`) in page order; hidden entries included, no Filters applied
    - With no session open, return `RuntimeError::Protocol` with the message "no Location_Session is open", as `offered_views` does
    - No `unwrap()` or `expect()` (the crate denies both outside tests)
    - _Requirements: 28.1, 28.2_
  - [x] 1.2 Write the `entries()` tests (new `crates/plugin-host/tests/entries.rs`)
    - Examples: the no-session error; hidden entries present; children grouped by folder; `RescanRequired` clears `location` and keeps `children`; a `Renamed` replaces the old id
    - Required property test: for any sequence of pages, Watch events and Filters, the Session_Ids of the `location` entries that pass the Filters (by `view_model::filter::name_matches` and the hidden flag) equal the ids of the plugin's `data.entries`, and each `children` group's filtered ids equal that folder's `data.children`; read `data` with `Runtime::test_data`; sort before comparing; reuse a fixture under `tests/fixtures/` or add one
    - _Requirements: 28.1, 28.2, 28.7, 9.8_
  - [x] 1.3 Add `Runtime::record_runtime_diagnostic(severity, message)` and document the Location_API contract (`diagnostics.rs`, `runtime.rs`, `location.rs`, `delivery.rs`)
    - Records one diagnostic without a plugin, built with the existing `Diagnostic::runtime` constructor, in the ring that `runtime_diagnostics()` returns, with the existing 4 KiB cap (`MAX_TEXT_BYTES`) and 200-entry ring (`RING_CAPACITY`)
    - Add a doc line to every Location_API method (the list in the requirements glossary, including `reload`, `entries` and `record_runtime_diagnostic`) saying that it performs no filesystem call and no blocking wait on a Plugin_Worker
    - _Requirements: 28.3, 28.6_
  - [x] 1.4 Write the `record_runtime_diagnostic` tests (new `crates/plugin-host/tests/runtime_diagnostic.rs`)
    - The diagnostic appears in `runtime_diagnostics()` with `plugin == None`; a message over 4 KiB is capped and flagged `truncated`; the 201st entry evicts the oldest
    - _Requirements: 28.3, 28.7_
  - [x] 1.5 Bound every Rust-side discovery and load read (new `crates/plugin-host/src/bounded_read.rs`; `discovery.rs`, `sandbox.rs`, `runtime.rs`, `lib.rs`)
    - The helper runs one read on a short-lived thread and waits on a channel with `recv_timeout` for 2 s (PD-3), the pattern `fs_api.rs` already uses; on timeout it returns a timeout error and abandons the thread
    - Wrap the real call sites: in `discovery.rs`, `std::fs::read_dir` of each root, `entry.metadata()`, the `plugin.toml` `read_to_string` in `load_candidate`, and in `resolve_entry` both `canonicalize` calls, `metadata` and `check_case` (with its per-component `read_dir`); in `sandbox.rs`, the entry-script `read`, and for a runtime `require` the module `metadata` and `read`, both `canonicalize` calls in `resolve_module`, its `metadata` and its `check_case`
    - A timed-out read fails only that plugin with a diagnostic whose message names the timeout (there is no `Timeout` error variant; `RuntimeError` keeps its six variants), and loading continues with the other plugins
    - Add `test-hooks` seams, new fields on `RuntimeConfig` (names chosen in this task): one that makes the read at a named site for a named plugin block on a gate the test releases, and one that overrides the 2 s limit so tests stay fast
    - _Requirements: 14.1, 14.2, 14.3_
  - [x] 1.6 Write the hung-read tests (new `crates/plugin-host/tests/bounded_reads.rs`)
    - For each wrapped site, a fake hung read fails only that plugin with the timeout diagnostic while the others load
    - `Runtime::start` returns within the sum of the limits of the reads that hang, plus a small margin
    - _Requirements: 14.2, 14.3, 14.5_
  - [x] 1.7 Add `Runtime::shutdown_with_deadline(self, deadline) -> ShutdownReport` (`runtime.rs`)
    - Sends `Shutdown` to every live worker, joins each worker that finishes before `deadline`, and detaches every worker still running at `deadline` by taking its `JoinHandle` (`join = None`), so the following `Drop for Runtime`, which calls `shutdown_inner` only while some `worker.join.is_some()`, does not block
    - Counts the detached workers before taking their handles and reports that count as `live_workers`, because `Runtime::live_workers()` counts only workers whose handle is still present
    - `shutdown()`, `shutdown_inner` and `ShutdownReport { joins, live_workers: usize }` stay unchanged
    - _Requirements: 28.4, 28.5, 3.1_
  - [x] 1.8 Write the deadline-shutdown tests (new `crates/plugin-host/tests/shutdown_deadline.rs`)
    - One worker blocked in a fake hung runtime `require` read (the seams of 1.5, with the read limit left above the deadline): `shutdown_with_deadline` returns within 500 ms after the deadline with `live_workers == 1`, and dropping what remains does not block
    - With healthy workers the report has `live_workers == 0`
    - While every worker is blocked, each Location_API method returns within a short bound (the no-blocking contract of 28.6)
    - Do not edit `tests/shutdown.rs`, `tests/shutdown_drop.rs` or `tests/panic.rs`; they must pass unchanged
    - _Requirements: 28.4, 28.5, 28.6, 28.7, 14.4_

- [ ] 2. App crate skeleton, state and test harness
  - [x] 2.1 Split `crates/app` into a library and a binary (new `crates/app/src/lib.rs`, `main.rs`)
    - `lib.rs` holds every module added later; `main.rs` stays a thin binary that calls into the library; the package name stays `morph`, so `crates/app/tests/e2e/` can import the `morph` library target
    - `lib.rs` carries a `//!` doc and re-exports nothing yet; later tasks add `pub mod` lines
    - _Requirements: 26.17, 26.18_
  - [x] 2.2 Add the first shell dependencies (`Cargo.toml`, `crates/app/Cargo.toml`)
    - `view-model` and `iced` from the workspace; `tokio` from the workspace with the features the shell's own `runtime::Builder` and `Handle` need (`rt-multi-thread`, `sync`, `time`, `macros`), because the workspace pins it with `default-features = false`
    - `anyhow` is new to the workspace: look up its current version on crates.io, add it to `[workspace.dependencies]`, and use it from `crates/app` only
    - Confirm with `cargo tree -p engine-core` that none of these crates appear under `engine-core`
    - _Requirements: 2.8, 27.4_
  - [x] 2.3 Define the data models (new `crates/app/src/state.rs`, `settings.rs`)
    - `AppState` with the fields of design "Application state": `frame: view_host::FrameState`, `view_area: ViewArea`, `template: Option<TemplateState>`, `location: Option<VfsPath>`, `history: PathHistory`, `entries: plugin_host::LocationEntries`, `store: EntryStore`, `listing: ListingProgress`, `watch: WatchLife`, `load_generation: u64`, `plugin: Option<plugin_host::Runtime>` with `plugin_phase: PluginPhase`, `plugin_dirs: Vec<PathBuf>`, `active_view`, `offered` (the `plugin_host::OfferedView` list), `active_instance: Option<(ViewInstanceId, Seq)>`, `expanded`, `selection: view_model::selection::Selection`, `clipboard`, `op_queue`, `running`, `dialog`, `settings`, `phase`
    - Fields the design leaves implicit: `filters: plugin_host::Filters` (its `show_hidden` and `name` fields), `fields: HashMap<plugin_host::SessionId, view_model::value::FieldSet>` (Requirement 21), `places: Vec<(view_host::Place, VfsPath)>` (a Place press carries only an index), and `now: std::time::Instant`, which the caller of `update` sets before each call so `update` reads no clock (task 11.2 adds the diagnostics-drawer fields and task 2.7 adds `config_dir`)
    - `plugin` is `Option<plugin_host::Runtime>`, the single owner of the Plugin_Runtime (design D3)
    - `PathHistory` with `visit`, `back`, `forward` and `push_capped` (256 per stack, oldest evicted first); `Clipboard` over `view_host::ClipboardMode` (empty is `None`); `WatchLife`, `ListingProgress`, `Phase`, `PluginPhase`, `PendingDialog`; `RunningOp` without its cancel token (task 16.1 adds it)
    - `Settings` as a plain struct with `Default` in `settings.rs` (task 18.1 adds its serde derives, mirror enums and parser)
    - No OS handle in any field other than the `Runtime` inside `plugin`
    - _Requirements: 2.6, 2.9, 2.10, 4.10_
  - [x] 2.4 Write the history property test (`state.rs` test module; `proptest` dev-dependency)
    - **Property 1: History model equivalence and bounds**; required because 4.9 is a "FOR ALL" criterion
    - Compare `PathHistory` with a reference model of two stacks truncated to their newest 256 entries; drive `view_host::History` with the same `visit`/`back`/`forward` sequence over `LocationPath` values (all its fields are public) and compare `can_go_back` and `can_go_forward` with whether the Shell's stacks are non-empty
    - **Validates: Requirements 4.1, 4.2, 4.3, 4.6, 4.9**
    - _Requirements: 4.9, 4.1, 4.2, 4.3, 4.6_
  - [x] 2.5 Define `Msg`, `Reply`, `Lifecycle` and `Command` (new `crates/app/src/message.rs`, `command.rs`)
    - `Msg` has `Frame(view_host::FrameMessage)`, `Template(view_host::template::TemplateMessage)`, `ViewArea(view_host::view_area::ViewAreaMessage)`, `Response(plugin_host::Response)`, `Reply(Reply)` and `Lifecycle(Lifecycle)`
    - Initial variants only: `Lifecycle::Tick(Instant)`, `Reply::CommandFailed { what: String }` (a Command task that panicked or was cancelled) and `Command::RunFrameEffects(Vec<view_host::Effect>)`; each later task adds the variants it needs (6.4 adds the focus lifecycle message, 19.1 the close request)
    - Every `Command` and `Reply` that concerns a Location carries a `load_generation` when a later task adds it
    - _Requirements: 2.5, 2.6_
  - [x] 2.6 Add the `Update_Function` skeleton (new `crates/app/src/update/mod.rs`)
    - `pub fn update(state: &mut AppState, msg: Msg) -> Vec<Command>` with no `Vfs` in scope; `Lifecycle::Tick` sets `state.now`; `Reply::CommandFailed` is filed with `record_runtime_diagnostic` when `state.plugin` is `Some`
    - `FrameMessage` goes through `view_host::reduce(&mut state.frame, msg)`; each `Effect::Request` goes to `handle_request(state, HostRequest) -> Vec<Command>`, which returns nothing for every variant until the feature task for that request fills it in; every other effect becomes `Command::RunFrameEffects`
    - `ViewAreaMessage` goes to `ViewArea::update(message, captures_input)`; `ViewAreaOutput::Frame` goes to `reduce` and `ViewAreaOutput::Request` to `handle_request`; its `Action` output and `Msg::Template` are handled by tasks 11.1 and 10.3
    - `apply_host_update(state, HostUpdate)` feeds an update back through `reduce(&mut state.frame, FrameMessage::Host(update))`; a helper drops any `Reply` whose generation is older than `load_generation`
    - _Requirements: 2.6_
  - [x] 2.7 Make the Config_Directory a startup parameter (new `crates/app/src/config.rs`; `lib.rs`, `main.rs`, `state.rs`; `dirs` dependency)
    - `Startup { config_dir: Option<PathBuf>, plugin_dirs: Option<Vec<PathBuf>> }`; `main.rs` reads `--config-dir <path>` from the arguments; add `config_dir: ConfigDir` to `AppState`
    - `ConfigDir::resolve` defaults to `dirs::config_dir()` joined with `morph` on Linux and `Morph` on Windows (OD2, plugin.md §5.3) and derives `settings_file` and `user_plugins`; it performs no filesystem call
    - `dirs` is new: look up its current version on crates.io
    - Every test, including the real-directory E2E variant, passes a `tempfile` directory; no test resolves the default
    - _Requirements: 23.1, 23.2, 23.11_
  - [x] 2.8 Build the Engine and the Command runner (new `crates/app/src/engine.rs`; `command.rs`)
    - `LocalFs::new(ProviderId::new("local"), Arc::new(platform))` over `LinuxPlatform::new()` or `WindowsPlatform::new()`, chosen with `cfg` at compile time, returned as `Arc<dyn Vfs>`
    - The Shell owns the Async_Runtime, built with `tokio::runtime::Builder` and kept outside `AppState`; `RunnerCtx { vfs: Arc<dyn Vfs>, handle: tokio::runtime::Handle }` (task 17.1 adds the Opener field); `run(cmd, ctx, sink)` spawns each Command on the handle and sends the resulting `Msg` values to a `tokio::sync::mpsc` sink
    - No raw handle or `mlua::Lua` value leaves the runner
    - _Requirements: 2.4, 2.5, 2.7, 2.9_
  - [x] 2.9 Run the Iced application (new `crates/app/src/app.rs`; `main.rs`, `lib.rs`)
    - `iced::application(boot, update, view)` draws the Frame (`view_host::view`) and the view area; `FrameMessage` goes to `update`, and Commands become `Task`s fed by the runner sink; `Command::RunFrameEffects` becomes `view_host::run_effects`
    - Boot runs `view_host::system_theme()`; subscribe to `view_host::subscription` (keys, including Ctrl+L for the editable path bar) and the view area's `subscription`; a tick subscription sends `Lifecycle::Tick`
    - The Frame shows the loading state; the default close behaviour stays until task 19.1 replaces it
    - `anyhow` appears only in `main.rs` and `app.rs`
    - _Requirements: 2.1, 2.5, 5.2, 27.4_
  - [x] 2.10 Add the `e2e` test target with the Headless_Driver and the Recording_Vfs (`crates/app/Cargo.toml`, new `crates/app/tests/e2e/main.rs`, `crates/app/tests/e2e/support/mod.rs`, `support/recording_vfs.rs`, `support/driver.rs`)
    - `[[test]] name = "e2e" path = "tests/e2e/main.rs"`; dev-dependencies `async-trait`, `tempfile`, `proptest` from the workspace, `engine-fs-local` with its `testing` feature, `plugin-host` with `test-hooks`, and `tokio` with `macros`
    - `crates/app/tests/e2e/main.rs` declares, and this task creates as empty files each holding a `//!` line naming the task that fills it, these modules: `startup`, `prop_store`, `navigation_rules`, `recovery`, `prop_filters`, `filter_rules`, `views`, `diagnostics`, `tree`, `fields`, `prop_selection`, `selection_rules`, `prop_select_all`, `clipboard_rules`, `prop_queue`, `prop_cut_remainder`, `prop_names`, `operation_rules`, `opener`, `settings`, `teardown`, `scenario_navigation`, `scenario_hidden_filter`, `scenario_multi_select`, `scenario_copy_paste`, `scenario_cut_paste`, `scenario_rename_new_folder`, `scenario_delete`, `scenario_external_create`, `scenario_no_permission`, `scenario_render_raises`, `scenario_renamed_expanded`, `scenario_recording`
    - `RecordingVfs<V: Vfs>` is `#[async_trait]`, records `std::thread::current().id()` on every `Vfs` method (and on its watch and operation streams), and names any call made on the driving thread
    - `HeadlessDriver` owns an `AppState`, sends `Msg`s to `update` on the driving thread, runs Commands on a tokio runtime, records `Command::RunFrameEffects` instead of running them, and feeds replies back; it has constructors for the Fake_Provider (`LocalFs` over `FakePlatform`) and for a `tempfile` directory, each with a temporary Config_Directory
    - Smoke test: build a driver over the Fake_Provider, send one Frame message, and assert that the Recording_Vfs saw no call on the driving thread; `crates/view-model/tests/dependency_direction.rs` still passes
    - No `crates/app/src/testing.rs` and no test-only code in the library
    - _Requirements: 25.2, 25.3, 26.1, 26.2, 26.17, 27.5_

- [x] 3. Checkpoint - Ensure all tests pass
  - Ensure all tests pass, ask the user if questions arise.

- [ ] 4. Plugin runtime start and the Response_Pump
  - [x] 4.1 Resolve the Plugin_Directories (`crates/app/src/config.rs`)
    - In order: `plugins/` next to `current_exe()` (OD3); in a development build only (`cfg(debug_assertions)` with a `CARGO_MANIFEST_DIR`-relative path), the repository `plugins/`; then `ConfigDir.user_plugins`
    - `Startup.plugin_dirs` replaces the list for tests, with no compile-time switch
    - The resolver is called only from the start thread of task 4.2, because `current_exe()` reads the filesystem on Linux
    - _Requirements: 10.1, 10.6_
  - [x] 4.2 Start the plugins and pump Responses (`command.rs`, `message.rs`, `update/mod.rs`, new `update/plugins.rs`, new `update/views.rs`, `crates/app/tests/e2e/support/driver.rs`)
    - Boot issues `Command::StartPlugins`; the runner calls `plugin_host::Runtime::start` on a dedicated `std::thread` with every Plugin_Directory (missing ones included) as `RuntimeConfig::plugin_roots` and `RuntimeConfig::fs` set to `FsAccess { vfs, handle }` built from the same `Arc<dyn Vfs>` and `Handle`
    - `Reply::PluginsStarted { runtime, responses }` moves the Runtime into `state.plugin` and sets `PluginPhase::Ready`; `update` returns `Command::PumpResponses(responses)`, a runner task that yields one `Msg::Response` per `Response` in receive order
    - `Msg::Response` goes to `Runtime::observe`; the returned `LocationEvent`s go to one dispatcher, `handle_location_events` in `update/views.rs`, whose arms later tasks fill in (the enum is `#[non_exhaustive]`, so it keeps a wildcard arm)
    - The Frame keeps the loading state until `Ready`; `AppState` exposes the readiness gate that task 6.4 uses before it opens the first Location_Session
    - The driver accepts Fixture_Plugin directories through `Startup.plugin_dirs` and runs the Response_Pump
    - _Requirements: 2.7, 2.10, 10.2, 10.8, 10.9, 10.10_
  - [x] 4.3 Write the plugin start tests (`crates/app/tests/e2e/startup.rs`, new `crates/app/tests/e2e/fixtures/plugins/`)
    - Create the Fixture_Plugin `fixture-list` and a duplicate-id copy in a second directory
    - A missing Plugin_Directory adds an `Info` runtime diagnostic and no error; a duplicate id keeps the first and files a diagnostic; the Runtime reaches `AppState` only through `PluginsStarted`; Responses arrive in receive order
    - _Requirements: 10.2, 10.3, 10.4, 10.6, 10.8, 10.10_

- [ ] 5. Folder data, watch first (`update/folder.rs`)
  - [x] 5.1 Compute the Visible_Entries (new `crates/app/src/visible.rs`)
    - A pure function from `LocationEntries`, `plugin_host::Filters` and the `fields` map to the visible `location` entries, the visible `children` groups and `item_count`, using `view_model::filter::name_matches` and `Entry.hidden`
    - Converts each entry to a `view_host::template::StoreEntry` (display name from `Entry.display_name`, kind, size, times, lowercase extension, and `fields` taken from the map, empty when absent) and each `plugin_host::SessionId` to a `view_model::action::SessionId`; the map starts empty and task 13.1 fills it
    - _Requirements: 9.2, 9.3, 9.4, 9.6, 21.1_
  - [x]* 5.2 Write property test for the visible set (`visible.rs` test module)
    - **Property 5: Visible set from hidden flag and filter**
    - Would otherwise cover 9.1 to 9.5, which the required example tests of task 9.3, the scenario of task 22.3 and the required test of task 9.2 cover instead
    - **Validates: Requirements 9.1, 9.2, 9.3, 9.4, 9.5**
  - [x] 5.3 Implement opening and leaving a Location (new `update/folder.rs`; `command.rs`, `message.rs`, `update/mod.rs`, `state.rs`)
    - `open_location(state, path)` bumps `load_generation`, calls `Runtime::open_location`, resets `state.filters.name` to empty while keeping `show_hidden` (matching the Plugin_Host), calls `ViewArea::reset(state.now)`, and issues `Command::OpenWatch` with `WatchOptions { recursive: false, debounce_ms: None }`; the runner task that owns the `WatchHandle` reports `WatchOpened` and then polls the stream
    - Only after `watch` has returned, issue `Command::ListPage` with `ListOptions { include_hidden: true, .. }` and follow `next_cursor` until a page has none; pass each page to `Runtime::add_page`
    - `rebuild_store(state)` is the single store path: after `add_page`, `apply_event`, `add_child_page` or `collapse`, it replaces the Shell_Entry_List with `Runtime::entries()`, calls `set_entries` and `set_children` with the Visible_Entries from task 5.1, and sends `HostUpdate::Listing(ListingSummary { item_count })` for the visible location entries; later tasks hook into it
    - `ViewArea::set_listing` follows the listing (`Pending`, `Partial`, `Complete`); send `HostUpdate::Watch` with `WatchState::Inactive` on `Unsupported`, `WatchState::NotLive { reason }` on any other watch error, and `WatchState::Live` while the stream is open (the Frame learns the Live_State only from this update)
    - If the first listing fails with an error other than `NotFound`, the target becomes the Location and the view shows the cannot-open state (`ListingPhase::Failed(error)`), with no notification
    - `leave_location(state)` is the single leave path: close the Watch, drop pending pages and child listings by generation, and discard the stored children and `expanded` of every expanded folder; later tasks hook into it
    - _Requirements: 4.8, 8.1, 8.2, 8.3, 8.5, 8.6, 8.7, 8.8, 8.9, 8.15, 9.5, 9.6, 9.9, 13.7_
  - [x] 5.4 Apply Watch events (`update/folder.rs`, `command.rs`)
    - Each event goes to `Runtime::apply_event` and then `rebuild_store`
    - `RescanRequired` is applied, the Location is listed again, and the store is rebuilt when that listing completes (Requirement 8.10), not at the `apply_event` return (see the note on 8.5 vs 8.10); no separate child clearing
    - A stream that returns `None` without a Shell close sends `WatchState::NotLive` and lists the Location again; `Some(Err(_))` is logged and polling continues
    - _Requirements: 8.4, 8.10, 8.11, 8.12, 8.13, 8.15_
  - [x] 5.5 Write the Shell_Entry_List property test (`crates/app/tests/e2e/prop_store.rs`)
    - **Property 4: Shell_Entry_List equivalence under interleaving**; required because 8.14 is a "FOR ALL" criterion
    - Over the Fake_Provider with a plugin Runtime that loads no plugins; sort before comparing; a page applied after `Removed`, or after the `old_id` of a `Renamed`, never resurrects the entry; the store holds exactly the Visible subset
    - **Validates: Requirements 8.4, 8.5, 8.14**
    - _Requirements: 8.14, 8.4, 8.5_

- [ ] 6. Navigation, breadcrumbs, typed paths, Places and startup (`update/navigation.rs`)
  - [x] 6.1 Implement history and the navigation requests (new `update/navigation.rs`; `update/mod.rs`)
    - A new navigation calls `PathHistory::visit`; Back and Forward pop their stack; Up uses `VfsPath::parent`; Refresh lists the Location again without touching History; a target equal to the Location is a Refresh with no `Navigated`
    - Each navigation calls `leave_location` and `open_location` from task 5.3, then sends `HostUpdate::Navigated { location, how }` with `view_host::Location { path: LocationPath::from_vfs(path, LocationPath::host_style()), writability: Writability::Unknown }` and the matching `NavKind`; the Frame's own `History` is updated by `reduce` from that update, so the Shell never calls its methods
    - _Requirements: 4.1, 4.2, 4.3, 4.4, 4.5, 4.6, 4.7, 4.9, 4.10_
  - [x] 6.2 Implement breadcrumbs and typed paths (`update/navigation.rs`, `command.rs`, `message.rs`)
    - A `NavTarget::Crumb { depth }` navigates to that ancestor
    - A `NavTarget::Typed(text)` is trimmed (empty gives `PathRejected { reason: "Enter a path" }`), built into a `VfsPath`, and checked with `Command::Stat` on the Async_Runtime; only a `Directory` is accepted; otherwise send `PathRejected` with the short reason from the `EngineError` code or "not a folder"
    - _Requirements: 5.1, 5.3, 5.4, 5.5_
  - [x]* 6.3 Write property test for typed paths (`navigation.rs` test module)
    - **Property 2: Typed-path acceptance**
    - Would otherwise cover 5.3, 5.4 and 5.5, which the required example tests of task 6.5 cover instead
    - **Validates: Requirements 5.3, 5.4, 5.5**
  - [x] 6.4 Implement Places and startup on Home (`update/navigation.rs`, `app.rs`, `command.rs`, `message.rs`, `update/mod.rs`)
    - This is the only place Places are built: boot issues `Command::Roots`; the reply fills `state.places` and sends `HostUpdate::Places` with `home` set to the first `RootKind::Home` root, or none; a `NavTarget::Place { index }` looks the path up in `state.places`
    - Once both `Roots` has replied and the plugin readiness gate is open, navigate to Home; if there is no Home root, or the first listing of Home fails, navigate to the first other root
    - On window focus (a new `Lifecycle` variant from an Iced window-event subscription), call `roots()` again and send `Places` only when the result differs; a `roots()` failure keeps the old Places and raises a notification
    - _Requirements: 2.2, 2.3, 6.1, 6.2, 6.3, 6.4, 10.10_
  - [x] 6.5 Write the navigation and startup tests (`crates/app/tests/e2e/navigation_rules.rs`)
    - Home is chosen when present; the fallback applies when there is no Home root and when listing Home fails
    - Same-location is a Refresh without `Navigated`; the Frame's `can_go_back` and `can_go_forward` follow the Shell's stacks
    - Typed-path rejections carry the right reason (empty, invalid path, `stat` error, not a folder); Places are re-sent on focus only when they change; a `roots()` failure keeps the old Places
    - _Requirements: 2.2, 2.3, 4.5, 4.6, 4.7, 4.9, 5.3, 5.4, 5.5, 6.2, 6.4_

- [ ] 7. Deleted-Location recovery
  - [x] 7.1 Move to the nearest existing ancestor (new `update/recovery.rs`; `update/folder.rs`, `update/navigation.rs`, `command.rs`)
    - A pure helper `nearest_directory(path, is_directory)` returns the deepest ancestor for which the predicate holds
    - A `NotFound` from a Location listing or a first listing, including the re-list after the stream ends (task 5.4), walks up with `Command::Stat` on the Async_Runtime to the nearest `Directory` ancestor
    - Navigate there as a new History entry and raise a notification naming the folder that disappeared; rely on the Engine's stream end and add no polling
    - _Requirements: 7.1, 7.2, 7.3, 7.4, 7.5, 8.11_
  - [x]* 7.2 Write property test for recovery (`recovery.rs` test module)
    - **Property 3: Nearest existing directory ancestor**
    - Would otherwise cover 7.2, which the required test of task 7.3 covers instead
    - **Validates: Requirements 7.2**
  - [x] 7.3 Write the recovery test (`crates/app/tests/e2e/recovery.rs`)
    - Delete the Location from outside on the Fake_Provider; the Shell moves to the parent, raises the notification and records a new History entry; a deeper missing chain moves to the nearest existing ancestor
    - _Requirements: 7.1, 7.2, 7.3, 7.4_

- [x] 8. Checkpoint - Ensure all tests pass
  - Ensure all tests pass, ask the user if questions arise. At this point the window opens on Home and lists real files.

- [ ] 9. Hidden entries and the name filter
  - [x] 9.1 Handle `ShowHiddenChanged` and `FilterChanged` (`update/folder.rs`, `update/mod.rs`)
    - Update `state.filters`, pass them to `Runtime::set_filters` (an `Err` for no open session is ignored), and call `rebuild_store` from the Shell_Entry_List, with no filesystem call; `rebuild_store` already sends the `Listing` item count
    - Task 18.3 stores the show-hidden flag in the Settings_File
    - _Requirements: 9.1, 9.2, 9.3, 9.4, 9.6_
  - [x] 9.2 Write the store-equals-data test (`crates/app/tests/e2e/prop_filters.rs`, new `crates/app/tests/e2e/fixtures/plugins/data-probe/`)
    - Required because 9.8 is a "FOR ALL" criterion; the plugin-host side is the property of task 1.2. For any Shell_Entry_List and Filters, the Entry_Store's ids equal the `data.entries` ids the `data-probe` Fixture_Plugin received (read with `Runtime::test_data`), and each folder's stored children equal its `data.children`
    - _Requirements: 9.8, 9.6_
  - [x] 9.3 Write the hidden and filter tests (`crates/app/tests/e2e/filter_rules.rs`)
    - Hidden entries are in the Shell_Entry_List and out of the store while show-hidden is off; both rules combine; the `Listing` count equals the visible location entries; no filesystem call runs while toggling
    - A navigation clears the name filter and keeps show-hidden (9.9), and the Frame's filter text is cleared by `Navigated`
    - _Requirements: 9.1, 9.2, 9.3, 9.4, 9.5, 9.9_

- [ ] 10. Views, render and the template lifecycle (`update/views.rs`)
  - [x] 10.1 Implement view choice (`update/views.rs`, `update/mod.rs`)
    - On `LocationEvent::ViewChosen`, record the active view and the offered list, and send `HostUpdate::Views` with one `view_host::ViewChoice` per `OfferedView` in order: `id` from `ViewChoiceId::new(address.as_str())`, `title` and `icon` from the `ViewInfo` of `Runtime::views()` with the same address, and `active` set on the entry whose address equals `ViewChoice.active`; if nothing is offered, set `ActiveView::NoViews`
    - `HostRequest::SwitchView(id)` finds the offered `ViewAddress` whose `as_str()` equals the id text and calls `Runtime::choose_view`; because `choose_view` emits no `ViewChosen`, the Shell then re-sends `Views` from `Runtime::offered_views()` with `active` set to the address it just chose (Requirement 11.2; see the note on 11.2); an unknown id changes nothing
    - The Shell keeps no view-choice map and builds no `ViewAddress` (`ViewAddress::new` is `pub(crate)`)
    - _Requirements: 10.5, 10.7, 11.1, 11.2, 11.3, 11.4, 11.5_
  - [x] 10.2 Implement render display (`update/views.rs`)
    - On `LocationEvent::Rendered(view)`, record `(view.instance, view.render_id)` as the Active_Instance and call `ViewArea::set_definition(view.node, source)` with a `ViewSource` built from the active view; file `Applied.notes` with `record_runtime_diagnostic` and run the `restore` ops as Tasks
    - Show only events `observe` returns; `LocationEvent::ViewFailed` or a rejected definition sets `ActiveView::Failed` while the Frame keeps responding
    - _Requirements: 12.1, 12.3, 12.4_
  - [x] 10.3 Implement the template lifecycle, once (`update/views.rs`, `update/folder.rs`, `update/mod.rs`)
    - `TemplateState::create` on the first definition with a Template_Node found by `view_host::template::first_template` (`RenderNote`s go to `record_runtime_diagnostic`); `keep` on later definitions of the same instance
    - `refresh(store, selection)` runs inside `rebuild_store`; `discard` runs inside `leave_location` and on a view change; `Msg::Template` goes to `TemplateState::update`
    - A `TemplateOutput` dispatcher handles `Frame` (to `reduce`) and `Note` (to a diagnostic); later tasks fill in the `Action`, `Selection`, `Expand` and `Collapse` arms
    - _Requirements: 11.6, 11.7, 11.8, 11.9_
  - [x] 10.4 Write the view tests (`crates/app/tests/e2e/views.rs`, new `crates/app/tests/e2e/fixtures/plugins/two-views/`)
    - `Views` keeps the offered order and titles and sets `active`; an unknown `SwitchView` id changes nothing; after a switch the switcher shows the new view as active; a remembered view returns on re-open; `create`, `keep` and `discard` happen at the right points
    - _Requirements: 10.5, 11.1, 11.2, 11.4, 11.6, 11.7, 11.9_

- [ ] 11. Actions and diagnostics
  - [x] 11.1 Deliver actions (`update/views.rs`, `update/mod.rs`)
    - `ViewAreaOutput::Action` and `TemplateOutput::Action` go to `Runtime::deliver_action(instance, render_id, action)` with the Active_Instance; the `Delivery` events go to `handle_location_events`
    - `ActionOutcome::Dropped(DropReason::Rejected { .. })` sends nothing further; an `Err` files a `Warning` with `record_runtime_diagnostic` and leaves `AppState` otherwise unchanged
    - _Requirements: 12.2, 12.10, 12.11_
  - [x] 11.2 Implement the issue count, the diagnostics drawer and recovery requests (new `update/diagnostics.rs`; `update/mod.rs`, `state.rs`)
    - Add `issues_sent: u32` and `diagnostics_open: bool` to `AppState`; the Diagnostic_Set is `runtime_diagnostics()` plus `diagnostics(id)` for every plugin of `plugins()`; Issue_Count counts `Warning` and `Error` only (PD-10)
    - Recompute after each `Response`, each Location_API call and the Runtime's arrival; send `HostUpdate::Issues` only on a change
    - `HostRequest::OpenDiagnostics` sends `HostUpdate::Diagnostics` with one `DiagnosticRow` per diagnostic and sets `diagnostics_open`; while it is open and the set changed, send a fresh `Diagnostics`
    - `RetryPlugin` finds the `PluginId` by `as_str()` and calls `Runtime::reload` directly from `update` (a non-blocking Location_API method per Requirement 2.6), with no Command; `UseDefaultExplorer` calls `choose_view` for the highest-scoring offered `default-explorer` view, if one is offered
    - _Requirements: 12.5, 12.6, 12.7, 12.12, 12.13_
  - [x] 11.3 Write the action and diagnostics tests (`crates/app/tests/e2e/diagnostics.rs`)
    - An `Info` diagnostic adds nothing to the count; `OpenDiagnostics` fills the drawer; a new diagnostic refreshes the open drawer; an unknown `host.*` action is dropped with the host's diagnostic and no further update; a `deliver_action` error files a `Warning`; `UseDefaultExplorer` with no such view changes nothing
    - _Requirements: 10.3, 12.5, 12.7, 12.10, 12.11, 12.12, 12.13_

- [ ] 12. Tree expansion (new `update/tree.rs`)
  - [x] 12.1 Implement expand, collapse and rename-while-expanded (`update/tree.rs`, `update/views.rs`, `update/folder.rs`, `command.rs`, `message.rs`)
    - `TemplateOutput::Expand(id)`: `Runtime::resolve`, then `Command::ListChild` pages with `include_hidden: true`, each passed to `add_child_page`, then `rebuild_store`
    - A listing error for an expanded folder, and an `add_child_page` refusal (a folder deeper than 16 levels), each record a `Warning` diagnostic through `record_runtime_diagnostic` that names that folder and the reason, raise no notification and leave every other row unchanged (Requirements 13.2, 13.3)
    - `TemplateOutput::Collapse(id)`: `Runtime::collapse`, then `drop_children` for `id` and every folder expanded under it; if `collapse` returns an `Err`, still drop those children and record a `Warning` diagnostic (Requirement 13.4, the failure branch)
    - After `apply_event`, `drop_children` for every expanded id no longer in `Runtime::entries()`; a `Renamed` expanded folder gets its new id by `Entry.id`, is listed again at `new_entry.path` through `add_child_page` under the new id, and then receives `TemplateMessage::ChevronToggled(new id)` so it stays expanded
    - No watch on an expanded folder; leaving the Location is already handled by task 5.3
    - _Requirements: 13.1, 13.2, 13.3, 13.4, 13.5, 13.6, 13.8_
  - [x] 12.2 Write the tree tests (`crates/app/tests/e2e/tree.rs`)
    - A collapse drops nested children, also when `Runtime::collapse` returns an `Err`; the 16-level refusal and a listing error each file one `Warning` naming the folder and leave other rows unchanged; a removed expanded folder loses its children; a renamed expanded folder keeps its children under the new id
    - _Requirements: 13.2, 13.3, 13.4, 13.5, 13.6_

- [ ] 13. Scraped field values (new `update/scrape.rs`)
  - [x] 13.1 Consume `Fields` and `ScrapeProgress` (`update/scrape.rs`, `update/views.rs`, `update/folder.rs`)
    - `LocationEvent::Fields { entries, .. }` stores each `(SessionId, FieldSet)` pair in `state.fields` and calls `rebuild_store`, which merges the map into every `StoreEntry` (task 5.1), so the template re-renders those cells
    - `LocationEvent::ScrapeProgress { instance, progress, .. }` sends `HostUpdate::Scrape(Some(ScrapeStatus { view_title, done, total }))`, with `view_title` from the `ViewInfo` of `Runtime::views()` for that instance's address and the `u32` counters widened to `u64`; once `progress.stopped` is `Some` and the final `Fields` batch is applied, send `Scrape(None)`
    - `rebuild_store` drops the stored values of every id missing from `Runtime::entries()`, and `leave_location` discards the whole map
    - _Requirements: 21.1, 21.2, 21.3, 21.4, 21.5_
  - [x] 13.2 Write the scraped-value tests (`crates/app/tests/e2e/fields.rs`, new `crates/app/tests/e2e/fixtures/plugins/scraper/`)
    - **Property 13: Scraped values survive every rebuild**; required because 21.6 is a "FOR ALL" criterion. For any sequence of `Fields` batches and store rebuilds, each visible `StoreEntry.fields` equals the last `FieldSet` reported for that id, and an id that leaves `Runtime::entries()` leaves no value behind
    - Examples: `Scrape` is sent with the view title and cleared after the stop; leaving the Location discards every value
    - **Validates: Requirements 21.1, 21.4, 21.6**
    - _Requirements: 21.6, 21.1, 21.2, 21.3, 21.4, 21.5_

- [ ] 14. Selection (new `update/selection.rs`)
  - [x] 14.1 Implement host-owned selection (`update/selection.rs`, `update/views.rs`, `update/folder.rs`, `update/mod.rs`)
    - `TemplateOutput::Selection` goes to `Runtime::set_selection`, `host.select` arrives through `deliver_action`; adopt the ids of the returned `SelectionChanged`, converting between `plugin_host::SessionId` and `view_model::action::SessionId` with the `From` impls and keeping the anchor and focus when their ids survive, and pass the result to the template on its next `refresh`
    - After `apply_event`, drop ids missing from `Runtime::entries()` and replace a renamed id by the `Entry.id` match; `leave_location` clears the Selection; `ClearSelection` empties it; a pruned template selection is adopted
    - On every change send `HostUpdate::Selection(SelectionSummary::from_entries(..))` over the Shell_Entry_List entries
    - _Requirements: 15.1, 15.2, 15.3, 15.4, 15.5, 15.6, 15.9, 15.10, 15.11, 15.13_
  - [x] 14.2 Implement select all (`update/selection.rs`)
    - With a Template_State, `view_model::selection::select_all(&current, &order)` over `state.display().entry_ids`; without one, select every visible location entry
    - _Requirements: 15.7, 15.8_
  - [x] 14.3 Write the selection property test (`crates/app/tests/e2e/prop_selection.rs`)
    - **Property 6: Selection is always a subset of live ids**; required because 15.12 is a "FOR ALL" criterion
    - **Validates: Requirements 15.2, 15.4, 15.5, 15.6, 15.12**
    - _Requirements: 15.12, 15.2, 15.4, 15.5, 15.6_
  - [x] 14.4 Write the selection example tests (`crates/app/tests/e2e/selection_rules.rs`)
    - `SelectAll` with and without a Template_State; the summary counts files, folders and bytes; a renamed selected id is replaced; the plugin's `data.selection` equals the Shell's Selection
    - _Requirements: 15.3, 15.7, 15.8, 15.11, 15.13_
  - [x]* 14.5 Write property test for select all (`crates/app/tests/e2e/prop_select_all.rs`)
    - **Property 7: Select-all covers exactly the visible entries**
    - Would otherwise cover 15.7 and 15.8, which the required example tests of task 14.4 and the scenario of task 22.4 cover instead
    - **Validates: Requirements 15.7, 15.8**

- [ ] 15. Clipboard (new `update/clipboard.rs`)
  - [x] 15.1 Implement Copy and Cut (`update/clipboard.rs`, `update/folder.rs`, `update/mod.rs`)
    - Resolve the Selection to `VfsPath`s with `Runtime::resolve`, set the mode and paths, and send `HostUpdate::Clipboard` with the count and mode
    - In `Cut` mode, `rebuild_store` calls `set_cut` with the ids whose `Entry.path` is in the Clipboard; replacing the Clipboard clears the old dimming; the system clipboard is never touched
    - Task 16.5 adds the rules that apply after a paste
    - _Requirements: 16.1, 16.2, 16.3, 16.4, 16.7, 16.8_
  - [x] 15.2 Write the clipboard tests (`crates/app/tests/e2e/clipboard_rules.rs`)
    - Copy and Cut set mode and paths; an empty Selection changes nothing; `set_cut` ids follow store rebuilds; replacing the Clipboard clears the dimming; nothing reads or writes the system clipboard
    - _Requirements: 16.1, 16.2, 16.3, 16.4, 16.7, 16.8_

- [ ] 16. Operation queue and file operations (new `update/operations.rs`)
  - [x] 16.1 Implement the queue and the operation task (`update/operations.rs`, `command.rs`, `message.rs`, `state.rs`, `update/mod.rs`)
    - Add the cancel token to `RunningOp`; FIFO `VecDeque<OperationRequest>` with at most one running
    - `Command::StartOperation` calls `Vfs::start` on the Async_Runtime; one task keeps the `OperationHandle` until `next` returns `None`, selecting between `next()` and the cancel token
    - A `start` error raises a danger notification saying no file was touched, then starts the next operation; `HostRequest::CancelOperation` cancels and keeps the queue; the operation ends on `Finished` with any `cancelled` value; after an operation, list the Location again when the Live_State is not `Live` (also the re-list that Requirement 18.12 needs)
    - _Requirements: 17.1, 17.2, 17.3, 17.4, 17.5, 17.9, 17.13, 18.12_
  - [x] 16.2 Implement progress, the report and the notification (`update/operations.rs`)
    - Send `HostUpdate::Operation { status: Some(OperationStatus { kind: OperationLabel, items_total, items_done, bytes_total, bytes_done }), queued }` from each `Progress` event and on enqueue; the Frame renders `+N queued` and the percentage (`view_host::frame::status`), so the Shell computes no percentage; accept growing totals and missing `Progress`
    - Collect `ItemFailed` and `Skipped` into the Operation_Report; on `Finished`, raise `view_host::notify::result_notification(kind, completed, failed, skipped, cancelled, raised_at, style)` with `view_host::notify::FailedItem` lists; its Details name each failed source, then each skipped path, then each `remaining` path
    - _Requirements: 17.6, 17.7, 17.8, 17.10, 17.11, 17.12_
  - [x]* 16.3 Write property test for the queue (`crates/app/tests/e2e/prop_queue.rs`)
    - **Property 9: Operation queue runs one at a time in order**
    - Would otherwise cover 17.1, 17.3 and 17.4, which the required example tests of task 16.10 and the scenarios of tasks 22.5 to 22.8 cover instead
    - **Validates: Requirements 17.1, 17.3, 17.4**
  - [x]* 16.4 Write property test for the percentage (`crates/view-host/src/frame/status.rs` test module; `proptest` is already a dev-dependency)
    - **Property 10: Operation percentage**; a test of `operation_percentage` through `operation_text`, because the function is `pub(crate)` and the Shell has no helper of its own
    - Would otherwise cover 17.7, which the existing `operation_text_uses_bytes_before_items`, `operation_text_falls_back_to_items_and_queues` and `operation_text_has_every_verb_and_omits_missing_totals` tests and the required test of task 16.2 cover instead
    - **Validates: Requirements 17.7**
  - [x] 16.5 Implement Paste (`update/operations.rs`, `update/clipboard.rs`)
    - `HostRequest::Paste` enqueues `Copy` or `Move` with the Clipboard paths in order and the Location as destination; no overwrite path and no conflict dialog; an empty Clipboard changes nothing
    - At enqueue time, refuse a Location that equals or lies inside a Clipboard path (PD-5) with the `DestinationInsideSource` notification; a `DestinationInsideSource` from `start` gets the same notification and the next operation starts
    - On `Finished`, select the `Entry.id` matches of every `CompletedItem.result` once `entries()` holds them (after the re-list of task 16.1 when the Live_State is not `Live`); clear the Clipboard after a clean cut, otherwise keep the paths that were not completed (PD-6, a `cut_remainder` helper in `clipboard.rs`); a `NotFound` source reads "It no longer exists"; a move already in place counts as completed
    - _Requirements: 16.5, 16.6, 19.1, 19.2, 19.3, 19.4, 19.5, 19.6, 19.7, 19.8, 18.12_
  - [x]* 16.6 Write property test for the cut remainder (`crates/app/tests/e2e/prop_cut_remainder.rs`)
    - **Property 8: Cut-paste clipboard remainder**
    - Would otherwise cover 16.5 and 16.6, which the required example tests of task 16.10 and the scenario of task 22.6 cover instead
    - **Validates: Requirements 16.5, 16.6**
  - [x] 16.7 Implement Trash and permanent delete (`update/operations.rs`)
    - `HostRequest::Trash` enqueues with no dialog, and its notification uses `completed.len()`; `DeletePermanently` opens `DialogRequest::DeletePermanently { count, names }`, and `ConfirmDeletePermanently` enqueues
    - Items failing with `Unsupported { operation: "trash" }` open `DialogRequest::NoTrash` for exactly those Items; `ConfirmDeleteWithoutTrash` enqueues a permanent delete for them
    - Completed sources leave the Selection and the Clipboard
    - _Requirements: 20.1, 20.2, 20.3, 20.4, 20.5, 20.6, 20.7_
  - [x] 16.8 Implement New folder and Rename (`update/operations.rs`, new `update/names.rs`, `command.rs`, `message.rs`)
    - The prefill chooser in `names.rs` picks `New folder` or the first free `New folder (n)` from `n = 2`, against the Shell_Entry_List's location display names, hidden entries included
    - `CreateFolder` calls `create_dir` with the name as given; `AlreadyExists` on the prefilled name retries with the next name, up to 99 attempts (PD-4), then sends `DialogRejected`; any other error keeps the dialog open with `DialogRejected`; success sends `DialogClosed`, re-lists the Location when the Live_State is not `Live`, and selects the new entry once `Runtime::entries()` holds an entry with the returned `Entry.id`
    - `HostRequest::Rename` requires exactly one selected entry and opens `DialogRequest::Rename { name, is_folder }`; `SubmitRename` calls `rename(path, name)` with the name as given; success closes the dialog, re-lists when not `Live`, and selects the entry with the new `EntryId`; errors keep the dialog open; the Engine's no-op, case-only and no-overwrite rules are relied on
    - _Requirements: 18.1, 18.2, 18.3, 18.4, 18.5, 18.6, 18.7, 18.8, 18.9, 18.10, 18.11, 18.12_
  - [x]* 16.9 Write property test for the New-folder name (`crates/app/tests/e2e/prop_names.rs`)
    - **Property 11: The prefilled New-folder name never collides**
    - Would otherwise cover 18.1 and 18.3, which the required example tests of task 16.10 cover instead
    - **Validates: Requirements 18.1, 18.3**
  - [x] 16.10 Write the operation rule tests (`crates/app/tests/e2e/operation_rules.rs`)
    - Queue: one running, FIFO start order, cancel keeps the queue, a `start` error starts the next operation; `Progress` maps to `HostUpdate::Operation` with growing totals
    - Clipboard after paste: a clean cut clears it, a partial or cancelled cut keeps the paths that did not complete; paste refused inside a Clipboard folder; a `NotFound` source reads "It no longer exists"
    - Trash: `NoTrash` after an `Unsupported { operation: "trash" }` Item and the retry for exactly those Items
    - Names: the prefill picks the first free `New folder (n)` against hidden entries too; the retry stops at 99 attempts; a created or renamed entry is selected only after `entries()` holds it; a stale-generation reply is dropped
    - _Requirements: 8.6, 16.5, 16.6, 17.1, 17.3, 17.4, 17.5, 17.8, 17.9, 18.1, 18.3, 18.4, 18.12, 19.4, 19.5, 19.6, 20.5, 20.6_

- [ ] 17. Opening files (new `opener_impl.rs`, `update/opener.rs`)
  - [x] 17.1 Implement the Opener and `OpenRequested` (`crates/app/src/opener_impl.rs`, `update/opener.rs`, `update/views.rs`, `update/diagnostics.rs`, `command.rs`, `crates/app/Cargo.toml`, `crates/app/tests/e2e/support/mod.rs`, new `support/opener.rs`, `support/driver.rs`)
    - The `Opener` trait, and a default implementation over the `opener` crate (OD1) that passes the native path of the resolved `VfsPath` as one argument, never a command line; `opener` is new, so look up its current version on crates.io
    - Add `opener: Arc<dyn Opener>` to `RunnerCtx`; the driver installs a recording fake
    - The `OpenRequested` arm resolves the id with `Runtime::resolve`: a non-directory goes to `Command::OpenInDefaultApp` on the Async_Runtime, and a directory is navigated into; `None` or `Some((path, None))` is dropped with a `Warning` filed through `record_runtime_diagnostic`; an Opener failure raises a danger notification
    - `HostRequest::OpenPluginDirectory` opens `ConfigDir.user_plugins` through the Opener
    - No Opener code in `engine-core`; no plugin-supplied string reaches the OS
    - _Requirements: 12.8, 12.9, 22.1, 22.2, 22.3, 22.4, 22.5, 22.6, 22.8_
  - [x] 17.2 Write the Opener tests (`crates/app/tests/e2e/opener.rs`)
    - A file reaches the fake with the resolved path; a folder navigates; a failure raises the notification and leaves the state unchanged; a stale id files a `Warning`; `OpenPluginDirectory` reaches the fake with the user plugin directory
    - _Requirements: 12.8, 12.9, 22.1, 22.2, 22.3, 22.5, 22.8_

- [ ] 18. Settings storage (`settings.rs`, new `update/settings.rs`)
  - [x] 18.1 Implement the Settings serde types, parse and print (`crates/app/src/settings.rs`, `Cargo.toml`, `crates/app/Cargo.toml`)
    - Add `serde` with the `derive` feature, new to the workspace (look up the current version on crates.io), and use `toml` from the workspace
    - Add `Serialize` and `Deserialize` to the `Settings` of task 2.3 with `#[serde(default)]` and no `deny_unknown_fields`; add the mirror enums `ThemeSetting` and `DensitySetting` (the `view_model` types derive no serde traits) with conversions to `ThemeChoice` and `Density`
    - On read, clamp `font_scale` to the nearest `FontScale::STEPS` value and `sidebar_width` with `SidebarWidth::clamped`; write only accepted values; assemble the Frame's `DisplaySettings`
    - _Requirements: 23.8, 23.9, 23.10_
  - [x] 18.2 Write the settings property test (`settings.rs` test module)
    - **Property 12: Settings round trip and unknown-key tolerance**; required because 23.9 names a round-trip property
    - **Validates: Requirements 23.9, 23.10**
    - _Requirements: 23.9, 23.10, 23.8_
  - [x] 18.3 Implement load and store (new `update/settings.rs`; `command.rs`, `message.rs`, `update/folder.rs`, `update/mod.rs`)
    - Boot issues `Command::LoadSettings` on the Async_Runtime and uses defaults until it completes; a missing file gives defaults; an unparseable file gives defaults, is renamed to `<name>.bad` (PD-8), and raises a warning
    - `Command::StoreSettings` writes a temporary file and renames it over the target (PD-9); a failed write raises a warning and keeps the in-memory value
    - Store on `ShowHiddenChanged`; always under the Config_Directory from task 2.7
    - Detect a display-settings change by copying `state.frame.settings` before each `view_host::reduce` call and comparing it with the value after, because `SetTheme`, `SetFontScale` and `SetDensity` assign the field and emit no request; on a difference, update `Settings` and issue `StoreSettings`
    - `sidebar_width` changes on every drag move: while `frame.sidebar_dragging` is true, store nothing; on `DragEnded`, compare against the last stored `Settings` and issue one `StoreSettings` for the whole drag
    - _Requirements: 9.7, 23.1, 23.2, 23.3, 23.4, 23.5, 23.6, 23.7, 23.11_
  - [x] 18.4 Write the settings tests (`crates/app/tests/e2e/settings.rs`)
    - In a temporary Config_Directory: a missing file gives defaults; `.bad` recovery with a warning; a write failure keeps the in-memory value; a failed rename leaves the old file intact; nothing is written outside the temporary directory
    - Defaults apply until the read completes and the read values replace them; a theme change issues one `StoreSettings`; a sidebar drag with many moves issues no write while dragging and exactly one write on `DragEnded`; `ShowHiddenChanged` stores the flag
    - _Requirements: 9.7, 23.1, 23.2, 23.3, 23.4, 23.5, 23.6, 23.7, 23.11_

- [ ] 19. Bounded teardown (new `update/teardown.rs`)
  - [x] 19.1 Implement teardown (`update/teardown.rs`, `app.rs`, `main.rs`, `command.rs`, `message.rs`, `update/mod.rs`)
    - Set `.exit_on_close_request(false)` and subscribe to `window::close_requests()`; a close request (a new `Lifecycle` variant) enters `Phase::TearingDown`
    - Concurrently from window close: take `state.plugin` and call `shutdown_with_deadline(close + 2 s)` on a `std::thread` (PD-1), logging `live_workers` when above 0; cancel the running operation and wait for `Finished` until close + 3 s (PD-2), else log the kind and the latest `Progress.current`; close every Watch and complete or abandon a pending settings write
    - Then call `iced::exit()`; after the Iced loop returns, `main.rs` calls the Async_Runtime's `shutdown_timeout(1 s)`; the total stays within 5 s
    - _Requirements: 3.1, 3.2, 3.3, 3.4, 3.5, 3.6, 3.8_
  - [x] 19.2 Write the teardown tests with a hung read (`crates/app/tests/e2e/teardown.rs`)
    - A worker blocked in a fake hung `require` read (the `test-hooks` seams of task 1.5) and an operation held by `GatedPlatform`: teardown ends within 5 s, logs `live_workers > 0`, and logs the operation kind and current source; required because 3.7 mandates this test
    - _Requirements: 3.2, 3.5, 3.6, 3.7, 14.4_

- [ ] 20. Run instructions
  - [x] 20.1 Check `make run` (`Makefile`)
    - `make run` already calls `cargo run -p $(APP)`; confirm that it builds and starts `morph`, and change the target only if it does not
    - _Requirements: 24.1_
  - [x] 20.2 Write the README "Getting started" section (`README.md`)
    - Replace the line saying there is no application behaviour yet; list prerequisites and clean-checkout commands for Linux and Windows, where plugins are looked up, where the Settings_File is stored, and the `--config-dir` parameter
    - _Requirements: 24.2, 24.4_

- [x] 21. Checkpoint - Ensure all tests pass
  - Ensure all tests pass, ask the user if questions arise.

- [ ] 22. End-to-end suite (`crates/app/tests/e2e/`)
  - [x] 22.1 Build the scenario harness (`crates/app/tests/e2e/support/mod.rs`, new `support/scenario.rs`)
    - A helper runs each scenario against the Fake_Provider (wrapped in the Recording_Vfs, asserting no call on the driving thread) and against a real temporary directory, always with a temporary Config_Directory
    - A `sorted()` helper is used before every assertion; a skip-with-reason helper covers OS features that are absent
    - _Requirements: 26.1, 26.2, 26.13, 26.14, 25.2_
  - [x] 22.2 Scenario: navigation through Places, breadcrumbs, Back, Forward and Up, asserting Location and History after each step (`scenario_navigation.rs`)
    - _Requirements: 26.3_
  - [x] 22.3 Scenario: toggle hidden, then filter by name, asserting the Visible_Entries and the item count (`scenario_hidden_filter.rs`)
    - _Requirements: 26.4_
  - [x] 22.4 Scenario: multi-select, asserting the status-bar counts (`scenario_multi_select.rs`)
    - _Requirements: 26.5_
  - [x] 22.5 Scenario: copy and paste into the source folder, asserting `report (1).pdf` (`scenario_copy_paste.rs`)
    - _Requirements: 26.6_
  - [x] 22.6 Scenario: cut and paste, moving entries and clearing the Clipboard (`scenario_cut_paste.rs`)
    - _Requirements: 26.7_
  - [x] 22.7 Scenario: rename an entry, then create a new folder (`scenario_rename_new_folder.rs`)
    - _Requirements: 26.8_
  - [x] 22.8 Scenario: Trash, then Shift+Delete with its confirmation (`scenario_delete.rs`)
    - On Linux, the real-directory variant re-executes the test binary with `XDG_DATA_HOME` inside a `TempDir`, as `engine-platform-linux/tests/linux_trash.rs` does; on Windows it runs only when `MORPH_WINDOWS_TRASH_TESTS=1`
    - _Requirements: 26.9, 26.15_
  - [x] 22.9 Scenario: a file created outside Morph appears without a user action (`scenario_external_create.rs`)
    - _Requirements: 26.10, 8.13_
  - [x] 22.10 Scenario: a folder without permission shows the cannot-open state with Back enabled (`scenario_no_permission.rs`)
    - Skipped with a reason where the OS cannot deny access to the test user
    - _Requirements: 26.11_
  - [x] 22.11 Scenario: a Fixture_Plugin whose `render` raises shows the failure state while the Frame keeps responding (`scenario_render_raises.rs`, new `crates/app/tests/e2e/fixtures/plugins/raising-render/`)
    - _Requirements: 26.12_
  - [x] 22.12 Scenario: an expanded tree folder renamed from outside stays expanded with children from the new path (`scenario_renamed_expanded.rs`)
    - _Requirements: 26.16_
  - [x] 22.13 Prove the Recording_Vfs check (`scenario_recording.rs`)
    - A deliberate `Vfs` call on the driving thread fails the test, and the failure names the call; the test covers only `Vfs` calls
    - _Requirements: 25.2, 25.3, 25.4_

- [ ] 23. Documentation and quality gates
  - [x] 23.1 Write `docs/specs/integration.md`
    - Covers App_State, the flow from Frame message to Command to Shell message, the Response_Pump, the Plugin_Directories, the Clipboard, the Operation_Queue, opening files, and settings storage
    - Records the final OD1 to OD4 resolutions and the final values of PD-1 to PD-6 and PD-8 to PD-10 with their rationale, taken from the merged code (PD-7 was withdrawn)
    - Lists each filesystem call with the Command that makes it and its thread
    - States that the Recording_Vfs test does not cover Location_API calls and names the plugin-host tests of 28.7 as their coverage; states that it takes precedence over `requirements.md` once merged
    - _Requirements: 1.2, 1.3, 1.4, 1.5, 2.11, 25.4_
  - [x] 23.2 Run the quality gates on this host
    - `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`; report the observed results
    - Confirm that `crates/app` has no `unwrap()` or `expect()` on filesystem, plugin or user input, that `anyhow` is used nowhere outside `crates/app`, and that `dependency_direction.rs` passes
    - _Requirements: 27.3, 27.4, 27.5_
  - [x] 23.3 Final checkpoint - Ensure all tests pass
    - Ensure all tests pass, ask the user if questions arise.
    - _Requirements: 1.1_

- [ ] 24. Developer and manual steps
  - [x] 24.1 Run the suite on the Windows machine
    - **Not automatable by the agent.** The developer commits and pushes the branch to `origin`, then runs `node tests/windows/windows-test.mjs status`, `test -p morph` and the full `test`; if the machine is unreachable, fall back to `./tests/vm/windows/vm.sh test`
    - _Requirements: 26.14, 27.2_
  - [ ] 24.2 Recycle Bin group, only if Windows trash code changed
    - **Not automatable by the agent.** Run `node tests/windows/windows-test.mjs test --trash` only if the change touched `engine-platform-windows/src/trash*.rs`, `recycle_policy.rs`, the Trash path of `engine-fs-local/src/ops/` or `recycle_bin.rs`; tell the developer first, since someone may need to answer a dialog; otherwise record that the run was not needed
    - _Requirements: 26.15_
  - [x] 24.3 Manual Linux check: double-click a file
    - **Not automatable by the agent.** On a Linux desktop, double-click a file in Morph and record the result in Jira story MOR-25
    - _Requirements: 22.7_
  - [x] 24.4 Manual Linux check: README from a clean checkout
    - **Not automatable by the agent.** Follow the README "Getting started" steps on Linux from a clean checkout, confirm that the window opens on the home folder, and record the result in MOR-25
    - _Requirements: 24.3_
  - [ ] 24.5 Push to GitHub and merge
    - **Not automatable by the agent.** A developer step: confirm `.kiro/specs/app-shell/` and `docs/specs/integration.md` are committed, make sure the spec merged no later than the implementation, push to the GitHub remote, and merge
    - _Requirements: 1.1_
  - [ ] 24.6 Read the Linux CI results
    - **Not automatable by the agent.** After the push, read the Linux job of `.github/workflows/ci.yml` and record whether the Quality_Gates passed; fix and repeat if they failed
    - _Requirements: 27.1, 26.14_

## Notes

- Tasks marked `*` are optional property tests (Properties 2, 3, 5, 7, 8, 9, 10, 11). None of the criteria they validate is a "FOR ALL" criterion, and each names the required task that covers those criteria instead. Every other test task is required.
- No task covers 25.1 on its own: it is a merged stub whose content lives in 1.4, which task 23.1 covers.
- Tasks 1.x touch only `plugin-host` and run beside tasks 2.1 to 2.6. Task 2.3 follows 1.1 because `AppState` holds a `LocationEntries`. Every app task that calls `record_runtime_diagnostic` or `shutdown_with_deadline` comes after the task that adds the method.
- The single implementing tasks: Places in 6.4; template `refresh` and `discard` in 10.3; child cleanup on leaving a Location in 5.3; the store rebuild and the `Listing` and `Watch` updates in 5.3; the Windows watch case has no task. Later tasks hook into these and do not reimplement them.
- Requirement 8.5 says to rebuild the store after every `apply_event`, and 8.10 says that after `RescanRequired` the store is rebuilt once the re-list completes. Task 5.4 follows 8.10 for `RescanRequired` so the view does not flash empty.
- Requirement 11.2 says the Shell re-sends `Views` "from the `ViewChoice` that `Runtime::offered_views` now reports", but `offered_views()` returns `Vec<OfferedView>` and no active address. Task 10.1 builds the update from that list and the address it just passed to `choose_view`.
- Tasks 4 to 19 share `command.rs`, `message.rs` and `update/mod.rs`, so their implementation tasks run one after another. Only test tasks in separate files overlap.
- Task 23.1 comes after the code on purpose, so it records the decisions as implemented and the real table of filesystem calls.

## Task Dependency Graph

```json
{
  "waves": [
    { "id": 0, "tasks": ["1.1", "2.1"] },
    { "id": 1, "tasks": ["1.2", "1.3", "2.2"] },
    { "id": 2, "tasks": ["1.4", "1.5", "2.3"] },
    { "id": 3, "tasks": ["1.6", "1.7", "2.4", "2.5"] },
    { "id": 4, "tasks": ["1.8", "2.6"] },
    { "id": 5, "tasks": ["2.7"] },
    { "id": 6, "tasks": ["2.8"] },
    { "id": 7, "tasks": ["2.9"] },
    { "id": 8, "tasks": ["2.10"] },
    { "id": 9, "tasks": ["3"] },
    { "id": 10, "tasks": ["4.1"] },
    { "id": 11, "tasks": ["4.2"] },
    { "id": 12, "tasks": ["4.3", "5.1"] },
    { "id": 13, "tasks": ["5.2", "5.3"] },
    { "id": 14, "tasks": ["5.4"] },
    { "id": 15, "tasks": ["5.5", "6.1"] },
    { "id": 16, "tasks": ["6.2"] },
    { "id": 17, "tasks": ["6.4"] },
    { "id": 18, "tasks": ["6.3", "6.5"] },
    { "id": 19, "tasks": ["7.1"] },
    { "id": 20, "tasks": ["7.2", "7.3"] },
    { "id": 21, "tasks": ["8"] },
    { "id": 22, "tasks": ["9.1"] },
    { "id": 23, "tasks": ["9.2", "9.3", "10.1"] },
    { "id": 24, "tasks": ["10.2"] },
    { "id": 25, "tasks": ["10.3"] },
    { "id": 26, "tasks": ["10.4", "11.1"] },
    { "id": 27, "tasks": ["11.2"] },
    { "id": 28, "tasks": ["11.3", "12.1"] },
    { "id": 29, "tasks": ["12.2", "13.1"] },
    { "id": 30, "tasks": ["13.2", "14.1"] },
    { "id": 31, "tasks": ["14.2"] },
    { "id": 32, "tasks": ["14.3", "14.4", "14.5", "15.1"] },
    { "id": 33, "tasks": ["15.2", "16.1"] },
    { "id": 34, "tasks": ["16.2"] },
    { "id": 35, "tasks": ["16.3", "16.4", "16.5"] },
    { "id": 36, "tasks": ["16.6", "16.7"] },
    { "id": 37, "tasks": ["16.8"] },
    { "id": 38, "tasks": ["16.9", "16.10", "17.1"] },
    { "id": 39, "tasks": ["17.2", "18.1"] },
    { "id": 40, "tasks": ["18.2", "18.3"] },
    { "id": 41, "tasks": ["18.4", "19.1"] },
    { "id": 42, "tasks": ["19.2", "20.1", "20.2"] },
    { "id": 43, "tasks": ["21"] },
    { "id": 44, "tasks": ["22.1"] },
    { "id": 45, "tasks": ["22.2", "22.3", "22.4", "22.5", "22.6", "22.7", "22.8", "22.9", "22.10", "22.11", "22.12", "22.13"] },
    { "id": 46, "tasks": ["23.1"] },
    { "id": 47, "tasks": ["23.2"] },
    { "id": 48, "tasks": ["23.3"] },
    { "id": 49, "tasks": ["24.1", "24.2", "24.3", "24.4"] },
    { "id": 50, "tasks": ["24.5"] },
    { "id": 51, "tasks": ["24.6"] }
  ]
}
```
