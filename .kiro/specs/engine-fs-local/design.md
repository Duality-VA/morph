# Design Document — engine-fs-local (EFL)

Jira: MOR-6. Depends on MOR-5 (engine-core contracts, in review on
`feature/MOR-5-define-core-filesystem-contracts`). Data-layer contract:
[docs/specs/engine.md](../../../docs/specs/engine.md).

## Overview

`engine-fs-local` (EFL) sits between the platform crates and `engine-core`. It
defines two things and nothing else:

1. **`PlatformFs`**, a synchronous SPI. `engine-platform-linux` (E3) and
   `engine-platform-windows` (E4) implement it. It is the only seam that touches
   the operating system.
2. **`LocalFs<P>`**, the portable implementation of `engine_core::Vfs` on top of
   any `P: PlatformFs`. It owns async dispatch, scope checks, DTO conversion,
   hidden filtering, cursor pagination, identity derivation, and error context.

It also ships an in-memory fake `PlatformFs` and a reusable contract suite
behind a `testing` feature, so E3 and E4 reduce to "implement one trait and pass
one function".

EFL makes no syscalls of its own and does not change `engine-core`.

## Goals and non-goals

**Goals**

- One synchronous trait that a platform author can implement without learning
  async, pagination, or engine DTO rules.
- Every portable rule (paging, hidden filtering, `eof`, identity, error context)
  implemented and tested once, here.
- A contract suite that runs unchanged against the fake, against a `std`-based
  test double, and later against E3/E4.

**Non-goals** (other stories)

- OS calls: `inotify`, `ReadDirectoryChangesW`, drive enumeration, reparse
  points, long-path prefixes (E3/E4).
- Change notification (E6). `watch()` returns `Unsupported`.
  > Superseded by the `engine-watch` spec: `watch()` returns a working handle.
- Sorting, caching, metadata extraction, UI, plugins (D5/D6).
- New types or methods in `engine-core`.

## MOR-5 dependencies — recheck after merge

EFL compiles against the MOR-5 branch, not against `main`. Every item below is
tagged **[MOR-5]** where the design uses it. After MOR-5 merges, diff these
items against the merged code and update EFL if any name or signature moved.

| engine-core item | Used for | EFL location |
|---|---|---|
| `Vfs` trait: `provider_id`, `roots`, `list`, `stat`, `read`, `watch` (async-trait, object-safe) | `impl Vfs for LocalFs<P>` | `provider.rs` |
| `VfsPath::new`, `join`, `parent`, `file_name`, `as_path`, `display`, `provider`, `is_root` | Building and inspecting paths, native path access | `provider.rs`, `convert.rs` |
| `EntryId::from_canonical_path` | Entry identity | `identity.rs` |
| `ProviderId::new`, `RootId::new`, `as_str` | Ids | `provider.rs`, `convert.rs` |
| `Entry`, `EntryKind`, `Root`, `RootKind`, `DirectoryPage`, `FileReadResult`, `Timestamp::from_millis` | Conversion output | `convert.rs` |
| `ListOptions { include_hidden, follow_symlinks, cursor, limit }`, `ReadOptions { offset, max_bytes }`, `WatchOptions` | Method inputs | `provider.rs` |
| `EngineError` variants and `invalid_path`, `unsupported` helpers; `Result` | Error output | `error.rs` |
| `WatchHandle` | Return type of `watch` only | `provider.rs` |
| Workspace dependency `async-trait = "0.1"` | Added to the root manifest by MOR-5 | `Cargo.toml` |

Known tension: the doc on `EntryId::from_canonical_path` says the caller passes a
"symlink-resolved" path. EFL passes a path whose parent is resolved and whose
final component is the entry's own name (see [Identity](#identity)). The
function's behaviour (hex of the path bytes) already supports this. Only the
doc wording differs, and that is listed under Follow-ups rather than changed
here.

## Architecture

```mermaid
flowchart TD
    app[app / view-host] -->|"dyn Vfs (async)"| localfs
    subgraph efl[engine-fs-local]
        localfs["LocalFs&lt;P&gt;"] --> cursors[CursorTable]
        localfs --> convert[convert]
        localfs --> errmap[error mapping]
        localfs -->|spawn_blocking| spi[[PlatformFs SPI]]
        testing[testing: FakePlatform + contract suite]
    end
    linux[engine-platform-linux] -. implements .-> spi
    windows[engine-platform-windows] -. implements .-> spi
    testing -. implements .-> spi
    efl --> core[engine-core: Vfs, DTOs, EngineError]
```

Dependencies point inward: platform crates → EFL → engine-core. EFL never names
a platform crate.

## Components and Interfaces

### Module layout

| Module | Visibility | Responsibility |
|---|---|---|
| `spi` | public | `PlatformFs`, `DirCursor`, `PlatformRoot`, `PlatformMeta`, `PlatformEntry`, `PlatformRead`, `PlatformError`, `PlatformResult` |
| `provider` | public | `LocalFs<P>`, `LocalFsConfig`, `impl Vfs` |
| `cursor` | crate | `CursorTable`, `CursorState`, token minting, TTL and capacity eviction, `Clock` |
| `convert` | crate | `PlatformMeta` → `Entry`, `PlatformRoot` → `Root`, timestamp conversion |
| `identity` | crate | `EntryId` derivation from canonical parent + name |
| `error` | crate | `PlatformError` → `EngineError` with operation and path context |
| `blocking` | crate | `spawn_blocking` helper with runtime and `JoinError` handling |
| `testing` | public, `feature = "testing"` | `FakePlatform`, `Fixture`, `FixtureFactory`, decorators, `run_contract_suite` |

### Manifest

```toml
[features]
testing = []

[dependencies]
engine-core.workspace = true
async-trait.workspace = true                      # [MOR-5] declared at 0.1
tokio = { workspace = true, features = ["rt"] }   # spawn_blocking, Handle::try_current

[dev-dependencies]
engine-fs-local = { path = ".", features = ["testing"] }  # integration tests always see `testing`
proptest.workspace = true
tokio = { workspace = true, features = ["rt-multi-thread", "macros", "time"] }
```

Root manifest gains `tokio = { version = "1.54", default-features = false }`.
crates.io listed tokio 1.54.1 and async-trait 0.1.92 on 2026-11-17; recheck
before adding. `thiserror` is not needed: `PlatformError` implements `Display`
and `Error` by hand, which keeps AC-14's dependency list exact.

The self dev-dependency matters. A `[[test]] required-features = ["testing"]`
entry would make `cargo test --workspace` silently skip the contract and
property tests.

## Data Models

EFL adds no engine DTOs. It reuses the engine-core types [MOR-5] and defines
platform-side types that never leave the crate boundary toward the UI.

| Type | Owner | Crosses to | Purpose |
|---|---|---|---|
| `Entry`, `Root`, `DirectoryPage`, `FileReadResult`, `EngineError` | engine-core [MOR-5] | Callers of `Vfs` | Output of every `LocalFs` method |
| `PlatformMeta` | EFL `spi` | EFL only | Metadata from `lstat` or the enumeration call |
| `PlatformEntry` | EFL `spi` | EFL only | One enumerated name (native `OsString`) plus optional metadata |
| `PlatformRead` | EFL `spi` | EFL only | Raw bytes plus the observed file size, so EFL computes `eof` |
| `PlatformRoot` | EFL `spi` | EFL only | Root path, optional label, `RootKind` hint |
| `PlatformError` | EFL `spi` | EFL only | Classified OS failure without path context |
| `CursorState` | EFL `cursor` (private) | Nowhere | Parked listing: `dir`, `canonical_dir`, `include_hidden`, `Box<dyn DirCursor>`, `pending: VecDeque<Entry>`, `exhausted`, `last_used` |
| `LocalFsConfig` | EFL `provider` | App wiring | Page sizes, read cap, cursor TTL and capacity |

Field-level definitions follow in the SPI and `LocalFs` sections.

## SPI (low-level design)

```rust
//! spi.rs — the contract platform crates implement.

pub type PlatformResult<T> = std::result::Result<T, PlatformError>;

/// OS failure, classified, without path or provider context.
/// EFL adds the operation and the `VfsPath` when it converts to `EngineError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformError {
    NotFound,
    PermissionDenied,
    NotDirectory,
    IsDirectory,
    InvalidPath { reason: String },
    Unsupported { operation: String },
    Io { message: String },
}

impl PlatformError {
    /// Shared classification of `std::io::Error`, so both platforms agree.
    pub fn from_io(err: &std::io::Error) -> Self;
}

/// Synchronous access to one operating system's filesystem.
///
/// Every method may block. EFL calls them only from blocking threads.
pub trait PlatformFs: Send + Sync + 'static {
    /// Places a user can start browsing from, in priority order.
    fn roots(&self) -> PlatformResult<Vec<PlatformRoot>>;
    /// Opens a directory for streaming enumeration. Follows a symlink that
    /// names a directory, because opening a directory is navigation.
    fn open_dir(&self, path: &Path) -> PlatformResult<Box<dyn DirCursor>>;
    /// Metadata for `path` without following a final-component symlink.
    fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta>;
    /// Up to `max_bytes` bytes starting at `offset`. Follows symlinks.
    fn read_at(&self, path: &Path, offset: u64, max_bytes: u64) -> PlatformResult<PlatformRead>;
    /// The absolute path with every symlink resolved.
    fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf>;
}

/// A live directory enumeration. Dropping it releases the OS handle.
pub trait DirCursor: Send {
    /// Up to `max` entries. An empty vector means exhausted, and every later
    /// call also returns an empty vector.
    fn next_batch(&mut self, max: usize) -> PlatformResult<Vec<PlatformEntry>>;
}

pub struct PlatformEntry {
    pub name: OsString,               // native bytes, never lossy
    pub meta: Option<PlatformMeta>,   // Some when the platform gets it cheaply
}

pub struct PlatformMeta {
    pub kind: EntryKind,              // [MOR-5]
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    pub created: Option<SystemTime>,
    pub accessed: Option<SystemTime>,
    pub readonly: bool,
    pub hidden: bool,                 // platform rule: dotfile on Linux, attributes on Windows
    pub link_target: Option<PathBuf>, // read from the link, never followed
    pub on_disk_name: Option<OsString>, // stored final component, when the platform can read it
}

pub struct PlatformRead {
    pub bytes: Vec<u8>,
    pub file_size: u64,               // size observed during this read
}

pub struct PlatformRoot {
    pub path: PathBuf,                // absolute, native
    pub label: Option<String>,        // e.g. volume label; EFL falls back to the path
    pub kind: RootKind,               // [MOR-5] the platform knows Home vs Drive
}
```

### Obligations on a `PlatformFs` implementation

These go into the crate-level `//!` docs as the SPI contract for E3/E4 authors.

1. No method panics on any input. OS errors map through `PlatformError::from_io`
   unless the platform has a more precise classification.
2. `lstat` never follows the final component. Parent components may be resolved.
   When it can read the entry's stored final component without following it, it
   reports that spelling in `PlatformMeta::on_disk_name`; `None` means the
   platform makes no claim, and EFL uses the caller's spelling.
3. `DirCursor` never yields `.` or `..`, never returns more than `max` entries,
   and stays exhausted once it returns an empty batch.
4. `read_at` returns at most `max_bytes` bytes. An offset at or past the end
   returns empty bytes, not an error. A directory returns `IsDirectory`.
5. `canonicalize` and `roots` return absolute paths. A missing path returns
   `NotFound`.
6. `PlatformMeta.hidden` follows the platform's own rule. EFL never inspects
   names to guess.
7. No handles, descriptors, or OS types escape except inside a `DirCursor`,
   which EFL owns and drops.

`PlatformFs` is object-safe, so `LocalFs<dyn PlatformFs>` works.

### How to add a platform (for E3/E4)

Implement `PlatformFs` and `DirCursor`, then write a `FixtureFactory` that
materialises a `Fixture` on that platform's disk and call
`engine_fs_local::testing::run_contract_suite(&factory)` from an integration
test. Passing the suite with no unexpected skips is the definition of a
conforming platform.

## `LocalFs` (low-level design)

```rust
pub struct LocalFs<P: PlatformFs + ?Sized = dyn PlatformFs> {
    id: ProviderId,                 // [MOR-5]
    platform: Arc<P>,
    config: LocalFsConfig,
    cursors: Arc<CursorTable>,
}

pub struct LocalFsConfig {
    pub default_page_size: u32,     // 200
    pub max_page_size: u32,         // 1000
    pub max_read_bytes: u64,        // 16 MiB
    pub cursor_ttl: Duration,       // 60 s idle
    pub max_open_cursors: usize,    // 256
}

impl<P: PlatformFs + ?Sized> LocalFs<P> {
    pub fn new(id: ProviderId, platform: Arc<P>) -> Self;
    pub fn with_config(id: ProviderId, platform: Arc<P>, config: LocalFsConfig) -> Self;
}

#[async_trait]
impl<P: PlatformFs + ?Sized> Vfs for LocalFs<P> { /* below */ }  // [MOR-5]
```

### Common steps for every method

1. **Scope check, before any platform call.** If `path.provider() != &self.id`,
   return `InvalidPath { path: path.display(), reason: "path belongs to provider
   <other>, not <self>" }`. The `..`-escape check already happened in
   `VfsPath` [MOR-5]. A scope root narrower than the whole provider is not part
   of v0.1 (decision 20).
2. **Blocking dispatch.** `blocking(op, path, f)` gets the runtime with
   `tokio::runtime::Handle::try_current()`. With no runtime it returns
   `Internal` instead of panicking, which bare `spawn_blocking` would do. It
   moves an `Arc<P>` clone and owned inputs into the closure and maps
   `PlatformError` through `error::to_engine(op, path)`. A `JoinError` maps to
   `Internal` when the closure panicked and to `Cancelled` when the runtime
   shut down.
3. **No lock across `.await`.** `CursorTable` uses a `std::sync::Mutex` and is
   only touched in synchronous sections before and after the blocking call.

### `stat(path)`

```text
check_scope
meta = blocking("stat", path, |p| p.lstat(native))
if meta.kind == Symlink:
    name      = meta.on_disk_name or typed_name   // stored spelling when the platform reports it
    canonical = p.canonicalize(parent).join(name) // a link keeps its own name
else:
    canonical = p.canonicalize(native)                   // on-disk spelling, case included
name = canonical.file_name() or the typed name
Entry { path: path.clone(), id: identity(canonical), display_name: name, ..convert(meta) }
```

`lstat` runs first, so a missing entry reports `NotFound` for the requested
path, not for its parent. For a file or a directory the whole path is
canonicalised, which gives the on-disk spelling: two spellings of one entry share
an id, the id matches the one `list` derives from `canonical(folder) + name`, and
the display name is what is on disk rather than what the caller typed. A link
keeps its own final component, because resolving it would hand the link its
target's identity (MOR-6 decision 5). When the platform can read that component
without following the link it reports it in `on_disk_name`; otherwise the typed
name is all there is.

### `read(path, options)`

```text
check_scope
max  = min(options.max_bytes, config.max_read_bytes)
r    = blocking("read", path, |p| p.read_at(native, options.offset, max))
if r.bytes.len() > max  -> Internal("read: platform returned more than max_bytes")
eof  = options.offset.saturating_add(r.bytes.len()) >= r.file_size
```

`eof` is computed here, once, for every platform.

- **`max_bytes: 0` is a probe (AC-6).** It returns empty bytes and
  `eof = offset >= file_size`. It still opens the file, so a missing path is
  `NotFound` and a directory is `IsDirectory`. The same formula covers it with
  no special case.
- An offset past the end returns empty bytes with `eof: true`.
- A request above `max_read_bytes` is clamped. The caller sees `eof: false` and
  continues from the new offset.

### `list(dir, options)`

```text
check_scope
if options.follow_symlinks -> Unsupported("list.follow_symlinks")       // decision 16
limit  = clamp(options.limit.unwrap_or(default_page_size), 1, max_page_size)
source = match options.cursor {
    None        => Fresh,
    Some(token) => Resumed(cursors.checkout(token, dir, options.include_hidden)?),  // removes it from the table
}
(state, page) = blocking("list", dir, move |p| {
    state = match source { Fresh => open(p, dir, include_hidden)?, Resumed(s) => s }
    fill(p, &mut state, target = limit + 1)?        // +1 = look-ahead
    page  = state.pending.drain(..min(limit, state.pending.len()))
    Ok((state, page))
})
next_cursor = if state.pending.is_empty() && state.exhausted {
    None                             // state dropped here; DirCursor closes
} else {
    Some(cursors.checkin(state))     // mints a fresh single-use token
}
DirectoryPage { path: dir, entries: page, next_cursor }
```

```text
open(p, dir, include_hidden):
    canonical_dir = p.canonicalize(dir.native)
    cursor        = p.open_dir(dir.native)          // NotDirectory for a file
    CursorState { dir, canonical_dir, include_hidden, cursor, pending: [], exhausted: false }

fill(p, state, target):
    while state.pending.len() < target && !state.exhausted:
        want  = clamp(target - state.pending.len(), 64, max_page_size)
        batch = state.cursor.next_batch(want)?
        if batch.is_empty(): state.exhausted = true; break
        for e in batch:
            if e.name is "." or "..": continue                    // defensive, obligation 3
            meta = e.meta or match p.lstat(canonical_dir/e.name) {
                Err(NotFound) => continue,                       // vanished since readdir
                other         => other?,
            }
            if meta.hidden && !state.include_hidden: continue    // filter before paging
            state.pending.push_back(convert(dir.join(e.name), identity(canonical_dir/e.name), meta))
```

Properties of this algorithm:

- **Hidden filtering precedes pagination (AC-3).** Pages are filled from the
  visible stream, so a page is short only when the directory is exhausted.
- **No empty trailing page (AC-2).** The look-ahead entry decides
  `next_cursor`. With 200 entries and `limit: 100` the result is two pages, and
  the second has `next_cursor: None`.
- **No loss across batch boundaries.** Entries read past the page boundary stay
  in `pending` and lead the next page.
- **Bounded memory.** `pending` never exceeds `limit + max_page_size`.
- **One `lstat` per entry** when the cursor gives no metadata (MOR-6 decision
  2). Filling `meta` from `d_type` or `FindFirstFile` data is the first
  optimisation target, and needs no change in EFL.
- **Order** is whatever the platform yields. EFL does not sort.

A resumed token must match the request: the same `dir`, and the same
`include_hidden`, because changing the filter mid-stream would break coverage.
`limit` may change between pages. A mismatch, an unknown token, or an expired
token returns `InvalidPath { path: dir.display(), reason }` with reason
`"unknown or expired cursor"` or `"cursor belongs to a different listing"`.
engine-core has no cursor-specific variant (decision 5).

An error during `fill` drops the state, which closes the cursor. The token was
already consumed, so the caller restarts the listing.

### `roots()`

```text
raw = blocking("roots", -, |p| p.roots())
for r in raw:
    path = VfsPath::new(self.id, r.path)       // [MOR-5]; failure -> Internal (platform broke obligation 5)
    skip if a root with the same path was already seen    // dedupe, first wins
    Root { id: RootId::new("root-" + identity(path)), display_name: r.label or path.display(), path, kind: r.kind }
```

`RootId` is deterministic. The same root keeps the same id across calls and
restarts. Path-less errors from `roots` map to `Io { message: "roots: ..." }`
because `NotFound { path }` needs a path.

### `watch(path, options)`
> Superseded by the `engine-watch` spec: this section describes the placeholder, not the shipped watch.

Runs the scope check, then returns `EngineError::unsupported("watch")` [MOR-5].
It never panics and never returns an empty handle.

E6 adds an SPI method, roughly
`fn watch(&self, path: &Path, recursive: bool) -> PlatformResult<Box<dyn PlatformWatch>>`,
with EFL converting raw events to `ChangeEvent` and owning debounce. Adding it
now, before the event model is designed, would freeze a guess into the SPI, so
v0.1 only documents the plan (decision 21).

## Identity

```text
identity(file or directory) = EntryId::from_canonical_path(canonical(path))        // on-disk spelling
identity(link)              = EntryId::from_canonical_path(canonical(parent) / on_disk_name or typed_name)
```

- For a **file or a directory** the whole path is canonicalised, so the id follows
  the on-disk spelling: `Report.TXT` and `report.txt` share one id, and a path
  beyond `MAX_PATH` does not acquire a second one through an extended-length
  prefix.
- The **final component of a link is not resolved**, so a symlink's id comes from
  the link's parent plus the link's own name, never from its target (AC-9). The
  name is the platform's `on_disk_name` when it reports one; a platform that
  cannot read the stored spelling without following the link reports `None`, and
  the caller's spelling is used. Linux reports `None`; Windows reports the
  stored spelling from `FindFirstFileW`.
- Lexical spellings such as `a/./b/..` are normalised by `VfsPath` before EFL
  sees them [MOR-5].
- `Entry.path` keeps the caller's spelling (`dir.join(name)`), so navigation
  through a symlinked directory stays where the user went. `Entry.id` carries
  the canonical identity (decision 17), and `Entry.display_name` carries the
  on-disk spelling.

`list` derives the id from `canonical(folder) + enumerated name`; `stat` from
`canonical(path)`. Both hash the same string, which is what keeps them in
agreement — asserted for every listed entry by the contract suite, including a
fixture whose full path exceeds `MAX_PATH`.

## Conversion

`convert(path, id, name, meta) -> Entry`:

| Field | Rule |
|---|---|
| `display_name` | `name.to_string_lossy()`. Lossy for display only; `path` keeps the native `OsString` |
| `kind` | `meta.kind` |
| `size` | `meta.size` when `kind == File`, otherwise `None` (engine.md §4.3) |
| `modified_at` / `created_at` / `accessed_at` | `SystemTime` → signed Unix ms. Pre-epoch times become negative values. Values beyond the `i64` ms range become `None` |
| `readonly`, `hidden` | Copied |
| `symlink_target` | `link_target.display()` (lossy) when `kind == Symlink`, otherwise `None` |

## Error handling

`error::to_engine(err, op, path)`. `op` is a static name: `"stat"`, `"read"`,
`"list"`, `"roots"`, `"watch"`.

| `PlatformError` | `EngineError` |
|---|---|
| `NotFound` | `NotFound { path }` |
| `PermissionDenied` | `PermissionDenied { path }` |
| `NotDirectory` | `NotDirectory { path }` |
| `IsDirectory` | `IsDirectory { path }` |
| `InvalidPath { reason }` | `InvalidPath { path: path.display(), reason: "{op}: {reason}" }` |
| `Unsupported { operation }` | `Unsupported { operation: "{op}: {operation}" }` |
| `Io { message }` | `Io { message: "{op} {path}: {message}" }` |

`PlatformError::from_io(&io::Error)`:

| `io::ErrorKind` | `PlatformError` |
|---|---|
| `NotFound` | `NotFound` |
| `PermissionDenied` | `PermissionDenied` |
| `NotADirectory` | `NotDirectory` |
| `IsADirectory` | `IsDirectory` |
| `InvalidInput`, `InvalidFilename` | `InvalidPath { reason: err.to_string() }` |
| `Unsupported` | `Unsupported { operation: err.to_string() }` |
| anything else | `Io { message: err.to_string() }` |

Both mappings are total: every input has exactly one output and neither
function can panic.

## Concurrency and cancellation

- `LocalFs` is `Send + Sync`. Concurrent calls are independent. Two concurrent
  requests with the same cursor token cannot both resume it: the first
  `checkout` removes it, and the second gets `"unknown or expired cursor"`.
- **Dropped `list` future (AC-11).** Dropping the future drops the
  `JoinHandle`, so the caller is released immediately. A running
  `spawn_blocking` closure cannot be interrupted. It finishes its current
  `next_batch` or `lstat`, then its return value, including the `CursorState`
  and the `DirCursor`, is dropped and the OS handle closes. The token was
  checked out before dispatch, so it is already invalid. No state is corrupted
  and nothing panics.
- **Abandoned pagination.** A caller that stops paging leaves a parked
  `CursorState`. It is evicted when idle longer than `cursor_ttl`, or as the
  least recently used entry when the table reaches `max_open_cursors`. The
  sweep runs lazily on each `list` call, so EFL needs no background task and no
  tokio timer. Evicted states are moved out of the lock before they are
  dropped.
- **Clock.** `CursorTable` reads time through a crate-private `Clock` trait.
  Unit tests use a manual clock to test TTL without sleeping.
- **Tokens.** A token is 32 lowercase hex characters: a 64-bit counter plus a
  64-bit hash of it under a per-table `RandomState`. Tokens are single-use,
  opaque, and never encode a path. They are not a security boundary: in v0.1
  the whole process shares one trust level (decision 4).

## Testing strategy

### `testing` feature (public, reusable)

- **`FakePlatform`.** An in-memory tree with no disk access, built with a
  builder:
  `FakePlatform::builder().dir("a").file("a/x.txt", b"12345678").symlink("a/l", "a/x.txt").hidden("a/.h").deny("secret")`.
  Paths are relative to `FakePlatform::root()`, which is `/` on Unix and `C:\`
  on Windows, so the fake runs on both CI targets. Builder options control
  batch sizes per `next_batch` call, so tests can stress buffering, and
  whether entries carry `meta` or force a per-entry `lstat`. Non-UTF-8 names
  use raw bytes on Unix and an unpaired UTF-16 surrogate on Windows.
- **Decorators**, which wrap any `PlatformFs` so the suite needs no knowledge
  of the platform:
  - `CountingPlatform<P>` records every call with its path. It proves "platform
    never invoked" for AC-7 and "no call follows the link" for AC-4: no
    `read_at` call, and no `canonicalize` on the link path.
  - `GatedPlatform<P>` blocks `next_batch` on a gate and counts `DirCursor`
    drops. Used for AC-11.
- **`Fixture`**: test content as data (`Dir`, `File { bytes, hidden }`,
  `Symlink { target }`, `Denied`, `RawName`).
- **`FixtureFactory`**: `fn build(&self, &Fixture) -> FixtureEnv<P>` and
  `fn capabilities(&self) -> Capabilities { symlinks, permission_denied,
  non_utf8_names, controlled_roots }`. The fake supports everything. A real
  platform reports what its environment allows. For example, Linux CI running
  as root cannot produce `PermissionDenied`.
- **`run_contract_suite(&factory) -> SuiteReport`** runs every case and
  returns `{ passed, skipped: [(case, reason)] }`. A failing case panics with
  its name. A skipped case is listed, never silently passed. Calling this one
  function is the whole API for AC-16.

### Contract cases

| Case | AC | Needs capability |
|---|---|---|
| `roots_have_ids_kind_and_provider` | 1 | `controlled_roots` for exact counts; otherwise invariants only |
| `paging_covers_directory_exactly` (250 entries / limit 100 → 100, 100, 50) | 2 | — |
| `paging_exact_multiple_has_no_empty_page` (200 / 100) | 2 | — |
| `hidden_filter_fills_full_pages` (150 entries, every second hidden, limit 10) | 3 | — |
| `symlinks_reported_not_followed` (list and stat) | 4 | `symlinks` |
| `read_respects_bounds` (8 bytes: 4/2, 6/100, 8/any) | 5 | — |
| `read_directory_is_is_directory` | 5 | — |
| `read_zero_bytes_probes_eof` | 6 | — |
| `foreign_provider_path_never_reaches_platform` (all five methods) | 7 | — |
| `missing_path_is_not_found` | 8 | — |
| `denied_path_is_permission_denied` | 8 | `permission_denied` |
| `identity_ignores_spelling` | 9 | — |
| `identity_through_symlinked_dir_matches` | 9 | `symlinks` |
| `symlink_identity_uses_link_parent` | 9 | `symlinks` |
| `non_utf8_names_survive_listing` | 10 | `non_utf8_names` |
| `dropped_list_closes_cursor_and_invalidates_token` | 11 | — (uses `GatedPlatform`) |
| `watch_is_unsupported` | 12 | — — superseded by the `engine-watch` spec |
| `stale_or_mismatched_cursor_is_rejected` | design | — |

All cases compare entries by sorted name or as sets, never by enumeration
order.

### Where each run happens

| Run | Location | Notes |
|---|---|---|
| Unit | `src/**` `mod tests` | Conversion (each optional field absent and present), error tables, `CursorTable` TTL and LRU with a manual clock, token format, `limit` clamping, `eof` formula |
| Contract, fake | `tests/contract_fake.rs` | Expects zero skipped cases |
| Contract, real disk | `tests/contract_std.rs` | See below |
| Property | `tests/properties.rs` | Uses the fake (see Correctness properties) |

The real-disk run uses `StdPlatform`, a throwaway `std::fs` test double in
`tests/support/`. It is not public API. Its factory writes each fixture into a
unique temp dir and removes it on drop. Hidden files use a dot prefix on Unix
and `OpenOptionsExt::attributes(FILE_ATTRIBUTE_HIDDEN)` on Windows. It covers
at least ACs 2, 3, 5, 9 and 10, which shows the suite is not fake-specific.

Fixtures are generated at test time rather than checked into
`tests/fixtures/`. Git cannot portably store non-UTF-8 names, symlinks on
Windows, or permission-denied directories (decision 19).

## Correctness properties

Each property is a proptest in `tests/properties.rs` against `FakePlatform`,
with generated batch sizes.

- **P1 — Pagination coverage.** Generate N entries (N in 0..600), a hidden
  mask, `include_hidden`, `limit` (None, 0, or 1..1500) and a batch-size
  pattern, then page to exhaustion. Then:
  - The pages joined together equal the visible set, compared as multisets of
    native names, with no duplicates and no omissions.
  - Every page except the last holds exactly `clamp(limit)` entries.
  - The last page is empty only if the visible set is empty.
  - `next_cursor` is `None` exactly on the last page.
  - When `include_hidden` is false, no entry has `hidden == true`.
- **P2 — Identity stability.** For an entry path p and generated spellings of
  it (inserted `.`, `x/..`, doubled separators, a trailing separator, or access
  through a symlinked parent directory), `stat` and `list` return the same
  `EntryId`. For a symlink entry, the id equals the identity of
  `canonical(parent)/name` and differs from the target's id.
- **P3 — Read bounds.** For a file of length n (0..4096), offset o (0..5000)
  and `max_bytes` m (0..5000, with `max_read_bytes` lowered in the test):
  `bytes == content[min(o,n) .. min(o+min(m,cap), n)]`, and
  `eof ⇔ o + |bytes| ≥ n`.
- **P4 — Error mapping totality.** For every `PlatformError` (generated
  strings), every op, and every path, `to_engine` returns the variant in the
  table above without panicking. Io, Unsupported, and InvalidPath messages
  contain the op. For every `io::ErrorKind` (enumerated), `from_io` returns
  the classified variant without panicking.
- **P5 — Timestamp conversion.** For a `SystemTime` within the representable
  range, the converted ms equals the signed duration from `UNIX_EPOCH`
  truncated to ms. Times outside the range become `None`.
- **P6 — Native name round trip.** For generated non-UTF-8 names (bytes on
  Unix, u16 on Windows), `Entry.path.as_path().file_name()` [MOR-5] equals the
  original `OsString`, and `display_name` equals its lossy form.

## Acceptance criteria traceability

| AC | Design element | Evidence |
|---|---|---|
| 1 Roots | `roots()`, `RootId` rule | `roots_have_ids_kind_and_provider` |
| 2 Paging | `list` fill + look-ahead | contract paging cases, P1 |
| 3 Hidden before paging | `fill` filter | `hidden_filter_fills_full_pages`, P1 |
| 4 Symlinks | `lstat` semantics, `convert` | `symlinks_reported_not_followed` |
| 5 Read bounds | `read` + `eof` formula | `read_respects_bounds`, `read_directory_is_is_directory`, P3 |
| 6 `max_bytes: 0` | probe semantics, SPI docs | `read_zero_bytes_probes_eof` |
| 7 Scope | common step 1 | `foreign_provider_path_never_reaches_platform` |
| 8 Missing / denied | error tables | `missing_path_is_not_found`, `denied_path_is_permission_denied`, P4 |
| 9 Identity | [Identity](#identity) | identity cases, P2 |
| 10 Non-UTF-8 | `PlatformEntry.name: OsString`, lossy `display_name` | `non_utf8_names_survive_listing`, P6 |
| 11 Cancellation | checkout before dispatch, drop closes cursor, TTL | `dropped_list_closes_cursor_and_invalidates_token`, unit `abandoned_cursor_expires_after_ttl` |
| 12 Watch | `watch()` | `watch_is_unsupported` — superseded by the `engine-watch` spec |
| 13 fmt / clippy | — | `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`, with actual output reported |
| 14 Dependencies | Manifest | `cargo tree -p engine-fs-local -e normal --depth 1` shows only engine-core, async-trait, tokio; engine-core diff is empty |
| 15 Docs | `#![warn(missing_docs)]`, which clippy `-D warnings` turns into an error | clippy run |
| 16 Reusable suite | `run_contract_suite` | Called from both `contract_fake.rs` and `contract_std.rs` |

## Decisions to confirm

Recommended defaults. Veto or change any of them before tasks are written.

| # | Question | Recommended default | Why |
|---|---|---|---|
| 1 | SPI error type | `PlatformError` without path context, not `engine_core::Result` (deviates from MOR-6 step 2) | Platforms never handle `ProviderId` or `VfsPath`. EFL adds op + path in one place, which makes P4 a clean property |
| 2 | SPI argument type | `&Path` (story says owned) | The closure already owns the `PathBuf`. Borrowing is idiomatic for a sync trait |
| 3 | Cursor TTL / capacity | 60 s idle, 256 cursors, LRU when full, lazy sweep | Covers a user scrolling slowly. Caps abandoned handles without a background task |
| 4 | Token format | Single-use, 32 hex chars, counter + `RandomState` hash | Opaque, never encodes paths, no `rand` dependency. Not a security boundary in v0.1 |
| 5 | Bad cursor error | `InvalidPath` with a specific reason | engine-core is frozen. An `InvalidCursor` variant goes to Follow-ups |
| 6 | `DirCursor` close | `Drop` only, no `close()` | One release path, so it cannot be forgotten |
| 7 | Dropped `list` future | Blocking call finishes, then the state drops; the token is already consumed | `spawn_blocking` cannot be aborted. This never leaks or corrupts state |
| 8 | Error mid-listing | Cursor closed, token invalid, caller restarts | Avoids resuming from an unknown position |
| 9 | `max_bytes: 0` | Probe: empty bytes, `eof = offset >= size`, still validates the path | Falls out of the general formula with no special case |
| 10 | Read cap | `max_read_bytes` = 16 MiB, clamped silently | Bounded memory (engine.md §8). The caller continues by offset |
| 11 | Page size | Default 200, max 1000. `limit` clamped to `[1, max]`, so `Some(0)` behaves as 1 | No variant fits rejecting 0. An empty page with a cursor would let a caller loop forever |
| 12 | Hidden rule | Platform sets `PlatformMeta.hidden`. This field is the "hidden derivation hook" | Linux and Windows rules differ. EFL stays rule-free |
| 13 | Per-entry `lstat` failure in `list` | `NotFound` skips the entry. Any other error fails the page | Handles the readdir/lstat race. Degraded entries are left to E7 |
| 14 | Roots | Platform supplies `RootKind`. `RootId = "root-" + hex(path)`. Dedupe by path, first wins | Only the platform knows Home vs Drive. Ids stay stable across runs |
| 15 | Io message | `"{op} {path}: {detail}"` | engine.md §8 asks for operation and path context |
| 16 | `follow_symlinks: true` | `Unsupported("list.follow_symlinks")` in v0.1 | Not in the ACs. The SPI has no following `stat` |
| 17 | `Entry.path` vs `Entry.id` | Path keeps the caller's spelling; id uses the canonical parent | Navigation through symlinked dirs stays where the user went, while identity stays unique |
| 18 | Runtime failures | No runtime → `Internal`. Panicked closure → `Internal`. Runtime shutdown → `Cancelled` | No panics, and the variants mean what they say |
| 19 | Fixtures | Generated into temp dirs at test time, not committed to `tests/fixtures/` | Git cannot hold these fixtures portably |
| 20 | Scope root | Provider-id check only. No narrower root in v0.1 | AC-7 needs only this. `VfsPath` already blocks `..` escape |
| 21 | Watch SPI hook | Documented plan, no trait method yet | Avoids freezing a guess before E6 designs events — superseded by the `engine-watch` spec |
| 22 | tokio features | `rt` only (story says `rt`, `sync`) | `CursorTable` uses `std::sync::Mutex` and never holds it across `.await` — superseded by the `engine-watch` spec, which adds `sync` |
| 23 | Building before MOR-5 merges | Base the MOR-6 branch on the MOR-5 branch (rebase or merge) | The current branch has an empty engine-core and no `async-trait` in the workspace, so EFL cannot compile without MOR-5 |

## Follow-ups (not in this story)

- engine-core: an `InvalidCursor` error variant, and doc wording on
  `EntryId::from_canonical_path` that allows a canonical parent plus a final
  name.
- engine-core: a `follow_symlinks` option on `stat`, the spec gap recorded by
  MOR-6 decision 5.
- E3/E4: fill `PlatformEntry.meta` from the enumeration call to remove the
  per-entry `lstat`.
- E6: `PlatformFs::watch` and the event conversion described above.
  > Superseded by the `engine-watch` spec.
- E7: degraded entries instead of failing a page on a single unreadable entry;
  long-path and large-directory hardening.
- After MOR-5 merges: recheck every [MOR-5] item in the table above.

## Related documents

- [Engine specification](../../../docs/specs/engine.md)
- [Plugin runtime design](../plugin-runtime/design.md)
