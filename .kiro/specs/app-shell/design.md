# Design Document

Feature: app-shell, Jira MOR-25 "Integration: app shell wiring, end to end".

| Relation | Story | What crosses the boundary |
|---|---|---|
| Builds on | MOR-17…MOR-24 (engine, platforms, plugin host, view host) | `Vfs`, `LocalFs`, the platform crates, `plugin_host::Runtime` and its Location_API, `view_host::FrameState`, `reduce`, `HostRequest`/`HostUpdate`/`Effect`, `ViewArea`, `TemplateState`, `EntryStore` |
| Blocks | MOR-26 (`default-explorer`, `notes`) | A running app that loads plugins through the public Plugin_Directories and renders their views |
| Produces later | `docs/specs/integration.md` | The Integration_Spec required by Requirement 1; written as a task, not by this design |

## Overview

MOR-25 fills `crates/app/src/main.rs`, today an empty `main()`, with the wiring that
turns the three subsystems into Morph: a real Iced window on a real folder that lists
real files, with navigation, host-owned selection, Morph's own clipboard, queued file
operations, opening files in their default application, and per-user settings.

The shell owns the only crate that depends on `view-host`, `plugin-host` and the engine
crates together. Its job is wiring, not logic: every content decision already lives
below it. The engine decides conflict naming, validation, rollback and name rules; the
plugin host owns the Entry_Model, the view choice memory, scoring and rendering; the view
host owns the frame reducer, the templates and the view-area states. The shell routes
messages between them and performs filesystem work off the UI thread.

The design is organised as a classic Iced application split into three testable layers:

1. **`App_State`** - one owned value with no OS handles; its only handle-owning member is the
   Plugin_Runtime, held as `Option<plugin_host::Runtime>` so teardown can consume it.
2. **`Update_Function`** — a pure function `(App_State, Msg) -> (App_State, Vec<Command>)`
   that performs no I/O, so the whole flow is testable headlessly (Requirement 25, 26).
3. **`Command` runners** — the only place that touches the filesystem, plugins or the
   Opener, each running on the tokio **Runtime**, never the UI thread.

This mirrors the pattern `view-host`'s own `reduce`/`Effect` split already uses, and the
`examples/frame.rs` harness already drives: `reduce` returns `Vec<Effect>`, the app turns
each `Effect` into a `Command`, and `HostUpdate`s flow back as messages.

### Research summary

Findings that shaped the decisions below, with sources checked during design:

- **Opener crate (OD1).** `opener` (MIT OR Apache-2.0, dual-licensed) exposes
  `opener::open(path: impl AsRef<OsStr>)`, which converts file paths to native paths and
  calls `ShellExecuteW` on Windows and `xdg-open` on Linux, passing the path as a separate
  argument (never a shell line) ([crates.io/crates/opener](https://crates.io/crates/opener)).
  The alternative `open` (MIT) is also current. Both are credible; the rationale for
  choosing `opener` is in OD1. Versions and exact transitive dependencies are as reported
  during design; re-check on crates.io at task time before pinning. Content was rephrased
  for compliance with licensing restrictions.
- **Directories crate (OD2).** `dirs` (MIT OR Apache-2.0) exposes `dirs::config_dir()`
  returning `$XDG_CONFIG_HOME` or `$HOME/.config` on Linux and `{FOLDERID_RoamingAppData}`
  (`%APPDATA%`) on Windows ([crates.io/crates/dirs](https://crates.io/crates/dirs)).
  Alternatives checked: `directories` and `etcetera`, both MIT OR Apache-2.0. OD2 explains
  the choice. Versions are as reported during design; re-check on crates.io at task time
  before pinning. Content was rephrased for compliance with licensing restrictions.
- **Iced shutdown.** Iced 0.14 runs the tokio runtime itself; closing the window ends the
  runtime loop. There is no synchronous "window closing" callback that can block, so
  bounded teardown (Requirement 3) must be driven from a `window::close_requests()`
  subscription (`iced_runtime-0.14.0/src/window.rs:260`) and `window::latest()`
  (`window.rs:294`) / `iced::exit()` (`iced_runtime-0.14.0/src/lib.rs:124`, re-exported at
  `iced-0.14.0/src/lib.rs:542`; there is **no** `get_latest`), performing teardown on a
  dedicated lifecycle path rather than as a `Command`, because
  `Runtime::shutdown_with_deadline(self, ..)` consumes the Plugin_Runtime and the pure
  Update_Function cannot construct a `Command` that carries a moved handle. The application is built with the functional
  `iced::application(boot, update, view)` builder and `.exit_on_close_request(false)`
  (`iced-0.14.0/src/application.rs:79,269`). Content was rephrased for compliance with
  licensing restrictions.
- **Plugin-host threading (OD4).** `plugin_host::Runtime::start` performs every Rust-side
  read as inline `std::fs::*` calls on its own call path: `std::fs::read_dir` of each
  plugin root (`discovery.rs:57`), `entry.metadata()` (`:73`), the `plugin.toml`
  `std::fs::read_to_string` (`:189`), and, inside `resolve_entry` (`:203`),
  `std::fs::canonicalize` (`:209`, `:212`), `std::fs::metadata` (`:219`) and `check_case`
  (`:238`, which itself `std::fs::read_dir`s each component at `:245`); the sandbox adds
  `std::fs::read` of the entry script (`sandbox.rs:84`) and, for a `require` module,
  `std::fs::metadata` (`:256`), `std::fs::read` (`:262`), `std::fs::canonicalize` (`:294`,
  `:316`) and `check_case` (`:328`). Each worker owns a non-`Send` `mlua::Lua` on its own
  OS thread and talks to the `Runtime` by channel; `start` and `shutdown` are the only
  blocking `Runtime` methods, and `main.rs` is today an empty `main()`, so the shell does not
  call them yet. This shapes OD4 toward a bound that lives inside `plugin-host`, not the
  shell.
- **`Runtime::reload` does not block.** `reload` (`runtime.rs:435-446`) respawns the worker
  only when its `JoinHandle::is_finished()` is already true; `respawn` (`:640-681`) then
  `join()`s that finished thread, which returns at once, spawns a new OS thread and the
  caller sends `Request::Reload`. The new worker reads its entry script on its own thread. So
  `reload` makes no filesystem call and no blocking wait on the caller's thread, and it
  belongs to the Location_API the `Update_Function` may call (Requirement 2.6).
- **Unverified hand-offs resolved by reading code:**
  - Req 11.3/11.4: `plugin_host`'s `Runtime::choose_view` records the choice in
    `LocationState::memory` keyed by `VfsPath`, and `open_location` does **not** clear
    that map; `decide()` prefers a remembered view that is still offered. The test
    `view_choice.rs::a_remembered_view_beats_a_higher_score` proves a reopened location
    re-activates the remembered view, and `a_failed_remembered_plugin_reports_the_lost_view`
    proves the fallback plus `lost` reporting. The shell therefore drives `choose_view`
    and reacts to `LocationEvent::ViewChosen`; it does not re-implement the memory.
  - Req 13.4: `view_host`'s `TemplateState::collapse` removes the folder from its own
    `expanded` set, rebuilds its display and emits `TemplateOutput::Collapse(id)` plus a
    pruned `Selection`. It never touches the `EntryStore`. So the shell must call both
    `Runtime::collapse(id)` and `EntryStore::drop_children(id)` when it sees a `Collapse`.
  - The Windows watch rule has no reachable trigger in this app: the shell watches only the
    Location (Requirement 13.8) and acts only on its children, so it never renames, moves
    or deletes a path at or above the watched folder. Requirement 21 therefore covers
    scraped field values, and no watch-closing code or `PermissionDenied` retry exists
    (PD-7 is withdrawn).
  - Linux real-directory Trash test: a test cannot set `XDG_DATA_HOME` for itself
    (`std::env::set_var` is `unsafe` in edition 2024 and the workspace denies `unsafe`),
    and must never fill the runner's real Trash. `engine-platform-linux/tests/linux_trash.rs`
    solves this by re-executing its own binary as a child with `XDG_DATA_HOME` inside a
    `TempDir`. The e2e suite reuses that mechanism for the real-directory Trash variant on
    Linux (see Testing Strategy).

## Goals and non-goals

**Goals**

- One Iced window opens on the home folder and lists its real files (Requirement 2).
- A pure `Update_Function` and `App_State` with every filesystem call on the Runtime,
  proven by a recording `Vfs` wrapper (Requirements 2.6, 2.7, 25).
- Navigation, history, breadcrumbs, typed paths, Places (Requirements 4, 5, 6).
- Watch-first folder data: `open_location`, watch, then paged listing, with event
  application and deleted-location recovery (Requirements 7, 8).
- Hidden/filter handling, view choice and switching, tree expansion, selection, the
  clipboard, the operation queue, new folder/rename, delete, opening files and settings
  (Requirements 9–23).
- Bounded startup and teardown even when a plugin read or filesystem read hangs
  (Requirements 3, 14).
- `make run` and README "Getting started" from a clean checkout (Requirement 24).
- A headless end-to-end suite under `crates/app/tests/e2e/` (Requirement 26) and the quality gates
  on both platforms (Requirement 27).

**Non-goals**

- Shipping `default-explorer` and `notes` (MOR-26). This story uses Fixture_Plugins.
- Writing `docs/specs/integration.md` (a task of this spec, not this design).
- Persisting the per-folder view choice across restarts, the context menu (V-018),
  thumbnails (V-019), watching expanded folders (V-021), the system clipboard, drag and
  drop, tabs (all out of scope per the requirements).
- Any change to `engine-core` or the view-host reducer.

**In scope in `plugin-host` (Requirement 28).** This story adds three additive public
methods to `plugin_host::Runtime`, because the shell must read the host's entry model
rather than keep a second apply rule, file its own diagnostics, and tear down with a
deadline: `entries()`, `record_runtime_diagnostic` and `shutdown_with_deadline` (see
"Plugin-host additions" below and D1). The existing Location_API, `shutdown()` and
`ShutdownReport` are unchanged.

## Architecture

### Crate layout

The shell stays one crate, `crates/app` (the `morph` binary). `anyhow` is permitted only
here (Requirement 27.4); typed engine and runtime errors cross every boundary below it.
The modules:

```text
crates/app/
  Cargo.toml                 adds: iced, async-trait, opener, dirs, anyhow, toml,
                             serde (derive; new to the workspace), view-model, and
                             tokio with the features the shell's runtime::Builder/Handle
                             need: rt-multi-thread, sync, time, macros (the workspace pins
                             tokio 1.54 with default-features = false, so the shell names
                             its own features)
  src/
    lib.rs                   the library crate: App_State, Update_Function, Command,
                             the engine/opener/config/settings modules the binary and the
                             e2e target both import
    main.rs                  a thin binary: calls into the library and runs the Iced app
    app.rs                   the Iced application wiring, subscriptions
    message.rs               Msg: Frame(FrameMessage) | Host-reply variants | lifecycle
    update/                  the pure Update_Function, one submodule per concern
      mod.rs                 dispatch: (App_State, Msg) -> Vec<Command>
      navigation.rs          history, breadcrumbs, typed paths, places
      folder.rs              open_location, watch-first listing, events, recovery
      views.rs               plugin loading, view choice, render, diagnostics, expansion
      selection.rs           host-owned selection
      clipboard.rs           Morph clipboard
      operations.rs          operation queue, new folder, rename, delete, paste
      settings.rs            settings load/store, defaults, .bad recovery
      opener.rs              host.open routing
      teardown.rs            bounded shutdown
    command.rs               Command enum + its runner (the only I/O site)
    engine.rs                building LocalFs over the compile-time platform crate
    config.rs                Config_Directory + Plugin_Directories discovery (OD2, OD3)
    opener_impl.rs           the Opener trait + opener-crate implementation (OD1)
  tests/
    e2e/                     the E2E_Suite (a test target of crates/app; see below)
```

`crates/app/tests/e2e/` is wired as a **test target of `crates/app`**, not a new crate, so
`structure.md`'s "do not add a crate without a spec that names it" holds. The suite lives
inside the package so `cargo package`, `cargo nextest` and editor tooling all see it, and
its `[[test]]` entry names `tests/e2e/main.rs` relative to the package root. To make that
work, `crates/app` becomes a library **and** a binary: `src/lib.rs` exposes `App_State`, the
`Update_Function` and `Command`; `src/main.rs` is a thin binary that calls into the library
and runs Iced. The `Headless_Driver` and the recording `Vfs` wrapper do **not** live in the
library: they are support modules of the e2e test target under `crates/app/tests/e2e/`
(Requirement 26.17), so the `morph` binary and library contain no test-only code. The
library target carries no Iced-free constraint — `view-host` already depends on Iced — but
the `Update_Function` itself references no Iced type, which is what the recording test
(Requirement 25) relies on. The recording wrapper wraps a `Vfs`, whose trait is
`#[async_trait]` and whose macro `engine-core` does not re-export, so the e2e target depends
on `async-trait` directly.

### Dependency direction

```mermaid
flowchart TD
    app["crates/app (morph)"]
    vh["view-host"]
    ph["plugin-host"]
    efl["engine-fs-local"]
    epl["engine-platform-linux"]
    epw["engine-platform-windows"]
    ec["engine-core"]
    vm["view-model"]
    app --> vh
    app --> ph
    app --> efl
    app --> epl
    app --> epw
    app --> vm
    vh --> vm
    vh --> ec
    ph --> ec
    ph --> vm
    efl --> ec
    epl --> efl
    epw --> efl
```

Dependencies point inward, matching `tech.md`. The shell adds `view-model` to its existing
`crates/app/Cargo.toml` dependencies (today it lists only `engine-core`, `engine-fs-local`,
`engine-platform-linux`, `engine-platform-windows`, `plugin-host` and `view-host`), because
the shell names `view-model` types directly: the two `SessionId` types it converts between,
`view_model::selection::select_all` and `view_model::filter::name_matches` (see Selection),
and the settings mirror enums (see Settings). `view-host` and `plugin-host` never depend on
each other; the shell is the only place they meet. `engine-core` gains no dependency on the
shell, the frame, the plugin host or the Opener (Requirement 2.8). No raw platform handle,
file descriptor or `mlua::Lua` value crosses a crate boundary (Requirement 2.9): the shell
holds `Arc<dyn Vfs>`, a `plugin_host::Runtime`, and `VfsPath`/engine DTOs only.
`crates/view-model/tests/dependency_direction.rs` already allows `app` to depend on the UI,
engine and `view-model` crates and keeps `plugin-host` free of `view-host`; this design adds
nothing that test forbids (Requirement 27.5).

### The three layers

```mermaid
flowchart LR
    subgraph UI["UI thread"]
        FS["FrameState + ViewArea<br/>+ Option&lt;TemplateState&gt;"]
        RED["view_host::reduce<br/>(pure)"]
        UPD["Update_Function<br/>(pure, no I/O)"]
        AS["App_State"]
    end
    subgraph RT["tokio Runtime (worker threads)"]
        CMD["Command runner"]
        VFS["Arc&lt;dyn Vfs&gt;<br/>(LocalFs)"]
        OPN["Opener"]
    end
    PHW["plugin workers<br/>(one OS thread each)"]
    FS -->|FrameMessage| RED --> |Effect| UPD
    UPD -->|mutates| AS
    UPD -->|Command| CMD
    CMD -->|async| VFS
    CMD --> OPN
    CMD -->|Msg| UPD
    AS -->|HostUpdate| RED
    UPD <-->|Request/Response| PHW
```

The plugin `Runtime` is **not** `Send`-shared across threads: it is held in `App_State` on
the UI thread and driven synchronously (its Location_API calls are cheap, in-memory map
updates), while the plugin **workers** each own their Lua on their own OS thread and
communicate with the Runtime by channel. The only blocking Runtime calls — `start`,
`shutdown` and `shutdown_with_deadline` — run as Commands on the tokio Runtime or a
dedicated thread, never on the UI thread (Requirements 3, 10.2). `reload` is not among
them: it is a Location_API call made from the `Update_Function` (Requirement 2.6).

## Message flow

### Iced application

`App_State` implements the Iced 0.14 application via the functional
`iced::application(boot, update, view)` builder with `.subscription(..)` and
`.exit_on_close_request(false)` so the shell controls teardown. `update` returns
`Task<Msg>`; the shell converts each `Command` the `Update_Function` produced into a
`Task` that runs on the Runtime and maps its result to a `Msg`.

`Msg` has three families:

```rust
enum Msg {
    /// A message from the frame, already produced by the UI layer
    /// (`view_host::FrameMessage`, re-exported at the crate root).
    Frame(view_host::FrameMessage),
    /// A message from a template widget (`view_host::template::TemplateMessage`).
    Template(view_host::template::TemplateMessage),
    /// A message from the view area (`view_host::view_area::ViewAreaMessage`).
    ViewArea(view_host::view_area::ViewAreaMessage),
    /// One `plugin_host::Response` the Response_Pump read off the Responses channel.
    Response(plugin_host::Response),
    /// A reply from a Command that ran on the Runtime.
    Reply(Reply),
    /// Iced lifecycle: focus gained, window close requested, teardown tick.
    Lifecycle(Lifecycle),
}
```

`Reply` carries the outcome of each asynchronous Command: `Roots`, `Listed { page }`,
`Stat`, `WatchOpened`, `WatchEvent`, `Created`, `Renamed`, `OperationStarted`,
`OperationEvent`, `SettingsLoaded`, `PluginsStarted { runtime }`, `Opened`, and so on.
Every `Reply` is a plain data value with one exception: `PluginsStarted` carries the
`plugin_host::Runtime` itself (moved from the dedicated start thread into `App_State`, which
is why `Runtime` must be `Send`; `crates/plugin-host/tests/panic.rs` already moves a
`Runtime` across a thread boundary over a channel). The open `WatchHandle` and the running
`OperationHandle` never travel in a `Reply`: each stays owned by the Command task that
produced it (see `command.rs`). `Msg::Response` is produced by the Response_Pump, a task
that reads the `plugin_host::Responses` receiver off the UI thread and emits one
`Msg::Response` per `Response` in receive order (Requirement 10.8); the `Update_Function`
passes each to `Runtime::observe` (Requirement 10.9).

### One update tick

```mermaid
sequenceDiagram
    participant W as Widgets
    participant R as view_host::reduce
    participant U as Update_Function
    participant C as Command runner (Runtime)
    W->>R: FrameMessage
    R-->>U: Vec<Effect> (+ mutated FrameState)
    U->>U: mutate App_State (pure)
    U-->>C: Vec<Command>
    C->>C: run on Runtime (fs / plugin / opener)
    C-->>U: Msg::Reply(..)
    U->>U: mutate App_State, emit HostUpdate to FrameState
```

The shell drives the frame exactly as `examples/frame.rs` does: a `FrameMessage` goes to
`view_host::reduce`, which mutates the `FrameState` and returns `Vec<Effect>`. The shell
maps each `Effect::Request(HostRequest)` into the `Update_Function`, which mutates
`App_State` and returns `Vec<Command>`. `Effect::FocusField`, `BlurFields`,
`QueryTextFocus` and the field-selection effects are applied to Iced widgets directly as
`Task`s (and `view_area.blurred()` on `BlurFields`, per the example). `HostUpdate`s the
shell produces are fed back through `reduce` (wrapped as `FrameMessage::Host`) so the
frame and `App_State` never diverge.

### Keeping the UI thread I/O-free (Requirement 25)

Every filesystem touch — `roots`, `list`, `stat`, `read`, `watch` and its `next`,
`create_dir`, `rename`, `start` and its `next`, settings reads/writes, Config_Directory
discovery, plugin discovery — happens inside a `Command` run on the Runtime, or on a
dedicated blocking thread for `Runtime::start`/`shutdown`. The `Update_Function` only
constructs `Command` descriptions. This is enforced two ways:

- The `Update_Function` signature takes `&mut App_State` and `Msg` and returns
  `Vec<Command>`; it has no `Arc<dyn Vfs>` in scope, so it *cannot* call the engine. It
  *does* call the plugin host's Location_API directly (the one exception of
  Requirement 2.6), because those methods only update in-memory state, take short internal
  locks and queue messages to Plugin_Workers — they perform no filesystem call and no
  blocking wait (Requirement 28.6).
- A **Recording_Vfs** wrapper, a support module of the e2e test target under `crates/app/tests/e2e/`
  (not in the `morph` library — Requirement 26.17), wraps any `Vfs` and records
  `std::thread::current().id()` on every trait method; its trait is `#[async_trait]`, so
  the e2e target depends on `async-trait`. The e2e harness builds the shell with a
  recording wrapper around the Fake_Provider and fails if any method ran on the thread that
  drives the `Update_Function` (Requirement 25.2, 25.3). `engine-fs-local`'s
  `CountingPlatform` and `GatedPlatform`/`Gate` decorators
  (`engine-fs-local/src/testing/decorators.rs`, behind the `testing` feature) are reused
  beneath it for call counts and for injecting a hung read.
- This test covers only calls that pass through `Vfs`. The Location_API calls do **not**
  pass through `Vfs`, so the recording test cannot see them (Requirement 2.11); their
  no-filesystem, no-blocking contract is covered instead by the plugin-host tests of
  Requirement 28.7.

## Application state

`App_State` is one owned struct with no OS handles - the Plugin_Runtime in its `Option` is the
only exception, and it is dropped by teardown rather than used by the reducer - so the
`Update_Function` stays pure and the whole of it is inspectable from a test:

```rust
pub struct AppState {
    // --- UI layer the frame draws (owned here, mutated via reduce) ---
    frame: view_host::FrameState,                       // re-exported at the crate root
    view_area: view_host::view_area::ViewArea,          // not re-exported at the root
    template: Option<view_host::template::TemplateState>, // not re-exported at the root

    // --- navigation ---
    location: Option<VfsPath>,          // the open folder
    // The shell's History is authoritative (Requirement 4.10): it holds the engine
    // VfsPath of each entry so it can re-list on Back/Forward. frame.pane.history
    // (view_host::History) stores only display LocationPaths and drives the Back/Forward
    // controls. Both use the same 256-entry cap and oldest-first eviction, so they stay
    // in step, but they are not the same type and neither mirrors the other's contents.
    history: PathHistory,               // back + forward stacks of VfsPath, 256 each

    // --- folder data ---
    entries: ph::LocationEntries,       // Shell_Entry_List: the last Runtime::entries()
                                        // (location + children by folder), hidden entries
                                        // and paths included (authoritative)
    store: view_host::template::EntryStore, // only the Visible StoreEntry values (view_model ids)
    listing: ListingProgress,           // cursor + which generation is live
    watch: WatchLife,                   // Inactive | Live | NotLive { reason }, per Location
    load_generation: u64,               // bumps on every open_location, to drop stale replies

    // --- plugins / views ---
    // Held as Option so shutdown_with_deadline can consume it and Drop can block if it is
    // still present (Requirement 2.10). The phase (starting / ready) lives beside it.
    plugin: Option<plugin_host::Runtime>,
    plugin_phase: PluginPhase,          // NotStarted | Starting | Ready
    plugin_dirs: Vec<PathBuf>,          // the ordered Plugin_Directories (resolved once)
    active_view: Option<ph::ViewAddress>,   // mirror of the host's ViewChosen
    active_instance: Option<(ph::ViewInstanceId, ph::Seq)>, // the instance + render on screen
    expanded: BTreeSet<ph::SessionId>,  // folders listed on demand (mirrors template)

    // --- selection, clipboard ---
    selection: Selection,               // the authoritative host-owned selection (host ids)
    clipboard: Clipboard,               // mode + Vec<VfsPath>

    // --- operations ---
    op_queue: VecDeque<OperationRequest>,
    running: Option<RunningOp>,         // kind, totals, report rows, a cancel token
    dialog: Option<PendingDialog>,      // NewFolder | Rename | DeletePermanently | NoTrash

    // --- settings ---
    settings: Settings,                 // display settings + show_hidden
    config_dir: ConfigDir,              // resolved from the startup parameter (Req 23.11)

    // --- platform / lifecycle ---
    platform: PathStyle,
    phase: Phase,                       // Running | TearingDown { .. }
}
```

`ph::` abbreviates `plugin_host` and `vm::` abbreviates `view_model` throughout this
section. The two `SessionId` types are distinct and the shell converts at the boundary:
the Location_API, the Shell_Entry_List, the Selection and `expanded` use
`ph::SessionId` (`plugin-host/src/session.rs`), while the `EntryStore`, `StoreEntry` and
the template `Selection` use `vm::SessionId` (`view-model/src/action.rs`). `plugin-host`
provides `From` conversions in both directions (`session.rs`), so the shell converts each
id once, where a `ph::SessionId` from the host becomes a `vm::SessionId` on its way into
the store, and a template-proposed `vm::SessionId` becomes a `ph::SessionId` on its way to
`set_selection`.

Key invariants, each later a correctness property:

- `history.back` and `history.forward` each hold at most 256 entries, and the frame's
  `can_go_back`/`can_go_forward` equal whether they are non-empty (Requirement 4.9).
- `selection` ⊆ the `ph::SessionId`s in the Shell_Entry_List (`Runtime::entries()`), which
  covers the Location and its expanded folders (Requirement 15.12).
- `running.is_some()` implies exactly one operation is live; the queue holds the rest
  (Requirement 17.1).
- the Shell_Entry_List's location entries (`entries.location`) after any interleaving of
  watch events and pages equal, by `EntryId`, a fresh listing of the Location taken after the
  events settle (Requirement 8.14); expanded children are not watched (Requirement 13.8) and
  are excluded. The `store` holds exactly the Visible subset of `entries` under the current
  Filters.

`App_State` keeps its own `history`, a back stack and a forward stack of `VfsPath`, as the
authoritative source of Back and Forward targets (Requirement 4.10), because
`view_host::History` (`frame/state.rs:310-354`) stores only display `LocationPath`s and no
`VfsPath`; the frame's copy exists only to enable the Back and Forward controls.
`PathHistory` has the same shape and rules as `view_host::History`: separate `back` and
`forward` stacks, each capped at 256 (`HISTORY_LIMIT`), where pushing onto a full stack
removes its oldest entry first (`push_capped`); `visit(from)` pushes onto back and clears
forward, `back(current)` pops back and pushes `current` onto forward, and
`forward(current)` pops forward and pushes `current` onto back. The frame's copy is kept
consistent through the `Navigated` Host_Update: the frame's reducer (`frame/reduce.rs:465`)
applies `visit`, `back` or `forward` from the `NavKind` with the previous location, exactly
when the shell applies the same operation to `PathHistory`, and both skip the push when no
Location was open. Because both stacks see the same operation sequence under the same cap
and eviction rule, `can_go_back`/`can_go_forward` on the frame's history always equal
whether the shell's back/forward stacks are non-empty (Requirement 4.9). Property 1 checks
this on the shell's copy.

### Command and its runner

```rust
enum Command {
    Roots,
    ListPage { gen: u64, path: VfsPath, cursor: Option<String> },
    OpenWatch { gen: u64, path: VfsPath },
    PollWatch { gen: u64 },                 // await handle.next() once, re-queue
    Stat { path: VfsPath, intent: StatIntent },
    ListChild { gen: u64, dir: SessionId, path: VfsPath, cursor: Option<String> },
    CreateDir { parent: VfsPath, name: String, prefilled: Option<Vec<String>> },
    Rename { path: VfsPath, name: String },
    StartOperation { request: OperationRequest },
    PollOperation,                          // await handle.next() once, re-queue
    CancelOperation,
    OpenInDefaultApp { path: VfsPath },
    LoadSettings,
    StoreSettings { settings: Settings },
    StartPlugins { roots: Vec<PathBuf> },
    OpenPluginDirectory,
}
```

The runner holds the long-lived handles the `Update_Function` must not touch: the open
`WatchHandle` and the running `OperationHandle` live in the runner's own tasks (a
`WatchHandle`/`OperationHandle` is `!Sync`, `next` needs `&mut self`, and dropping the
handle cancels — engine.md §5.4, §5.6). `PollWatch`/`PollOperation` await one `next()` and
send a `Reply`, then the `Update_Function` decides whether to re-queue the poll. A
`CancelOperation` sets a cancellation token the operation task selects on with
`tokio::select!` between `handle.next()` and the token, exactly the pattern engine.md §5.6
prescribes; `cancel()` then runs and the task waits for the `Finished` event.

## Navigation and history

The shell owns the navigable history as `PathHistory` (back and forward stacks of
`VfsPath`) and keeps `frame.pane.history` consistent through `Navigated` (see Application
state). On every navigation it:

1. Resolves the target `VfsPath` (from a Place, a breadcrumb depth, Up via
   `VfsPath::parent`, a typed path, or Back/Forward).
2. If the target equals the current Location, leaves history unchanged (Requirement 4.6).
3. Otherwise opens the Location (see Folder data) and records the move: a **new**
   navigation pushes the previous Location onto the back stack and clears the forward
   stack; Back pops the back stack and pushes the current Location onto forward; Forward
   pops the forward stack and pushes the current Location onto back; every push onto a
   full stack evicts its oldest entry (Requirements 4.1–4.3). The matching `NavKind` is sent to the frame through a
   `Navigated` `HostUpdate` (Requirement 4.7), which drives `view_host::History` the same
   way.
4. **Up** uses `VfsPath::parent`; at a root (no parent) it is a no-op (frame disables it).
5. **Refresh** re-lists the Location without changing history (Requirement 4.5).

Breadcrumbs: a press at depth `d` navigates to the ancestor at that depth, computed from
the frame's `Crumb::depth` (Requirement 5.1). Typed paths: on submit the shell trims the
text; empty → `PathRejected("Enter a path")` (Requirement 5.5); otherwise it builds a
`VfsPath` for the Engine's provider and `stat`s it on the Runtime, navigating only when
`stat` returns an `Entry` of kind `Directory`; any `InvalidPath`, `stat` error, or
non-directory becomes a `PathRejected` carrying a short reason from the `EngineError` code
(Requirements 5.3, 5.4).

If a navigation target cannot be listed, the shell shows the cannot-open state for it
(the frame's `ListingPhase::Failed`) and keeps Back enabled (Requirement 4.8).

**Places** are built from `roots()` at startup and sent as a `Places` `HostUpdate` whose
`home` is the path of the first `RootKind::Home` root (Requirements 2.2, 6.1). When the
window regains focus the shell calls `roots()` again on the Runtime and re-sends `Places`
only when the result differs (Requirement 6.2); a `roots()` failure keeps the previous
Places and raises a notification (Requirement 6.4). Startup navigates to the first
`RootKind::Home` root, falling back to the first other root when there is no Home root or
listing Home fails (Requirements 2.2, 2.3).

## Folder data (watch first)

Opening a Location is a fixed sequence, bumping `load_generation` so replies for an
abandoned Location are dropped (the plugin host already discards replies of ended sessions;
the shell drops stale Commands by generation):

```mermaid
sequenceDiagram
    participant U as Update_Function
    participant C as Command runner
    participant R as plugin Runtime
    U->>R: open_location(path)   (in-memory, UI thread)
    U->>C: OpenWatch{gen,path}
    C->>C: vfs.watch(path, {recursive:false, debounce_ms:None})
    C-->>U: WatchOpened(result)
    U->>C: ListPage{gen,path,cursor:None}   (only after watch returned)
    C-->>U: Listed{page}
    U->>R: add_page(page)
    R-->>U: events
    U->>R: entries()  (replace Shell_Entry_List; rebuild store with Visible subset)
    U->>C: ListPage{..,cursor:next}  (until next_cursor is None)
    U->>C: PollWatch{gen}
    C-->>U: WatchEvent(event)
    U->>R: apply_event(event)
    U->>R: entries()  (replace Shell_Entry_List; rebuild store with Visible subset)
```

- `open_location` is called first (Requirement 8.1); the watch is opened with
  `WatchOptions { recursive: false, debounce_ms: None }`; the first page is requested
  **only after** `watch` returns (engine.md §4.6: open the watch before listing). Listing
  uses `ListOptions { include_hidden: true, .. }` and pages by `next_cursor` until a page
  has none, passing each page to `Runtime::add_page` (Requirements 8.1, 8.2).
- The plugin host is the single owner of the entry model; the shell keeps no second apply
  rule. After every `Runtime::add_page`, `apply_event`, `add_child_page` or `collapse`
  returns, the shell calls `Runtime::entries()`, replaces the Shell_Entry_List (`entries`,
  which keeps hidden entries and each `Entry`'s `VfsPath`) with its result, and rebuilds the
  `EntryStore` from the **Visible** subset: `set_entries` with the location entries that
  pass the Filters and `set_children` for each expanded folder's visible children
  (Requirement 8.5). The hidden rule and the name filter are applied by the shell **before**
  the store, exactly as the host applies them to `data.entries` (view.md §6.1, decision R1),
  so an entry delivered by both a page and a watch event is held once — keyed by its
  `EntryId` inside the host model — and the store's ids equal the plugin's `data.entries`
  ids under the same Filters (Requirements 8.5, 9.8).
- While listing, the view shows "loading" (`ListingPhase::Pending`/`Partial`,
  Requirement 8.3). Each `StoreEntry` the shell builds from an engine `Entry` carries the
  display name, kind, size, modified/created times and the lowercased last extension; it
  carries no path or hidden flag, which the Shell_Entry_List holds instead.
- Watch events are forwarded to `Runtime::apply_event` (Requirement 8.4); the shell does not
  interpret the event itself — it re-reads `Runtime::entries()` afterwards and rebuilds the
  store (above), then calls `TemplateState::refresh` with the Selection. This is the single
  path by which the §4.6 apply rule reaches the store.
- Leaving a Location closes the watch, discards pending pages (of the Location and of every
  child listing, keyed by the superseded generation), and calls `TemplateState::discard`
  (Requirements 8.6, 11.9).
- `watch` returning `Unsupported` → list without a watch, Live_State `Inactive`
  (Requirement 8.7). Any other `watch` error → list without a watch, Live_State `NotLive`
  with a short reason (Requirement 8.8). While the watch is open and not ended →
  Live_State `Live` (Requirement 8.9). Each of those three states is published to the frame as
  a `Watch` `Host_Update` carrying the matching `view_host::WatchState` (Requirement 8.15),
  because `FrameState` learns the Live_State only from that update.
- `RescanRequired { path }` for the Location → forward it to `Runtime::apply_event`, then
  re-list the Location and, once that listing completes, rebuild the Shell_Entry_List and
  store from `Runtime::entries()` (Requirement 8.10). Inside `apply_event` the host's
  `EntryModel::apply` clears the **location** entries but **keeps** the expanded folders'
  children (`plugin-host/src/model.rs`, test `a_rescan_clears_the_model_but_keeps_children`),
  and `location.rs` clears the Selection and marks the session loading. So after the re-list
  `Runtime::entries()` reports the fresh location entries plus the surviving children, which
  is exactly "only entries of that listing and of the expanded folders" — the shell adds no
  separate child-clearing step, and a child folder whose id disappeared is pruned by the
  tree-expansion rules below.
- The watch stream returning `None` without the shell closing it → Live_State `NotLive`,
  re-list, and apply deleted-location recovery when that listing fails with `NotFound`
  (Requirement 8.11, Requirement 7.1). `Some(Err(_))` → log and keep polling
  (Requirement 8.12), since the stream may still produce events.

**Deleted-location recovery (Requirement 7).** When a listing of the Location fails with
`NotFound`, the shell walks up with `stat` on the Runtime to the nearest ancestor that is a
directory, navigates there as a *new* history entry, and raises a notification naming the
folder that disappeared (Requirements 7.2–7.4). The engine ends the watch stream for a
deleted/moved/unmounted folder after `RescanRequired` (engine.md §4.6 cause 5), and on
Linux detects an ancestor rename via its liveness probe within `watch_liveness_interval`
(engine.md §7.1); the shell adds no polling of its own (Requirement 7.5).

## Hidden entries and the name filter

The Shell_Entry_List (`entries`) is the authoritative copy and holds every entry including
hidden ones, with each `Entry`'s `VfsPath`; the `EntryStore` receives only the Visible
subset (Requirement 9.6, view.md §6.1 decision R1). An entry is visible when it is not
hidden or show-hidden is on, and `view_model::filter::name_matches(display_name, query)`
returns true — the same rule `plugin-host/src/model.rs` `FilterMatcher` applies, which is
itself `view_model::filter::name_matches`. On `ShowHiddenChanged` the shell passes the new
`plugin_host::Filters` to `Runtime::set_filters`, recomputes the Visible subset from the
Shell_Entry_List with no new filesystem call, rebuilds the store, and stores the flag in the
Settings_File (Requirements 9.1, 9.7). On `FilterChanged` it passes the new `Filters` to
`Runtime::set_filters` and keeps in the store only the entries whose display name matches
(Requirement 9.3); the two rules combine (Requirement 9.4). When the Visible subset changes
it sends `HostUpdate::Listing(ListingSummary { item_count })` whose `item_count` is the
number of Visible location entries (Requirement 9.5); the status bar shows it.

The shell forwards the same `Filters` to the plugin host so the plugin's `data.entries` and
the store stay in step, rather than keeping a second filter of its own; because both apply
`view_model::filter::name_matches` to the same ids, the store ids equal the plugin's
`data.entries` ids under the same Filters (Requirement 9.8).

## Plugin loading and view choice

**Loading.** The Plugin_Directories are built in `config.rs` in this order
(Requirement 10.1, plugin.md §5.3):

1. the directory next to the executable (`current_exe()`'s parent, then `plugins/` beside
   it — OD3);
2. in a development build only, the repository `plugins/` directory;
3. the user plugin directory under the Config_Directory (`~/.config/morph/plugins`,
   `%APPDATA%\Morph\plugins` — OD2).

The shell calls `plugin_host::Runtime::start(config)` with these as
`RuntimeConfig::plugin_roots` on a **dedicated thread** (not the UI thread, not a Runtime
worker that must stay free), because `start` blocks until every plugin has loaded or failed
and performs blocking reads (Requirement 10.2). `RuntimeConfig` also carries the
`FsAccess { vfs, handle }` the plugin `fs.*` API needs, built from the same `Arc<dyn Vfs>`
and a `tokio::runtime::Handle`. `start` returns `(Runtime, Responses)` where
`Responses = tokio::sync::mpsc::UnboundedReceiver<Response>`; the shell delivers the
`Runtime` into `App_State` as one `Msg::Reply(PluginsStarted { runtime })` and starts the
Response_Pump over the `Responses` receiver (Requirement 10.8). While `start` has not
returned the frame shows the loading state, and the first Location_Session is opened only
once the `Runtime` has reached `App_State` (Requirement 10.10). A missing Plugin_Directory
is skipped with an `Info` runtime diagnostic (`discovery.rs:98`) that adds nothing to the
Issue_Count (Requirement 10.3, PD-10). A duplicate id keeps the first and files a diagnostic
(`discovery.rs` `plan` — Requirement 10.4). Tests pass a Fixture_Plugin directory purely
through configuration, with no compile-time switch (Requirement 10.6): `config.rs` accepts
an override list.

When a `LocationEvent::ViewChosen` arrives, the shell sends `HostUpdate::Views(Vec<ViewChoice>)`
with one `view_host::ViewChoice` per entry of the event's `ViewChoice.offered`, in that
order (Requirement 10.5). Because `OfferedView` carries only `{ address, score }`, the shell
takes each `title` and `icon` from the `ViewInfo` of `Runtime::views()` whose `address`
equals the offered one, sets `active` from the event's `active`, and builds the
`ViewChoiceId` from `ViewAddress::as_str()`. When no view is offered the frame shows the
"No views available" state (Requirement 10.7).

**View choice.** The shell is a thin driver over the plugin host's existing choice logic
(verified in `location.rs`/`choice.rs`):

- On a Location opening, the host emits `LocationEvent::ViewChosen`; the shell records the
  event's `active` as the Active_View, relying on the host to apply plugin.md §8
  (remembered-if-offered, else highest score, ties by `<plugin-id>.<view-id>`) —
  Requirement 11.1.
- The shell never constructs a `ViewAddress` (`ViewAddress::new` and `ViewId::parse` are
  `pub(crate)` — `view.rs:56`). It holds the `ViewAddress` values the host hands it, in the
  `ViewChosen` event's `offered` list and in `Runtime::offered_views()`. On a
  `HostRequest::SwitchView(ViewChoiceId)` it finds the offered `ViewAddress` whose
  `as_str()` equals the `ViewChoiceId` text and calls `Runtime::choose_view(&address)`,
  which activates it and records the Session_View_Choice (Requirement 11.2).
- The host keeps that memory keyed by `VfsPath` for the Runtime's lifetime and does **not**
  clear it on `open_location` (`location.rs` `open_location` leaves `memory` untouched), so
  returning to a folder re-activates the remembered view (Requirements 11.3, 11.4, 11.5) —
  confirmed by `tests/view_choice.rs::a_remembered_view_beats_a_higher_score` and
  `a_failed_remembered_plugin_reports_the_lost_view`. The shell holds no view-choice map of
  its own (Requirement 11.5).

**Template lifecycle.** The shell owns the single `Option<TemplateState>` per View_Instance
(view-templates Q14, Task 22):

The exact signatures (`view-host/src/template/state.rs`) are:

```rust
pub fn create(node: &TemplateConfig<'_>, store: &EntryStore, metrics: TemplateMetrics)
    -> (TemplateState, Vec<RenderNote>);
pub fn keep(&mut self, node: &TemplateConfig<'_>, store: &EntryStore,
    selection: &vm::selection::Selection, metrics: TemplateMetrics) -> Vec<TemplateOutput>;
pub fn refresh(&mut self, store: &EntryStore, selection: &vm::selection::Selection)
    -> Vec<TemplateOutput>;
pub fn discard(self);
```

The `node` is the `TemplateConfig<'_>` the shell borrows from the active Definition with
`view_host::template::first_template(definition)`; `metrics` is `TemplateMetrics::new(density,
tile_size)` from the current display settings; `selection` is the host-owned Selection
projected to a `vm::selection::Selection`.

- A Definition containing a Template_Node with no state yet → `TemplateState::create`; the
  returned `Vec<RenderNote>` is filed through `Runtime::record_runtime_diagnostic`, the only
  public path the shell has for a diagnostic, the same place `TemplateOutput::Note` goes
  (Requirement 11.6).
- A later Definition of the same instance → `keep`, preserving sort, scroll and expanded
  folders, applying each returned `TemplateOutput` (Requirement 11.7).
- After every `EntryStore` change → `refresh(store, &selection)`, applying each returned
  `TemplateOutput` (Requirement 11.8).
- Location or active view changes → `discard(self)`, which consumes the state
  (Requirement 11.9).

**Render and diagnostics.** Every `Msg::Response` is passed through `Runtime::observe`,
which returns `Vec<LocationEvent>`; the shell displays only the `Rendered` events it
returns, relying on the host to discard replies of ended sessions/instances and superseded
renders (Requirement 12.3). `Rendered` is a tuple variant carrying `RenderedView`
(`location.rs:47,110`), so on a `LocationEvent::Rendered(view)` the shell records
`(view.instance, view.render_id)` as the Active_Instance and passes `view.node` to
`ViewArea::set_definition(node, source)`, whose signature is
`set_definition(&mut self, definition: ViewNode, source: ViewSource) -> Applied`
(`view_area/mod.rs:187`); `source` is the `ViewSource { plugin, plugin_name, view_title }`
the shell builds from the active view, and the returned `Applied { notes, restore }` has its
`notes` filed via `record_runtime_diagnostic` and its `restore` ops run as `Task`s
(Requirement 12.1). A `LocationEvent::ViewFailed`, or a too-large Definition the view area
rejects (`Applied`/`ActiveView::Failed`), shows the failure card for that view while the
rest of the frame keeps responding (Requirement 12.4).

After the shell has handled a `Response` or a Location_API call, or the `Runtime` has
reached `App_State`, it recomputes the **Issue_Count** — the number of diagnostics in the
Diagnostic_Set (`Runtime::runtime_diagnostics()` plus `Runtime::diagnostics(id)` for every
plugin of `Runtime::plugins()`) whose `Severity` is `Warning` or `Error`; `Info` is excluded
(PD-10) — and sends `HostUpdate::Issues(count)` only when it differs from the count last sent
(Requirement 12.5). While the diagnostics drawer is open and the Diagnostic_Set changed, it
also sends `HostUpdate::Diagnostics(Vec<DiagnosticRow>)` (Requirement 12.13). On
`HostRequest::OpenDiagnostics` it sends `HostUpdate::Diagnostics` with one `DiagnosticRow`
per diagnostic of the Diagnostic_Set to populate the drawer the frame opened
(Requirement 12.12).

`RetryPlugin(PluginRef)` finds the `PluginId` in `Runtime::plugins()` whose `as_str()`
equals the `PluginRef` text and calls `Runtime::reload(&id)` directly from the
`Update_Function` (a Location_API call, Requirement 2.6), relying on the host to re-run
`matches` and re-send data (Requirement 12.6). `UseDefaultExplorer` calls
`Runtime::choose_view` for the highest-scoring offered view of the plugin with id
`default-explorer`, if one is offered (Requirement 12.7). `OpenPluginDirectory` opens the
user plugin directory through the Opener (Requirement 12.8).

**Actions.** The frame and templates emit actions; the shell delivers each with
`Runtime::deliver_action(instance, render_id, action) -> Result<Delivery, RuntimeError>`,
passing the Active_Instance's `(ViewInstanceId, Seq)` (`delivery.rs:127`). The host — not
the shell — routes the action with `Action::route`, sends plugin actions to the owning
plugin's `update`, and returns a `Delivery { outcome, events }`. The shell handles every
`LocationEvent` in `events`: `OpenRequested` by Requirement 22 and `SelectionChanged` by
Requirement 15 (Requirement 12.2). If `outcome` is
`ActionOutcome::Dropped(DropReason::Rejected { .. })` — an unknown or malformed `host.*`
action — the shell sends nothing further, relying on the host having dropped it without
calling `update` and filed the plugin.md §10.2 diagnostic (Requirement 12.10). If
`deliver_action` returns `Err(..)`, the shell files a `Warning` via
`record_runtime_diagnostic` and leaves `App_State` otherwise unchanged (Requirement 12.11).
For an `OpenRequested`, the shell resolves the Session_Id with `Runtime::resolve`; a `None`
or a `Some((path, None))` stale id is dropped with a `Warning` filed through
`record_runtime_diagnostic` (Requirement 12.9).

## Tree expansion

Expansion is driven by `TemplateOutput`s and answered with child listings (view-templates
left listing to MOR-25):

- `Expand(id)` → resolve `id` with `Runtime::resolve` to its `VfsPath`, list that folder on
  the Runtime with `include_hidden: true` page by page, passing each page to
  `Runtime::add_child_page(&dir, page)` (`add_child_page(&mut self, dir: &SessionId, page:
  DirectoryPage)` — `location.rs:510`); after the pages are in, the shell re-reads
  `Runtime::entries()` and stores that folder's Visible children with
  `EntryStore::set_children(folder, children)` by the D2 rebuild (Requirement 13.1). A
  listing error for an expanded folder, and an `add_child_page` refusal (a folder deeper
  than 16 levels returns `RuntimeError`/`location_error` at `location.rs:526`), are recorded
  as `Warning` diagnostics naming that folder (Requirements 13.2, 13.3), because neither the
  `EntryStore` nor a `TemplateOutput` carries a per-folder error.
- `Collapse(id)` → call `Runtime::collapse(&id)` **and** `EntryStore::drop_children(&id)`,
  and drop the children of every folder expanded under it (Requirement 13.4). This is the
  item verified by reading `state.rs`: `TemplateState::update` on a collapse removes the
  folder from its own `expanded` set and emits `TemplateOutput::Collapse(id)` but never
  touches the `EntryStore`, so the shell must call both `Runtime::collapse` and
  `drop_children`.
- After `Runtime::apply_event` returns for a watch event that removes an expanded folder's
  id (a `Removed` id or a `Renamed.old_id`), the shell calls `drop_children` for every
  expanded folder whose `ph::SessionId` no longer appears in `Runtime::entries()`
  (Requirement 13.5), matching the plugin host's own pruning of its model.
- A `Renamed` naming a folder expanded under `old_id` → find the new `ph::SessionId` as the
  `Runtime::entries()` entry whose `Entry.id` equals `new_entry.id`, list the folder again at
  `new_entry.path`, and pass its pages to `Runtime::add_child_page` under the new id, so it
  stays expanded (Requirements 13.6, 26.16); the plugin host's `model.rs` `add_children` is
  built for exactly this.
- Leaving the Location discards every expanded folder's children (Requirement 13.7). No
  watch is opened on an expanded folder (Requirement 13.8).

## Selection

The shell is the sole owner of the Selection and treats every `host.select` action and
every `TemplateOutput::Selection` as a **proposal** (Requirement 15.1). The flow:

- A proposal (a `host.select` action, or a `TemplateOutput::Selection` carrying a
  `vm::selection::Selection`) → `Runtime::set_selection(&ids)` with the proposed ids as
  `ph::SessionId`s (`host.select` goes through `deliver_action`, a Template_Output through
  `set_selection` directly); the shell adopts the `ph::SessionId`s of the `SelectionChanged`
  event it returns, which keeps only ids naming a live entry of the Location or an expanded
  folder (`location.rs` `set_selection` filters through `model.contains_session`) —
  Requirement 15.2. The adopted selection is applied to the template via `refresh` (its ids
  converted to `vm::SessionId`) and to the plugin through the same `set_selection`, so
  `data.selection` and the template draw the same set (Requirement 15.3).
- After `Runtime::apply_event` returns, the shell drops from the Selection every
  `ph::SessionId` that no longer appears in `Runtime::entries()` (Requirement 15.4); it
  mirrors the host's own pruning rather than re-implementing it. A `Renamed` whose `old_id`
  is selected replaces it with the `Runtime::entries()` entry whose `Entry.id` equals
  `new_entry.id` (Requirement 15.5), the id being path-derived.
- Navigating to a new Location clears the Selection (Requirement 15.6).
- `SelectAll` with a `TemplateState` → `view_model::selection::select_all(&current, &order)`,
  a **free function** (not a method) over the template's Display_Order
  (`state.display().entry_ids`, a `Vec<vm::SessionId>`) — Requirement 15.7; without a
  template → every Visible location entry (Requirement 15.8). `ClearSelection` empties it
  (Requirement 15.9). A pruned Selection reported in a `TemplateOutput` after a store
  change, group change or collapse is adopted (Requirement 15.10).
- On any Selection change the shell sends `HostUpdate::Selection(SelectionSummary)` built
  with `view_host::SelectionSummary::from_entries(iter)`, whose argument is an iterator of
  `(EntryKind, Option<u64>)` pairs taken from the selected entries of the **Shell_Entry_List**
  (count, files, folders, total file bytes — Requirement 15.11); the status bar shows it.

## Clipboard (Morph's own)

The Clipboard holds a mode (`Copy`/`Cut`) and a `Vec<VfsPath>` — paths, not Session_Ids,
because a Session_Id dies with its Location_Session (Requirement 16 glossary). On `Copy`/`Cut`
with a non-empty Selection, the shell resolves each selected entry to its `VfsPath` with
`Runtime::resolve` and sets the Clipboard, sending `HostUpdate::Clipboard(ClipboardState)`
with the count and mode (Requirements 16.1–16.3). While the mode is `Cut`, the shell marks
the matching entries cut with `EntryStore::set_cut(HashSet<vm::SessionId>)` — the ids of the
Shell_Entry_List entries whose `Entry.path` is in the Clipboard, recomputed after every
Shell_Entry_List change — so the frame dims them (Requirement 16.4); replacing the Clipboard
clears the previous dimming (Requirement 16.7). The system clipboard
is never read or written (Requirement 16.8). After a cut paste's `Finished` with `failed == 0`
and not cancelled, the Clipboard clears (Requirement 16.5); otherwise it keeps only the paths
that are not the `source` of a `CompletedItem` (Requirement 16.6, PD-6).

## Operation queue

The shell runs one operation at a time and queues the rest (engine.md §5.6: the engine does
not queue). The queue is a `VecDeque<OperationRequest>`; `running` holds the live operation.

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Running: enqueue + start (queue empty)
    Idle --> Queued: enqueue (one running)
    Queued --> Running: previous Finished
    Running --> Running: Progress / ItemFailed / Skipped (collected)
    Running --> Idle: Finished (start next if queued)
```

- Each new `OperationRequest` while one runs is appended (Requirement 17.1). `Vfs::start`
  runs on the Runtime because it canonicalises and stats sources before returning
  (Requirement 17.2); the `OperationHandle` is kept in one Runtime task from `start` until
  `next` returns `None`, because dropping it cancels (Requirement 17.3).
- On `Finished`, the next queued operation starts FIFO (Requirement 17.4). A `start` error
  raises a danger notification with a short reason, reports that nothing was touched, and
  starts the next queued operation (Requirement 17.5, engine.md §5.6 step 1).
- The frame shows `+N queued` while operations wait (Requirement 17.6) and, while one runs,
  its kind, `items_done`/`items_total`, and the percentage from the latest `Progress`
  (floor(bytes_done×100/bytes_total), else floor(items_done×100/items_total), omitted when
  both totals are 0 — Requirement 17.7). The shell accepts growing totals and missing
  `Progress` events (Requirement 17.8).
- The `OperationSummary` carries `completed: Vec<CompletedItem>` (each with its `source`)
  plus the `failed`, `skipped` and `cancelled` counts (`engine-core/src/operation.rs:91`);
  it does **not** carry the failed or skipped **paths**. The shell therefore builds the
  **Operation_Report** by collecting the `ItemFailed` and `Skipped` events while the
  operation runs. On `Finished` it raises a notification with
  `view_host::notify::result_notification(kind, completed, failed, skipped, cancelled,
  raised_at, style)`, where `completed` is `summary.completed.len()` and `failed`/`skipped`
  are `&[view_host::notify::FailedItem { path, error }]` built from the collected events
  (Requirements 17.10, 17.11); the Details list names each `ItemFailed.source` then each
  `Skipped.path`, plus any `remaining` paths Morph created that still exist
  (Requirement 17.12).
- `CancelOperation` calls `OperationHandle::cancel`, keeps the queued operations, and treats
  the operation as ended when its `Finished` arrives with any `cancelled` value, because an
  operation whose last Item completes before the cancel takes effect reports
  `cancelled: false` (Requirement 17.9). When an
  operation ends the shell re-lists the Location if the Live_State is not `Live`
  (Requirement 17.13).

### New folder and rename

- `NewFolder` → `OpenDialog(DialogRequest::NewFolder)` prefilled with `New folder`, or the
  first free `New folder (2)`, `New folder (3)`, … chosen against the display names of the
  Shell_Entry_List's location entries, hidden entries included; the `EntryStore` holds only
  Visible entries and is not used here (Requirement 18.1, view.md §4.5). The sequence of candidate names is kept
  in the dialog state so the retry rule can walk it.
- `CreateFolder { name }` → `create_dir(Location, name)` on the Runtime with the name exactly
  as given; the frame already trimmed it and the engine neither trims nor renames
  (Requirement 18.2). If `create_dir` returns `AlreadyExists` **and** the submitted name
  equals the prefilled name the shell chose, it retries with the next numbered name, up to
  99 attempts (Requirement 18.3, PD-4); exhausting them sends `DialogRejected` with the last
  `AlreadyExists` and keeps the dialog open (Requirement 18.4). Any other error — including a
  user-typed name's `AlreadyExists` or an `InvalidName` with its `NameRule` — is a
  `DialogRejected` that keeps the dialog open (Requirement 18.5). On success the shell sends
  `DialogClosed` and, once `Runtime::entries()` holds an entry whose `Entry.id` equals the
  returned `Entry`'s `id`, selects that entry's Session_Id
  (Requirement 18.6).
- `Rename` with exactly one entry selected → `OpenDialog(DialogRequest::Rename)` with the
  current name and whether it is a folder (Requirement 18.7). `SubmitRename { name }` →
  `rename(path, name)` on the Runtime with the name exactly as given (Requirement 18.8).
  Success → `DialogClosed` and select the returned `Entry` (which carries a new `EntryId`)
  (Requirement 18.9). Any error → `DialogRejected`, dialog stays open (Requirement 18.10).
  The engine's no-op-same-name, case-only-on-Windows and never-replace rules are relied on,
  not re-implemented (Requirement 18.11).

### Paste

- `Paste` with a non-empty Clipboard → enqueue an `OperationRequest` with `kind` `Copy` (mode
  Copy) or `Move` (mode Cut), `sources` the Clipboard paths in order, `destination` the
  Location (Requirement 19.1). The engine's Keep_Both naming is relied on; the shell adds no
  overwrite path or conflict dialog (Requirement 19.2). On `Finished`, the Selection becomes
  the Session_Ids of the `Runtime::entries()` entries whose `Entry.id` equals the `id` of a
  `CompletedItem`'s `result`, once `Runtime::entries()` holds them
  (Requirement 19.3).
- `DestinationInsideSource` from `start` → danger notification naming `source_dir` and
  `destination`, start the next queued operation (Requirement 19.4). The shell also refuses
  **at enqueue time** when the Location equals a Clipboard path or lies inside a Clipboard
  folder, raising the same notification and enqueuing nothing (Requirement 19.5, PD-5), so
  the refusal is immediate rather than after queued operations ahead of it.
- A paste `ItemFailed` carrying `NotFound` reports the source with "It no longer exists"
  (Requirement 19.6). A move `Finished` for a source already in the Location counts as a
  completed no-op (Requirement 19.7). An empty Clipboard leaves state unchanged
  (Requirement 19.8).

### Delete

- `Trash` with a non-empty Selection → enqueue `kind` `Trash`, selected paths as `sources`,
  `destination` `None`, no confirmation (Requirement 20.1); the `Finished` notification is
  built from `completed.len()` (Requirement 20.2).
- `DeletePermanently` → `OpenDialog(DialogRequest::DeletePermanently)` naming the count and
  first names (Requirement 20.3); `ConfirmDeletePermanently` enqueues a `DeletePermanently`
  operation (Requirement 20.4).
- A `Trash` `ItemFailed` with `Unsupported { operation: "trash" }` for some items →
  `OpenDialog(DialogRequest::NoTrash)` naming exactly those items, which the engine left
  untouched (Requirement 20.5); `ConfirmDeleteWithoutTrash` enqueues a `DeletePermanently`
  for exactly those items (Requirement 20.6).
- On a trash or permanent-delete `Finished`, each `CompletedItem.source` is dropped from the
  Selection and the Clipboard (Requirement 20.7).

### Scraped field values (Requirement 21)

The plugin host scrapes asynchronously and reports `LocationEvent::Fields { entries }` and
`LocationEvent::ScrapeProgress { progress }` (`location.rs:69-90`). An engine `Entry` has
no field values, while `StoreEntry.fields` is a `view_model::value::FieldSet`
(`crates/view-host/src/template/store.rs`), so the shell keeps a `SessionId -> FieldSet`
map beside the Shell_Entry_List and merges it into every D2 rebuild:

- A `Fields` batch updates the map and refreshes the Entry_Store, so the template re-renders
  the affected cells (Requirements 21.1, 21.2).
- A `ScrapeProgress` event becomes a `Scrape` `HostUpdate` carrying `ScrapeStatus`, whose
  `view_title` comes from `Runtime::views()` because `ScrapeProgress` carries only the
  counters (`crates/plugin-host/src/scrape/mod.rs`), and `Scrape(None)` once scraping stops
  (Requirement 21.3).
- An id that leaves `Runtime::entries()`, and leaving the Location, drop the stored values
  (Requirements 21.4, 21.5); no rebuild may lose a value (Requirement 21.6).

**Why there is no Windows watch closing.** engine.md §5.6/§7.2 says an open watch inside a
folder blocks renaming that folder's parent. The shell watches only the Location
(Requirement 13.8) and acts only on its children, so that case is unreachable: no code,
no retry, no PD-7.

## Opening files

`OpenRequested` from `Runtime::observe`, resolved with `Runtime::resolve`:

- resolves to a non-directory entry → ask the Opener to open its `VfsPath` in the default
  application on the Runtime (Requirement 22.1, OD1);
- resolves to a directory → navigate into it (Requirement 22.2).

An Opener failure raises a danger notification with a short reason and otherwise leaves
state unchanged (Requirement 22.3). The Opener lives in the shell crate (`opener_impl.rs`);
`engine-core` contains no Opener code (Requirement 22.4). The Opener receives the native
path of the `VfsPath` that `resolve` returned — never a plugin-supplied string
(Requirement 22.5) — as a separate argument, never a shell command line (Requirement 22.6).

## Settings storage

The Settings_File holds the display settings (view.md §3.2) and the show-hidden flag under
the Config_Directory (Requirement 23.1, OD2), kept outside the repository and never written
during tests that use the default location (Requirement 23.2). The Config_Directory root is
a startup parameter whose default is OD2's per-user location; every test, including the
real-directory E2E variant, passes a temporary directory (Requirement 23.11). Format is TOML
(the workspace already pins `toml`), parsed into the shell-local `Settings` struct with
`serde` derive. `serde` with its `derive` feature is **new to the workspace** (today only
`serde_json` is pinned, for `view-model`'s dev-dependencies); the shell adds `serde` and,
because the `view-model` setting types derive no serde traits, keeps the mirror types of the
Data models section.

- At startup the shell reads the file on the Runtime and applies the values before the first
  frame that shows them, or applies defaults until the read completes (Requirement 23.3). A
  missing file → defaults (Requirement 23.4). An unparseable file → defaults, rename the
  damaged file to `<name>.bad`, and a warning notification (Requirement 23.5, PD-8).
- **Detecting a change.** The Frame emits no Host_Request for display settings:
  `view_host::reduce` handles `FrameMessage::SetTheme`, `SetFontScale` and `SetDensity` by
  assigning the field of `FrameState::settings` and returning no `Effect`
  (`frame/reduce.rs:107-118`), and a sidebar drag rewrites `settings.sidebar_width` on each
  `CursorMoved` (`:128-133`), also without an `Effect`. Only show-hidden produces a request,
  `HostRequest::ShowHiddenChanged(bool)` (`:426-428`). So the shell copies
  `frame.settings` (a `Copy` `DisplaySettings`) before each `reduce` call and compares it with
  the value after; when they differ, it updates `Settings` and emits
  `Command::StoreSettings`. The `ShowHiddenChanged` request takes the same store path.
  While `frame.sidebar_dragging` is true the write is deferred, and the comparison on the
  `DragEnded` tick (against the last stored `Settings`) schedules one write for the whole
  drag, so a drag does not issue a file write per mouse move.
- On a display-setting or show-hidden change the shell writes the file on the Runtime by
  writing a temporary file and renaming it over the target (Requirement 23.6, PD-9), so a
  crash leaves either the old or the new file, never a truncated one. A write failure raises
  a warning and keeps the in-memory setting (Requirement 23.7). Only values the settings
  types accept are written (Requirement 23.8); the parser ignores unknown keys and keeps
  known ones (Requirement 23.10, `#[serde(default)]` per field and no `deny_unknown_fields`).

## Bounded teardown

Iced 0.14 runs the tokio runtime and ends it when the window closes; there is no blocking
"closing" hook. The shell sets `.exit_on_close_request(false)`
(`iced-0.14.0/src/application.rs:269`), subscribes to `window::close_requests()`, and on a
close request enters `Phase::TearingDown` and runs teardown as Commands with explicit
deadlines, then calls `iced::exit()`. Two waits start **concurrently** from window close and
a third runs after them:

- **Plugins (PD-1).** Take the `Runtime` out of `App_State` and call
  `Runtime::shutdown_with_deadline(deadline)` on a thread other than the UI thread, with the
  deadline 2 s after window close (Requirement 3.1). This is the new method of
  Requirement 28.4: it sends `Shutdown` to every live worker, joins each worker that finishes
  before the deadline, and **detaches** every worker still running at the deadline by taking
  its `JoinHandle` out of the worker map (setting `join = None`) so the following
  `Drop for Runtime` — which only re-runs `shutdown_inner` while some `worker.join.is_some()`
  (`runtime.rs:735`) - does not block. It counts the workers it is about to detach **before**
  taking their handles, because `Runtime::live_workers()` counts only workers whose handle is
  still present (`runtime.rs:471`), and reports that number as `live_workers`. If `live_workers > 0` the shell logs that count and finishes
  teardown without waiting (Requirement 3.2). `Runtime::shutdown()` and
  `ShutdownReport { joins, live_workers: usize }` are unchanged, so tests asserting
  `live_workers == 0` keep passing (Requirement 28.5). This step is not a `Command`: a
  `Command` is plain data, so `app.rs` takes the runtime out of `App_State` after `update`
  returns and spawns the thread itself.
- **Operation (PD-2).** If an operation is running, call `OperationHandle::cancel` and wait
  for its `Finished` at most 3 s after window close, concurrently with the plugin wait, so
  the engine's rollback of the current Item completes (Requirement 3.4). If `Finished` has
  not arrived when the 3 s expires, log the operation kind and the `current` source of the
  latest `Progress` and finish (Requirement 3.5).
- **Watches and settings.** Concurrently, close every watch and complete or abandon any
  pending Settings_File write (Requirement 3.8).
- **Async_Runtime (PD-1).** Once the plugin and operation waits have both ended or reached
  their limits, shut the Async_Runtime down with a 1 s timeout (Requirement 3.3).

The budget is `max(2 s, 3 s) + 1 s = 4 s`, inside the 5 s total teardown bound (PD-2), even
when a worker is blocked in a hung read (Requirement 3.6); covered by a test using a fake
hung read (Requirement 3.7). Because `shutdown_with_deadline` detaches the hung worker rather
than joining it, and the Async_Runtime shutdown has its own timeout, a hung worker cannot
keep the process alive past the bound: the shell logs the live-worker count and `iced::exit`
runs.

## Bounded plugin-host reads (Requirement 14, OD4)

Requirement 14 asks that every Rust-side filesystem read the plugin host performs while
discovering and loading a plugin be bounded to 2 s each (PD-3). These reads are the inline
`std::fs::*` calls named in the research summary: `std::fs::read_dir` of a plugin root
(`discovery.rs:57`) and `entry.metadata()` (`:73`), the `plugin.toml` `read_to_string`
(`:189`), and inside `resolve_entry` `std::fs::canonicalize` (`:209`, `:212`),
`std::fs::metadata` (`:219`) and `check_case` (`:238`, whose per-component `read_dir` is at
`:245`); in the sandbox, `std::fs::read` of the entry script (`sandbox.rs:84`) and, for a
`require` module, `std::fs::metadata` (`:256`), `std::fs::read` (`:262`),
`std::fs::canonicalize` (`:294`, `:316`) and `check_case` (`:328`). They live inside
`plugin-host`, not the shell, so the bound belongs there too — the shell cannot wrap reads it
does not make. OD4 resolves this against the crate's threading (one non-`Send` Lua per worker
thread, a channel to the Runtime). This design records the resolution and the shell-side
contract; the plugin-host change is a task of this spec.

## Plugin-host additions (Requirement 28)

The shell needs three additive public methods on `plugin_host::Runtime` that do not exist
yet; the existing Location_API, `shutdown()` and `ShutdownReport` are unchanged.

**`entries()` — the Session_Id projection (D1).** The shell reads the host's entry model
back instead of keeping a second apply rule. A flat vector would not say which expanded
folder a child belongs to, and `EntryStore::set_children(folder, children)` needs that folder
id. The model keeps `children: BTreeMap<SessionId, Vec<..>>` and exposes `expanded()`
(`location.rs`, `model.rs`), so `entries()` returns the struct Requirement 28.1 names, which
separates the location entries from the children grouped by folder:

```rust
pub struct LocationEntries {
    /// Every live location entry in model order, hidden included, no Filters applied.
    pub location: Vec<(SessionId, Entry)>,
    /// Each expanded folder's id with its live children in page order.
    pub children: Vec<(SessionId, Vec<(SessionId, Entry)>)>,
}
pub fn entries(&self) -> Result<LocationEntries, RuntimeError>;
```

With no Location_Session open it returns `RuntimeError::Protocol` with the message "no
Location_Session is open", as `offered_views` does (Requirement 28.2). The shell rebuilds the store from this value: `set_entries` from
the Visible subset of `location`, and `set_children(folder, visible)` for each `(folder, _)`
of `children`. The `RescanRequired` behaviour above holds because the model keeps the
children through a rescan, so after the re-list `children` still carries the surviving
folders.

**`record_runtime_diagnostic(severity, message)`** records one diagnostic with no plugin in
the runtime ring that `runtime_diagnostics()` returns, with the same 4 KiB message cap
(`MAX_TEXT_BYTES`) and 200-entry ring (`RING_CAPACITY`) as other diagnostics
(`diagnostics.rs:17,20`). It is the only path by which the shell files a diagnostic — for a
dropped `host.open`, a `deliver_action` error, or a `RenderNote`/`TemplateOutput::Note`
(Requirement 28.3).

**`shutdown_with_deadline(self, deadline) -> ShutdownReport`** is described under Bounded
teardown: it sends `Shutdown` to every live worker, joins those that finish before the
deadline, detaches the rest (so `Drop for Runtime` does not block), and reports the detached
count as `live_workers` (Requirement 28.4).

Every Location_API method, including `reload`, `entries` and `record_runtime_diagnostic`, is
documented as performing no filesystem call and no blocking wait on a Plugin_Worker
(Requirement 28.6). The plugin-host tests of Requirement 28.7 cover these, including the
property that the Filtered ids of `entries()` equal the plugin's `data.entries`/`data.children`
ids, and the one-worker-hangs-past-the-deadline test for `shutdown_with_deadline`.

## Components and Interfaces

The shell is built from a small set of components with narrow, testable interfaces. Every
boundary carries engine DTOs or plain data; no handle, descriptor or `mlua::Lua` crosses one.

### The pure Update_Function

```rust
/// The one reducer. No filesystem call and no blocking wait; the only plugin calls it
/// makes are the in-memory Location_API methods on the Runtime held in `state`
/// (Requirement 2.6).
pub fn update(state: &mut AppState, msg: Msg) -> Vec<Command>;
```

It is the single entry point the `Headless_Driver` and every property test drive. It mutates
`AppState`, folds `HostUpdate`s back through `view_host::reduce`, and returns the asynchronous
work to run. It takes no `Arc<dyn Vfs>`, so it cannot perform a filesystem call; it may call
the Location_API on `state.plugin`, which only updates in-memory state (Requirement 28.6).

### The Command runner (the only I/O site)

```rust
/// Runs one Command on the tokio Runtime (or a dedicated thread for start/shutdown)
/// and yields zero or more Msg::Reply values. Owns every long-lived handle.
async fn run(cmd: Command, ctx: &RunnerCtx) -> impl Stream<Item = Msg>;

struct RunnerCtx { vfs: Arc<dyn Vfs>, runtime: tokio::runtime::Handle, opener: Arc<dyn Opener> }
```

The runner holds the open `WatchHandle` and the running `OperationHandle` inside their own
tasks (both are `!Sync`, `next` needs `&mut self`, and dropping cancels — engine.md §5.4,
§5.6). It is the only component that calls the engine, the plugin host's blocking methods, or
the Opener.

### The frame bridge

The shell reuses `view_host`'s interfaces unchanged: `FrameMessage` in, `Vec<Effect>` plus a
mutated `FrameState` out of `reduce`, `HostRequest` mapped into `update`, `HostUpdate` fed
back through `FrameMessage::Host`, and the `Effect::FocusField`/`BlurFields`/`QueryTextFocus`
family applied to Iced widgets as `Task`s. The view area is driven through `ViewArea`
(`set_definition`, `set_listing`, `set_view`, `update`, `subscription`) and the template
through the single `Option<TemplateState>` (`create`/`keep`/`refresh`/`discard`).

### The plugin-host Location_API

The shell drives, and never re-implements, the host's calls: the in-memory Location_API —
`open_location`, `close_location`, `add_page`, `apply_event`, `add_child_page`, `collapse`,
`set_selection`, `set_filters`, `resolve`, `offered_views`, `choose_view`, `observe`,
`deliver_action`, `views`, `plugins`, `diagnostics`, `runtime_diagnostics`, `reload`, and
the Requirement 28 additions `entries` and `record_runtime_diagnostic` — plus the blocking
`start`, `shutdown` and `shutdown_with_deadline`, which run off the UI thread. Each
Location_API call returns plain `LocationEvent`s or DTOs the `update` function applies.

### The Opener trait (OD1)

```rust
/// Opens a path in its default application. Behind a trait so tests substitute a fake.
pub trait Opener: Send + Sync {
    fn open(&self, path: &VfsPath) -> Result<(), OpenError>;
}
```

The default implementation calls `opener::open(path.as_path())`; `engine-core` contains no
Opener code (Requirement 22.4).

### The test seams

```rust
/// Wraps any Vfs; records the calling thread on every method (Requirement 25).
/// `Vfs` is `#[async_trait]`, so the impl is `#[async_trait]` too and the e2e target
/// depends on `async-trait`.
pub struct RecordingVfs<V: Vfs> { inner: V, update_thread: ThreadId, /* recorded calls */ }

/// Drives the Update_Function without a window (Requirement 26).
pub struct HeadlessDriver { state: AppState, runner: RunnerCtx /* over a chosen provider */ }
```

Both live in a support module of the e2e test target under `crates/app/tests/e2e/`, not in the `morph`
library, so the binary and library carry no test-only code (Requirement 26.17). The e2e
target imports the `Update_Function`, `AppState` and `Command` from the `morph` library. The
property tests that drive pure helpers (the history model, the visible-set computation, the
percentage, the New-folder name chooser, the settings round trip) live in the library's own
`#[cfg(test)]` modules and need no `Vfs`, so they do not depend on these seams.

## Data models

The new types the shell introduces (engine and view-host types are reused as-is):

```rust
/// The shell's own navigable history (engine paths); authoritative (Requirement 4.10).
/// Same rules as `view_host::History`: each stack holds at most 256 entries, and a push
/// onto a full stack removes the oldest (index 0) first. Top of each stack is its last item.
struct PathHistory { back: Vec<VfsPath>, forward: Vec<VfsPath> }
// visit(from): push_capped(back, from); forward.clear()
// back(current) -> Option<VfsPath>: pop back; push_capped(forward, current)
// forward(current) -> Option<VfsPath>: pop forward; push_capped(back, current)

/// Morph's own clipboard: paths, never Session_Ids. `mode` reuses the existing
/// `view_host::ClipboardMode` (`Copy` | `Cut`); it is not a new type.
struct Clipboard { mode: Option<view_host::ClipboardMode>, paths: Vec<VfsPath> } // None == empty

/// The plugin-startup phase that sits beside `plugin: Option<plugin_host::Runtime>`.
enum PluginPhase { NotStarted, Starting, Ready }

/// The live operation and the report rows collected from its events.
struct RunningOp {
    kind: OperationKind,                                 // engine_core::OperationKind
    items_total: u64, items_done: u64, bytes_total: u64, bytes_done: u64,
    failed: Vec<(VfsPath, EngineError, Vec<VfsPath>)>,   // ItemFailed source, error, remaining
    skipped: Vec<(VfsPath, EngineError)>,                // Skipped path, error
    cancel: CancelToken,
    on_finish: FinishAction,                             // clipboard/selection follow-up
}

/// A pending modal dialog and the data its reply needs.
enum PendingDialog {
    NewFolder { candidates: Vec<String>, attempt: usize },   // PD-4 walk
    Rename { path: VfsPath },
    DeletePermanently { paths: Vec<VfsPath> },
    NoTrash { paths: Vec<VfsPath> },                         // the Items the engine refused
}

/// Per-user settings, round-trippable TOML. `view-model`'s `ThemeChoice`, `Density` and
/// `FontScale` derive no `Serialize`/`Deserialize` and `view-model` must stay
/// dependency-free (tech.md; `crates/view-model/tests/dependency_direction.rs`), so the
/// shell keeps its own serde mirror types and converts at the boundary.
#[derive(Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(default)]                                        // ignore unknown keys; keep known
struct Settings {
    theme: ThemeSetting,          // mirror of vm::palette::ThemeChoice
    font_scale: u8,               // validated through FontScale::new; clamped to a STEP on read
    density: DensitySetting,      // mirror of vm::tokens::Density
    sidebar_width: u16,           // clamped through SidebarWidth::clamped on read
    show_hidden: bool,
}

/// serde mirrors with explicit conversions to the `view-model` enums.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
enum ThemeSetting { #[default] System, Light, Dark }     // From<ThemeSetting> for vm ThemeChoice
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
enum DensitySetting { Compact, #[default] Comfortable }   // From<DensitySetting> for vm Density
// font_scale: u8 -> FontScale via FontScale::new(percent); an out-of-range value is clamped
// to the nearest of FontScale::STEPS (90,100,110,120,130) so the writer emits only accepted
// values (Requirement 23.8). DisplaySettings for the frame is assembled from these.

/// Resolved per-user directories. The Config_Directory root is a startup parameter
/// (Requirement 23.11); its default is OD2's per-user location, and every test passes a
/// temporary directory.
struct ConfigDir { root: PathBuf, settings_file: PathBuf, user_plugins: PathBuf }

/// Watch liveness as the shell tracks it, mapped to `view_host::WatchState`. Defined once;
/// the three states match the glossary (`Inactive`, `Live`, `NotLive { reason }`).
enum WatchLife { Inactive, Live, NotLive { reason: String } }
```

`Settings` round-trips through `toml`: the container-level `#[serde(default)]` fills missing
fields and `toml`/`serde` ignore unknown keys (no `deny_unknown_fields`), so an unknown key
is dropped and the known keys are kept (Requirement 23.10). On read, `font_scale` is passed
through `view_model::tokens::FontScale::new(percent)`, which returns `Some` only for one of
`FontScale::STEPS` (90, 100, 110, 120, 130); an out-of-range value is clamped to the nearest
step, `sidebar_width` through `view_host::SidebarWidth::clamped`, and `ThemeSetting` /
`DensitySetting` convert into `view_model::palette::ThemeChoice` / `view_model::tokens::Density`.
The writer only ever emits accepted values, so the printed file re-parses to an equal
`Settings` (Requirement 23.8, 23.9).

## Open decisions resolved

### OD1 — opening a file in its default application: **Option A, the `opener` crate**

`opener` (MIT OR Apache-2.0; version re-checked on crates.io at task time). The shell defines
a small `Opener` trait and a default implementation that calls `opener::open(native_path)`;
the trait lets the e2e suite substitute a recording fake. Rationale: `opener` passes the path
as a separate argument to `ShellExecuteW`/`xdg-open` (Requirement 22.5, 22.6) and handles the
Windows file-URL and native-path conversion, so the shell writes no FFI and keeps the Opener
out of `engine-core` (Requirement 22.4). It is chosen over `open` because `opener`'s default
path handling
passes a plain filesystem path (not a URL) straight through, which matches "the native path
of the `VfsPath`"; both are credible and either would satisfy the requirement. Compared with
Option B (hand-written `xdg-open`/`ShellExecuteW`), the crate removes an `unsafe` FFI module
from the shell — the workspace denies `unsafe` outside approved files — for one small, widely
used dependency. Content was rephrased for compliance with licensing restrictions.

### OD2 — per-user config and plugin directories: **Option A, the `dirs` crate**

`dirs` (MIT OR Apache-2.0; version re-checked on crates.io at task time). `dirs::config_dir()`
yields `$XDG_CONFIG_HOME` (else `$HOME/.config`) on Linux and `%APPDATA%`
(`FOLDERID_RoamingAppData`) on Windows, the exact locations plugin.md §5.3 expects; the shell
appends `morph/` to reach
`~/.config/morph` and `%APPDATA%\Morph`. Rationale over Option B (reading the variables by
hand): `dirs` already implements the Known Folder API correctly on Windows (hand-reading
`%APPDATA%` misses the roaming-vs-local distinction and the registry fallback), it is tiny
(≈200 lines) and depends only on platform bindings. `directories` and `etcetera` were
considered; `directories` layers an app-name convention (`ProjectDirs`) the shell
does not need, and `etcetera` is a thinner abstraction but newer and less widely used. `dirs`
is the smallest crate that answers exactly the question asked. Content was rephrased for
compliance with licensing restrictions.

### OD3 — how a release build finds bundled plugins: **Option A, `plugins/` next to the executable via `current_exe()`**

The first Plugin_Directory is `current_exe()`'s parent joined with `plugins/`. A development
build additionally searches the repository `plugins/` directory (detected by a debug-build
`cfg` plus a `CARGO_MANIFEST_DIR`-relative path available only in `cfg(debug_assertions)`),
matching Requirement 10.1. Rationale over a build-time fixed path: it needs no build script
and relocates with the binary, which the Nix/packaged build satisfies by copying `plugins/`
next to the binary (the `packaging/` layout already reserves `linux/` and `windows/` for
this). A fixed path would break a relocated or packaged install.

### OD4 — bounding the plugin host's Rust-side reads: **Option A, read-with-timeout on a helper thread**

Each bounded read — the inline `std::fs::*` calls in `discovery.rs` (`read_dir` at `:57`,
`metadata` at `:73`, `read_to_string` at `:189`, and in `resolve_entry` `canonicalize` at
`:209`/`:212`, `metadata` at `:219`, `check_case` at `:238` with its `read_dir` at `:245`)
and in `sandbox.rs` (`read` at `:84`; for a `require` module `metadata` at `:256`, `read` at
`:262`, `canonicalize` at `:294`/`:316`, `check_case` at `:328`) — runs on a short-lived
helper thread; the caller waits on a channel with a 2 s deadline (PD-3), the same pattern
`fs_api.rs` already uses for `fs.*` (`fs_api.rs:393–408`, `recv_timeout`). On timeout the
plugin fails with a `Timeout` diagnostic and loading continues with the remaining plugins
(Requirement 14.2); `Runtime::start` returns within the sum of the hanging reads' limits
(Requirement 14.3), and a worker blocked in a hung read still lets the shell shut down within
Requirement 3's bound (Requirement 14.4).

Rationale against Option B (an fs watchdog thread that abandons overdue reads): both options
leak a hung thread, since a blocked `read` cannot be cancelled; the question is where the
abandoned thread lives and how many accumulate. Read-with-timeout fits the crate's threading
better — discovery runs once on the dedicated start thread, and each worker already owns one
thread, so a per-read helper thread is a local, bounded addition (at most one abandoned
thread per hung read, and hung reads are rare). A standing watchdog would need to observe
reads across the discovery thread and every worker thread, adding shared state to a crate
whose whole design keeps each Lua strictly single-threaded. The timeout approach keeps the
bound next to the read it bounds. Covered by a test injecting a fake hung read
(Requirement 14.5), reusing `engine-fs-local`'s `GatedPlatform`/`Gate` to hang a read
deterministically.

## Proposed defaults finalised

| ID | Final value | Changed? | Note |
|---|---|---|---|
| PD-1 | `Runtime::shutdown_with_deadline` deadline 2 s after window close; Async_Runtime shutdown timeout 1 s, started once the plugin and operation waits end | kept | 2 s covers every plugin.md §14 call budget (the largest is the 2 s `fs.*` budget); 1 s suffices for Commands that only wait on channels. |
| PD-2 | 5 s total teardown after window close; the running operation's `Finished` wait ends at most 3 s after window close and runs concurrently with PD-1's 2 s deadline | kept | max(2 s, 3 s) + 1 s = 4 s, leaving 1 s for Watch close (100 ms each, engine.md §5.4), the settings write and process exit. |
| PD-3 | 2 s per Rust-side plugin-host read | kept | Equals the plugin.md §14 `fs.*` budget, so one limit applies to every plugin-related read. |
| PD-4 | 99 `create_dir` attempts for the prefilled New-folder name | kept | Far more than a create race needs, below the Engine's `(9999)` Keep_Both cap. |
| PD-5 | Refuse a paste into a Clipboard folder or its descendant at enqueue time, by lexical `VfsPath` comparison | kept | Advisory only: the Engine's canonical check at `start` (`DestinationInsideSource`) stays authoritative; the early check gives feedback before queued operations ahead of it finish. |
| PD-6 | After a partial or cancelled cut paste, keep the not-completed paths in the Clipboard | kept | view.md §4.5 defines only the successful case; keeping the rest lets the user paste again. |
| PD-8 | Rename an unparseable Settings_File to `<name>.bad` | kept | Keeps the user's data for inspection instead of overwriting it with defaults. |
| PD-9 | Write the Settings_File to a temporary file and rename it over the target | kept | A crash during the write leaves either the old or the new file, never a truncated one. |
| PD-10 | The Issue_Count counts `Warning` and `Error` diagnostics of the Diagnostic_Set; `Info` diagnostics appear in the Diagnostics drawer but not in the count | kept | view.md §4.4 does not define the count and view-host counts nothing; a missing Plugin_Directory, normal for the user plugin directory, records `Info` and must not show "1 issue" on every start. |

The nine remaining proposed defaults, PD-1 to PD-6 and PD-8 to PD-10, are kept as proposed;
none needed adjustment, and PD-7 is withdrawn with the unreachable Windows watch rule.
The Integration_Spec records each one as final with its rationale (Requirement 1.3).

## Correctness Properties

*A property is a characteristic or behavior that should hold true across all valid executions of a system — essentially, a formal statement about what the system should do. Properties serve as the bridge between human-readable specifications and machine-verifiable correctness guarantees.*

These invariants suit property-based testing: the shell's core is a pure `Update_Function`
over plain data, with several universal invariants (history bounds, selection subset, queue
ordering) and pure functions over large input spaces (the visible set, the operation
percentage, the New-folder name choice, the settings round trip). The properties below are
derived from the prework analysis, with redundant criteria consolidated.

### Property 1: History model equivalence and bounds

*For any* sequence of navigations (new, back, forward, up, and navigate-to-current) applied
to an empty history, the shell's `PathHistory` matches a reference model of two unbounded
stacks truncated to their newest 256 entries: a new navigation pushes the previous Location
onto back and empties forward; back with a non-empty back stack pops its top as the target
and pushes the current Location onto forward, and forward does the mirror; back or forward on
an empty stack and navigating to the current Location leave both stacks unchanged; each
stack holds at most 256 entries, a push onto a full stack drops the oldest entry; a back
immediately followed by a forward returns to the Location before the back; and
`view_host::History`, driven with the same `NavKind` sequence, reports `can_go_back` and
`can_go_forward` equal to whether the shell's back and forward stacks are non-empty.

**Validates: Requirements 4.1, 4.2, 4.3, 4.6, 4.9**

### Property 2: Typed-path acceptance

*For any* typed string and any `stat` outcome, the shell navigates exactly when the trimmed
string is non-empty and `stat` returns an `Entry` of kind `Directory`; in every other case
(empty after trim, `InvalidPath`, a `stat` error, or a non-directory entry) it sends a
`PathRejected` carrying the reason mapped from the outcome and stays at the current Location.

**Validates: Requirements 5.3, 5.4, 5.5**

### Property 3: Nearest existing directory ancestor

*For any* Location path and any set of existing directory ancestors, the recovery target the
shell chooses is the deepest ancestor of the Location that `stat` reports as a directory.

**Validates: Requirements 7.2**

### Property 4: Shell_Entry_List equivalence under interleaving

*For any* set of listing pages and any sequence of watch change events for the Location
applied in any interleaving, the Shell_Entry_List's location entries (the `location` field of
`Runtime::entries()`) equal, by `EntryId`, the entries of a fresh listing of the Location
taken after the events settle, and the `EntryStore`'s location entries are exactly the
Visible subset of those location entries under the current Filters, when both sides are
sorted before comparison, and a page applied after a `Removed`, or after the `old_id` of a
`Renamed`, never resurrects that entry. The `children` groups are excluded, because the shell opens no
Watch on an expanded folder (Requirement 13.8) and their contents are not kept live.

**Validates: Requirements 8.4, 8.5, 8.14**

### Property 5: Visible set from hidden flag and filter

*For any* set of entries, any show-hidden flag and any filter query, the visible entries are
exactly the entries that are shown-or-not-hidden under the flag and for which
`view_model::filter::name_matches` returns true, the reported item count equals that set's
size, and recomputing the visible set with the same inputs yields the same set.

**Validates: Requirements 9.1, 9.2, 9.3, 9.4, 9.5**

### Property 6: Selection is always a subset of live ids

*For any* set of entries and expanded children, any proposed selection, and any sequence of
watch events, the adopted Selection is a subset of the Session_Ids of the live entries in the
Location and its expanded folders, a removed entry's id is absent, a renamed entry's id is
replaced by its new id, and navigating to a new Location empties the Selection.

**Validates: Requirements 15.2, 15.4, 15.5, 15.6, 15.12**

### Property 7: Select-all covers exactly the visible entries

*For any* store and filter with no active template, a `SelectAll` request selects exactly the
visible entries; with a template it selects exactly the template's Display_Order.

**Validates: Requirements 15.7, 15.8**

### Property 8: Cut-paste clipboard remainder

*For any* cut Clipboard and any finished-paste summary, the resulting Clipboard is empty when
`failed` is 0 and the paste was not cancelled, and otherwise holds exactly the Clipboard paths
that are not the `source` of a `CompletedItem`.

**Validates: Requirements 16.5, 16.6**

### Property 9: Operation queue runs one at a time in order

*For any* interleaving of enqueue requests and `Finished` events, at most one operation is
running at any point and the order in which operations start equals the order in which they
were enqueued.

**Validates: Requirements 17.1, 17.3, 17.4**

### Property 10: Operation percentage

*For any* progress totals, the percentage is floor(bytes_done × 100 / bytes_total), or
floor(items_done × 100 / items_total) when `bytes_total` is 0, or absent when both totals are
0, and when present it lies within 0 through 100.

**Validates: Requirements 17.7**

### Property 11: The prefilled New-folder name never collides

*For any* set of existing names (hidden entries included), the prefilled New-folder name the
shell chooses is absent from that set and is the first free name in the sequence `New folder`,
`New folder (2)`, `New folder (3)`, and so on.

**Validates: Requirements 18.1, 18.3**

### Property 12: Settings round trip and unknown-key tolerance

*For any* valid `Settings` value, parsing the printed Settings_File returns an equal value,
and parsing a printed file augmented with arbitrary unknown keys returns the same value as
parsing the clean file.

**Validates: Requirements 23.9, 23.10**

### Property 13: Scraped values survive every rebuild

*For any* sequence of `Fields` batches and Entry_Store rebuilds, the `fields` of each visible
entry's `StoreEntry` equal the last `FieldSet` the Plugin_Host reported for that Session_Id,
and a Session_Id that leaves `Runtime::entries()` leaves no stored value behind.

**Validates: Requirements 21.1, 21.4, 21.6**

## Error Handling

The shell never panics on filesystem, plugin or user input and carries no `unwrap()`/`expect()`
on those (Requirement 27.3); `anyhow` is confined to `crates/app` (Requirement 27.4). Errors
are handled by category:

- **Engine errors (`EngineError`).** Carried as data in `Reply`s and turned into user-facing
  outcomes: a `PathRejected` reason (typed-path), a short-reason notification (operation
  `start` failure, Opener failure, `roots()` failure), a `DialogRejected` with the engine's
  `NameRule`/`AlreadyExists` (create/rename), or an entry in the Operation_Report Details list
  (`ItemFailed`/`Skipped`). The frame's `wording` module maps each code to a sentence with no
  path or raw error text.
- **Listing failures.** A failed Location listing shows the cannot-open state and keeps Back
  enabled (Requirement 4.8); a `NotFound` triggers deleted-location recovery (Requirement 7).
  A failed child listing is scoped to that folder's row (Requirement 13.2).
- **Plugin failures.** A `ViewFailed` event or a too-large definition shows the failure card
  for that view only; the rest of the frame keeps responding and a diagnostic is filed
  (Requirement 12.4). A plugin that fails to load during `start` is skipped with a diagnostic
  and the others continue (Requirement 14.2).
- **Watch failures.** `Unsupported` → Live_State `Inactive`; any other error → `NotLive` with a
  reason; `Some(Err(_))` from the stream is logged and polling continues (Requirement 8.7,
  8.8, 8.12).
- **Settings failures.** An unparseable file → defaults, rename to `.bad`, warning
  (Requirement 23.5); a write failure → warning, keep the in-memory value (Requirement 23.7).
- **Timeouts.** A hung plugin read fails that plugin with a `Timeout` diagnostic
  (Requirement 14.2); `shutdown_with_deadline` detaches any worker still running at its
  deadline and the shell logs the returned `ShutdownReport.live_workers` count
  (Requirement 3.2); an operation that does not report `Finished` within its 3 s wait logs
  its kind and the current source of the latest `Progress` (Requirement 3.5).
- **Stale replies.** Each Command carries the `load_generation` it was issued under; a `Reply`
  for a superseded generation is dropped, matching the plugin host's own discard of replies
  from ended sessions and instances (Requirements 8.6, 12.3).

## Testing Strategy

**Dual approach.** Property-based tests cover the universal invariants and pure functions
above; example-based unit tests and the headless end-to-end suite cover specific scenarios,
edge cases and wiring that does not vary meaningfully with input.

**Property-based tests.** The workspace already pins `proptest = "1.12"`; the shell adds it as
a dev-dependency and implements each of Properties 1-13 as a **single** proptest, minimum 100
cases, each tagged with a comment referencing its design property, for example:

```rust
// Feature: app-shell, Property 9: Operation queue runs one at a time in order
proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn operation_queue_runs_one_at_a_time_in_order(ops in queue_script()) { /* ... */ }
}
```

Properties are not implemented from scratch: they drive the pure `Update_Function` (or the
small pure helpers it calls — the history model, the visible-set computation, the
percentage, the name chooser, the settings round trip) over generated inputs and compare to a
reference model. Tests sort before asserting and never rely on OS enumeration order.

**Unit tests** cover the specific cases the properties do not: the unparseable-settings `.bad`
recovery (Requirement 23.5), the `NoTrash` dialog after an `Unsupported { operation: "trash" }`
item (Requirement 20.5), the scrape-map merge into the Entry_Store (Requirement 21), and the
stale-generation drop.

**End-to-end suite (Requirement 26).** Under `crates/app/tests/e2e/`, wired as a test target of
`crates/app`, driving the `Update_Function` through a `Headless_Driver` that sends messages,
runs the returned Commands against a provider, and asserts on `App_State` and `FrameState`
without a window. Each scenario runs against the Fake_Provider and against a real temporary
directory (`tempfile`), except where an OS feature is absent (marked skipped with a reason):

| Scenario | Requirement |
|---|---|
| Navigate via Places, breadcrumbs, Back, Forward, Up; assert Location + History each step | 26.3 |
| Toggle hidden, then filter by name; assert the visible entries | 26.4 |
| Multi-select; assert the status-bar counts | 26.5 |
| Copy and paste into the source folder; assert the Keep_Both name `report (1).pdf` | 26.6 |
| Cut and paste, moving entries | 26.7 |
| Rename an entry, then create a new folder | 26.8 |
| Delete to Trash, then permanent delete with Shift+Delete + confirmation | 26.9 |
| Create a file outside Morph; assert it appears | 26.10 |
| Open a folder without permission; assert the cannot-open state | 26.11 |
| A Fixture_Plugin whose `render` raises; assert the failure state and a responsive frame | 26.12 |
| Expand a tree folder, rename it from outside Morph; assert it stays expanded with children from the new path | 26.16 |

The suite sorts entries before every assertion (Requirement 26.13). It runs the recording
`Vfs` wrapper around the Fake_Provider so any filesystem call on the update thread fails the
test (Requirement 25). Bounded teardown and bounded reads are covered with the
`GatedPlatform`/`Gate` hung-read injection (Requirements 3.7, 14.5).

**Platform and Trash gating.**

- The suite runs on Linux and, via `tests/windows/windows-test.mjs` (fallback the
  Windows_VM), on Windows (Requirement 26.14, 27.2).
- The **real-directory Trash** variant must never fill the runner's real Trash. On Linux it
  reuses the proven mechanism from `engine-platform-linux/tests/linux_trash.rs`: the scenario
  re-executes the test binary as a child process with `XDG_DATA_HOME` set inside the
  scenario's own `TempDir`, so the trash lands in that temporary directory and a successful
  run removes it. The fake-provider variant of the Trash scenario runs in-process always,
  since the Fake_Provider's trash is in-memory. On Windows, the real-directory Trash variant
  runs only when `MORPH_WINDOWS_TRASH_TESTS=1` is set, as the Recycle Bin group of `AGENTS.md`
  requires (Requirement 26.15), because it rewrites the machine's Recycle Bin configuration
  and may raise a desktop dialog.

**Quality gates (Requirement 27).** `cargo fmt --all`, `cargo clippy --workspace --all-targets
-- -D warnings` and `cargo test --workspace` must pass on Linux and on the Windows machine
(VM fallback) before the story is declared done; `crates/view-model/tests/dependency_direction.rs`
must keep passing.

## Decisions (correction pass)

These decisions were settled against the code during the design correction pass; each names
the rationale and the alternative rejected. They are the load-bearing choices the rest of
this document already reflects.

### D1 — the `Runtime::entries()` projection shape

**Decision.** `plugin_host::Runtime` gains a public, non-blocking accessor that returns a
struct separating location entries from children grouped by folder (Requirement 28.1):

```rust
pub struct LocationEntries {
    pub location: Vec<(SessionId, Entry)>,                 // model order, hidden included
    pub children: Vec<(SessionId, Vec<(SessionId, Entry)>)>, // (folder id, children in page order)
}
pub fn entries(&self) -> Result<LocationEntries, RuntimeError>;
```

**Rationale.** `EntryStore::set_children(folder, children)` (`view-host/src/template/store.rs`)
needs the folder id for each child group, and `location.rs`/`model.rs` already hold children
in a `BTreeMap<SessionId, Vec<..>>` reachable through `expanded()`, so grouping by folder is
the model's natural shape and needs no reconstruction by path. With no session open it
returns `RuntimeError::Protocol("no Location_Session is open")`, matching `offered_views`.

**Alternative rejected.** A flat `Vec<(SessionId, Entry)>` forces the shell to re-derive
each child's parent folder from `Entry.path`, which duplicates logic the host already owns
and is fragile across platforms.

**RescanRequired.** `EntryModel::apply(RescanRequired)` clears the location entries but keeps
the expanded folders' children (`model.rs`, test `a_rescan_clears_the_model_but_keeps_children`);
`location.rs` additionally clears the Selection and marks the session loading. The shell
re-lists the Location and rebuilds from `entries()`, whose `location` is then the fresh
listing and whose `children` still carries the surviving folders, which is exactly
Requirement 8.10's "only entries of that listing and of the expanded folders".

### D2 — the Shell_Entry_List is authoritative; the store holds only the Visible subset

**Decision.** `App_State` keeps the Shell_Entry_List — the last `Runtime::entries()`, with
hidden entries and each `Entry`'s `VfsPath` — as the authoritative copy for name choice,
clipboard paths and selection summaries. The `EntryStore` receives only Visible `StoreEntry`
values (hidden rule and name filter applied before the store, view.md §6.1 decision R1), with
the same ids as the plugin's `data.entries`. The shell holds no second apply rule: after each
Location_API call it re-reads `entries()` and fully replaces the Shell_Entry_List and rebuilds
the store with `set_entries`/`set_children`.

**Rationale.** `StoreEntry` carries no path or hidden flag (`store.rs`), so paths and the
hidden flag must live in the Shell_Entry_List; and the plugin host is the single owner of the
§4.6 apply rule, so re-reading `entries()` keeps the store and `data.entries` identical by
construction rather than by a parallel reimplementation.

**Alternative rejected.** The previous design had the `EntryStore` hold every entry and
"upsert entries by `entry.id`", which put a second apply rule in the shell (diverging from
the host on `Renamed`/`RescanRequired`) and stored hidden entries the store is not meant to
hold.

### D3 — `Update_Function` purity and `plugin: Option<plugin_host::Runtime>`

**Decision.** The `Update_Function` performs no filesystem call and no blocking wait; its only
plugin calls are the in-memory Location_API on the `Runtime` held in `App_State`. `App_State`
holds the runtime as `plugin: Option<plugin_host::Runtime>`.

**Rationale.** `shutdown_with_deadline(self, ..)` consumes the value, and `Drop for Runtime`
re-runs `shutdown_inner` while any worker handle remains (`runtime.rs:735`), so the field must
be an `Option` the shell can take out at teardown (Requirement 2.10). The Location_API methods
only take short internal locks and queue messages to workers (`location.rs`), so calling them
from the reducer does not block (Requirement 28.6). The `Runtime` is moved onto the UI thread
at startup (via `Msg::Reply(PluginsStarted)`) and off it at teardown; `crates/plugin-host/tests/panic.rs`
already moves a `Runtime` across a thread over a channel, evidence it is `Send`.

**Coverage.** The Recording_Vfs test (Requirement 25) cannot see the Location_API calls,
because they do not pass through `Vfs`; their no-filesystem, no-blocking contract is covered
by the plugin-host tests of Requirement 28.7 (Requirement 2.11).
