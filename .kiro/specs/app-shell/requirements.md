# Requirements Document

Feature: app-shell, Jira MOR-25 "Integration: app shell wiring, end to end".

## Introduction

`crates/app/src/main.rs` is an empty `main()`. MOR-25 turns it into Morph: a real window that opens a real folder and lists real files. The app shell wires the engine (`engine-core`, `engine-fs-local` and the platform crate for the current OS), the Plugin_Host and the Frame (`view-host`) together. It adds navigation, host-owned selection, Morph's own clipboard, file operations, opening files in their default application, and per-user settings storage.

The shipped plugins `default-explorer` and `notes` belong to MOR-26. This story uses fixture plugins. Dependencies MOR-17, MOR-18, MOR-20, MOR-21, MOR-22, MOR-23 and MOR-24 are Done. The story blocks MOR-26.

The story also requires `docs/specs/integration.md`. That document is written later and is not created by this spec. Requirement 1 records what it must cover.

The shell stays domain-agnostic. It never learns what a "paper" or a "repository" is; content-specific behaviour belongs to plugins (`product.md`).

Four decisions are open and recorded in "Open Decisions" below rather than settled here: how to open a file in its default application, how to find per-user directories, how a release build finds bundled plugins, and how to bound the plugin host's Rust-side reads. Requirements that depend on them are written against the outcome and cite the decision.

**What the Shell relies on rather than re-implements.** The Engine already guarantees several behaviours, and the requirements below state them as "the Shell relies on" or "the Shell surfaces" instead of asking the Shell to repeat them:

- Conflict naming: Keep_Both is the Engine's only conflict policy; it picks `name (1)`, `name (2)` … up to `(9999)` and never overwrites (engine.md §5.6 rule 1, §5.8). `OperationRequest` has no policy field.
- Request validation: `start` refuses a copy or move into a source or one of its descendants with `DestinationInsideSource`, a root source with `InvalidPath`, and a destination that is not a folder with `NotDirectory`, before touching anything (engine.md §5.6 step 1). The check compares canonical paths (`engine-fs-local/src/ops/plan.rs`). A missing source does not reject the request; it fails as one Item (`ItemFailed`).
- Data safety: rollback of failed and cancelled items, no link following, no overwrite on rename, no-op rename to the current name (engine.md §5.5, §5.6).
- Name rules: `create_dir` and `rename` refuse a name that breaks engine.md §5.7 with `InvalidName` and a `NameRule` before any filesystem call, and a taken name with `AlreadyExists`. Neither trims nor picks another name (engine.md §5.5). One exception: a `rename` to the unchanged name is a no-op that returns before name validation (engine.md D21), so it never fails on a name rule.

The Plugin_Host's location API (`crates/plugin-host/src/location.rs`) also already keeps the Entry_Model by the engine.md §4.6 apply rule, applies the hidden rule and the name filter itself, prunes its copy of the selection, drops children of an id that dies, remembers the view choice per Location for the Plugin_Runtime's lifetime, and discards replies of ended sessions and instances. The Shell drives that API; it does not duplicate it. The Shell reads the model back through a new accessor, `Runtime::entries()`, instead of keeping a second apply-rule implementation.

**Plugin-host changes MOR-25 makes.** The Shell needs three additive public methods on `plugin_host::Runtime` that do not exist yet: `entries()` (Session_Id projection of the model), `record_runtime_diagnostic` (Shell-filed diagnostics) and `shutdown_with_deadline` (bounded teardown). Requirement 28 states their contracts. Existing methods, `shutdown()` and `ShutdownReport` keep their current behaviour.

**Proposed defaults.** Values the ticket does not specify are marked "(proposed default PD-n)" and collected under "Proposed Defaults" at the end. The design may adjust each one and must record the final value in the Integration_Spec.

Out of scope: shipping `default-explorer` and `notes` (MOR-26); persisting the per-folder view choice across app restarts, the context menu (V-018) and thumbnails (V-019); watching expanded tree folders (V-021); the system clipboard, drag and drop, and tabs.

## Glossary

- **Repository**: the Morph git repository at its root.
- **Shell**: the `morph` binary crate `crates/app`, the only crate that depends on `view-host`, `plugin-host` and the engine crates together.
- **App_State**: the single value the Shell's update function owns: location, History, Shell_Entry_List, Selection, Clipboard, Operation_Queue, settings, the Plugin_Runtime as `Option<plugin_host::Runtime>`, the Active_Instance, the offered views, and the Frame_State.
- **Update_Function**: the Shell function that applies one Shell message to App_State and returns Commands. It performs no I/O; its only calls outside App_State are the Location_API calls of Requirement 2.6.
- **Command**: a description of asynchronous work the Update_Function asks the Async_Runtime to perform. Running a Command yields zero or more Shell messages.
- **Async_Runtime**: the tokio runtime the Shell owns, on which every Command runs.
- **Plugin_Runtime**: the `plugin_host::Runtime` value the Shell holds. In this document `Runtime::<name>` always names a method of `plugin_host::Runtime`.
- **UI_Thread**: the thread that runs the Iced event loop, the Update_Function and view drawing.
- **Engine**: the `engine_core::Vfs` implementation the Shell uses (the "FileSystemProvider" of `tech.md`), `LocalFs` over the platform crate (`engine-platform-linux` or `engine-platform-windows`) for the current OS.
- **Fake_Provider**: `LocalFs` over `FakePlatform`, the in-memory platform behind the `testing` feature of `engine-fs-local`, which the contract suite also runs against.
- **Frame**: the window frame drawn by `view-host` (view.md §4).
- **Frame_State**: `view_host::FrameState`.
- **Host_Request**: a `view_host::HostRequest` the Frame asks the Shell to perform.
- **Host_Update**: a `view_host::HostUpdate` the Shell sends to the Frame.
- **Plugin_Host**: the crate `crates/plugin-host`.
- **Plugin_Worker**: the OS thread that owns one plugin's Lua state (plugin.md §13).
- **Fixture_Plugin**: a plugin under a test directory used instead of the shipped plugins.
- **Plugin_Directories**: the ordered list of directories the Shell passes to the Plugin_Host as `RuntimeConfig::plugin_roots` (plugin.md §5.3).
- **Responses**: the `plugin_host::Responses` receiver (`tokio::sync::mpsc::UnboundedReceiver<Response>`) that `Runtime::start` returns beside the Plugin_Runtime.
- **Response_Pump**: the Async_Runtime task that reads Responses and turns each `Response` into one Shell message.
- **Location**: the folder currently shown.
- **History**: the Shell's navigation history of `VfsPath` values: a back stack and a forward stack, each capped at 256 entries with the oldest entry evicted first, updated by the same visit, back and forward rules as `view_host::History` (`crates/view-host/src/frame/state.rs`).
- **Place**: an entry of the Places sidebar, built from `roots()` (view.md §4.3).
- **Watch**: an `engine_core::WatchHandle` on the Location, opened with `WatchOptions { recursive: false, .. }` (engine.md §4.6, §5.3, §5.4). The Shell watches only the Location.
- **Live_State**: `view_host::WatchState`: `Inactive` (watching is not available here), `Live`, or `NotLive` with a reason (view.md §4.4).
- **Location_Session**: the Plugin_Host's session for the open Location, opened with `Runtime::open_location` and ended by the next `open_location` or by `close_location`.
- **Session_Id**: a `plugin_host::SessionId`, the id the Plugin_Host issues for an entry of the open Location_Session. Templates, plugins and the Selection name entries only by Session_Id.
- **Location_API**: the in-memory `plugin_host::Runtime` methods the Update_Function calls directly: `open_location`, `close_location`, `add_page`, `apply_event`, `add_child_page`, `collapse`, `set_selection`, `set_filters`, `resolve`, `offered_views`, `choose_view`, `observe`, `deliver_action`, `views`, `plugins`, `diagnostics`, `runtime_diagnostics`, `reload`, and the Requirement 28 additions `entries` and `record_runtime_diagnostic`. `start`, `shutdown` and `shutdown_with_deadline` are not part of it.
- **Location_Entries**: the `plugin_host::LocationEntries` value that `Runtime::entries()` returns (Requirement 28.1). Its `location` field holds every live entry of the Location as a `(Session_Id, Entry)` pair in model order; its `children` field holds, for each expanded folder, the pair `(folder Session_Id, live children as (Session_Id, Entry) pairs in page order)`. Both fields include hidden entries and apply no Filters. In this document, "an entry of `Runtime::entries()`" and "appears in `Runtime::entries()`" mean a pair in `location` or in the child list of any folder in `children`.
- **Shell_Entry_List**: the Shell's copy, in App_State, of the last Location_Entries: the `location` entries and the `children` grouped by expanded folder, hidden entries included, each with its engine `Entry` (and so its `EntryId`, `VfsPath` and hidden flag). "The Shell_Entry_List's location entries" means its `location` field.
- **Filters**: `plugin_host::Filters`, the show-hidden flag and the name query.
- **Visible_Entries**: the entries of the Shell_Entry_List, in `location` and in each `children` group, that pass the Filters: an entry is visible when it is not hidden or show-hidden is on, and `view_model::filter::name_matches(display_name, query)` returns true. This is the rule `plugin-host/src/model.rs` `FilterMatcher` applies to `data.entries` and `data.children`.
- **Entry_Store**: the `view_host` template `EntryStore` (`crates/view-host/src/template/store.rs`), keyed by Session_Id, which the Shell fills only with `set_entries`, `set_children`, `drop_children` and `set_cut`. It holds only Visible_Entries, as `StoreEntry` values without path or hidden flag.
- **Template_State**: the `view_host` `TemplateState` of the active Template_Node, created with `TemplateState::create`, kept across later definitions with `keep`, updated after each Entry_Store change with `refresh`, and ended with `discard` (view-templates Q14).
- **Template_Output**: a `view_host::TemplateOutput`: `Selection`, `Action`, `Expand`, `Collapse`, `Frame` or `Note`.
- **Display_Order**: the row order a Template_State computes from the Entry_Store (view.md §6.1).
- **Selection_Model**: the `view_model` selection functions the templates use, including select-all (view-templates Requirement 10).
- **Active_Instance**: the `ViewInstanceId` and the Render_Id (`plugin_host::Seq`) of the `LocationEvent::Rendered` whose definition is on screen.
- **Selection**: the set of Session_Ids of the selected entries, with the anchor and focus, that the Shell owns for the Location.
- **Clipboard**: Morph's own clipboard: a mode (`Copy` or `Cut`) and a list of `VfsPath` values. It holds paths, not Session_Ids, because a Session_Id ends with its Location_Session. It is not the system clipboard.
- **Operation_Queue**: the ordered list of pending `OperationRequest` values, of which at most one runs.
- **Operation_Summary**: the engine's `OperationSummary` carried by `OperationEvent::Finished`: `completed` (one `CompletedItem { source, result }` per succeeded Item, in request order), `failed` and `skipped` counts, and `cancelled` (engine.md §4.8).
- **Operation_Report**: the `ItemFailed { source, error, remaining }` and `Skipped { path, error }` events the Shell collects while one operation runs. The Operation_Summary carries only counts, so failed and skipped paths come from these events.
- **Item**: one top-level source of an operation, after the Engine collapses duplicates (engine.md §4.8).
- **Keep_Both**: the Engine's only conflict policy, which names a pasted Item `name (1)`, `name (2)` and so on, up to `(9999)` (engine.md §5.8).
- **Opener**: the Shell component that opens a file in its default application.
- **Settings_File**: the per-user configuration file holding display settings and the show-hidden flag.
- **Config_Directory**: the per-user directory that holds the Settings_File and the user plugin directory. The Shell receives it as a startup parameter (Requirement 23.11).
- **Session_View_Choice**: the per-folder view choice the Plugin_Runtime remembers for each Location until the app exits (`Runtime::choose_view`).
- **Diagnostic_Set**: the diagnostics of `Runtime::runtime_diagnostics()` together with `Runtime::diagnostics(id)` for every plugin `Runtime::plugins()` lists.
- **Issue_Count**: the number of diagnostics in the Diagnostic_Set whose severity is `Warning` or `Error` (proposed default PD-10). `view-host` draws whatever count the Shell sends in `HostUpdate::Issues` and counts nothing itself (`frame/reduce.rs`, `frame/status.rs`).
- **Headless_Driver**: a test harness that sends Shell messages to the Update_Function, runs the returned Commands against a provider, and asserts on App_State and Frame_State without opening a window. It lives in a support module of the e2e test target under `crates/app/tests/e2e/`.
- **Recording_Vfs**: a `Vfs` wrapper around a provider, in the same support module as the Headless_Driver, whose methods record the calling thread and fail the test when a call runs on the thread that drives the Update_Function.
- **E2E_Suite**: the scenarios of Requirement 26, run through the Headless_Driver.
- **Integration_Spec**: `docs/specs/integration.md`.
- **Quality_Gates**: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
- **Windows_VM**: the provisioned Windows test VM driven by `tests/vm/windows/vm.sh`.
- **Windows_Machine**: the developer's Windows machine reached through `tests/windows/windows-test.mjs` (`AGENTS.md`), the default for Windows test runs; the Windows_VM is its fallback.
- **Proposed_Default**: a value the ticket does not specify, chosen in this document and marked "(proposed default PD-n)"; the design may adjust it.

## Requirements

### Requirement 1: Specification documents

**User Story:** As a judge or a contributor, I want the integration design written down before the code, so that I can see the specs drove the implementation.

#### Acceptance Criteria

1. THE Repository SHALL contain `.kiro/specs/app-shell/` with `requirements.md`, `design.md` and `tasks.md` merged before the Shell's implementation is merged.
2. THE Integration_Spec SHALL describe App_State, the message flow from Frame message to Command to Shell message, the Response_Pump, the Plugin_Directories, the Clipboard, the Operation_Queue, opening files, and settings storage.
3. THE Integration_Spec SHALL record the resolution of each open decision OD1 to OD4, and the final value of each proposed default from PD-1 to PD-10 except the withdrawn PD-7, with its rationale.
4. THE Integration_Spec SHALL list, for each filesystem call the Shell makes, the Command that performs it and the thread it runs on (this criterion also absorbs former 25.1).
5. WHEN the Integration_Spec and this document disagree, THE Integration_Spec SHALL take precedence once it is merged.

### Requirement 2: Application and runtime

**User Story:** As a user, I want Morph to open a window on a real folder, so that I see my real files.

#### Acceptance Criteria

1. WHEN the user starts the Shell, THE Shell SHALL open one Iced window containing the Frame.
2. WHEN the Shell starts without a path argument, THE Shell SHALL navigate to the `path` of the first `Root` whose `kind` is `RootKind::Home` in the result of `roots()`.
3. IF `roots()` returns no `RootKind::Home` root, or listing that root fails, THEN THE Shell SHALL navigate to the first other `Root` returned by `roots()`.
4. THE Shell SHALL construct the Engine as `LocalFs` over the platform crate for the current OS, selected at compile time.
5. THE Shell SHALL run every Command on the Async_Runtime.
6. THE Update_Function SHALL be a function of App_State and one Shell message that performs no filesystem call, no blocking wait and no plugin call, with the Location_API as the single exception: the Update_Function calls the Location_API methods of the Plugin_Runtime directly, because they only update in-memory state, take short internal locks and queue messages to Plugin_Workers (Requirement 28.6).
7. THE Shell SHALL perform no filesystem call on the UI_Thread, including listing, stat, reads, Settings_File reads and writes, plugin-directory discovery and `Runtime::start`.
8. THE Shell SHALL keep `engine-core` free of any dependency on the Shell, the Frame, the Plugin_Host or an Opener implementation.
9. THE Shell SHALL pass no raw platform handle, open file descriptor or `mlua::Lua` value across a crate boundary.
10. THE App_State SHALL hold the Plugin_Runtime as `Option<plugin_host::Runtime>`, because `Runtime::shutdown_with_deadline` consumes the value and `Drop for Runtime` blocks in `shutdown_inner` until every Plugin_Worker is joined (`crates/plugin-host/src/runtime.rs`).
11. THE Integration_Spec SHALL state that the Recording_Vfs test of Requirement 25 does not cover the Location_API calls, because those calls do not pass through `Vfs`, and SHALL name the plugin-host tests of Requirement 28.7 as their coverage.

### Requirement 3: Bounded shutdown

**User Story:** As a user, I want Morph to exit when I close the window, so that a stuck plugin never leaves a zombie process (MOR-19 review F1).

#### Acceptance Criteria

1. WHEN the window closes, THE Shell SHALL take the Plugin_Runtime out of App_State and call `Runtime::shutdown_with_deadline` on a thread other than the UI_Thread with a deadline 2 seconds after window close (proposed default PD-1).
2. IF the `ShutdownReport` of criterion 1 reports `live_workers` above 0, THEN THE Shell SHALL log that count and finish teardown without waiting for those Plugin_Workers.
3. WHEN the steps of criteria 1, 4 and 8 have each ended or reached their limits, THE Shell SHALL shut down the Async_Runtime with a timeout of 1 second (proposed default PD-1).
4. WHEN the window closes while an operation runs, THE Shell SHALL call `OperationHandle::cancel` and wait for its `Finished` event at most 3 seconds after window close (proposed default PD-2), concurrently with criterion 1, so that the Engine's rollback of the current Item (engine.md §5.6 rule 3) completes before the process exits.
5. IF the running operation has not sent `Finished` when the wait of criterion 4 expires, THEN THE Shell SHALL log the operation kind and the `current` source of its latest `Progress` event, and finish teardown.
6. THE Shell SHALL complete teardown within 5 seconds of window close (proposed default PD-2), including when a Plugin_Worker is blocked in a hung filesystem read; the limits of criteria 1, 3 and 4 run as 1 and 4 concurrently from window close, then 3, which totals at most 4 seconds.
7. THE Shell SHALL cover criteria 2 and 6 with a test that uses a fake hung read.
8. WHEN the window closes, THE Shell SHALL close every Watch and complete or abandon any pending Settings_File write, concurrently with criteria 1 and 4 and within 3 seconds of window close, which is the later of the limits of criteria 1 and 4, so that criterion 3's 1 second keeps the total within criterion 6's 5 seconds. Criterion 3 SHALL NOT wait for criterion 8 beyond that 3-second limit.

### Requirement 4: Navigation and history

**User Story:** As a user, I want Back, Forward, Up and Refresh, so that I can move around the filesystem the way I expect.

#### Acceptance Criteria

1. WHEN the Shell navigates to a new Location while a Location is open, THE Shell SHALL push the previous Location onto the History back stack, evicting the oldest entry when the stack holds 256, and clear the forward stack.
2. WHEN a Back request is received and the back stack is not empty, THE Shell SHALL pop the back stack, push the current Location onto the forward stack with the same 256-entry eviction, and navigate to the popped entry.
3. WHEN a Forward request is received and the forward stack is not empty, THE Shell SHALL pop the forward stack, push the current Location onto the back stack with the same 256-entry eviction, and navigate to the popped entry.
4. WHEN an Up request is received and `VfsPath::parent` of the Location returns a path, THE Shell SHALL navigate to that parent.
5. WHEN a Refresh request is received, THE Shell SHALL re-list the Location without changing the History.
6. WHEN a navigation target equals the current Location, THE Shell SHALL handle the request as a Refresh, leave the History unchanged and send no `Navigated` Host_Update.
7. WHEN a navigation completes, THE Shell SHALL send a `Navigated` Host_Update stating whether the navigation was new, back or forward.
8. IF the first listing of a navigation target fails with an error other than `NotFound`, THEN THE Shell SHALL make the target the Location, show the cannot-open state of view.md §5.2 with the reason, keep the Back control enabled, and raise no notification.
9. FOR ALL sequences of navigations, THE History back and forward stacks SHALL each hold at most 256 entries, and `can_go_back` and `can_go_forward` of the Frame_State's `view_host::History` SHALL equal whether the Shell's back and forward stacks are non-empty.
10. THE Shell's History SHALL be the authoritative source of Back and Forward targets, because `view_host::History` stores display paths (`LocationPath`) and no `VfsPath`; the Frame's copy only enables the Back and Forward controls (view.md §4.1).

### Requirement 5: Breadcrumbs and typed paths

**User Story:** As a user, I want to click a breadcrumb or type a path, so that I can jump directly to any folder.

#### Acceptance Criteria

1. WHEN a breadcrumb at depth `d` is pressed, THE Shell SHALL navigate to the ancestor of the Location at depth `d`.
2. WHEN the user presses Ctrl+L, THE Frame SHALL show the Location as editable text in the path bar.
3. WHEN a typed path is submitted, THE Shell SHALL build a `VfsPath` from it for the Engine's provider, call `stat` on that path on the Async_Runtime, and navigate to it when `stat` returns an `Entry` of kind `EntryKind::Directory`.
4. IF building the `VfsPath` fails with `InvalidPath`, or `stat` returns an error, or `stat` returns an `Entry` whose kind is not `EntryKind::Directory`, THEN THE Shell SHALL send a `PathRejected` Host_Update carrying a short reason chosen from the `EngineError` code (`NotFound`, `PermissionDenied`, `InvalidPath`, or not a folder) and stay at the current Location.
5. IF a typed path is empty after trimming, THEN THE Shell SHALL send a `PathRejected` Host_Update with the reason `Enter a path`.

### Requirement 6: Places

**User Story:** As a user, I want a sidebar of my drives and special folders, so that I can reach them in one click.

#### Acceptance Criteria

1. WHEN the Shell starts, THE Shell SHALL build the Places from `roots()` and send a `Places` Host_Update whose `home` is the path of the `RootKind::Home` root, or none when `roots()` returns no such root.
2. WHEN the window gains focus, THE Shell SHALL call `roots()` again on the Async_Runtime and send a `Places` Host_Update when the result differs from the previous one.
3. WHEN a Place is pressed, THE Shell SHALL navigate to that Place's location.
4. IF `roots()` fails, THEN THE Shell SHALL keep the previous Places and raise a notification with the short reason.

### Requirement 7: Deleted Location recovery

**User Story:** As a user, I want Morph to move me somewhere valid when my folder disappears, so that I never stare at a dead folder.

#### Acceptance Criteria

1. WHEN the Watch delivers `RescanRequired` for the Location and its stream then returns `None`, THE Shell SHALL re-list the Location, because the Engine ends the stream after `RescanRequired` exactly when the watched folder was deleted, moved, unmounted or is no longer at its path (engine.md §4.6 cause 5, §5.4).
2. IF a listing of the Location, or the first listing of a navigation target, fails with `NotFound`, THEN THE Shell SHALL navigate to the nearest ancestor for which `stat` on the Async_Runtime returns an `Entry` of kind `EntryKind::Directory`, because view.md §5.2 pairs "This folder no longer exists" with moving to the nearest existing parent; Requirement 4.8 covers every other listing error.
3. WHEN the Shell moves the user to an ancestor, THE Shell SHALL raise a notification naming the folder that disappeared.
4. WHEN the Shell moves the user to an ancestor, THE Shell SHALL record the move in the History as a new Location.
5. THE Shell SHALL rely on the Engine to end the Watch stream when an ancestor of the Location is renamed, which on Linux the liveness probe detects within `watch_liveness_interval`, 2 seconds by default (engine.md §7.1), and SHALL add no polling of its own.

### Requirement 8: Folder data with watch first

**User Story:** As a user, I want the listing to stay correct while I look at it, so that nothing created during listing is missed (engine.md §4.6).

#### Acceptance Criteria

1. WHEN the Shell opens a Location, THE Shell SHALL call `Runtime::open_location` for it, then open the Watch with `WatchOptions { recursive: false, debounce_ms: None }`, and request the first page of the listing only after `watch` has returned (engine.md §4.6: a consumer opens the watch before listing).
2. WHEN `watch` has returned, THE Shell SHALL list the Location with `ListOptions { include_hidden: true, .. }`, request each next page with the previous page's `next_cursor` until a page has none, and pass each page to `Runtime::add_page` as it arrives.
3. WHILE listing is in progress, THE Shell SHALL tell the view that the data is still loading.
4. WHEN a Watch event arrives, THE Shell SHALL pass it to `Runtime::apply_event`, relying on the Plugin_Host to apply the apply rule of engine.md §4.6 to its Entry_Model.
5. WHEN `Runtime::add_page`, `Runtime::apply_event`, `Runtime::add_child_page` or `Runtime::collapse` has returned, THE Shell SHALL replace the Shell_Entry_List with the Location_Entries that `Runtime::entries()` returns, call the Entry_Store's `set_entries` with the Visible_Entries of its `location` field, and call `set_children(folder, children)` for each `(folder, children)` group of its `children` field with that group's Visible_Entries, so that an entry delivered by both a Watch event and a page is held once, keyed by its `EntryId` in the Plugin_Host model. The one exception is a `RescanRequired` event, where criterion 10 governs the rebuild.
6. WHEN the Shell leaves a Location, THE Shell SHALL close the Watch of that Location and discard pending pages of its listing and of every child listing; ending the Template_State is Requirement 11.9 (the `discard` clause of former 8.6 is merged into 11.9).
7. IF `watch` returns `Unsupported` (for example `watch.network_filesystem` or `watch.filesystem`), THEN THE Shell SHALL list the Location without a Watch and show the Live_State `Inactive`.
8. IF `watch` returns an error other than `Unsupported`, THEN THE Shell SHALL list the Location without a Watch and show the Live_State `NotLive` with a short reason.
9. WHILE a Watch is open and its stream has not returned `None`, THE Frame SHALL show the Live_State `Live`.
10. WHEN the Watch delivers `RescanRequired { path }` for the Location, THE Shell SHALL pass it to `Runtime::apply_event`, list the Location again, and, once that listing completes, replace the Shell_Entry_List with `Runtime::entries()` and refill the Entry_Store from it by criterion 5, so that the `location` field holds only the entries of the new listing while the `children` of the expanded folders survive, because `EntryModel::apply` clears the location entries on `RescanRequired` and keeps the children (`crates/plugin-host/src/model.rs`, test `a_rescan_clears_the_model_but_keeps_children`; engine.md §4.6). The Shell adds no separate step that clears children; an expanded folder whose id is gone is handled by Requirement 13.5.
11. WHEN the Watch stream returns `None` without the Shell having closed the Watch, THE Shell SHALL show the Live_State `NotLive`, list the Location again, and apply Requirement 7 when that listing fails with `NotFound`.
12. WHEN the Watch stream yields `Some(Err(_))`, THE Shell SHALL log the error and keep reading the stream, because the stream may still produce events (engine.md §5.4).
13. WHEN a file is created outside Morph in the Location, THE Frame SHALL show that entry without a user action.
14. FOR ALL interleavings of Watch events and listing pages, THE Shell_Entry_List's location entries SHALL equal, by `EntryId`, the entries of a fresh listing taken after the events settle, and a page applied after a `Removed` event, or after the `old_id` of a `Renamed` event, for the same `EntryId` SHALL NOT resurrect that entry, because the Watch is opened before the listing starts (engine.md §4.6).
15. WHEN the Watch state changes among `Inactive`, `Live` and `NotLive`, THE Shell SHALL send a `Watch` Host_Update carrying the matching `view_host::WatchState`, because the Frame learns the Live_State only from that update (`crates/view-host/src/frame/reduce.rs`).

### Requirement 9: Hidden entries and name filter

**User Story:** As a user, I want to hide dotfiles and filter by name, so that I can find a file in a crowded folder.

#### Acceptance Criteria

1. WHEN a `ShowHiddenChanged` Host_Request is received, THE Shell SHALL pass the new Filters to `Runtime::set_filters` and recompute the Visible_Entries from the Shell_Entry_List, without a new filesystem call.
2. WHILE the show-hidden flag is off, THE Shell SHALL omit entries whose `Entry.hidden` is true from the Visible_Entries, and so from the Entry_Store and from the status bar count.
3. WHEN a `FilterChanged` Host_Request is received, THE Shell SHALL pass the new Filters to `Runtime::set_filters` and keep in the Visible_Entries only the entries for which `view_model::filter::name_matches` returns true for their display name.
4. WHEN the show-hidden flag is toggled and a filter is active, THE Shell SHALL apply both.
5. WHEN the Visible_Entries change, THE Shell SHALL send a `Listing` Host_Update whose `item_count` is the number of Visible_Entries of the Shell_Entry_List's location entries.
6. THE Shell SHALL keep hidden entries in the Shell_Entry_List and apply the hidden rule and the name filter before entries reach the Entry_Store (view.md §6.1, decision R1), so that the Entry_Store holds only Visible_Entries and the engine.md §5.3 rule for consumers that drop hidden entries does not apply to the Shell.
7. WHEN a `ShowHiddenChanged` Host_Request is received, THE Shell SHALL store the new flag in the Settings_File by Requirement 23.6 (view.md §3.2).
8. FOR ALL Shell_Entry_Lists and Filters, THE Session_Ids of the Entry_Store's entries SHALL equal the Session_Ids of the plugin's `data.entries`, and the Session_Ids of each folder's stored children SHALL equal that folder's `data.children`, under the same Filters, so that the template and the plugin see the same entries (view.md decision R1).
9. WHEN a navigation opens a new Location, THE Shell SHALL clear the name filter and keep the show-hidden flag, matching `Runtime::open_location`, which clears only the name filter (`crates/plugin-host/src/location.rs`), so that the Filters the Shell applies under criterion 8 equal the ones the Plugin_Host applies.

### Requirement 10: Plugin loading

**User Story:** As a plugin author, I want my plugin found in a known set of directories, so that I can install it by copying a folder.

#### Acceptance Criteria

1. THE Shell SHALL pass the Plugin_Host the Plugin_Directories in this order: the directory next to the executable, then, in a development build, the repository `plugins/` directory, then the user plugin directory under the Config_Directory (plugin.md §5.3, OD2, OD3).
2. WHEN the Shell starts, THE Shell SHALL call `plugin_host::Runtime::start` with every Plugin_Directory of criterion 1 as `RuntimeConfig::plugin_roots`, including directories that do not exist, on a thread other than the UI_Thread, because `start` performs blocking filesystem and thread work and waits until every plugin has finished loading.
3. IF a Plugin_Directory does not exist, THEN THE Plugin_Host SHALL skip it with an `Info` runtime diagnostic and no error (`crates/plugin-host/src/discovery.rs`), and that diagnostic SHALL add nothing to the Issue_Count.
4. WHEN the same plugin id is found in two Plugin_Directories, THE Plugin_Host SHALL load the first and file a duplicate-id diagnostic for the second.
5. WHEN a `LocationEvent::ViewChosen` arrives, THE Shell SHALL send a `Views` Host_Update with one `ViewChoice` per entry of `ViewChoice.offered`, in that order, taking each title and icon from the `ViewInfo` of `Runtime::views()` with the same address, because `OfferedView` carries only the address and the score, and setting `active` on the entry whose address equals `ViewChoice.active`.
6. WHEN the Shell tests use Fixture_Plugins, THE Shell SHALL accept their directory as a Plugin_Directory supplied by configuration, without a compile-time switch.
7. IF no plugin offers a view for the Location, THEN THE Frame SHALL show the "No views available" state.
8. WHEN `Runtime::start` returns `(Runtime, Responses)`, THE Shell SHALL deliver the Plugin_Runtime to App_State as one Shell message and start the Response_Pump, which reads Responses on the Async_Runtime and delivers each `Response` to the Update_Function as one Shell message in receive order.
9. WHEN the Update_Function receives a `Response` message, THE Shell SHALL pass the `Response` to `Runtime::observe` and handle every `LocationEvent` it returns.
10. WHILE `Runtime::start` has not returned, THE Shell SHALL show the Frame with the loading state and SHALL open the first Location_Session only after the Plugin_Runtime has reached App_State.

### Requirement 11: View choice

**User Story:** As a user, I want to pick a view and have Morph remember it for the folder, so that the folder keeps looking the way I chose.

#### Acceptance Criteria

1. WHEN a Location opens, THE Shell SHALL activate the view that the Plugin_Host's `LocationEvent::ViewChosen` names, relying on the Plugin_Host to apply plugin.md §8: the Session_View_Choice if still offered, else the highest score with ties broken by `<plugin-id>.<view-id>` order.
2. WHEN a `SwitchView(ViewChoiceId)` Host_Request is received, THE Shell SHALL find the offered `ViewAddress` whose `as_str()` equals the `ViewChoiceId` text and call `Runtime::choose_view` for it, which activates the view and records it as the Session_View_Choice for the Location; the Shell builds no `ViewAddress` itself because `ViewAddress::new` is not public. The Shell SHALL then send the `Views` Host_Update of Requirement 10.5 from the `OfferedView` list that `Runtime::offered_views` now reports, with `active` set on the address it just activated, because `choose_view` emits no `ViewChosen` (`crates/plugin-host/src/location.rs`) and the switcher would otherwise keep the previous view checked.
3. WHEN the active view disappears because its plugin failed or was removed, THE Shell SHALL show the fallback view that the next `ViewChosen` event names, and the Plugin_Host keeps the Session_View_Choice entry.
4. WHEN a view that the Session_View_Choice names becomes available again, THE Shell SHALL show it for that Location as the next `ViewChosen` event names it.
5. THE Shell SHALL hold the Session_View_Choice entries only in the Plugin_Runtime, so that they are discarded when the app exits.
6. WHEN a definition of the active view contains a Template_Node and no Template_State exists, THE Shell SHALL create the Template_State with `TemplateState::create` (view-templates Q14, tasks.md Task 22).
7. WHEN a later definition of the same view instance arrives while a Template_State exists, THE Shell SHALL pass that definition to the Template_State's `keep`, so that sort, scroll and expanded folders survive.
8. WHEN the Entry_Store changes, THE Shell SHALL call the Template_State's `refresh` with the Selection and apply every Template_Output it returns.
9. WHEN the Location or the active view changes, THE Shell SHALL call the Template_State's `discard` (this criterion also absorbs the `discard` clause of former 8.6).

### Requirement 12: Render results, actions and diagnostics

**User Story:** As a user, I want a broken plugin to cost me one view and not the window, so that I can keep working.

#### Acceptance Criteria

1. WHEN `Runtime::observe` returns a `LocationEvent::Rendered`, THE Shell SHALL record its `instance` and `render_id` as the Active_Instance and pass its `ViewNode` to the Frame's view area for display.
2. WHEN the Frame or a Template_Output emits an action from the view on screen, THE Shell SHALL call `Runtime::deliver_action(instance, render_id, action)` with the Active_Instance and handle every `LocationEvent` of the returned `Delivery`: `OpenRequested` by Requirement 22 and `SelectionChanged` by Requirement 15, relying on the Plugin_Host to route the action with `Action::route` and send plugin actions to the owning plugin's `update`.
3. THE Shell SHALL pass every Plugin_Host `Response` through `Runtime::observe` and display only the `Rendered` events it returns, relying on the Plugin_Host to discard replies of an ended Location_Session or view instance and superseded renders.
4. WHEN a plugin's `render` raises or breaches a budget, THE Frame SHALL show the failure state for that view, the rest of the Frame SHALL keep responding, and the Shell SHALL show the diagnostic the Plugin_Host files for the failure through criteria 5 and 12.
5. WHEN the Update_Function has handled a `Response` or a Location_API call, or the Plugin_Runtime has reached App_State, THE Shell SHALL recompute the Issue_Count and send an `Issues` Host_Update when it differs from the count last sent.
6. WHEN a `RetryPlugin(PluginRef)` Host_Request is received, THE Shell SHALL find the `PluginId` in `Runtime::plugins()` whose `as_str()` equals the `PluginRef` text and call `Runtime::reload` for it, relying on the Plugin_Host to re-run `matches` when the reload is answered and send fresh data to the active view.
7. WHEN a `UseDefaultExplorer` Host_Request is received, THE Shell SHALL call `Runtime::choose_view` for the highest-scoring offered view of the plugin with id `default-explorer`, if one is offered.
8. WHEN an `OpenPluginDirectory` Host_Request is received, THE Shell SHALL open the user plugin directory through the Opener.
9. IF `Runtime::resolve` returns `None`, or `Some((path, None))` for a stale id, for the Session_Id of a `LocationEvent::OpenRequested`, THEN THE Shell SHALL drop the request and file a `Warning` diagnostic with `Runtime::record_runtime_diagnostic`.
10. IF `Runtime::deliver_action` returns `ActionOutcome::Dropped(DropReason::Rejected { .. })` for an unknown or malformed `host.*` action, THEN THE Shell SHALL send nothing further for that action, relying on the Plugin_Host having dropped it without calling `update` and filed the diagnostic plugin.md §10.2 requires.
11. IF `Runtime::deliver_action` returns an error, THEN THE Shell SHALL file a `Warning` diagnostic with `Runtime::record_runtime_diagnostic` and leave App_State otherwise unchanged.
12. WHEN an `OpenDiagnostics` Host_Request is received, THE Shell SHALL send a `Diagnostics` Host_Update with one `DiagnosticRow` per diagnostic of the Diagnostic_Set, so that the Diagnostics drawer the Frame opened is populated.
13. WHILE the Frame_State's diagnostics drawer is open, WHEN the Shell recomputes the Issue_Count under criterion 5 and the Diagnostic_Set has changed, THE Shell SHALL send a fresh `Diagnostics` Host_Update.

### Requirement 13: Tree expansion

**User Story:** As a user of a tree view, I want to expand a folder in place, so that I can see inside without leaving the Location.

#### Acceptance Criteria

1. WHEN a Template_Output `Expand(id)` arrives, THE Shell SHALL resolve `id` with `Runtime::resolve`, list that folder on the Async_Runtime with `include_hidden: true` page by page, pass each page to `Runtime::add_child_page`, and then store the Visible_Entries of that folder's group in the `children` field of `Runtime::entries()` in the Entry_Store with `set_children` by Requirement 8.5 (view-templates "Out of scope": view-host lists no folder).
2. IF listing an expanded folder fails, THEN THE Shell SHALL record a `Warning` diagnostic naming that folder with the reason from its `EngineError`, raise no notification, and leave every other row unchanged, because neither the Entry_Store nor a Template_Output carries a per-folder error (`crates/view-host/src/template/`), so a diagnostic is the only surface that names one folder (Requirement 12.5).
3. IF `Runtime::add_child_page` refuses a page, for example for a folder more than 16 levels deep (`crates/plugin-host/src/location.rs`), THEN THE Shell SHALL record a `Warning` diagnostic naming that folder with the refusal, leaving every other row unchanged.
4. WHEN a Template_Output `Collapse(id)` arrives, THE Shell SHALL call `Runtime::collapse` for `id` and call the Entry_Store's `drop_children` for `id` and for every folder expanded under it. IF `Runtime::collapse` returns an error, THEN THE Shell SHALL still drop those children and record a `Warning` diagnostic, because the Plugin_Host holds no children key for a folder that was expanded while it was empty (`crates/plugin-host/src/model.rs`).
5. WHEN `Runtime::apply_event` has returned for a Watch event that removes an expanded folder's id, as a `Removed` id or the `old_id` of a `Renamed`, THE Shell SHALL call `drop_children` for every expanded folder whose Session_Id no longer appears in `Runtime::entries()`, neither in `location` nor in the child list of any `children` group, as the Plugin_Host does for Data (plugin.md §7.3).
6. WHEN a `Renamed` event names a folder that was expanded under `old_id`, THE Shell SHALL find the new Session_Id as the entry of `Runtime::entries()` whose `Entry.id` equals `new_entry.id`, list the folder again at `new_entry.path`, pass its pages to `Runtime::add_child_page` under the new Session_Id, and then pass `TemplateMessage::ChevronToggled(new Session_Id)` to the open Template_State, so that the renamed folder stays expanded (plugin.md §7.3, `crates/plugin-host/src/model.rs` `add_children`). The message is required because `TemplateState` mutates its expanded set only on `ChevronToggled` and `refresh` prunes every id the Entry_Store no longer holds (`crates/view-host/src/template/state.rs`).
7. WHEN the Shell leaves the Location, THE Shell SHALL discard the children of every expanded folder.
8. THE Shell SHALL open no Watch on an expanded folder, because watching expanded tree folders is V-021.

### Requirement 14: Bounded plugin-host reads

**User Story:** As a user with a flaky network share, I want Morph to start and exit even when a share hangs, so that one slow mount does not freeze the app (MOR-19 review F1).

#### Acceptance Criteria

1. THE Plugin_Host SHALL bound every Rust-side filesystem read it performs for discovering and loading a plugin, namely listing a Plugin_Directory, reading `plugin.toml`, reading the entry script, reading a module for a runtime `require`, canonicalizing a path, and checking letter case, with a time limit of 2 seconds each (proposed default PD-3; OD4; plugin-freedom-v1.md N23).
2. IF a bounded read exceeds its limit, THEN THE Plugin_Host SHALL fail that plugin with a `Timeout` diagnostic and continue loading the remaining plugins.
3. WHILE a bounded read is hung, THE Plugin_Host SHALL return from `Runtime::start` within the sum of the limits of the reads that hang, not later.
4. WHILE a Plugin_Worker is blocked in a hung read, THE Plugin_Host SHALL let the Shell shut down within the bound of Requirement 3.
5. THE Plugin_Host SHALL cover criteria 2 and 3 with a test that injects a fake hung read.

### Requirement 15: Selection

**User Story:** As a user, I want my selection to follow the files and not the row positions, so that actions apply to what I picked.

#### Acceptance Criteria

1. THE Shell SHALL be the only owner of the Selection and SHALL treat every Template_Output `Selection` and every `host.select` action as a proposal (view-templates Requirement 10).
2. WHEN a `host.select` action or a Template_Output `Selection` arrives, THE Shell SHALL pass the proposed ids to the Plugin_Host (`Runtime::deliver_action` for `host.select`, `Runtime::set_selection` for a Template_Output) and adopt the ids of the `SelectionChanged` event it returns, which keeps only ids that name an entry of the Location or of an expanded folder.
3. WHEN the Selection changes in the Shell, THE Shell SHALL apply it to the plugin through `Runtime::set_selection` and pass it to the Template_State, so that the plugin's `data.selection` and the template draw the same Selection (view-templates "Out of scope": applying the selection to the plugin).
4. WHEN `Runtime::apply_event` has returned, THE Shell SHALL drop from the Selection every Session_Id that no longer appears in `Runtime::entries()`.
5. WHEN a `Renamed` event arrives whose `old_id` names a selected entry, THE Shell SHALL replace that entry's Session_Id in the Selection with the Session_Id of the `Runtime::entries()` entry whose `Entry.id` equals `new_entry.id`, because the Engine derives `EntryId` from the path and the Plugin_Host prunes the old id (engine.md §4.6, §5.5).
6. WHEN the Shell navigates to a new Location, THE Shell SHALL clear the Selection.
7. WHEN a `SelectAll` Host_Request is received while a Template_State exists, THE Shell SHALL set the Selection to the result of the Selection_Model's select-all function over the template's Display_Order (view-templates Requirement 10.7).
8. WHEN a `SelectAll` Host_Request is received while no Template_State exists, THE Shell SHALL select every Visible_Entry of the Shell_Entry_List's location entries.
9. WHEN a `ClearSelection` Host_Request is received, THE Shell SHALL empty the Selection.
10. WHEN a Template_Output reports a Selection pruned after a store change, group change or collapse, THE Shell SHALL adopt the pruned Selection (view-templates Requirement 10.9).
11. WHEN the Selection changes, THE Shell SHALL send a `Selection` Host_Update with a `SelectionSummary` (count, files, folders, and total bytes of the selected files) computed from the Shell_Entry_List, and the status bar SHALL show them.
12. FOR ALL Selections and Watch event sequences, THE Selection SHALL be a subset of the Session_Ids in `Runtime::entries()`.
13. THE Selection SHALL be held as `view_model::selection::Selection`, which carries `vm::SessionId` values together with the anchor and focus the template needs (`crates/view-model/src/selection.rs`). The Shell SHALL convert its ids to `plugin_host::SessionId` when it calls `Runtime::set_selection` and convert the ids of a returned `SelectionChanged` back, keeping the anchor and focus when their ids survive, because the two `SessionId` types are distinct newtypes (`crates/plugin-host/src/session.rs`).

### Requirement 16: Clipboard

**User Story:** As a user, I want Copy, Cut and Paste, so that I can move files the usual way.

#### Acceptance Criteria

1. WHEN a `Copy` Host_Request is received and the Selection is not empty, THE Shell SHALL set the Clipboard to mode `Copy` with the `VfsPath` of each selected entry, taken from `Runtime::resolve`.
2. WHEN a `Cut` Host_Request is received and the Selection is not empty, THE Shell SHALL set the Clipboard to mode `Cut` with the `VfsPath` of each selected entry, taken from `Runtime::resolve`.
3. WHEN the Clipboard changes, THE Shell SHALL send a `Clipboard` Host_Update with the count and mode.
4. WHILE the Clipboard has mode `Cut`, THE Shell SHALL pass to the Entry_Store's `set_cut` the Session_Ids of the Shell_Entry_List entries whose `Entry.path` is in the Clipboard, recomputed after every Shell_Entry_List change, so that the Frame draws them dimmed.
5. WHEN a cut paste's `Finished` event arrives with `failed` equal to 0 and `cancelled` false, THE Shell SHALL clear the Clipboard.
6. IF a cut paste's `Finished` event reports `failed` above 0 or `cancelled` true, THEN THE Shell SHALL keep in the Clipboard only the paths that are not the `source` of a `CompletedItem` (proposed default PD-6).
7. WHEN a `Copy` or `Cut` Host_Request replaces the Clipboard, THE Shell SHALL remove the dimming of the previous Clipboard entries.
8. THE Shell SHALL leave the system clipboard unread and unwritten.

### Requirement 17: Operation queue

**User Story:** As a user, I want file operations to run one at a time and to line up, so that two operations never fight over the same files.

#### Acceptance Criteria

1. WHILE an operation is running, THE Shell SHALL append each further `OperationRequest` to the Operation_Queue (engine.md §5.6: the Engine does not queue operations; running one at a time is the Shell's choice).
2. THE Shell SHALL call `Vfs::start` on the Async_Runtime, because `start` canonicalizes and stats the sources before it returns.
3. THE Shell SHALL keep the `OperationHandle` in one Async_Runtime task from `start` until `next` returns `None`, because dropping the handle cancels the operation (engine.md §5.6).
4. WHEN the running operation's `Finished` event arrives, THE Shell SHALL start the next queued operation in first-in first-out order.
5. IF `Vfs::start` returns an error, THEN THE Shell SHALL raise a danger notification with a short reason from the `EngineError` code, report that no file was touched, and start the next queued operation (engine.md §5.6 step 1).
6. WHILE operations are queued, THE Frame SHALL show the queued count (`+1 queued`).
7. WHILE an operation is running, THE Frame SHALL show its kind, `items_done` of `items_total`, and the percentage of view.md §4.4 computed from the latest `Progress` event: floor(`bytes_done` × 100 / `bytes_total`), or floor(`items_done` × 100 / `items_total`) when `bytes_total` is 0, omitted when both totals are 0.
8. THE Shell SHALL accept `Progress` totals that grow during the operation and SHALL accept missing `Progress` events, because the Engine sends at most one every 100 ms, drops `Progress` when its queue is full, and a `Move` learns its bytes only when it falls back to a copy (engine.md §4.8, §5.6).
9. WHEN a `CancelOperation` Host_Request is received while the running operation has not sent `Finished`, THE Shell SHALL call `OperationHandle::cancel`, keep the queued operations, and treat the operation as ended when its `Finished` event arrives with any `cancelled` value, because an operation whose last Item completes before the cancel takes effect reports `cancelled: false` (`engine-fs-local/src/ops/runner.rs`).
10. WHEN the running operation's `Finished` event arrives, THE Shell SHALL raise a notification worded and toned from the Operation_Summary (`completed.len()`, `failed`, `skipped`, `cancelled`) by view.md §4.5.
11. IF the Operation_Report holds an `ItemFailed` or a `Skipped` event, THEN THE notification SHALL carry a Details button listing each `ItemFailed.source` and then each `Skipped.path` with a short reason from its `EngineError`.
12. IF an `ItemFailed` event carries a non-empty `remaining` list, THEN THE Details list SHALL name each path in `remaining` as an entry Morph created that still exists.
13. WHEN an operation ends, THE Shell SHALL list the Location again when the Live_State is not `Live`.

### Requirement 18: New folder and rename

**User Story:** As a user, I want to create and rename folders, so that I can organise files without leaving Morph.

#### Acceptance Criteria

1. WHEN a `NewFolder` Host_Request is received, THE Shell SHALL send an `OpenDialog(DialogRequest::NewFolder)` Host_Update prefilled with `New folder`, or the first free name of `New folder (2)`, `New folder (3)` and so on, chosen against the display names of the Shell_Entry_List's location entries (its `location` field), hidden entries included (view.md §4.5).
2. WHEN a `CreateFolder` Host_Request is received, THE Shell SHALL call `create_dir(Location, name)` on the Async_Runtime with the name exactly as the request carries it, because the Frame has already trimmed it and the Engine neither trims nor picks another name (engine.md §5.5).
3. IF `create_dir` returns `AlreadyExists` and the submitted name equals the prefilled name the Shell chose, THEN THE Shell SHALL call `create_dir` again with the next numbered name of criterion 1, up to 99 attempts in total (proposed default PD-4).
4. IF the attempts of criterion 3 are exhausted, THEN THE Shell SHALL send a `DialogRejected` Host_Update with the last `AlreadyExists` error and keep the dialog open.
5. IF `create_dir` returns an error for a name other than the prefilled one, including `InvalidName` with its `NameRule` and `AlreadyExists`, THEN THE Shell SHALL send a `DialogRejected` Host_Update with that error and keep the dialog open.
6. WHEN `create_dir` succeeds, THE Shell SHALL send a `DialogClosed` Host_Update and, once `Runtime::entries()` holds an entry whose `Entry.id` equals the returned `Entry`'s `id`, select that entry's Session_Id.
7. WHEN a `Rename` Host_Request is received and exactly one entry is selected, THE Shell SHALL send an `OpenDialog(DialogRequest::Rename)` Host_Update with the entry's current name and whether it is a folder.
8. WHEN a `SubmitRename` Host_Request is received, THE Shell SHALL call `rename(path, name)` on the Async_Runtime with the selected entry's path and the name exactly as the request carries it.
9. WHEN `rename` succeeds, THE Shell SHALL send a `DialogClosed` Host_Update and, once `Runtime::entries()` holds an entry whose `Entry.id` equals the returned `Entry`'s new `EntryId`, select that entry's Session_Id, because the id derives from the path (engine.md §5.5).
10. IF `rename` returns an error, including `InvalidName` with its `NameRule` and `AlreadyExists` for a taken name, THEN THE Shell SHALL send a `DialogRejected` Host_Update with that error and keep the dialog open.
11. THE Shell SHALL rely on the Engine for the rename cases engine.md §5.5 defines: renaming to the current name returns the current `Entry` without a change and before name validation (engine.md D21), a case-only rename succeeds on Windows, and a rename never replaces an existing entry.
12. WHEN `create_dir`, `rename` or a paste operation succeeds, THE Shell SHALL re-list the Location when the Live_State is not `Live`, so that `Runtime::entries()` holds the new entry before criteria 6 and 9 and Requirement 19.3 select it, because the Plugin_Host model changes only on a page, an event or a child page (`crates/plugin-host/src/location.rs`); while the Live_State is `Live`, the Watch event is that trigger (Requirement 8.5).

### Requirement 19: Paste

**User Story:** As a user, I want paste to never overwrite my files, so that I cannot lose data by pasting.

#### Acceptance Criteria

1. WHEN a `Paste` Host_Request is received and the Clipboard is not empty, THE Shell SHALL enqueue an `OperationRequest` with `kind` `Copy` for mode `Copy` or `Move` for mode `Cut`, `sources` equal to the Clipboard paths in Clipboard order, and `destination` equal to the Location.
2. THE Shell SHALL rely on the Engine's Keep_Both naming for a paste that lands on a taken name (engine.md §5.8) and SHALL add no overwrite path and no conflict dialog.
3. WHEN a paste operation's `Finished` event arrives, THE Shell SHALL make the Selection the Session_Ids of the `Runtime::entries()` entries whose `Entry.id` equals the `id` of a `CompletedItem`'s `result`, once `Runtime::entries()` holds them.
4. IF `Vfs::start` returns `DestinationInsideSource` for a paste, THEN THE Shell SHALL raise a danger notification naming `source_dir` and `destination` and start the next queued operation, the Engine having touched nothing (engine.md §5.6 step 1).
5. WHEN a `Paste` Host_Request is received and the Location equals a Clipboard path or lies inside a Clipboard folder by `VfsPath` comparison, THE Shell SHALL raise the danger notification of criterion 4 and enqueue no operation (proposed default PD-5); this check is advisory, because `VfsPath` equality is lexical and case-sensitive (`engine-core/src/path/mod.rs`) and misses case variants and links, so `DestinationInsideSource` from `Vfs::start` under criterion 4 stays authoritative.
6. WHEN an `ItemFailed` event of a paste carries `NotFound` for its `source`, THE Shell SHALL report that source in the Details list with the reason `It no longer exists`, the Engine having continued with the remaining Items (engine.md §5.6 rule 9).
7. WHEN a move's `Finished` event arrives for an Item whose source was already in the Location, THE Shell SHALL count that Item as completed, because the Engine reports a move into the folder the Item is already in as a completed no-op (engine.md §5.8).
8. WHEN a `Paste` Host_Request is received and the Clipboard is empty, THE Shell SHALL leave App_State unchanged.

### Requirement 20: Delete

**User Story:** As a user, I want a safe default delete and an explicit permanent delete, so that I only lose files on purpose.

#### Acceptance Criteria

1. WHEN a `Trash` Host_Request is received and the Selection is not empty, THE Shell SHALL enqueue an `OperationRequest` with `kind` `Trash`, the selected paths from `Runtime::resolve` as `sources` and `destination` `None`, without a confirmation dialog.
2. WHEN a trash operation's `Finished` event arrives, THE Shell SHALL raise the notification of view.md §4.5 from `completed.len()`, for example `Moved 3 items to Trash`.
3. WHEN a `DeletePermanently` Host_Request is received and the Selection is not empty, THE Shell SHALL send an `OpenDialog(DialogRequest::DeletePermanently)` Host_Update naming the count and the first names.
4. WHEN a `ConfirmDeletePermanently` Host_Request is received, THE Shell SHALL enqueue an `OperationRequest` with `kind` `DeletePermanently`, the selected paths as `sources` and `destination` `None`.
5. IF a trash operation reports `ItemFailed` with `Unsupported { operation: "trash" }` for one or more Items, THEN THE Shell SHALL send an `OpenDialog(DialogRequest::NoTrash)` Host_Update naming the count and the first names of exactly those Items, which the Engine left untouched (engine.md §5.6; `engine-fs-local/src/ops/trash.rs`).
6. WHEN a `ConfirmDeleteWithoutTrash` Host_Request is received, THE Shell SHALL enqueue a `DeletePermanently` operation for exactly the Items of criterion 5.
7. WHEN a trash or permanent-delete operation's `Finished` event arrives, THE Shell SHALL drop from the Selection every Session_Id whose Shell_Entry_List `Entry.path` equals the `source` of a `CompletedItem`, and drop those sources from the Clipboard.

### Requirement 21: Scraped field values and scrape progress

**User Story:** As a user of a plugin that scrapes data, I want the scraped values in the listing and the scrape progress in the status bar, so that a notes view shows titles and dates instead of blank cells.

The Plugin_Host scrapes asynchronously and reports results in `LocationEvent::Fields { entries }` and `LocationEvent::ScrapeProgress { progress }` (`crates/plugin-host/src/location.rs`). An engine `Entry` carries no scraped values, and the template's `StoreEntry` requires them as a `FieldSet` (`crates/view-host/src/template/store.rs`, `crates/view-model/src/value.rs`), so the Shell has to carry them across.

#### Acceptance Criteria

1. WHEN `Runtime::observe` returns `LocationEvent::Fields`, THE Shell SHALL store each `(Session_Id, FieldSet)` pair, and SHALL include that `FieldSet` as the `fields` value of the `StoreEntry` it builds for the same Session_Id under Requirement 8.5, because `Runtime::entries()` returns engine `Entry` values that carry no field values.
2. WHEN a `Fields` batch changes the stored values of an entry that the Entry_Store holds, THE Shell SHALL refresh the Entry_Store so the template re-renders those cells (Requirement 11.8).
3. WHEN `Runtime::observe` returns `LocationEvent::ScrapeProgress { instance, progress }`, THE Shell SHALL send a `Scrape` Host_Update carrying `Some(ScrapeStatus)`, taking `view_title` from the `ViewInfo` of `Runtime::views()` for that instance's address because `ScrapeProgress` carries only `done`, `total` and `stopped` (`crates/plugin-host/src/scrape/mod.rs`), and converting its `u32` counters; once `progress.stopped` is `Some` and the final `Fields` batch is applied, THE Shell SHALL send `Scrape(None)` (view.md §4.4).
4. WHEN a Session_Id no longer appears in `Runtime::entries()`, THE Shell SHALL drop the field values stored for it.
5. WHEN the Shell leaves the Location, THE Shell SHALL discard every stored field value.
6. FOR ALL sequences of `Fields` batches and Entry_Store rebuilds, the `fields` of each visible entry's `StoreEntry` SHALL equal the last `FieldSet` the Plugin_Host reported for that Session_Id, so that no rebuild loses a scraped value.

### Requirement 22: Opening files

**User Story:** As a user, I want a double-click to open a file in the program I normally use, so that Morph is a launcher as well as a viewer.

#### Acceptance Criteria

1. WHEN `Runtime::observe` or `Runtime::deliver_action` returns a `LocationEvent::OpenRequested` whose Session_Id `Runtime::resolve` maps to `Some((path, Some(entry)))` with an `entry` not of kind `EntryKind::Directory`, THE Shell SHALL ask the Opener to open `path` in its default application on the Async_Runtime (OD1).
2. WHEN a `LocationEvent::OpenRequested` arrives whose Session_Id `Runtime::resolve` maps to `Some((path, Some(entry)))` with an `entry` of kind `EntryKind::Directory`, THE Shell SHALL navigate into `path`.
3. IF the Opener fails, THEN THE Shell SHALL raise a danger notification with a short reason and leave App_State otherwise unchanged.
4. THE Opener SHALL live in the Shell crate or a new crate named by a spec, and `engine-core` SHALL contain no Opener code.
5. WHEN the Shell opens a file, THE Opener SHALL receive the native path of the `VfsPath` that `Runtime::resolve` returned, and the Shell SHALL pass no plugin-supplied string to the operating system.
6. THE Shell SHALL pass the path to the Opener as a separate argument and never as part of a shell command line.
7. THE manual test on Linux, double-clicking a file, SHALL record its result in the Jira story.
8. IF `Runtime::resolve` returns `None` or `Some((path, None))` for the Session_Id of a `LocationEvent::OpenRequested`, THEN THE Shell SHALL apply Requirement 12.9.

### Requirement 23: Settings storage

**User Story:** As a user, I want my display settings to persist, so that Morph looks the way I left it.

#### Acceptance Criteria

1. THE Shell SHALL store the display settings (view.md §3.2) and the show-hidden flag in the Settings_File under the Config_Directory (OD2).
2. THE Shell SHALL keep the Settings_File outside the Repository and never write to the default Config_Directory during tests.
3. WHEN the Shell starts, THE Shell SHALL read the Settings_File on the Async_Runtime and apply the values before the first frame that shows them, or apply defaults until the read completes.
4. IF the Settings_File is missing, THEN THE Shell SHALL use the default settings.
5. IF the Settings_File cannot be parsed, THEN THE Shell SHALL use the default settings, keep the damaged file by renaming it with a `.bad` suffix (proposed default PD-8), and raise a warning notification.
6. WHEN a display setting or the show-hidden flag changes, THE Shell SHALL write the Settings_File on the Async_Runtime by writing a temporary file and renaming it over the target (proposed default PD-9).
7. IF a Settings_File write fails, THEN THE Shell SHALL raise a warning notification and keep the in-memory setting.
8. THE Shell SHALL write a Settings_File value only when the value is one the settings types accept.
9. FOR ALL valid settings values, THE parsing of the printed Settings_File SHALL return the same settings (round-trip property).
10. THE Settings_File parser SHALL ignore keys it does not know and keep the known keys.
11. THE Shell SHALL take the Config_Directory as a startup parameter that defaults to the per-user location of OD2, and every test, including the real-directory E2E_Suite variant, SHALL pass a temporary directory.

### Requirement 24: Run instructions

**User Story:** As a judge, I want to build and start Morph from a clean checkout, so that I can see it work.

#### Acceptance Criteria

1. WHEN `make run` is executed, THE Makefile SHALL build and start the Shell.
2. THE README "Getting started" section SHALL list the prerequisites and the commands that build and start Morph from a clean checkout on Linux and on Windows.
3. WHEN the README steps are followed on Linux from a clean checkout, THE Shell SHALL start and show the home folder.
4. THE README SHALL state where plugins are looked up and where the Settings_File is stored.

### Requirement 25: No filesystem call on the UI thread

**User Story:** As a user, I want the window to stay responsive on slow disks, so that Morph never freezes.

#### Acceptance Criteria

1. (Merged into 1.4: the Integration_Spec lists each filesystem call and the Command that runs it.)
2. THE Shell SHALL run the E2E_Suite with the Recording_Vfs around the Fake_Provider, failing the test when a `Vfs` method runs on the thread that drives the Update_Function.
3. IF a Command performs a filesystem call outside the Async_Runtime, THEN THE test of criterion 2 SHALL fail naming the call.
4. THE test of criterion 2 SHALL cover only calls that pass through `Vfs`; Requirement 2.11 records how the Location_API calls are covered instead.

### Requirement 26: End-to-end tests

**User Story:** As a maintainer, I want the full flow tested without a window, so that wiring regressions show up in CI.

#### Acceptance Criteria

1. THE Repository SHALL contain the E2E_Suite under `crates/app/tests/e2e/`, driving the Update_Function through the Headless_Driver.
2. THE E2E_Suite SHALL run each scenario against the Fake_Provider and against a real temporary directory.
3. THE E2E_Suite SHALL include a scenario that navigates via Places, breadcrumbs, Back, Forward and Up, and asserts on the Location and History after each step.
4. THE E2E_Suite SHALL include a scenario that toggles hidden entries and then filters by name, and asserts on the Visible_Entries.
5. THE E2E_Suite SHALL include a scenario that multi-selects entries and asserts on the status bar counts.
6. THE E2E_Suite SHALL include a scenario that copies and pastes into the source folder and asserts the Keep_Both name `report (1).pdf` for `report.pdf` (engine.md §5.8).
7. THE E2E_Suite SHALL include a scenario that cuts and pastes, moving entries.
8. THE E2E_Suite SHALL include a scenario that renames an entry and then creates a new folder.
9. THE E2E_Suite SHALL include a scenario that deletes to Trash and then deletes permanently with Shift+Delete and its confirmation.
10. THE E2E_Suite SHALL include a scenario that creates a file outside Morph and asserts that it appears in the view.
11. THE E2E_Suite SHALL include a scenario that opens a folder without permission and asserts on the cannot-open state.
12. THE E2E_Suite SHALL include a scenario with a Fixture_Plugin whose `render` raises, and asserts that the failure state shows and the Frame keeps responding.
13. THE E2E_Suite SHALL sort entries before every assertion and rely on no OS enumeration order.
14. THE E2E_Suite SHALL pass on Linux and on the Windows_Machine or, as fallback, the Windows_VM, with scenarios that need an OS feature absent on one platform marked skipped with a reason.
15. WHERE the target OS is Windows, THE E2E_Suite SHALL run the real-directory variant of the Trash scenario only when `MORPH_WINDOWS_TRASH_TESTS=1` is set, as the Recycle Bin group of `AGENTS.md` requires.
16. THE E2E_Suite SHALL include a scenario that expands a tree folder, renames it from outside Morph, and asserts that it stays expanded with its children listed from the new path.
17. THE Headless_Driver and the Recording_Vfs SHALL live in a support module of the e2e test target under `crates/app/tests/e2e/`, so that the `morph` library and binary contain no test-only code.
18. THE Shell SHALL expose App_State, the Update_Function, `Command`, the provider constructors and the `Startup` configuration in a `morph` library target of `crates/app`, because an integration test target under `crates/app/tests/e2e/` can import only a library, and `crates/app` is a binary crate with an empty `main()` today.

### Requirement 27: Quality gates

**User Story:** As a maintainer, I want the full gate to pass on both platforms, so that the merge is safe.

#### Acceptance Criteria

1. WHEN the story is declared done, THE Quality_Gates SHALL pass on Linux.
2. WHEN the story is declared done, THE Quality_Gates SHALL pass on the Windows_Machine or, as fallback, the Windows_VM.
3. THE Shell SHALL contain no `unwrap()` or `expect()` on filesystem, plugin or user input.
4. THE Shell SHALL use `anyhow` only inside `crates/app`.
5. THE Shell SHALL keep the dependency directions of `crates/view-model/tests/dependency_direction.rs` passing.

### Requirement 28: Plugin-host additions for the Shell

**User Story:** As the Shell, I want to read the Plugin_Host's entry model, file my own diagnostics and shut down with a deadline, so that I keep no second apply rule and never hang on exit.

These are additive public methods on `plugin_host::Runtime` that MOR-25 adds. They are not part of Requirement 14, which covers discovery and sandbox reads.

#### Acceptance Criteria

1. THE Plugin_Runtime SHALL provide `Runtime::entries(&self) -> Result<LocationEntries, RuntimeError>` and the public struct `LocationEntries { pub location: Vec<(SessionId, Entry)>, pub children: Vec<(SessionId, Vec<(SessionId, Entry)>)> }`, where `location` holds every live entry of the open Location_Session in model order and `children` holds one `(folder id, children)` group per expanded folder with that folder's live children in page order, both with hidden entries included and no Filters applied (design.md D1).
2. IF no Location_Session is open, THEN `Runtime::entries()` SHALL return `RuntimeError::Protocol` with the message "no Location_Session is open", as `Runtime::offered_views` does.
3. THE Plugin_Runtime SHALL provide `Runtime::record_runtime_diagnostic(severity, message)`, which records one diagnostic without a plugin in the runtime ring that `Runtime::runtime_diagnostics()` returns, with the same 4 KiB message cap and 200-entry ring as other diagnostics.
4. THE Plugin_Runtime SHALL provide `Runtime::shutdown_with_deadline(self, deadline) -> ShutdownReport`, which sends `Shutdown` to every live Plugin_Worker, joins each worker that finishes before `deadline`, detaches every worker still running at `deadline` by taking its join handle so that the following `Drop for Runtime` does not block, and reports in `live_workers` the number of workers it detached, counted before their handles are taken, because `Runtime::live_workers()` counts only workers whose handle is still present (`crates/plugin-host/src/runtime.rs`).
5. THE Plugin_Runtime SHALL keep `Runtime::shutdown()` and `ShutdownReport { joins, live_workers: usize }` unchanged, so that existing tests asserting `live_workers == 0` keep passing.
6. THE Plugin_Runtime SHALL document every Location_API method, including `entries` and `record_runtime_diagnostic`, as performing no filesystem call and no blocking wait on a Plugin_Worker.
7. THE Plugin_Host SHALL cover criteria 1, 2, 3, 4 and 6 with tests in `crates/plugin-host/tests/`, including a property test that, for any sequence of pages, Watch events and Filters, the Session_Ids of the `location` entries of `Runtime::entries()` that pass the Filters equal the Session_Ids of the plugin's `data.entries`, and the Session_Ids of each `children` group's entries that pass the Filters equal that folder's `data.children`, and a test in which one worker hangs past the deadline and `shutdown_with_deadline` returns within 500 ms after the deadline with `live_workers` equal to 1.

## Open Decisions

These decisions are open. The design phase resolves each with a recommendation and the Integration_Spec records the result.

### OD1: Opening a file in its default application

- **Option A:** a crate such as `open`. Less code, one more dependency, behaviour tracks the crate.
- **Option B:** `xdg-open` on Linux and `ShellExecuteW` on Windows, behind a small Opener trait in the Shell. More code, no dependency, full control of argument passing.
- **Constraint:** the Opener stays out of `engine-core` (Requirement 22.4). Check crates.io before adding any crate.
- **Affects:** Requirements 12.8, 22.

### OD2: Per-user config and plugin directories

- **Option A:** a crate such as `dirs`. Handles XDG and Known Folders.
- **Option B:** `$XDG_CONFIG_HOME` (falling back to `~/.config`) on Linux and `%APPDATA%` on Windows, read by hand.
- **Expected locations (plugin.md §5.3):** `~/.config/morph/plugins` and `%APPDATA%\Morph\plugins`.
- **Constraint:** the result is only the default of the Config_Directory startup parameter (Requirement 23.11).
- **Affects:** Requirements 10.1, 23.1, 23.11.

### OD3: How a release build finds bundled plugins

- **Option A:** a `plugins/` directory next to the executable, located by `current_exe()`.
- **Option B:** a path fixed at build time.
- **Note:** a development build also searches the repository `plugins/` directory (Requirement 10.1). A Nix or packaged build must copy `plugins/` next to the binary under Option A.
- **Affects:** Requirements 10.1, 24.

### OD4: Bounding the plugin host's Rust-side reads

- **Option A:** read-with-timeout: each read runs on a helper thread and the caller waits with a deadline.
- **Option B:** an fs watchdog: a monitor thread flags and abandons any read older than the limit.
- **Trade-off:** a hung thread cannot be cancelled in either option; the question is where the abandoned thread lives and how many accumulate.
- **Affects:** Requirements 3, 14, 28.4.

## Proposed Defaults

The ticket does not specify these values. Each is a proposal the design may change; the Integration_Spec records the final value.

| ID | Value | Used in | Rationale |
|---|---|---|---|
| PD-1 | `Runtime::shutdown_with_deadline` deadline 2 s after window close; Async_Runtime shutdown timeout 1 s, started once the plugin and operation waits end | 3.1, 3.3 | 2 s covers every plugin.md §14 call budget (the largest is the 2 s `fs.*` budget); 1 s is enough for Commands that only wait on channels |
| PD-2 | 5 s total teardown after window close; the running operation's `Finished` wait ends at most 3 s after window close and runs concurrently with PD-1's 2 s deadline | 3.4–3.6, 3.8 | max(2 s, 3 s) + 1 s = 4 s leaves 1 s for Watch close (100 ms each, engine.md §5.4), the settings write and process exit |
| PD-3 | 2 s per Rust-side plugin-host read | 14.1 | Equals the plugin.md §14 `fs.*` budget, so one limit applies to every plugin-related read |
| PD-4 | 99 `create_dir` attempts for the prefilled New-folder name | 18.3 | See the note below |
| PD-5 | Refuse a paste into a Clipboard folder or its descendant at enqueue time, by lexical `VfsPath` comparison | 19.5 | Advisory only: the Engine's canonical check at `start` (`DestinationInsideSource`) stays authoritative; the early check gives feedback before queued operations ahead of it finish |
| PD-6 | After a partial or cancelled cut paste, keep the not-completed paths in the Clipboard | 16.6 | view.md §4.5 defines only the successful case; keeping the rest lets the user paste again |
| PD-8 | Rename an unparseable Settings_File to `<name>.bad` | 23.5 | Keeps the user's data for inspection instead of overwriting it with defaults |
| PD-9 | Write the Settings_File to a temporary file and rename it over the target | 23.6 | A crash during the write leaves either the old or the new file, never a truncated one |
| PD-10 | The Issue_Count counts `Warning` and `Error` diagnostics of the Diagnostic_Set; `Info` diagnostics appear in the Diagnostics drawer but not in the count | 10.3, 12.5 | view.md §4.4 does not define the count and view-host counts nothing. A missing Plugin_Directory, which is normal for the user plugin directory, records `Info` and must not show "1 issue" on every start |

**PD-4 and the Engine's `(9999)` limit.** The two limits belong to different mechanisms. The Engine's `(9999)` cap (engine.md §5.8) bounds Keep_Both naming inside a copy or move, where each attempt is one atomic create on the `morph-op` thread. `create_dir` never picks another name (engine.md §5.5), and the engine-operations spec leaves the "New folder (2)" retry to the Shell. The Shell chooses the prefilled name against the Shell_Entry_List, which holds hidden entries too (Requirement 9.6); the Entry_Store holds only Visible_Entries and is not used for this choice. `AlreadyExists` on the prefilled name therefore means another process created that name after the listing. Each Shell retry is a separate `create_dir` round trip on the Async_Runtime, which is slow on a network share, so a small cap bounds the worst case. 99 attempts is far more than such a race needs and stays below the Engine's cap. The numbering also differs on purpose: view.md §4.5 starts New-folder names at `(2)`, while Keep_Both starts at `(1)`.

## Hand-off Coverage

Earlier specs left these items to MOR-25. Each row names the requirement that covers it.

| Source | Hand-off | Covered by |
|---|---|---|
| engine-operations requirements, "Out of scope" | Operation queueing | Requirement 17 |
| engine-operations requirements, "Out of scope" | Calling the operations from the app | Requirements 17, 18, 19, 20 |
| engine-operations requirements, "Out of scope" | Choosing "New folder (2)" when a name is taken; the Shell retries | 18.1, 18.3, 18.4, PD-4 |
| engine.md §5.6, §7.2 | Close watches under a path before rename, move or delete on Windows | Not covered: the Shell watches only the Location (13.8) and acts only on its children, so it never renames, moves or deletes a path at or above the watched folder, and the rule has no reachable trigger |
| plugin.md §7.1; view.md §6.1; view.md §4.4 | Scraped field values reach the template's Entry_Store; scrape progress in the status bar | 21.1 to 21.6, 8.5, 11.8 |
| view-templates requirements, introduction and "Out of scope" | Listing a folder when a tree node is expanded | 13.1–13.3 |
| view-templates requirements, "Out of scope"; Requirement 10 | Applying the selection to the plugin; the host owns the selection | 15.1–15.3, 15.10 |
| view-templates requirements, "Out of scope"; Requirement 10.7 | Select-all wiring | 15.7, 15.8 |
| view-templates requirements, "Out of scope"; glossary "Application" | Showing templates in the real app; filling the Entry_Store; answering Template_Outputs | 8.5, 9.6, 11.6–11.9, 12.2, 16.4 |
| view-templates tasks.md Task 22; design Q14 | `TemplateState::create`, `keep`, `refresh`, `discard` the way MOR-25 holds them | 11.6–11.9 |
| view.md §6.1, decision R1 | The Application applies the hidden and name-filter rules before the Entry_Store, as for `data.entries` | 9.6, 9.8, 28.7 |
| plugin.md §7.3; `crates/plugin-host/src/model.rs` `add_children` | A renamed expanded folder stays expanded by re-listing it from its new path | 13.6, 26.16 |
| plugin.md §10.2 | An unknown `host.*` action is dropped with a diagnostic | 12.10 |
| plugin-freedom-v1.md N23 | Startup timeout for slow or hung Plugin_Roots and runtime `require` source reads | Requirement 14, OD4, PD-3 |
| MOR-19 review F1 | A stuck plugin never keeps the process alive | Requirement 3, 28.4, 28.5 |
| view.md §1, §3.2 | Settings stored by the shell; `ShowHiddenChanged` applied to listings and stored | 9.1, 9.7, Requirement 23 |
| view.md §1, §11 | Wiring the frame to real engine data and plugins; clipboard; launching files | Requirements 2, 8, 10, 16, 22 |
| view.md §4.1 | The host owns the navigable history | 4.1–4.3, 4.9, 4.10 |
| view.md §4.4 | Plugin issues badge and diagnostics panel | 12.5, 12.12, 12.13, PD-10 |
| view.md §5.2 | Loading indicator animation and other polish ("integration polish") | Not covered: polish, not a requirement of this story |
