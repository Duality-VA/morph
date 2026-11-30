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

# MOR-26: shipped plugins and POC acceptance (Requirements 18–31)

Everything above is MOR-19 (P1/P2) and is unchanged. The sections below design the
integration story MOR-26 (slices P7 and P8 of `plugin.md` §20) on top of the
finished runtime (MOR-19), data bridge (MOR-20) and render/actions/scrapers
(MOR-21). They add no runtime API: the shipped plugins use only the Public_API of
`plugin.md` §11–§12, and the tests use the existing public surface of `plugin-host`,
`view-host` and the app crate. Where a requirement looks like it needs a new
construct, it is called out as an open issue instead of inventing one.

This part reuses the vocabulary of `requirements.md` (Default_Explorer,
Notes_Plugin, Demo_Fixtures, Golden_Test, Boundary_Scan_Test, Performance_Check,
Acceptance_Run, Completion_Report) and the `plugin.md`/`view.md` sections it cites.

## MOR-26 overview

Two plugins ship in the repository `plugins/` directory and are discovered through
the same Discovery/Worker/Sandbox path as any third party (Requirement 18, 20):

- `plugins/default-explorer/` — three views (`details`, `tree`, `icons`), each
  `matches` returning 1, built only from templates and field references.
- `plugins/notes/` — one view (`cards`), with a scraper that reads YAML front
  matter and a by-tag grouping, scoring 60 on a mostly-`.md` folder.

The rest of MOR-26 is evidence that the boundary is real: golden `ViewNode`
documents for each shipped view, a global-name scan of the shipped Lua, a
source scan of `engine-core` and the three runtime components, a boundary test
that removes the default explorer, an automatic-selection test, a release-only
performance check, and the POC acceptance run, README and property-test
evidence. None of this lives in `engine-core` and none of it is a privileged
code path.

```text
repository root
  plugins/
    default-explorer/   plugin.toml, init.lua, views/{details,tree,icons}.lua, README.md
    notes/              plugin.toml, init.lua, views/cards.lua, views/front_matter.lua, README.md
  tests/fixtures/demo/
    mixed/              files of several kinds, < half .md  (Mixed_Fixture)
    notes/              only .md files                      (Notes_Fixture)
  crates/plugin-host/tests/
    golden/shipped/*.json   five expected ViewNode documents
    golden.rs               Golden_Tests over the shipped plugins
    golden_support/         Page_Description, fixture Vfs, golden helpers
    global_scan.rs          Global_Scan_Test (defence in depth)
    notes_plugin.rs         property tests for the notes matches/scraper/grouping
  crates/engine-core/tests/
    boundary_scan.rs        Boundary_Scan_Test
  crates/app/tests/
    e2e/boundary.rs         boundary test via plugin_directories override
    e2e/selection.rs        automatic selection and session memory
    shipped_performance.rs  release-only, ignored Performance_Check
  docs/references/
    property-test-evidence.md   Requirement 30 evidence
```

## Default-explorer package (Req 18)

`plugins/default-explorer/` has the standard layout (`plugin.md` §5.1):

```text
plugins/default-explorer/
  plugin.toml          id = "default-explorer", entry = "init.lua", api_version = "1"
  init.lua             returns { views = { details, tree, icons } }
  views/details.lua    ui.table view
  views/tree.lua       ui.tree view
  views/icons.lua      ui.grid view
  README.md            the three views; "uses only the public API"
```

`init.lua` requires the three view modules with `require("views.details")` etc.
and returns them in a `views` sequence. Each view is a table with `id`, `title`,
`icon`, `matches`, `init`, `render` (no `update`, no `scrape`). The view ids and
titles are exactly `details`/`Details`, `tree`/`Tree`, `icons`/`Icons`
(Requirement 18.3, A-45). `icon` names come from the closed `IconName` set
(`view-model::icon::IconName::from_name`, `view.md` §5.3): `views` is a safe
default; `details` may use `views`, `tree` the `folder` icon, `icons` the `image`
icon — any name in the set is accepted and an unknown one only warns
(`crates/plugin-host/src/contract.rs`).

`matches` returns 1 for every Location (Requirement 18.7, `plugin.md` §8.4), so any
specialised view that scores above 1 wins:

```lua
matches = function(ctx) return 1 end,
```

### The three views (Req 18.4–18.6, 18.8)

- **`details`** renders `ui.table` with four columns in order: `name`, `size`,
  `kind` (with `label = "Type"`), `modified`. The field reference is `kind`, never
  `type` (Requirement 18.4). `ui.table`'s column list and `FieldRef` values are the
  ones the Converter accepts (`crates/plugin-host/src/convert/elements.rs`,
  `columns`/`field`), so the Definition needs no new property.

  ```lua
  render = function(state, data)
      return ui.table {
          columns = {
              { field = "name" },
              { field = "size", align = "end" },
              { field = "kind", label = "Type" },
              { field = "modified" },
          },
      }
  end
  ```

- **`tree`** renders `ui.tree` with the same columns (`view.md` §6.3).
- **`icons`** renders `ui.grid` with `title = "name"` (`view.md` §6.4).

**Req 18.8 — size and modified are formatted by the host, not by the plugin.** The
`details` view names the fields `size` and `modified` and makes no `fmt.*` call for
a cell. The template formats each cell by its field type in
`crates/view-host/src/template/kind.rs::cell_text`: `FieldRef::Size` →
`view_model::format::size`, `FieldRef::Modified` → `view_model::format::date`, which
are the same formatters `fmt.size`/`fmt.date` wrap (`plugin.md` §11; `fmt_api.rs`
calls `view_model::format::{size,date}`). The `fmt.*` namespace stays available to a
primitive-built view (`plugin.md` §11) but the shipped `details` view does not use
it. This is observed by the Golden_Test: the expected `details` document carries the
field references, and the formatting is exercised when the perf and e2e paths render
real sizes and times.

`README.md` (Requirement 18.9) describes the three views and states that the plugin
reads nothing but the Public_API.

## The default explorer uses only the public API (Req 19)

### API_Allowlist (Req 19.1)

The allowlist is computed once in the test from two sources, so it tracks the
sandbox rather than a hand-kept copy:

- The Lua 5.4 globals and library members the Sandbox provides (Requirement 7):
  the base library without `dofile`/`loadfile`/`load`/`collectgarbage`/`rawset`/
  `rawget`/`warn`, and the `string`, `table`, `math`, `utf8` libraries, plus the
  host-installed `require`, `print`, `log`, `host` (and, in builds that set it,
  `__test`, which the shipped plugins never name). The names `_G` and `_ENV` are
  **excluded** (Requirement 19.1).
- The Public_API namespaces of `plugin.md` §11: `fs`, `ui`, `action`, `fmt`, `log`,
  `host`. The scan treats these six as allowed top-level globals; member access
  (`ui.table`, `fmt.size`) is reached through them and needs no separate entry.

The base-library global set is written as an explicit list in the test
(`assert`, `error`, `ipairs`, `next`, `pairs`, `pcall`, `xpcall`, `select`,
`setmetatable`, `getmetatable`, `rawequal`, `rawlen`, `tonumber`, `tostring`,
`type`, `unpack` absent in 5.4, `_VERSION`, …) and is asserted against the sandbox
in a companion unit test, so a sandbox change that removes or adds a global fails
the allowlist rather than silently widening it.

### Global scan method (Req 19.4)

**Decision: a static pass over the Lua sources with a scope-resolving tokenizer,
not a load-time `_ENV` proxy.**

A load-only `_ENV` proxy records only the names the chunk reads while it loads. The
shipped views put all their API use inside `matches`, `render`, `init` and
`scrape.run` function bodies, which do not run at load, so a load-time proxy would
see almost nothing (A-37). The alternatives are (a) a recording `_ENV` proxy
*exercised by calling every function* against the fixtures, or (b) a static scan.
The static scan is chosen because it is deterministic, needs no fixture that
reaches every branch of every function, and reads the sources `plugin.md` says are
"also the documentation" (steering `plugin-boundary.md`, "No metatable magic in
shipped examples").

`Global_Scan_Test` (`crates/plugin-host/tests/global_scan.rs`) implements a small
Lua 5.4 lexer that:

1. tokenizes each `.lua` file under the Repository_Root's `plugins/default-explorer/`
   (found from `CARGO_MANIFEST_DIR`, Requirement 19.2), skipping comments and string
   literals so text inside them is never mistaken for a name;
2. tracks lexical scope: a `local name`, a function parameter, a `for` control
   variable, and a `local function name` introduce names bound in their block;
   entering a `function`/`do`/`then`/`repeat` block pushes a scope and the matching
   `end`/`until` pops it;
3. for every identifier used as a value (read) or as the target of an assignment
   (write) that resolves to **no** enclosing local, records it as a global, together
   with the file and the 1-based line (Requirement 19.3 names the file, the global
   and the line);
4. treats a dotted access `a.b.c` as a use of the head name `a` only; member names
   are not globals.

Because step 2 pushes and pops scopes through function bodies, the scan collects
globals read or assigned **inside** `matches`, `render`, `update` and `scrape.run`,
not only at chunk load (Requirement 19.4). A local variable, a parameter and a
module-local `local` are correctly classified as non-global.

**What the scan cannot see, and why that is acceptable (A-37).** It cannot resolve a
global reached through a computed string, e.g. `_G["f".."s"]`; Requirement 19.8
closes that hole by failing on any literal `_G` or `_ENV` token, which this lexer
reports as a plain identifier use. It also cannot prove that a name it treats as a
member (after a `.`) is not re-exposed; that is irrelevant because member access
goes through an allowed namespace. The Sandbox remains the real confinement
(`crates/plugin-host/src/sandbox.rs`): even if the scan missed something, the global
simply does not exist at run time. The scan is defence in depth and a lint on
first-party style.

### Failures and the notes plugin (Req 19.3, 19.5, 19.6, 19.8)

- A global not in the API_Allowlist fails and names the file, the global and the
  line (19.3).
- Any assignment to a global fails and names the file and the global (19.5), because
  the shipped plugins keep every name `local` (steering: "`local` everywhere").
- A literal `_G` or `_ENV` anywhere fails and names the file and line (19.8).
- The same lexer and allowlist run over `plugins/notes/` (19.6).

### No privileged path (Req 19.7, 19.9)

The Discovery, Worker and Sandbox code contains no branch on the id
`default-explorer` (verified: a grep of `discovery.rs`, `worker.rs`, `sandbox.rs`
finds no occurrence today). Requirement 19.9 and 28.4 make this observed rather than
asserted: the Boundary_Scan_Test scans those three files for the text
`default-explorer` and fails if it appears. The app shell's "Use default explorer"
fallback (`view.md` §5.2) may name the id and is explicitly out of this scan's scope
(19.7).

## The notes package (Req 20)

`plugins/notes/`:

```text
plugins/notes/
  plugin.toml          id = "notes", entry = "init.lua", api_version = "1"
  init.lua             returns { views = { cards } }
  views/cards.lua      the cards view (matches, init, render, update, scrape)
  views/front_matter.lua a pure module, require("views.front_matter")
  README.md            the cards view, the front matter it reads, the 8 KiB limit
```

One view, `cards`, title `Notes` (Requirement 20.3, A-45), icon `note`.

### `matches` (Req 20.4–20.7)

```lua
matches = function(ctx)
    local md, total = 0, #ctx.sample
    for _, e in ipairs(ctx.sample) do
        if e.ext == "md" then md = md + 1 end
    end
    if total > 0 and md * 2 >= total then return 60 else return 0 end
end
```

`ctx.sample` is up to 200 entry tables (`plugin.md` §7.2). The score is 60 when the
sample is non-empty and at least half are `.md`, else 0 (20.4–20.6), matching the
`plugin.md` §6 example `#ctx.sample > 0 and md * 2 >= #ctx.sample`. `matches` makes
no `fs` call (`plugin.md` §11 phase table forbids it).

### The scraper (Req 21)

`scrape` declares `title` as `text`, `tags` as `list`, `excerpt` as `text`, and a
`version` (Requirement 21.1); these pass the declaration validator
(`crates/plugin-host/src/scrape/spec.rs`, which accepts 1–16 fields with the
`FieldType` names `text`/`list`). `wants` returns true only for `entry.ext == "md"`
and makes no `fs` call (21.2).

`run(entry)` reads at most the first 8 KiB through `fs.read(entry.id, { max_bytes = 8192 })`
(21.3; `fs_api.rs` honours `max_bytes` and caps it at the §14 1 MiB limit). The
parse is a pure Lua module, `views/front_matter.lua`, so it is unit-testable and the
property tests can drive it through the view.

**Algorithm, within the read bytes (Req 21.4–21.12, A-24, A-40, A-42, A-46, A-47):**

1. If `fs.read` returned `nil, err`, return `nil` (21.11). Never raise (21.10, 21.13).
2. Drop one leading UTF-8 BOM (`EF BB BF`) if present (21.4, A-40).
3. If the bytes end inside a multi-byte UTF-8 sequence, drop the trailing partial
   sequence before any text is produced (21.9), using `utf8.len`/`utf8.offset` to
   find the last valid boundary. This keeps every returned value valid UTF-8.
4. Split into lines on LF or CRLF, never keeping a CR in a value (21.4). A line also
   ends at end of input.
5. **Front matter.** If the first line is exactly `---` and a later `---` line
   exists within the read bytes, parse the lines between them as YAML for `title`
   and `tags`. If the closing `---` is not within the 8 KiB, there is no front
   matter: treat the whole read as body, dropping a leading `---` line (21.8, A-24).
6. **`title`.** Take the `title:` scalar, strip surrounding quotes and whitespace.
   Return it as `title` only when non-empty; otherwise omit the field so the host
   shows the entry name (21.6, A-46; `view.md` §6.4 and the `CellContent::Empty`
   fallback in `widget.rs`).
7. **`tags`.** Accept a YAML inline list `[a, b]`, a block list of `- a` lines, or a
   single scalar (one tag) (21.5, A-42). Then apply the limit rule (21.12, A-47):
   drop empty tags and tags longer than 1 KiB (1,024 bytes) without truncating them,
   and keep the first 32 that remain, in front-matter order.
8. **`excerpt`.** The first paragraph after the front matter (or of the body when
   there is none), with a leading `---` line dropped, Markdown heading markers (`#`)
   removed, line endings normalised to LF, then cut to the `text` limit of 1 KiB at
   a UTF-8 character boundary (21.7, A-24). The field validator
   (`crates/plugin-host/src/scrape/fields.rs`, `TEXT_LIMIT = 1024`,
   `LIST_LIMIT = 32`) is the backstop; the plugin pre-trims so a dropped tag or an
   over-long excerpt is the plugin's decision, not a silent host drop.
9. Return the fields that could be determined, or `nil` when none (21.10).

No `fmt.*` or `ui.*` call happens in `scrape.run` (`plugin.md` §11 phase table); only
`fs.read` and `log.*`/`host.*` are allowed there, and the parser uses only `string`
and `utf8`.

### The cards view (Req 22)

`init` returns `{ group = "tag" }` (Requirement 22.2). `render(state, data)`
returns a `ui.column` of a `ui.row` of two `ui.button`s above one `ui.grid`:

```lua
render = function(state, data)
    local by_tag = state.group == "tag"
    return ui.column {
        ui.row {
            ui.button { label = "by tag",      style = by_tag and "primary" or "secondary",
                        on_press = { type = "group", by = "tag" } },
            ui.button { label = "no grouping",  style = by_tag and "secondary" or "primary",
                        on_press = { type = "group", by = "none" } },
        },
        ui.grid {
            title = "fields.title",
            subtitle = "fields.excerpt",
            badges = "fields.tags",
            groups = by_tag and tag_groups(data.entries) or nil,
        },
    }
end
```

- The grid shows `title`, `excerpt`, `tags`, falling back to the entry name when
  `title` is absent (22.1; the grid's name fallback is in `widget.rs`, `CellContent::Empty`).
- The two buttons are labelled `by tag` and `no grouping`; the active grouping's
  button is `primary`, the other `secondary` (22.3, A-43). `ButtonStyle` has exactly
  `primary`/`secondary`/`ghost` (`convert/elements.rs`), so no new token is needed.
- `update(state, action, data)` handles the plain action `{ type = "group", by }`:
  it sets `state.group = action.by` and returns it (22.4, 22.5). The action is routed to
  `update` because its `type` is not `host.*` (`plugin.md` §10.2; `delivery.rs`
  `deliver_action`). The by-tag state passes a `groups` list; the no-grouping state
  passes **no** `groups` property (grid `groups = nil`), so the host draws no group
  header, while a `groups = {}` would draw the trailing `Other` header — the
  renderer distinguishes the two (`config.groups.as_deref()` in
  `view-host/src/template/display.rs`), so this needs no new API (22.5, A-43).
- Grouping lives in the view's own state and survives scrape batches and store
  changes within one View_Instance (22.6), because view state is held across
  Definitions by the host (`plugin.md` §13; host-held template state in `view.md`
  §6.1).
- The view uses only `action.open`, `action.select`, and plain `{ type = "group" }`
  actions (22.7), and styles with tokens only, naming no literal colour or pixel
  size (22.8; the Converter rejects raw styles).

### The by-tag grouping algorithm (Req 22.9–22.13, A-36)

`tag_groups(entries)` builds the grid `groups` list (each `{ id, title, ids }`,
`view-model::template::Group`) so that the host's resolver places each entry in
exactly one group:

1. For each entry with at least one non-empty tag, choose its **first tag in
   ascending byte order** of the tag text as that entry's group key (22.10, A-36). An
   empty tag is not a tag (22.11).
2. Use the exact tag text, compared case-sensitively and unnormalised, as both the
   group `id` and `title`, so `Rust` and `rust` form two groups (22.11, A-36).
3. Emit the groups in ascending byte order of the tag text, each `ids` list in the
   entry order the host will display (22.12). Entries with no tag are placed in no
   group, so the host collects them into its trailing `Other` group
   (`view-model::group::resolve`, which appends `Other`); a tag literally spelled
   `Other` forms an ordinary group at its sorted position and the plugin renames
   nothing (22.12, A-36).
4. While grouping is by-tag, always pass a `groups` list — empty until the first tag
   is known — so cards without fields yet appear under the host's trailing `Other`
   group and move to their Tag_Group as scrape batches finish (22.9, A-43).

Because each entry contributes to exactly one group id and untagged entries to none,
the host's `resolve` records no duplicate-group diagnostic (`view.md` §6.4), and the
resolved groups partition the tagged entries (Property 17).

## Demo fixtures (Req 23)

`tests/fixtures/demo/` holds two committed folders, total under 256 KiB (23.4, A-27),
tracked in git with no ignore rule (23.6):

- **`mixed/`** (Mixed_Fixture): at least one subdirectory and files of at least four
  kinds among text, image, PDF, archive, source code and Markdown, with fewer than
  half being `.md` (23.2, A-26), so `notes.cards` scores 0 there. Concretely a
  `readme.txt`, a `logo.png`, a `doc.pdf`, a `bundle.zip`, a `main.rs`, one `.md`
  note and a `sub/` folder with one more file. The binary files are tiny valid
  headers (a 1×1 PNG, a minimal `%PDF-1.4` stub, an empty-archive ZIP), containing no
  third-party copyrighted content and no native absolute path (23.5).
- **`notes/`** (Notes_Fixture): at least six `.md` files and nothing else (23.3,
  A-44), of which at least three carry YAML front matter with a title and tags, at
  least one has no front matter, and at least two share a tag (23.3, A-44).

Tests set modification times they assert on, or do not assert on them (23.7, A-28),
because git does not preserve mtimes; the Golden_Tests take size and mtime from a
Page_Description, not from the checkout (A-38, below).

### `.gitattributes` (Req 23.8, 24.10)

Later lines win in `.gitattributes`, so the binary rules follow the demo text rule,
and the two golden rules sit together. The existing single-level golden rule stays;
the shipped subdirectory needs its own line because `golden/*.json` does not match a
nested directory (24.10). Final file:

```gitattributes
# Keep the golden ViewNode JSON byte-identical on every platform.
crates/plugin-host/tests/golden/*.json text eol=lf
crates/plugin-host/tests/golden/shipped/*.json text eol=lf

# Demo fixtures: text normalised to LF, binaries exempted (binary rules come
# after the text rule so they win for the extensions they name).
tests/fixtures/demo/** text eol=lf
tests/fixtures/demo/**/*.png binary
tests/fixtures/demo/**/*.pdf binary
tests/fixtures/demo/**/*.zip binary
```

This reproduces the committed bytes for both text and binary fixtures on a checkout
with `core.autocrlf=true` (A-40): the text rule forces LF so sizes and goldens are
stable, and each binary extension the fixtures use is marked `binary` so `git add`
does not rewrite its bytes. If the fixtures gain another binary extension, a matching
`binary` line is added.

## Golden tests (Req 24)

The shipped-view goldens extend the existing harness
(`crates/plugin-host/tests/golden.rs` and `plugin_host::print::canonical_json`,
which prints a `ViewNode` with sorted keys, two-space indent and `\n` line ends,
24.5). The existing `crates/plugin-host/tests/golden.rs`, extended with a
`golden_support/` module, keeps the fixture test and adds the shipped-plugin cases:
each loads the plugin from the Repository_Root's `plugins/` through the Runtime,
renders a Page_Description, and compares `canonical_json(&node)` to a committed file
(24.1).

- **Page_Description (A-38).** Each Golden_Test keeps a list of records
  (name, kind, size, modification time) and builds the `DirectoryPage` it feeds to
  `Runtime::add_page` from that list, exactly as `golden.rs::entry` already does.
  Sizes and mtimes come from the Page_Description, never from a directory listing, so
  a CRLF checkout or an unpreserved mtime cannot change the golden (24.2, A-28). For
  `notes.cards`, when the scraper calls `fs.read` the test's Vfs returns the
  committed bytes of the Notes_Fixture file with the same name (24.2); the test builds
  an `FsAccess` the way `support::Harness` does, with a Vfs that serves
  `tests/fixtures/demo/notes/`, so `fs.read` returns those bytes.
- **Name check (24.11, A-38).** Each Golden_Test also lists the Demo_Fixture folder
  it describes and asserts that the sorted entry names equal the Page_Description's
  names, comparing neither size nor mtime and sorting first so it never depends on
  enumeration order (24.11; steering: sort before asserting).
- **Which documents (24.9, A-38).** Exactly five files in
  `crates/plugin-host/tests/golden/shipped/`: `default-explorer-details.json`,
  `default-explorer-tree.json`, `default-explorer-icons.json`,
  `notes-cards-by-tag.json`, `notes-cards-no-grouping.json`. The three
  default-explorer goldens use a Mixed_Fixture Page_Description (24.2); the two
  notes goldens use a Notes_Fixture Page_Description rendered after the scraper has
  finished (24.2).
- **The two notes states (24.3).** `notes-cards-by-tag.json` is the opening state:
  groups in ascending byte order of tag text, each tagged entry id in exactly one
  group, no untagged entry in any group. `notes-cards-no-grouping.json` is reached by
  delivering the `{ type = "group", by = "none" }` action to `update` (via
  `Runtime::deliver_action`) and re-rendering.
- **Determinism (24.6).** Expected documents contain no native path, no
  machine-dependent timestamp, and no value that depends on enumeration order, which
  holds because the inputs come from the Page_Description and the printer sorts keys.
- **Update mode (24.7, A-29).** When `MORPH_UPDATE_GOLDEN` is set the test writes the
  rendered documents to the expected files instead of comparing, so schema changes
  stay reviewable as diffs.
- **Both platforms (24.8).** The goldens run on Linux and Windows against the same
  five files; the `text eol=lf` rule and the printer's own `\n` keep them identical,
  and `golden.rs` already normalises a CRLF checkout of the expected file before
  comparing.

## Boundary test (Req 25)

`crates/app/tests/e2e/boundary.rs` runs through the same app wiring as the product
(the `HeadlessDriver`, Requirement 25.5) with the Plugin_Roots changed only through
`Startup.plugin_dirs` / `plugin_directories(override_roots, …)`
(`crates/app/src/config.rs`: a non-empty override replaces the whole list). The test
builds its roots in a temporary directory so the repository's
`plugins/default-explorer/` is never deleted (25.6, A-30): it copies the other
plugins (here `plugins/notes/`) into a temp dir and points the driver at it.

- With roots that contain `notes` but not `default-explorer`, opening the
  Mixed_Fixture shows "No views available for this folder" (25.1): `notes.cards`
  scores 0 on a mostly-non-`.md` folder, nothing else is loaded, so `offered` is
  empty and `update/views.rs` sets `ActiveView::NoViews`
  (`view_area.state(&frame)` resolves to `ViewAreaState::NoViews`, `view.md` §5.2).
- With one empty temporary plugin root, every Location shows "No views available"
  (25.2).
- While that state shows, the toolbar, path bar, places sidebar and status bar keep
  working (25.3), and navigation to another folder, Back, Forward and Up all complete
  (25.4) — these are frame/host operations independent of the view area
  (`FrameMessage::Toolbar(ToolbarControl::{Back,Forward,Up})`, path bar messages),
  which the boundary test drives and asserts on `state.location`.

## Performance check (Req 26)

**Location.** The Performance_Check needs to run shipped Lua (plugin-host) to obtain
the `default-explorer.details` `ViewNode` **and** to drive the view-host renderer, so
it lives in the only crate that dev-depends on both, `crates/app`
(`crates/app/tests/shipped_performance.rs`). See N25 for the one dev-dependency
this adds.

- **Large_Fixture (26.1).** The test seeds the e2e `Scenario` Vfs with 10,000
  generated entries in memory at test time (the same shape as
  `view-host/tests/template_performance.rs::store`), creating no file and
  committing nothing, and serves them as one `DirectoryPage`. It makes no
  assertion about their order (26.8).
- **First content time (26.3, A-39).** Measured through the app e2e seam, not a new
  accessor. The `HeadlessDriver` opens the Large_Fixture with `default-explorer.details`
  (26.2) and measures the `Instant` elapsed from the driver delivering the first
  listing page (the app's `Reply::Listed` message, `Msg::Reply(Reply::Listed { .. })`
  from `crates/app/src/message.rs`) to the first state in which
  `AppState::template` is `Some` and its `display().entry_ids` is non-empty, with the
  default render spacing (the e2e path uses `RuntimeConfig` defaults, i.e. the 100 ms
  `RENDER_SPACING`, not a test override). Both `AppState::template` and
  `TemplateState::display()` (→ `DisplayOrder::entry_ids`) are already public, so no
  accessor for `TemplateState`'s `TemplateSpec` is required (A-39). Compared with the
  100 ms budget of `view.md` §8.1.
- **Scroll frame time (26.4, A-39).** Measured by the same headless procedure as
  `scroll_frame_10000_under_budget` — build one `iced` `UserInterface` and draw one
  frame per scroll offset — but on the shipped definition. The test obtains the
  `default-explorer.details` `ViewNode` by rendering the shipped plugin through the
  Runtime (as `golden.rs` does), derives a `TemplateConfig` with
  `view_host::template::config_from(&node)` (public), builds state with
  `TemplateState::create` and draws with `view_host::template::render`. It does **not**
  touch `TemplateState`'s private `TemplateSpec`; the public `config_from` route is the
  "smallest existing route" that A-39 asks for. Compared with the 16 ms budget of
  `view.md` §8.1.
- **Output and budgets (26.5, 26.6).** Each measured value is printed with its unit,
  budget, build profile and platform. A value over budget is listed with its measured
  value in the output and the Completion_Report; the budget is left unchanged.
- **Reporting (26.7, A-31).** Measured values live in the Completion_Report with the
  machine that produced them; this document records none.
- **Ignored by default (26.9, A-35).** The test is `#[ignore]` with a reason that
  names a command scoped to its own target, the literal

  ```text
  cargo test --release -p morph --test shipped_performance -- --ignored
  ```

  not a bare `cargo test --release -- --ignored`, which would also run the two
  `cross_volume_move_manual` tests that panic without `MORPH_XVOL_DIR` (A-35). The
  existing `view-host/tests/template_performance.rs` and `performance.rs` use a bare
  reason; those are pre-existing checks, not this story's Performance_Check, and are
  left unchanged.

## Automatic view selection and switching (Req 27)

Selection runs through the Runtime and the view registry with the shipped plugins
from `plugins/`, using no stand-in plugins (27.7): the e2e `selection.rs` test boots
a `HeadlessDriver` whose `plugin_dirs` point at the repository `plugins/` (both
shipped plugins).

- Opening the Notes_Fixture with no remembered choice selects `notes.cards` (27.1),
  because it scores 60 and each default-explorer view scores 1, and `choice.rs::choose`
  takes the highest score.
- Opening the Mixed_Fixture selects `default-explorer.details` (27.2): all four views
  score 1 (notes.cards scores 0), tie broken by ViewAddress ascending.
- **Switcher order (27.3).** The switcher lists views score-descending then
  ViewAddress ascending. This is `choice.rs::choose`:
  `offered.sort_by(|l, r| r.score.total_cmp(&l.score).then_with(|| l.address.cmp(&r.address)))`,
  where `ViewAddress` orders by the byte text `<plugin-id>.<view-id>`
  (`crates/plugin-host/src/view.rs`). For the Notes_Fixture that is `notes.cards`
  (60) first, then the three default-explorer views (each 1) in address order
  `default-explorer.details` < `default-explorer.icons` < `default-explorer.tree`,
  matching `plugin.md` §8.2/§8.3.2 and Requirement 27.3. No code change is needed
  here; the test asserts the order against the shipped plugins.
- **Session memory (27.4–27.6).** Choosing a view is `Runtime::choose_view`
  (`location.rs`), which records the address in `LocationState.memory`
  (`HashMap<VfsPath, ViewAddress>`) keyed by the Location path. `choice_for` reads
  that memory so the remembered view returns on reopen (27.5) and a choice in one
  Location leaves every other Location's memory unchanged (27.6). The e2e `views.rs`
  test already exercises this path with the two-views fixture; `selection.rs` repeats
  it with the shipped plugins. Persisting the choice across restarts is P-007, a
  Should, out of scope.

## POC acceptance (Req 28)

The Acceptance_Run is a recorded execution of the `product.md` credibility checks on
Linux and Windows; its observed results go in the Completion_Report, never here
(28.14, 28.15). The automated parts run on Linux with cargo and on Windows directly
with cargo or, from a Linux host, through `tests/windows/windows-test.mjs` or
`tests/vm/windows/vm.sh` (28.12, `AGENTS.md`); the Recycle Bin group runs with
`--trash` only when Windows trash code changes (28.13).

Most steps are exercised by automated tests already designed above or shipped in
earlier stories, and the Acceptance_Run confirms them on a real window:

- A real window opens a real folder and lists real files (28.1) — the app itself.
- The Default_Explorer is a discovered-and-loaded Lua plugin and the Global_Scan_Test
  passes for it (28.2) — Req 18, 19.
- The Notes_Plugin is a separate plugin directory whose `cards` view looks different
  from the three default-explorer views (28.3) — Req 20–22.
- Multi-select with keyboard and pointer in `details`, `tree`, `icons`, `cards`
  (28.5), and copy/cut/paste, rename, new folder, Trash and permanent delete from the
  Frame (28.6–28.10), all work the same whatever the active view, because the Frame
  performs them (28.11, `plugin.md` §21 D1/D2). These are the app-shell operations;
  the Acceptance_Run performs them over the shipped plugins.
- The app builds and launches from a clean checkout with `cargo run -p morph` in the
  debug profile, which finds the shipped plugins in the repository `plugins/`
  directory via the `debug_assertions` branch of `config.rs::plugin_directories`
  (28.16, A-41).

### Engine-core and runtime source scan (Req 28.4, A-32)

`crates/engine-core/tests/boundary_scan.rs` (the Boundary_Scan_Test) scans every
`.rs` file under `crates/engine-core/src/`, ignoring any `#[cfg(test)]` module, and
does **not** scan `crates/engine-core/tests/` or any manifest (28.4). It fails on any
occurrence, as a whole word and case-insensitively, of a shipped Plugin_Id
(`default-explorer`, `notes`) or of the terms `notes`, `front_matter`, `markdown`,
`tag` (28.4, A-32). (Verified today: a case-insensitive word search for these terms
in `crates/engine-core/src/` finds none, so `engine-core` is already
domain-agnostic.) The same test also scans the Discovery, Worker and Sandbox sources
(`crates/plugin-host/src/discovery.rs`, `worker.rs`, `sandbox.rs`), ignoring
`#[cfg(test)]`, for the text `default-explorer` and fails if it appears (28.4, 19.9),
so "no privileged path" is observed.

The scan lives under `crates/engine-core/tests/` so it is part of
`cargo test --workspace` (31.3) and can read sibling-crate source paths through the
Repository_Root resolved from `CARGO_MANIFEST_DIR`. `engine-core/tests/unsafe_policy.rs`
already contains the string "reparse tag" for a Windows filesystem concept, which is
in `tests/`, outside the scan's `src/`-only scope (A-32), so it does not trip the
scan.

## README and getting started (Req 29)

The root `README.md` is updated (no new file):

- "Project status" describes what the app does now, names the two shipped plugins,
  and names the platforms on which it was observed to run (29.1). Each capability is
  described as working only after an Acceptance_Run or an automated test observed it;
  everything else is marked planned (29.4, claims policy).
- "Getting started" lists prerequisites and the build/launch commands for Linux and
  Windows, giving `cargo run -p morph` (debug profile) as the launch command that
  loads the shipped plugins (29.2, A-41). The Acceptance_Run runs these commands on a
  clean checkout (29.6).
- The README states that the timeline plugin, the demo video, the GitHub mirror and
  the submission write-up are not part of this change (29.3), and links
  `plugins/default-explorer/README.md`, `plugins/notes/README.md` and
  `docs/specs/plugin.md` (29.5).
- A "Known limitations" note records the release/package gap (29.7, A-41): a release
  build (`cargo build --release -p morph`) and `make package` contain no shipped
  plugins, because the repository `plugins/` path is searched only under
  `debug_assertions` (`config.rs`) and the package ships only the binary; such a build
  finds the shipped plugins only when a `plugins/` directory sits beside the
  executable. A copy step is out of scope.

## Property-test evidence (Req 30)

`docs/references/property-test-evidence.md` records at least one property test from
MOR-17…MOR-25 that failed on a defect the unit tests missed, or states that none was
found (30.1). When one is named it gives the test's file and name, the shrunk failing
input `proptest` printed, the defect, the fixing commit, and the unit tests that
existed then (30.2), citing its source among `proptest` regression files, commit
history, spec notes or a replay (30.3). The repository already commits several
regression files — e.g.
`crates/view-model/proptest-regressions/group.txt` (shrunk to a `Group` with a
duplicate id), `crates/plugin-host/proptest-regressions/scrape/job.txt`,
`crates/plugin-host/proptest-regressions/delivery.txt` — which are candidate sources;
a candidate whose evidence cannot be confirmed is listed as unconfirmed and not used
as the named case (30.4). The file is listed in `docs/references/README.md` and
linked from `AGENTS.md`'s "References" section (30.5, A-34).

## Quality gates for the integration story (Req 31)

- On Linux, `cargo fmt --all` (no diff), `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo test --workspace` pass (31.1); on Windows the same three pass, run with
  cargo on a Windows machine or from a Linux host through
  `tests/windows/windows-test.mjs` or `tests/vm/windows/vm.sh` (31.2).
- The Golden_Tests, Global_Scan_Test, Boundary_Scan_Test, boundary test and selection
  tests are ordinary tests and part of `cargo test --workspace` (31.3).
- The Performance_Check is `#[ignore]` and not part of `cargo test --workspace`; the
  README and the test's module docs give the literal scoped release command (above),
  never a bare `cargo test --release -- --ignored` (31.4, A-35).
- The shipped plugins and Demo_Fixtures add no crate to the workspace and no
  dependency to any `Cargo.toml` (31.6): the plugins are Lua and the fixtures are
  data. (The only `Cargo.toml` change this story needs is a dev-dependency for the
  Performance_Check test harness, which is not a shipped-plugin or fixture change —
  see N25.)
- The completion report states the observed result and platform of each gate and the
  release-profile Performance_Check, or states it was not observed (31.5).
- `.kiro/` and every file under it stay tracked in git (31.7, structure steering).

## Correctness Properties (MOR-26)

These continue the numbering of the MOR-19 properties above. They cover the pure,
input-varying logic MOR-26 adds: the notes `matches`, the front-matter scraper, the
tag limit, the title invariant and the by-tag partition. UI rendering, discovery of
the shipped plugins, the goldens and the boundary/selection flows are covered by
example and golden tests, not properties.

Each property is implemented by one `proptest` test configured with at least 100
cases, tagged `// Feature: plugin-runtime, Property N: <title>`. The notes
properties run the shipped `plugins/notes/` plugin through a `test-hooks` Runtime
with a fake Vfs (`crates/plugin-host/tests/support/mod.rs::Harness`) that serves the
generated bytes to `fs.read`, and drive `matches`/`scrape.run`/`render` through the
existing `Runtime::test_call_with` and render paths. No new runtime API is added.

### Property 11: Notes matches is a half-md threshold

*For any* generated `ctx.sample` (a list of entry tables with varied `ext` values,
including empty), `notes.cards`'s `matches` returns 60 when the sample is non-empty
and twice the count of `ext == "md"` entries is at least the sample size, and 0
otherwise.

**Validates: Requirements 20.7, 20.4, 20.5, 20.6**

### Property 12: Notes scraper never raises and conforms to its field types

*For any* generated Markdown byte string (arbitrary bytes, including invalid UTF-8,
truncated multi-byte sequences, CRLF, a leading BOM, and absent or malformed front
matter), `scrape.run` returns either `nil` or a table whose `title` and `excerpt` are
valid UTF-8 `text` values within the 1 KiB limit and whose `tags` is a list of at
most 32 valid-UTF-8 texts, and raises no Lua error.

**Validates: Requirements 21.13, 21.9, 21.10, 21.11**

### Property 13: Tag spellings are equivalent

*For any* generated title and list of tags, the scraper returns the same `title` and
`tags` for the inline-list and block-list front-matter spellings, and, when the list
holds at most one tag, for the single-scalar spelling too.

**Validates: Requirements 21.14, 21.5**

### Property 14: CRLF and BOM do not change the fields

*For any* generated Markdown byte string of at most 4 KiB that contains no CR and
does not begin with a BOM, the scraper returns the same field values for the byte
string, for the same string with every LF replaced by CRLF, and for the string with
one leading UTF-8 BOM added.

**Validates: Requirements 21.15, 21.4, 21.7**

### Property 15: Tag list is filtered, not truncated, and capped at 32

*For any* generated tag list whose tags have byte lengths from 0 to 1,100 and whose
count is from 0 to 40, the scraper returns exactly the tags that are non-empty and at
most 1,024 bytes, each unchanged and in the original order, limited to the first 32.

**Validates: Requirements 21.16, 21.12**

### Property 16: Title is present only when non-empty

*For any* generated `title` value, the scraper returns a `title` field only when the
value, with surrounding quotes and whitespace removed, is non-empty, and every
returned `title` is non-empty.

**Validates: Requirements 21.17, 21.6**

### Property 17: By-tag grouping partitions the tagged entries

*For any* generated set of entries with tag lists, the Tag_Groups the `cards` view
passes to the grid place each tagged entry in exactly one group (the group of its
first tag in ascending byte order) and each untagged entry in none, and the groups
are in ascending byte order of their ids; after the host resolves them, the groups
partition the tagged entries and untagged entries fall into the trailing `Other`
group.

**Validates: Requirements 22.13, 22.10, 22.11, 22.12**

## MOR-26 testing strategy

- **Shipped-plugin goldens** (`crates/plugin-host/tests/golden.rs` + `golden_support/`): five
  golden `ViewNode` documents, Page_Description inputs, a name check, and
  `MORPH_UPDATE_GOLDEN` regeneration (Req 24).
- **Global scan** (`crates/plugin-host/tests/global_scan.rs`): the static Lua scan of
  both shipped plugins against the API_Allowlist, with a companion unit test pinning
  the allowlist to the sandbox (Req 19).
- **Lexer cases** (`crates/plugin-host/tests/global_scan.rs`): small Lua snippets that
  shadow a global with a local, nest functions, use `repeat`, `for` and
  `if`/`elseif`/`else` blocks, declare several locals on one line, and define a
  method, asserting the scan reports exactly the globals and no locals. This is what
  makes 19.2's coverage of function bodies observable.
- **Boundary scan** (`crates/engine-core/tests/boundary_scan.rs`): the `src/`-only
  scan of `engine-core` and the three runtime components (Req 28.4).
- **Boundary test** (`crates/app/tests/e2e/boundary.rs`): the no-default-explorer and
  empty-root "No views available" states, and the frame still working (Req 25).
- **Selection test** (`crates/app/tests/e2e/selection.rs`): automatic selection,
  switcher order and per-Location session memory over the shipped plugins (Req 27).
- **Notes properties** (`crates/plugin-host/tests/notes_plugin.rs`): Properties 11–17,
  each ≥100 cases, over the shipped `plugins/notes/` plugin with a fake Vfs.
- **Performance check** (`crates/app/tests/shipped_performance.rs`): release-only,
  `#[ignore]` with the scoped command, first-content via the e2e seam and scroll-frame
  via the headless renderer on the shipped definition (Req 26).
- **Unit tests**: the `views/front_matter.lua` parser can also be exercised directly
  through `Runtime::test_call_with` for concrete edge cases (empty file, unclosed
  front matter, a single scalar tag) that complement the properties.
- Every collection is sorted before assertion; no test depends on enumeration order
  (steering, Req 23.7, 24.11).

## MOR-26 decisions

| # | Decision | Status |
|---|---|---|
| N24 | The Global_Scan_Test is a static scope-resolving Lua lexer over the shipped sources, not a load-time `_ENV` proxy, so it sees globals used inside function bodies; the `_G`/`_ENV` ban (19.8) closes the computed-access hole and the Sandbox is the real guarantee | Design-internal (serves R19.4, A-37) |
| N25 | The Performance_Check lives in `crates/app/tests/` because only `app` dev-depends on both `plugin-host` (to render the shipped `ViewNode`) and the view-host renderer; it adds `iced_test` as an `app` dev-dependency (no new workspace crate) | Accepted (serves R26.4; test-only dev-dependency, outside 31.6's plugins-and-fixtures scope) |
| N26 | The scroll-frame check builds its `TemplateConfig` with the public `view_host::template::config_from(&ViewNode)` and `TemplateState::create`, never the private `TemplateSpec` accessor (A-39) | Design-internal (serves R26.4) |
| N27 | The by-tag grouping is built in the plugin so each entry joins exactly one group (its first tag in byte order); the host's `resolve` then adds the trailing `Other` group and records no duplicate (A-36) | Design-internal (serves R22.10–22.13) |
| N28 | `.gitattributes` orders the demo text rule before the per-extension `binary` rules so the binaries win, and adds a `golden/shipped/*.json` rule because the existing single-level rule does not match the subdirectory | Design-internal (serves R23.8, R24.10) |
| N29 | The notes scraper pre-trims tags and the excerpt to the §9.1 limits so a dropped tag or an over-long excerpt is the plugin's choice; the host field validator stays the backstop | Design-internal (serves R21.7, R21.12) |

## MOR-26 open questions

- **Load budget values (N9)** are still pending review against the real shipped
  plugins, which MOR-26 is the first story to provide.

## Related documents

- [`docs/specs/plugin.md`](../../../docs/specs/plugin.md) — source of truth for the plugin boundary
- [`docs/specs/view.md`](../../../docs/specs/view.md) — frame, templates, primitives, tokens, failure card
- [`docs/specs/engine.md`](../../../docs/specs/engine.md) — the data contract under the plugin API; `EngineError`
- [`.kiro/steering/tech.md`](../../steering/tech.md) — stack, architecture constraints, quality gates
- [`.kiro/steering/structure.md`](../../steering/structure.md) — crate layout and conventions
- [`.kiro/steering/plugin-boundary.md`](../../steering/plugin-boundary.md) — plugin authoring rules
- [`requirements.md`](requirements.md) — approved requirements for this spec
- [`tasks.md`](tasks.md) — implementation plan (to be rewritten in the task phase)

## Full traceability (Requirements 1–31)

Requirements 1–17 (MOR-19) and 18–31 (MOR-26). The MOR-19 rows point at the P1/P2
sections above; the MOR-26 rows point at the sections of this part.

| Requirement | Design section |
|---|---|
| 1 Spec and steering match `plugin.md` | Overview; Decisions |
| 2 Manifest parsing and validation | Manifest; Properties 2, 4, 5, 6 |
| 3 Manifest serialisation | Manifest (Serialisation); Property 1 |
| 4 Plugin discovery | Plugin lifecycle; Property 3 |
| 5 Worker and request protocol | Runtime and threading; Review notes 1–2; Property 7 |
| 6 Loading a plugin | Plugin lifecycle; Budgets |
| 7 Sandbox libraries | Sandbox; Review note 3; Property 10 |
| 8 Restricted require | Sandbox (restricted `require`); Property 4 |
| 9 Execution budgets | Budgets |
| 10 Errors | Error Handling |
| 11 Diagnostics and log API | Error Handling (Diagnostics); Properties 8, 9, 10 |
| 12 Host facts and API surface | Sandbox (host API) |
| 13 Reload | Runtime and threading; Testing Strategy |
| 14 Shutdown and thread lifecycle | Review note 4; Testing Strategy |
| 15 Crate boundaries and constraints | Architecture; Decisions (N11) |
| 16 Tests | Testing Strategy |
| 17 Quality gates | Testing Strategy (Quality gates) |
| 18 The default-explorer package | Default-explorer package (Req 18) |
| 19 Default explorer uses only the public API | The default explorer uses only the public API (Req 19); Global scan method |
| 20 The notes package and its `matches` | The notes package (Req 20); Property 11 |
| 21 The notes scraper | The notes package (The scraper); Properties 12, 13, 14, 15, 16 |
| 22 The notes cards view | The notes package (The cards view; by-tag grouping); Property 17 |
| 23 Demo fixtures | Demo fixtures (Req 23); `.gitattributes` |
| 24 Golden tests | Golden tests (Req 24); `.gitattributes` |
| 25 Boundary test | Boundary test (Req 25) |
| 26 Performance check | Performance check (Req 26) |
| 27 Automatic view selection and switching | Automatic view selection and switching (Req 27) |
| 28 POC acceptance | POC acceptance (Req 28); Engine-core and runtime source scan |
| 29 README status and getting started | README and getting started (Req 29) |
| 30 Property-test evidence | Property-test evidence (Req 30) |
| 31 Quality gates for the integration story | Quality gates for the integration story (Req 31) |
