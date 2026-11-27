# Design Document

Feature: plugin-runtime — Plugin Runtime (MOR-19)

Sources: [`docs/specs/plugin.md`](../../../docs/specs/plugin.md) (Draft v0.1, 2026-11-23)
and [`requirements.md`](requirements.md) (Requirements 1–17, Additions A-1…A-20).
`plugin.md` wins over this document. Its decisions D1–D12 (§21) are settled and
are referenced by number, not reopened. This document replaces the previous
`design.md` wholesale.

## Overview

A plugin decides how the contents of a folder are shown, and it does so only in
the **view area** of the window (`plugin.md` §1, D1). The frame (toolbar, path
bar, places sidebar, status bar) belongs to the host and is the same for every
plugin. A misbehaving plugin can break the view area and nothing else.

The plugin runtime lives in the existing `plugin-host` crate. Its job, across all
slices, is to discover plugins, validate their manifests, run each plugin's Lua
code on its own OS thread inside a sandbox, enforce execution budgets, and record
diagnostics. Later slices add the data bridge, view choice, rendering, and
scrapers on top of the same worker and request protocol.

**MOR-19 delivers slices P1 and P2** of `plugin.md` §20:

- P1: manifest parsing and validation, discovery, and per-plugin diagnostics.
- P2: one worker thread per plugin, the request protocol, the Lua sandbox, and
  execution budgets.

This design narrates P1–P6 so that the P1/P2 types and threading model are
chosen with the later slices in view. Everything beyond P2 is described only as
far as it shapes MOR-19 decisions, and is labelled with its owning story.

## Architecture

```text
┌───────────────────────────── app shell (MOR-25) ─────────────────────────────┐
│ owns the Iced event loop; never runs Lua; calls Runtime off the UI thread    │
└───────────────┬───────────────────────────────────────────▲──────────────────┘
                │ Runtime::start / send / reload / shutdown │ Response stream
                │ (blocking calls, documented)              │ tokio::sync::mpsc
┌───────────────▼───────────────────────────────────────────┴──────────────────┐
│ plugin-host :: Runtime (public handle)                                        │
│   discovery ─ manifest ─ status table ─ Seq counters ─ diagnostics store      │
│                                                                               │
│   per plugin:  std::sync::mpsc::Sender<Envelope>  ─────────┐                  │
│                JoinHandle<()>                               │                  │
└────────────────────────────────────────────────────────────┼──────────────────┘
          ┌────────────────────────┬─────────────────────────┼───────────┐
          ▼                        ▼                         ▼           │
┌──────────────────┐     ┌──────────────────┐      ┌──────────────────┐  │
│ Worker "notes"   │     │ Worker "timeline"│      │ Worker "<id>"    │  │
│  local queue     │     │  local queue     │      │  local queue     │  │
│  mlua::Lua       │     │  mlua::Lua       │      │  mlua::Lua       │  │
│  sandbox+budget  │     │  sandbox+budget  │      │  sandbox+budget  │  │
│  plugin table    │     │  plugin table    │      │  plugin table    │  │
│  (RegistryKey)   │     │  (RegistryKey)   │      │  (RegistryKey)   │  │
└───────┬──────────┘     └───────┬──────────┘      └───────┬──────────┘  │
        │ Response{plugin,seq,result} (UnboundedSender, shared)          │
        └─────────────────────────┴────────────────────────┴─────────────┘
        │ records ▼
┌──────────────────────────────────────────────────────────────┐
│ Diagnostics: one ring buffer (200) per plugin + one runtime  │
└──────────────────────────────────────────────────────────────┘

Data crossing the plugin-host boundary: engine-core DTOs (EngineError, later
Entry/VfsPath-derived data) and plugin-host's own owned types. No mlua type,
raw platform handle, or open file descriptor crosses it.
```

Hard constraints this design obeys (from `tech.md`, `structure.md`, Requirement 15):

- Dependencies point inward: `app` → `plugin-host` → `engine-core`. `plugin-host`
  does not depend on `iced`, `view-host`, `app`, `engine-fs-local`, or a platform crate.
- No `mlua` type, raw platform handle, or open file descriptor appears in the
  public API of `plugin-host`.
- Lua state is not `Send`. Each worker creates, uses, and drops its own
  `mlua::Lua`. Lua never runs on the caller's thread, so it never runs on the UI thread.
- No `unwrap()` / `expect()` on data from the filesystem, plugin code, or user input.
- Every public item has a doc comment stating its contract.
- Paths use `std::path`; no hard-coded separators.
- `#![forbid(unsafe_code)]` in `plugin-host`.
- No new crate is added to the workspace.

## Goals and non-goals

### Goals (MOR-19)

- Parse, validate, and serialise manifests with typed, path-naming errors (P-002).
- Discover plugins from caller-supplied roots, deterministically, without one
  bad plugin stopping startup (P-001).
- Run each plugin on its own named OS thread behind a sequence-numbered request
  protocol (P-003).
- Confine plugin code to the §12 sandbox with a host-implemented `require` (P-003).
- Enforce the §14 budgets with a per-phase limit table; implement the `Load` row (P-012).
- Keep bounded per-plugin diagnostics and expose owned snapshots (P-013).
- Reload one plugin with a fresh Lua state; shut down by joining every thread (P-014).

### Non-goals

| Item | Owner |
|---|---|
| P3 data bridge: session ids, entry tables, `ctx`, `data`, `fs.list` / `fs.stat` / `fs.read`, incremental entry updates | MOR-20 |
| P4 view registry, per-view validation, `matches` scoring, view-choice policy, per-folder session memory | MOR-20 |
| P5 `render` / `update`, `ui.*`, `action.*`, `fmt.*`, view definition → `ViewNode` conversion, action routing — [`.kiro/specs/plugin-render-actions-scrapers/`](../plugin-render-actions-scrapers/design.md) | MOR-21 |
| P6 scrapers: batching, validation, in-memory cache, cancellation, render/update priority over scrape batches — [`.kiro/specs/plugin-render-actions-scrapers/`](../plugin-render-actions-scrapers/design.md) | MOR-21 |
| Templates, primitives, tokens, frame, failure card, diagnostics panel (Iced) | MOR-22, MOR-23, MOR-24 |
| Choosing the plugin roots and wiring the Runtime into the app shell | MOR-25 |
| Shipped plugins `default-explorer`, `notes`, `timeline` | MOR-26 |
| Should items: auto-reload on file change (P-015), persisted view choice (P-007), visible-first scraping (P-011), deprecation warnings (P-016) | Future, not scheduled |

## Slice map

| Slice | Content | Owning story |
|---|---|---|
| P1 | Manifest parser and serialiser, discovery, diagnostics buffers | MOR-19 |
| P2 | Worker thread per plugin, request protocol, sandbox, `require`, budgets, `Load` / `Reload` / `Shutdown` | MOR-19 |
| P3 | Data bridge: session ids, entry tables, `ctx` / `data`, `fs.*`, incremental entry updates — [`.kiro/specs/plugin-data-bridge/`](../plugin-data-bridge/design.md) | MOR-20 |
| P4 | View registry over the kept plugin table, `matches`, view-choice policy, session memory — [`.kiro/specs/plugin-data-bridge/`](../plugin-data-bridge/design.md) | MOR-20 |
| P5 | `render` / `update`, definition → `ViewNode`, action routing, `ui.*` / `action.*` / `fmt.*` — [`.kiro/specs/plugin-render-actions-scrapers/`](../plugin-render-actions-scrapers/design.md) | MOR-21 |
| P6 | Scrapers, worker-side priority scheduling of queued requests — [`.kiro/specs/plugin-render-actions-scrapers/`](../plugin-render-actions-scrapers/design.md) | MOR-21 |

Each later slice adds request payloads, Lua API namespaces, and rows in the budget
table. None of them changes the worker loop, the channel types, `Seq` numbering,
the one-in-flight rule, or the error enum.

## Components and Interfaces

### Modules in `crates/plugin-host/src`

| Module | Responsibility | Public? |
|---|---|---|
| `manifest` | `PluginId`, `Manifest`, `parse_manifest`, `serialize_manifest`, field validators (id, SemVer, api_version, entry syntax) | Types and two functions |
| `discovery` | Scan roots, read `plugin.toml`, check id = directory name, entry containment, duplicate resolution, sort by id | `discover`, `Discovery`, `DiscoveredPlugin` |
| `diagnostics` | `Diagnostic`, `Severity`, ring buffer (200), message cap (4 KiB), store keyed by `PluginId` plus runtime buffer | Types only |
| `runtime` | `Runtime` handle: start, plugin list, send, reload, diagnostics snapshots, shutdown, `Drop` | `Runtime`, `RuntimeConfig`, `PluginInfo`, `LoadStatus`, `ShutdownReport` |
| `worker` | Thread body: drain std channel into local queue, schedule, run one request, panic boundary, status and diagnostic updates | Private |
| `protocol` | `Request`, `Response`, `Reply`, `Seq`, `ScrapeBatch`; private `Envelope` and `RequestClass` | `Request`, `Response`, `Reply`, `Seq`, `ScrapeBatch` |
| `sandbox` | Lua state construction, global stripping, `pcall`/`xpcall` budget wrappers, Rust-side `require` with module-name validation and containment | Private |
| `budget` | Phase → limits table, `BudgetGuard`, instruction hook, breach classification | `Phase`, `BudgetKind` |
| `error` | `RuntimeError` (six variants) | `RuntimeError` |
| `host_api` | `print` redirect, `log.*`, `host.*`; `__test.*` behind the `test-hooks` feature | Private |

### Public API sketch

Signatures only. No `mlua` type appears.

```rust
// manifest
/// The plugin API major version this host accepts (plugin.md §16).
pub const API_MAJOR: &str = "1";

/// A validated plugin id: 1–64 chars of [a-z0-9-]. Obtained only from a parsed manifest.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PluginId(/* private */ String);
impl PluginId { pub fn as_str(&self) -> &str; }
impl std::fmt::Display for PluginId { /* … */ }

/// A validated manifest (plugin.md §5.2). Fields are private; values were checked at parse time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest { /* id, name, version, api_version, entry, description */ }
impl Manifest {
    pub fn id(&self) -> &PluginId;
    pub fn name(&self) -> &str;
    pub fn version(&self) -> &str;          // SemVer 2.0.0 text, as written
    pub fn api_version(&self) -> &str;
    pub fn entry(&self) -> &str;            // '/'-separated relative path, as written
    pub fn entry_path(&self) -> std::path::PathBuf; // built from segments with std::path
    pub fn description(&self) -> Option<&str>;
}

/// A manifest plus one warning per unknown key.
pub struct ParsedManifest { pub manifest: Manifest, pub warnings: Vec<UnknownKey> }
pub struct UnknownKey { pub key: String }

/// Parses manifest text. `path` is used only to name the file in errors.
/// Never panics; returns RuntimeError::Manifest on any rule violation.
pub fn parse_manifest(path: &std::path::Path, text: &str) -> Result<ParsedManifest, RuntimeError>;

/// Formats a manifest as TOML with the six defined fields; omits `description` when None.
pub fn serialize_manifest(manifest: &Manifest) -> String;

// discovery
/// Scans `roots` in order. BLOCKING: performs filesystem calls; never call on the UI thread.
pub fn discover(roots: &[std::path::PathBuf]) -> Discovery;
pub struct Discovery { pub plugins: Vec<DiscoveredPlugin>, pub diagnostics: Vec<Diagnostic> }
pub struct DiscoveredPlugin { pub manifest: Manifest, pub dir: std::path::PathBuf, pub warnings: Vec<UnknownKey> }

// runtime
pub struct RuntimeConfig {
    /// Ordered plugin roots; earlier roots win on duplicate ids.
    pub plugin_roots: Vec<std::path::PathBuf>,
    /// Installs the `__test` Lua table. Exists only with the `test-hooks` feature.
    #[cfg(feature = "test-hooks")]
    pub test_hooks: bool,
    /// Plugin id → injected worker fault (N21). Exists only with `test-hooks`.
    #[cfg(feature = "test-hooks")]
    pub test_faults: std::collections::BTreeMap<String, TestFault>,
}

/// Stream of worker responses for all plugins.
pub type Responses = tokio::sync::mpsc::UnboundedReceiver<Response>;

pub struct Runtime { /* private */ }
impl Runtime {
    /// Discovers, spawns one worker per accepted plugin in id order, sends Load to each,
    /// and returns once every plugin is Loaded or Failed. BLOCKING; never on the UI thread.
    pub fn start(config: RuntimeConfig) -> (Runtime, Responses);
    /// Known plugins sorted by id, with their load status.
    pub fn plugins(&self) -> Vec<PluginInfo>;
    /// Assigns the next Seq for `plugin` and queues `request`. Non-blocking.
    pub fn send(&mut self, plugin: &PluginId, request: Request) -> Result<Seq, RuntimeError>;
    /// Same as `send(plugin, Request::Reload)`, plus worker respawn after a panic (A-17).
    pub fn reload(&mut self, plugin: &PluginId) -> Result<Seq, RuntimeError>;
    /// Owned snapshot of one plugin's diagnostics, oldest first.
    pub fn diagnostics(&self, plugin: &PluginId) -> Result<Vec<Diagnostic>, RuntimeError>;
    /// Owned snapshot of diagnostics not attributable to a valid plugin id.
    pub fn runtime_diagnostics(&self) -> Vec<Diagnostic>;
    /// Number of worker threads not yet joined.
    pub fn live_workers(&self) -> usize;
    /// Sends Shutdown to every live worker, then joins all. BLOCKING (bound in "Budgets").
    pub fn shutdown(self) -> ShutdownReport;
}
impl Drop for Runtime { /* performs the same shutdown if not already done */ }

pub struct PluginInfo { pub id: PluginId, pub manifest: Manifest, pub dir: std::path::PathBuf, pub status: LoadStatus }
pub enum LoadStatus { Loading, Loaded, Failed { reason: String }, Stopped }
pub struct ShutdownReport { pub joins: Vec<JoinRecord>, pub live_workers: usize }
pub struct JoinRecord { pub plugin: PluginId, pub outcome: JoinOutcome }
pub enum JoinOutcome { Clean, Panicked { message: String } }

// protocol
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Seq(/* private */ u64);
impl Seq { pub fn get(self) -> u64; }

/// The request set of plugin.md §13. Payloads of the unit variants are added by MOR-20/21.
pub enum Request { Load, Matches, Init, Render, Update, Scrape(ScrapeBatch), Reload, Shutdown }
/// Scrape batch payload; contents defined by MOR-21.
pub struct ScrapeBatch { /* private */ }
impl ScrapeBatch { pub fn empty() -> ScrapeBatch; }

pub struct Response { pub plugin: PluginId, pub seq: Seq, pub result: Result<Reply, RuntimeError> }
#[non_exhaustive]
pub enum Reply { Loaded, Reloaded, Stopped }

// budget
pub enum Phase { Load, Matches, Init, Render, Update, ScrapeWants, ScrapeRun }
pub enum BudgetKind { Instructions, WallClock, Memory }

// diagnostics
pub enum Severity { Info, Warning, Error }
pub struct Diagnostic { /* see Data Models */ }

// error
pub enum RuntimeError { /* six variants, see Error Handling */ }
```

`Phase` has separate `ScrapeWants` and `ScrapeRun` values because the requirements
glossary lists `scrape.wants` and `scrape.run` as two phases and R10.3 asks for one
value per glossary phase; §14 also gives them different limits.

`PluginId` has no public constructor. The caller gets ids from `plugins()`. Id
validation is a crate-private function, tested by unit tests inside `manifest`.

## Data Models

### Shared state

```rust
struct Shared {
    status: Mutex<BTreeMap<PluginId, LoadStatus>>,
    status_changed: Condvar,
    diagnostics: Mutex<DiagnosticStore>,
}

struct DiagnosticStore {
    per_plugin: BTreeMap<PluginId, Ring>,   // one per known plugin
    runtime: Ring,                          // Runtime_Diagnostics
}

struct Ring { items: VecDeque<Diagnostic> } // capacity 200; push_back, pop_front when full
```

Locks are held only by host code for short, non-reentrant sections. A poisoned
lock is recovered with `PoisonError::into_inner`, never unwrapped, because the
data (a status map and ring buffers) stays consistent at every await-free step.

Every change to `status` is followed by `status_changed.notify_all()`. Besides
the per-request handling in the worker loop, the worker's `ExitGuard` notifies
on every thread exit (see "Worker exit guard").

### Diagnostic

```rust
pub struct Diagnostic {
    pub time: std::time::SystemTime,
    pub plugin: Option<PluginId>,     // None for Runtime_Diagnostics
    pub view: Option<String>,         // None in MOR-19; set by MOR-20/21
    pub phase: Option<Phase>,         // None for discovery events
    pub severity: Severity,           // A-12
    pub message: String,              // ≤ 4 KiB, cut at a char boundary (A-13)
    pub truncated: bool,
    pub traceback: Option<String>,    // ≤ 4 KiB, same rule
}
```

### Worker-side types

```rust
struct Envelope { seq: Seq, request: Request }

enum RequestClass { Interactive, Background, Control }
// Interactive: Matches, Init, Render, Update
// Background:  Scrape(batch)
// Control:     Load, Reload, Shutdown

struct Queued { arrival: u64, class: RequestClass, envelope: Envelope }

struct WorkerState {
    lua: Option<mlua::Lua>,              // None before Load, after a failed Load, after Shutdown
    plugin_table: Option<mlua::RegistryKey>,
    current_phase: Cell<Option<Phase>>,  // read by print/log to tag diagnostics
}
```

`mlua::Lua` and `RegistryKey` exist only inside `worker` and `sandbox`, on the
worker thread.

### Budget limits

```rust
struct PhaseLimits { instructions: Option<u64>, wall_clock: Option<Duration> }

/// One row per enabled phase. MOR-19 defines only Load; MOR-20/21 add rows.
const PHASE_LIMITS: &[(Phase, PhaseLimits)] = &[
    (Phase::Load, PhaseLimits { instructions: Some(10_000_000), wall_clock: Some(Duration::from_millis(250)) }),
];

const MEMORY_LIMIT_BYTES: usize = 64 * 1024 * 1024;
const HOOK_INTERVAL: u32 = 10_000;
```

A request whose phase has no row is not executed; it is answered with
`RuntimeError::Protocol`. This makes "add the row" the visible step for later
stories (R9.4).

### Plugin status transitions

```mermaid
stateDiagram-v2
    [*] --> Loading: worker spawned, Load sent
    Loading --> Loaded: entry returned a table
    Loading --> Failed: Load error / budget / panic / spawn error
    Loaded --> Loading: Reload
    Failed --> Loading: Reload (respawn worker if it panicked, A-17)
    Loaded --> Stopped: Shutdown
    Failed --> Stopped: Shutdown (live worker)
    Loaded --> Failed: worker panic
    Stopped --> [*]
```

`Loading` is a transient status visible only while a `Load` or `Reload` is in
flight. When `Runtime::start` returns, no plugin is `Loading` (R4.10).

## Plugin lifecycle

1. **Discover** (`discovery`, caller's thread, blocking). For each root in order:
   read the directory, take each immediate subdirectory that contains `plugin.toml`
   (directories reached through a symlink are followed), read the file, parse it,
   check `id` = directory name, check entry containment. Record diagnostics for
   missing roots, unreadable paths, and rejected manifests.
2. **Resolve duplicates and sort.** Keep the first candidate per id in root order;
   record a duplicate-id runtime diagnostic naming both `plugin.toml` paths. Sort
   the accepted plugins by id in ascending byte order.
3. **Register.** Create a diagnostics ring for each accepted plugin and copy its
   unknown-key warnings into it as warning diagnostics (R4.6).
4. **Spawn** one worker per plugin in id order with
   `std::thread::Builder::new().name(id)`. A spawn error marks that plugin
   `Failed` with a diagnostic; the rest continue.
5. **Load** in id order: assign `Seq` 1, send `Load`. The worker builds a fresh
   sandbox, re-checks entry containment, reads the entry script, runs it as a
   text chunk under the `Load` budget, and requires a table result. The table is
   kept as an `mlua::RegistryKey`. Nothing is serialised (R6.2).
6. **Wait.** `Runtime::start` waits on `status_changed` until no plugin is
   `Loading`, then returns. Loads run in parallel on their own threads, so the
   wait is bounded by the slowest load. A worker that dies before answering its
   `Load` still ends the wait, through its `ExitGuard` (N21).
7. **Serve.** The caller sends requests; responses arrive on `Responses`.
8. **Reload** replaces the Lua state; **Shutdown** ends the thread.

```mermaid
sequenceDiagram
    participant C as Caller
    participant R as Runtime
    participant W as Worker (per plugin)
    participant L as mlua::Lua (on W)
    C->>R: start(config)
    R->>R: discover, resolve duplicates, sort by id
    loop each plugin in id order
        R->>W: spawn thread named <id>
        R->>W: Envelope{seq 1, Load}
    end
    W->>L: new sandbox, run entry (Load budget)
    L-->>W: plugin table
    W->>W: keep RegistryKey; status = Loaded
    W-->>R: status_changed (Condvar, also notified by ExitGuard on any thread exit)
    W-->>C: Response{id, seq 1, Ok(Loaded)}
    R-->>C: (Runtime, Responses)
    C->>R: reload(id)
    R->>W: Envelope{seq n, Reload}
    W->>L: drop state, new sandbox, run entry
    W-->>C: Response{id, seq n, Ok(Reloaded)}
    C->>R: shutdown()
    R->>W: Shutdown (all workers first)
    W-->>C: Response{id, seq m, Ok(Stopped)}
    W->>L: drop state, thread exits
    R->>W: join (all)
    R-->>C: ShutdownReport{live_workers: 0}
```

**Where MOR-20 attaches.** After a successful `Load`, MOR-20's view registry runs
on the same worker: it reads `views` from the kept plugin table, validates each
view (`id`, `title`, `icon`, `matches`), and registers it. MOR-19 performs none of
this (R6.3); any table result counts as loaded.

The worker updates the status table and diagnostics **before** sending the
response, so a caller that has received a response always sees a consistent
`plugins()` and `diagnostics()`.

## Manifest

The `plugin.md` §5.2 example:

```toml
id = "notes"                 # must equal the directory name; [a-z0-9-], ≤ 64 chars
name = "Notes"
version = "0.1.0"            # semantic version
api_version = "1"            # major must equal the host's API major
entry = "init.lua"           # relative path inside the plugin directory
description = "Markdown notes as cards, grouped by tag"
```

### Parsing

`parse_manifest` parses the text into a `toml::Table` and then extracts fields by
hand. It does not use a derive-based parser with `deny_unknown_fields`, because unknown
keys must produce warnings, not failures, and each error must name its field.

| Field | Rule | Error reason names |
|---|---|---|
| (text) | Valid TOML | "invalid TOML", the `toml` error message, and line:column computed from the error span |
| `id` | Required string; 1–64 chars; only `a-z`, `0-9`, `-` | the value and the broken rule (empty, too long, bad char) |
| `name` | Required string; non-empty (A-1) | `name` |
| `version` | Required string; SemVer 2.0.0 (A-2) | the value |
| `api_version` | Required string; ASCII digits, no leading zero (A-3); equals `API_MAJOR` | the value; on mismatch both the declared major and `API_MAJOR` |
| `entry` | Required string; relative, safe (A-4, below) | the value |
| `description` | Optional string | `description` if present and not a string |
| any other key | Accepted | one `UnknownKey` warning per key, sorted by key |

A missing required field or a non-string value yields a reason naming the field
(R2.4). All checks return errors; none panic (R2.14).

The TOML error reason contains the parser's message and line/column, not the
source snippet that `toml`'s `Display` prints, so manifest text is not copied
into diagnostics (R11.8).

**SemVer.** R15.1 lists no `semver` crate, so `manifest` contains a small
validator for the SemVer 2.0.0 grammar: `MAJOR.MINOR.PATCH` with numeric parts
without leading zeros, optional `-` pre-release of dot-separated non-empty
identifiers over `[0-9A-Za-z-]` (numeric identifiers without leading zeros), and
optional `+` build metadata of dot-separated non-empty identifiers over
`[0-9A-Za-z-]`. The version text is stored as written.

### Entry containment (A-4)

Two stages:

1. **Syntax, in the parser (R2.11).** `entry` is a `/`-separated relative path.
   Rejected: empty; leading `/`; any `\`; a drive prefix (`X:` or any `:`); any
   empty, `.` or `..` segment. After building the native path from the segments
   with `PathBuf::push`, the parser also asserts that every `Path::components()`
   item is `Component::Normal` and `is_absolute()` is false. Rejecting `\` and `:`
   keeps one manifest meaning the same file on Linux and Windows (flagged in
   Decisions as a refinement of A-4).
2. **Resolution, in discovery (R2.12).** `canonicalize(plugin_dir)` and
   `canonicalize(plugin_dir.join(entry_path))`. Accept only if both succeed, the
   target's metadata says regular file, and the canonical target
   `starts_with` the canonical directory. `canonicalize` follows symlinks and
   Windows junctions / reparse points and returns `\\?\` verbatim paths on
   Windows; comparing two canonical forms with `Path::starts_with` is
   component-wise and correct on both platforms. A target that cannot be
   canonicalised is refused.

The worker repeats stage 2 at every `Load` and `Reload`, because files can change
between discovery and loading. At load time stage 2 also compares the canonical
relative path with the `entry` segments byte-for-byte and refuses a letter-case
mismatch with `RuntimeError::Load` (A-20, R6.10; see "Letter case (A-20)" under
restricted `require`; N22).

### Serialisation

`serialize_manifest` writes the fields in the order `id`, `name`, `version`,
`api_version`, `entry`, `description`, one `key = value` line each, with each value
formatted by `toml::Value::String(..).to_string()` so quoting and escaping come
from the `toml` crate. `description` is omitted when `None`. The function is
infallible. Its output parses back to an equal `Manifest` with no warnings (R3).

## Module shape

What the entry script returns, per `plugin.md` §6. **MOR-19 only requires that the
result is a Lua table** and keeps it whole; the fields below are consumed by later
stories.

| Field | Required | Consumed by |
|---|---|---|
| `views` | yes | MOR-20 view registry (P4) |
| view `id`, `title`, `icon` | yes | MOR-20 |
| view `matches(ctx)` | yes | MOR-20 (P4) |
| view `init(ctx)` | yes | MOR-20 |
| view `render(state, data)` | yes | MOR-21 (P5) |
| view `update(state, action, data)` | no | MOR-21 (P5) |
| view `scrape = { version, fields, wants, run }` | no | MOR-21 (P6) |

```lua
-- shape only; see plugin.md §6 for the full example
local cards = { id = "cards", title = "Notes", icon = "note",
                matches = function(ctx) ... end,
                init = function(ctx) ... end,
                render = function(state, data) ... end }
return { views = { cards } }
```

Functions stay in the Lua state as registry references; nothing about them is
serialised (§6, D11).

## Runtime and threading

### Channels and sequence numbers

- **Requests:** one `std::sync::mpsc::Sender<Envelope>` per worker, held by the
  Runtime. `send` never blocks.
- **Responses:** one `tokio::sync::mpsc::UnboundedSender<Response>` cloned into
  every worker; the caller owns the single `UnboundedReceiver` (`Responses`).
  Unbounded, so a worker never blocks on a slow consumer and shutdown cannot
  deadlock on a full channel. Its size is bounded by one response per request.
  `UnboundedSender::send` needs no Tokio runtime; the caller can use
  `recv().await` in async code or `blocking_recv()` from a plain thread.
- **Seq:** each plugin has a `u64` counter in the Runtime, starting at 1, assigned
  in `send`. It is strictly increasing per plugin and survives worker respawn
  (A-17), so Seqs never repeat for a plugin (R5.7).
- **Responses:** every request that reaches a worker gets exactly one `Response`
  carrying the plugin id and the request's `Seq` (R5.8). If the caller has dropped
  `Responses`, the worker ignores the send error.

### Request kinds

| Request | Class | MOR-19 behaviour |
|---|---|---|
| `Load` | Control | Fresh sandbox, run entry, keep table. If a state is already loaded: `Protocol`, state kept (A-10) |
| `Matches` | Interactive | `Protocol("Matches is not supported yet")` (A-8) |
| `Init` | Interactive | `Protocol(...)` (A-8) |
| `Render` | Interactive | `Protocol(...)` (A-8) |
| `Update` | Interactive | `Protocol(...)` (A-8) |
| `Scrape(batch)` | Background | `Protocol(...)` (A-8) |
| `Reload` | Control | Drop state, fresh sandbox, run entry (Requirement 13) |
| `Shutdown` | Control | Send `Ok(Stopped)`, drop state, exit thread |

Unsupported requests run no Lua and leave the worker ready for the next request (R5.6).

### Worker loop

```text
loop:
  if local queue is empty: block on rx.recv(); on Disconnected → drop state, exit
  move every rx.try_recv() item into the local queue (tag class, arrival index)
  pick next item (MOR-19: lowest arrival index)
  if shutting_down flag is set and item is not Shutdown:
      reply Protocol("runtime is shutting down") without running Lua; continue
  result = catch_unwind(AssertUnwindSafe(|| handle(&mut state, item)))
  on Ok(response):  update status + diagnostics, send response; exit if it was Shutdown
  on Err(panic):    see Review note 2
```

One request is in flight per plugin: the worker handles one item to completion,
including sending its response, before picking the next (R5.9). Workers are
named after their plugin id (A-7), which also makes panic messages attributable.

A request sent to a plugin whose worker has exited (after `Shutdown`, or a dead
thread) is detected in `send` either by the status (`Stopped`, or `Failed` with
the handle finished) or by the `SendError`, and returns
`RuntimeError::Protocol { plugin, message: "worker is not running" }` without
blocking or panicking (R5.12). The only exception is `Reload` after a panic (A-17).

### Review note 1: queue ordering

The worker drains the `std::sync::mpsc` receiver into a local `VecDeque<Queued>`,
tagging each item with its `RequestClass` (Interactive: `Matches` / `Init` /
`Render` / `Update`; Background: `Scrape`; Control: `Load` / `Reload` /
`Shutdown`) and an arrival index.

- **MOR-19:** the scheduler always picks the lowest arrival index, whatever the
  class. That is exactly the send-order rule of R5.9.
- **P6 (MOR-21):** the scheduler changes to: `Shutdown` ahead of everything;
  otherwise the oldest Interactive or Control item; Background (scrape batches)
  only when no Interactive or Control item is queued. This is a worker-side
  scheduling change only. The `Request` / `Response` types, `Seq` numbering, the
  one-in-flight rule, and the channels stay as they are.

**P6 supersedes R5.9's FIFO rule.** MOR-21 amends R5.9 in the same change that
introduces priority scheduling; the maintainer approved the amendment on
2026-11-27. Callers must not assume that responses across classes arrive in send
order after P6; within a class the order stays FIFO, and every response still
carries its `Seq`.

### Review note 2: panic injection and the panic boundary

A Lua error is not a Rust panic. To test R5.11 the runtime needs a real Rust
panic on a worker thread.

**Mechanism.** A cargo feature `test-hooks` on `plugin-host`, off by default. When
the feature is on **and** `RuntimeConfig::test_hooks` is `true`, the sandbox
installs a `__test` table with:

- `__test.panic()` — a Rust function that calls `panic!("test-hooks panic")`.
- `__test.thread_name()` — returns `std::thread::current().name()`, used to
  observe A-7 and R5.10.

**How the feature is enabled for tests:** `plugin-host` declares a dev-dependency
on itself, `plugin-host = { path = ".", features = ["test-hooks"] }`. Integration
tests under `tests/` link the library as an external crate and cannot see
`#[cfg(test)]` items, so a feature is required. A self dev-dependency is chosen
over `required-features` on the test target because `required-features` makes
`cargo test --workspace` silently skip that target unless the feature is passed,
and the panic test must run under the plain quality gate (R17). With Cargo's
feature resolver 2, dev-dependency features are not enabled for normal builds, so
`cargo build` and `cargo run` of the app never contain `__test`. The runtime flag
is a second gate inside test builds.

**Making the panic reach the worker.** mlua 0.12.2's `LuaOptions::catch_rust_panics`
defaults to `true`; in that mode `pcall` / `xpcall` are left unmodified, so plugin
code could swallow a Rust panic raised inside a callback. The worker therefore
creates every state with `LuaOptions::new().catch_rust_panics(false)`. mlua then
wraps `pcall` / `xpcall` so that a panic is resumed as a Rust panic when it reaches
the Rust side, which guarantees it propagates to the worker.

**Boundary.** The worker wraps each request's handling in
`std::panic::catch_unwind(AssertUnwindSafe(..))`. `AssertUnwindSafe` is sound here
because the worker discards the Lua state after a panic and never observes it
again. On a caught panic the worker:

1. sends a `Response` for the in-flight `Seq` with
   `RuntimeError::Protocol { plugin, message: "worker panicked: <payload>" }`;
2. records an error diagnostic (phase = the phase in flight) with the payload text;
3. sets the status to `Failed { reason }`;
4. drops the Lua state (inside a second `catch_unwind`, so a panicking drop
   cannot escape) and exits the thread.

`Protocol` is used because a Rust panic is a host fault, not a plugin script
error (`Load`) or a budget breach. A panic outside the per-request boundary (a bug
in the loop itself, or while building the sandbox) ends the thread without a
response. The worker's `ExitGuard` then marks the plugin `Failed`, records a
diagnostic, and wakes `Runtime::start` (see "Worker exit guard"); the panic
payload itself surfaces later, when `reload` (A-17) or `shutdown` joins the
handle and `join` returns `Err`. Other workers are separate threads with
separate states and keep answering.

**A-17.** `reload` on a plugin whose worker has finished after a panic joins the
old handle (recording the outcome as a diagnostic), spawns a new worker with the
same name, and sends it `Reload` with the next `Seq`. A fresh worker treats
`Reload` as "build a sandbox and run the entry script".

**Observation in tests.** Fixture `panic` has an entry script that calls
`pcall(__test.panic)` and then returns a table. If `pcall` could swallow the
panic, the load would succeed. The test asserts: the `Load` response for that
plugin has the matching `Seq` and `RuntimeError::Protocol`; a panic diagnostic is
in its buffer; its status is `Failed`; a second plugin still answers `Reload`
with `Ok(Reloaded)`; after the test (working on a temp copy of the fixture)
replaces `init.lua` with a non-panicking script, `reload` of the panicked plugin
spawns a new worker and answers `Ok(Reloaded)` (A-17); and `shutdown()` reports
every join with `live_workers == 0`.

### Worker exit guard

The per-request `catch_unwind` is not the only way a worker can end. A panic
outside it, an early return, or a disconnected request channel can end the thread
before its `Load` completes. Without a further mechanism the status would stay
`Loading`, and `Runtime::start`, which waits on `status_changed` and never joins
while waiting, would wait forever.

The first statement of the worker closure creates
`ExitGuard { plugin, shared }`. It is the outermost scope of the thread, so its
`Drop` runs on every exit path: unwinding from a panic anywhere in the thread,
and normal return. `ExitGuard::drop`:

1. locks `shared.status` with `lock().unwrap_or_else(PoisonError::into_inner)`,
   with no `unwrap` or `expect`; if the plugin's status is not `Failed` or
   `Stopped`, sets `Failed { reason }`, where the reason is "worker panicked
   outside the request boundary" when `std::thread::panicking()` is true (the
   payload is not available in `Drop`) and "worker exited unexpectedly"
   otherwise; then drops the status guard;
2. if it set `Failed`, records an error diagnostic with that reason under
   `shared.diagnostics`, locked the same poison-tolerant way and not while the
   status lock is held;
3. always calls `status_changed.notify_all()` with no lock held, even when the
   status was already terminal.

Notifying after unlocking avoids waking `start` only to block on the status
mutex. Correctness does not depend on it, since `start` re-checks the status in
a loop.

`Drop` must not panic: it only locks, compares, inserts, and notifies.

If `std::thread::Builder::spawn` returns `Err` in `start`, no guard exists, so
`start` itself marks the plugin `Failed` with the spawn error and records a
diagnostic before it begins waiting.

As a result `start` cannot hang on a dead worker. Its remaining bound is the
slowest `Load` (the 250 ms `Load` budget plus hook slack) plus blocking source
reads, which are outside every budget; protection against slow or hung plugin
roots is deferred to MOR-25 (N23).

**Test mechanism (extends N4).** With the `test-hooks` feature, `RuntimeConfig`
gains `test_faults: BTreeMap<String, TestFault>` (plugin id → fault; the field
exists only with the feature) and

```rust
#[cfg(feature = "test-hooks")]
pub enum TestFault { PanicBeforeLoop, ExitBeforeLoop }
```

The worker checks `test_faults` right after creating the guard, before the
request loop. `PanicBeforeLoop` calls `panic!` outside the per-request
`catch_unwind`; `ExitBeforeLoop` returns without answering `Load`. Neither
touches Lua.

**Test** (in `tests/panic.rs`). Three temp copies of `valid` under three ids, two
of them faulted (one per `TestFault`). `Runtime::start` runs on a helper thread
that sends its result over a std channel; the test waits with
`recv_timeout(Duration::from_secs(10))`, so a regression fails instead of hanging
the suite. The test asserts that:

- `start` returned;
- both faulted plugins are `Failed`, each with an error diagnostic naming the reason;
- the unfaulted plugin is `Loaded` and answers `Reload`;
- the faulted plugins' `Load` Seq gets no response (the worker died before
  replying), and a later `send` to them returns `Protocol` (R5.12);
- `shutdown()` reports a join record per worker (`PanicBeforeLoop` →
  `JoinOutcome::Panicked`) and `live_workers == 0`.

Traces: R4.10, R5.11, R14.5, R16.8.

## Sandbox

`plugin.md` §12:

| Lua library | Available |
|---|---|
| base | Yes, without `dofile`, `loadfile`, and `load` |
| `string`, `table`, `math`, `utf8` | Yes |
| `require` | Only modules inside the plugin directory: `require("views.cards")` → `views/cards.lua`. No `..`, no absolute paths, no C modules |
| `io`, `os`, `debug`, `package.loadlib` | No |
| `coroutine` | No in v1. Budgets are enforced by an instruction hook, and keeping one thread of execution per call keeps that enforcement simple to verify |

### Review note 3: package lockdown

Verified mlua 0.12.2 behaviour that drives this design:

- `Lua::new_with(libs, options)` always opens the base library (`luaL_requiref`
  of `luaopen_base`) regardless of the `StdLib` flags, so `dofile`, `loadfile`,
  and `load` must be removed by hand.
- Safe mode refuses `StdLib::DEBUG`.
- With `PACKAGE` loaded, mlua's C-module lockdown replaces `package.loadlib` with
  an erroring function, replaces searcher 3 (C) and removes searcher 4
  (all-in-one), but keeps searcher 1 (`package.preload`) and searcher 2 (Lua files
  over `package.path`). Searcher 2 can read any file reachable through
  `package.path`, so the stock package library is **not** sufficient.

**Construction**, on the worker thread:

1. `Lua::new_with(StdLib::STRING | StdLib::TABLE | StdLib::MATH | StdLib::UTF8,
   LuaOptions::new().catch_rust_panics(false))`. No `PACKAGE`, `COROUTINE`, `IO`,
   `OS`, or `DEBUG`.
2. `set_memory_limit(64 MiB)`.
3. Remove from `_G`: `dofile`, `loadfile`, `load`, `collectgarbage`, `rawset`,
   `rawget`, `warn`. Remove `string.dump`.
4. Install `pcall` / `xpcall` budget wrappers around mlua's wrapped versions
   (see "Budgets").
5. Install `print`, `log`, `host` (`host_api`), `require` (below), and, when
   enabled, `__test`.

As a result no `package` table exists, so there is no `package.path`,
`package.cpath`, `package.searchers`, `package.preload`, or `package.loadlib`.

**Why remove `string.dump`, `collectgarbage`, `rawset`, `rawget`, and `warn`.**
`string.dump` produces bytecode; with `load` gone it has no consumer, and removing
it leaves the sandbox with no bytecode path at all. `collectgarbage("stop")` lets
a plugin disable its own collector so garbage accumulates until the 64 MiB limit
fails unrelated calls, and `"step"` / `"incremental"` / `"generational"` let it
change collector cost in ways the budget table does not model. The host owns GC
policy. `rawset`/`rawget` skip the metatables that lock `host` and `log`, so a
plugin could add keys the lockdown is meant to prevent; the host never reads them
back, but the guarantee is cheaper to keep than to explain. Lua 5.4's
`luaopen_base` also registers `warn`; with no warning callback it is a no-op
today, but it would become an output channel outside the diagnostic design if a
later slice wired warnings in. These removals go beyond §12's list.
requirements.md now carries them as A-18 (R7.7); `plugin.md` §12 still needs the
amendment (N7).

### Restricted `require` (Requirement 8)

`require` is a Rust function registered as a global. For `require(name)`:

1. **Validate the name (A-11).** Split on `.`. Every segment must be non-empty and
   consist only of `A-Z a-z 0-9 _ -`. This alone rejects `..`, `/`, `\`, `:`,
   absolute paths, and drive prefixes. Failure → catchable Lua error naming the
   module (R8.2, R8.3).
2. **Cache lookup.** A per-state loaded table kept in the Lua registry (not in
   `_G`, so plugin code cannot tamper with it). If present, return the cached
   value without running the file again (R8.7). If the module is marked
   "loading", raise a catchable "cyclic require" error naming it.
3. **Map.** Push each segment onto the plugin directory with `PathBuf::push`,
   appending `.lua` to the last: `views.cards` → `<plugin_dir>/views/cards.lua`
   (R8.1). No separator is written by hand.
4. **Contain.** `canonicalize` the target and compare with the canonical plugin
   directory using `Path::starts_with`; require a regular file. A missing file →
   "module not found" error naming the module (R8.6). A target outside →
   error naming the module (R8.4). A non-regular file (directory, device, such as
   Windows `con.lua`) → error naming the module.

   **Letter case (A-20).** After canonicalising, `strip_prefix` the canonical
   plugin directory from the canonical target and compare the remaining
   components byte-for-byte with the components built from the Module_Name
   segments (with `.lua` on the last). On Windows `std::fs::canonicalize` uses
   `GetFinalPathNameByHandleW`, which returns names as stored on disk, so
   `require("Views.Cards")` resolving to `views\cards.lua` is refused with a
   catchable error naming the Module_Name and the on-disk spelling (R8.10). On
   case-sensitive file systems (the Linux default) a wrong spelling finds no
   file, so the result is the missing-module error (R8.6) or a missing entry
   (rejected by Discovery under R2.12; if it goes missing after Discovery, the
   `Load` fails with `RuntimeError::Load` under R6.4). On case-insensitive file
   systems the lookup succeeds and the check compares the canonical names with
   the requested ones. On Windows `canonicalize` returns the stored names, so
   the mismatch is caught. Residual gap: Linux directories with per-directory
   casefolding (ext4 or f2fs `chattr +F`) are case-insensitive, but
   `canonicalize` there is expected to keep the requested spelling (`realpath`
   resolves each component with `lstat`/`readlink` and does not read directory
   entries); this is not verified on a casefolded directory, so the gap is
   accepted for v1. The check therefore cannot see the mismatch there (macOS is
   not a target). The cache is keyed by the validated Module_Name; with A-20
   only the exact spelling loads, so one file is never cached under two names. The same
   comparison applies to `entry` at load time (stage-2 containment, "Entry
   containment"), so `entry = "Init.lua"` is refused on Windows when the file is
   `init.lua` (A-20: R6.10 for `entry`, R8.10 for modules; N22).
5. **Read** the bytes on the worker thread, refusing files larger than 1 MiB
   (A-19, R8.9, N13; the read happens outside Lua's memory accounting).
6. **Load** with `lua.load(bytes).set_name("@<relative path>").set_mode(ChunkMode::Text)`
   in the plugin's global environment. Text mode rejects precompiled bytecode.
   The chunk receives the module name as its only argument; no path crosses into
   Lua (consistent with D6).
7. **Run** the chunk inside the current call, so the call's budget applies to
   module code (R8.8). Cache the result (`true` when it returns `nil`).

A C module name such as `require("lfs")` or `require("socket.core")` is a valid
name syntactically, maps to `lfs.lua` / `socket/core.lua`, and fails with
"module not found"; no native loader exists in the sandbox (R8.5).

The entry script is loaded with the same steps 4–6 (`@<entry>` chunk name, text mode).
Chunk names are plugin-relative, so tracebacks carry no absolute paths.

### Host API in MOR-19 (`host_api`)

- `print(...)`: each argument through Lua's `tostring`, joined with `\t`, recorded
  as an info diagnostic in the plugin's buffer (R7.5, R11.4). Nothing is written to stdout.
- `log.info(msg)`, `log.warn(msg)`, `log.error(msg)`: `tostring(msg)` recorded with
  severity info / warning / error (R11.3).
- `host.api_version = "1"`, `host.platform = "linux" | "windows"` (from `cfg!`),
  with `std::env::consts::OS` as the value on other targets (R12.1).
- `log` and `host` are tables with a locked metatable (`__metatable` set):
  `__index` for a missing key raises a catchable error naming it
  (`"host.foo is not defined"`), and `__newindex` raises an error naming the
  field (R12.2, R12.3). `rawset` can still add keys to these tables, which only
  affects the plugin itself, because the Runtime never reads `host` values back.
- Diagnostics from `print` / `log` carry the worker's current phase, so output
  during the entry script is tagged `Load` (A-15, R12.4).
- All identifiers are snake_case (R12.5).

## Budgets

`plugin.md` §14:

| Limit | Default | On breach |
|---|---|---|
| `matches` | 1 M instructions, 10 ms | Scores 0 |
| `init`, `render`, `update` | 50 ms wall clock | View instance fails (`view.md` §5.2) |
| `scrape.run` per entry | 20 ms wall clock, 4 MiB read in total | That entry gets no fields |
| `fs.read` per call | 1 MiB | `TooLarge` |
| `fs.*` call duration | 2 s | `Timeout` |
| Lua memory per plugin | 64 MiB (`Lua::set_memory_limit`) | Current call fails; diagnostic |
| View definition | 5,000 nodes, depth 32, 4 KiB per text | Definition rejected |
| Action payload | 4 KiB | Action dropped |
| Scraped entries per location | 5,000 | Remaining entries stay unscraped; status bar says so |

Time is checked by an instruction-count hook every 10,000 instructions, which
also reads the wall clock. Every breach is a diagnostic, never a crash.

**Addition A-9 (needs `plugin.md` §14 review):**

| Limit | Default | On breach |
|---|---|---|
| `Load` (entry script and the modules it requires) | 10 M instructions, 250 ms wall clock; memory = the 64 MiB state limit | `RuntimeError::Budget { phase: Load }`, error diagnostic, plugin `Failed` |

Rationale: an entry script builds tables and closures; 10 M instructions is two
orders of magnitude above what such a script executes and still ends a runaway
loop within tens of milliseconds on current hardware. 250 ms leaves room for
reading several modules from a cold disk. Loads happen only at startup and on
reload, run in parallel across plugins, and `Runtime::start` waits for all of
them, so this value is also the bound on how long plugin loading can delay
startup (plus file I/O).

### Mechanism

- **State-wide memory:** `set_memory_limit(MEMORY_LIMIT_BYTES)` once per state.
  An allocation over the limit makes Lua raise a memory error; mlua surfaces it as
  `mlua::Error::MemoryError`.
- **Per-call guard:** `BudgetGuard::enter(lua, phase)` looks up
  `PHASE_LIMITS` for the phase, resets the instruction counter and start
  `Instant` to zero/now (R9.3), and calls
  `lua.set_hook(HookTriggers::new().every_nth_instruction(HOOK_INTERVAL), cb)`.
  Dropping the guard calls `remove_hook`, so an idle worker has no hook and
  consumes no budget (R9.8).
- **Hook callback:** adds 10,000 to the count; if the count exceeds the
  instruction limit or `Instant::now()` exceeds the deadline, it sets the guard's
  sticky `tripped: Option<BudgetKind>` and returns
  `Err(mlua::Error::external(BudgetExceeded { kind }))` (R9.1, R9.5). Once
  tripped, every later hook firing returns the same error. Instruction limits are
  effectively rounded up to a multiple of 10,000.
- **`pcall` / `xpcall` cannot absorb a breach.** In this sandbox the only Lua
  constructs that catch errors are `pcall` and `xpcall` (coroutines are absent).
  Both are replaced with thin wrappers around mlua's versions. After the inner
  call returns, the wrapper asks the guard whether it has tripped; if so it
  re-raises the budget error instead of returning. The wrapper also classifies a
  caught Lua memory error ("not enough memory" from Lua, or mlua's memory error)
  as a memory breach and trips the guard with `BudgetKind::Memory` (R9.6). A
  plugin that raises that exact string itself only fails its own call.
- **Classification** after the call: if the guard tripped, the result is
  `RuntimeError::Budget { plugin, phase, kind }` whatever error shape came back.
  Otherwise the worker walks the `mlua::Error` chain (`CallbackError` causes
  included, since `require` runs module code inside a Rust callback):
  `MemoryError` → `Budget { kind: Memory }`; `SyntaxError` / `RuntimeError` →
  `Load { message }` with the traceback where one exists.
- **After a breach:** the worker records an error diagnostic naming the phase and
  the limit (R9.7). For `Load` and `Reload`, the plugin becomes `Failed` and its
  state is dropped, since no plugin table exists. For later phases (MOR-20/21) the
  state stays usable when the breach was instructions or wall clock; after a
  memory breach the state is kept and the next call runs under the same limit.
- **Not interrupted:** time spent blocked inside a host function (reading a
  module file in MOR-19; `fs.*` in MOR-20) is not interrupted. The breach is
  detected at the next hook firing after the function returns.

### Review note 4: shutdown latency

`Runtime::shutdown` first sets every worker's `shutting_down` flag and sends
`Shutdown` to every live worker, and only then joins them. Workers stop in
parallel, so the total is roughly the **maximum** over workers, not the sum.

Per worker, the time to exit is the remaining time of the call in flight (if any)
plus the hook granularity. Queued non-`Shutdown` requests ahead of `Shutdown` are
answered with `Protocol("runtime is shutting down")` without running Lua, so they
add only channel overhead. A running call is not interrupted (R14.3); its budget
bounds it:

- **MOR-19:** worst case ≈ the `Load` wall-clock budget (250 ms) + hook slack
  (≤ 10,000 instructions) + any in-progress module file read (≤ 1 MiB).
- **From MOR-20 on:** a blocking `fs.*` call can run up to its 2 s timeout before
  the hook sees the expired deadline, so worst case ≈ 2 s + the current call's
  budget slack.

This is the known application-shutdown bound. The shell (MOR-25) must not block
the UI thread on `shutdown()` (or on `Drop` of the Runtime): it should run it on a
dedicated or blocking thread after closing the window.

## Error Handling

### `RuntimeError`

```rust
#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error("invalid plugin manifest {}: {reason}", path.display())]
    Manifest { path: PathBuf, reason: String },
    #[error("plugin {plugin} failed to load: {message}")]
    Load { plugin: PluginId, message: String },
    #[error("plugin {plugin}: {function} failed: {message}")]
    Api { plugin: PluginId, function: String, message: String },
    #[error("plugin {plugin} exceeded its {kind} budget in {phase}")]
    Budget { plugin: PluginId, phase: Phase, kind: BudgetKind },
    #[error("plugin {plugin}: {message}")]
    Protocol { plugin: PluginId, message: String }, // invalid definition, action, field, or request
    #[error(transparent)]
    Data(#[from] engine_core::EngineError),
}
```

Exactly the six variants of `plugin.md` §15 (R10.1). `Data` wraps `EngineError`
unchanged, so engine cancellation and engine failures such as `PermissionDenied`
stay distinguishable from plugin faults (R10.2). `Data` is unused in MOR-19 and
first produced by MOR-20's `fs.*`. `Api` is first produced by MOR-20/21. `Phase`
and `BudgetKind` implement `Display` with their Lua-facing names (`load`,
`matches`, `scrape.run`, `instructions`, `wall clock`, `memory`).

| Situation | Variant |
|---|---|
| Invalid TOML, field rule, id ≠ directory, entry escape | `Manifest { path, reason }` (also recorded as a runtime diagnostic) |
| Entry syntax error, raise, non-table result, entry missing or unreadable at load time (R6.4) | `Load { plugin, message }` |
| Any budget breach, including memory | `Budget { plugin, phase, kind }` |
| Unsupported request kind (A-8), repeated `Load` (A-10), request to a stopped or dead worker, unknown plugin, phase without a budget row, worker panic | `Protocol { plugin, message }` |

Every fallible public function in `plugin-host` returns `RuntimeError` (R10.5).
`discover` and `Runtime::start` are infallible at the top level: per-plugin and
per-root failures become diagnostics and statuses, so startup always completes
(R4.10). `send` / `reload` / `diagnostics` return `RuntimeError`.

No `unwrap()` / `expect()` on filesystem results, Lua values, or manifest text
(R10.6). The crate enables `clippy::unwrap_used` and `clippy::expect_used` as
`deny` outside tests.

### Diagnostics

- **Buffers:** one ring of 200 per known plugin, plus one runtime ring of the
  same capacity and record shape for events without a valid plugin id (invalid
  manifest, missing root, unreadable path, duplicate id) (R11.1, R11.6). When a
  push would exceed 200, the oldest entry is discarded.
- **Record:** time, plugin, view (None in MOR-19), phase, severity (A-12),
  message, truncated flag, traceback (R11.2).
- **Caps:** messages and tracebacks longer than 4 KiB are cut at the last UTF-8
  character boundary at or below 4,096 bytes, and `truncated` is set (A-13, R11.5).
- **Sources in MOR-19:** discovery events, unknown-key warnings, `print`, `log.*`,
  load errors with tracebacks, budget breaches, worker panics, spawn failures,
  join failures.
- **No file contents** (R11.8): manifest errors carry message and line/column,
  not the source line. Lua syntax errors carry the chunk name, line, and the
  offending token from the plugin's own source; no user file is read in MOR-19.
  From MOR-20 on, bytes returned by `fs.read` are never placed in a diagnostic by
  the host.
- **Reload keeps diagnostics** (A-14, R11.9): the ring belongs to the Runtime,
  not to the Lua state.
- **Snapshots:** `diagnostics(id)` and `runtime_diagnostics()` clone the rings
  into owned `Vec<Diagnostic>`; no Lua types (R11.7).

### Lua-facing error conventions

- Calling a function that does not exist in `log` or `host` raises a catchable
  Lua error naming it (§11, R12.3).
- From MOR-20 on, fallible API calls return `nil, err` with
  `err = { code = "...", message = "..." }`, where `code` is an `EngineError`
  variant name or `OutOfScope`, `TooLarge`, `Timeout`, `NotAvailable` (§11).
  MOR-19 defines no fallible API call.
- `require` failures are catchable Lua errors (R8).

## Correctness Properties

*A property is a characteristic or behavior that should hold true across all valid executions of a system-essentially, a formal statement about what the system should do. Properties serve as the bridge between human-readable specifications and machine-verifiable correctness guarantees.*

The pure parts of P1/P2 (manifest parsing and serialisation, path validation,
discovery planning, ring buffers, truncation) have large input spaces and clear
input/output behaviour, so property-based testing applies to them. Thread,
filesystem, and Lua-budget behaviour is covered by example and integration tests
(see "Testing Strategy").

### Property 1: Manifest round trip

*For any* valid `Manifest` (generated from valid field values, including
optional `description`, quotes, backslashes, and non-ASCII text in `name` and
`description`), `parse_manifest(serialize_manifest(m))` succeeds, yields a
`Manifest` equal to `m`, reports no unknown-key warnings, and the serialised text
contains a `description` key exactly when `m.description()` is `Some`.

**Validates: Requirements 3.1, 3.2, 3.3, 2.1**

### Property 2: Parser totality

*For any* string, `parse_manifest` returns without panicking, and the result is
either `Ok(ParsedManifest)` or `Err(RuntimeError::Manifest { .. })` carrying the
given path.

**Validates: Requirements 2.14, 2.3**

### Property 3: Discovery planning is ordered and first-wins

*For any* list of candidates `(root index, directory name, manifest result)`
presented in any enumeration order, the discovery plan contains exactly one
accepted plugin per distinct valid id whose directory name equals its id, taken
from the lowest root index (and, within one root, the unique directory of that
name); the accepted list is sorted by id in ascending byte order; every other
valid candidate with the same id yields one duplicate-id diagnostic naming both
`plugin.toml` paths; and every candidate whose id differs from its directory name
is rejected with a reason naming both.

**Validates: Requirements 4.7, 4.8, 4.9, 2.6**

### Property 4: Path validators never yield an escaping path

*For any* string `s`: the module-name validator accepts `s` if and only if `s`
is one or more `.`-separated non-empty segments over `[A-Za-z0-9_-]`; for an
accepted `s`, the mapped relative path has exactly those segments as
`Component::Normal` items (the last with `.lua` appended), and
`base.join(mapped)` `starts_with(base)` for any base directory. Likewise, the
manifest `entry` validator accepts `s` only if every component of the built
path is `Component::Normal`, and rejects every string that is empty, starts with
`/`, contains `\` or `:`, or has an empty, `.` or `..` segment.

**Validates: Requirements 8.1, 8.2, 8.3, 2.11**

### Property 5: Field validation matches the manifest rules

*For any* assignment of values to the six manifest keys, where each key is
independently present-valid, present-invalid (for its rule: id charset/length,
empty name, non-SemVer version, malformed or non-`"1"` api_version, unsafe entry,
non-string type), or absent, `parse_manifest` succeeds if and only if every
required key is present and valid and `description` is absent or a string; and
on failure the reason names the first offending field in a fixed check order
(and, for `id`, `version`, `api_version`, and `entry`, contains the offending
value; for an api_version mismatch, contains both the declared major and
`API_MAJOR`).

**Validates: Requirements 2.2, 2.4, 2.5, 2.7, 2.8, 2.9, 2.10**

### Property 6: Unknown keys only warn

*For any* valid manifest text and any set of additional keys that are not one of
the six defined fields (with arbitrary TOML values), parsing succeeds, the
resulting `Manifest` equals the one parsed without the extra keys, and the
warnings are exactly the extra keys, one each, sorted.

**Validates: Requirements 2.13**

### Property 7: Protocol ordering and one response per request

*For any* sequence of requests drawn from `Matches`, `Init`, `Render`, `Update`,
`Scrape(empty)`, `Reload`, and `Load`, sent to any of a small set of loaded
fixture plugins in any interleaving, the Seqs assigned to each plugin are
strictly increasing; each request yields exactly one `Response` carrying its
plugin id and Seq; the responses for each plugin arrive in send order; the
unsupported kinds yield `RuntimeError::Protocol` naming the kind; and the worker
answers every later request.

**Validates: Requirements 5.6, 5.7, 5.8, 5.9**

### Property 8: Diagnostic ring keeps the newest 200

*For any* sequence of diagnostics pushed into a ring, the ring's contents equal
the last `min(n, 200)` pushed diagnostics in push order.

**Validates: Requirements 11.1, 11.6**

### Property 9: Message truncation is a maximal char-boundary prefix

*For any* string `m`, the stored message `s` is a prefix of `m`, `s.len() <= 4096`,
`s` ends on a UTF-8 character boundary of `m`, `truncated` is true if and only if
`m.len() > 4096`, and when truncated, the next character of `m` after `s` would
push the length past 4,096 bytes.

**Validates: Requirements 11.5**

### Property 10: Lua output reaches the buffer faithfully

*For any* list of Lua values drawn from strings (including tabs and non-ASCII),
integers, floats, booleans, and `nil`, calling `print` with them records one info
diagnostic whose message equals Lua's `tostring` of each argument joined by
`\t`; and *for any* string message and level in `info` / `warn` / `error`,
calling `log.<level>(message)` records one diagnostic with that message and the
matching severity. (Messages are generated at or below 4 KiB so truncation does
not interfere.)

**Validates: Requirements 7.5, 11.3, 11.4**

## Testing Strategy

### Layout

- **Unit tests** in each module's `#[cfg(test)] mod tests`: manifest validators
  (including id, SemVer, api_version), module-name validation and mapping, ring
  buffer, truncation, budget limit lookup, error `Display` output. Properties over
  crate-private functions (4, 8, 9) live here.
- **Integration tests** in `crates/plugin-host/tests/`: `manifest.rs`,
  `discovery.rs`, `sandbox.rs`, `require.rs`, `budget.rs`, `reload.rs`,
  `shutdown.rs`, `panic.rs`, `properties.rs` (properties over the public API:
  1, 2, 3 through a pure planning entry point exercised via `discover` on
  generated temp trees or a `#[doc(hidden)]` planner, 5, 6, 7, 10).
- **Fixtures** under `crates/plugin-host/tests/fixtures/` (R16.11). Tests copy a
  fixture into a temporary directory when they need to modify files or create
  links, and never modify the checked-in copy.

| Fixture | Purpose |
|---|---|
| `valid` | Minimal plugin; returns `{ views = {} }` |
| `invalid-manifest` | Bad TOML / field rule; skipped with a diagnostic |
| `duplicate-id` (two roots) | Same id in two roots; first wins, duplicate diagnostic |
| `id-mismatch` | `id` differs from directory name |
| `unknown-key` | Extra key; loads with a warning diagnostic |
| `raises` | Entry script calls `error(...)` |
| `syntax-error` | Entry script does not parse |
| `returns-number` | Entry returns a non-table |
| `infinite-loop` | `while true do end` in the entry; `Budget { Load, Instructions or WallClock }` |
| `pcall-loop` | `while true do pcall(function() while true do end end) end`; still a budget breach |
| `memory-bomb` | Grows a table of strings until the limit; `Budget { Load, Memory }` |
| `counter` | Module-level counter incremented at load and exposed via `log.info`; reload restarts it |
| `sandbox-probe` | Logs `type(x)` for `io`, `os`, `debug`, `coroutine`, `dofile`, `loadfile`, `load`, `package`, `string.dump`, `collectgarbage`, `rawset`, `rawget`, `warn`; checks `string`/`table`/`math`/`utf8`, `host.*`, `log.*`, `print` |
| `require-ok` | `require("views.cards")` twice; module increments a counter once |
| `require-escape` | `pcall(require, "../x")`, absolute path, drive-prefixed path, `"lfs"`, `"socket.core"`, missing module; each caught, messages name the module |
| `require-loop` | Module with an infinite loop required during load; budget applies |
| `panic` | `pcall(__test.panic)` during load (test-hooks) |
| `thread-probe` | Logs `__test.thread_name()` (test-hooks) |
| `require-case` (`require/require-case`) | Windows only: `pcall(require, "Views.Cards")` with file `views/cards.lua`; the error names both spellings (A-20) |
| `entry-case` (`load/entry-case`) | Windows only: `entry = "Init.lua"` with file `init.lua`; `RuntimeError::Load` (N22) |

The start-hang test (Worker exit guard, N21) uses `test_faults` on temp copies of
`valid`, so it needs no extra fixture.

Links for containment tests (R2.12, R8.4) are created at test time in a temp
directory: on Linux with `std::os::unix::fs::symlink`; on Windows with
`std::os::windows::fs::symlink_dir` when permitted, otherwise a junction created
by `cmd /c mklink /J`, which needs no privilege. Each case asserts the entry or
module that points outside is refused.

### Example and integration tests by requirement

- **Manifest (R16.1):** invalid TOML, missing field, id ≠ directory, bad id
  character, wrong api major, unknown key warning; TOML error reason contains
  line:column and not a marker string from the invalid line (R11.8).
- **Discovery (R16.2):** valid + invalid + duplicate under two roots; valid
  loads, the others produce runtime diagnostics, `start` returns; missing root →
  info diagnostic; empty roots → `start` returns with no plugins; unreadable
  `plugin.toml` (Linux, `chmod 000`, skipped when running as root) → diagnostic
  with the OS message.
- **Sandbox (R16.3):** the probe reports `nil` for every forbidden global and
  `table` / `function` for the provided ones; `host.api_version == "1"`;
  `host.platform` matches the build target; assigning `host.x` and indexing
  `host.nope` / calling `log.nope()` raise catchable errors naming the field.
- **Require (R16.4):** the escape fixture's cases each raise a catchable error;
  `require-ok` runs the module once; containment via links. A `#[cfg(windows)]`
  test in `tests/require.rs` runs `require-case` and asserts the error names both
  spellings; a `#[cfg(windows)]` load test runs `entry-case` and asserts
  `RuntimeError::Load` (A-20, N22). Both are skipped elsewhere by `cfg`; Linux
  behaviour is covered by the existing missing-module case.
- **Budgets (R16.5):** `infinite-loop`, `pcall-loop`, `memory-bomb`, and
  `raises` each produce an error diagnostic with the right variant and phase;
  afterwards the Runtime answers, and a second loaded plugin answers `Reload`.
  Idle check: sleep longer than 250 ms between two `Reload`s of `valid`; both succeed (R9.8).
- **Load protocol:** `Load` on a loaded `counter` → `Protocol`, and a later
  `log` output shows the counter was not reset (A-10).
- **Reload (R16.6):** `counter` logs 1 after load and 1 again after `Reload`;
  reload does not re-read a modified `plugin.toml` (A-16); a reload whose entry
  now raises leaves the plugin `Failed` (R13.4); another plugin's counter is
  unaffected (R13.6); diagnostics from before the reload are still present (A-14).
- **Threads:** `thread-probe` logs its plugin id as the thread name, which differs
  from the test thread's name (A-7, R5.10).
- **Shutdown (R16.7):** `shutdown()` returns a report with one `JoinRecord` per
  spawned worker, all `Clean` except the panicked one, and `live_workers == 0`;
  a `send` after a single-plugin `Shutdown` returns `Protocol` (R5.12); dropping
  a Runtime without `shutdown` joins its threads (observed through a
  test-hooks-only process-wide counter of running worker threads, incremented at
  worker start and decremented at worker exit; this test lives in its own test
  file so no other test in the process changes the counter) (R14.4); shutdown while `infinite-loop` is reloading returns
  after the load budget, not indefinitely (R14.3).
- **Panic (R16.8):** as described in Review note 2.
- **Ordering (R16.12):** tests sort `plugins()` and diagnostic lists by id or
  message before asserting, except where order itself is the assertion (ring
  order, Seq order).

### Property-based tests

- Library: `proptest` (workspace dev-dependency).
- Each property in "Correctness Properties" is implemented by **one** proptest
  test, configured with at least 100 cases
  (`ProptestConfig { cases: 100, .. }` or more; Property 7 uses exactly 100
  because each case starts a Runtime).
- Each test carries a tag comment in the form
  `// Feature: plugin-runtime, Property N: <property title>`.
- Generators: valid field values from the rule grammars (SemVer built from
  parts; ids from `[a-z0-9-]{1,64}`), invalid values by targeted mutation
  (leading zeros, empty segments, `..`, `\`, `:`, uppercase, length 65), and
  arbitrary strings for totality.
- Regression files (`*.proptest-regressions`) are committed.
- R16.9 and R16.10 are Properties 1 and 2.

### Quality gates (Requirement 17)

```text
cargo fmt --all            # must leave no diff
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

- CI: GitHub Actions (`.github/workflows/ci.yml`) runs fmt, clippy and tests on
  both Linux (`linux` job) and Windows (`windows` job).
- Windows: the maintainer's machine is Windows, so the gates run directly with
  cargo there. The GitHub Windows runner is an administrator and cannot catch the
  standard-user junction policy, so from a Linux host `tests/vm/windows/vm.sh test`
  is the strict standard-user check (see `AGENTS.md`).
- The completion report states the observed result and platform of each gate (R17.3).

## Decisions

Settled `plugin.md` decisions this design depends on: D1 (view area only), D2
(read-only), D6 (ids instead of paths: no path enters Lua, including `require`),
D7 (Lua only), D11 (one Lua state and one OS thread per plugin), D12 (actions
from user interaction only). D3–D5 and D8–D10 shape MOR-20/21 and are not touched here.

New decisions in this design. Rows marked **Addition (needs plugin.md review)**
are not in `plugin.md` and should be folded into it or overruled there; rows
marked **Requirements change** also need an edit to `requirements.md`, which this
design does not make.

| # | Decision | Status |
|---|---|---|
| N1 | Worker drains the request channel into a local queue tagged Interactive / Background / Control; MOR-19 schedules by arrival order. P6 adds priority (Shutdown first; Background only when nothing else is queued) as a worker-only change, superseding R5.9's FIFO rule | Addition (needs plugin.md review); **Requirements change** to R5.9 in MOR-21, approved 2026-11-27 |
| N2 | After shutdown starts, queued non-Shutdown requests are answered with `Protocol` without running Lua | Addition (needs plugin.md review) |
| N3 | Lua states are created with `LuaOptions::catch_rust_panics(false)`, so `pcall` / `xpcall` cannot swallow Rust panics | Addition (needs plugin.md review) |
| N4 | Panic injection through a `test-hooks` cargo feature, enabled by a self dev-dependency (not `required-features`, which would skip the test under `cargo test --workspace`), plus a `RuntimeConfig::test_hooks` runtime gate; `__test.panic()`, `__test.thread_name()` | Addition (needs plugin.md review) |
| N5 | A caught worker panic answers the in-flight Seq with `RuntimeError::Protocol`, records an error diagnostic, marks the plugin `Failed`, drops the state, exits the thread | Addition (needs plugin.md review) |
| N6 | No `package` library: only `STRING | TABLE | MATH | UTF8` are opened; `require` is a Rust function with A-11 name validation, canonical containment, regular-file check, a registry-held cache, and text-only chunks (`ChunkMode::Text`) | Addition (needs plugin.md review) |
| N7 | `string.dump`, `collectgarbage`, `rawset`, `rawget`, and `warn` are removed in addition to `dofile`, `loadfile`, `load` | Addition (needs plugin.md review); applied in requirements.md as A-18 (R7.7); still needs plugin.md §12 review |
| N8 | Budget breaches are sticky for the rest of the call, and `pcall` / `xpcall` are wrapped to re-raise a tripped budget, so a plugin cannot catch its way past a limit | Addition (needs plugin.md review) |
| N9 | A-9 values: `Load` = 10 M instructions, 250 ms wall clock, memory = 64 MiB state limit | Addition (needs plugin.md §14 review) |
| N10 | Shutdown signals all workers, then joins all; bound ≈ max over workers of the in-flight call's budget (250 ms in MOR-19; ≈ 2 s + slack once `fs.*` exists). The shell must not block the UI thread on it | Addition (needs plugin.md review) |
| N11 | `tokio` with `workspace = true`, `default-features = false`, `features = ["sync"]` only; responses use `UnboundedSender` so workers never block and need no Tokio runtime | Addition (needs plugin.md review); within R15.2 |
| N12 | `entry` is `/`-separated and may not contain `\` or `:`, so a manifest means the same file on both platforms | Addition (needs plugin.md review); refines A-4 / R2.11 |
| N13 | Entry and module source files over 1 MiB are refused (read happens outside Lua memory accounting) | Addition (needs plugin.md review); applied in requirements.md as A-19 (R6.9, R8.9); still needs plugin.md §12 / §14 review |
| N14 | `LoadStatus` has a transient `Loading` value besides loaded / failed / stopped | Addition (needs plugin.md review); refines A-6 / R4.11 |
| N15 | `Runtime::start` waits on a status `Condvar` instead of consuming responses; every worker exit path notifies it through `ExitGuard` (N21) | Design-internal |
| N16 | Manifest TOML errors carry the parser message and line:column, not the source snippet | Design-internal (serves R2.3 and R11.8) |
| N17 | SemVer 2.0.0 validation is hand-written, because R15.1 allows no `semver` dependency | Design-internal |
| N18 | `Phase` has `ScrapeWants` and `ScrapeRun`, per the requirements glossary | Design-internal |
| N19 | `log` and `host` are tables with locked metatables; missing-key index raises; `rawset` additions are harmless because the host never reads them back | Design-internal (serves R12.2, R12.3) |
| N20 | Chunk names are plugin-relative (`@views/cards.lua`); the module chunk receives only its name | Design-internal (D6) |
| N21 | Every worker thread starts with an `ExitGuard` whose `Drop` marks a non-terminal plugin `Failed`, records a diagnostic, and always notifies `status_changed`, so `Runtime::start` cannot wait on a dead worker; `test-hooks` adds `TestFault { PanicBeforeLoop, ExitBeforeLoop }` to prove it | Design-internal (serves R4.10, R5.11) |
| N22 | `require` and `entry` compare the canonical relative path with the requested spelling byte-for-byte and refuse a letter-case mismatch; on Linux casefolded directories (`chattr +F`) the mismatch is not detectable | Addition (needs plugin.md §12 / §5.2 review); applied in requirements.md as A-20 (R6.10, R8.10) |
| N23 | Plugin source reads are blocking and outside every budget; a startup **or runtime `require`** timeout/watchdog for slow or hung network shares is deferred to MOR-25, which chooses the roots and must call `start` off the UI thread | Deferred to MOR-25 (requirements Out of scope) |

## Open questions

- **Hook granularity for `matches`.** 10,000 instructions per hook firing gives
  100 checks within the 1 M-instruction limit, and on current hardware a firing
  every few tens of microseconds, comfortably inside 10 ms. The open part is a
  `matches` that spends its time in a host function rather than Lua instructions;
  MOR-20 should confirm `matches` calls no blocking host function (§11 already
  forbids `fs.*` in `matches`).
- **`Load` budget values** (N9) are pending review against real shipped plugins in MOR-26.
- **`scrape.wants` has no row in §14.** MOR-21 needs a limit for it before the
  phase is enabled.

Closed in this revision: case sensitivity of `require` (N22, A-20) and
protection against hung plugin roots (deferred to MOR-25, N23).

## Traceability

| Requirement | `plugin.md` §18 ID | MOR-19 acceptance criterion | Design section |
|---|---|---|---|
| 1 Spec and steering match | — | Spec and steering match `plugin.md` | Overview, Decisions |
| 2 Manifest parsing and validation | P-002 | Manifest unit tests; arbitrary text never panics | Manifest; Properties 2, 4, 5, 6 |
| 3 Manifest serialisation | P-002 | Valid manifests round-trip | Manifest; Property 1 |
| 4 Discovery | P-001 | Valid, invalid, duplicate: valid loads, others diagnosed, startup completes | Plugin lifecycle; Property 3 |
| 5 Worker and protocol | P-003 | Shutdown joins every thread (with 14) | Runtime and threading; Review notes 1–2; Property 7 |
| 6 Loading | P-003 | Raising script diagnosed; host keeps working | Plugin lifecycle; Budgets; 6.9 (entry size limit, N13); 6.10 (entry letter case, N22) |
| 7 Sandbox libraries | P-003 | Sandbox lacks `io`, `os`, `debug`, `coroutine`, `dofile`, `loadfile`, `load` | Sandbox; Review note 3; Property 10; 7.7 (`string.dump`, `collectgarbage`, N7) |
| 8 Restricted require | P-003 | `require("../x")`, absolute path, C module refused | Sandbox (restricted `require`); Property 4; 8.9 (module size limit, N13); 8.10 (letter case, N22) |
| 9 Budgets | P-012 | Infinite loop and memory bomb diagnosed; others keep working | Budgets |
| 10 Errors | P-012, P-013 | (supports all) | Error Handling |
| 11 Diagnostics and log API | P-013 | (supports all) | Error Handling (Diagnostics); Properties 8, 9, 10 |
| 12 Host facts and API surface | P-013 (§11, §16) | (supports sandbox AC) | Sandbox (host API) |
| 13 Reload | P-014 | Reload discards module-level state | Runtime and threading; Testing |
| 14 Shutdown | P-003 | Shutdown joins every thread; none left behind | Review note 4; Testing |
| 15 Crate boundaries | P-003 | (constraint) | Architecture; Decisions N11 |
| 16 Tests | P-001…P-014 | All test ACs | Testing Strategy |
| 17 Quality gates | — | fmt, clippy, test pass on Linux and Windows | Testing Strategy (Quality gates) |

## Related documents

- [`docs/specs/plugin.md`](../../../docs/specs/plugin.md) — source of truth for the plugin boundary
- [`docs/specs/view.md`](../../../docs/specs/view.md) — frame, templates, primitives, tokens, failure card
- [`docs/specs/engine.md`](../../../docs/specs/engine.md) — the data contract under the plugin API; `EngineError`
- [`.kiro/steering/tech.md`](../../steering/tech.md) — stack, architecture constraints, quality gates
- [`.kiro/steering/structure.md`](../../steering/structure.md) — crate layout and conventions
- [`.kiro/steering/plugin-boundary.md`](../../steering/plugin-boundary.md) — plugin authoring rules
- [`requirements.md`](requirements.md) — approved requirements for this spec
- [`tasks.md`](tasks.md) — implementation plan (to be rewritten in the task phase)
