# Design Document

Feature: engine-operations, Jira MOR-17 and MOR-18 (slices E8, E9, E10).

## Overview

### 1.1 What changes, in plain terms

Today the engine can list, `stat`, read, and watch, but cannot change anything
on disk. After this work the shell can:

- create a folder and rename an entry, as short async calls that return the
  resulting `Entry`;
- start a copy, move, Trash, or permanent delete of a selection, and read a
  stream of progress, skip, failure, and finish events while it runs on its own
  thread, with the option to cancel.

Every operation is built from single OS calls behind the `PlatformFs` SPI.
`engine-fs-local` owns all policy: walking trees, conflict naming, chunked
copying, rollback, progress, and cancellation. The platform crates only wrap
syscalls. The fake platform models every new call and can fail any of them on
demand, which is how rollback and the cross-device fallback are proven without
a second disk.

### 1.2 The three safety rules

1. **Nothing is overwritten.** Every creating call (`mkdir`, `O_EXCL` create,
   `symlink`, `renameat2(RENAME_NOREPLACE)`, `MoveFileExW` without
   `MOVEFILE_REPLACE_EXISTING`) refuses an existing name at the OS level. A
   taken name is resolved by "keep both", detected by that same call.
2. **A move never loses its source.** A cross-device move deletes the source
   only after a complete, flushed copy. If the copy would be incomplete (a
   skipped link, a special file), the move fails and the source stays.
3. **Rollback only removes what the engine created.** Each entry the engine
   creates for an item is recorded; on failure or cancel those entries, and only
   those, are removed, deepest first.

### 1.3 Scope of this design

The design covers E8, E9, and E10 in full. `tasks.md` covers all three, because
MOR-17 and MOR-18 are delivered together on one branch.

## Architecture

### 2.1 Crates and responsibilities

| Crate | Adds |
|---|---|
| `engine-core` | `Vfs::create_dir`, `Vfs::rename`, `Vfs::start` with `Unsupported` defaults; `operation` module with the DTOs; `OperationStream` and `OperationHandle` next to `WatchHandle`; `AlreadyExists`, `InvalidName`, `DestinationInsideSource`; `NameRule`; `EngineError::code()` |
| `engine-fs-local` | SPI primitives, `PlatformReader`, `PlatformWriter`, `PlatformLink`, `LinkKind`, two `PlatformError` variants; `names` module (portable rules, conflict naming); `ops` module (validation, operation thread, copy, move, delete, Trash, rollback, progress); config fields; fake platform support; contract cases; property tests |
| `engine-platform-linux` | `names` (Linux rules), `ops.rs` (primitives), `trash.rs` (pre-checks and `trash` call), `mount_kind` in `roots.rs` |
| `engine-platform-windows` | `names.rs` compiled on every target, `ops.rs` (primitives), `trash.rs`, `ffi_ops.rs` (new approved `unsafe` file: `MoveFileExW`, `SetFileAttributesW`), reparse tag and volume path helpers in `volumes.rs` |
| workspace | `trash = 5.4` dependency, `rustix` gains the `process` feature |

The dependency direction is unchanged: platform crates depend on
`engine-fs-local` and `engine-core`; `engine-core` depends on neither. No
`mlua`, Iced, or tokio type enters `engine-core`.

### 2.2 Call flow of a long operation

```text
shell ── Vfs::start(request) ──▶ LocalFs::start
                                   │ 1. scope checks (no platform call)
                                   │ 2. blocking(): validate → Plan
                                   │    (canonicalize, lstat; nothing written)
                                   │ 3. spawn thread "morph-op"
                                   ▼
                     ┌──────────── morph-op thread ─────────────┐
                     │ counting walk (Copy only)                │
                     │ for each Item, in order:                 │
                     │   copy | move | trash | delete           │
                     │   Created_Set → rollback on fail/cancel  │
                     │ Finished(summary)                        │
                     └───────┬──────────────────────────────────┘
                             │ PlatformFs primitives (sync)
                             ▼
              LinuxPlatform | WindowsPlatform | FakePlatform

morph-op ── tokio::sync::mpsc (capacity 64) ──▶ LocalOperationStream
                                                  ▲
shell ◀── OperationHandle::next().await ──────────┘
shell ─── OperationHandle::cancel() ──▶ Arc<AtomicBool> read by morph-op
```

`create_dir` and `rename` are single blocking calls through the existing
`blocking()` helper, like `stat`.

### 2.3 Threads

| Thread | Count | Runs |
|---|---|---|
| Caller's executor | — | `start` scope checks; awaiting events |
| tokio blocking pool | 1 call per `start`, `create_dir`, `rename` | validation, `create_dir`, `rename`, `stat` |
| `morph-op` | 1 per running Operation | everything after validation |

`morph-op` is a plain `std::thread`, not a `spawn_blocking` task, for three
reasons: an operation can run for minutes and should not hold a pool thread;
the `trash` crate initialises COM on the calling thread on Windows, and a
dedicated thread keeps that apartment out of the shared pool; and the thread
name shows up in a debugger next to `morph-watch`. The thread is detached. It
ends after `Finished`, or after rollback when the Handle is dropped.

`tokio::sync::mpsc::Sender::blocking_send` panics when called from inside a
runtime context. `morph-op` never enters one, so the call is safe there; this is
noted at the call site.

## Verified facts (checked 2026-11-24)

| Fact | Source | Used in |
|---|---|---|
| `trash` 5.4.0 is current, MIT, `rust-version` 1.87 (workspace is 1.91) | `cargo info trash` | §8.3, D22 |
| `trash` 5.4.0 default features: `coinit_apartmentthreaded`, `jiff`, `freedesktop` | crate `Cargo.toml` | D22 |
| On Linux, `trash` 5.4.0 tries `$topdir/.Trash/$uid` and `$topdir/.Trash-$uid` for a file outside the home trash's mount, and on `PermissionDenied` **falls back to the home trash with a cross-device copy then delete** (`std::fs::copy`, a recursive `copy_dir_all`, then `remove_dir_all`) | `src/freedesktop.rs`, `delete_all_canonicalized` and `move_items_no_replace` (read, not run) | §8.3, D9 |
| On Windows, `trash` 5.4.0 uses `IFileOperation::DeleteItem` with `FOF_NO_UI \| FOF_ALLOWUNDO \| FOF_WANTNUKEWARNING`, and reports items the shell skipped through a progress sink | `src/windows.rs` (read, not run) | §8.3, D27 |
| rustix 1.1.6 provides `renameat_with` and `RenameFlags::NOREPLACE`, plus `openat`, `mkdirat`, `symlinkat`, `utimensat`, `unlinkat` | registry source | §8.1 |
| `std::fs::remove_file` on Windows deletes read-only files (`DeleteFile`, or `CreateFileW` plus `SetInformationByHandle` for read-only files) | docs.rust-lang.org, `std::fs::remove_file` | D3 |
| Windows reserved names are `CON PRN AUX NUL COM1–COM9 COM¹ COM² COM³ LPT1–LPT9 LPT¹ LPT² LPT³`, also with an extension; names must not end in a space or a period | learn.microsoft.com, "Naming Files, Paths, and Namespaces" | §6.1 |
| The Windows VM has Developer Mode on, so the `dev` user can create symlinks | `docs/references/windows-test-environment.md` | §10.4 |

The two `trash` behaviours marked "read, not run" are pinned by tests in tasks
10 and 11 before E10 closes (Requirement 25.2, 25.3).

## Data Models

### 4.1 `Vfs` methods (`crates/engine-core/src/vfs/mod.rs`)

```rust
#[async_trait]
pub trait Vfs: Send + Sync {
    // … existing methods unchanged …

    /// Creates the folder `name` inside `parent` and returns its entry.
    /// Called only by the application shell; plugins have no write access.
    async fn create_dir(&self, parent: &VfsPath, name: &str) -> Result<Entry> {
        let _ = (parent, name);
        Err(EngineError::unsupported("create_dir"))
    }

    /// Renames the entry at `path` within its folder, never replacing another.
    async fn rename(&self, path: &VfsPath, new_name: &str) -> Result<Entry> {
        let _ = (path, new_name);
        Err(EngineError::unsupported("rename"))
    }

    /// Starts a copy, move, Trash, or permanent delete and returns at once.
    async fn start(&self, request: OperationRequest) -> Result<OperationHandle> {
        let _ = request;
        Err(EngineError::unsupported("start"))
    }
}
```

`async-trait` supports default bodies, and the trait stays object-safe; the
existing `vfs_is_object_safe` test keeps proving it.

### 4.2 Operation DTOs (`crates/engine-core/src/operation.rs`)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OperationKind { Copy, Move, Trash, DeletePermanently }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationRequest {
    pub kind: OperationKind,
    pub sources: Vec<VfsPath>,
    /// The folder to copy or move into. `None` for `Trash` and `DeletePermanently`.
    pub destination: Option<VfsPath>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum OperationEvent {
    Progress {
        items_done: u64,
        items_total: u64,
        bytes_done: u64,
        bytes_total: u64,
        current: Option<VfsPath>,
    },
    Skipped { path: VfsPath, error: EngineError },
    ItemFailed {
        source: VfsPath,
        error: EngineError,
        /// Entries the engine created for this item that still exist: the
        /// complete copy of a move whose source could not be deleted, or the
        /// entries rollback could not remove. Empty after a clean rollback.
        remaining: Vec<VfsPath>,
    },
    Finished(OperationSummary),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OperationSummary {
    pub completed: Vec<CompletedItem>,
    pub failed: u64,
    pub skipped: u64,
    pub cancelled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedItem {
    pub source: VfsPath,
    /// The new entry for a copy or move; `None` for Trash and delete.
    pub result: Option<Entry>,
}
```

In `crates/engine-core/src/vfs/mod.rs`, next to `WatchStream`:

```rust
#[async_trait]
pub trait OperationStream: Send {
    /// The next event. `None` on every call after `Finished` was returned.
    async fn next(&mut self) -> Option<OperationEvent>;
    /// Requests cancellation. Never blocks; harmless to call any number of times.
    fn cancel(&self);
}

pub struct OperationHandle { stream: Box<dyn OperationStream> }

impl OperationHandle {
    pub fn new(stream: Box<dyn OperationStream>) -> Self;
    pub async fn next(&mut self) -> Option<OperationEvent>;
    pub fn cancel(&self);
}
// Debug prints "OperationHandle". Dropping the handle drops the stream, and a
// provider's stream cancels the operation in its Drop.
```

`OperationHandle` is `Send` but **not** `Sync`, and `next` takes
`&mut self`, so one task owns the handle for the whole operation. The
usable pattern is a `tokio::select!` between `handle.next()` and a
cancellation signal: drop the `next` future, then call `handle.cancel()` —
`cancel` never blocks, because the provider's stream reads an `AtomicBool`
shared with its operation thread. A second task cannot call `cancel` while
the first awaits `next`, because the borrows cannot be split; a shell that
wants a cancel button independent of the event loop needs its own signal that
the event task selects on.

### 4.3 Errors, `NameRule`, codes, and the mapping table

New variants in `crates/engine-core/src/error/mod.rs`:

```rust
#[error("already exists: {path}")]
AlreadyExists { path: VfsPath },
#[error("invalid name {name:?}: {reason}")]
InvalidName { name: String, reason: NameRule },
#[error("cannot copy or move {source_dir} into {destination}, which is inside it")]
DestinationInsideSource { source_dir: VfsPath, destination: VfsPath },
```

`engine.md` §4.7 names the first field `source`. `thiserror` 2.0.21 treats any
field named `source` as the error's cause (`thiserror-impl/src/prop.rs`) and
requires it to implement `std::error::Error`, which `VfsPath` does not and
should not. The field is therefore `source_dir`; it is always a directory,
because only a directory can contain the destination. `engine.md` is updated
to match (D28).

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NameRule {
    Empty, DotOrDotDot, Separator, Nul,
    ForbiddenCharacter(char), ReservedName, TrailingDotOrSpace, TooLong,
}
```

`NameRule`'s `Display` gives the messages the MOR-24 dialog shows:

| Rule | Message |
|---|---|
| `Empty` | `a name can't be empty` |
| `DotOrDotDot` | `"." and ".." are reserved` |
| `Separator` | `names can't contain a path separator` |
| `Nul` | `names can't contain a NUL character` |
| `ForbiddenCharacter(c)` | `names can't contain '{c}'` (control characters as `U+00XX`) |
| `ReservedName` | `this name is reserved by Windows` |
| `TrailingDotOrSpace` | `names can't end with a dot or a space` |
| `TooLong` | `the name is too long` |

`EngineError::code()` returns the variant name and is the stable value the
plugin boundary already promises (`plugin.md` §12: "Codes are the
`EngineError` variant names"). The table goes into `engine.md` §4.7:

| Variant | Code |
|---|---|
| `NotFound` | `NotFound` |
| `PermissionDenied` | `PermissionDenied` |
| `InvalidPath` | `InvalidPath` |
| `NotDirectory` | `NotDirectory` |
| `IsDirectory` | `IsDirectory` |
| `Unsupported` | `Unsupported` |
| `Io` | `Io` |
| `Cancelled` | `Cancelled` |
| `Internal` | `Internal` |
| `AlreadyExists` | `AlreadyExists` |
| `InvalidName` | `InvalidName` |
| `DestinationInsideSource` | `DestinationInsideSource` |

**Mapping table** (`to_engine(err, op, path)` in
`crates/engine-fs-local/src/error.rs`; rows 1–7 exist, 8–9 are new):

| # | `PlatformError` | `EngineError` |
|---|---|---|
| 1 | `NotFound` | `NotFound { path }` |
| 2 | `PermissionDenied` | `PermissionDenied { path }` |
| 3 | `NotDirectory` | `NotDirectory { path }` |
| 4 | `IsDirectory` | `IsDirectory { path }` |
| 5 | `InvalidPath { reason }` | `InvalidPath { path, "{op}: {reason}" }` |
| 6 | `Unsupported { operation }` | `Unsupported { "{op}: {operation}" }` |
| 7 | `Io { kind, message }` | `Io { kind, "{op} {path}: {message}" }` |
| 8 | `AlreadyExists` | `AlreadyExists { path }` |
| 9 | `CrossDevice` | `Io { Other, "{op} {path}: cross-device rename" }` |

Callers choose `path` per call so the error names the right entry; §7.1 and
§7.2 list the choices for `create_dir` and `rename`. Two operation names pass
through **unprefixed** because the shell matches them exactly:
`Unsupported { operation: "trash" }` from the platform's `trash`, and the
engine's own `copy.special_file` and `copy.junction`. A helper
`to_engine_exact_unsupported` does this, as `watch` already does for its
operation names.

`PlatformError::from_io` gains two arms: `ErrorKind::AlreadyExists` →
`AlreadyExists`, `ErrorKind::CrossesDevices` → `CrossDevice`.
`ErrorKind::DirectoryNotEmpty` stays `Io { Other }` (`engine.md` §4.7).

## Components and Interfaces

### 5.1 SPI additions (`crates/engine-fs-local/src/spi.rs`)

```rust
use engine_core::NameRule;

/// What a link points at, as far as the platform distinguishes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// The platform does not distinguish link kinds (Linux, the fake).
    Unspecified,
    /// A Windows file symbolic link.
    File,
    /// A Windows directory symbolic link.
    Directory,
    /// A Windows junction (mount point reparse point).
    Junction,
}

/// A link read without following it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformLink {
    /// The stored target, byte for byte; relative targets stay relative.
    pub target: PathBuf,
    pub kind: LinkKind,
}

/// Sequential reader over one regular file. Owns the OS handle.
pub trait PlatformReader: Send {
    /// Reads into `buf` from the current position. `Ok(0)` means end of file.
    /// Never returns more than `buf.len()`.
    fn read_chunk(&mut self, buf: &mut [u8]) -> PlatformResult<usize>;
}

/// Writer over one newly created file. Owns the OS handle; dropping it
/// without `finish` closes the file and leaves what was written.
pub trait PlatformWriter: Send {
    /// Writes all of `bytes` or fails.
    fn write_chunk(&mut self, bytes: &[u8]) -> PlatformResult<()>;
    /// Flushes and closes. `durable: true` also forces the data to stable
    /// storage (`fsync` / `FlushFileBuffers`).
    fn finish(self: Box<Self>, durable: bool) -> PlatformResult<()>;
}

pub enum PlatformError {
    // … existing variants …
    /// Something already exists at the path a creating call targeted.
    AlreadyExists,
    /// Source and target of a rename are on different filesystems.
    CrossDevice,
}

pub trait PlatformFs: Send + Sync + 'static {
    // … existing methods …

    /// Creates one directory. Fails with `AlreadyExists` if anything exists at
    /// `path`, `NotFound` if the parent is missing.
    fn create_dir(&self, path: &Path) -> PlatformResult<()> { unsupported("create_dir") }

    /// Renames `from` to `to`, never replacing an existing `to`. Returns
    /// `CrossDevice` when the two are on different filesystems. A case-only
    /// rename on a case-insensitive filesystem succeeds.
    fn rename_noreplace(&self, from: &Path, to: &Path) -> PlatformResult<()> { unsupported("rename_noreplace") }

    /// Opens a regular file for sequential reading without following a final
    /// link and without blocking on a FIFO. Anything else is `Unsupported`.
    fn open_read(&self, path: &Path) -> PlatformResult<Box<dyn PlatformReader>> { unsupported("open_read") }

    /// Creates and opens a new file for writing; `AlreadyExists` if anything,
    /// including a dangling link, exists at `path`.
    fn create_new(&self, path: &Path) -> PlatformResult<Box<dyn PlatformWriter>> { unsupported("create_new") }

    /// Reads a link without following it.
    fn read_link(&self, path: &Path) -> PlatformResult<PlatformLink> { unsupported("read_link") }

    /// Creates a link at `path` with `link`'s target and kind;
    /// `AlreadyExists` if anything exists at `path`.
    fn create_symlink(&self, link: &PlatformLink, path: &Path) -> PlatformResult<()> { unsupported("create_symlink") }

    /// Applies the metadata a copy keeps (modified time; Linux permission
    /// bits; Windows read-only and hidden attributes) from `source` to `copy`.
    /// `copy` is always a file or directory the engine created.
    fn set_copied_meta(&self, source: &Path, copy: &Path) -> PlatformResult<()> { unsupported("set_copied_meta") }

    /// Removes one file, special file, or link of any kind, never its target.
    fn remove_file(&self, path: &Path) -> PlatformResult<()> { unsupported("remove_file") }

    /// Removes one empty directory.
    fn remove_dir(&self, path: &Path) -> PlatformResult<()> { unsupported("remove_dir") }

    /// Moves one entry to the user's Trash or Recycle Bin. Returns exactly
    /// `Unsupported { operation: "trash" }`, without touching the entry, where
    /// no restorable trash exists.
    fn trash(&self, path: &Path) -> PlatformResult<()> { unsupported("trash") }

    /// Applies this platform's filename rules. Pure: no syscall, no panic.
    fn validate_name(&self, name: &OsStr) -> Result<(), NameRule> {
        crate::names::portable_rules(name)
    }
}
```

`unsupported(op)` is a private helper returning
`Err(PlatformError::Unsupported { operation: op.to_owned() })`.

`validate_name` takes `&OsStr`, not `&str`: `create_dir` and `rename` pass the
user's `&str` through `OsStr::new`, while conflict naming (§6.2) must check
names derived from on-disk names that may not be valid Unicode on Linux.

### 5.2 New SPI obligations

Added to the obligation list in `crates/engine-fs-local/src/lib.rs` and checked
by the contract suite:

9. **Creating calls never replace.** `create_dir`, `create_new`,
   `create_symlink`, and `rename_noreplace` fail with `AlreadyExists` when
   anything, including a dangling link, exists at the target.
10. **No new call follows a final link.** `open_read` refuses a link;
    `remove_file` and `trash` act on the link itself; `rename_noreplace` moves
    the link itself.
11. **`open_read` never blocks on a special file.** It returns `Unsupported`
    for anything but a regular file, and it opens in a way that cannot block
    (Linux `O_NONBLOCK`).
12. **Handles live only in readers and writers.** A `PlatformReader` or
    `PlatformWriter` is, with `DirCursor` and `PlatformWatch`, the only place an
    OS handle may live. Dropping one releases the handle.
13. **`trash` refuses rather than destroys.** Where no restorable trash exists
    it returns `Unsupported { operation: "trash" }` without touching the entry.
14. **`validate_name` is pure.** No syscall, no panic, deterministic.

The methods have default bodies so the test doubles that implement only the
read path (`Minimal` and `CountingPlatform` in unit tests, `StdPlatform`)
keep compiling, and a future read-only platform needs no code. The risk of a
real platform forgetting one is covered by the contract suite, which runs every
operation case against `LinuxPlatform` and `WindowsPlatform`.

### 5.3 Decorators (`crates/engine-fs-local/src/testing/decorators.rs`)

`PlatformOp` gains `CreateDir`, `RenameNoReplace`, `OpenRead`, `CreateNew`,
`ReadLink`, `CreateSymlink`, `SetCopiedMeta`, `RemoveFile`, `RemoveDir`,
`Trash`, `ValidateName`, plus `ReadChunk`, `WriteChunk`, and `FinishWrite`,
which only the fake's fault mechanism (§9.2) uses. `CountingPlatform` records
every `PlatformFs` call and passes readers and writers through unwrapped.
`RenameNoReplace` and `CreateSymlink` record the destination path. `GatedPlatform`
forwards every new method unchanged.

`validate_name` is recorded too. It runs after the scope check, so the existing
case `foreign_provider_path_never_reaches_platform` still sees zero calls.

### 5.4 Configuration (`LocalFsConfig`)

| Field | Default | Rule |
|---|---|---|
| `operation_chunk_size` | 1 MiB | clamped to 4 KiB ..= 16 MiB |
| `operation_progress_interval` | 100 ms | zero means "every chance"; tests use it |
| `operation_queue_capacity` | 64 | 0 is treated as 1 |

Tests set a 4 KiB chunk so cancellation and fault cases need only small files.

### 5.5 Module layout

```text
crates/engine-core/src/
  operation.rs            OperationKind, OperationRequest, OperationEvent,
                          OperationSummary, CompletedItem
  vfs/mod.rs              + create_dir, rename, start; OperationStream, OperationHandle
  error/mod.rs            + AlreadyExists, InvalidName, DestinationInsideSource,
                          NameRule, EngineError::code

crates/engine-fs-local/src/
  names.rs                portable_rules, split_name, conflict_name
  edit.rs                 create_dir_blocking, rename_blocking
  ops/mod.rs              start(): scope checks, spawn, LocalOperationStream
  ops/plan.rs             validation → Plan (dedupe, nesting, inside-source)
  ops/runner.rs           morph-op body: item loop, events, panic guard
  ops/sink.rs             EventSink: progress throttle, counters, channel
  ops/walk.rs             list_dir_checked (listing + link-swap re-check)
  ops/count.rs            counting walk
  ops/copy.rs             copy_item, copy_file, top-level conflict loop
  ops/moving.rs           move_item, cross-device fallback
  ops/delete.rs           delete_tree
  ops/rollback.rs         CreatedSet
  ops/trash.rs            trash_item

crates/engine-platform-linux/src/
  names.rs                validate_name: portable + 255 bytes
  ops.rs                  create_dir, rename_noreplace, open_read, create_new,
                          links, set_copied_meta, remove_*
  trash.rs                Removable/Network refusal, per-volume check, trash::delete
  roots.rs                + mount_kind(mountinfo, path), mount_point_of

crates/engine-platform-windows/src/
  names.rs                Windows rules, compiled on every target
  ops.rs                  primitives on verbatim paths
  trash.rs                volume kind refusal, trash::delete on the plain path
  ffi_ops.rs              MoveFileExW, SetFileAttributesW (approved unsafe)
  volumes.rs              + reparse_tag(path), volume_kind(path)
```

`ops/moving.rs` is not `move.rs` because `move` is a keyword.

## Names

### 6.1 Filename rules

`engine_fs_local::names::portable_rules(name: &OsStr) -> Result<(), NameRule>`
checks, in this order, and returns the first failure:

1. `Empty`: the name has no bytes.
2. `DotOrDotDot`: the name is `.` or `..`.
3. `Nul`: the encoded bytes contain `0x00`.
4. `Separator`: the encoded bytes contain `/`.

Each platform extends the list in the precedence of Requirement 5.8:

| Step | Linux (`LinuxPlatform`) | Windows (`WindowsPlatform`) | Fake |
|---|---|---|---|
| 4 `Separator` | `/` | `/` or `\` | `/` |
| 5 `ForbiddenCharacter` | — | first of `< > : " \| ? *` or U+0001–U+001F | — |
| 6 `ReservedName` | — | stem before the first `.`, compared ASCII-case-insensitively, is a reserved name (§3) | — |
| 7 `TrailingDotOrSpace` | — | last character is `.` or ` ` | — |
| 8 `TooLong` | more than 255 bytes | more than 255 UTF-16 units (`encode_wide().count()`) | more than 255 bytes |

`NUL` is checked before `ForbiddenCharacter` so `a\0b` reports `Nul` on every
platform. `COM0` and `LPT0` are not reserved; Microsoft's list starts at 1.

The Windows rules live in `crates/engine-platform-windows/src/names.rs`, and
`lib.rs` declares `mod names;` **without** `#[cfg(windows)]`, with
`#[cfg_attr(not(windows), allow(dead_code))]`. Their unit tests, including the
never-panics property, therefore run in `cargo test --workspace` on Linux CI.
They use only `std` and `engine-core`, so they compile everywhere. On Windows
the module sees the native `OsStr` through `encode_wide`; elsewhere the tests
feed `&str` through a `validate_windows_name_str` entry point that applies the
same rules to `char`s. Both entry points share one rule function over an
iterator of UTF-16 units, so they cannot drift.

### 6.2 Conflict naming

```rust
/// The `n`-th "keep both" variant of `name`. `n >= 1`.
pub(crate) fn conflict_name(name: &OsStr, n: u32, is_dir: bool) -> OsString;
pub(crate) fn split_name(name: &OsStr, is_dir: bool) -> (OsString /*stem*/, OsString /*ext incl. dot*/);
```

`split_name`:

- A directory never has an extension: `photos.2026` → (`photos.2026`, ``).
- Otherwise the extension starts at the **last** `.` whose index is greater
  than 0 and that is not the last character: `report.pdf` → (`report`,
  `.pdf`); `archive.tar.gz` → (`archive.tar`, `.gz`); `.bashrc` →
  (`.bashrc`, ``); `notes.` → (`notes.`, ``).
- Splitting works on the native encoding without lossy conversion. The split
  point is an ASCII `.`, so on Unix the function slices bytes through
  `OsStrExt::{as_bytes, from_bytes}` and on Windows it slices UTF-16 units
  through `encode_wide` and `OsString::from_wide`. Both are safe `std` APIs, so
  `engine-fs-local` keeps `#![forbid(unsafe_code)]`.

`conflict_name` returns `stem + " (n)" + ext`. Copy and move call it in a loop:

```text
for n in 0..=9999:
    candidate = if n == 0 { name } else { conflict_name(name, n, is_dir) }
    if n > 0:
        while platform.validate_name(candidate) == Err(TooLong) and stem not empty:
            shorten stem by one character (valid Unicode) or one unit, rebuild
        if let Err(rule) = platform.validate_name(candidate): fail item, InvalidName
    match creating_call(dest.join(candidate)):
        Ok            → done
        AlreadyExists → continue
        other error   → fail item
fail item with AlreadyExists(dest/name (9999))
```

- `n == 0` is the original name. It is not validated: it already exists on
  disk, and refusing to copy `trail.` from one NTFS folder to another would
  make the copy fail where the source is fine.
- Shortening removes whole characters when the stem is valid Unicode, so a
  shortened name never ends in half a UTF-8 sequence; for a non-Unicode stem
  it removes one byte (Unix) or one UTF-16 unit (Windows), never splitting a
  surrogate pair.
- The creating call decides. Two operations racing for `report (1).pdf` both
  try it; exactly one wins, and the other moves on to `(2)`.

## Operations in the Provider

### 7.1 `create_dir`

```text
create_dir(parent, name):
  check_scope(parent)                                  InvalidPath, no platform call
  platform.validate_name(OsStr::new(name))             InvalidName { name, reason }
  target = parent.join(name)                           Internal if join fails (cannot after validation)
  blocking("create_dir"):
    platform.create_dir(target):
      AlreadyExists        → AlreadyExists { target }
      NotFound             → NotFound { parent }
      NotDirectory         → NotDirectory { parent }
      other                → to_engine(err, "create_dir", target)
    stat_blocking(target)                              the returned Entry
```

The `Entry` comes from the same `stat_blocking` that `stat` uses, so its id
matches the one `list` and the watch report.

### 7.2 `rename`

```text
rename(path, new_name):
  check_scope(path)
  path.is_root()                                       InvalidPath "cannot rename a root"
  if OsStr::new(new_name) == path.file_name():         exact, case-sensitive comparison
      return blocking(stat_blocking(path))             no-op; NotFound if missing
  platform.validate_name(OsStr::new(new_name))         InvalidName
  target = parent.join(new_name)
  blocking("rename"):
    platform.rename_noreplace(path, target):
      AlreadyExists        → AlreadyExists { target }
      NotFound             → NotFound { path }
      CrossDevice          → Io { Other } (row 9; same-folder renames cannot cross devices
                             except on unusual bind mounts)
      other                → to_engine(err, "rename", path)
    stat_blocking(target)
```

The no-op check runs before name validation on purpose: the rules exist to
stop the engine creating a bad name, and confirming an unchanged name creates
nothing. A Windows case-only rename (`notes.txt` → `Notes.txt`) is not equal
under the exact comparison, so it reaches `MoveFileExW`, which accepts it.

### 7.3 `start`: validation and the `Plan`

```rust
struct Plan {
    kind: OperationKind,
    items: Vec<PlanItem>,             // request order, collapsed
    destination: Option<Destination>,
}
struct PlanItem { source: VfsPath, key: PathBuf, is_dir: bool }
struct Destination { path: VfsPath, canonical: PathBuf }
```

On the caller's thread, before any platform call:

1. `check_scope` on every source and the destination.
2. `destination` is `Some` exactly for `Copy` and `Move`; otherwise
   `InvalidPath` naming the operation (`"copy needs a destination"`,
   `"trash takes no destination"`).
3. No source is a root (`InvalidPath "cannot operate on a root"`).

Then one `blocking("start")` call:

4. Destination: `canonicalize` (missing → `NotFound { destination }`), then
   `lstat` of the canonical path; not a directory → `NotDirectory`. A symlink to
   a directory is accepted, as `list` accepts one.
5. Each source gets an identity **key**, computed exactly as `stat_blocking`
   derives an id (canonical parent plus the link's own name for a link; the
   fully canonical path otherwise). A source whose `lstat` fails keeps its
   lexical path as the key and stays in the plan; it fails later as an Item.
6. Duplicates by key are dropped, keeping the first.
7. For `Copy` and `Move`: if any directory source's key is a prefix of
   `destination.canonical` (component-wise `Path::starts_with`), return
   `DestinationInsideSource { source_dir, destination }`.
8. For `Move`, `Trash`, `DeletePermanently`: drop a source whose key lies
   strictly inside another directory source's key. For `Copy` both stay: the
   user asked for two copies.

Nothing is written during validation; the contract case
`start_rejects_destination_inside_source` proves it with a `CountingPlatform`
that sees no creating or removing call.

### 7.4 The operation thread and the stream

```rust
struct LocalOperationStream {
    rx: tokio::sync::mpsc::Receiver<OperationEvent>,
    cancel: Arc<AtomicBool>,
    done: bool,
    seen_failed: u64,
    seen_skipped: u64,
}
```

- `next()`: `None` once `done`. Otherwise `rx.recv().await`; a `Finished`
  sets `done`. If the channel closes without `Finished` (the thread was killed,
  which `catch_unwind` makes unreachable in practice), the stream returns one
  synthesised `Finished` with the counts it saw, empty `completed`, and
  `cancelled: true`, then `None`.
- `cancel()`: `cancel.store(true, SeqCst)`.
- `Drop`: sets `cancel`. Dropping `rx` makes every later send fail, which the
  thread treats as "consumer gone": it stops sending, finishes the rollback of
  the current Item, and exits.

`EventSink` on the thread:

- `progress(..)`: sends only if `operation_progress_interval` has passed since
  the last progress it sent, with `try_send`; a full queue drops it (the next
  one supersedes it).
- `skipped`, `item_failed`, `finished`: `blocking_send`; an `Err` means the
  consumer is gone.
- Counts `skipped` and `failed` as it sends, so the summary equals the events.

Runner:

```text
run(plan):
  summary = default; cancelled = false
  if kind == Copy: bytes_total = counting_walk(all items)   (cancellable)
  for item in plan.items:
      if cancel or consumer gone: cancelled = true; break
      sink.progress(current = item.source)
      created = CreatedSet::new()
      outcome = catch_unwind(AssertUnwindSafe(|| run_item(item, &mut created)))
      match outcome:
        Ok(Done(result))            → summary.completed.push(CompletedItem { source, result })
        Ok(Failed(error, remaining))→ sink.item_failed(source, error, remaining)
                                      if error == Cancelled: cancelled = true; break
        Err(panic)                  → remaining = created.rollback()
                                      sink.item_failed(source, Internal("operation panicked"), remaining)
                                      break
      items_done += 1
  sink.finished(summary with cancelled)
```

`run` itself is also wrapped in `catch_unwind`, so a panic outside an Item
(the counting walk, the sink) still ends with `Finished`. Thread spawn failure
is `Internal` from `start`.

### 7.5 Copy

```text
copy_item(src, dest_dir, mode):            mode = Copy | MoveFallback
  meta = lstat(src)                        NotFound → Failed
  match meta.kind:
    File      → reader = open_read(src); top = keep_both(create_new); copy_bytes; finish(durable)
                set_copied_meta(src, top) → Skipped on error
    Symlink   → link = read_link(src)
                Junction → Failed(Unsupported "copy.junction")
                top = keep_both(create_symlink(link))  PermissionDenied → Failed
    Other     → Failed(Unsupported "copy.special_file")
    Directory → top = keep_both(create_dir); walk(src, top); dir metadata pass
  Done(stat_blocking(top))
```

Top-level entries that would be `Skipped` inside a folder fail the Item
instead (a special file, a junction, a link without privilege): a copy of one
such entry has nothing else to complete.

The directory walk is iterative (an explicit stack), so depth costs heap, not
call stack:

```text
walk(src_root, dst_root):
  stack = [(src_root, dst_root, verified_canonical(src_root))]
  while let Some((src, dst, canon)) = stack.pop():
      children = list_dir_checked(src, canon)    full listing, cursor closed
      for child in children:
          check cancel → Failed(Cancelled)
          s = src/name; d = dst/name
          match child.kind:
            Directory → create_dir(d); created.push(Dir d); stack.push((s, d, canon/name)); dirs.push((s, d))
            File      → copy_file(s, d)
            Symlink   → link = read_link(s)
                        Junction           → skip_or_fail(s, Unsupported "copy.junction")
                        create_symlink(link, d):
                          Ok                → created.push(Link d)
                          PermissionDenied  → skip_or_fail(s, PermissionDenied)
            Other     → skip_or_fail(s, Unsupported "copy.special_file")
  for (s, d) in dirs, deepest first: set_copied_meta(s, d) → Skipped on error
  set_copied_meta(src_root, dst_root) last

copy_file(s, d):
  reader = open_read(s)                    before creating, so an unreadable file creates nothing
  writer = create_new(d); created.push(File d)
  loop: check cancel; n = reader.read_chunk(buf); if n == 0 break
        writer.write_chunk(&buf[..n]); bytes_done += n; sink.progress(..)
  writer.finish(durable = mode == MoveFallback)
  set_copied_meta(s, d) → Skipped on error

skip_or_fail(path, error):
  Copy         → sink.skipped(path, error)
  MoveFallback → Failed(error)             (D4)
```

- One `Vec<u8>` of `operation_chunk_size` bytes is allocated per Operation and
  reused for every file.
- The writer is dropped before any rollback, so Windows can delete the file.
- Directory metadata is applied after the whole Item is copied, deepest first,
  for two reasons: writing children changes a directory's modified time, and a
  copied Linux directory with mode `0555` would otherwise stop the engine from
  creating its children, or from removing them during rollback.
- `list_dir_checked(dir, expected)` (§7.7) is shared with delete.

### 7.6 Move

```text
move_item(src, dest):
  if canonical(parent(src)) == dest.canonical: Done(stat(src))       no-op
  for each candidate name (keep_both loop, §6.2):
     rename_noreplace(src, dest/candidate):
        Ok            → Done(stat(dest/candidate))
        AlreadyExists → next candidate
        CrossDevice   → break to fallback
        other         → Failed(error)                                nothing was created
  fallback:
     sink.add_bytes_total(count(src))
     copy_item(src, dest, MoveFallback)       Failed → rollback, Failed(error, remaining)
     delete_tree(src)                         Err(e) → Failed(e, remaining = [top copy]), no rollback
     Done(stat(top copy))
```

The fallback restarts conflict naming from the original name: the copy's own
creating calls decide which name is free.

### 7.7 Permanent delete and the directory re-check

```text
delete_tree(path):
  meta = lstat(path)                      NotFound → Failed
  if meta.kind != Directory: remove_file(path); return
  post-order, iterative:
     stack = [(path, verified_canonical(path), expanded = false)]
     on first visit: children = list_dir_checked(dir, canon)
                     remove every non-directory child with remove_file (cancel check per entry)
                     push directory children
     on second visit: remove_dir(dir)
```

`list_dir_checked(dir, expected)` opens and reads the whole directory, closes
the cursor, then calls `canonicalize(dir)` and fails the Item with
`Internal("{dir} changed while it was being walked")` unless the result equals
`expected`. `expected` is the verified canonical parent joined with the child's
enumerated name. This catches a directory that was replaced by a link between
`lstat` and `open_dir` (which follows links by SPI contract): without it, a
delete could remove the link target's contents.

A narrower window remains between this check and each removal. Closing it
needs handle-relative calls (`unlinkat` on a directory descriptor, and the
Windows equivalent) that the SPI does not model; it is a known limitation,
recorded in `engine.md` §5.6 (D20). The race needs another process with write
access to the folder being deleted.

A delete has no rollback: removed entries are gone. A failure part-way reports
`ItemFailed` with the first error and an empty `remaining`.

### 7.8 Rollback

```rust
struct CreatedSet { entries: Vec<Created> }
struct Created { path: VfsPath, kind: CreatedKind }   // Dir | File | Link

impl CreatedSet {
    /// Removes entries newest first. `NotFound` counts as removed. Returns
    /// the entries that still exist.
    fn rollback(self, platform: &dyn PlatformFs) -> Vec<VfsPath>;
}
```

Newest-first order is deepest-first, because every child is created after its
parent. A removal that fails (for example another process added a file inside
a directory the engine created) is recorded and rollback continues, so one
failure does not leave the rest behind. Rollback never removes a path that is
not in the set: a file another process added inside a created directory makes
that directory's `remove_dir` fail, and the directory is reported in
`remaining` instead.

### 7.9 Progress

- `items_total` = number of Items in the Plan; `items_done` rises after each
  Item, whether it succeeded or failed.
- `bytes_total` for `Copy` comes from one counting walk over all Items before
  the first byte is written (D7). The walk uses `list_dir_checked` and `lstat`
  data only, never `open_read`, counts regular file sizes, and treats a listing
  error as "count what was reached"; the real error surfaces when the Item runs.
- For `Move`, `bytes_total` starts at 0 and grows by an Item's count when that
  Item falls back to copying.
- When a file grows during the copy, `bytes_total` is raised to `bytes_done`
  rather than letting `bytes_done` pass it, so neither value ever decreases and
  `bytes_done <= bytes_total` always holds.
- `Trash` and `DeletePermanently` report items only; their byte fields stay 0.

### 7.10 Cancellation

The token is read before each Item, before each entry of every walk (counting,
copy, delete), and before each Chunk. A `Trash` call is one OS call and is not
interrupted. On cancellation inside an Item:

- copy, or the copy half of a move: the writer is dropped, the Created_Set is
  rolled back, and the Item is reported as `ItemFailed { error: Cancelled,
  remaining }`;
- delete: the walk stops; the Item is reported as `ItemFailed { error:
  Cancelled, remaining: [] }`;
- the source half of a cross-device move: cancellation is **not** checked once
  the source deletion has started, because stopping there would leave a
  partial source next to a complete copy for no benefit. The Item completes.

Then `Finished { cancelled: true }`. Items already completed stay completed.

## Platform implementations

### 8.1 Linux (`crates/engine-platform-linux/src/ops.rs`, `names.rs`)

Every primitive calls `reject_overlong` on each path first. The crate keeps
`#![forbid(unsafe_code)]`: rustix and `std` cover every call.

| Primitive | Implementation |
|---|---|
| `validate_name` | `portable_rules`, then `TooLong` above 255 bytes |
| `create_dir` | `std::fs::create_dir` (`mkdir`, mode `0o777 & !umask`); `EEXIST` → `AlreadyExists` through `from_io` |
| `rename_noreplace` | `rustix::fs::renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)`; errno mapping below |
| `open_read` | `rustix::fs::open(path, RDONLY \| NOFOLLOW \| NONBLOCK \| CLOEXEC)` → `OwnedFd` → `File`; `fstat` through `File::metadata`; not a regular file → `Unsupported("open_read of a non-regular file ({kind})")`; `ELOOP` (the path is a link) → `Unsupported("open_read of a link")` |
| reader | `File::read`, retrying `Interrupted` |
| `create_new` | `OpenOptions::new().write(true).create_new(true)`, `O_EXCL` |
| writer | `write_all`; `finish(durable)` calls `sync_all` when `durable` |
| `read_link` | `std::fs::read_link` → `PlatformLink { target, kind: Unspecified }` |
| `create_symlink` | `std::os::unix::fs::symlink(target, path)`; kind ignored |
| `set_copied_meta` | `symlink_metadata(source)`; `rustix::fs::utimensat(CWD, copy, {atime, mtime of source}, SYMLINK_NOFOLLOW)`; then `set_permissions(copy, mode & 0o777)` |
| `remove_file` | `std::fs::remove_file` (`unlink`) |
| `remove_dir` | `std::fs::remove_dir` (`rmdir`) |
| `trash` | §8.3 |

`rename_noreplace` errno mapping, in a pure function
`noreplace_outcome(errno) -> Outcome` so it is unit-testable:

| errno | Result |
|---|---|
| none | `Ok` |
| `EEXIST` | `AlreadyExists` |
| `EXDEV` | `CrossDevice` |
| `EINVAL`, `ENOSYS` | fallback: `lstat(to)` exists → `AlreadyExists`; missing → plain `renameat`; that call's errno maps through `from_io` |
| other | `from_io(io::Error::from_raw_os_error(errno))` |

`EINVAL` also means "a directory into its own subdirectory". The fallback's
plain `renameat` then fails with `EINVAL` again, which maps to `InvalidPath`,
so the fallback does not hide that error. The fallback's race (another process
creating `to` between the `lstat` and the `renameat`) is commented at the call
and recorded in `engine.md` §7.1. It applies only on filesystems without
`RENAME_NOREPLACE` support (older NFS, some FUSE mounts).

The permission mask `0o777` drops setuid, setgid, and sticky bits, so copying
a setuid program does not create another one.

`rustix` gains the `process` feature (for `getuid`, used by §8.3) in the root
manifest. `mknodat`, used by the Linux fixture factory to create a FIFO, is in
the `fs` feature already enabled.

### 8.2 Windows (`crates/engine-platform-windows/src/ops.rs`, `ffi_ops.rs`)

Every path goes through `to_verbatim` immediately before the OS call, as the
read path does. Errors go through `platform_error`, which gains:

| OS error | `PlatformError` |
|---|---|
| 80 `ERROR_FILE_EXISTS`, 183 `ERROR_ALREADY_EXISTS` | `AlreadyExists` |
| 17 `ERROR_NOT_SAME_DEVICE` | `CrossDevice` |
| 1314 `ERROR_PRIVILEGE_NOT_HELD` | `PermissionDenied` |
| 32, 33 (existing) | `Io { Busy }` |

| Primitive | Implementation |
|---|---|
| `validate_name` | `names::validate(name)` (§6.1) |
| `create_dir` | `std::fs::create_dir` |
| `rename_noreplace` | `ffi_ops::move_file_no_replace(from, to)`: `MoveFileExW(from, to, 0)`, flags without `MOVEFILE_REPLACE_EXISTING` and `MOVEFILE_COPY_ALLOWED`; on `FALSE`, `io::Error::last_os_error()` |
| `open_read` | `OpenOptions::new().read(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)`; the default share mode equals `File::open`'s, which `read_at` uses; handle metadata must be a regular file, otherwise `Unsupported` |
| `create_new` | `OpenOptions::new().write(true).create_new(true)` (`CREATE_NEW`) |
| writer | `write_all`; `finish(durable)` calls `sync_all` (`FlushFileBuffers`) when `durable` |
| `read_link` | `std::fs::read_link`; kind from `volumes::reparse_tag(path)`: `IO_REPARSE_TAG_MOUNT_POINT` (`0xA000_0003`, a local constant) → `Junction`; otherwise `FileTypeExt::is_symlink_dir` → `Directory`, else `File` |
| `create_symlink` | `Directory` → `std::os::windows::fs::symlink_dir`; `File` or `Unspecified` → `symlink_file`; `Junction` → `Unsupported("create_symlink.junction")` |
| `set_copied_meta` | read source metadata; open the copy with `access_mode(FILE_WRITE_ATTRIBUTES)` and `FILE_FLAG_BACKUP_SEMANTICS` (so directories open), `File::set_modified(source.modified)`; close; then `ffi_ops::set_attributes(copy, (copy_attrs & !(READONLY\|HIDDEN)) \| (source_attrs & (READONLY\|HIDDEN)))` |
| `remove_file` | `symlink_metadata`; a directory symlink or junction (`is_symlink_dir`) → `std::fs::remove_dir` (`RemoveDirectoryW`), anything else → `std::fs::remove_file` |
| `remove_dir` | `std::fs::remove_dir` |
| `trash` | §8.3 |

Times are set before attributes because a read-only file refuses the
`FILE_WRITE_ATTRIBUTES` open needed to set its time.

`ffi_ops.rs` starts with `#![allow(unsafe_code)]`, like `volumes.rs`, and holds
exactly two `unsafe` blocks, each with a `// SAFETY:` comment: both pass
NUL-terminated wide strings built in the same function and alive for the call,
and neither retains a pointer. `crates/engine-core/tests/unsafe_policy.rs` adds
the file to `APPROVED` and its module doc explains why: `std` has no
non-replacing rename and no way to set the hidden attribute on an existing
entry.

`windows-sys` already enables `Win32_Storage_FileSystem`, which contains
`MoveFileExW`, `SetFileAttributesW`, `GetVolumePathNameW`, the `FILE_FLAG_*`
and `FILE_ATTRIBUTE_*` constants, and `FILE_WRITE_ATTRIBUTES`. No feature is
added.

`volumes.rs` gains two safe wrappers over calls it already makes or that sit in
the same API family:

- `reparse_tag(path) -> Option<u32>`: `FindFirstFileW`'s `dwReserved0`, which
  holds the reparse tag when `FILE_ATTRIBUTE_REPARSE_POINT` is set. It shares
  the existing search-handle code of `on_disk_name`.
- `volume_kind(path) -> Option<RootKind>`: `GetVolumePathNameW(path)` to find
  the volume mount point (so a volume mounted in a folder is classified by its
  own drive type), then the existing `GetDriveTypeW` and `drive_kind`. A UNC
  path is `Network` without a call.

### 8.3 Trash on both platforms

The root manifest declares:

```toml
# Moves entries to the freedesktop.org Trash (Linux) or the Recycle Bin
# (Windows). Used only by the platform crates, for their own target.
trash = { version = "5.4", default-features = false, features = ["freedesktop", "coinit_apartmentthreaded"] }
```

`jiff` (a default feature) is only needed for trash-listing timestamps the
engine does not read. If `freedesktop` fails to build without it, task 10.1
falls back to the default features and records why. Each platform crate
declares `trash.workspace = true` under its own `[target.'cfg(...)'.dependencies]`.

**Linux** (`crates/engine-platform-linux/src/trash.rs`):

```text
trash(path):
  reject_overlong(path); lstat(path)                       NotFound → NotFound
  mountinfo = read /proc/self/mountinfo (as bytes)
  if readable and mount_kind(mountinfo, path) ∈ {Removable, Network}:
      return Unsupported { operation: "trash" }
  home_trash = $XDG_DATA_HOME/Trash if absolute, else $HOME/.local/share/Trash
               (neither absolute → Unsupported "trash")
  item_dev = dev(lstat(parent(path)))
  home_dev = dev(nearest existing ancestor of home_trash)
  if item_dev != home_dev:
      topdir = mount_point_of(mountinfo, path)
      if not per_volume_trash_usable(topdir, getuid()):
          return Unsupported { operation: "trash" }
  trash::delete(path) → map errors (table below)
```

`per_volume_trash_usable(topdir, uid)` is true when one of these holds, checked
with `lstat` so a link is never trusted:

1. `topdir/.Trash` is a directory with the sticky bit, not a link, and
   `topdir/.Trash/uid` is a directory (the freedesktop.org "administrator"
   trash);
2. `topdir/.Trash-uid` is a directory, not a link;
3. `mkdir(topdir/.Trash-uid, 0o700)` succeeds.

This check is what makes Requirement 18.4 hold: without it, `trash` 5.4 falls
back to a cross-device copy into the home trash (§3), which is slow, cannot be
cancelled, and reports no progress. The decision function
`trash_plan(item_dev, home_dev, mount_kind, per_volume_usable) -> Plan` is pure
and unit-tested on every combination; the filesystem probes around it are
thin.

`mount_kind(mountinfo, path)` finds the longest mount point that is a
component-wise prefix of `path` and classifies it with the same sets `roots`
uses: `NETWORK_FS` → `Network`, below `/media` or `/run/media` → `Removable`.
An unreadable `mountinfo` skips the refusal rather than refusing everything;
the trash crate then uses its own mount detection.

**Windows** (`crates/engine-platform-windows/src/trash.rs`):

```text
trash(path):
  lstat(path)                                              NotFound → NotFound
  if volume_kind(path) ∈ {Removable, Network}:
      return Unsupported { operation: "trash" }
  trash::delete(strip_verbatim(path)) → map errors
```

The shell APIs behind `trash` reject `\\?\` paths, so the plain form is passed.
`trash` initialises COM as a single-threaded apartment on the calling thread,
which is the `morph-op` thread.

**Error mapping** from `trash::Error` (both platforms; `_` covers variants
behind features the engine does not enable):

| `trash::Error` | `PlatformError` |
|---|---|
| `FileSystem { source, .. }` (Linux) | `PlatformError::from_io(&source)` |
| `Os { code, description }` (Windows `HRESULT`) | facility `WIN32` (`0x8007_xxxx`): 2, 3 → `NotFound`; 5 → `PermissionDenied`; 32, 33 → `Io { Busy }`; otherwise `Io { Other, description }` |
| `CouldNotAccess { .. }` | `PermissionDenied` (existence was checked just before) |
| `CanonicalizePath { .. }` | `NotFound` |
| `TargetedRoot` | `InvalidPath { "cannot move a root to the Trash" }` |
| `ConvertOsString { .. }` | `InvalidPath { "this name cannot be passed to the Trash" }` |
| `Unknown { description }`, `_` | `Io { Other, description }` |

**Unverified behaviours, and how each is pinned:**

| Question (`engine.md`) | Expectation from the source | Pinned by |
|---|---|---|
| §7.1: what `trash` 5.4 does on a mount without a writable trash | copies into the home trash across devices, then deletes | Not reachable after this change: the pre-check refuses first. Recorded in `engine.md` as "read from `trash` 5.4.0 `src/freedesktop.rs`, not observed", with the refusal as the engine's behaviour. The pre-check's per-volume path is observed by the `/dev/shm` test (task 10.4) |
| §7.2: what `trash` 5.4 does on a fixed drive whose Recycle Bin is disabled or full | the shell wants a "permanently delete?" confirmation, `FOF_NO_UI` suppresses it, the item is skipped, and `trash::delete` returns `Err` | VM tests `trash_with_recycle_bin_disabled_keeps_the_file` and `trash_too_large_for_recycle_bin_keeps_the_file` (task 11.4), which set the per-user `NukeOnDelete` and `MaxCapacity` values under `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{GUID}` with `reg.exe` and restore them in a guard |

If the VM shows a silent permanent delete instead, task 11.5 adds a pre-check
that reads the same two registry values through `windows-sys` (one more block
in `ffi_ops.rs`) and returns `Unsupported { operation: "trash" }` when the
Recycle Bin would not keep the entry. That task is conditional on the observed
result.

## Fake platform and fixtures

### 9.1 Model additions (`crates/engine-fs-local/src/testing/fake.rs`)

- `NodeKind::Special`: an `EntryKind::Other` entry. `lstat` reports it;
  `open_read` returns `Unsupported` and records the path in `opened_for_read()`.
- `NodeKind::Symlink` gains `kind: LinkKind` (builder default `Unspecified`).
- `Node` gains `readonly: bool`; `set_copied_meta` copies `readonly` and
  `hidden`. Modified times stay the fixed `MODIFIED_SECS`.
- Devices: the builder's `device(path)` marks a subtree as its own device. The
  device of a key is that of its longest marked prefix (root = device 0).
  `rename_noreplace` across devices returns `CrossDevice` **before** checking
  the target, as Linux does.
- Names stay case-sensitive.
- `validate_name`: `portable_rules` plus 255 bytes, on every host.

Every new primitive follows the real semantics: creating calls never replace,
nothing follows a final link, a missing parent is `NotFound`, a parent that is
a file is `NotDirectory`, a denied directory refuses creation inside it with
`PermissionDenied`. Mutations queue the raw watch events the OS would:

| Call | Queued to watches of the parent |
|---|---|
| `create_dir`, `create_new`, `create_symlink` | `Created` |
| writer `finish` | `Modified` |
| `rename_noreplace` | `MovedFrom` / `MovedTo` with one `RenameKey`; `WatchedGone { Moved }` below a moved directory |
| `remove_file`, `remove_dir`, `trash` | `Removed`; `WatchedGone { Deleted }` below a removed directory |

`trash` moves the node and its subtree out of the tree into a list exposed by
`trashed() -> Vec<PathBuf>` (original paths), and returns
`Unsupported { operation: "trash" }` for a path under a root added with
`add_root(.., RootKind::Removable | RootKind::Network)`.

### 9.2 Faults and the write gate

```rust
#[derive(Debug, Clone)]
pub struct Fault {
    pub ops: Vec<PlatformOp>,          // which calls count
    pub under: Option<PathBuf>,        // only calls on paths under this prefix
    pub skip: usize,                   // let this many matching calls through first
    pub error: PlatformError,
    pub repeat: bool,                  // false: fire once; true: every later match
}

impl Fault {
    pub fn on(op: PlatformOp) -> Self;              // skip 0, Io{Other,"injected"}, once
    pub fn any_of(ops: &[PlatformOp]) -> Self;
    pub fn under(self, prefix: impl AsRef<Path>) -> Self;
    pub fn after(self, skip: usize) -> Self;
    pub fn error(self, error: PlatformError) -> Self;
    pub fn always(self) -> Self;
    /// Every op that changes or reads data during a copy, for "any failure point".
    pub const COPY_OPS: &'static [PlatformOp];
}

impl FakePlatform {
    pub fn inject_fault(&self, fault: Fault);
    pub fn clear_faults(&self);
    /// How many calls of these ops the fake has served, for sizing a fault.
    pub fn call_count(&self, ops: &[PlatformOp]) -> usize;
    /// Holds the `n`-th later chunk write at the returned gate.
    pub fn hold_write(&self, n: usize) -> Gate;
    pub fn opened_for_read(&self) -> Vec<PathBuf>;
    pub fn trashed(&self) -> Vec<PathBuf>;
}
```

`Fault::COPY_OPS` is `CreateDir, CreateNew, WriteChunk, FinishWrite,
CreateSymlink, SetCopiedMeta, OpenRead, ReadChunk, ReadLink`. The fake checks
faults inside its readers and writers too, which is why `ReadChunk`,
`WriteChunk`, and `FinishWrite` are `PlatformOp` variants although
`CountingPlatform` never records them. A fired fault returns its error without
changing the tree, so "the destination is exactly as before" is meaningful.

`hold_write` reuses the existing `Gate` (30 s cap), so a broken cancellation
test fails instead of hanging.

### 9.3 Fixtures and capabilities

`FixtureNode` gains:

- `Special { path }`: a FIFO on Linux (`rustix::fs::mknodat` with
  `FileType::Fifo`), `NodeKind::Special` in the fake. A Windows factory reports
  `special_files: false` and never receives one.
- `ReadOnlyFile { path, bytes }`: mode `0o444` on Linux, the read-only
  attribute on Windows, `readonly` in the fake.
- `OtherDevice { path }`: an empty directory at `path` on a different
  filesystem from the root. The fake marks it with `device(path)`; the Linux
  factory creates a temporary directory in `/dev/shm`, owned by the
  environment guard, and puts a symlink to it at `path`, so a rename into
  `path` crosses devices. Factories without `cross_device` never receive one.

`Fixture` gains the builders `special`, `readonly_file`, and `other_device`.

`Capabilities` gains `operations`, `special_files`, `cross_device`, and
`trash`; `all()` sets them and `none()` clears them.

No capability is needed for case-insensitive names. The case-only rename case
(`notes.txt` → `Notes.txt` leaves exactly one entry, named `Notes.txt`) holds on
a case-sensitive filesystem too, where it is an ordinary rename, so it runs on
every factory. On Windows it proves that `MoveFileExW` accepts a target that
"exists" because it is the source itself.

| Factory | operations | special_files | cross_device | trash |
|---|---|---|---|---|
| fake (doc example and `contract_fake.rs`) | ✓ | ✓ | ✓ | ✓ |
| `StdPlatform` | — | — | — | — |
| Linux | ✓ | ✓ | when `/dev/shm` is on another device | — |
| Windows | ✓ | — | — | — |

The real-disk factories report `trash: false` on purpose. A contract case
cannot clean up an OS trash it knows nothing about, and the suite also runs on
the maintainer's own machines, whose Trash must not fill with fixtures. Real
Trash is covered by platform tests that isolate or purge what they create
(§10.4).

## Testing Strategy

Tests sort before asserting and never depend on enumeration order. Logic is
tested on the fake; real disks are used for platform behaviour.

### 10.1 Unit tests

| Where | What |
|---|---|
| `engine-core` `error` | every variant renders (extended list), `code()` distinct per variant, `NameRule` messages |
| `engine-core` `vfs` | object safety with the new methods; a `Vfs` with only the read methods returns `Unsupported("create_dir" / "rename" / "start")`; `OperationHandle` debug text, `cancel` twice |
| `engine-fs-local` `spi` | trait objects for `PlatformReader`/`PlatformWriter`; the `Minimal` double returns `Unsupported` for every new primitive and applies `portable_rules` |
| `engine-fs-local` `error` | rows 8 and 9 of §4.3; P4 property extended (P6) |
| `engine-fs-local` `names` | portable rules table; `split_name` and `conflict_name` on the §5.8 table (`report.pdf`, `photos`, `.bashrc`, `archive.tar.gz`, `notes.`); non-UTF-8 stems on Unix |
| `engine-fs-local` `ops::plan` | dedupe, nesting rules per kind, inside-source on the fake |
| `engine-fs-local` `ops::sink` | throttle with a 0 ms and a 1 h interval; counters equal events |
| `engine-platform-linux` | `noreplace_outcome` per errno; `trash_plan` per combination; `mount_kind` on synthetic `mountinfo` |
| `engine-platform-windows` `names` | every rule, precedence, superscript digits, `COM0` accepted, runs on Linux |
| `engine-platform-windows` `trash` | `HRESULT` mapping table |

### 10.2 Contract cases

Added to `crates/engine-fs-local/src/testing/contract/cases.rs` and listed in
the module table of `contract.rs`. Every case needs `operations`; further needs
are in the second column.

| Case | Also needs | Checks |
|---|---|---|
| `create_dir_returns_entry_matching_stat` | | Req 6.1 |
| `create_dir_refuses_a_taken_name` | `symlinks` for the dangling-link variant | 6.4, 4.5, 8.1 |
| `create_dir_reports_the_broken_name_rule` | | 6.3, 5.1 (portable rules only) |
| `create_dir_missing_or_file_parent` | | 6.5, 6.6 |
| `create_dir_foreign_provider_never_reaches_platform` | | 6.2 |
| `create_dir_is_reported_by_the_watch` | `watch` | 6.8 |
| `rename_returns_an_entry_with_a_new_id` | | 7.1 |
| `rename_never_replaces` | | 7.2 (file onto file, dir onto dir, file onto dir) |
| `rename_to_the_same_name_is_a_noop` | | 7.3 (`CountingPlatform`: no `RenameNoReplace`) |
| `rename_case_only_leaves_one_entry` | | 7.8, 9.7 |
| `rename_of_a_link_renames_the_link` | `symlinks` | 7.7 |
| `rename_root_and_missing_path` | | 7.5, 7.6 |
| `rename_is_reported_by_the_watch_as_renamed` | `watch` | 7.9 |
| `start_rejects_a_destination_inside_a_source` | | 10.5 (no creating call recorded) |
| `start_rejects_bad_destinations` | | 10.2, 10.3, 10.4 |
| `start_collapses_duplicates_and_nesting` | | 10.6, 10.7 |
| `start_with_no_sources_finishes_at_once` | | 10.8 |
| `copy_into_its_own_folder_keeps_both` | | 15.1 (`report (1).pdf`, then `report (2).pdf`) |
| `copy_conflict_names_follow_the_table` | | 15.3, 15.4 |
| `copy_of_a_tree_is_exact` | | 14.1, 14.2, 14.10 |
| `copy_recreates_links_as_links` | `symlinks` | 14.3 |
| `copy_skips_a_special_file_without_opening_it` | `special_files` | 14.4 (`CountingPlatform`: no `OpenRead` on the FIFO) |
| `copy_keeps_the_readonly_flag` | | 14.9 |
| `copy_missing_source_fails_only_that_item` | | 10.9, 11.5 |
| `operation_finishes_exactly_once_and_last` | | 11.3, 11.4, 11.6 |
| `move_on_one_device_is_a_rename` | | 16.1 (`CountingPlatform`: no `OpenRead`) |
| `move_into_its_own_folder_is_a_noop` | | 16.6 |
| `move_keeps_both_on_conflict` | | 16.1, 15.1 |
| `move_across_devices_leaves_one_copy` | `cross_device` | 16.2, 16.8 |
| `delete_permanently_removes_the_tree` | | 19.1, 19.7 |
| `delete_permanently_keeps_link_targets` | `symlinks` | 19.2, 19.3 |
| `delete_permanently_removes_a_readonly_file` | | 19.5 |
| `trash_removes_the_entry_from_its_folder` | `trash` | 18.2 |
| `cancel_twice_and_drop_are_harmless` | | 13.7, 11.8 |

Allowed skips: the Linux contract test allows `move_across_devices_leaves_one_copy`
when `/dev/shm` is on the fixture's device, printing why, and always allows
`trash_removes_the_entry_from_its_folder`. The Windows test allows
`copy_skips_a_special_file_without_opening_it`,
`move_across_devices_leaves_one_copy`, and the trash case. `contract_std.rs`
allows every case above. Each list is explicit and any other skip fails.

Fake-only behaviour that needs faults or gates lives in
`crates/engine-fs-local/tests/operations_fake.rs`:

| Test | Checks |
|---|---|
| `cancel_during_a_large_file_stops_within_one_chunk` | 13.2: `hold_write(3)`, cancel, release; at most one more chunk written, no partial file, `ItemFailed(Cancelled)`, `Finished { cancelled: true }` |
| `cancel_keeps_completed_items_and_starts_no_new_one` | 13.4, 13.5 |
| `cross_device_move_with_a_failed_source_delete_keeps_both` | 16.5 (`Fault::on(RemoveFile).under(src)`); `remaining` names the copy |
| `cross_device_move_with_a_skip_fails_and_keeps_the_source` | 16.4 |
| `cross_device_move_flushes_before_deleting` | 16.3 (fake records `finish(durable: true)` before the first `RemoveFile`) |
| `rollback_reports_entries_it_could_not_remove` | 17.4 |
| `rollback_never_touches_entries_it_did_not_create` | 17.3 (another file appears inside a created directory) |
| `trash_refuses_removable_and_network_roots` | 18.3, 18.9 |
| `trash_cancel_waits_for_the_current_item` | 13.6 |
| `a_panicking_item_is_reported_and_finishes` | 11.9 (a decorator that panics in `read_chunk`) |
| `progress_is_throttled_and_lossy_when_full` | 11.7, 12.1 |
| `progress_totals_never_decrease` | 12.3–12.5 |
| `move_fallback_adds_to_bytes_total` | 12.4 |
| `read_only_provider_reports_unsupported` | 1.2 |
| `copy_of_a_junction_is_skipped` | 21.5 (fake link of kind `Junction`) |
| `copy_of_a_link_without_privilege_is_skipped` | 21.4 (`Fault::on(CreateSymlink)` with `PermissionDenied`) |
| `metadata_failure_is_a_skip_not_a_failure` | 14.7 |
| `a_swapped_directory_fails_the_item` | 14.11, 19.4 (a decorator whose `canonicalize` reports a different path) |

### 10.3 Property-based tests

`proptest`, at least 100 cases each, with the comment
`Feature: engine-operations, Property N: <name>`.

| Property | Location |
|---|---|
| P1 conflict naming | `crates/engine-fs-local/tests/operations_properties.rs` (fake rules) and the `names` unit tests of both platform crates (their rules) |
| P2 rollback, P3 exact copy, P7 never overwrite, P8 move conservation, P9 stream shape, P10 delete stays inside | `crates/engine-fs-local/tests/operations_properties.rs`, on the fake |
| P4 `validate_name` totality | `names` unit tests in `engine-fs-local`, `engine-platform-linux`, `engine-platform-windows` |
| P5 accepted names are creatable | `crates/engine-platform-linux/tests/properties.rs` |
| P6 error mapping totality | `#[cfg(test)] mod proptests` of `crates/engine-fs-local/src/error.rs` (extends P4 there) |

Tree generator: depth ≤ 4, ≤ 30 entries, names from a small alphabet plus `.`,
space, and one non-ASCII letter, file sizes 0..=3 chunks of a 4 KiB chunk
size, links with relative and absolute targets (some dangling), and on Unix a
non-UTF-8 name. "Exactly as before" compares a snapshot of the destination
subtree: sorted `(relative path, kind, bytes or link target, readonly)`.

For P2, a clean copy of the same tree on a fresh fake gives
`N = call_count(Fault::COPY_OPS)`; the property draws `k` in `0..N` and injects
`Fault::any_of(Fault::COPY_OPS).after(k)`, and separately draws a cancellation
point by holding write `k` when `k` is below the number of writes.

### 10.4 Platform tests

**Linux** (`crates/engine-platform-linux/tests/linux_ops.rs`):

- `mkdir` and `renameat2` refuse existing names; a dangling link counts as taken.
- `open_read` on a FIFO returns `Unsupported` within 1 s (run on a helper
  thread with a timeout, so a regression fails instead of hanging).
- Copy of a folder with a FIFO through `LocalFs`: the FIFO is skipped, siblings
  copied, `CountingPlatform` shows no `OpenRead` for it.
- Copy keeps mode bits (`0o640`, `0o755`) and drops setuid.
- Cross-device move between a temporary directory and `/dev/shm`: exactly one
  complete copy, at the destination. Skipped with a printed reason when both
  are on one device.
- Trash, in a child process: the test re-runs its own binary with
  `--exact <name>` and `XDG_DATA_HOME` pointing at a temporary directory on the
  fixture's filesystem, because `std::env::set_var` is `unsafe` in edition 2024
  and the crate forbids `unsafe`. The child trashes a file and asserts the file
  is in `$XDG_DATA_HOME/Trash/files` with a `.trashinfo` whose `Path=` is the
  original path. A second child trashes a file on `/dev/shm` (when it is another
  device) and asserts it lands in `/dev/shm/.Trash-$uid/files`, then removes
  what it created there.
- Trash refusal of a `Removable` mount: `trash_plan` plus `mount_kind` on a
  synthetic table (a real removable mount cannot be created without root).
- `PATH_MAX`: every new primitive rejects an overlong path with `InvalidPath`.

**Windows** (`crates/engine-platform-windows/tests/operations.rs`, and
`tests/recycle_bin.rs` for the last two bullets; run in the Windows VM):

- Case-only rename `notes.txt` → `Notes.txt` leaves one entry named
  `Notes.txt`.
- `MoveFileExW` refuses an existing target; reserved names, forbidden
  characters, and trailing dots are refused by `create_dir` with the right rule.
- A junction inside a copied folder is skipped with `copy.junction`; its target
  is not copied.
- A file symlink is copied as a link (Developer Mode is on in the VM). The
  no-privilege path is covered by the fake (§10.2).
- Read-only and hidden attributes survive a copy.
- Deleting a file held open with `share_mode(0)` fails with `Io { Busy }`.
- Deleting a folder containing a directory symlink and a junction removes both
  links and leaves both targets intact.
- Recycle Bin: trash a uniquely named file, find it with
  `trash::os_limited::list` by name and original parent, then purge exactly
  that item with `trash::os_limited::purge_all`.
- The two pinning tests of §8.3 (`NukeOnDelete`, `MaxCapacity`), each skipped
  with a printed reason when no per-volume `BitBucket` key exists for the test
  volume.

**Manual cross-volume check on Windows.** The VM has one volume and must not be
re-provisioned, and attaching a second disk would change its golden-image
invariants. The fake proves the fallback logic. One `#[ignore]` test,
`cross_volume_move_manual`, reads `MORPH_XVOL_DIR` (a folder on another volume,
for example a USB stick on the maintainer's Windows machine) and performs a real
cross-volume move. It is run once with `cargo test -- --ignored
cross_volume_move_manual`, and the observed result, date, and machine are
recorded in `engine.md` §9.2. The same test exists on Linux for an arbitrary
second mount.

### 10.5 Windows VM checklist

Run `./tests/vm/windows/vm.sh test` and confirm in the log:

1. `unsafe_policy` passes with `ffi_ops.rs` approved.
2. The Windows contract test passes with only its allowed skips.
3. `operations.rs` passes, including the case-only rename and the Recycle Bin
   round trip.
4. The two §8.3 pinning tests ran (not skipped), and their observed outcome is
   written into `engine.md` §7.2.
5. The workspace total matches the Linux total minus Linux-only tests, with no
   new failures beyond those already known in
   `docs/references/windows-test-environment.md`.

## Correctness Properties

### Property 1: Conflict names are valid, fresh, and keep the extension

*For any* name accepted by `validate_name`, any kind (file or directory), and
any set of taken names, the first name chosen by the keep-both loop passes
`validate_name`, is not in the taken set, and has the same last extension as
the original (none for a directory).

**Validates: Requirements 15.3, 15.4, 15.5, 15.8, 24.1**

### Property 2: Rollback restores the destination

*For any* generated tree and any single fault injected at any of the calls a
clean copy of that tree makes, or any cancellation point, after the Operation
finishes the destination snapshot equals the snapshot taken before it started,
the source snapshot is unchanged, and the Item is reported as `ItemFailed`
with an empty `remaining`.

**Validates: Requirements 13.2, 17.1, 17.2, 17.3, 17.5, 24.2**

### Property 3: A successful copy is exact

*For any* generated tree without special files, a successful Copy into an empty
destination produces a subtree whose snapshot (names, kinds, sizes, bytes, link
targets, readonly flags) equals the source's.

**Validates: Requirements 14.1, 14.2, 14.3, 14.9, 24.3**

### Property 4: `validate_name` is total

*For any* string, and on Unix any byte string, `validate_name` returns without
panicking, and when it returns `Err(rule)`, `rule` is the first broken rule in
the precedence order of Requirement 5.8.

**Validates: Requirements 5.8, 5.9, 24.4**

### Property 5: Accepted names are creatable on Linux

*For any* generated name that `LinuxPlatform::validate_name` accepts,
`create_dir` in a temporary directory succeeds, and listing that directory
returns exactly that name, byte for byte.

**Validates: Requirements 5.2, 5.11, 24.5**

### Property 6: Error mapping is total

*For any* `PlatformError` (including `AlreadyExists` and `CrossDevice`), any
operation name, and any path, `to_engine` returns the variant given by the
table in §4.3, carrying the path, the operation name, and the platform message
where that row says so.

**Validates: Requirements 4.5, 4.6, 4.7, 4.8, 4.9, 24.6**

### Property 7: Nothing is overwritten

*For any* source tree and any destination tree, including destinations whose
names collide with every source name and with `(1)` and `(2)` variants, a Copy
or Move leaves every entry that existed in the destination before with the
same kind and bytes afterwards.

**Validates: Requirements 15.1, 15.2, 16.1, 6.4, 7.2**

### Property 8: A cross-device move keeps one complete copy

*For any* generated tree moved across the fake's device boundary, and any single
fault injected at any call of the move, afterwards either the source snapshot is
unchanged, or the destination contains a subtree whose snapshot equals the
original source snapshot. Both may hold; neither failing is the only forbidden
outcome.

**Validates: Requirements 16.2, 16.3, 16.4, 16.5**

### Property 9: The event stream has one shape

*For any* Operation on the fake with any fault and any cancellation point, the
stream ends with exactly one `Finished`, then `None`; `failed` equals the number
of `ItemFailed` events, `skipped` the number of `Skipped` events; `completed`
lists sources in request order; in successive `Progress` events `items_done`,
`bytes_done`, and `bytes_total` never decrease and `bytes_done <= bytes_total`.

**Validates: Requirements 11.3, 11.4, 11.5, 11.6, 12.2, 12.5**

### Property 10: A delete stays inside the item

*For any* generated tree containing links that point both inside and outside
the item, a `DeletePermanently` of the item removes exactly the entries of the
item and leaves every entry outside it, including every link target, unchanged.

**Validates: Requirements 19.1, 19.2, 19.3**

## Decisions

Each decision changes or settles `engine.md`; the last column says where.

| # | Decision | Rationale | `engine.md` |
|---|---|---|---|
| D1 | `ItemFailed` gains `remaining: Vec<VfsPath>` | A failed rollback and a move whose source could not be deleted both leave engine-created entries behind; the shell must be able to name them without parsing a message | §4.8 |
| D2 | `set_copied_meta(source, copy)` instead of `set_copied_meta(path, meta)` | The platform reads the source's mode bits or attributes itself, so `PlatformMeta` needs no new platform-specific field | §3.2 |
| D3 | A permanent delete removes read-only files on both platforms | `std::fs::remove_file` does so on Windows and `unlink` ignores file mode on Linux; refusing on Windows only would make the platforms differ and would break rollback of a copied read-only file. The shell confirms a permanent delete first (MOR-24) | §5.6 rule 6 |
| D4 | In a cross-device move, anything a copy would skip fails the item | Deleting the source after an incomplete copy would destroy the skipped entry (a link without privilege, a FIFO) | §5.6 rule 2 |
| D5 | Directory metadata is applied after the whole item, deepest first; a metadata failure is `Skipped`, not a failure | Writing children changes a directory's time, and a `0555` copy would block its own children and rollback | §5.6 |
| D6 | The interrupted item of a cancelled operation is reported as `ItemFailed { Cancelled }` | One event tells the shell which item was rolled back; matches the `Cancelled` comment in §4.7 | §5.6 |
| D7 | A Copy counts all items before the first byte; a Move counts an item only when it falls back | A progress bar whose total jumps is worse than a short pause; a same-disk move has no bytes to count | §5.6 |
| D8 | Duplicates collapse by identity key; nested sources are dropped for Move, Trash, and Delete | Two spellings of one file are one item; deleting `a` then `a/b` would only add a spurious `NotFound` | §5.6 step 1 |
| D9 | Linux Trash refuses an item off the home filesystem when no per-volume trash is usable | Avoids `trash` 5.4's uncancellable cross-device copy into the home trash; matches §7.1's "returns `Unsupported` for that item" | §7.1 |
| D10 | Windows classifies a trash item by `GetVolumePathNameW`, then `GetDriveTypeW` | A removable volume mounted in a folder on `C:` is still removable | §7.2 |
| D11 | Cross-device tests: `/dev/shm` on Linux when it is another device, skip otherwise; Windows proven by the fake plus one manual run | Resolves both MOR-18 open decisions without touching the VM's invariants | §9.2 |
| D12 | `validate_name(&OsStr)`; Windows rules compiled on every target; fixed precedence; `COM0`/`LPT0` allowed | Conflict names come from non-UTF-8 on-disk names; Linux CI tests the Windows rules; one deterministic answer per name; follows Microsoft's list | §5.7 |
| D13 | New SPI methods have `Unsupported` defaults; `validate_name` defaults to the portable rules | Read-path test doubles keep compiling; the contract suite catches a real platform that forgets one | §3.2 |
| D14 | `EngineError::code()` plus a code table | The plugin boundary already promises variant names as codes | §4.7 |
| D15 | A `CrossDevice` that reaches a caller is `Io { Other }` | `to_engine` must be total, and the variant is internal by contract | §4.7 |
| D16 | Linux falls back to check-then-rename on `EINVAL` or `ENOSYS` | Documented in §7.1 already; `ENOSYS` added for old kernels | §7.1 |
| D17 | Events go through a bounded queue of 64; `Progress` is dropped when full, other events wait | Bounded memory and no lost failure or finish | §5.6 |
| D18 | One named `morph-op` std thread per operation | Minutes-long work stays off the pool; COM apartment isolation for `trash` | §5.6 |
| D19 | `finish(durable: true)` (fsync) only in a move's copy half | A move deletes the source next; a copy has nothing to lose if the machine crashes | §5.6 |
| D20 | Walks re-check each directory's canonical path; the remaining window is documented | Stops a link swap from steering a delete; closing the last window needs handle-relative calls | §5.6 |
| D21 | `LinkKind`, and Windows `remove_file` removes directory links with `RemoveDirectoryW` | `engine-fs-local` stays unaware of Windows link kinds except to skip junctions | §3.2 |
| D22 | `trash` with `default-features = false`, features `freedesktop` and `coinit_apartmentthreaded` | Drops `jiff`, which only serves trash listing | §11 D17 |
| D23 | `rustix` gains the `process` feature | `getuid` for `.Trash-$uid` | — |
| D24 | Three `LocalFsConfig` fields (§5.4) | Tests need small chunks and a controllable throttle | §5.6 |
| D25 | A rename to the unchanged name is a no-op before name validation | Confirming an unchanged name creates nothing | §5.5 |
| D26 | A top-level special file, junction, or unprivileged link fails the item | "Skipped" means "left out of a folder that otherwise completes" | §5.6 |
| D27 | The Windows disabled-or-full Recycle Bin behaviour is pinned in the VM; a registry pre-check is added only if it deletes silently | Do not add code for a behaviour the source says does not occur | §7.2 |
| D28 | `DestinationInsideSource { source_dir, destination }` | `thiserror` treats a field named `source` as the error cause | §4.7 |
| D29 | Real-disk factories report `trash: false`; real Trash is tested by isolated or purging platform tests | The suite runs on the maintainer's machines | §9.1 |

## Error Handling

| Situation | Where | Result |
|---|---|---|
| Foreign provider path | `create_dir`, `rename`, `start` | `InvalidPath`, no platform call |
| Bad name | `create_dir`, `rename` | `InvalidName { name, reason }`, no filesystem call |
| Taken name | `create_dir`, `rename` | `AlreadyExists { target }` |
| Taken name | copy, move | next Conflict_Name; after `(9999)`, `ItemFailed(AlreadyExists)` |
| Impossible request | `start` | `Err` before the thread starts (§7.3) |
| Missing source | item | `ItemFailed(NotFound)`; other items continue |
| Error inside a copied folder | item | rollback, `ItemFailed(error, remaining)` |
| Special file, junction, unprivileged link inside a copied folder | item | `Skipped` (Copy) or failure (move copy half) |
| Metadata cannot be applied | item | `Skipped` |
| Source delete fails after a cross-device copy | item | `ItemFailed(error, remaining = [copy])` |
| No restorable Trash | item | `ItemFailed(Unsupported("trash"))` |
| Cancel | operation | current item rolled back and `ItemFailed(Cancelled)`; `Finished { cancelled: true }` |
| Panic in an item | operation | rollback, `ItemFailed(Internal)`, `Finished` |
| Consumer dropped the handle | operation | cancel, rollback, thread exits silently |
| Thread cannot start | `start` | `Internal` |

No path in this design calls `unwrap` or `expect` on filesystem, OS, or user
input.

## Breakage and impact

| Change | Breaks | Fix in this work |
|---|---|---|
| `PlatformError::{AlreadyExists, CrossDevice}` | exhaustive matches on `PlatformError` (error mapping, the P4 property, platform tests) | add the arms |
| `from_io(AlreadyExists)` is no longer `Io { Other }` | tests expecting the old mapping | update `from_io` tests and P4 |
| `FixtureNode::{Special, ReadOnlyFile, OtherDevice}` | every factory's `match` (fake doc example, `StdFixtureFactory`, Linux, Windows) | handle or ignore per capability |
| `Capabilities` new fields | struct literals of `Capabilities` | add the fields |
| `PlatformOp` new variants | exhaustive matches in tests | add the arms |
| `EngineError` new variants | none outside the crate (`#[non_exhaustive]`); the rendering test list grows | extend the test |
| `Vfs` new methods | none (default bodies) | — |
| `LocalFsConfig` new fields | struct literals without `..Default::default()` | add the fields |
| `trash` dependency | build time on Windows (`windows` crate) | accepted; recorded in D22 |

`engine.md` §10 marks E8, E9, and E10 done only after the gates of
Requirement 26 have been observed green.
