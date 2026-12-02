# Engine Specification — Core Filesystem Data Layer

**Status:** Draft v0.2 — v0.1 (read path, watching, hardening) is implemented; v0.2 adds file operations (§5.5–§5.8)  
**Scope:** Engine core only  
**Platforms:** Linux and Windows  
**Last updated:** 2026-11-23

---

## 1. Purpose

The engine core provides a platform-independent interface to filesystem data and to the basic file operations a file explorer needs. It is the data foundation for higher layers. It does not render UI or load plugins.

The core must answer questions such as:

- What filesystem roots are available?
- What entries exist in a directory?
- What metadata describes a file or folder?
- Can I read the bytes of a file?
- What changed in a directory?

And, from v0.2, perform these operations:

- Create a folder.
- Rename an entry.
- Copy or move entries into a folder.
- Move entries to the Trash / Recycle Bin, or delete them permanently.

It must answer them through one common contract, with Linux and Windows behavior implemented behind that contract.

**Who may call the operations.** Only the application shell. The plugin API
(`docs/specs/plugin.md`) exposes no write access in v1: plugins read, the host
writes. The engine itself does not know who its caller is; this is a rule of the
layers above it.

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
- File operations (v0.2): create folder, rename, copy, move, trash, permanent delete, with progress and cancellation for the long-running ones

### Out of scope

- View rendering, UI components, and layout
- Plugin loading, Lua runtime, and plugin API
- Undo, and conflict policies other than "keep both" (§5.8)
- Writing file *contents* (editing); the engine only creates files as copies
- Clipboard, drag/drop, and OS shell integration, including launching a file in its default application (an app-shell concern)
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
- Filename rules, no-replace rename, link creation, and Trash (v0.2)

The shared local provider can implement listing, `stat`, and bounded reads using portable APIs, delegating only the OS-specific pieces.

For v0.2 the same split applies: `engine-fs-local` owns the portable policy
(walking a tree, copy chunking, conflict naming, cleanup, progress,
cancellation), and the platform crates own the single OS calls it is built from.
The SPI grows by these primitives:

| SPI primitive | Job | Platform notes |
|---|---|---|
| `create_dir(path)` | Create one directory; fail if anything exists at `path` | Both: `mkdir` / `CreateDirectoryW` already refuse an existing name |
| `rename_noreplace(from, to)` | Atomic rename that **never** replaces an existing `to` | Linux: `renameat2` with `RENAME_NOREPLACE` (rustix `renameat_with`). Windows: `MoveFileExW` **without** `MOVEFILE_REPLACE_EXISTING`. `std::fs::rename` replaces on both, so it is not used |
| `open_read(path)` | Sequential reader for copying | Opens with the same share mode as `read_at` |
| `create_new(path)` | Create and open a file for writing; fail if it exists | `O_CREAT \| O_EXCL` / `CREATE_NEW`. This is what makes "keep both" race-free |
| `replace_file(temp, target)` | Atomically replace the directory entry at `target` with `temp`, which is a regular file in the same directory | Linux: `rename(2)`, which replaces the entry and never follows a final link. Windows: `ReplaceFileW` in the approved FFI module. Both paths on one volume |
| `read_link(path)` / `create_symlink(link, path)` | Copy a link as a link; `PlatformLink` carries the target text and `LinkKind` | Windows needs privilege or Developer Mode to create one, and a junction is never recreated |
| `set_copied_meta(source, copy)` | Apply modified time and permission bits/attributes to `copy`, reading them from `source` | Linux: mode bits. Windows: read-only and hidden attributes |
| `remove_file(path)` / `remove_dir(path)` | Remove one file, link, or empty directory | Windows removes a directory symlink or junction with `remove_dir`, never touching its target |
| `trash(path)` | Move one entry to the user's Trash / Recycle Bin | Both via the `trash` crate (§7) |
| `validate_name(name)` | Apply this platform's filename rules (§5.7) | Pure function, no syscall |

`open_read` and `create_new` return a `PlatformReader` / `PlatformWriter`;
those handles are the only place a copying file descriptor or Windows handle
lives. `finish(durable)` closes the writer and, when asked, flushes it to
stable storage, which the copy half of a cross-device move relies on.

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
    pub details: EntryDetails,
}

/// Metadata beyond the common fields. Every part is optional: `None` means the
/// platform has no such concept or the engine did not read it, never "false".
pub struct EntryDetails {
    pub mode: Option<u32>,   // low 12 bits of st_mode; None on Windows
    pub owner: Option<String>, // name, or the number as text; None on Windows
    pub group: Option<String>, // name, or the number as text; None on Windows
    pub system: Option<bool>,  // FILE_ATTRIBUTE_SYSTEM; None on Linux
    pub archive: Option<bool>, // FILE_ATTRIBUTE_ARCHIVE; None on Linux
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
    Cancelled, // runtime shutdown cancelled the call (E7); a cancelled operation (§5.6)
    Internal { message: String },

    // v0.2 — additive, so existing matches keep compiling.
    AlreadyExists { path: VfsPath },
    InvalidName { name: String, reason: NameRule },
    DestinationInsideSource { source_dir: VfsPath, destination: VfsPath },

    // v0.3 — additive.
    TooLarge { operation: String, limit: u64, actual: u64 },
}

#[non_exhaustive]
pub enum NameRule {
    Empty,              // "" after the caller's trimming
    DotOrDotDot,        // "." or ".."
    Separator,          // contains "/" (or "\" on Windows)
    Nul,                // contains a NUL byte
    ForbiddenCharacter(char), // Windows: < > : " | ? * or a control character
    ReservedName,       // Windows: CON, PRN, AUX, NUL, COM1–COM9, LPT1–LPT9
    TrailingDotOrSpace, // Windows
    TooLong,            // over 255 bytes (Linux) or 255 UTF-16 units (Windows)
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
- `InvalidName` carries a `NameRule` so the shell can say *why* a name is
  refused ("names can't contain `:` on Windows") without parsing a string.
- `DestinationInsideSource` names its first field `source_dir`, not `source`:
  `thiserror` 2.0 treats a field named `source` as the error cause.
- `AlreadyExists` maps `EEXIST` on Linux and `ERROR_ALREADY_EXISTS` /
  `ERROR_FILE_EXISTS` on Windows. A directory that is not empty when it should
  be (`ENOTEMPTY`, `ERROR_DIR_NOT_EMPTY`) is `Io { kind: Other }`; the walk in
  §5.6 never relies on it.
- A cross-device rename (`EXDEV`, `ERROR_NOT_SAME_DEVICE`) never reaches a
  caller. It is the internal signal to fall back to copy-then-delete (§5.6).
- `TooLarge` is domain-neutral: `operation` says what refused the input, `limit`
  is the configured maximum and `actual` is the size the caller supplied. It is
  checked before any platform call, so a refused write has no filesystem effect.

**Codes.** `EngineError::code()` returns the variant name, which is stable for
logs and for the plugin boundary: `NotFound`, `PermissionDenied`, `InvalidPath`,
`NotDirectory`, `IsDirectory`, `Unsupported`, `Io`, `Cancelled`, `Internal`,
`AlreadyExists`, `InvalidName`, `DestinationInsideSource`, `TooLarge`. A new
variant adds a code; an existing code never changes meaning.

### 4.8 Operation DTOs (v0.2)

```rust
pub enum OperationKind {
    Copy,
    Move,
    Trash,
    DeletePermanently,
}

pub struct OperationRequest {
    pub kind: OperationKind,
    pub sources: Vec<VfsPath>,
    /// The folder to copy or move into. `None` for `Trash` and `DeletePermanently`.
    pub destination: Option<VfsPath>,
}

pub enum OperationEvent {
    /// Throttled to at most one every 100 ms. Totals may grow while the
    /// operation discovers work (a cross-device move only learns it must
    /// copy when the rename fails).
    Progress {
        items_done: u64,
        items_total: u64,
        bytes_done: u64,
        bytes_total: u64,
        current: Option<VfsPath>,
    },
    /// Something inside a folder was left out, but the folder itself still
    /// completes: a FIFO, a socket, a link Windows will not let us create.
    Skipped { path: VfsPath, error: EngineError },
    /// One top-level source failed. Anything the engine created for it was
    /// removed again (§5.6); the source is untouched. `remaining` names the
    /// engine-created entries that a failed rollback could not remove, or the
    /// complete copy whose source could not be deleted after a cross-device
    /// move.
    ItemFailed {
        source: VfsPath,
        error: EngineError,
        remaining: Vec<VfsPath>,
    },
    /// Always the last event, exactly once.
    Finished(OperationSummary),
}

pub struct OperationSummary {
    /// One per top-level source that succeeded. `result` is the new entry for
    /// a copy or move, `None` for trash and delete.
    pub completed: Vec<CompletedItem>,
    pub failed: u64,
    pub skipped: u64,
    pub cancelled: bool,
}

pub struct CompletedItem {
    pub source: VfsPath,
    pub result: Option<Entry>,
}
```

"Item" always means one **top-level** source, the thing the user selected.
Copying a folder of 1,000 files is one item with 1,000 files' worth of bytes.

`OperationKind` and `OperationEvent` are `#[non_exhaustive]`, so a later version
can add a kind or an event without breaking the shell's matches.

### 4.9 Write DTOs (v0.3)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteMode {
    /// Create a file that must not already exist. Any existing entry,
    /// including a folder or a link, returns `AlreadyExists` unchanged.
    CreateNew,
    /// Replace an existing regular file. A missing target returns `NotFound`;
    /// a folder or a link is refused with a typed error and never followed.
    Replace,
}
```

`WriteMode` names the two contracts of [`Vfs::write_file`](#59-write-file-v03)
instead of adding two methods with subtly different validation.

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

    // v0.2 — file operations. Default bodies return
    // `Unsupported { operation: "<name>" }`, so a read-only provider (a future
    // archive or remote provider) implements none of them.

    async fn create_dir(&self, parent: &VfsPath, name: &str) -> Result<Entry>;

    async fn rename(&self, path: &VfsPath, new_name: &str) -> Result<Entry>;

    // v0.3 — write one file. The default body returns
    // `Unsupported { operation: "write_file" }`.

    async fn write_file(
        &self,
        parent: &VfsPath,
        name: &str,
        bytes: &[u8],
        mode: WriteMode,
    ) -> Result<Entry>;

    /// Starts a copy, move, trash, or permanent delete and returns at once.
    /// Validation failures that apply to the whole request (§5.6, step 1)
    /// return `Err` here; everything after that arrives as events.
    async fn start(&self, request: OperationRequest) -> Result<OperationHandle>;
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

### 5.5 Create folder and rename (v0.2)

Both are short, single-syscall operations, so they are plain async calls that
return the resulting `Entry`.

```text
create_dir(parent = /home/ana/papers, name = "2026")
  1. validate_name("2026")                 → InvalidName on failure
  2. parent.join("2026"), check scope      → InvalidPath on escape
  3. platform create_dir                   → AlreadyExists if the name is taken
  4. lstat the new directory               → the returned Entry
```

- `name` is a `&str`: it comes from a person typing, and typed text is always
  valid Unicode. The engine does not trim it; the shell trims before calling.
- `create_dir` never picks another name. Choosing "New folder (2)" when
  "New folder" exists is the shell's job: it retries on `AlreadyExists`.
- `rename` keeps the entry in its folder. Moving to another folder is a `Move`
  operation, not a rename.
- `rename` **never replaces** an existing entry: a taken name returns
  `AlreadyExists`. Renaming to the current name is a no-op returning the
  current `Entry`.
- A case-only rename (`notes.txt` → `Notes.txt`) must succeed on Windows, where
  the two names are the same entry. On Linux they are two different names and
  this is an ordinary rename.
- The returned `Entry` has a **new `EntryId`**, because the id is derived from
  the path (§4.1). The watch reports the same change as `Renamed`, so a view can
  keep the selection on it.

### 5.6 Copy, move, trash, delete (v0.2)

These can take minutes, so `start` returns an `OperationHandle` that streams
`OperationEvent`s, shaped like `WatchHandle`:

```rust
impl OperationHandle {
    pub async fn next(&mut self) -> Option<OperationEvent>; // None after Finished
    pub fn cancel(&self);                                    // safe to call twice
}
```

Dropping the handle cancels the operation. The handle is `Send` but not
`Sync`, and `next` needs `&mut self`, so one task owns it for the whole
operation: the shell cancels with `tokio::select!` between `handle.next()`
and a cancellation signal, dropping the `next` future before it calls
`handle.cancel()`. Each operation runs on its own
blocking thread, named `morph-op`, so minutes-long work stays off the async
pool. The engine does not queue operations; running them one at a time is the
shell's choice.

The thread's event queue is bounded, so a consumer that falls behind blocks the
operation instead of growing memory; only `Progress` is dropped. The copy half
of a cross-device move flushes every file to stable storage
(`finish(durable: true)`) before the source is deleted; a plain copy does not,
because there is nothing to lose if the machine crashes.

Walks re-check a directory's canonical path after reading it, so a directory
swapped for a link between `lstat` and `open_dir` fails the item instead of
steering the walk. A window remains between that check and each creation or
removal, because the SPI has no handle-relative calls; another process with
write access to the same directory is needed to hit it. Each walk also
buffers one whole directory listing in memory — the cursor pages 256 entries
at a time, but the walk keeps them all until the directory is done — so
deleting or copying a very large flat folder allocates its full child list at
once; streaming it in batches is a known follow-up, not a correctness defect.

**Step 1 — request validation** (returns `Err` from `start`, nothing touched):

- Every source and the destination are within the provider scope.
- `destination` is an existing directory (`NotDirectory` otherwise), and is
  `Some` exactly for `Copy` and `Move`.
- The destination is not a source and not inside a source directory:
  copying `/home/ana/photos` into `/home/ana/photos/2026` would never end
  (`DestinationInsideSource`).
- Duplicate sources are collapsed by identity, and a source strictly inside
  another source directory is dropped for `Move`, `Trash`, and
  `DeletePermanently`: deleting `a` and then `a/b` would only add a spurious
  `NotFound`. `Copy` keeps both, because two copies were asked for.
- An empty source list finishes at once.

**Step 2 — per item, in request order:**

| Kind | What happens to one item |
|---|---|
| `Copy` | Walk the source without following links. Create each directory with `create_dir` and each file with `create_new`, copying in chunks of `operation_chunk_size` (1 MiB by default), then apply `set_copied_meta`. Links are recreated as links with the same target text. |
| `Move` | Try `rename_noreplace` into the destination. On the same disk this is one atomic step and the item is done. On a cross-device error, fall back to `Copy` of the item, then delete the source with the `DeletePermanently` walk, deliberately without cancellation checks so a cancelled move never leaves a partial source beside a complete copy. |
| `Trash` | One platform `trash` call per item. |
| `DeletePermanently` | Walk depth-first without following links: remove files and links with `remove_file`, then each emptied directory with `remove_dir`. |

**Rules that keep data safe:**

1. **Nothing is overwritten.** A name conflict in the destination is resolved
   by "keep both" (§5.8), never by replacing.
2. **A move never loses the source.** In the cross-device fallback the source is
   deleted only after the whole item was copied. If deleting the source then
   fails part-way, the item is reported as `ItemFailed`: both copies exist, and
   no data is lost.
3. **Failed or cancelled items are rolled back.** For `Copy` and the copy half
   of `Move`, the engine records every entry it created for the item and
   removes them again, deepest first. It never removes anything it did not
   create. A rollback that itself fails is reported in the `ItemFailed` error.
4. **Links are never followed.** A link is copied as a link, moved by rename,
   and deleted as the link itself. Following one could copy or delete
   everything it points at, including `/`.
5. **Special files are never opened.** Opening a FIFO for reading blocks forever.
   FIFOs, sockets and device nodes (`EntryKind::Other`) are `Skipped` with
   `Unsupported { operation: "copy.special_file" }`.
6. **Deleting removes, it does not repair.** A permanent delete removes a
   read-only file on both platforms: `unlink` ignores the mode on Linux, and
   on Windows `DeleteFileW` refuses a read-only file with "access denied",
   after which Rust's `remove_file` — which the engine's delete uses — reopens
   the entry with delete access and a delete disposition that *ignores*
   `FILE_ATTRIBUTE_READONLY`. The attribute is never cleared; nothing else is
   repaired or forced.
7. **A special entry as the whole item fails the item.** A FIFO, socket, device
   node, junction, or a link the process may not create is `Skipped` inside a
   copied folder, because the rest of the folder still copies. As the whole
   item it has nothing else to complete, so the item fails. A move's copy half
   fails for the same reason, which keeps the source.
8. **Metadata is best effort.** A `set_copied_meta` failure is `Skipped`, not a
   failure: the bytes are already written, and a `0555` directory would
   otherwise block its own children and its rollback.
9. **A failed item does not stop the others.** The runner continues with the
   next item. Only a cancellation or a panic ends the operation early.

**Cancellation** is checked between chunks and between entries. A `Trash` call
is one OS call per item and cannot be interrupted, so cancelling takes effect
before the next item. After cancellation the current item is rolled back
(rule 3), completed items stay done, and `Finished` reports `cancelled: true`.

**Progress.** A `Copy` walks every item once before the first byte moves, so
`items_total` and `bytes_total` are known up front. A `Move` has no bytes to
count until it falls back to a copy, and counts that item then. The counting
walk is itself cancellable. `Progress` is sent at most once per
`operation_progress_interval` (100 ms by default); the queue holds
`operation_queue_capacity` events (64), and a `Progress` is dropped when the
queue is full while every other event waits for space.

**What a copy keeps and drops.** It keeps file contents, the modified time,
Linux permission bits, and the Windows read-only and hidden attributes. It drops
owners, ACLs (Access Control Lists), extended attributes, Windows alternate data
streams, and sparseness. Hard links are copied as independent files. These are
the costs of a portable chunked copy, which is what makes progress and
cancellation possible.

**Watching.** The engine does nothing special for its own changes: they arrive
through `watch` like anyone else's, so a view updates without extra code. One
Windows interaction matters to the shell: an open watch inside a folder blocks
renaming or moving that folder's **ancestors** (§7.2). The shell closes watches
under a path before renaming, moving, or deleting it.

### 5.7 Filename rules (v0.2)

A new name (from `create_dir`, `rename`, or conflict naming) is checked by the
rule set of the platform the engine runs on:

| Rule | Linux | Windows |
|---|---|---|
| Not empty, not `.` or `..` | ✓ | ✓ |
| No separator | `/` | `/` and `\` |
| No NUL | ✓ | ✓ |
| No `< > : " \| ? *` or control characters 0–31 | — | ✓ |
| Not a reserved device name, with or without an extension (`CON`, `nul.txt`, `COM1`) | — | ✓, case-insensitive |
| Does not end in a dot or a space | — | ✓ |
| Length | ≤ 255 bytes | ≤ 255 UTF-16 units |

Windows can *reach* names that break these rules through `\\?\` paths (§7.2),
and v0.1 lists them correctly. The engine does not *create* them, because most
Windows programs, including Explorer, cannot open them afterwards.

Both platforms apply the portable rules first, then their own. On Windows the
control characters are `U+0001`–`U+001F`; `U+0000` is `Nul`. The reserved set
is Microsoft's, including the superscript forms `COM¹`, `COM²`, `COM³`,
`LPT¹`, `LPT²`, and `LPT³`; `COM0` and `LPT0` are ordinary names. Rules are
checked in table order, so `a\0b` reports `Nul` before any forbidden character
and `con.` reports `ReservedName` rather than a trailing dot.

### 5.8 Conflict naming — "keep both" (v0.2)

When a copy or move would land on a taken name, the engine tries numbered
variants until `create_new`, `create_dir`, or `rename_noreplace` succeeds:

| Source name | Taken | Result |
|---|---|---|
| `report.pdf` | `report.pdf` | `report (1).pdf` |
| `report.pdf` | `report.pdf`, `report (1).pdf` | `report (2).pdf` |
| `photos` (folder) | `photos` | `photos (1)` |
| `.bashrc` | `.bashrc` | `.bashrc (1)` — a leading dot is not an extension |
| `archive.tar.gz` | `archive.tar.gz` | `archive.tar (1).gz` — only the last extension is kept apart |

- The suffix is checked with the same atomic create that does the work, not
  with a separate "does it exist?" call, so two operations racing for the same
  name cannot both win.
- Only the top-level item is renamed; everything inside a copied folder keeps
  its name.
- Copying into the same folder the item came from is the common case:
  `report.pdf` becomes `report (1).pdf`.
- Moving an item into the folder it is already in is a no-op, reported as
  completed with the unchanged entry.
- Attempts stop at `(9999)` with `AlreadyExists`.

### 5.9 Write file (v0.3)

`write_file` writes one bounded byte vector into one folder. Its validation
runs before any filesystem effect:

```text
write_file(parent, name, bytes, mode)
  1. check parent is in this provider's scope      → InvalidPath
  2. validate_name(name)                           → InvalidName, with its rule
  3. bytes.len() <= 1 MiB                          → TooLarge { operation, limit, actual }
  4. mode
```

- **The 1 MiB limit is part of the contract.** It is checked on the caller's
  thread before a platform call, so an oversized write has no filesystem
  effect. A larger payload is a shell concern: split it, or do not offer it.
- **`CreateNew`** calls `create_new` (`O_EXCL` / `CREATE_NEW`), writes every
  chunk, calls `finish(durable: true)`, and returns the `Entry` from `lstat`.
  Anything at the name, including a folder or a dangling link, returns
  `AlreadyExists` and is left unchanged. If a later step fails, the engine
  removes only the file this call created; it never removes anything that was
  already there.
- **`Replace`** first `lstat`s the target. A missing target is `NotFound`, a
  folder is `IsDirectory`, and a link is refused without being followed. It then
  creates an unpredictable create-new temporary sibling in the same folder,
  writes and durably finishes it, and asks the platform to replace the target's
  directory entry with the temporary. A reader therefore sees the old bytes or
  the new bytes, never a partial file. Every failure before the replacement
  removes the temporary; a failed replacement leaves the old target in place.
- **No link is ever followed** in either mode. The returned `Entry` describes
  the written file, with the identity rules of §4.1.
- A provider without write support keeps the default body, which returns
  `Unsupported { operation: "write_file" }`.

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
| E-FS-015 | Create a folder; fail with `AlreadyExists` when the name is taken (v0.2) | Must |
| E-FS-016 | Rename an entry within its folder without ever replacing another entry; case-only renames work on Windows (v0.2) | Must |
| E-FS-017 | Validate new names against the platform's rules and report the broken rule (v0.2) | Must |
| E-FS-018 | Copy and move entries into a folder with "keep both" conflict naming (v0.2) | Must |
| E-FS-019 | Fall back to copy-then-delete for a cross-device move without ever losing the source (v0.2) | Must |
| E-FS-020 | Move entries to the Trash / Recycle Bin (v0.2) | Must |
| E-FS-021 | Delete entries permanently without following links (v0.2) | Must |
| E-FS-022 | Report progress for long operations and cancel them, rolling back the current item (v0.2) | Must |
| E-FS-023 | Write one file with `CreateNew` or an atomic `Replace`, bounded to 1 MiB and never following a link (v0.3) | Must |

## 7. Platform-specific requirements

### 7.1 Linux

- Discover `/`, the user home directory, and mounted filesystems where practical.
- Treat names as byte sequences internally; expose lossy UTF-8 display strings.
- Treat dotfiles as hidden.
- Report symlinks and their targets without following them by default.
- Reject a path whose bytes reach `PATH_MAX` (4096) with `InvalidPath` before
  the syscall, so `stat`, `list`, `read` and `watch` agree; never truncate or
  resolve a different path.
- No-replace rename uses `renameat2(RENAME_NOREPLACE)` through rustix's
  `renameat_with`. Some filesystems (older NFS, some FUSE mounts) reject the
  flag with `EINVAL`; the platform then falls back to "check, then rename" and
  the race window is documented, not hidden.
- Trash follows the freedesktop.org Trash specification through the `trash`
  crate: `$XDG_DATA_HOME/Trash` (or `~/.local/share/Trash` when the variable
  is unset) for the home filesystem, and `$topdir/.Trash/$uid` or
  `$topdir/.Trash-$uid` on another one. An entry on a `Removable` or `Network`
  mount, or on another device with no usable per-volume trash, returns
  `Unsupported { operation: "trash" }` for that item without calling the crate,
  and the shell offers a permanent delete instead. The probe creates
  `$topdir/.Trash-$uid` with mode `0700` when neither location exists, so the
  refusal only covers a mount where that is impossible. `trash` 5.4.0 would
  otherwise copy the entry across devices into the home trash, which is why the
  pre-check exists; that path is **read from `trash` 5.4.0 `src/freedesktop.rs`,
  not observed**, because the pre-check refuses first. Observed by
  `tests/linux_trash.rs`: a file lands in `Trash/files` with a `.trashinfo`
  whose `Path=` is the original, a second device uses its own per-volume trash,
  and a link is trashed as the link with its target left alone.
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
- No-replace rename is `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING` and
  without `MOVEFILE_COPY_ALLOWED`, so a cross-volume move fails with
  `ERROR_NOT_SAME_DEVICE` and the portable fallback takes over. `std` has no
  non-replacing rename on Windows, so this call needs `windows-sys` and one new
  file on the approved-`unsafe` list (`crates/engine-core/tests/unsafe_policy.rs`).
- A case-only rename succeeds even though the "target" exists, because the
  target is the source itself.
- Trash uses the shell's Recycle Bin through the `trash` crate, which drives a
  COM (Component Object Model) API; it runs on the operation's own blocking
  thread. Shell APIs do not accept `\\?\` paths, so the plain form is passed.
- Removable and network drives often have no Recycle Bin. The shell's normal
  behaviour there is to delete permanently, which must never happen
  silently. The platform returns `Unsupported { operation: "trash" }` for
  entries on a `Removable` or `Network` root without calling the shell, and the
  shell then asks for a permanent delete.
- Two fixed-volume policies delete permanently as well, and the shell reports
  both as success, so they cannot be detected after the call:
  `NukeOnDelete` — the per-volume "don't move files to the Recycle Bin"
  setting — and `MaxCapacity`, the volume's bin size in **megabytes**, which an
  entry that does not fit is deleted instead of recycled. **Observed**
  (Windows 11 Pro build 26300 in the VM, and build 26200 on a second
  machine): `NukeOnDelete = 1` permanently deleted a 1 KiB file, and
  `MaxCapacity = 1` (one megabyte) permanently deleted a 2 MiB file — both
  with `failed = 0` and nothing in the bin — while a 64 KiB file under the
  same capacity was recycled. The platform therefore reads both values for the
  item's volume under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{GUID}`
  (`GetVolumePathNameW`, `GetVolumeNameForVolumeMountPointW`, and
  `RegGetValueW`, in `crates/engine-platform-windows/src/recycle_policy.rs`)
  before calling the shell, and refuses with
  `Unsupported { operation: "trash" }` when the bin would not keep the entry;
  an unreadable or absent policy leaves the shell to decide, as before the
  check existed. `MaxCapacity = 0` is a **literal zero**, not "use the global
  default": a Windows 11 Home build 26200 laptop permanently deleted a 1 KiB
  file and a directory under it, reporting success, so a configured zero
  refuses every entry. A directory is measured by its **tree size**, summed
  with a walk that stops as soon as the total crosses the capacity — the cost
  is bounded by `MaxCapacity`, not by the tree — counting links and junctions
  as themselves, never following them; a tree that cannot be fully read is
  refused, because an unmeasurable tree must not be handed to a shell that
  might destroy it. **Observed** on the same 26200 laptop: a 3 MiB directory
  under `MaxCapacity = 1` was permanently deleted with the API returning
  success, while a 64 KiB directory was recycled. Whether the shell *asks*
  first depends on the user's "display delete confirmation dialog" setting:
  with it on, the call blocks on a dialog until a human answers (cancel keeps
  the tree and reports `0x80270000`); with it off — the VM, and many dev
  machines — the identical call deletes silently. A background engine cannot
  rely on that dialog, which is why the check happens before the shell call.
  `MaxCapacity` is still the *total* bin size, not a per-entry limit: a bin
  already full of other items can silently delete a small file. The round
  trip is observed too:
  `tests/recycle_bin.rs` trashed a uniquely named file and found it in the
  Recycle Bin by name and original parent before purging exactly that item;
  the file is gated behind `MORPH_WINDOWS_TRASH_TESTS` (set by the VM harness,
  and by `tests/windows/windows-test.mjs test --trash` on the dev machine, where
  the dialog may need a person) because it rewrites the machine's Recycle Bin
  configuration.
- Creating a symbolic link needs `SeCreateSymbolicLinkPrivilege` or Developer
  Mode. Without it, copying a link is `Skipped` with `PermissionDenied`.
  Junctions are `Skipped` with `Unsupported { operation: "copy.junction" }` in
  v0.2; moving one on the same volume is a rename and works. With Developer
  Mode a standard user can create a link but Windows 11 24H2 and later still
  refuses to **traverse** it (`ERROR_UNTRUSTED_MOUNT_POINT`, os error 448), so
  the copy keeps the link and its target text while reading through it may
  fail on the host.
- Creating a directory whose parent is a file is `NotDirectory`, not `NotFound`:
  `CreateDirectoryW` reports `ERROR_PATH_NOT_FOUND` for both a missing parent
  and a file parent, so a `NotFound` result re-checks the immediate parent
  before it is reported.
- Deleting a file opened elsewhere without `FILE_SHARE_DELETE` fails with
  `Io { kind: Busy }`.
- Verbatim paths (`\\?\`) are accepted by `VfsPath` but not lexically folded: the OS
  reads their `..` literally, so folding would change their meaning. A provider that
  needs long-path support normalises the path before constructing a handle.

### 7.3 Shared behavior

- The same `Vfs` contract applies on both platforms.
- DTO shapes and error variants are identical.
- Pagination semantics are identical.
- Differences are limited to root discovery, native path handling, attribute mapping, watching, filename rules, link creation, and Trash.
- Operation semantics (§5.6–§5.8) are identical: the walk, conflict naming,
  rollback, progress, and cancellation are portable code in `engine-fs-local`.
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
- **No silent data loss (v0.2):** no operation replaces an existing entry, a move deletes its source only after a complete copy, and nothing the engine did not create is removed during rollback.
- **Bounded memory for copies (v0.2):** a copy holds one 1 MiB chunk per operation, whatever the file size.

## 9. Testing and acceptance

### 9.1 Test layers

- **Contract tests:** run the same test suite against every provider implementation.
- **Fake provider tests:** validate DTOs, pagination, cancellation, and error behavior without touching disk.
- **Platform integration tests:** exercise real Linux and Windows filesystems.
- **Property-based tests:** path normalization, pagination invariants, and error mapping.
- **CI matrix:** Linux and Windows must both run the contract and integration suites.
- **Real Trash is never the suite's:** the real-disk factories report
  `trash: false`, so the contract suite skips the Trash case there. The Trash
  itself is proven by platform tests that use an isolated `XDG_DATA_HOME` or
  purge exactly the item they created.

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
- v0.2 operations: name conflicts, a copy into the source's own folder, a
  folder copied into its own subfolder, a cross-device move (a `tmpfs` mount on
  Linux; a second virtual disk in the Windows VM), links inside a copied folder,
  a FIFO inside a copied folder, a read-only file, a file locked by another
  handle, invalid names per platform, and a case-only rename

The fake platform gains every v0.2 SPI primitive, including a scripted
"cross-device" boundary and injectable failures, so the contract suite proves
rollback and fallback without a real second disk.

Cross-device verification: the Linux suite moved a file from `/dev/shm` into a
`TempDir`, read the bytes back identical, and confirmed the source was gone
(`tests/linux_ops.rs`), skipping with a printed reason when `/dev/shm` is on the
same device. The Windows suite carries the same manual test,
`cross_volume_move_manual`, which reads `MORPH_XVOL_DIR` and has **not been
run** yet: the Windows real-disk cross-volume fallback is **fake-only** until
that test runs once with a second volume, and no gate on this branch claims
otherwise.

Property-based tests for v0.2:

- Conflict naming always yields a name that passes `validate_name`, differs
  from every taken name, and keeps the original extension.
- For any tree and any failure point injected by the fake platform, a failed
  or cancelled copy leaves the destination exactly as it was before the item
  started, and the source unchanged.
- For any tree, a successful copy produces a destination tree with the same
  names, kinds, sizes, and bytes as the source.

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

The engine is accepted for v0.2 when, on Linux and in the Windows VM:

- [ ] `create_dir` and `rename` return the new `Entry`, refuse taken names with `AlreadyExists`, and refuse invalid names with the broken `NameRule`.
- [ ] A case-only rename works on Windows.
- [ ] Copying `report.pdf` into its own folder produces `report (1).pdf`.
- [ ] Copying a folder into its own subfolder is refused with `DestinationInsideSource` before anything is written.
- [ ] A cross-device move leaves exactly one complete copy, at the destination.
- [ ] Cancelling a large copy stops it within one chunk and leaves no partial file.
- [ ] A link inside a copied folder is recreated as a link (or `Skipped` on Windows without privilege) and its target is never copied.
- [ ] `Trash` puts the entry in the OS Trash / Recycle Bin, where the user can restore it.
- [ ] `Trash` on a removable or network drive returns `Unsupported("trash")` and deletes nothing.
- [ ] `DeletePermanently` on a folder containing a link removes the link and leaves its target intact.
- [ ] Every v0.2 contract test passes against the fake platform, Linux, and Windows.

The engine is accepted for v0.3 when, on Linux and in the Windows VM:

- [ ] `CreateNew` on an absent name writes exactly those bytes and returns their `Entry`; on any existing entry it returns `AlreadyExists` and changes nothing.
- [ ] `Replace` swaps an existing regular file's bytes atomically, keeps the old bytes on every failure, and refuses a missing target, a folder, and a link.
- [ ] An invalid name or a payload above 1 MiB is refused before any platform effect.
- [ ] No temporary file remains after a failed `Replace`, and no link is ever followed.
- [ ] The write cases pass against the fake platform, Linux, and Windows.

## 10. Implementation slices

| Slice | Deliverable | Depends on |
|---|---|---|
| E1 | Core DTOs, path model, errors, `Vfs` trait | — |
| E2 | Fake provider and contract test suite (done) | E1 |
| E3 | Linux `PlatformFs` and read path (done) | E1, E2 |
| E4 | Windows `PlatformFs` and read path (done) | E1, E2 |
| E5 | Cross-platform CI and integration fixtures | E3, E4 |
| E6 | Change notifications on both platforms (done) | E3, E4 |
| E7 | Hardening: non-UTF-8 names, long paths, large directories, cancellation (done) | E5, E6 |
| E8 | Contract for operations: new `Vfs` methods and DTOs, error variants, name rules, fake platform primitives, contract cases. `create_dir` and `rename` on both platforms | E7 |
| E9 | Copy and move: the portable walk, chunked copy, conflict naming, rollback, cross-device fallback, progress, cancellation | E8 |
| E10 | Trash and permanent delete on both platforms, including the removable/network refusal | E8 |

E3 and E4 can proceed in parallel once E1 and E2 are stable. E9 and E10 can
proceed in parallel once E8 is stable.

## 11. Decisions

| # | Decision | Rationale |
|---|---|---|
| D1 | v0.1 is read-only. **Superseded by D13 for v0.2** | Establish the data contract before mutation and undo semantics |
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
| D13 | v0.2 adds create folder, rename, copy, move, trash, and permanent delete, called only by the shell | Multi-select plus copy, cut, paste, rename and delete are what make an application recognisably a file explorer. Keeping writes out of the plugin API keeps a third-party plugin from destroying data |
| D14 | Operations are methods on `Vfs` with `Unsupported` default bodies, not a second trait | One trait object (`Box<dyn Vfs>`) stays the shell's only handle, and a read-only provider implements nothing extra |
| D15 | Conflicts resolve as "keep both" only | Never destroys data and needs no dialog. "Replace" and "skip" can be added later as a conflict-policy field on `OperationRequest` |
| D16 | Portable chunked copy instead of `std::fs::copy` / `CopyFileExW` | Progress and cancellation inside a single large file, and identical behaviour on both platforms. Costs ADS, xattrs, ACLs, and sparseness (§5.6) |
| D17 | Trash through the `trash` crate (5.4, MIT), behind the `trash` SPI primitive | One maintained implementation of the freedesktop spec and the Recycle Bin. Its `unsafe` stays in the dependency, as with `notify` |
| D18 | No undo in v0.2 | Trash already makes a delete recoverable. Undo needs an operation journal that is out of the POC's time budget |
| D19 | Per-item rollback of what the engine created | A failed or cancelled item leaves no half-copied folder, and rollback can never delete user data because it only removes entries it created |
| D20 | `trash` uses `default-features = false` with `freedesktop` and `coinit_apartmentthreaded` | Drops `jiff`, which only serves Trash listing, and keeps the Windows COM apartment requirement explicit |
| D21 | A rename to the unchanged name is a no-op before name validation | Confirming an unchanged name creates nothing and cannot fail on rules |
| D22 | A special entry as the whole item fails the item; inside a folder it is `Skipped` | "Skipped" means left out of a folder that otherwise completes; a skipped whole item would be a silent no-op |
| D23 | Real-disk factories report `trash: false` | The suite runs on the maintainer's machines and must never fill their Trash |
| D24 | `rustix` gains the `process` feature | `getuid` for `.Trash-$uid` |

## 12. Open questions

Still open:

- How deep should root discovery go: `/` and home only, or mounted volumes and removable media?
- Should file reads eventually become streaming rather than bounded chunks?
- Should the engine expose basic Unix mode and Windows attribute bits, or keep them entirely platform-internal?
- When should the first non-local provider be introduced: archives, remote, or virtual folders?
- (v0.2) Which further conflict policies, after "keep both": replace, skip, or ask per item?
- (v0.2) Should a copy on Windows use `CopyFileExW` with its progress callback to keep alternate data streams, at the cost of a second code path?
- (v0.2) Should the engine offer recursive folder size, so the status bar can show the size of a selected folder?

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
- [Plugin specification](plugin.md) — the read-only plugin API built on this contract
- [View specification](view.md) — the window frame that triggers file operations
