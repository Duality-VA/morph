# Application Shell Integration Specification

**Status:** Final — records the merged MOR-25 implementation  
**Scope:** `crates/app` (the `morph` library and binary) and its `plugin-host` additions  
**Platforms:** Linux and Windows  
**Last updated:** 2026-11-29

---

## 1. Purpose and precedence

This document describes how the pieces of the application shell fit together
after MOR-25: the state the shell owns, the path from a frame message to a
`Command` and back, the plugin runtime and its Response_Pump, the
Plugin_Directories, the Clipboard, the Operation_Queue, opening files, and
settings storage. It also records the final open-decision resolutions (OD1 to
OD4) and proposed-default values (PD-1 to PD-6 and PD-8 to PD-10), and the
complete list of filesystem calls with the Command and thread that makes each.

**Precedence.** When this document and `.kiro/specs/app-shell/requirements.md`
disagree, this document takes precedence once it is merged (Requirement 1.5).
Where a requirement describes a value that the merged code chose differently or
more precisely, the value here is the one that shipped.

The shell is `crates/app`, which builds two targets from one package named
`morph`:

- `crates/app/src/lib.rs` — the library. An integration test target under
  `crates/app/tests/e2e/` can import only a library, so `AppState`, `update`, `Command`,
  the provider constructor and `Startup` are public here.
- `crates/app/src/main.rs` — a thin binary that calls `morph::run` with the
  `Startup` parsed from `--config-dir`.

---

## 2. App_State

`crates/app/src/state.rs` defines `AppState`. Everything is plain data except
`plugin: Option<plugin_host::Runtime>`; the `Option` is required because
`Runtime::shutdown_with_deadline` consumes the value and `Drop for Runtime`
would otherwise block joining every Plugin_Worker (Requirement 2.10, design D3).

| Field | Meaning |
|---|---|
| `frame: view_host::FrameState` | The frame the window draws. |
| `view_area: ViewArea` | Listing phase, active view, definition and drafts. |
| `template: Option<TemplateState>` | The active Template_State, if the view has one. |
| `location: Option<VfsPath>` | The open Location. |
| `history: PathHistory` | Two stacks of `VfsPath`, capped at 256 (Requirement 4). |
| `entries: plugin_host::LocationEntries` | The authoritative Shell_Entry_List read from the host. |
| `store: EntryStore` | The Visible subset the template renders (`StoreEntry` values). |
| `listing`, `listing_epoch`, `dead` | Listing progress and the guard against stale pages. |
| `watch: WatchLife` | `Inactive`, `Live` or `NotLive { reason }`. |
| `load_generation: u64` | Raised on every navigation; stale replies are dropped by generation. |
| `plugin: Option<Runtime>`, `plugin_phase` | The single owner of the Plugin_Runtime. |
| `plugin_dirs: Vec<PathBuf>` | The Plugin_Directories this process uses. |
| `active_view`, `offered`, `active_instance` | The chosen view and the last render that reached the screen. |
| `expanded: BTreeSet<SessionId>` | Folders expanded in a tree. |
| `selection: view_model::selection::Selection` | Host-owned selection, keyed by `view_model` Session_Ids. |
| `clipboard: Clipboard` | A `ClipboardMode` and `VfsPath` values, never Session_Ids. |
| `op_queue`, `running: Option<RunningOp>` | The FIFO operation queue and at most one running operation. |
| `dialog: Option<PendingDialog>` | One modal dialog and the data its reply needs. |
| `settings`, `settings_stored` | The display settings and the value last loaded or written. |
| `config_dir: ConfigDir` | The Settings_File and user plugin directory (Requirement 23.11). |
| `phase` | `Running` or `TearingDown`. |
| `filters: plugin_host::Filters` | `show_hidden` and `name`; applied before the store. |
| `fields: HashMap<SessionId, FieldSet>` | Scraped values, merged into `StoreEntry` on every rebuild. |
| `places: Vec<(Place, VfsPath)>` | The sidebar and the path each row navigates to. |
| `roots_ready`, `startup` | Whether `roots()` answered, and the armed Home fallback. |
| `now: Instant` | The clock the caller sets before each `update`; the reducer reads no clock. |
| `issues_sent`, `diagnostics_open` | The last Issue_Count and whether the drawer is open. |
| `selection_sent` | The last `SelectionSummary`, so an unchanged selection sends nothing. |
| `pending_select` | Engine ids to select once `entries()` holds them. |

No field holds an OS handle other than the `Runtime` inside `plugin`. The
Async_Runtime and the `RunnerCtx` live in `Shell`, outside `AppState`.

---

## 3. Message flow

```text
Iced / Headless_Driver
        │  Msg::Frame | Msg::Template | Msg::ViewArea | Msg::Response | Msg::Reply | Msg::Lifecycle
        ▼
update::update(&mut AppState, Msg) -> Vec<Command>
        │  view_host::reduce(...)                 -> Vec<Effect>
        │  Effect::Request(HostRequest)            -> handle_request -> Vec<Command>
        │  other Effects                           -> Command::RunFrameEffects
        ▼
command::run(Command, RunnerCtx, sink)
        │  Vfs calls, plugin start, settings I/O, the Opener
        ▼
sink: tokio::sync::mpsc::UnboundedSender<Msg>
        │  Msg::Reply(...) or Msg::Response(...)
        ▼
update::update ... (the next turn)
```

- `update` is a pure function of `AppState` and one message. It performs no
  filesystem call, no blocking wait and no plugin call except the in-memory
  Location_API (Requirements 2.6, 28.6).
- A frame message goes through `view_host::reduce`, whose `Effect::Request`
  values become `HostRequest`s handled by `update::handle_request`. Every other
  effect becomes `Command::RunFrameEffects` for the widgets.
- `AppState` never sees a `Vfs`. `Command` carries plain data; `RunnerCtx`
  carries the engine, the runtime `Handle`, the watch-generation channel, the
  operation-done flag and the Opener.
- A host update is fed back through `view_host::reduce` with
  `FrameMessage::Host(update)`, so the frame and `AppState` never diverge.
  Replies that carry a `load_generation` older than `AppState::load_generation`
  are dropped; list pages additionally carry `listing_epoch`.

### The Response_Pump

`Command::StartPlugins` runs `plugin_host::Runtime::start` on the dedicated
`morph-plugin-start` thread. It replies
`Reply::PluginsStarted { runtime, responses }`, which is the only route by
which a `Runtime` enters `AppState` (Requirements 10.2, 10.10). `update` moves
it into `plugin`, sets `plugin_phase = Ready` and returns
`Command::PumpResponses(responses)`.

The pump is one tokio task that calls `responses.recv()` and sends one
`Msg::Response` per `Response`, in receive order. Each `Msg::Response` goes to
`Runtime::observe`, and the returned `LocationEvent`s go to one dispatcher,
`update::views::handle_location_events` (Requirements 10.8, 28.6). The pump
ends when the response channel closes; it is not counted among the Commands
whose replies the harness waits for.

Plugin work is asynchronous and outlives the Command that asked for it, so the
`Headless_Driver` has `wait_for_responses`, `wait_for_watch_events` and
`wait_for_operation` in addition to settling replies.

---

## 4. Plugin_Directories

`crates/app/src/config.rs::plugin_directories` resolves the list, in this order
(Requirement 10.1, OD3):

1. `plugins/` next to `current_exe()`.
2. In a development build only (`cfg(debug_assertions)`), the repository's
   `plugins/` directory, resolved relative to `CARGO_MANIFEST_DIR`.
3. `ConfigDir.user_plugins`, the user plugin directory under the
   Config_Directory.

A non-empty override list — `Startup.plugin_dirs`, which the e2e driver uses —
replaces the whole list, so tests configure Fixture_Plugins through
configuration alone and no compile-time switch decides it (Requirement 10.6).
The resolver calls `current_exe()`, which reads the filesystem on Linux, so it
runs only on the `morph-plugin-start` thread, never on the UI thread
(Requirement 2.7).

`ConfigDir::resolve` performs no filesystem call: it uses the `--config-dir`
value or `dirs::config_dir()` joined with `morph` (Linux) or `Morph` (Windows)
and derives `settings_file` and `user_plugins`.

---

## 5. Clipboard

Morph keeps its own Clipboard: `state::Clipboard { mode: Option<ClipboardMode>,
paths: Vec<VfsPath> }` (`update/clipboard.rs`, Requirement 16). It never reads
or writes the system clipboard; the clipboard test target asserts that no
system-clipboard code is linked (Requirement 16.8).

- `Copy` and `Cut` resolve the Selection to `VfsPath`s through
  `Runtime::resolve`, set the mode and the paths, and send
  `HostUpdate::Clipboard` with the count and mode (Requirements 16.1–16.3).
- In `Cut` mode, every store rebuild re-applies the dimming with `set_cut` over
  the Shell_Entry_List entries whose `Entry.path` is in the Clipboard
  (Requirement 16.4). Replacing the Clipboard clears the old dimming.
- `Paste` enqueues a `Copy` or `Move` operation with the Clipboard paths in
  order and the Location as destination. An empty Clipboard changes nothing.
- After a `Copy`/`Move` ends, `after_paste` clears the Clipboard after a clean
  cut and otherwise keeps exactly the paths that are not the source of a
  completed Item, through `cut_remainder` (Requirements 16.5, 16.6, PD-6).
- A Trash or permanent delete removes the completed paths from the Selection
  and the Clipboard (Requirement 20.7).

The Clipboard stores paths, not Session_Ids, because a Session_Id ends with its
Location_Session.

---

## 6. Operation_Queue

The Engine runs one operation at a time and never queues one, so the Shell
keeps the queue (`update/operations.rs`, Requirement 17).

- `state.op_queue: VecDeque<OperationRequest>` is FIFO; `state.running:
  Option<RunningOp>` holds at most one operation (Requirement 17.1).
- `enqueue` starts the request when nothing runs and appends it otherwise.
  `start` publishes `HostUpdate::Operation { status: Some(...), queued }` and
  returns `Command::StartOperation { generation, request, cancel }`.
- The operation task owns the `OperationHandle` from `Vfs::start` until
  `next()` returns `None`; dropping the handle would cancel the operation, so
  one task must own it (Requirement 17.3). It selects between the cancel token
  and the stream.
- `HostRequest::CancelOperation` cancels the token; the task calls
  `OperationHandle::cancel` and keeps reading until `Finished`, so the Engine's
  rollback completes (Requirement 17.9).
- A `start` error raises a danger notification saying no file was touched, then
  starts the next operation. `DestinationInsideSource` gets its own message
  (Requirements 17.5, 19.4).
- `Progress`, `Skipped`, `ItemFailed` and `Finished` are fed back as
  `Reply::OperationEvent`. Progress updates the status bar (the Frame renders
  the percentage from the raw totals; the Shell has no percentage helper and
  adds no `update/progress.rs`). `Finished` raises
  `view_host::notify::result_notification`, starts the next request, and
  re-lists the Location when the Live_State is not `Live` (Requirements 17.6 to
  17.13, 18.12).
- `Paste`, `Trash`, `DeletePermanently`, `NewFolder` and `Rename` all end in the
  same queue. A paste into a Clipboard folder or its descendant is refused at
  enqueue time by lexical `VfsPath::is_within` (PD-5); the Engine's
  `DestinationInsideSource` stays authoritative at `start`.

---

## 7. Opening files

Opening is a two-step resolve-then-open (`update/opener.rs`,
`opener_impl.rs`, Requirement 22).

1. `LocationEvent::OpenRequested { id }` arrives from a plugin action or a
   template press.
2. `update::opener::requested` calls `Runtime::resolve(id)`. A plugin-supplied
   string never reaches the OS.
3. A resolved `Some((path, Some(entry)))` that is a directory navigates into it.
   A non-directory becomes `Command::OpenInDefaultApp { path }`, which calls
   the `Opener` on a `spawn_blocking` thread. `None` or `Some((path, None))`
   files a `Warning` and changes nothing else; an `OpenError` raises a danger
   notification.
4. `HostRequest::OpenPluginDirectory` opens `ConfigDir.user_plugins` through the
   same Opener.

The `Opener` trait exists so tests install a recording fake. No Opener code
lives in `engine-core`.

---

Opening a Uri_Action runs the Shell's allowlist check, then the Opener on the
blocking pool. Opening with a role resolves the editor through the Role_Resolver
(reading the `[open_with] editor` setting, `$VISUAL`/`$EDITOR` and PATH), then
starts exactly one process with the entry's native path as its only argument;
the start runs through the Launcher on the Async_Runtime and never builds a
shell command line.

## 8. Settings storage

`crates/app/src/settings.rs` holds the serde model, and `update/settings.rs`
holds the decisions (`crates/app/src/update/settings.rs`, Requirement 23).

- The file is TOML under the Config_Directory (`settings.toml`). `serde` is a
  new workspace dependency; `toml` was already pinned. Every field is
  `#[serde(default)]` and `deny_unknown_fields` is not set, so a missing field
  takes its default and an unknown key is dropped (Requirement 23.10).
- `ThemeSetting` and `DensitySetting` mirror the `view_model` enums, which
  derive no serde traits. `font_scale` is clamped to the nearest
  `FontScale::STEPS` value and `sidebar_width` with `SidebarWidth::clamped`
  before a value reaches the frame or a write (Requirement 23.8).
- Boot issues `Command::LoadSettings`; defaults apply until it answers. A
  missing file gives defaults. An unparseable file gives defaults, is renamed
  to `<name>.bad` and raises a warning (PD-8). A read error gives defaults and a
  warning.
- `Command::StoreSettings` writes `<file>.tmp` and renames it over the target;
  a failed rename removes the temporary file so the old file stays intact
  (PD-9). A failed write raises a warning and keeps the in-memory value.
- `ShowHiddenChanged` stores `show_hidden` (Requirement 9.7).
  `SetTheme`, `SetFontScale`, `SetDensity` and a drag's `CursorMoved` assign the
  frame field and emit no request, so `after_frame_change` compares the frame's
  `DisplaySettings` with `settings_stored` and issues one `StoreSettings` on a
  difference. While `frame.sidebar_dragging` is true nothing is stored; the
  whole drag is written once on `DragEnded` (Requirement 23.6).
- Every read and write runs on the Async_Runtime's blocking pool; the
  Config_Directory is always the startup parameter, and every test passes a
  `tempfile` directory (Requirements 23.2, 23.11).

---

## 9. Open decisions (OD1 to OD4)

### OD1 — Opening a file in its default application: **Option A, the `opener` crate**

The shell declares a small `Opener` trait and ships `SystemOpener` over
`opener` 0.9.0. `opener::open` receives the native path of the resolved
`VfsPath` as one OS argument, never as a shell command line, so no
plugin-supplied text is interpreted (Requirement 22.4). The trait is what lets
the e2e suite install a recording fake instead of launching applications.
Option B (hand-written `xdg-open` / `ShellExecuteW`) was rejected because it
needs FFI or process-spawning code in the shell for behaviour the crate already
tracks per platform.

### OD2 — Per-user config and plugin directories: **Option A, the `dirs` crate**

`ConfigDir::resolve` uses `dirs::config_dir()` and joins `morph` on both
platforms, giving `~/.config/morph` and `%APPDATA%\morph` (Windows paths are
case-insensitive, so the spelling the code uses is the one the specs name). The
value is only the default of the `--config-dir` startup parameter; no test
resolves the default, and `ConfigDir::resolve` performs no filesystem call
(Requirements 23.1, 23.11). Reading XDG and the Known Folder by hand (Option B)
was rejected because it duplicates platform rules, including the Windows
roaming versus local distinction.

### OD3 — Where a release build finds bundled plugins: **Option A, `plugins/` next to the executable**

`plugin_directories` uses `current_exe()` and its parent. A development build
additionally searches the repository `plugins/` directory, and the user plugin
directory is always last. A packaged build must copy `plugins/` next to
the binary (the release's `morph-plugins.zip` carries it). The fixed build-time path (Option B) was rejected because it breaks
relocatable installs and makes the repository path override test-only state.

### OD4 — Bounding the plugin host's Rust-side reads: **Option A, read with a timeout**

`plugin-host/src/bounded_read.rs` runs each discovery/load read on a
short-lived `morph-bounded-read` helper thread and waits with
`recv_timeout(2 s)` (PD-3). A timed-out read fails only that plugin, with a
diagnostic whose message names the timeout, and loading continues with the
other plugins. The abandoned thread cannot be cancelled; it stays blocked until
the kernel returns, which is the accepted cost of bounding a call with no
cancellation. The watchdog (Option B) was rejected because it needs a monitor
thread and a shared flag per read while still leaving the blocked thread behind;
the per-read thread keeps the abandoned state local and bounded by the number
of reads.

---

## 10. Proposed defaults (PD-1 to PD-6, PD-8 to PD-10)

PD-7 was withdrawn and has no value.

| ID | Final value in the merged code | Rationale |
|---|---|---|
| PD-1 | `Runtime::shutdown_with_deadline` waits **2 s** after window close; the Async_Runtime's `shutdown_timeout` is **1 s**, started after the plugin and operation waits end (`update/teardown.rs::Budget`) | 2 s covers every plugin.md §14 call budget (the largest is the 2 s `fs.*` budget); 1 s is enough for Commands that only wait on channels. |
| PD-2 | **5 s** total teardown; the running operation's `Finished` wait ends at most **3 s** after window close and runs concurrently with PD-1 (`Budget::TOTAL`, `Budget::operation`) | `max(2 s, 3 s) + 1 s = 4 s`, leaving 1 s for the Watch close, the settings write and process exit. A worker stuck in a hung read is detached and logged rather than waited for. |
| PD-3 | **2 s** per Rust-side plugin-host read (`bounded_read::LIMIT`) | Equals the plugin.md §14 `fs.*` budget, so one limit applies to every plugin-related read. |
| PD-4 | **99** `create_dir` attempts for the prefilled New-folder name (`names::ATTEMPTS`) | Each retry is a separate `create_dir` round trip, slow on a network share; 99 is far more than the race needs and stays below the Engine's 9999 Keep_Both cap. The Shell numbers from `New folder`, then `(2)`, against the Shell_Entry_List including hidden entries. |
| PD-5 | Refuse a paste into a Clipboard folder or its descendant at enqueue time, by lexical `VfsPath::is_within` (`update/operations.rs::paste`) | Advisory only: the Engine's canonical `DestinationInsideSource` check at `start` stays authoritative. The early check gives feedback before queued operations ahead of it finish. |
| PD-6 | After a partial or cancelled cut paste, keep exactly the not-completed paths in the Clipboard (`clipboard::cut_remainder`) | view.md §4.5 defines only the successful case; keeping the rest lets the user paste again. A clean cut clears the Clipboard. |
| PD-8 | Rename an unparseable Settings_File to `<name>.bad` (`update/settings.rs::load`) | Keeps the user's data for inspection instead of overwriting it with defaults. |
| PD-9 | Write the Settings_File to `<name>.tmp` and rename it over the target (`update/settings.rs::store`) | A crash during the write leaves either the old or the new file, never a truncated one. A failed rename removes the temporary file. |
| PD-10 | The Issue_Count counts `Warning` and `Error` diagnostics of the Diagnostic_Set; `Info` rows appear in the drawer but not in the count (`update/diagnostics.rs::refresh`) | view.md §4.4 defines no count and view-host counts nothing. A missing Plugin_Directory is normal for the user plugin directory, records `Info`, and must not show "1 issue" on every start. |

---

## 11. Filesystem calls, Commands and threads

The UI thread never touches the filesystem (Requirement 2.7). "Async worker"
means a worker thread of the `morph-worker` Async_Runtime; "blocking pool" means
that runtime's blocking pool; the two plugin threads are dedicated
`std::thread`s.

| Filesystem call | Made by | Command | Thread |
|---|---|---|---|
| `Vfs::roots` | `update/navigation.rs` boot and focus | `Command::Roots` | Async worker |
| `Vfs::watch` | `update/folder.rs::open_location` | `Command::OpenWatch` | Async worker |
| `WatchStream::next` / `close` | the watch task in `command::run` | `Command::OpenWatch` (task lifetime), `Command::CloseWatch` (generation bump) | Async worker |
| `Vfs::list` (location pages) | `update/folder.rs` | `Command::ListPage` | Async worker |
| `Vfs::list` (expanded folders) | `update/tree.rs` | `Command::ListChild` | Async worker |
| `Vfs::stat` | `update/navigation.rs` (typed path), `update/recovery.rs` | `Command::Stat` | Async worker |
| `Vfs::create_dir` | `update/operations.rs::create_folder` | `Command::CreateDir` | Async worker |
| `Vfs::rename` | `update/operations.rs::submit_rename` | `Command::Rename` | Async worker |
| `Vfs::start` | `update/operations.rs::start` | `Command::StartOperation` | Async worker |
| `OperationStream::next` / `cancel` | the operation task in `command::run` | `Command::StartOperation` | Async worker |
| `std::fs::read_to_string` of the Settings_File | `update/settings.rs::load` | `Command::LoadSettings` | blocking pool |
| `std::fs::rename` to `<name>.bad` | `update/settings.rs::load` | `Command::LoadSettings` | blocking pool |
| `std::fs::create_dir_all`, `write`, `rename`, `remove_file` of the Settings_File and its `.tmp` | `update/settings.rs::store` | `Command::StoreSettings` | blocking pool |
| `std::fs::create_dir_all` of the user plugin directory, then the launch | `command::open_plugin_directory` | `Command::OpenPluginDirectory` | blocking pool |
| `opener::open` of one resolved path (a process launch) | `opener_impl::SystemOpener` | `Command::OpenInDefaultApp` | blocking pool |
| `current_exe` and plugin-directory discovery (`std::fs::read_dir`, `metadata`, `read_to_string`, `read`, `canonicalize`) | `config::plugin_directories`, `plugin_host::discovery`, `plugin_host::sandbox` | `Command::StartPlugins` | `morph-plugin-start`, with each read on a `morph-bounded-read` helper thread |
| A plugin's `fs.*` calls | `plugin-host` over `FsAccess { vfs, handle }` | none (a plugin location call) | plugin worker thread, dispatching to an Async worker |
| `Runtime::shutdown_with_deadline` (joins Plugin_Workers; does not itself read) | `update/teardown.rs::run` | none (a lifecycle message) | `morph-plugin-shutdown` |
| `dirs::config_dir()` (platform API, no directory read) | `config::ConfigDir::resolve` | none (startup) | UI thread at boot |

The plugin host's `Location_API` (`open_location`, `add_page`, `apply_event`,
`entries`, `set_filters`, `resolve`, `choose_view`, `deliver_action`,
`set_selection`, `reload`, `record_runtime_diagnostic`, …) performs no
filesystem call and no blocking wait on a Plugin_Worker; it only updates memory
under short locks and queues messages. That is why the `Update_Function` may call
it directly (Requirement 2.6, 28.6).

### Threads

| Thread | Work |
|---|---|
| UI thread (`morph` main) | Iced update and view, `update::update`, the in-memory Location_API, dispatching Commands |
| `morph-worker` (Async_Runtime workers) | every `Vfs` future and the watch/operation stream tasks |
| Async_Runtime blocking pool | Settings reads/writes and the Opener |
| `morph-plugin-start` | `Runtime::start`, Plugin_Directory resolution and plugin discovery/load |
| each plugin's own thread (named by its id) | the Lua worker and its mailbox |
| `morph-bounded-read` | one bounded discovery/load read each |
| `morph-plugin-shutdown` | `shutdown_with_deadline` at teardown |

Teardown starts the plugin wait (2 s, on `morph-plugin-shutdown`) and the
operation wait (3 s, on the UI thread reading `operation_done`) together from
the window close, closes the Watch through the generation bump, and shuts the
Async_Runtime down with 1 s after the window loop returns. The total stays
inside 5 s even when a Plugin_Worker is blocked in a hung read (Requirements 3.1
to 3.8).

---

## 12. Recording_Vfs coverage

Requirement 25 asks the e2e suite to prove that no `Vfs` method runs on the
thread that drives the `Update_Function`. The driver wraps every provider —
the Fake_Provider and the real temporary directory alike — in
`crates/app/tests/e2e/support/recording_vfs.rs`. That wrapper records
`std::thread::current().id()` on every `Vfs` method and on each step of a watch
or operation stream; `Headless_Driver::assert_vfs_idle_on_driving_thread` fails
the test and names each offending call. `scenario_recording.rs` proves the check
itself: a deliberate `roots()` on the driving thread is recorded, the assertion
fails with the call's name, and a `Location_API` call leaves the log unchanged.

**The Recording_Vfs does not cover the Location_API.** Those calls never pass
through `Vfs`: they are in-memory operations on the `Runtime` (§11). Their
no-filesystem, no-blocking contract is covered by the `plugin-host` tests of
Requirement 28.7:

- `crates/plugin-host/tests/entries.rs` — the projection equals the plugin's
  `data.entries` under any interleaving of pages, Watch events and Filters.
- `crates/plugin-host/tests/bounded_reads.rs` — each hung discovery/load read
  fails only its plugin, within the per-read limit.
- `crates/plugin-host/tests/runtime_diagnostic.rs` — the runtime diagnostic
  ring, its 4 KiB cap and 200-entry eviction.
- `crates/plugin-host/tests/shutdown_deadline.rs` — the deadline shutdown, and
  the Location_API answering promptly while every worker is blocked.

---

## 13. End-to-end suite (Requirement 26)

`crates/app/tests/e2e/` is the `e2e` test target of `crates/app`. `support/scenario.rs`
materialises one `Tree` twice: over the Fake_Provider (wrapped in the
Recording_Vfs) and over a real `tempfile` directory (whose `roots()` reports the
fixture as the only Home root). Both variants use a temporary Config_Directory,
sort names before every assertion (`scenario::sorted`), and skip a variant with
a reason where the OS cannot express the feature.

| Scenario | Test | Requirements |
|---|---|---|
| Navigate via Places, breadcrumbs, Back, Forward, Up; Location and History each step | `scenario_navigation` | 26.3 |
| Toggle hidden, then filter by name; Visible_Entries and item count | `scenario_hidden_filter` | 26.4 |
| Multi-select; status-bar counts | `scenario_multi_select` | 26.5 |
| Copy and paste into the source folder; `report (1).pdf` | `scenario_copy_paste` | 26.6 |
| Cut and paste; entries move and the Clipboard clears | `scenario_cut_paste` | 26.7 |
| Rename an entry, then create a new folder | `scenario_rename_new_folder` | 26.8 |
| Trash, then Shift+Delete with its confirmation | `scenario_delete` | 26.9, 26.15 |
| A file created outside Morph appears without a user action | `scenario_external_create` | 26.10 |
| A folder without permission shows the cannot-open state with Back enabled | `scenario_no_permission` | 26.11 |
| A Fixture_Plugin whose `render` raises; failure card and a responsive Frame | `scenario_render_raises` | 26.12 |
| An expanded tree folder renamed from outside stays expanded from the new path | `scenario_renamed_expanded` | 26.16 |
| The Recording_Vfs check fails and names the call | `scenario_recording` | 25.2–25.4 |

**Trash gating (Requirements 26.14, 26.15).** The Fake_Provider's Trash is
in-memory and its variant runs in-process always. On Linux the real-directory
variant re-executes the test binary with `XDG_DATA_HOME` inside a temporary
directory, so the Trash lands there and is removed with it. On Windows the
real-directory variant runs only when `MORPH_WINDOWS_TRASH_TESTS=1` is set; by
default the test prints the skip reason, so the suite never fills the machine's
Recycle Bin. The user-permission scenario is skipped on a real directory with
its reason: an ordinary process cannot deny itself access to its own temporary
directory without ACL changes or another user.

---

## 14. Quality gates on this host

Observed on Windows 11 Pro, Rust 1.100 (MSVC), 2026-11-29, after the group-22
scenarios and this document were added:

| Gate | Command | Result |
|---|---|---|
| Formatting | `cargo fmt --all -- --check` | **pass** (exit 0) |
| Lints | `cargo clippy --workspace --all-targets -- -D warnings` | **pass** (exit 0) |
| Tests | `cargo test --workspace` | **pass** (exit 0); the `e2e` target ran 106 tests, 0 failed |

The manifest-level `cargo::unused_dependencies` notices for
`engine-platform-linux` on a Windows build are pre-existing and
platform-conditional; they are warnings, not gate failures.

Requirement 27.3 to 27.5 checks:

- **No `unwrap()` or `expect()` on filesystem, plugin or user input.**
  `crates/app/src` has none outside `#[cfg(test)]` modules; every `unwrap` or
  `expect` in the crate is in test code.
- **`anyhow` only inside `crates/app`.** The only files that name it are
  `crates/app/src/{app,config,lib,main}.rs`.
- **Dependency directions.** `crates/view-model/tests/dependency_direction.rs`
  passes: `dependency_rules_hold` and `ui_sources_do_not_use_std_fs` both pass.

The Windows-machine run (`node tests/windows/windows-test.mjs test`, or the VM
fallback) and the Linux CI job are developer steps (tasks 24.1 to 24.6) and
are recorded in Jira story MOR-25, not here.

---

## 15. Assistant integration

The Grant_Store is read at startup on the Async_Runtime; the Shell hands the
set to `Runtime::set_grants` and writes changes through a temporary file and a
rename. The Role_Resolver runs on every press and when the Settings_File loads.
The editor launch and URI opening run on the Async_Runtime's blocking pool, and
the PATH probe is cached for the app session.

### 15.1 Dependency and channels

`app` (the `morph` package) is the only crate that depends on `ai-host`.
`ai-host` depends on `engine-core` and `view-model` only among workspace crates;
the private `providers::rig` module is the sole place a `rig_*` crate is named.
`crates/view-model/tests/dependency_direction.rs` enforces both rules.

The Shell starts `AssistantRuntime` as a `Command` at boot and pumps its
`AssistantEvents` receiver one message at a time, exactly like the plugin
response pump. `AssistantHandle::send` only queues, so it is safe on the
user-interface thread.

Child_Counts follow the same command/reply shape: when the active template
reads `child_count`, the Shell queues visible folders first and runs at most
four `Command::CountChildren` jobs on the Tokio runtime. Each job pages the Vfs
with the Location's hidden rule up to 10,000 entries; a `Modified`, `Renamed`,
`Removed` or `RescanRequired` event invalidates the cached count, and leaving
the Location bumps the generation so late replies are dropped.

```text
Update_Function ── AssistantRequest ──▶ AssistantRuntime (Tokio)
      ▲                                        │
      └──── Msg::AssistantEvent ◀── AssistantEvents pump ◀── AgentLoop
                                                     │
                                        ToolRequest │ oneshot
                                                     ▼
                                      Msg::AssistantToolRequest
                                                     │
                                        Vfs / OperationQueue (Command)
```

### 15.2 Requests, events and the tool bridge

A request is one of start turn, stop, retry, continue or connection test. The
runtime fixes the Turn's `TurnContext` and Scope_Folder at start, compiles the
Instruction_Set and runs the provider stream. Events are text and reasoning
deltas, Step start/result, Status, Approval, Warning, Error and exactly one
`Ended`.

`ToolEnvironment` is implemented in `app` as a channel bridge. Each async
method creates a oneshot reply, sends `Msg::AssistantToolRequest`, then awaits
the reply. The update function validates the Turn generation and creates
existing engine Commands; no mutex is held across an await. `ai-host` never
calls `Vfs` for a user file itself.

### 15.3 Threads

| Work | Thread |
|---|---|
| Panel widgets and `assistant::reduce` | user-interface thread |
| Provider stream, agent loop, chat and tool-log writes | Tokio |
| OS keychain (`keyring`) | `spawn_blocking` |
| `prepare_plugin` and plugin discovery | `spawn_blocking` |
| Readers (`doc.read`, `peek_file`) | two `morph-reader-<n>` threads, 16 MiB stacks, queue 16; `peek_file` waits on a Tokio oneshot |
| Thumbnail decodes | `Command::DecodeThumb` on the Async_Runtime: `Vfs::stat` and `Vfs::read` (≤ 20 MiB), then `image` 0.25.10 on `spawn_blocking`; at most two in flight; the Update_Function builds `Handle::from_rgba` and never decodes |
| `Vfs` calls and queued operations | Shell Commands on the Async_Runtime |

A tool call cannot run on the thread that drives the Update_Function. The
`assistant_threading` e2e scenario fails if a `Vfs`, store, key or provider call
is observed there.

### 15.4 Data directory, settings and keys

`--data-dir <path>` defaults to `$XDG_DATA_HOME/morph` (`~/.local/share/morph`)
on Linux and `%APPDATA%\morph` on Windows. Chat files live in
`<Data_Directory>/chats/<id>.json`, the tool log in
`<Data_Directory>/tool-log.jsonl` with `tool-log.1.jsonl` as its rotation.

The `[assistant]` settings table stores `open`, `width`, an optional
`active_connection`, `[[assistant.connections]]` (id, label, provider, URL,
model id; never a key) and `[[assistant.folder_grants]]`. Assistant fields
default individually, unknown keys are ignored, and width is clamped to
300..=640 on load and write. API keys live only in the OS keychain under
service `morph`, account `connection/<uuid>`, opened lazily by a test, a Save or
a Turn — never at application start. On Linux, an unavailable Secret Service
selects a process-memory map for the session and reports `SessionOnly`; a locked
store stays an error. Windows never falls back.

### 15.5 Plugin-install sequence

```text
Fake/real model proposes propose_plugin
  → ai-host validates id, paths, count, bytes and view declarations
  → Approval_Card
  → Approve fixes PluginInstallPermit (id, root, files, conversation)
  → Shell creates <user-plugin-dir>/<id>/views and writes files (CreateNew)
  → blocking prepare_plugin
  → Runtime::add_plugin (no filesystem call, no wait)
  → plugin response pump → Runtime::observe → LocationEvent::PluginAdded
  → matches → ordinary ViewChosen with the expanded offered list
  → success card offers Switch to this view
```

A failed load returns diagnostics as the next tool result. At most three
repairs may Replace those same files within the same install; after the third
failure the files stay and one error card names the folder.

### 15.6 Known deviations from the MOR-27 implementation plan

Three points shipped differently from `.kiro/specs/ai-panel/design.md`. Each is
deliberate, and each has the reason it was needed. The requirement behind the
behaviour is still met unless the row says otherwise.

**1. The Permission_Gate runs in the wrapped `ToolEnvironment`, not in the
adapter's `GateHook` (design D-AI-4, task 14.14).**

`ProviderClient::run_turn` has two implementations: the private Rig adapter and
`FakeModel`. Only the adapter has Rig hooks, so a gate inside `GateHook` would
apply to exactly one of them. Requirement 19.4 and the property tests of 33.2
require a `Fake_Model` Turn to obey the same policy — including that no file
effect happens without a user event or an eligible grant — so the single policy
point has to sit at the boundary both providers already cross. `agent::run`
wraps the Shell's environment in `GatedEnvironment`, so every call decodes into
typed arguments, asks the gate, awaits a card when the gate asks, and only then
reaches the Shell. `AllowedCall` remains unconstructible outside the gate. The
adapter's `GateHook` keeps its own job: it decodes the arguments and refuses a
call that does not match its tool's struct, so a malformed call never reaches
the gate or the Shell.

**2. Approved Plans run on the Async_Runtime through `Vfs::start`, one
operation at a time, instead of through the interactive Operation_Queue
(Requirement 15.5).**

A plan runs inside a tool call, which is answered on a `oneshot` from Tokio.
The Operation_Queue's state machine is owned by the `Update_Function` and is
driven by `Msg::Reply(OperationEvent)`; awaiting a queue-owned operation from
the tool call would make `update/operations.rs` hold assistant plan state across
an unbounded number of operation events and would keep the reply channel alive
across them. That file is shared with MOR-26 and task 15.2 explicitly forbids
changing it. `Vfs::start` is the same engine entry point the queue submits to,
so the properties that matter still hold: one operation at a time in card order,
each awaited to its summary, stop at the first failure with later rows NotRun,
cancellation, the final Keep_Both name, and `This location has no Trash` for an
unsupported Trash. The loss is presentational only: the status bar does not
animate plan progress.

**3. The privacy line is recorded and shown in Panel_Settings, but is not
written inside the Step row (Requirement 20.1).**

Requirements 20.2, 20.3 and 20.4 are met: the Shell adds one `PrivacyRecord`
with the time, path, bytes, Connection label and Conversation title when a
content-bearing result is sent, keeps it in memory, and the Privacy section
lists the session newest first with the total. The Step row's text, however, is
ownered by the provider adapter, which builds it from the tool *result* before
the Shell can know the byte count. Writing `Sent <name> (<size>) to <Provider>`
inside that row would need a second, assistant-specific mutation path from the
Shell into the adapter's event stream. The record and its visible list were kept
instead of adding that path.

**4. The Setup transition tests are named `assistant_connect.rs` and
`assistant_connect_fields.rs` (tasks 11.2 and 11.3 name `assistant_setup*.rs`).**

Cargo names a test binary after its file stem, and Windows' installer-detection
heuristic requires elevation for any executable whose name contains `setup`,
`install`, `update` or `patch`. `assistant_setup-<hash>.exe` therefore failed at
process creation with `os error 740` ("never executed") on the Windows machine,
in every run, while the other fifteen `view-host` test binaries ran normally. The
files were renamed so the suite is runnable on both hosts.

Two further notes that are not deviations but were found by the gates: a
`gsk_` key containing `sk-` was redacted in two passes (Property 42 idempotency),
and Windows reports `CreateNew` over an existing directory as ACCESS_DENIED,
which now maps to `AlreadyExists`.
