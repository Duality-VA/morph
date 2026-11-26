# Design Document

Feature: plugin-data-bridge — Plugin data bridge and view selection (MOR-20)

Sources: [`docs/specs/plugin.md`](../../../docs/specs/plugin.md) (Draft v0.1),
[`requirements.md`](requirements.md) (Requirements 1–18, Additions B-1…B-23),
and the MOR-19 design in [`../plugin-runtime/design.md`](../plugin-runtime/design.md),
whose decisions N1–N23 still hold. `plugin.md` wins over this document. New
design decisions here are numbered M1… so they do not collide with N1….

## Overview

MOR-19 gave every plugin a worker thread, a sandbox, and budgets, but the
worker only loads the entry script and keeps the table it returns. This design
adds two things on top of that machinery, without changing the worker loop, the
`Seq` rule, or the error enum:

1. **The data bridge (P3).** The Runtime keeps the open folder's entries in
   plain Rust, names every entry with a short Session_Id, and pushes the visible
   entries into the Lua state of the plugin that owns the active view. Plugins
   read more through `fs.list`, `fs.stat`, and `fs.read`, which take Session_Ids
   and never paths.
2. **View selection (P4).** After each load the worker validates the plugin's
   `views` against the module contract and publishes a View_Registry. When a
   folder has enough entries to judge, every view's `matches(ctx)` scores it,
   and a pure function picks the Active_View.

The split that makes this testable: everything that decides something
(Entry_Model order, filters, Session_Id issue, score normalisation, view
choice) is plain Rust with no Lua. The Lua side only *mirrors* those decisions
into tables. Properties are checked on the Rust model and, through test hooks,
on the Lua mirror.

## Architecture

```text
 app shell (MOR-25) — owns listing, watching, UI; never runs Lua
   │ open_location / add_page / apply_event / set_filters / set_selection
   │ choose_view / observe(Response)                      ▲ LocationEvent
   ▼                                                       │
┌──────────────────────────── plugin-host :: Runtime ──────┴──────────────────┐
│ LocationState (Rust only)                                                    │
│   EntryModel ── Filters ── Visible order ── Selection ── Sample (≤200)       │
│   ScoreBoard ── ViewMemory ── Active_View                                    │
│          │ DataUpdate deltas                 │ Matches(ctx)                  │
│ Shared (Arc, Mutex):  IdTable ◀──────────────┼──── fs.* lookups & issue      │
│                       ViewRegistry ◀─────────┼──── written after each Load   │
└──────────┬───────────────────────────────────┼──────────────────────────────┘
           │ Message::Data (no reply)           │ Message::Request (Seq, reply)
           ▼                                    ▼
   Worker of the active plugin          Every worker
     Lua: data table mirror               Lua: ctx, matches() per view
     fs.* ──▶ tokio Handle ──▶ Arc<dyn Vfs>  (blocks only this thread, 2 s cap)
```

Ownership by side:

| State | Lives in | Why |
|---|---|---|
| Entry_Model, filters, selection, sample, scores, View_Memory | `Runtime` (Caller's thread) | Deterministic, testable without Lua; the Caller drives it |
| Id_Table, cursor tokens, show-hidden flag | `Shared` behind a `Mutex` | Workers need it during `fs.*` on their own threads |
| View_Registry | `Shared` behind a `Mutex` | The worker validates views right after Load, like `status` today |
| Ctx and Data tables, view functions | Worker's Lua state | Lua is not `Send` (D11) |

Constraints kept from MOR-19: no `mlua` type in the public API, no `unsafe`, no
new crate, Lua never on the Caller's thread, `std::path` only.

## Components and Interfaces

### New and changed modules in `crates/plugin-host/src`

| Module | Responsibility | Public? |
|---|---|---|
| `view` (new) | `ViewId`, `ViewAddress`, `ViewInfo`, `ViewChoice`, `OfferedView`, `LostView`, `LostReason` | Types |
| `contract` (new) | Worker-side validation of `views` (Requirement 2) into `ViewSlot`s holding registry keys | Private |
| `session` (new) | `LocationSessionId`, `SessionId`, the id allocator, `IdTable`, cursor tokens | Two id types |
| `model` (new) | `EntryModel`, `Filters`, visible order, delta computation (pure Rust) | `Filters` |
| `projection` (new) | `EntryRecord`, `project`, the `ext` rule (pure Rust) | Private; `EntryRecord` via test hooks only |
| `bridge` (new) | Worker-side: build Ctx and Data tables from records, apply `DataUpdate` deltas with raw table access | Private |
| `fs_api` (new) | Lua `fs.list`, `fs.stat`, `fs.read`; phase check, scope check, async bridge, error mapping | Private |
| `choice` (new) | Score normalisation and the pure view-choice function | Private |
| `location` (new) | `impl Runtime` block for the Caller API of Requirement 15, plus `LocationEvent` | `LocationEvent` |
| `protocol` | `Request::Matches` gains a payload; `Reply::Scored`; crate-private `Message` wraps `Envelope` and `DataUpdate` | Changed |
| `budget` | `Matches` row added to `PHASE_LIMITS` | Changed |
| `worker` | Runs `contract` after Load/Reload, handles `Matches`, applies `Message::Data` | Changed |
| `sandbox` | Installs `fs` (locked like `log`/`host`) | Changed |
| `runtime` | `RuntimeConfig::fs`; `Shared` gains `ids` and `views`; location state field | Changed |

### Public API additions

```rust
// runtime
pub struct RuntimeConfig {
    pub plugin_roots: Vec<PathBuf>,
    /// Filesystem access for `fs.*`. `None` makes every `fs.*` call fail with `Unsupported`.
    pub fs: Option<FsAccess>,
    /* test-hooks fields unchanged */
}

/// The Vfs and the async runtime that serves it (Requirement 15.1).
#[derive(Clone)]
pub struct FsAccess { pub vfs: Arc<dyn engine_core::Vfs>, pub handle: tokio::runtime::Handle }
impl fmt::Debug for FsAccess { /* prints the provider id only */ }

// session
/// One open folder. Never reused within a Runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocationSessionId(/* u64 */);

/// A host-issued id as seen by plugins and templates. Wrapping a string does
/// not make it valid; the Runtime checks every id it receives.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(/* String */);
impl SessionId { pub fn new(text: impl Into<String>) -> Self; pub fn as_str(&self) -> &str; }

// model
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filters { pub show_hidden: bool, pub name: String }

// view
pub struct ViewId(/* validated String */);
pub struct ViewAddress(/* "<plugin-id>.<view-id>" */);
impl ViewAddress { pub fn plugin(&self) -> &PluginId; pub fn view(&self) -> &ViewId; pub fn as_str(&self) -> &str; }
pub struct ViewInfo { pub address: ViewAddress, pub title: String, pub icon: Option<String> }
pub struct OfferedView { pub address: ViewAddress, pub score: f64 }
pub enum LostReason { Missing, PluginFailed, NotOffered }
pub struct LostView { pub address: ViewAddress, pub reason: LostReason }
pub struct ViewChoice {
    pub session: LocationSessionId,
    pub active: Option<ViewAddress>,      // None = "No views available"
    pub offered: Vec<OfferedView>,        // score desc, address asc
    pub lost: Option<LostView>,
}

// location
#[non_exhaustive]
pub enum LocationEvent {
    /// Every registered view has a score; the choice below is current.
    ViewChosen(ViewChoice),
}

impl Runtime {
    pub fn views(&self) -> Vec<ViewInfo>;                                   // sorted by address
    pub fn open_location(&mut self, location: VfsPath) -> LocationSessionId;
    pub fn close_location(&mut self);
    pub fn add_page(&mut self, page: DirectoryPage) -> Result<Vec<LocationEvent>, RuntimeError>;
    pub fn apply_event(&mut self, event: ChangeEvent) -> Result<Vec<LocationEvent>, RuntimeError>;
    pub fn add_child_page(&mut self, dir: &SessionId, page: DirectoryPage) -> Result<(), RuntimeError>;
    pub fn collapse(&mut self, dir: &SessionId) -> Result<(), RuntimeError>;
    pub fn set_selection(&mut self, ids: &[SessionId]) -> Result<(), RuntimeError>;
    pub fn set_filters(&mut self, filters: Filters) -> Result<(), RuntimeError>;
    pub fn offered_views(&self) -> Result<Vec<OfferedView>, RuntimeError>;
    pub fn choose_view(&mut self, view: &ViewAddress) -> Result<(), RuntimeError>;
    /// Feeds one worker response back in. Returns events it caused; ignores
    /// responses of ended Location_Sessions.
    pub fn observe(&mut self, response: &Response) -> Vec<LocationEvent>;
    /// For `host.open` and the frame (MOR-25): what a Session_Id names.
    pub fn resolve(&self, id: &SessionId) -> Option<(VfsPath, Option<Entry>)>;
}

// protocol
pub enum Request { Load, Matches(MatchesRequest), Init, Render, Update, Scrape(ScrapeBatch), Reload, Shutdown }
/// Built only by the Runtime; `send` with a foreign one is a protocol error.
pub struct MatchesRequest { /* private: session, ctx records */ }
#[non_exhaustive]
pub enum Reply { Loaded, Reloaded, Stopped, Scored(ScoreReport) }
pub struct ScoreReport { pub session: LocationSessionId, pub scores: Vec<(ViewAddress, f64)> }
```

`Request` keeps exactly the eight kinds of `plugin.md` §13 (MOR-19 R5.4).
Pushing data to a worker is not a Request: it needs no reply and no `Seq`.
The worker channel carries a crate-private `Message` (M1):

```rust
pub(crate) enum Message {
    Request(Envelope),
    Data(DataUpdate),
    #[cfg(feature = "test-hooks")]
    Test(TestCall),
}
```

The worker applies every `Message::Data` in arrival order, before it takes the
next Request from its queue. A Render queued after an update therefore always
sees that update (M2).

### Call flow: opening a folder

```text
Caller                         Runtime                              Workers
open_location(/home/ana/notes) new LocationSessionId 7, issue "e1" for the
                               location, clear name filter
add_page(page 1, 120 entries)  upsert into EntryModel, issue ids,
                               sample = 120 visible (< 200, not ready)
add_page(page 2, last)         sample reaches 200 → Sample_Ready
                               ScoreBoard{7} waits for 3 views
                               send Matches(ctx) to "default-explorer" ──▶ build ctx, call
                               and "notes"                                 matches per view
observe(Scored{7, [...]})  ◀── responses                              ◀── Reply::Scored
                               all scores in → choose()
                               active = notes.cards
                               send Data(Snapshot) to "notes"       ──▶ build data table
◀── [ViewChosen{7, active, offered, lost}]
apply_event(Modified{a.md})    upsert in EntryModel, compute delta
                               send Data(Upsert[e9]) to "notes"     ──▶ patch e9's table
```

## Data Models

### Session ids (`session`)

- One `u64` counter per Runtime, starting at 1, shared by Session_Ids, cursor
  tokens, and `LocationSessionId`s. Session_Ids are `e` + lowercase hex
  (`e1f`), cursor tokens `c` + hex. At most 17 bytes, ASCII alphanumeric, never
  reused (B-7). Different prefixes make a cursor token unusable as an id.
- `IdTable` (in `Shared`):

```rust
struct IdTable {
    session: Option<LocationSessionId>,
    by_id: HashMap<SessionId, IdRecord>,
    by_entry: HashMap<EntryId, SessionId>,      // same EntryId → same id (R4.3)
    cursors: HashMap<String, CursorRecord>,     // token → (dir SessionId, engine cursor)
    show_hidden: bool,                          // read by fs.list
}
struct IdRecord { path: VfsPath, kind: IdKind, depth: u8 }   // depth 0 = the Location
enum IdKind { Location, Entry(EntryKind) }
```

- `open_location` replaces the whole table, so ids of the previous session are
  gone (R4.6). An id found nowhere means `OutOfScope`.
- Entries removed by a watch event keep their record for the session; a later
  `fs.stat` reaches the engine and gets `NotFound`, which is the honest answer.
- Cursor tokens are capped at 1,024 per session; the oldest is evicted (M3).

### Entry model (`model`)

```rust
struct EntryModel {
    slots: Vec<Option<(SessionId, Entry)>>,     // order of first appearance
    index: HashMap<EntryId, usize>,             // live slot per EntryId
    live: usize,
}
```

- Upsert of a known `EntryId` replaces its slot in place; a new one appends;
  removal tombstones the slot. Compaction runs when tombstones exceed half the
  slots and preserves order (B-10).
- `visible(&Filters) -> Vec<SessionId>` walks the slots and applies the hidden
  rule and the name filter. The name filter lowercases with `str::to_lowercase`
  on both sides and uses `str::contains` (B-11).
- `children: BTreeMap<SessionId, Vec<(SessionId, Entry)>>` holds child pages in
  page order, keyed by the expanded folder.

### Projection (`projection`)

```rust
struct EntryRecord {
    id: SessionId, name: String, kind: &'static str, ext: String,
    size: Option<i64>, modified: Option<i64>, created: Option<i64>,
    hidden: bool, readonly: bool, link_target: Option<String>,
}
fn project(id: &SessionId, entry: &Entry) -> EntryRecord;
fn ext_of(name: &str, kind: EntryKind) -> String;   // B-8
```

- `ext_of`: for `File` and `Symlink`, find the last `.` with `rfind`; if it is
  at byte 0 or the suffix is empty, `""`; else the suffix, `to_lowercase()`.
  Every other kind gives `""`.
- `size` only for `File`; a `u64` above `i64::MAX` saturates (cannot happen on
  real filesystems, but must not panic).
- `EntryKind` is `#[non_exhaustive]`; the match ends in `_ => "other"`.
- `accessed_at` is not read (R5.8).

### Data updates (`bridge`)

```rust
pub(crate) enum DataUpdate {
    /// Build `data` from scratch: location, records for every visible entry
    /// and expanded child, selection, loading, now.
    Snapshot(Box<DataSnapshot>),
    /// Create or overwrite these entry tables (keeps each table's `fields`).
    Upsert(Vec<EntryRecord>),
    /// Forget these entry tables.
    Drop(Vec<SessionId>),
    /// Append ids to `data.entries` (the paging fast path).
    AppendVisible(Vec<SessionId>),
    /// Replace `data.entries` with these ids, in order.
    ResetVisible(Vec<SessionId>),
    Children { dir: SessionId, ids: Option<Vec<SessionId>> },   // None = collapse
    Selection(Vec<SessionId>),
    Loading(bool),
    Now(i64),
    /// Release `data` from this state (Active_View moved away, session ended).
    Release,
}
```

Worker side, kept in the Lua registry:

- `tables`: a Lua table from Session_Id to Entry_Table. `Upsert` overwrites the
  scalar fields of an existing table in place, so the Lua table identity of an
  unchanged entry never changes (R9.7).
- `data`: the table passed to plugins. `data.entries` is an array of
  *references* into `tables`. Rebuilding it on `ResetVisible` copies 10,000
  references, not 10,000 entries (M4).
- All writes use raw access (`raw_set`, `raw_get`), so a metatable a plugin put
  on `data` cannot run code during an update (B-5's rule applied to Data).

The Runtime computes the delta for each Caller call: a page that only appends
visible entries sends `Upsert` + `AppendVisible`; anything that can reorder or
remove (watch events, filters, rescan) sends `Upsert`/`Drop` + `ResetVisible`.
Deltas go only to the active plugin's worker (B-13). With no Active_View yet,
nothing is sent; the `Snapshot` at choice time carries everything.

### Ctx (`bridge`)

`MatchesRequest` carries `LocationSessionId`, the location record (`id`,
`name`, `display_path`), and up to 200 `EntryRecord`s. The worker builds a fresh
`ctx` table per request, so a plugin mutating its `ctx` affects only itself
(R7.6). `display_path` is `VfsPath::display()`; `name` is
`VfsPath::display_name()` or the display path for a root (R7.2).

### Score board and view choice (`choice`)

```rust
struct ScoreBoard {
    session: LocationSessionId,
    pending: BTreeSet<PluginId>,                 // plugins whose Scored reply is outstanding
    scores: BTreeMap<ViewAddress, f64>,
}
fn normalise(value: &LuaOutcome) -> (f64, Option<Diagnostic>);   // B-21
fn choose(
    registry: &[ViewInfo], statuses: &BTreeMap<PluginId, LoadStatus>,
    scores: &BTreeMap<ViewAddress, f64>, remembered: Option<&ViewAddress>,
    session: LocationSessionId,
) -> ViewChoice;
```

- `normalise` runs in the worker; the Runtime receives plain `f64`s already in
  0–100. NaN and non-numbers become 0 (B-21).
- `choose` is pure and total. Offered = score > 0, sorted by
  `(score desc, address asc)` with `f64::total_cmp`. Active = remembered if
  offered, else the first offered, else `None`. `lost` is set when a remembered
  address exists and is not active: `Missing` if it is not in the registry and
  its plugin is loaded, `PluginFailed` if its plugin is failed or stopped,
  `NotOffered` if it scored 0 (B-22).
- An error Response to a `Matches` request (worker panic, shutdown) removes
  that plugin from `pending` with all its views at 0, so one broken plugin never
  stalls the choice.
- A plugin whose worker is not running at Sample_Ready is never added to
  `pending`.

### View registry (`contract`, `view`)

Worker-side, after `load_entry` succeeds and before the status becomes
`Loaded`:

1. `raw_get("views")` on the Plugin_Table. Not a table, not a sequence
   (`raw_len` = n and raw `pairs` yields exactly keys 1..n), or n = 0 →
   `RuntimeError::Load` (B-1).
2. For each element: raw reads of `id`, `title`, `icon`, `matches`, `init`,
   `render`, `update`, `scrape`; raw `pairs` to find unknown keys. Rules of
   R2.4–R2.9. A failing view gives an error diagnostic and is skipped.
3. The functions of each kept view go into the registry as `RegistryKey`s in a
   worker-local `Vec<ViewSlot>`.
4. `Shared.views` gets `Vec<ViewInfo>` for the plugin, replacing the previous
   list. On `Failed` or `Stopped`, `set_status` clears it (R3.4).

`Table::raw_get`, `raw_len`, and `pairs` in mlua 0.12 do not call
metamethods; task 2 verifies this with a fixture whose view table has a
counting `__index` and `__pairs` (M5).

## Fs_Api (`fs_api`)

Each function is a Rust closure created in `sandbox::build`, capturing the
`SandboxContext`, an `Arc<Mutex<IdTable>>`, and the `Option<FsAccess>`.

Steps for every call:

1. **Phase.** `context.phase` must be `Update` or `ScrapeRun`; otherwise
   return `nil, {code = "NotAvailable"}` (R10.5).
2. **Arguments.** Wrong Lua types or out-of-range options raise a catchable
   error naming the function and argument (B-17).
3. **Scope.** Look the id up in the `IdTable`. Missing → `OutOfScope`. A
   `Symlink` for `list`/`read` → `OutOfScope` (B-16). `list` on a non-directory
   entry → `NotDirectory`. `read` with `max_bytes` > 1 MiB → `TooLarge`. None of
   these touch the Vfs.
4. **Call.** Spawn the Vfs future on `handle`, wait on a `std::sync::mpsc`
   receiver with `recv_timeout(2 s)`. On timeout, `abort()` the task, record a
   warning diagnostic, and return `Timeout` (R10.10). This needs tokio's `rt`
   feature and nothing else; no tokio timer is involved (M6).
5. **Result.** Engine errors map to their variant name through an exhaustive
   match with a wildcard for future variants (`"Internal"`). The message is
   `"fs.<fn>(<id>): <code>"` and never includes engine text, which can contain
   paths (B-15).
6. **Ids.** `list` and `stat` issue Session_Ids for returned entries with
   `depth = parent + 1` and return fresh Entry_Tables (not added to Data,
   R10.11). `list` wraps the engine cursor in a host token (B-19), passes
   `include_hidden = show_hidden` and `follow_symlinks = false`, and uses
   `limit` default 500, maximum 1,000 (B-18).
7. **Read result.** `read` returns `lua.create_string(bytes)` and
   `eof: bool` (B-20). The string counts against the 64 MiB Lua limit; an
   allocation failure surfaces as the memory budget error of MOR-19.

`fs` is a table with a locked metatable whose `__index` raises "no function
fs.<name>", built the same way as `log` (N19).

**Budget interaction.** While a worker is blocked in step 4, no Lua
instructions run, so the hook does not fire; the wall clock keeps running and
the next hook check after the call trips a phase whose deadline passed. MOR-20
enables no phase that allows `fs.*` in production, so this does not bite yet;
MOR-21 decides it (requirements open question 2).

## Correctness Properties

*A property is a characteristic or behavior that should hold true across all valid executions of a system: a formal statement about what the system should do. Properties connect human-readable specifications to machine-verifiable correctness guarantees.*

### Property 1: Projection is total and follows the ext rule

*For any* `Entry` (any name, including empty, dot-only, non-ASCII, and
any kind) and any Session_Id, `project` returns without panicking, and `ext` equals
the reference rule: lowercase suffix after the last `.` when the entry is a file
or link and that `.` is neither the first character nor the last, else `""`.

**Validates: Requirements 5.3, 5.4, 5.5, 17.13**

### Property 2: The entry model follows the engine apply rule

*For any* listing and any sequence of `ChangeEvent`s, the set of entries in the
`EntryModel` equals the reference `BTreeMap<EntryId, Entry>` built by the
`engine.md` §4.6 table, and the order equals the reference order rule of B-10
(append new, replace in place, delete keeps the rest).

**Validates: Requirements 6.2, 9.3, 9.4, 9.5, 9.6**

### Property 3: Incremental Data equals a fresh projection

*For any* listing split into pages, any sequence of watch events and filter
changes interleaved with them, and a plugin holding Data from the first page,
the Lua `data` table (snapshotted through test hooks) equals the snapshot built by
a fresh `Snapshot` of the final model and filters.

**Validates: Requirements 8.2, 8.3, 8.4, 9.1, 9.7, 9.8, 17.12**

### Property 4: Session ids are stable within a session and unique across sessions

*For any* sequence of Location_Sessions, each with pages that may repeat
`EntryId`s, the same `EntryId` maps to one Session_Id inside a session, no
Session_Id is issued twice across sessions, and every id is ASCII alphanumeric
and at most 24 bytes.

**Validates: Requirements 4.3, 4.4, 4.5, 17.14**

### Property 5: Ids the Runtime did not issue are out of scope

*For any* string that is not a Session_Id of the open session (including
ids of ended sessions and cursor tokens), `fs.list`, `fs.stat`, and `fs.read`
return `nil, {code = "OutOfScope"}` and make no Vfs call.

**Validates: Requirements 4.6, 10.6, 17.2**

### Property 6: Paging covers every entry exactly once

*For any* folder size from 0 to 3,000 and any `limit` from 1 to 1,000, paging
`fs.list` to exhaustion over the fake provider returns every visible entry exactly once,
compared after sorting.

**Validates: Requirements 11.3, 11.5, 11.7**

### Property 7: Score normalisation is total and bounded

*For any* Lua value returned by `matches`, `normalise` yields a score in
[0, 100]; booleans map to 1 and 0; numbers are clamped; NaN and other types give 0.

**Validates: Requirements 13.4, 13.5, 13.6**

### Property 8: View choice is deterministic and respects memory

*For any* registry, statuses, scores, and optional remembered address,
`choose` returns the same result for every permutation of its inputs' insertion
order; `active` is the remembered address whenever it is offered, otherwise the
offered view with the highest score and smallest address; `offered` is sorted by
(score desc, address asc) and contains exactly the views scoring above 0.

**Validates: Requirements 14.2, 14.3, 14.4, 14.7, 17.10**

### Property 9: Selection is always within the model

*For any* sequence of `set_selection` calls with arbitrary ids and watch
events, every selected Session_Id names an entry present in the Entry_Model or
in an expanded folder's children.

**Validates: Requirements 9.4, 9.12**

## Error Handling

| Situation | Outcome |
|---|---|
| `views` missing, not a sequence, or empty | `RuntimeError::Load`, plugin `Failed` (B-1) |
| One View_Table invalid | Error diagnostic, view skipped, others kept (R2.7) |
| Unknown view key | Warning diagnostic (R2.8) |
| `matches` raises or exceeds budget | Score 0, error diagnostic with traceback; plugin stays `Loaded` (R13.7) |
| `matches` returns out of range / wrong type | Clamped with warning / 0 with error (B-21) |
| Worker dead or answering `Matches` with an error | Its views score 0; choice proceeds |
| Page for another folder; child page for unknown or too deep folder | `RuntimeError::Protocol`, state unchanged (R9.2, R9.10) |
| Caller call needing a session with none open | `RuntimeError::Protocol` (R15.6) |
| `choose_view` with an address not offered | `RuntimeError::Protocol`, active unchanged (R14.6) |
| `send` with a `MatchesRequest` not built by this Runtime's current session | Worker ignores stale sessions; `observe` drops their replies |
| `fs.*` failure | `nil, {code, message}` with no path text (R10.2–R10.4) |
| `fs.*` wrong argument | Catchable Lua error naming function and argument (B-17) |
| Lua memory exhausted while applying a `DataUpdate` | Error diagnostic; worker drops `data` and marks it stale; the next `Snapshot` rebuilds it (M7) |

Error variants stay the six of §15. Engine errors reach the Caller only through
`RuntimeError::Data`; in Lua they appear only as codes.

## Testing Strategy

### Layout

| File | Covers |
|---|---|
| `crates/plugin-host/tests/contract.rs` | R2, R3: missing/empty `views`, each missing key, wrong types, unknown key, duplicate id, metamethod fixture, registry after reload and failure |
| `crates/plugin-host/tests/projection.rs` | R5: file, folder, link, dotfile, several extensions (R17.1) |
| `crates/plugin-host/tests/data_bridge.rs` | R6–R9 examples: hidden toggle, name filter, rescan, children depth, selection pruning, table identity |
| `crates/plugin-host/tests/fs_api.rs` | R10–R12: OutOfScope (unissued and ended), links, TooLarge, NotAvailable in Load/matches/init/render, Timeout with a stalled Vfs then recovery, 10,000-entry paging |
| `crates/plugin-host/tests/view_choice.rs` | R13, R14: raising and slow `matches`, ties under two load orders, memory beats score, lost reasons |
| `crates/plugin-host/tests/bridge_properties.rs` | Properties 1–9 |
| `crates/plugin-host/tests/support/` | `FakeVfs` builders over `engine-fs-local`'s `testing` feature, `StalledVfs` (a `Vfs` whose futures never complete) |
| `crates/plugin-host/tests/fixtures/bridge/` | Fixture plugins |

Dev-dependencies added: `engine-fs-local` with `features = ["testing"]`, and
`tokio` with `rt-multi-thread` for tests that build a runtime. Neither is a
normal dependency (R16.2).

### Test hooks (R17.7)

Behind `test-hooks`, through `Message::Test` with a `std::sync::mpsc` reply
channel, so tests block on the answer without touching `Responses`:

- `Runtime::test_call(plugin, phase, function) -> Result<TestValue, RuntimeError>`
  sets `phase`, calls `plugin_table[function]()` under that phase's budget row
  (or the `Load` row when the phase has none yet), and returns the result.
- `Runtime::test_data(plugin) -> Result<TestValue, RuntimeError>` snapshots
  `data` as an owned tree.
- `Runtime::test_table_identity(plugin, id) -> Result<usize, RuntimeError>`
  returns `Table::to_pointer` as an integer, to assert R9.7.

```rust
#[cfg(feature = "test-hooks")]
pub enum TestValue { Nil, Bool(bool), Integer(i64), Number(f64), String(Vec<u8>), Table(Vec<(TestValue, TestValue)>) }
```

Table pairs are sorted by key so snapshots compare equal regardless of Lua's
iteration order.

### Property-based tests

`proptest` with the workspace pin; 256 cases by default, 64 for Property 3
because each case runs a Lua state. Generators build `Entry`s with random
`EntryId`s drawn from a small pool so upserts collide, names from a
grammar that includes dots, dotfiles, uppercase and non-ASCII, and event
sequences over the five `ChangeEvent` variants. Each test carries a comment
`// Feature: plugin-data-bridge, Property N: <title>`.

### Quality gates

`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D
warnings`, `cargo test --workspace` on Linux, and
`./tests/vm/windows/vm.sh test` in the Windows VM. Results are reported as
observed (R18).

## Decisions

| # | Decision | Status |
|---|---|---|
| M1 | The worker channel carries a crate-private `Message` (`Request`, `Data`, `Test`); `Request` keeps the eight §13 kinds | Design-internal; keeps MOR-19 R5.4 |
| M2 | Data messages are applied in arrival order before the next queued Request | Design-internal |
| M3 | Cursor tokens: at most 1,024 per session, oldest evicted (an evicted token gives `OutOfScope`) | Accepted into `plugin.md` §11 |
| M4 | `data.entries` is an array of references into a per-id table cache; `ResetVisible` rebuilds only the array | Design-internal (serves R9.7) |
| M5 | Contract validation uses mlua raw access; verified by a metamethod-counting fixture | Design-internal (serves B-5) |
| M6 | `fs.*` blocks on a std channel with `recv_timeout` and aborts the tokio task; tokio gains only the `rt` feature | Design-internal (within R16.1) |
| M7 | A Lua memory failure while applying Data drops `data`; the next Snapshot rebuilds | Design-internal |
| M8 | `Request::Matches` carries a `MatchesRequest` with private fields; only the Runtime builds one | Design-internal |
| M9 | One `Matches` request per plugin scores all its views, each view under its own `matches` budget | Design-internal |
| M10 | `RuntimeConfig::fs` is an `Option`; `None` makes `fs.*` return `Unsupported`, so MOR-19 tests and configs stay valid | Design-internal |
| M11 | The Caller drives the score board by passing each `Response` to `observe`; no background thread inside the Runtime | Design-internal (keeps R15.4) |
| M12 | After a reload of the active plugin, the Runtime re-sends `Matches` and a fresh `Snapshot`; the Active_View does not change unless its view disappeared | Accepted into `plugin.md` §8 |

## Open questions

1. **Large folders vs. 64 MiB** (requirements open question 1) — decided:
   cap Data at 100,000 entries. Measured on Linux x86_64 with the ignored
   `measure_the_lua_cost_of_data` test: `Lua`'s `used_memory` grows by
   4,601,303 bytes for 10,000 entries (460 bytes per entry) and 22,113,815
   bytes for 50,000 entries (442 bytes per entry). At 442 bytes per entry,
   64 MiB holds about 151,000 entries before plugin state. The cap of 100,000
   entries in Data (about 42 MiB) leaves room for the plugin's own state.
   Past the cap the Runtime releases Data with a diagnostic and re-sends a
   fresh Snapshot once the session shrinks below it; the visible notice
   belongs to MOR-21. Recorded in `plugin.md` §7.3 and §14.
2. **Id table growth.** `fs.list` can walk a whole subtree and issue an id per
   entry. No cap is set; if the measurement shows a problem, cap ids per session
   and return `TooLarge` past it.
3. **`fs.*` time vs. phase wall clock** — MOR-21 (requirements open question 2).

## Traceability

| Requirement | Design section | Properties |
|---|---|---|
| 1 Spec documents | Overview | — |
| 2 Module contract | View registry | — |
| 3 View registry | View registry; Public API | — |
| 4 Session ids | Session ids | 4, 5 |
| 5 Entry tables | Projection | 1 |
| 6 Entry model and filters | Entry model | 2, 3 |
| 7 Ctx | Ctx | — |
| 8 Data | Data updates | 3 |
| 9 Incremental updates | Data updates; Entry model | 2, 3, 9 |
| 10–12 Fs_Api | Fs_Api | 5, 6 |
| 13 matches | Score board and view choice | 7 |
| 14 View choice | Score board and view choice | 8 |
| 15 Caller API | Public API additions; Call flow | — |
| 16 Constraints | Architecture; Decisions M6 | — |
| 17 Tests | Testing Strategy | 1–9 |
| 18 Quality gates | Testing Strategy | — |
