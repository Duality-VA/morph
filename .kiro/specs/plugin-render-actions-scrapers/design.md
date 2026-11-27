# Design Document

Feature: plugin-render-actions-scrapers — Plugin rendering, actions and scrapers (MOR-21)

Sources: [`docs/specs/plugin.md`](../../../docs/specs/plugin.md) (Draft v0.1),
[`requirements.md`](requirements.md) (Requirements 1–27, Additions C-1…C-54),
the MOR-19 design in [`../plugin-runtime/design.md`](../plugin-runtime/design.md)
(decisions N1–N23), the MOR-20 design in
[`../plugin-data-bridge/design.md`](../plugin-data-bridge/design.md) (M1–M12),
and the `view-model` crate of [`../view-frame/design.md`](../view-frame/design.md).
`plugin.md` wins over this document. New decisions here are numbered S1… so
they do not collide with N… and M….

## Overview

MOR-20 left the Runtime able to choose an Active_View and keep its plugin's
`data` table current. Nothing calls the view yet. This design adds the three
remaining calls and the work around them:

1. **Rendering (P5).** The Runtime starts a View_Instance when a view becomes
   active, calls `init` once, then calls `render` whenever the view's Data or
   state changes, at most 10 times a second. The worker converts the Lua value
   that `render` returns into an owned `view_model::node::ViewNode` and the
   Runtime reports it to the Caller.
2. **Actions (P5).** The Caller hands back the actions that `view-host`
   attaches to widgets. The Runtime checks them, handles `host.open` and
   `host.select` itself, and sends every other action to `update`.
3. **Scrapers (P6).** After the first ViewNode, the Runtime feeds the view's
   `scrape.wants` and `scrape.run` with batches of 25 entries. Validated fields
   go into the entry tables, into an in-memory cache, and to the Caller.

The split that MOR-20 used still holds. Everything that decides something
(instance lifecycle, render pacing, action routing, scrape planning, failure
counting, cache eviction, request scheduling) is plain Rust with no Lua and is
property-tested on its own. The Lua side calls plugin functions, converts their
results, and mirrors decisions into tables.

Two rules shape most of the design:

- **One outstanding render and one outstanding batch per View_Instance.** The
  Runtime never floods a worker. It sends the next `Render` only after the
  previous one answered, and the next `Scrape` only after the previous batch
  answered. A change that arrives in between sets a dirty flag. This makes
  "the final Data is always rendered" and "an `update` waits at most one batch"
  fall out of the bookkeeping instead of needing timers (S1, S6).
- **The Converter reads Lua through a trait.** The same conversion code runs
  over a real `mlua::Table` and over an owned test tree, so the large property
  tests run without a Lua state, and a smaller Lua-backed test checks that the
  `mlua` adapter behaves the same (S3).

## Architecture

```text
 app shell (MOR-25) — owns listing, watching, the frame; never runs Lua
   │ open_location / add_page / apply_event / set_filters / choose_view
   │ deliver_action(instance, render_id, Action)        ▲ LocationEvent
   │ observe(Response)                                  │ (ViewChosen, Rendered,
   ▼                                                    │  ViewFailed, OpenRequested,
┌──────────────────────────── plugin-host :: Runtime ───┴─ SelectionChanged, Fields,
│ LocationState (Rust only, Caller's thread)               ScrapeProgress, DataWithheld…)
│   Entry_Model · Filters · Selection · ScoreBoard · View_Memory            │
│   InstanceState ─ RenderState (outstanding, dirty, last Render_Id)        │
│                 ─ ScrapeJob (candidates, wants, counters, progress)       │
│   ScrapeCache (LRU, 50,000)   Delivery checks (stale, size, route)        │
│ Shared (Arc): IdTable · ViewRegistry (+ScraperSpec) · live_instance (atomic)
└──────────┬─────────────────────────────────────────────┬────────────────────┘
           │ Message::Data / Message::EndInstance        │ Message::Request(Seq)
           ▼ (no reply, applied in order, M2)            ▼ Init · Render · Update · Scrape
   Worker of the active plugin (one OS thread, owns mlua::Lua)
     Scheduler: Shutdown › Interactive/Control (FIFO) › Background (S7, gated)
     RenderPacer: starts ≥ 100 ms apart, supersedes older queued Renders (S2)
     View_State (registry key) · data mirror · ui/action/fmt APIs · CallMeter
     init/render/update ─▶ Converter ─▶ ViewNode (owned)      ─▶ Reply::Rendered
     scrape.wants/run   ─▶ Field validation ─▶ fields tables  ─▶ Reply::Scraped
```

Ownership by side:

| State | Lives in | Why |
|---|---|---|
| View_Instance lifecycle, render dirty flag, last Render_Id, scrape candidates and counters, Scrape_Cache, the per-instance field sets | `Runtime` (Caller's thread) | Deterministic and testable without Lua; the Caller drives it through `observe` (M11) |
| `live_instance` | `Shared`, an `AtomicU64` | The worker checks it between scrape entries so a cancelled batch stops early without a message round trip (R19.6) |
| Scraper declarations (`version`, field types) | `Shared.views`, next to each `ViewInfo` | The Runtime needs `version` for cache keys; the worker validated it at Load |
| View_State, the `data` mirror, plugin functions, render pacing clock | Worker's Lua state / worker thread | Lua is not `Send` (D11) |

Constraints kept from MOR-19 and MOR-20: no `mlua` type in the public API, no
`unsafe`, no new crate, no new external dependency, Lua never on the Caller's
thread, `std::path` only, every failure one of the six `RuntimeError` variants.

## Components and Interfaces

### Dependency change

`crates/plugin-host/Cargo.toml` gains `view-model.workspace = true` under
`[dependencies]` (R2.1). `crates/view-model/tests/dependency_direction.rs` gains
an assertion that the direct normal dependencies of `plugin-host` are exactly
`engine-core`, `mlua`, `thiserror`, `toml`, `tokio`, `view-model`, and that the
`plugin-host` closure contains no `view-host`, `iced*`, `app`, `engine-fs-local`
or platform crate (R2.3). On failure the test prints the dependency path (R2.9),
using the breadth-first parent map it already builds for its other checks.

### New and changed modules in `crates/plugin-host/src`

| Module | Responsibility | Public? |
|---|---|---|
| `instance` (new) | `ViewInstanceId`, Runtime-side `InstanceState` and `RenderState`, the pure transition functions of Requirements 5, 6 and 8 | `ViewInstanceId` |
| `convert/` (new) | The Converter: `Source` trait and its `mlua` adapter, element property tables, Element_Path, budgets, Action_Table conversion and Action_Size | Private |
| `ui_api` (new) | Lua `ui.*` and `action.*`: phase check, argument check, raw shallow copy | Private |
| `fmt_api` (new) | Lua `fmt.*` over `view_model::format` with the configured Zone | Private |
| `delivery` (new) | `deliver_action`: the ordered checks of R16.9 as a pure `decide` function plus the effects | `ActionOutcome`, `DropReason`, `Delivery` |
| `scrape/` (new) | `spec` (declaration validation at Load), `fields` (result validation, generic over `Source`), `job` (pure candidate planner and counters), `cache` (LRU), `run` (worker-side batch executor) | `ScrapeProgress`, `ScrapeStop`, `FieldSet` |
| `schedule` (new) | Worker-side pure queue selection and the render pacer | Private |
| `print` (new, `test-hooks`) | ViewNode → Definition table printer and canonical JSON printer | Test hooks only |
| `protocol` | Payloads for `Init`, `Render`, `Update`, `Scrape`; new `Reply` variants; `Message::EndInstance` | Changed |
| `budget` | Rows for `Init`, `Render`, `Update`, `ScrapeWants`, `ScrapeRun`; `CallMeter` for paused time, fs total and read bytes | Changed |
| `worker` | Handles the four requests, owns View_State, uses `schedule` instead of `next_request` | Changed |
| `sandbox` | Installs `ui`, `action`, `fmt` locked like `log`/`host`; passes the `CallMeter` to `fs_api` | Changed |
| `fs_api` | Pauses the wall clock while blocked, enforces the 2 s per-call-total and the 4 MiB per-`run` read total | Changed |
| `contract` | Validates `scrape` through `scrape::spec`, resolves `icon` to `IconName` | Changed |
| `model` | Name filter through `view_model::filter::name_matches` (R24.1) | Changed |
| `bridge` | `DataUpdate::Scrape`, `DataUpdate::ClearFields`, field writes, snapshot carries fields and an optional `scrape` | Changed |
| `location` | Starts and ends View_Instances, drives renders and scrape jobs from `observe`, reports the new events | Changed |
| `session` | `From` conversions with `view_model::action::SessionId` (R24.4, R24.6) | Changed |
| `view` | `ViewInfo.icon: IconName` (R24.3) | Changed |
| `runtime` | `RuntimeConfig::zone`; `Shared` gains `live_instance` | Changed |

### Public API additions and changes

```rust
// runtime
pub struct RuntimeConfig {
    pub plugin_roots: Vec<PathBuf>,
    pub fs: Option<FsAccess>,
    /// The zone `fmt.date` formats in. `None` means UTC (Addition C-16).
    pub zone: Option<Arc<dyn view_model::format::ZoneOffsets + Send + Sync>>,
    /* test-hooks fields unchanged, plus test_render_spacing: Option<Duration> */
}

// instance
/// One View_Instance. Never reused within a Runtime (R5.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewInstanceId(/* u64 */);

// view (changed)
pub struct ViewInfo { pub address: ViewAddress, pub title: String, pub icon: view_model::icon::IconName }

// scrape
pub type FieldSet = BTreeMap<view_model::field::FieldName, view_model::value::FieldValue>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrapeProgress { pub done: u32, pub total: u32, pub stopped: Option<ScrapeStop> }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrapeStop { Failures, Limit }

// delivery
#[derive(Debug)]
pub struct Delivery { pub outcome: ActionOutcome, pub events: Vec<LocationEvent> }
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionOutcome { Host, QueuedForUpdate, Dropped(DropReason) }
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropReason {
    Stale, TooLarge { size: usize }, Rejected { reason: String },
    UnknownEntry, NoUpdate, DataWithheld,
}

// location (LocationEvent is already #[non_exhaustive])
pub enum LocationEvent {
    ViewChosen(ViewChoice),
    Rendered(RenderedView),
    ViewFailed(FailedView),
    OpenRequested { session: LocationSessionId, instance: ViewInstanceId, id: SessionId },
    SelectionChanged { session: LocationSessionId, instance: ViewInstanceId, ids: Vec<SessionId> },
    ScrapeProgress { session: LocationSessionId, instance: ViewInstanceId, progress: ScrapeProgress },
    Fields { session: LocationSessionId, instance: ViewInstanceId, entries: Vec<(SessionId, FieldSet)> },
    DataWithheld { session: LocationSessionId, instance: Option<ViewInstanceId>, visible: usize, cap: usize },
    DataRestored { session: LocationSessionId, instance: Option<ViewInstanceId>, visible: usize },
}
pub struct RenderedView {
    pub session: LocationSessionId, pub instance: ViewInstanceId,
    pub address: ViewAddress, pub render_id: Seq, pub node: view_model::node::ViewNode,
}
pub struct FailedView {
    pub session: LocationSessionId, pub instance: ViewInstanceId,
    pub address: ViewAddress, pub phase: Phase, pub reason: String,   // ≤ 256 bytes, one line (R8.6)
}

impl Runtime {
    /// Routes one action from a rendered widget (Requirement 16). Never runs Lua.
    pub fn deliver_action(
        &mut self, instance: ViewInstanceId, render_id: Seq, action: view_model::action::Action,
    ) -> Result<Delivery, RuntimeError>;
    // Changed to return the events they cause (R25.1):
    pub fn add_child_page(&mut self, dir: &SessionId, page: DirectoryPage) -> Result<Vec<LocationEvent>, RuntimeError>;
    pub fn collapse(&mut self, dir: &SessionId) -> Result<Vec<LocationEvent>, RuntimeError>;
    pub fn set_selection(&mut self, ids: &[SessionId]) -> Result<Vec<LocationEvent>, RuntimeError>;
    pub fn set_filters(&mut self, filters: Filters) -> Result<Vec<LocationEvent>, RuntimeError>;
    pub fn choose_view(&mut self, view: &ViewAddress) -> Result<Vec<LocationEvent>, RuntimeError>;
}

// protocol
pub enum Request {
    Load, Matches(MatchesRequest), Init(InitRequest), Render(RenderRequest),
    Update(UpdateRequest), Scrape(ScrapeBatch), Reload, Shutdown,
}
/// Built only by the Runtime (R25.5). Fields private, no public constructor.
pub struct InitRequest { /* instance, address, session, location, sample */ }
pub struct RenderRequest { /* instance */ }
pub struct UpdateRequest { /* instance, action */ }
pub struct ScrapeBatch { /* instance, items, consecutive_failures, runs_left */ }

#[non_exhaustive]
pub enum Reply {
    Loaded, Reloaded, Stopped, Scored(ScoreReport),
    Initialised { instance: ViewInstanceId },
    Rendered { instance: ViewInstanceId, node: view_model::node::ViewNode },
    Updated { instance: ViewInstanceId, state: StateChange },
    Scraped(ScrapeReport),
    /// The worker answered without running Lua (R6.6, R6.8, R19.6).
    Skipped { reason: SkipReason },
}
pub enum StateChange { Replaced, Kept, Raised }
pub enum SkipReason { Superseded, Cancelled, NoUpdate }
pub struct ScrapeReport { /* private: instance, results, stopped */ }
```

`ScrapeBatch::empty()` becomes `#[cfg(feature = "test-hooks")]`, so normal
builds have no public constructor for any payload (R25.5). The two MOR-19 tests
that send `Request::Init` to probe "unsupported request" (`tests/load.rs`,
`tests/shutdown.rs`) switch to `Request::Scrape(ScrapeBatch::empty())`, which
the worker answers with `Protocol` because its instance is not current.

### `view-model` addition (coordination item K-1)

One new file, `crates/view-model/src/value.rs`, and one line in `lib.rs`
(`pub mod value;`). No existing item changes (R2.8). A separate file keeps the
merge with MOR-24, which is being built in parallel, to that single line.

```rust
//! Owned scraped field values (`plugin.md` §9.1), shared by plugin-host and the templates.

/// One validated scraped value.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    /// `text`: at most 1 KiB of UTF-8.
    Text(String),
    /// `number`: a finite number.
    Number(f64),
    /// `bool`.
    Bool(bool),
    /// `time`: Unix epoch milliseconds.
    Time(i64),
    /// `list`: at most 32 texts.
    List(Vec<String>),
}
```

`FieldValue::Number` is an `f64` because the templates only show and sort
numbers. `plugin-host` keeps its own `ScrapedValue` with a separate integer
case for the cache, so a cache hit writes `3` back into Lua, not `3.0` (S11).

### Call flow: a view comes up, renders, and scrapes

```text
Caller                      Runtime                                  Worker "notes"
observe(Scored…) ─────────▶ choose → notes.cards active
                            new ViewInstanceId 4, live_instance = 4
                            send Data(Snapshot{fields: {}, scrape: {0,0}})
                            send Init(4, cards, ctx sample)  ───────▶ init(ctx) → View_State
observe(Initialised{4}) ──▶ send Render(4) [seq 12]          ───────▶ render(state, data)
                                                                      Converter → ViewNode
observe(Rendered{4, node})▶ report Rendered{4, render_id 12}
                            first ViewNode → start ScrapeJob
                            send Scrape(4, 25 items)          ───────▶ wants/run per item,
                                                                      fields into tables
deliver_action(4, 12, {type="group",by="tag"})
  ◀── Delivery{QueuedForUpdate}  send Update(4, action) [seq 14] ─▶ (queued behind batch, S7)
observe(Scraped{…}) ──────▶ cache, progress, Fields event; dirty render
                            next batch NOT sent yet: Update is outstanding
observe(Updated{Replaced})▶ render dirty → send Render(4) [seq 15]
observe(Rendered{…15}) ───▶ report; send next Scrape batch
```

## Data Models

### View_Instance (`instance`, Runtime side)

```rust
struct InstanceState {
    id: ViewInstanceId,
    address: ViewAddress,
    session: LocationSessionId,
    phase: InstancePhase,               // Waiting (Data_Withheld) · Initialising · Ready · Failed
    render: RenderState,
    scrape: Option<ScrapeJob>,          // Some only if the view has a Scraper
    fields: HashMap<SessionId, FieldSet>,
    no_update_logged: bool,             // C-5: one info Diagnostic per instance
}
struct RenderState {
    outstanding: Option<Seq>,           // a Render sent and not answered
    dirty: bool,                        // a change arrived since `outstanding` was sent
    last_reported: Option<Seq>,         // the Render_Id actions must name (R16.2)
    first_reported: bool,               // gates the Scrape_Job (R19.1)
}
```

The Runtime keeps a per-plugin `pending: HashMap<Seq, Pending>` that maps each
outstanding `Init`/`Render`/`Update`/`Scrape` to its instance, so an error
`Response` (which carries only `plugin` and `seq`) can be attributed to the
right View_Instance and phase.

Transitions, all in `instance` as functions from `(state, input)` to
`(state, effects)` so they can be tested without a worker:

| Input | Effect |
|---|---|
| Active_View set to a different view, or none current (R5.1) | End the current instance; new id; `live_instance` = id; `ClearFields` if the plugin is unchanged, otherwise `Snapshot`; `Init` unless Data_Withheld |
| `choose_view` names the current Active_View (R5.8, C-28) | Nothing |
| `Initialised` | `Ready`; `Render` at once (R6.1) |
| A change of R6.2 while `Ready` | No Render outstanding → send `Render`; otherwise `dirty = true` |
| `Rendered{node}` with `seq > last_reported` | Report; `last_reported = seq`; if `dirty`, send `Render`; if first, start the Scrape_Job |
| `Updated{Replaced \| Kept}` | Same as a change (R6.2) |
| `Updated{Raised}` | Nothing: the worker already recorded the Diagnostic (R7.5) |
| Error Response to `Init`, `Render`, `Update` | `Failed`; one `ViewFailed` event (R8.1); stop the Scrape_Job |
| Instance ends (R5.4) | `Message::EndInstance(id)`; `live_instance` = 0; every later Response for it is discarded silently (R6.8) |

An error Response to `Update` fails the instance only when it is a `Budget`
error; a raising `update` comes back as `Ok(Updated{Raised})` (R7.5, R8.7).

### Render pacing (`schedule`, worker side) — S1, S2

The worker keeps `last_render_start: Option<Instant>` per View_Instance. A
`Render` taken from the queue whose instance rendered less than 100 ms ago is
**parked**: it leaves the queue and sits in a single slot until it is due. While
a Render is parked the worker keeps serving other requests and uses
`recv_timeout(due - now)` instead of `recv()` when the queue is empty. A newer
`Render` for the same instance replaces the parked or queued one, and the older
one is answered `Skipped{Superseded}` without running Lua (R6.6). The first
Render of an instance is due at once (R6.1).

Together with "one outstanding Render" in the Runtime this gives:

- at most 10 `render` calls per second per instance, measured at their start;
- a change that arrives while a Render is outstanding is covered by the next
  one, which is sent as soon as the outstanding one answers, so the last Data
  is always rendered (`plugin.md` §4 step 9).

The pacing interval is a constant, overridable with
`RuntimeConfig::test_render_spacing` under `test-hooks` so tests do not sleep.

### Worker-side instance (`worker`)

```rust
struct WorkerInstance {
    id: ViewInstanceId,
    view: usize,                         // index into WorkerState.views
    state: RegistryKey,                  // View_State; nil is stored as a nil value
    warned: HashSet<WarningKey>,         // C-10 deduplication
    last_render_start: Option<Instant>,
}
```

`Init` replaces any previous `WorkerInstance`. `Message::EndInstance(id)`
removes it if the id matches, which drops the registry key (R5.4). A
`Render`, `Update` or `Scrape` whose instance is not the current one is
answered `Skipped{Cancelled}` without running Lua (R6.8).

### Calling `init`, `render`, `update`

All three share one helper, `call_view(phase, function, args)`, which sets the
phase, enters a `BudgetGuard` with the phase row, calls the registry function,
and classifies the outcome:

| Outcome | `init` | `render` | `update` |
|---|---|---|---|
| Returns | First value is the View_State (C-4) | First value goes to the Converter | First value non-nil → new View_State; nil → keep (R7.3, R7.4) |
| Raises | `Err(Protocol)` → instance fails | `Err(Protocol)` → instance fails | Keep state, error Diagnostic, `Ok(Updated{Raised})` |
| Budget (wall clock, memory) | `Err(Budget)` → instance fails | `Err(Budget)` → instance fails | `Err(Budget)` → instance fails |

`render` and `update` set `data.now` from one clock read just before the call
(R6.3). The Action for `update` becomes a fresh Lua table each time (R7.2).
In-place edits to View_State survive a raising `update`; the worker does not
copy the state first (R7.9, C-31).

### Phase budgets (`budget`)

| Phase | Instructions | Wall clock | Source |
|---|---|---|---|
| `Init`, `Render`, `Update` | — | 50 ms | §14 |
| `ScrapeWants` | 100,000 | 2 ms | C-1 |
| `ScrapeRun` | — | 20 ms | §14 |

`BudgetGuard::enter` gains a `CallMeter`, created fresh per call and shared with
`fs_api` through the `SandboxContext`:

```rust
pub(crate) struct CallMeter {
    paused: Cell<Duration>,      // time blocked in fs.* (C-2)
    fs_spent: Cell<Duration>,    // total fs.* blocking in this call, capped at 2 s
    read_bytes: Cell<u64>,       // fs.read bytes returned in this run call, capped at 4 MiB
    read_exceeded: Cell<bool>,   // once set, every later fs.read is TooLarge (C-49)
}
```

The hook trips the wall clock when `now - paused >= deadline` (R3.4). `fs_api`
waits with `recv_timeout(min(2 s, 2 s - fs_spent))`; when `fs_spent` reaches
2 s, later calls return `Timeout` without spawning a task (R3.5, R3.8). A memory
error keeps the MOR-19 path to `BudgetKind::Memory` (R3.6).

## The Converter (`convert/`)

### Reading Lua through a trait — S3

```rust
pub(crate) enum Shape<'a, T> {
    Nil, Bool(bool), Integer(i64), Number(f64), Str(Cow<'a, [u8]>), Table(T),
    Other(&'static str),                      // function, userdata, thread
}
pub(crate) trait Source: Clone {
    fn shape(&self) -> Shape<'_, Self>;
    fn get(&self, key: &str) -> Result<Self, ReadError>;      // raw get
    fn index(&self, i: i64) -> Result<Self, ReadError>;       // raw get
    fn keys(&self) -> Result<Vec<KeyShape>, ReadError>;       // raw pairs, keys only
}
```

- `MluaSource` wraps `mlua::Value` and uses `Table::raw_get` and `Table::pairs`,
  which call no metamethod (MOR-20 M5). A `ReadError` (only possible as a Lua
  memory error) becomes a rejection.
- `OwnedSource` wraps the `TestValue`-like tree used by the printer and the
  property tests. It also has `Other` leaves and back-references, so cycles and
  functions are expressible without a Lua state.

### Algorithm

`convert(root: &impl Source) -> Result<Converted, Rejection>` walks in
pre-order and stops at the first rejection (R10.12, C-34):

1. Enter an Element: count it (reject at the 5,001st, R13.1), check the depth
   (reject at level 33, R13.2), check `type` (R10.2, R10.3).
2. Read only the properties Table 11.1 lists for that type, in table order, with
   `get`. Validate each: Lua type, token via `from_name` (R11.5), integral
   floats (R10.7), string length before UTF-8 replacement (R13.3, C-33), then
   `String::from_utf8_lossy` with a warning when it changed something (R10.8).
3. Call `keys` once to find unknown string keys and non-sequence keys; record
   warnings without reading their values (R10.4, R10.5).
4. Read the sequence part with `index(1..)` until the first nil (R11.2) and
   recurse into children. For `container` and `scrollable` require exactly one
   (R11.3).
5. Template Elements: reject the second one met (R12.1). Columns, sort and
   groups follow Requirement 12; field references parse with
   `FieldRef::from_str` (R12.2).
6. Element ids go into a `HashMap<String, ElementPath>`; a repeat rejects with
   both paths (R13.4).
7. Action properties go through `convert::action` (below).

`ElementPath` is a small `Vec<(type, index)>` rendered on demand as
`column/2:row/1:text`, with `?` for a missing or non-string type (R10.13).

```rust
pub(crate) struct Converted { node: ViewNode, warnings: Vec<Warning> }
pub(crate) struct Warning { path: ElementPath, key: String, reason: WarningReason }
pub(crate) struct Rejection { path: ElementPath, message: String }
```

The worker turns `Rejection` into `RuntimeError::Protocol` and records one error
Diagnostic (R10.3, R8.2), and records each `Warning` unless its
`(instance, path, key, reason)` is already in `WorkerInstance.warned` (C-10).

### Action tables (`convert::action`)

- Keys: string → `ActionKey::Name`, integer (or integral float) →
  `ActionKey::Index`; anything else rejects (R14.2).
- Values: string, boolean, integer, finite float, nested table up to level 8;
  anything else rejects. Strings must be valid UTF-8, with no replacement
  (R14.6, C-37).
- `Action::new` checks the `type` (R14.2).
- `action_size(&Action) -> usize` sums string bytes, 8 per integer or number,
  1 per boolean, over every key and value (R14.4, C-15). It is shared with
  `deliver_action` (R16.3). An action property over 4,096 bytes is dropped with
  a warning and the Element is kept (R14.3).
- `action_to_lua(&Lua, &Action) -> Table` is the inverse, used by `update`.

### `ui.*` and `action.*` (`ui_api`)

Each `ui.<type>` is a Rust closure that (1) returns `nil, NotAvailable` outside
`render` without looking at its arguments (R4.2, R9.7, C-27), (2) raises for a
non-table argument except `divider` and `spacer`, which accept none (R9.3, R9.8),
(3) builds a new table with no metatable by raw-copying every pair of the
argument and setting `type` (R9.2). No validation happens here (R9.4).

`action.open(id)` and `action.select(ids)` follow the same phase rule, require a
string or a gapless sequence of strings (R15.1, R15.4, C-38), and return new
plain tables. The Converter turns them into exactly `Action::open` and
`Action::select` (R15.3).

The three tables are installed with the locked metatable pattern of `log` and
`host` (N19), so `ui.image` raises "ui.image is not defined" (R4.1, R9.6).

### `fmt.*` (`fmt_api`)

Thin wrappers: argument checks of R17.5–R17.7 (no string coercion, integral
floats accepted, invalid UTF-8 in `noun` replaced), then
`view_model::format::{size, date, relative, count}`. `fmt.date` uses the
Runtime's Zone, cloned into each `SandboxContext` as an `Arc`. During `Load`
every function returns `nil, NotAvailable` (C-3).

## Action delivery (`delivery`)

`deliver_action` runs on the Caller's thread and never waits for a worker
(R25.6). It applies the checks of R16.9 in order through a pure function:

```rust
fn decide(input: DeliveryInput<'_>) -> Decision
// DeliveryInput: current instance (id, phase, last Render_Id, has_update),
//                data_withheld, action, a closure "is this id in the session"
// Decision: Stale | Refused | TooLarge(size) | Host(Open|Select) | Rejected(reason)
//           | UnknownEntry | NoUpdate | Withheld | Update
```

1. Unknown or ended instance → `Dropped(Stale)`.
2. Failed instance → `Err(RuntimeError::Protocol)` (R8.3).
3. Render_Id ≠ `last_reported` → `Dropped(Stale)`, no Diagnostic (R16.2).
4. `action_size > 4,096` → `Dropped(TooLarge)`, warning Diagnostic (R16.3).
5. `Action::route()`:
   - `Host(Open{id})`: id in the Entry_Model or expanded children →
     `OpenRequested` event, outcome `Host`; otherwise `Dropped(UnknownEntry)`.
   - `Host(Select{ids})`: the existing `set_selection` path, then a
     `SelectionChanged` event and a render (R16.5).
   - `Rejected` → `Dropped(Rejected)`, warning Diagnostic.
   - `Plugin`: Data_Withheld → `Dropped(DataWithheld)` (C-30); view has no
     `update` → `Dropped(NoUpdate)` with one info Diagnostic per instance
     (C-5); otherwise send `Update` and return `QueuedForUpdate`.

Updates are sent in delivery order and never coalesced; the Render_Id is
checked only here, at delivery (R16.10, C-40).

## Scrapers (`scrape/`)

### Declaration (`scrape::spec`)

Runs inside `contract::validate_view`, with raw access, before the view is
registered (R18.1). It checks the four keys in the order `version`, `fields`,
`wants`, `run` and reports only the first failure (R18.3, C-44). `version` must
be a Lua integer ≥ 0, not an integral float (C-43). Field names go through
`view_model::field::FieldName::new`. The result:

```rust
pub(crate) struct ScraperSpec { version: i64, fields: BTreeMap<FieldName, FieldType> }
pub(crate) enum FieldType { Text, Number, Bool, Time, List }
```

`ViewSlot` keeps `wants` and `run` as `RegistryKey`s (R18.5) and the spec;
`Shared.views` keeps the spec next to `ViewInfo` so the Runtime can build cache
keys.

### Planning (`scrape::job`, Runtime side, pure)

```rust
struct ScrapeJob {
    queue: VecDeque<SessionId>,          // candidates in C-19 order
    considered: HashSet<SessionId>,      // each id at most once, except rescrapes
    wants: HashMap<SessionId, bool>,     // recorded answers of `wants`
    outstanding: Option<Seq>,
    consecutive_failures: u8,
    runs: u32,                           // counts run calls, cache hits excluded (C-50)
    progress: ScrapeProgress,
}
```

- `start(entries_in_order, expanded_children_in_order)` after the first
  ViewNode (R19.1).
- `add(ids)` appends new visible entries and child pages (R19.7); `remove(ids)`
  drops queued candidates that left Data (R19.9); `rescrape(id)` re-queues one
  entry whose size or modified time changed (R22.3).
- `next_batch(lookup) -> Option<Vec<ScrapeItem>>` returns 1 to 25 items, never
  while a batch is outstanding, a Render is outstanding, or an Update is
  outstanding (S6), and never after a stop.
- `apply(report) -> Vec<Effect>` updates the counters and progress and returns
  the cache stores, the Data field writes already done by the worker, and the
  events.

```rust
struct ScrapeItem {
    id: SessionId,
    record: EntryRecord,          // so the worker can build an entry table if none is in Data
    wants: Option<bool>,          // known answer, or None to ask `wants`
    cached: Option<ScrapedFields>,// a cache hit, applied without `run`
}
```

The batch also carries `consecutive_failures` and `runs_left = 5,000 - runs`,
so the worker stops inside a batch at exactly the 20th consecutive failure or
the 5,000th `run` call, and never makes one more (R21.3, R21.4, R21.8).

### Running a batch (`scrape::run`, worker side)

For each item in order, after checking `live_instance` (R19.6):

1. `wants` unknown → call `wants(entry)` under the `ScrapeWants` row; a
   non-boolean, a raise or a breach means "not wanted" with a warning (C-20).
2. Not wanted → result `NotWanted`.
3. `cached` → write the cached fields into the entry's `fields` table → result
   `FromCache`.
4. Otherwise call `run(entry)` under the `ScrapeRun` row with a fresh
   `CallMeter`, then:
   - `nil` → settle with no fields (R20.1);
   - a table → `scrape::fields::validate` → keep, drop with reasons (R20.2,
     R20.3), deduplicated per instance (R20.4);
   - raise, breach, other type, or `read_exceeded` → `Failed` (R21.1, R21.2).
5. A settled entry that still has a table in `data` gets its `fields` table
   cleared and refilled in place, so its identity holds (R20.5). One that left
   Data during the batch is reported for the cache only (R20.9, C-48).

The entry passed to `wants` and `run` is the entry table in `data` when there is
one, so the plugin sees the same table it renders.

### Field validation (`scrape::fields`)

`validate<S: Source>(value: &S, spec: &ScraperSpec) -> Validated` is generic
over the same `Source` trait as the Converter, so its totality property runs on
owned trees (R20.7). It reads with raw access (C-46), accepts integral floats
for `time` (C-47), rejects NaN and infinities for `number`, checks UTF-8 and
lengths for `text` and `list`, and never truncates (R20.3).

### Cache (`scrape::cache`)

```rust
struct ScrapeCache {
    entries: HashMap<CacheKey, (ScrapedFields, u64)>,   // value and last-use tick
    by_tick: BTreeMap<u64, CacheKey>,                   // oldest first, for eviction
    tick: u64,
}
struct CacheKey { view: ViewAddress, entry: EntryId, size: Option<u64>, modified: Option<i64>, version: i64 }
```

Capacity 50,000; a store or a hit refreshes the tick; storing into a full cache
evicts the smallest tick first (R22.4, C-24). Failures are not stored (R22.6,
C-52). The cache lives as long as the Runtime and is never written to disk
(R22.5).

### Progress and stopping

`data.scrape` is `nil` for a view without a Scraper and
`{ done, total, stopped? }` otherwise (R21.5). The Runtime sends
`DataUpdate::Scrape(progress)` and a `ScrapeProgress` event together, no later
than handling the batch's Response (R21.6). When both stop conditions meet in
one call, `stopped = "failures"` (C-51).

## Request scheduling on the worker (`schedule`) — S7, gated

`next_request(queue, parked, now) -> Pick` replaces the MOR-19 function:

1. `Shutdown` if queued. Every other queued request is answered with
   `Protocol` ("runtime is shutting down") before the `Shutdown` reply (R23.5).
2. The oldest Interactive or Control request (one FIFO across both classes).
3. A parked Render that is due counts as Interactive at its original arrival.
4. A Background request only when nothing in 2–3 is queued (R23.1).

**This change needs the maintainer's approval (R1.7, R23).** Until it is
approved, `schedule` keeps the MOR-19 rule (FIFO across all classes, Shutdown
in arrival order) and every other task builds on that. The user-visible
acceptance criterion "an `update` is served within one batch" holds either way,
because the Runtime never has more than one batch outstanding and stops sending
batches while an Update is outstanding (S6). Priority scheduling only shortens
the wait when a batch is already queued but not started.

## Data_Withheld

`refresh_visible` already detects crossing the 100,000 cap. It now also:

- reports `DataWithheld{visible, cap}` once per crossing (R25.7) from whichever
  Caller call caused it (`add_page`, `apply_event`, `set_filters`);
- sets the instance to `Waiting`: no `Init`, `Render`, `Update` or `Scrape` is
  sent (R25.4), and plugin actions are dropped with `DataWithheld` (C-30);
- on shrinking back, reports `DataRestored`, sends the Snapshot (with the
  instance's fields), then `Init` if it never completed, then `Render`, and
  resumes scraping only after the next ViewNode (R25.8).

## Follow-ups from MOR-20 and MOR-22

- `model::Filters` uses `view_model::filter::name_matches` (R24.1). This
  changes MOR-20's B-11 behaviour: the query is trimmed and lowercase forms are
  compared per character.
- `contract` resolves `icon` with `IconName::from_name`; an unknown name or a
  missing key gives `IconName::Views`, with a warning only for the unknown name
  (R24.2, R24.5, C-54). **R24.5 changes plugin-data-bridge R3.2 and needs
  confirmation.**
- `session` implements `From<SessionId> for view_model::action::SessionId` and
  the reverse, copying the text unchanged and never validating (R24.4, R24.6).

## Correctness Properties

*A property is a characteristic or behavior that should hold true across all valid executions of a system: a formal statement about what the system should do. Properties connect human-readable specifications to machine-verifiable correctness guarantees.*

### Property 1: The Converter is total

*For any* owned Lua-shaped value, including cycles, functions, userdata
markers, NaN, non-UTF-8 strings and tables with arbitrary keys, `convert`
returns either a ViewNode or a rejection and never panics.

**Validates: Requirements 10.10, 26.11**

### Property 2: Valid ViewNodes round-trip through the printer

*For any* ViewNode that satisfies Requirements 11 to 13, printing it as a
Definition with the test printer and converting the result yields an equal
ViewNode and no warnings.

**Validates: Requirements 10.11, 26.11**

### Property 3: Definition limits are exact

*For any* generated Definition, the Converter rejects it if and only if it has
more than 5,000 Elements, an Element at level 33 or deeper, a string over
4,096 bytes, two Template_Elements, or a repeated element id; and the rejection
names the first such fault in pre-order.

**Validates: Requirements 10.12, 12.1, 13.1, 13.2, 13.3, 13.4, 13.7, 26.3**

### Property 4: Actions round-trip and the size rule is exact

*For any* Action with finite numbers, nesting depth at most 8 and Action_Size
at most 4,096, converting it to a Lua table and back yields an equal Action
with integers kept as integers; and an action property is dropped exactly when
its Action_Size exceeds 4,096.

**Validates: Requirements 14.3, 14.4, 14.5, 26.13**

### Property 5: Every delivered action has exactly one destination

*For any* sequence of deliveries with arbitrary instance ids, Render_Ids and
Actions, `decide` returns exactly one decision per delivery; a Host_Action is
never sent to `update`; an action whose `type` does not start with `host.` never
produces a host effect; and an Action_Size over 4,096 is always dropped.

**Validates: Requirements 16.8, 16.9, 26.13**

### Property 6: `fmt.*` agrees with `view_model::format`

*For any* valid arguments, `fmt.size`, `fmt.date`, `fmt.relative` and
`fmt.count` return byte-for-byte the text of the matching `view_model::format`
function with the configured Zone.

**Validates: Requirements 17.2, 17.3, 26.14**

### Property 7: Field validation is total and sound

*For any* Lua-shaped value returned by `run` and any ScraperSpec, `validate`
never panics; every kept value has a declared name and meets its type's rule;
and every key that is not kept has exactly one drop reason.

**Validates: Requirements 20.2, 20.3, 20.7, 26.12**

### Property 8: Scrape batches cover each candidate at most once

*For any* interleaving of pages, child pages, watch events, filter changes and
collapses with batch completions, each Session_Id appears in at most one batch
(rescrapes excepted), every batch holds 1 to 25 entries that are in Data when
it is sent, and no batch is sent before the first ViewNode or while another
batch, a Render or an Update is outstanding.

**Validates: Requirements 19.1, 19.2, 19.3, 19.7, 19.9, 19.10**

### Property 9: Scrape counters stop exactly at their limits

*For any* sequence of `run` outcomes, the job keeps `0 ≤ done ≤ total`, makes
at most 5,000 `run` calls, stops immediately after the first run of 20
consecutive failures and never earlier, and a nil or table result resets the
failure count.

**Validates: Requirements 21.3, 21.4, 21.5, 21.8**

### Property 10: The scrape cache is bounded and hits only on stored keys

*For any* sequence of stores and lookups, the cache holds at most 50,000
entries, a lookup hits only a key stored and not yet evicted, and the evicted
key is always the least recently used one.

**Validates: Requirements 22.2, 22.4, 22.8**

### Property 11: Render pacing keeps the rate and the last change

*For any* sequence of change times and render durations fed to the
RenderState and the pacer with a fake clock, `render` starts are at least
100 ms apart per instance, at most one Render is outstanding, and the Data of
the last change is covered by a Render that starts after it.

**Validates: Requirements 6.5, 6.6, 6.10**

### Property 12: The worker never starts Background work while foreground work waits (gated)

*For any* sequence of request arrivals of the eight kinds interleaved with
completions, the scheduler picks Shutdown first, keeps FIFO order within the
merged Interactive/Control class and within Background, never picks a
Background request while an Interactive or Control request is queued, and
answers every request exactly once.

**Validates: Requirements 23.1, 23.2, 23.4, 23.5, 26.14**

### Property 13: The name filter is `name_matches`

*For any* entry name and query, the Runtime's filter keeps the entry exactly
when `view_model::filter::name_matches(name, query)` is true.

**Validates: Requirements 24.1, 26.10**

### Property 14: Session id conversion is lossless

*For any* string, converting a `plugin_host::SessionId` to a
`view_model::action::SessionId` and back, or the reverse, yields an equal value
with identical text.

**Validates: Requirements 24.4, 24.6**

## Error Handling

| Situation | Outcome |
|---|---|
| `init` or `render` raises | `Err(Protocol)` with the first line of the message; instance `Failed`; `ViewFailed`; error Diagnostic with traceback (R8.1, R8.2) |
| `init`, `render`, `update` over 50 ms or over memory | `Err(Budget)`; instance `Failed` |
| Converter rejection | `Err(Protocol)` naming the Element_Path; instance `Failed`; no partial ViewNode (R13.6) |
| Conversion warning | Warning Diagnostic, once per instance (C-10); ViewNode still reported |
| `update` raises | State kept; error Diagnostic; instance stays `Ready`; no render (R7.5) |
| `update` returns nil | State kept; render scheduled (R6.2, R7.4) |
| Action for an ended instance or old Render_Id | `Dropped(Stale)`, no Diagnostic |
| Action for a failed instance | `Err(Protocol)` (R8.3) |
| Action over 4 KiB, unknown `host.*`, `host.open` for an unknown id | `Dropped`, warning Diagnostic |
| `ui.*` / `action.*` outside `render`, `fmt.*` during Load | `nil, { code = "NotAvailable" }`; message names `namespace.name` and the phase |
| Wrong argument type in an allowed phase | Catchable Lua error naming the function and argument |
| Invalid `scrape` table | View skipped, one error Diagnostic; other views kept (C-18, C-44) |
| `wants` raises, breaches, returns a non-boolean | Not wanted, warning; not a Scrape_Failure (C-20) |
| `run` raises, breaches, returns another type, or reads over 4 MiB | Scrape_Failure, warning; 20 in a row stop the job |
| Invalid field in a `run` result | Field dropped, warning once per (instance, field, reason) |
| Request for an ended instance | `Ok(Skipped{Cancelled})`, no Lua |
| Older queued Render | `Ok(Skipped{Superseded})`, no Lua |
| Worker panic during any of the new requests | MOR-19 path: `Protocol` reply, plugin `Failed`; the Runtime ends the instance and reports `ViewFailed` |

No new `RuntimeError` variant is added (R2.7).

## Testing Strategy

### Layout

| File | Covers |
|---|---|
| `crates/plugin-host/src/convert/tests.rs` | Properties 1–4 over `OwnedSource`; a 64-case Lua-backed variant of Property 1 that builds real tables (with metatables, functions, cycles) and checks `MluaSource` gives the same result as `OwnedSource` |
| `crates/plugin-host/src/scrape/{fields,job,cache}.rs` test modules | Property 7 in `fields`, Properties 8–9 in `job`, Property 10 in `cache` (pure) |
| `crates/plugin-host/src/schedule.rs`, `instance.rs` tests | Properties 11, 12 with a fake clock |
| `crates/plugin-host/src/delivery.rs` tests | Property 5 |
| `crates/plugin-host/tests/convert.rs` | R26.1–R26.3: every constructor with required-only and full properties, unknown type and property, each budget on both sides of its limit |
| `crates/plugin-host/tests/render.rs` | R5, R6, R8, R26.4: init → render, raising render, looping render and update, memory bomb, the host still answering a second plugin within 5 s |
| `crates/plugin-host/tests/actions.rs` | R16, R26.5: host.open, host.select, custom action with current Data, stale instance and Render_Id, 4,096 and 4,097 bytes |
| `crates/plugin-host/tests/phase_api.rs` | R4, R26.9: every `ui.*`, `action.*`, `fmt.*` in all seven phases through `test_call` |
| `crates/plugin-host/tests/scrape.rs` | R18–R22, R26.8: first frame before any batch, an update during a slow batch, dropped fields, one-entry rescrape, revisit hits the cache, cancellation, 20 failures, the 5,000-call limit with a trivial scraper (200 batches) |
| `crates/plugin-host/tests/withheld.rs` | R25.4, R26.18 with `test_data_entry_cap` |
| `crates/plugin-host/tests/budget.rs` (extended) | R3, R26.16 with a fake Vfs that delays each call by 100 ms |
| `crates/plugin-host/tests/golden.rs` | R26.7: fixture plugin → canonical JSON compared with `tests/golden/*.json` |
| `crates/plugin-host/tests/fmt_properties.rs`, `bridge_properties.rs` (extended) | Properties 6, 13, 14 |
| `crates/plugin-host/tests/fixtures/render/`, `fixtures/scrape/`, `fixtures/golden/` | Fixture plugins |
| `crates/view-model/tests/dependency_direction.rs` | R2.3, R2.9 |

The slow-scraper fixture reads through a fake Vfs whose `read` takes 15 ms.
Blocked `fs.*` time does not count against the 20 ms `run` budget (C-2), so the
test gets real 15 ms entries without a busy loop, which the sandbox could not
express anyway (no `os.clock`).

### Test hooks

- `RuntimeConfig::test_render_spacing` shortens the 100 ms pacing.
- `print::definition(&ViewNode) -> TestValue` and
  `print::canonical_json(&ViewNode) -> String`: keys sorted, enums written as
  their Lua spelling, two-space indentation, `\n` line ends on every platform
  (R26.6). Exported only with `test-hooks`.
- `Runtime::test_worker_stats(plugin)` returns counts of `render`, `update`,
  `wants` and `run` calls and the render start times, for pacing and
  rescrape-count assertions.

### Property-based tests

`proptest` with the workspace pin, at least 256 cases per property (R26.14),
except the Lua-backed variant of Property 1 (64 cases, each builds a Lua
state). Generators produce values on both sides of every limit (R26.11,
R26.12). Each test carries `// Feature: plugin-render-actions-scrapers,
Property N: <title>`.

### Quality gates

`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D
warnings`, and `cargo test --workspace` on Linux; `cargo test --workspace` on
Windows through `node tests/windows/windows-test.mjs test` (no `--trash`: MOR-21
touches no Windows trash code). Results are reported as observed (R27).

## Requirements feedback

Three points found while designing. None changes behaviour a user sees; each
needs a decision before tasks are written.

1. **R6.5 and R6.10 say the Runtime *sends* Renders at least 100 ms apart.**
   The Runtime runs on the Caller's thread and has no timer (M11), so it cannot
   send at a later time on its own. This design paces Render *starts* on the
   worker (S1, S2) and keeps one Render outstanding in the Runtime. The rate
   seen by the plugin and the "last change is always rendered" rule are the
   same. Proposed wording: replace "send" with "start" in R6.5 and R6.10, and
   measure the 100 ms between `render` call starts.
2. **R23 (priority scheduling) is mostly covered by S6.** With one outstanding
   batch and no batch sent while an Update or Render is outstanding, an
   `update` already waits at most the rest of one batch under plain FIFO. R23
   still helps when a batch is queued but not started, and it makes Shutdown
   jump the queue. The design keeps R23 behind the approval gate of R1.7. The
   alternative is to drop R23 and keep MOR-19's R5.9 unchanged.
3. **K-1 (`FieldValue`)** goes in a new `view_model::value` module, a single
   new file plus one line in `lib.rs`. This needs a check against the MOR-24
   worktree before implementation.

## Decisions

| # | Decision | Status |
|---|---|---|
| S1 | The Runtime keeps at most one Render outstanding per View_Instance and a dirty flag; the next Render goes out when the previous one answers | Design-internal (serves R6.5, R6.10) |
| S2 | The worker paces `render` starts at least 100 ms apart by parking a Render that is not due, and supersedes older queued Renders | Needs the R6.5/R6.10 wording change above |
| S3 | The Converter and field validation read through a `Source` trait with an `mlua` adapter and an owned adapter, so properties run without Lua | Design-internal |
| S4 | Converter warnings are deduplicated on the worker, in `WorkerInstance.warned` | Design-internal (C-10) |
| S5 | `CallMeter` per call carries paused fs time, the fs total and read bytes; the hook subtracts paused time from the wall clock | Design-internal (C-2, C-26, C-49) |
| S6 | The Scrape_Job sends no batch while a batch, a Render or an Update is outstanding | Design-internal (serves R19.3, R23.3) |
| S7 | Worker scheduling: Shutdown first, one FIFO for Interactive and Control, Background last; parked Renders join at their arrival | **Gated on approval of the R5.9 amendment (R1.7)** |
| S8 | Batches carry `consecutive_failures` and `runs_left`, so the worker stops at the exact `run` call of R21.3 and R21.4 | Design-internal |
| S9 | `live_instance` is an `AtomicU64` in `Shared`; the worker checks it between scrape entries to cancel a batch early | Design-internal (R19.6) |
| S10 | `Message::EndInstance(id)` releases View_State; requests for an ended instance are answered `Skipped{Cancelled}` | Design-internal (R5.4, R6.8) |
| S11 | `FieldValue` lives in a new `view_model::value` module; plugin-host's cache keeps an internal `ScrapedValue` with an integer case so cache hits write the same Lua number type | **Coordination K-1, check with MOR-24** |
| S12 | The Runtime keeps each instance's field sets and puts them into every Snapshot, so a Snapshot sent mid-instance (after Data_Withheld, for example) does not lose fields | Design-internal |
| S13 | `ScrapeBatch::empty()` exists only with `test-hooks`; the MOR-19 tests that probed with `Request::Init` use it instead | Design-internal (R25.5) |
| S14 | Golden JSON is printed by hand in plugin-host behind `test-hooks`; no `serde` anywhere in non-dev dependencies | Design-internal (K-3, R26.6) |
| S15 | Converter property tests live in `src/` unit tests, because the converter is private and its `mlua` adapter must not leak through a public test hook | Design-internal (R2.4) |
