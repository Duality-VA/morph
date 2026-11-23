# Engine Specification — Core Filesystem Data Layer

**Status:** Draft v0.1  
**Scope:** Engine core only  
**Platforms:** Linux and Windows  
**Last updated:** 2026-11-17

---

## 1. Purpose

The engine core provides a platform-independent, read-only interface to filesystem data. It is the data foundation for higher layers. It does not render UI, load plugins, or mutate files in this version.

The core must answer questions such as:

- What filesystem roots are available?
- What entries exist in a directory?
- What metadata describes a file or folder?
- Can I read the bytes of a file?
- What changed in a directory?

It must answer them through one common contract, with Linux and Windows behavior implemented behind that contract.

## 2. Scope

### In scope

- Filesystem root discovery
- Directory enumeration
- Entry metadata (`stat`)
- Bounded raw file reads
- Path normalization, identity, and validation
- Typed error mapping
- Pagination for large directories
- Optional change notifications
- Common interfaces plus Linux and Windows implementations
- DTOs suitable for a future plugin boundary

### Out of scope

- View rendering, UI components, and layout
- Plugin loading, Lua runtime, and plugin API
- File mutations: create, rename, copy, move, delete, trash
- Clipboard, drag/drop, and OS shell integration
- Search, indexing, and caching
- Icons, thumbnails, and file-type detection
- Metadata extraction such as PDF, EXIF, git, or LSP data
- Remote, archive, and virtual filesystem providers
- ACL editing and advanced permission management
- File content parsing or text decoding

## 3. Platform strategy

The project targets both Linux and Windows. The common contract must not be shaped around one operating system.

```text
engine-platform-linux    ---\
                              \
                               +-->  PlatformFs  -->  engine-fs-local
                              /                            |
engine-platform-windows  ---/                             |
                                                         |
                            Vfs                          |
                                                         v
                                                    engine-core
```

Dependency direction: platform crates implement `PlatformFs`, `engine-fs-local`
implements `Vfs` on top of it, and `engine-core` defines the contracts without
depending on either.

### 3.1 Dependency rule

- `engine-core` contains no platform-specific code and no UI or plugin dependencies.
- `engine-fs-local` contains shared local-filesystem behavior that is genuinely portable. It defines the internal `PlatformFs` SPI.
- `engine-platform-linux` and `engine-platform-windows` contain the OS-specific parts and implement `PlatformFs`.
- Platform crates may depend on `engine-core` and `engine-fs-local`; `engine-core` must never depend on a platform crate.

### 3.2 Platform-specific boundary

OS differences should be isolated behind a `PlatformFs` contract rather than duplicated throughout the provider.

Typical platform-specific responsibilities:

- Root and volume discovery
- Path conversion and native path handling
- Attribute mapping
- Symlink and reparse-point handling
- Change notification implementation
- Mapping OS errors to `EngineError`

The shared local provider can implement listing, `stat`, and bounded reads using portable APIs, delegating only the OS-specific pieces.

## 4. Data model

These are the engine's canonical data types. The future plugin boundary will project them into serializable DTOs using opaque IDs and display strings. Raw native handles and platform-specific objects never cross that boundary.

### 4.1 Identity and paths

```rust
pub struct ProviderId(String);   // opaque; construct with ProviderId::new

pub struct EntryId(String);      // "<provider>:<native path>", both hex

pub struct RootId(String);       // opaque; construct with RootId::new

pub struct VfsPath {
    // Provider and native path are both private.
    provider: ProviderId,
    inner: std::path::PathBuf,
}
```

Rules:

- `EntryId` is opaque and provider-scoped. Its key is the provider id and the
  canonical path, each hex-encoded and joined by `-`, so the same native path
  reported by two providers produces two identities. The separator is `-` rather
  than `:` because `:` is illegal in NTFS filenames, so an id can be used as a
  cache-file name on Windows. The encoding lives in one function so it can be
  versioned.
- `VfsPath` is an opaque handle to a provider path. It is not a UI string.
- Display names and path hints are lossy UTF-8 strings for presentation only.
- Operations use `EntryId` or `VfsPath`, never a display string.
- The identity key is derived from a symlink-resolved path in v0.1; native file
  IDs, which would also survive renames and hard links, are a future improvement.
- A link's final component is the one exception: resolving it would give the link
  its target's identity. The platform reports the link's own stored component
  when it can read it without following the link; a platform that cannot makes no
  claim, and the caller's spelling is used. Files and directories stay fully
  resolved.
- Non-UTF-8 names on Linux must not be corrupted. The engine keeps the native path internally and exposes a lossy display name. `VfsPath::file_name` returns the native `OsStr`; `display_name` is the lossy form.

### 4.2 Root

```rust
pub struct Root {
    pub id: RootId,
    pub display_name: String,
    pub path: VfsPath,
    pub kind: RootKind,
}

pub enum RootKind {
    Home,
    Filesystem,
    Drive,
    Removable,
    Network,
}
```

### 4.3 Entry

```rust
pub struct Entry {
    pub id: EntryId,
    pub path: VfsPath,
    pub display_name: String,
    pub kind: EntryKind,
    pub size: Option<u64>,
    pub modified_at: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    pub accessed_at: Option<Timestamp>,
    pub readonly: bool,
    pub hidden: bool,
    pub symlink_target: Option<String>,
}

pub enum EntryKind {
    File,
    Directory,
    Symlink,
    Other,
}

pub struct Timestamp(pub i64); // Unix epoch milliseconds, UTC
```

Notes:

- `size` is `None` when the platform does not report it or the entry is not a regular file.
- `created_at` may be unavailable on some Linux filesystems.
- `symlink_target` is a display hint, not a navigation handle.
- Full permissions, ACLs, owners, and groups are deferred.

### 4.4 Directory page

```rust
pub struct DirectoryPage {
    pub path: VfsPath,
    pub entries: Vec<Entry>,
    pub next_cursor: Option<String>,
}
```

The engine does not sort entries. Sorting, grouping, and filtering are not engine responsibilities. Providers may return entries in whatever order the OS supplies.

### 4.5 File read result

```rust
pub struct FileReadResult {
    pub bytes: Vec<u8>,
    pub eof: bool,
}
```

File reads return raw bytes. Text decoding, encoding detection, and parsing are not engine responsibilities.

### 4.6 Change event

```rust
pub enum ChangeEvent {
    Created { entry: Entry },
    Modified { entry: Entry },
    Removed { id: EntryId, path: VfsPath },
    Renamed {
        old_id: EntryId,
        old_path: VfsPath,
        new_entry: Entry,
    },
    RescanRequired { path: VfsPath },
}
```

Each event carries **state to apply** — the `Entry`, `EntryId`, and `VfsPath`
values — together with a **presentation hint**: whether an upsert is `Created`
or `Modified`, and whether it is a `Renamed`. A correct consumer relies only on
the state; the hint lets a view highlight a new entry or keep its selection on a
moved one.

The apply rule, over a consumer-held map from `EntryId` to `Entry` built from
`list`:

| Event | Apply as |
|---|---|
| `Created { entry }`, `Modified { entry }` | upsert `entry` by `entry.id`, replacing any entry held under that id |
| `Removed { id, .. }` | delete `id`; no effect when the map holds no entry under it |
| `Renamed { old_id, new_entry, .. }` | delete `old_id` (no effect when absent), then upsert `new_entry` by `new_entry.id`, in that order |
| `RescanRequired { path }` | list `path` again and replace the map with that listing, discarding every entry held before |

`Created` and `Modified` are the same operation for a correct consumer.

A consumer opens the watch **before** listing the directory. Changes made
between the two calls are harmless: applying them to the newer listing leaves
the map unchanged.

`RescanRequired` is emitted for exactly these causes:

1. an operating-system watcher overflow;
2. a full provider queue to the consumer;
3. more than the window's name cap (4096) in one delivery window;
4. a delivery `lstat` error other than `NotFound`;
5. the watched directory deleted, moved, or unmounted, or no longer at its
   path.

The stream ends after cause 5, and stays open after causes 1 to 4.

### 4.7 Errors

```rust
pub type Result<T> = std::result::Result<T, EngineError>;

#[non_exhaustive]
pub enum EngineError {
    NotFound { path: VfsPath },
    PermissionDenied { path: VfsPath },
    // Holds a String on purpose: this variant reports inputs that failed to
    // become a VfsPath, so no valid handle exists to carry.
    InvalidPath { path: String, reason: String },
    NotDirectory { path: VfsPath },
    IsDirectory { path: VfsPath },
    Unsupported { operation: String },
    Io { kind: IoKind, message: String },
    Cancelled, // reserved for E7 cancellation; nothing produces it in v0.1
    Internal { message: String },
}

#[non_exhaustive]
pub enum IoKind {
    DiskFull,
    ReadOnly,
    TimedOut,
    Busy,
    Other,
}
```

Rules:

- Errors are typed and stable. Plugins and UI should not parse error strings.
- Platform errors map to these variants at the platform boundary.
- `Io` is the fallback for unclassified OS failures. `kind` is what callers
  branch on — "disk full" and "device went away" need different responses, and a
  message string cannot be matched. `message` is for humans only and never holds
  a raw platform error type.
- `EngineError` is `#[non_exhaustive]`: the plugin boundary needs additive
  variants, not breaking ones.

## 5. Core interface

```rust
#[async_trait]
pub trait Vfs: Send + Sync {
    fn provider_id(&self) -> &ProviderId;

    async fn roots(&self) -> Result<Vec<Root>>;

    async fn list(
        &self,
        path: &VfsPath,
        options: ListOptions,
    ) -> Result<DirectoryPage>;

    async fn stat(&self, path: &VfsPath) -> Result<Entry>;

    async fn read(
        &self,
        path: &VfsPath,
        options: ReadOptions,
    ) -> Result<FileReadResult>;

    async fn watch(
        &self,
        path: &VfsPath,
        options: WatchOptions,
    ) -> Result<WatchHandle>;
}
```

The trait is object-safe: the application holds `Box<dyn Vfs>` and selects a
provider at runtime. `async-trait` boxes the futures to make that possible.
`stat` is in the trait even though the MOR-5 story lists only roots/list/read/watch;
every provider needs it and the shell uses it for the selected entry.

The exact async-trait mechanism is an implementation detail. The semantic contract is what matters: all potentially blocking work is asynchronous from the caller's perspective.

### 5.1 Listing options

```rust
pub struct ListOptions {
    pub include_hidden: bool,
    pub follow_symlinks: bool,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}
```

- `include_hidden` defaults to `false`.
- `follow_symlinks` defaults to `false`.
- `cursor` is opaque and returned by the provider.
- `limit` bounds a page. The provider chooses a sensible default when omitted.

### 5.2 Read options

```rust
pub struct ReadOptions {
    pub offset: u64,
    pub max_bytes: u64,
}
```

Reads are bounded. The engine must not load an arbitrarily large file into memory by default.

### 5.3 Watch options

```rust
pub struct WatchOptions {
    pub recursive: bool,
    pub debounce_ms: Option<u64>,
}
```

For `LocalFs`:

- `debounce_ms: None` means `watch_debounce_default`, 100 ms by default.
- `debounce_ms: Some(n)` is clamped to the range 10 ms through
  `watch_debounce_max` (2 s by default). `Some(0)` through `Some(9)` therefore
  mean 10 ms.
- A delivery window is flushed no later than ten times the effective debounce
  (the `Max_Latency` cap) after it opens, even under continuous changes.
- `recursive: true` returns `Unsupported` with operation `watch.recursive`
  before any platform call. A provider that cannot support recursive watching
  returns `Unsupported` the same way.
- Hidden entries are delivered like any other, with `Entry.hidden` set.
  `WatchOptions` has no field that filters them.
- A consumer that hides hidden entries treats an upsert (`Created`, `Modified`,
  or `Renamed.new_entry`) whose `Entry.hidden` is true as a delete of that
  entry's id, and applies `Removed` and `Renamed.old_id` unchanged.

### 5.4 Watch handle

```rust
pub struct WatchHandle {
    // Provider-specific internals: a boxed WatchStream.
}

impl WatchHandle {
    pub async fn next(&mut self) -> Option<Result<ChangeEvent>>;
    pub fn close(&mut self);
}

#[async_trait]
pub trait WatchStream: Send {
    async fn next(&mut self) -> Option<Result<ChangeEvent>>;
    fn close(&mut self);
}
```

`WatchStream` is a second public trait because a provider owns the actual
subscription while the handle stays a thin wrapper. Its nesting is part of the
contract and easy to invert:

- `None` — the stream is finished for good.
- `Some(Err(_))` — this step failed; the stream may still produce events.

For `LocalFs`, `next()` returns `None` in exactly three cases: on every call
after `close()`; after the `RescanRequired` that follows the watched directory
being deleted, moved, or unmounted, or the liveness probe failing; and after the
single `Some(Err(_))` that follows a failure of the platform watch or a panic of
the watch thread. A `Some(Err(EngineError::Internal))` for an invalid name
reported by the platform leaves the stream open.

`close()` and dropping the handle do not block: they return within 100 ms and
never wait for the watch thread. The operating-system watch is released, and the
watch thread exits, within 5 s after `close()` or drop.

Implementations MUST release the operating-system watch when dropped: an
inotify watch descriptor on Linux, a `ReadDirectoryChangesW` request on Windows.
Dropping the handle must stop the underlying watch, and `close()` must be safe to
call twice.

## 6. Functional requirements

| ID | Requirement | Priority |
|---|---|---|
| E-FS-001 | Discover filesystem roots and return them as `Root` DTOs | Must |
| E-FS-002 | List directory entries with pagination support | Must |
| E-FS-003 | Return metadata for a file, directory, or symlink | Must |
| E-FS-004 | Read raw file bytes with offset and size bounds | Must |
| E-FS-005 | Include or exclude hidden entries based on options | Must |
| E-FS-006 | Report symlinks without following them by default | Must |
| E-FS-007 | Normalize and validate paths; reject traversal outside the provider scope | Must |
| E-FS-008 | Map platform errors to typed `EngineError` variants | Must |
| E-FS-009 | Preserve non-UTF-8 filenames on Linux | Must |
| E-FS-010 | Support Windows drive roots and long paths | Must |
| E-FS-011 | Emit change events or `RescanRequired` for watched directories | Should — implemented by `LocalFs` for non-recursive watches on Linux and Windows |
| E-FS-012 | Support cancellation of long-running requests | Should |
| E-FS-013 | Run the same contract tests on Linux and Windows CI | Must |
| E-FS-014 | Keep `engine-core` free of UI, plugin, and platform dependencies | Must |

## 7. Platform-specific requirements

### 7.1 Linux

- Discover `/`, the user home directory, and mounted filesystems where practical.
- Treat names as byte sequences internally; expose lossy UTF-8 display strings.
- Treat dotfiles as hidden.
- Report symlinks and their targets without following them by default.
- Reject a path whose bytes reach `PATH_MAX` (4096) with `InvalidPath` before
  the syscall, so `stat`, `list`, `read` and `watch` agree; never truncate or
  resolve a different path.
- Watching uses the safe `rustix` inotify API.
- The registered mask is exactly `IN_CREATE | IN_DELETE | IN_MODIFY |
  IN_ATTRIB | IN_CLOSE_WRITE | IN_MOVED_FROM | IN_MOVED_TO | IN_DELETE_SELF |
  IN_MOVE_SELF | IN_ONLYDIR | IN_DONT_FOLLOW | IN_EXCL_UNLINK`. `IN_ACCESS`,
  `IN_OPEN`, and `IN_CLOSE_NOWRITE` are excluded, so a consumer's own reads
  never produce events.
- `IN_Q_OVERFLOW` produces `RescanRequired`.
- A directory on a mount whose type is in the network filesystem set returns
  `Unsupported` with operation `watch.network_filesystem`.
- A rename of an ancestor of the watched directory, which inotify does not
  report, is detected by the liveness probe within one `watch_liveness_interval`
  (2 s by default) and ends the stream after `RescanRequired`.
- Each watch uses its own inotify instance.
- Report `created_at` only when the filesystem provides it.

### 7.2 Windows

- Discover drive letters and the user home directory.
- Support long paths and the `\\?\` prefix where required.
- Query a volume label for a fixed or removable drive. Do not query a mapped
  network drive or an optical drive: a disconnected share or empty optical media
  can stall startup. Run every label query with `SEM_FAILCRITICALERRORS` so it
  cannot raise a system dialog.
- Keep plain paths inside the engine and rewrite an absolute disk or UNC path to
  its `\\?\` form immediately before each OS call, so names Win32 rewrites (a
  trailing dot or space, device names such as `nul.txt`) remain reachable. A path
  still containing `..` is not converted, because the verbatim namespace reads it
  literally.
- Hidden is `FILE_ATTRIBUTE_HIDDEN` alone. `FILE_ATTRIBUTE_SYSTEM` is metadata,
  not hiddenness, so `C:\Windows\Fonts` stays visible, as it is in Explorer.
- `FILE_ATTRIBUTE_READONLY` is a file rule. On a folder it records a
  `desktop.ini` customisation, not read-only access, so a folder never reports
  `readonly` from that bit.
- Handle reparse points, junctions, and symlinks without following them by default.
- Treat path comparison as case-insensitive where Windows does.
- Watching uses the `notify` 9.0 `ReadDirectoryChangesW` backend,
  non-recursive.
- Both overflow forms produce `RescanRequired`: a completion with zero bytes,
  and `ERROR_NOTIFY_ENUM_DIR`.
- `ERROR_INVALID_FUNCTION` returns `Unsupported` with operation
  `watch.filesystem`.
- The watched directory is opened with the share mode `FILE_SHARE_READ |
  FILE_SHARE_WRITE | FILE_SHARE_DELETE`.
- While a watch is open on a directory, Windows refuses to rename that
  directory's parent (`Access denied`), because the watch holds a handle inside
  it. Deleting the parent, and renaming or deleting the watched directory
  itself, still work.
- Defer ACL and owner details.
- Verbatim paths (`\\?\`) are accepted by `VfsPath` but not lexically folded: the OS
  reads their `..` literally, so folding would change their meaning. A provider that
  needs long-path support normalises the path before constructing a handle.

### 7.3 Shared behavior

- The same `Vfs` contract applies on both platforms.
- DTO shapes and error variants are identical.
- Pagination semantics are identical.
- Differences are limited to root discovery, native path handling, attribute mapping, and watching.
- `VfsPath::resolve` clamps `..` at its floor and rejects absolute names passed to
  `join`. Traversal is therefore **absorbed, not reported**: it does not raise an
  error. Providers must call `is_within` against the session root before touching
  the OS (E-FS-007); `resolve` is not a security check on its own.

## 8. Non-functional requirements

- **Non-blocking:** filesystem I/O must not block the application event loop.
- **Bounded memory:** directory listing and file reads must respect page and byte limits.
- **Cancellation:** long-running requests should be cancellable without corrupting state.
- **No panics on input:** malformed paths, denied permissions, and missing files return errors.
- **Deterministic tests:** tests sort entries explicitly rather than depending on OS ordering.
- **Observability:** errors include the operation and path context needed for diagnosis.
- **No caching in v0.1:** correctness first. A cache may be added behind the provider contract later.
- **No raw platform types in core DTOs:** platform details stay behind the platform boundary.

## 9. Testing and acceptance

### 9.1 Test layers

- **Contract tests:** run the same test suite against every provider implementation.
- **Fake provider tests:** validate DTOs, pagination, cancellation, and error behavior without touching disk.
- **Platform integration tests:** exercise real Linux and Windows filesystems.
- **Property-based tests:** path normalization, pagination invariants, and error mapping.
- **CI matrix:** Linux and Windows must both run the contract and integration suites.

### 9.2 Fixtures

At minimum, test:

- Empty directories
- Files and nested directories
- Unicode names and spaces
- Non-UTF-8 names on Linux
- Hidden files on both platforms
- Symlinks, junctions, and broken links
- Long paths on Windows
- Permission-denied directories
- Very large directories
- Files at the read boundary and beyond it
- Files that change during a watch, described by `FixtureChange` and applied
  through `FixtureFactory::apply`

### 9.3 Acceptance criteria

The engine core is accepted for v0.1 when:

- [ ] `roots()` returns at least `/` and the home directory on Linux, and available drives plus the home directory on Windows.
- [ ] `list()` returns correct entries and respects hidden-entry and pagination options.
- [ ] `stat()` returns the correct kind, size, and available timestamps.
- [ ] `read()` returns the requested byte range and sets `eof` correctly.
- [ ] Symlinks are reported without being followed by default.
- [ ] A missing path returns `NotFound`, not a panic.
- [ ] A denied path returns `PermissionDenied`.
- [ ] Non-UTF-8 Linux names are not corrupted internally.
- [ ] Large directories can be paged without loading everything at once.
- [ ] The same contract tests pass on Linux and Windows CI.
- [ ] `engine-core` has no dependency on UI, plugin runtime, or platform crates.
- [ ] `cargo test` runs the core contract suite from a clean checkout.

## 10. Implementation slices

| Slice | Deliverable | Depends on |
|---|---|---|
| E1 | Core DTOs, path model, errors, `Vfs` trait | — |
| E2 | Fake provider and contract test suite (done) | E1 |
| E3 | Linux `PlatformFs` and read path (done) | E1, E2 |
| E4 | Windows `PlatformFs` and read path (done) | E1, E2 |
| E5 | Cross-platform CI and integration fixtures | E3, E4 |
| E6 | Change notifications on both platforms (done) | E3, E4 |
| E7 | Hardening: non-UTF-8 names, long paths, large directories, cancellation | E5, E6 |

E3 and E4 can proceed in parallel once E1 and E2 are stable.

## 11. Decisions

| # | Decision | Rationale |
|---|---|---|
| D1 | v0.1 is read-only | Establish the data contract before mutation and undo semantics |
| D2 | One common `Vfs` trait | Prevent Linux and Windows behavior from diverging |
| D3 | Platform code behind `PlatformFs` | Keep OS-specific logic isolated and testable |
| D4 | Opaque IDs, lossy display strings | Handle non-UTF-8 names and future virtual providers safely |
| D5 | No sorting in the engine | Sorting is a view concern |
| D6 | No cache in v0.1 | Correctness and simple invalidation first |
| D7 | File reads return raw bytes | Decoding and parsing belong to higher layers |
| D8 | Watching is phase 2 | The read path must be stable before event semantics |
| D9 | Watch backends: `rustix` 1.1 inotify on Linux, `notify` 9.0 on Windows | `rustix` gives raw cookies safely and adds no new Linux crates; `notify` 9 forwards `ReadDirectoryChangesW` overflow instead of losing it silently |
| D10 | Events are applied as state updates keyed by `EntryId` | One rule covers merging, atomic saves, hidden filtering, and a late `lstat` failure without snapshots |
| D11 | Watching is non-recursive only; `recursive: true` returns `Unsupported("watch.recursive")` | inotify needs one watch per directory with a race on new subdirectories, so a non-recursive contract both platforms meet is better than two different behaviours |
| D12 | Debounce defaults: 100 ms, clamped to 10 ms through `watch_debounce_max` (2 s), with a cap of ten times the debounce | Swallows an editor's save sequence, stays responsive, and still fires under continuous writes |

## 12. Open questions

Still open:

- How deep should root discovery go: `/` and home only, or mounted volumes and removable media?
- Should file reads eventually become streaming rather than bounded chunks?
- Should the engine expose basic Unix mode and Windows attribute bits, or keep them entirely platform-internal?
- When should the first non-local provider be introduced: archives, remote, or virtual folders?

### Resolved by the MOR-5 review (2026-11-17)

- **Async runtime and trait mechanism.** `async-trait`, because the trait must
  stay object-safe (`Box<dyn Vfs>`). Boxing the futures is the price of dyn
  compatibility and is accepted.
- **`EntryId`.** Provider-namespaced hex of the canonical path
  (`<provider>:<native path>`, both hex). Native file IDs, which would survive
  renames and hard links, are deferred; the encoding lives in one function so it
  can be versioned later.
- **Serialisation schema placement.** Stays in `engine-core` behind a
  `serde` feature flag, one type per definition. Two copies of `Entry` would
  drift, and drift at a plugin boundary loses data silently.
- **`as_path()`.** Stays public and documented as an internal seam: only
  `EntryId::from_canonical_path` and the providers need it. It is a convention,
  not a guarantee — once public, a caller can use it.
- **`WatchStream`.** Documented in §5.4 as part of the public contract, because
  providers implement it and the `Option`/`Result` nesting is easy to invert.
- **`stat`.** Kept in the trait. The MOR-5 story listed roots/list/read/watch;
  the shell needs `stat` for the selected entry, so the story text was the
  narrower document.
- **`Cancelled` and capability discovery.** `Cancelled` is reserved for
  cancellation in E7 and currently has no producer. Capability discovery (so the
  shell can say "watching unavailable" without attempting a watch) is not
  implemented; it is deferred by engine-watch decision D21. `Unsupported`
  returned from `watch` is the signal that watching is unavailable.

## 13. Related documents

- [Project README](../../README.md)
- [References index](../references/README.md)
