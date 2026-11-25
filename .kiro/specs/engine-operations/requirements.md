# Requirements Document

Feature: engine-operations, Jira MOR-17 and MOR-18 (slices E8, E9 and E10 of
`docs/specs/engine.md`).

## Introduction

The engine is read-only today (`engine.md` D1). Decision D13 adds the file
operations a file explorer needs: create folder, rename, copy, move, move to
Trash, and permanent delete. Only the application shell calls them; the plugin
API stays read-only.

This spec covers both stories in one piece of work on the `MOR-17` branch:

- **MOR-17 (E8):** the contract every operation shares (new `Vfs` methods,
  DTOs, error variants, filename rules, SPI primitives, fake platform support,
  contract cases), plus `create_dir` and `rename` on Linux and Windows.
- **MOR-18 (E9, E10):** `Vfs::start` and `OperationHandle`, with copy, move,
  Trash and permanent delete on both platforms, progress, cancellation,
  rollback, and the property tests from `engine.md` §9.2.

Three safety rules drive most of the requirements below: nothing is ever
overwritten, a move deletes its source only after a complete copy, and rollback
removes only entries the engine created.

`design.md` settles several details that `engine.md` v0.2 left open or stated
differently. Each one is listed in design §12 and must be written back into
`engine.md` (Requirement 25). The ones a reviewer should look at first:

- A permanent delete removes a read-only file on both platforms, because
  `std::fs::remove_file` does so on Windows and `unlink` does so on Linux
  (`engine.md` §5.6 rule 6 changes).
- In the copy half of a cross-device move, anything a copy would skip fails the
  item instead, so a move can never delete a source entry it did not copy.
- `OperationEvent::ItemFailed` gains a `remaining` list of entries the engine
  created and that still exist.
- The SPI primitive `set_copied_meta` takes the source path and the copy's
  path, so platform-specific metadata never needs a new field in
  `PlatformMeta`.
- On Linux, Trash refuses an item on another filesystem that has no usable
  per-volume trash directory, instead of letting the `trash` crate copy it into
  the home trash.
- The real cross-volume move on Windows is proven with the fake platform and
  one recorded manual check, because the Windows VM must not be re-provisioned.

Out of scope: conflict policies other than "keep both", undo (D15, D18),
operation queueing (MOR-25), dialogs and progress UI (MOR-24), calling the
operations from the app (MOR-25), recursive watching, and choosing
"New folder (2)" when a name is taken (the shell retries).

## Glossary

- **Vfs**: The object-safe `engine_core::Vfs` trait.
- **Provider**: A `LocalFs<P>` value from `engine-fs-local`, which implements
  `Vfs` on top of a Platform.
- **Platform**: An implementation of the `PlatformFs` SPI:
  `LinuxPlatform`, `WindowsPlatform`, or `FakePlatform`.
- **Fake_Platform**: The in-memory `FakePlatform` behind the `testing` feature
  of `engine-fs-local`.
- **Contract_Suite**: `engine_fs_local::testing::run_contract_suite`, run
  against the Fake_Platform, the test-only `StdPlatform`, `LinuxPlatform`, and
  `WindowsPlatform`.
- **Operation**: One copy, move, Trash, or permanent-delete request started
  with `Vfs::start`.
- **Item**: One top-level source of an Operation, after duplicates are
  collapsed. A folder of 1,000 files is one Item.
- **Handle**: The `OperationHandle` returned by `Vfs::start`.
- **Operation_Thread**: The dedicated OS thread, named `morph-op`, that runs
  one Operation.
- **Created_Set**: The ordered record of every entry the Provider created for
  the current Item.
- **Rollback**: Removing the Created_Set of an Item in reverse creation order.
- **Conflict_Name**: A numbered variant of a name, such as `report (1).pdf`,
  produced by "keep both" naming (`engine.md` §5.8).
- **Chunk**: One block of at most `operation_chunk_size` bytes (1 MiB by
  default) read from a source file and written to its copy.
- **Counting_Walk**: The walk over the sources of a Copy that totals files and
  bytes before any byte is written.
- **Name_Rules**: The filename rules of `engine.md` §5.7 for the platform the
  engine runs on.
- **Cross_Device_Error**: `PlatformError::CrossDevice`, reported by
  `rename_noreplace` when source and target are on different filesystems.
- **Home_Trash**: The freedesktop.org trash directory of the user,
  `$XDG_DATA_HOME/Trash` or `~/.local/share/Trash`.
- **Per_Volume_Trash**: `$topdir/.Trash/$uid` or `$topdir/.Trash-$uid` on a
  Linux mount that is not the Home_Trash's filesystem.
- **Windows_VM**: The provisioned Windows 11 guest driven by
  `tests/vm/windows/vm.sh`, where tests run as the standard user `dev`.

## Requirements

### Requirement 1: Operation methods on the Vfs trait

**User Story:** As the application shell, I want the file operations on the
same `Vfs` trait I already hold, so that one `Box<dyn Vfs>` stays my only
handle and a read-only provider needs no extra code.

#### Acceptance Criteria

1. THE Vfs SHALL declare `create_dir(&self, parent: &VfsPath, name: &str) -> Result<Entry>`, `rename(&self, path: &VfsPath, new_name: &str) -> Result<Entry>`, and `start(&self, request: OperationRequest) -> Result<OperationHandle>` as async methods.
2. WHEN an implementation does not override `create_dir`, `rename`, or `start`, THE Vfs SHALL return `EngineError::Unsupported` with the operation `create_dir`, `rename`, or `start` respectively.
3. THE Vfs SHALL remain object-safe, proven by a compile-time test that takes `&dyn Vfs`.
4. THE engine-core crate SHALL gain no dependency on tokio, a platform crate, a UI crate, or a plugin crate.
5. THE Vfs SHALL document, on each new method, that only the application shell calls it and that plugins have no write access.

### Requirement 2: Operation DTOs and the OperationHandle

**User Story:** As the application shell, I want typed requests and events for
long operations, so that I can show progress, failures, and results without
parsing strings.

#### Acceptance Criteria

1. THE engine-core crate SHALL define `OperationKind` with exactly the variants `Copy`, `Move`, `Trash`, and `DeletePermanently`.
2. THE engine-core crate SHALL define `OperationRequest { kind, sources: Vec<VfsPath>, destination: Option<VfsPath> }`.
3. THE engine-core crate SHALL define `OperationEvent` with the variants `Progress { items_done, items_total, bytes_done, bytes_total, current: Option<VfsPath> }`, `Skipped { path, error }`, `ItemFailed { source, error, remaining: Vec<VfsPath> }`, and `Finished(OperationSummary)`.
4. THE engine-core crate SHALL define `OperationSummary { completed: Vec<CompletedItem>, failed: u64, skipped: u64, cancelled: bool }` and `CompletedItem { source: VfsPath, result: Option<Entry> }`.
5. THE engine-core crate SHALL derive `Debug`, `Clone`, `PartialEq`, and `Eq` on every type in criteria 1 to 4, and `Copy` and `Hash` on `OperationKind`.
6. THE engine-core crate SHALL mark `OperationKind` and `OperationEvent` `#[non_exhaustive]`.
7. THE engine-core crate SHALL define an object-safe `OperationStream: Send` trait with `async fn next(&mut self) -> Option<OperationEvent>` and `fn cancel(&self)`.
8. THE engine-core crate SHALL define `OperationHandle`, wrapping a `Box<dyn OperationStream>`, with `new`, `async fn next(&mut self) -> Option<OperationEvent>`, and `fn cancel(&self)`.
9. THE OperationHandle SHALL document that `next` returns `None` on every call after it has returned `Finished`, that `cancel` is safe to call any number of times, and that dropping the Handle cancels the Operation.
10. THE engine-core crate SHALL re-export every type in this requirement from its crate root.

### Requirement 3: Error variants, NameRule, and error codes

**User Story:** As the shell author building the rename dialog, I want to know
exactly why a name or operation was refused, so that I can show a precise
message without parsing text.

#### Acceptance Criteria

1. THE EngineError SHALL gain the variants `AlreadyExists { path: VfsPath }`, `InvalidName { name: String, reason: NameRule }`, and `DestinationInsideSource { source_dir: VfsPath, destination: VfsPath }`, keeping `#[non_exhaustive]`; the first field is not named `source` because `thiserror` treats such a field as the error's cause.
2. THE engine-core crate SHALL define `NameRule`, `#[non_exhaustive]` and deriving `Debug, Clone, Copy, PartialEq, Eq`, with exactly the variants `Empty`, `DotOrDotDot`, `Separator`, `Nul`, `ForbiddenCharacter(char)`, `ReservedName`, `TrailingDotOrSpace`, and `TooLong`.
3. THE NameRule SHALL implement `Display` with a sentence a person can read, and `ForbiddenCharacter(c)` SHALL name the character `c`.
4. THE EngineError SHALL render each new variant with a message that names the path, the name, or the broken rule, covered by the existing every-variant rendering test.
5. THE EngineError SHALL provide `code(&self) -> &'static str` returning the variant name (`"NotFound"`, `"AlreadyExists"`, and so on) for every variant.
6. THE engine-core crate SHALL test that `code()` returns a distinct value for every variant.
7. THE `engine.md` §4.7 SHALL contain an error code table listing every variant with its code, including the three new ones.

### Requirement 4: SPI primitives and platform error kinds

**User Story:** As a platform author, I want each operation broken into single
OS calls with clear obligations, so that all policy stays in portable code and
my crate only wraps syscalls.

#### Acceptance Criteria

1. THE PlatformFs SHALL gain the methods `create_dir`, `rename_noreplace`, `open_read`, `create_new`, `read_link`, `create_symlink`, `set_copied_meta`, `remove_file`, `remove_dir`, `trash`, and `validate_name`, with the signatures in design §5.1.
2. WHEN a Platform does not override one of the methods in criterion 1 other than `validate_name`, THE PlatformFs SHALL return `PlatformError::Unsupported` naming that method and SHALL touch no filesystem.
3. WHEN a Platform does not override `validate_name`, THE PlatformFs SHALL apply the portable Name_Rules of Requirement 5.1.
4. THE PlatformError SHALL gain the variants `AlreadyExists` and `CrossDevice`.
5. WHEN `PlatformError::from_io` classifies `ErrorKind::AlreadyExists`, THE PlatformError SHALL return `PlatformError::AlreadyExists`.
6. WHEN `PlatformError::from_io` classifies `ErrorKind::CrossesDevices`, THE PlatformError SHALL return `PlatformError::CrossDevice`.
7. WHEN `PlatformError::from_io` classifies `ErrorKind::DirectoryNotEmpty`, THE PlatformError SHALL return `PlatformError::Io` with `IoKind::Other`.
8. WHEN the Provider maps `PlatformError::AlreadyExists` for a path, THE Provider SHALL return `EngineError::AlreadyExists` carrying that path.
9. WHEN the Provider maps a `PlatformError::CrossDevice` that reaches a caller, THE Provider SHALL return `EngineError::Io` with `IoKind::Other` and a message naming the operation and path.
10. THE SPI SHALL define `PlatformReader: Send` and `PlatformWriter: Send` traits as the only new places an OS handle may live, and the obligation list in `engine-fs-local/src/lib.rs` SHALL say so.
11. THE `CountingPlatform` and `GatedPlatform` decorators SHALL forward every new method unchanged, and `CountingPlatform` SHALL record each one under a new `PlatformOp` variant.
12. THE SPI SHALL keep `PlatformFs` object-safe and `Send + Sync + 'static`, proven by the existing trait-object test extended to the new traits.

### Requirement 5: Filename rules

**User Story:** As a user typing a new name, I want the engine to refuse names
my operating system or its tools cannot handle, so that I never create a file
Explorer cannot open.

#### Acceptance Criteria

1. THE portable Name_Rules SHALL refuse an empty name with `Empty`, `.` and `..` with `DotOrDotDot`, a name containing NUL with `Nul`, and a name containing `/` with `Separator`.
2. WHILE running on Linux, THE LinuxPlatform SHALL apply the portable Name_Rules and refuse a name longer than 255 bytes with `TooLong`.
3. WHILE running on Windows, THE WindowsPlatform SHALL apply the portable Name_Rules and also refuse a name containing `\` with `Separator`.
4. WHILE running on Windows, THE WindowsPlatform SHALL refuse a name containing `<`, `>`, `:`, `"`, `|`, `?`, `*`, or a character from U+0001 to U+001F with `ForbiddenCharacter` carrying the first such character.
5. WHILE running on Windows, THE WindowsPlatform SHALL refuse, case-insensitively, a name whose part before the first `.` is `CON`, `PRN`, `AUX`, `NUL`, `COM1` to `COM9`, `COM¹`, `COM²`, `COM³`, `LPT1` to `LPT9`, `LPT¹`, `LPT²`, or `LPT³`, with `ReservedName`.
6. WHILE running on Windows, THE WindowsPlatform SHALL refuse a name that ends in `.` or a space with `TrailingDotOrSpace`.
7. WHILE running on Windows, THE WindowsPlatform SHALL refuse a name longer than 255 UTF-16 code units with `TooLong`.
8. WHEN a name breaks more than one rule, THE Platform SHALL report the first broken rule in the order `Empty`, `DotOrDotDot`, `Nul`, `Separator`, `ForbiddenCharacter`, `ReservedName`, `TrailingDotOrSpace`, `TooLong`.
9. THE `validate_name` method SHALL be a pure function that makes no syscall and never panics.
10. THE Windows Name_Rules SHALL compile and run their unit tests on every target, so Linux CI tests them without the Windows_VM.
11. THE Name_Rules SHALL accept a name that has a leading dot, a leading or trailing space on Linux, a non-ASCII character, or an interior dot.

### Requirement 6: Create folder

**User Story:** As a user, I want to create a new folder by name, so that I can
organise files without leaving Morph.

#### Acceptance Criteria

1. WHEN `create_dir(parent, name)` is called with a valid name in an existing directory, THE Provider SHALL create exactly one directory at `parent/name` and return its `Entry`, as `stat` reports it.
2. IF `parent` belongs to another provider, THEN THE Provider SHALL return `InvalidPath` and make no Platform call.
3. IF `name` breaks a Name_Rule, THEN THE Provider SHALL return `InvalidName { name, reason }` naming the first broken rule, before any filesystem call.
4. IF an entry of any kind already exists at `parent/name`, THEN THE Provider SHALL return `AlreadyExists` carrying `parent/name` and change nothing.
5. IF `parent` does not exist, THEN THE Provider SHALL return `NotFound` carrying `parent`.
6. IF `parent` is not a directory, THEN THE Provider SHALL return `NotDirectory` carrying `parent`.
7. THE Provider SHALL NOT trim, normalise, or otherwise change `name`, and SHALL never choose another name.
8. WHEN a watch is open on `parent`, THE Provider SHALL let the new directory arrive through that watch as `Created` with the same `EntryId` as the returned `Entry`.

### Requirement 7: Rename

**User Story:** As a user, I want to rename an entry in place, so that I can fix
a name without risk of destroying another file.

#### Acceptance Criteria

1. WHEN `rename(path, new_name)` is called with a valid new name that is not taken, THE Provider SHALL rename the entry within its folder and return the renamed `Entry`, whose `EntryId` differs from the old one.
2. IF an entry already exists at the new name, THEN THE Provider SHALL return `AlreadyExists` carrying the target path and SHALL leave both entries unchanged.
3. WHEN `new_name` equals the entry's current final component exactly, THE Provider SHALL make no rename call and return the entry's current `Entry`.
4. IF `new_name` breaks a Name_Rule and differs from the current name, THEN THE Provider SHALL return `InvalidName` naming the first broken rule.
5. IF `path` is a root, THEN THE Provider SHALL return `InvalidPath` and make no Platform call.
6. IF `path` does not exist, THEN THE Provider SHALL return `NotFound` carrying `path`.
7. WHEN `path` is a symlink, THE Provider SHALL rename the link itself and never its target.
8. WHILE running on Windows, WHEN `new_name` differs from the current name only in letter case, THE Provider SHALL rename the entry and return an `Entry` whose `display_name` is `new_name`.
9. WHEN a watch is open on the entry's folder, THE Provider SHALL let the change arrive as `Renamed` whose `old_id` is the old `EntryId` and whose `new_entry` equals the returned `Entry`.

### Requirement 8: Linux create and rename

**User Story:** As the engine on Linux, I want create and rename built on calls
that refuse to replace, so that the no-overwrite rule holds at the syscall.

#### Acceptance Criteria

1. THE LinuxPlatform SHALL implement `create_dir` with `mkdir`, so an existing name of any kind fails with `AlreadyExists`.
2. THE LinuxPlatform SHALL implement `rename_noreplace` with `renameat2` and `RENAME_NOREPLACE` through rustix `renameat_with`.
3. IF `renameat2` fails with `EINVAL` or `ENOSYS` because the filesystem or kernel does not support `RENAME_NOREPLACE`, THEN THE LinuxPlatform SHALL `lstat` the target, return `AlreadyExists` when it exists, and otherwise call plain `renameat`.
4. THE LinuxPlatform SHALL document the race window of the fallback in criterion 3 in its code and in `engine.md` §7.1.
5. WHEN `renameat2` fails with `EXDEV`, THE LinuxPlatform SHALL return `PlatformError::CrossDevice`.
6. THE LinuxPlatform SHALL apply `reject_overlong` to every path of every new primitive.
7. THE engine-platform-linux crate SHALL keep `#![forbid(unsafe_code)]`.

### Requirement 9: Windows create and rename

**User Story:** As the engine on Windows, I want a rename that never replaces
and still allows a case-only rename, so that Windows behaves like Linux where
it matters and like Explorer where users expect it.

#### Acceptance Criteria

1. THE WindowsPlatform SHALL implement `create_dir` with `std::fs::create_dir` on the verbatim form of the path.
2. THE WindowsPlatform SHALL implement `rename_noreplace` with `MoveFileExW` called with neither `MOVEFILE_REPLACE_EXISTING` nor `MOVEFILE_COPY_ALLOWED`, on the verbatim forms of both paths.
3. WHEN `MoveFileExW` fails with `ERROR_ALREADY_EXISTS` (183) or `ERROR_FILE_EXISTS` (80), THE WindowsPlatform SHALL return `PlatformError::AlreadyExists`.
4. WHEN `MoveFileExW` fails with `ERROR_NOT_SAME_DEVICE` (17), THE WindowsPlatform SHALL return `PlatformError::CrossDevice`.
5. THE WindowsPlatform SHALL contain the `MoveFileExW` and `SetFileAttributesW` calls in one new file, `crates/engine-platform-windows/src/ffi_ops.rs`, with a `// SAFETY:` comment above every `unsafe` block.
6. THE unsafe policy test SHALL list exactly `crates/engine-platform-windows/src/volumes.rs` and `crates/engine-platform-windows/src/ffi_ops.rs` as approved files, its module doc SHALL say why the new file is listed, and the test SHALL pass.
7. WHEN the Windows_VM runs the case-only rename test (`notes.txt` to `Notes.txt`), THE WindowsPlatform SHALL leave exactly one entry, listed as `Notes.txt`.

### Requirement 10: Request validation at start

**User Story:** As a user, I want an impossible request refused before
anything is touched, so that a mistake never leaves a half-done operation.

#### Acceptance Criteria

1. IF any source or the destination belongs to another provider, THEN THE Provider SHALL return `InvalidPath` from `start` and make no Platform call.
2. IF the kind is `Copy` or `Move` and `destination` is `None`, or the kind is `Trash` or `DeletePermanently` and `destination` is `Some`, THEN THE Provider SHALL return `InvalidPath` from `start`.
3. IF the destination does not exist, THEN THE Provider SHALL return `NotFound` from `start`; IF it is not a directory, THEN THE Provider SHALL return `NotDirectory`.
4. IF any source is a root, THEN THE Provider SHALL return `InvalidPath` from `start`.
5. IF the destination, after resolving symlinks, equals a source directory or lies inside one, THEN THE Provider SHALL return `DestinationInsideSource` from `start` and write nothing.
6. THE Provider SHALL collapse sources that name the same entry after canonicalising their parents, keeping the first occurrence.
7. WHEN the kind is `Move`, `Trash`, or `DeletePermanently`, THE Provider SHALL drop a source that lies inside another source directory.
8. WHEN the source list is empty after collapsing, THE Provider SHALL return a Handle whose first event is `Finished` with an empty summary.
9. WHEN a source does not exist at validation time, THE Provider SHALL NOT fail `start`; the Item SHALL fail later with `ItemFailed` and `NotFound`.
10. THE Provider SHALL run validation on a blocking thread and never on the caller's async executor.

### Requirement 11: Operation execution and event stream

**User Story:** As the application shell, I want a predictable event stream from
a background thread, so that the UI never blocks and always learns how the
operation ended.

#### Acceptance Criteria

1. WHEN `start` succeeds, THE Provider SHALL run the Operation on its own Operation_Thread and return the Handle without waiting for any Item.
2. THE Provider SHALL process Items one at a time, in request order.
3. THE Handle SHALL deliver exactly one `Finished` event, as the last event, for every Operation that `start` accepted.
4. WHEN `Finished` has been delivered, THE Handle SHALL return `None` from every later `next` call.
5. THE OperationSummary SHALL list one `CompletedItem` per Item that succeeded, in request order; `result` SHALL be the new `Entry` for `Copy` and `Move` and `None` for `Trash` and `DeletePermanently`.
6. THE OperationSummary SHALL report `failed` equal to the number of `ItemFailed` events and `skipped` equal to the number of `Skipped` events delivered.
7. THE Provider SHALL buffer at most `operation_queue_capacity` events (64 by default); WHILE the buffer is full, THE Provider SHALL drop a new `Progress` event and SHALL wait for space before sending any other event.
8. WHEN the Handle is dropped, THE Provider SHALL cancel the Operation, finish its Rollback, and end the Operation_Thread without delivering further events.
9. IF an Item panics, THEN THE Provider SHALL catch the panic, roll back that Item, report `ItemFailed` with `EngineError::Internal`, process no further Items, and deliver `Finished`.
10. IF the Operation_Thread cannot be spawned, THEN THE Provider SHALL return `EngineError::Internal` from `start`.

### Requirement 12: Progress

**User Story:** As a user copying a large folder, I want a progress figure that
does not jump backwards, so that I can judge how long it will take.

#### Acceptance Criteria

1. THE Provider SHALL deliver `Progress` at most once per `operation_progress_interval` (100 ms by default).
2. THE Provider SHALL set `items_total` to the number of Items after collapsing, and `items_done` to the number of Items finished, successfully or not.
3. WHEN the kind is `Copy`, THE Provider SHALL run one Counting_Walk over all sources before writing any byte, so that `bytes_total` is final before the first Chunk is written.
4. WHEN a `Move` Item falls back to copying, THE Provider SHALL add that Item's byte count to `bytes_total` before copying it.
5. THE Provider SHALL keep `bytes_done` at or below `bytes_total` and never decrease either value during an Operation.
6. THE Provider SHALL set `current` to the source path of the Item in progress, or `None` between Items.
7. THE Counting_Walk SHALL never follow a link, never open a file, and stop within one entry when the Operation is cancelled.
8. THE `LocalFsConfig` SHALL gain `operation_chunk_size` (1 MiB, clamped to 4 KiB through 16 MiB), `operation_progress_interval` (100 ms), and `operation_queue_capacity` (64, minimum 1).

### Requirement 13: Cancellation

**User Story:** As a user who started the wrong copy, I want Cancel to stop it
quickly and clean up, so that I am not left with half a folder.

#### Acceptance Criteria

1. WHEN `cancel()` is called, THE Provider SHALL check for cancellation before every Chunk, before every entry of the counting, copy, and delete walks, and before every Item.
2. WHEN cancellation is observed during a Copy or the copy half of a Move, THE Provider SHALL stop within one Chunk, roll back the current Item, and leave no partial file.
3. WHEN cancellation is observed while an Item is in progress, THE Provider SHALL report that Item once as `ItemFailed` with `EngineError::Cancelled`.
4. WHEN cancellation is observed, THE Provider SHALL start no further Item and SHALL keep every completed Item.
5. WHEN cancellation is observed, THE Provider SHALL deliver `Finished` with `cancelled: true`.
6. WHILE a `Trash` call for one Item is in progress, THE Provider SHALL let it finish and SHALL apply the cancellation before the next Item.
7. THE Handle SHALL accept `cancel()` any number of times, before or after `Finished`, without panicking.
8. WHILE the source of a cross-device Move Item is being deleted after a complete copy, THE Provider SHALL NOT stop for cancellation, so that the Item never ends with a partial source next to a complete copy.

### Requirement 14: Copy

**User Story:** As a user, I want to copy files and folders into another folder,
so that I can duplicate work without risk to the originals.

#### Acceptance Criteria

1. THE Provider SHALL copy each Item into the destination, creating each directory with `create_dir`, each file with `create_new`, and each link with `create_symlink`.
2. THE Provider SHALL copy file contents in Chunks through `open_read` and the writer from `create_new`, holding at most one Chunk in memory per Operation.
3. THE Provider SHALL walk sources without following links, and SHALL recreate a link as a link with the same target text, never copying the target.
4. WHEN the walk meets a FIFO, socket, or device node (`EntryKind::Other`), THE Provider SHALL report `Skipped` with `Unsupported { operation: "copy.special_file" }`, SHALL never call `open_read` on it, and SHALL continue with the rest of the Item.
5. WHEN a file has been written, THE Provider SHALL call `set_copied_meta(source, copy)` for it.
6. WHEN every entry of an Item has been copied, THE Provider SHALL call `set_copied_meta` for each copied directory, deepest first.
7. IF `set_copied_meta` fails, THEN THE Provider SHALL report `Skipped` for that path with the error and SHALL keep the copy.
8. IF reading, writing, creating, or listing any entry inside an Item fails, THEN THE Provider SHALL roll back the Item and report `ItemFailed`.
9. THE copy SHALL keep file contents, the modified time, Linux permission bits `0o777`, and the Windows read-only and hidden attributes, and SHALL drop owners, ACLs, extended attributes, alternate data streams, sparseness, and hard-link sharing.
10. WHEN an Item succeeds, THE Provider SHALL report it in `completed` with the `Entry` of its top-level copy.
11. THE Provider SHALL re-check, after opening each directory of the walk, that its canonical path equals its canonical parent joined with its name, and SHALL fail the Item when it does not.
12. WHEN the Item itself is a special file, a junction, or a link the Platform refuses to create, THE Provider SHALL fail the Item with that error instead of reporting `Skipped`.

### Requirement 15: Conflict naming ("keep both")

**User Story:** As a user pasting into a folder that already has a file of that
name, I want both files kept, so that I never lose data and never answer a
dialog.

#### Acceptance Criteria

1. WHEN the top-level name of a Copy or Move Item is taken in the destination, THE Provider SHALL try Conflict_Names `(1)`, `(2)`, and so on, until the creating call (`create_new`, `create_dir`, `create_symlink`, or `rename_noreplace`) succeeds.
2. THE Provider SHALL detect a taken name only through `AlreadyExists` from the creating call itself, never through a separate existence check.
3. THE Provider SHALL insert ` (n)` before the last extension of a file or link name, and at the end of a directory name or a name without an extension.
4. THE Provider SHALL treat a leading dot as part of the stem, so `.bashrc` becomes `.bashrc (1)`, and SHALL keep only the last extension apart, so `archive.tar.gz` becomes `archive.tar (1).gz`.
5. WHEN a Conflict_Name would break `TooLong`, THE Provider SHALL shorten the stem, on a character boundary when the stem is valid Unicode, until the name fits.
6. IF no Conflict_Name up to `(9999)` succeeds, THEN THE Provider SHALL fail the Item with `AlreadyExists`.
7. THE Provider SHALL rename only the top-level entry of an Item; every entry inside a copied folder SHALL keep its name.
8. THE Provider SHALL compute Conflict_Names on the native name without lossy conversion, so a non-UTF-8 name on Linux keeps its bytes.

### Requirement 16: Move

**User Story:** As a user, I want a move to be instant on the same disk and safe
across disks, so that cut and paste never loses a file.

#### Acceptance Criteria

1. WHEN source and destination are on the same filesystem, THE Provider SHALL move the Item with one `rename_noreplace` call, applying Conflict_Names on `AlreadyExists`.
2. WHEN `rename_noreplace` returns a Cross_Device_Error, THE Provider SHALL copy the Item into the destination and then delete the source with the permanent-delete walk.
3. THE Provider SHALL delete the source of a cross-device Item only after every entry of the Item has been copied and every written file has been flushed to disk.
4. WHEN the copy half of a cross-device Move meets an entry a Copy would report as `Skipped`, THE Provider SHALL instead roll back the copy and fail the Item with that error, leaving the source untouched.
5. IF deleting the source fails after a complete copy, THEN THE Provider SHALL report `ItemFailed` whose `remaining` names the complete copy, and SHALL NOT roll back that copy.
6. WHEN the source already sits directly in the destination folder, THE Provider SHALL make no filesystem change and report the Item as completed with its current `Entry`.
7. THE Provider SHALL move a link as a link, by rename, or by recreating the link on another filesystem.
8. WHEN a Move Item succeeds, THE Provider SHALL report it in `completed` with the `Entry` at its new location.

### Requirement 17: Rollback

**User Story:** As a user whose copy failed half-way, I want the half-made copy
removed and nothing else touched, so that a failure leaves the disk as it was.

#### Acceptance Criteria

1. THE Provider SHALL record in the Created_Set every directory, file, and link it creates for the current Item, in creation order.
2. WHEN a Copy Item or the copy half of a Move Item fails or is cancelled, THE Provider SHALL remove the Created_Set in reverse creation order.
3. THE Provider SHALL NOT remove any entry that is not in the Created_Set.
4. IF removing an entry of the Created_Set fails, THEN THE Provider SHALL continue with the next entry and list every entry that still exists in the `remaining` field of the Item's `ItemFailed`.
5. WHEN Rollback removed every entry, THE Provider SHALL report `ItemFailed` with an empty `remaining`.
6. THE Provider SHALL NOT roll back a `Trash` or `DeletePermanently` Item; a partial delete SHALL be reported as `ItemFailed` with the error of the first entry that could not be removed.

### Requirement 18: Trash

**User Story:** As a user pressing Delete, I want the selection moved to the
Trash or Recycle Bin, so that I can restore it, and I want to be told when that
is impossible rather than lose it.

#### Acceptance Criteria

1. THE workspace SHALL declare `trash` 5.4 (MIT) once in the root manifest, with `default-features = false` and the features `freedesktop` and `coinit_apartmentthreaded`, used only by `engine-platform-linux` and `engine-platform-windows` for their own targets.
2. THE Provider SHALL make one `trash` Platform call per Item and report `None` as its `result`.
3. WHEN an Item lies on a `Removable` or `Network` root, THE Platform SHALL return `Unsupported { operation: "trash" }` without calling the `trash` crate, and the Provider SHALL report `ItemFailed` with exactly that error.
4. WHILE running on Linux, WHEN an Item's filesystem differs from the Home_Trash's filesystem and no Per_Volume_Trash exists or can be created, THE LinuxPlatform SHALL return `Unsupported { operation: "trash" }` without calling the `trash` crate.
5. WHILE running on Windows, THE WindowsPlatform SHALL pass the plain form of the path, never the `\\?\` form, to the `trash` crate.
6. THE Platform SHALL map `trash` crate errors to `PlatformError` as listed in design §8.3, so that no `trash` type crosses the SPI.
7. WHEN `Trash` succeeds on Linux, THE LinuxPlatform SHALL leave the entry in a freedesktop.org trash directory with a matching `.trashinfo` file.
8. WHEN `Trash` succeeds on Windows, THE WindowsPlatform SHALL leave the entry in the Recycle Bin, listed by `trash::os_limited::list` with its original parent.
9. THE Provider SHALL keep the operation name `trash` unprefixed in `Unsupported`, so the shell can match `Unsupported { operation: "trash" }` exactly.
10. WHEN the trash target is a link, THE Platform SHALL trash the link and leave its target in place.

### Requirement 19: Permanent delete

**User Story:** As a user who confirmed a permanent delete, I want exactly the
selected entries removed, so that nothing a link points at is ever touched.

#### Acceptance Criteria

1. THE Provider SHALL delete a directory Item depth-first, removing files, links, and special files with `remove_file` and each emptied directory with `remove_dir`.
2. THE Provider SHALL never follow a link during the walk, and SHALL remove a link, including a Windows directory link or junction, as the link itself.
3. WHEN a folder containing a link is deleted, THE Provider SHALL leave the link's target and everything under it intact.
4. THE Provider SHALL re-check, after opening each directory of the walk, that its canonical path equals its canonical parent joined with its name, and SHALL fail the Item without removing anything further in that directory when it does not.
5. WHEN a file is read-only, THE Provider SHALL remove it like any other file on both platforms.
6. IF a file is held open on Windows without `FILE_SHARE_DELETE`, THEN THE Provider SHALL fail the Item with `Io { kind: Busy }`.
7. WHEN a `DeletePermanently` Item succeeds, THE Provider SHALL report it in `completed` with `result: None`.

### Requirement 20: Linux copy, link, and remove primitives

**User Story:** As the engine on Linux, I want each copy primitive to refuse what
could hang or follow a link, so that a copy is safe on any tree.

#### Acceptance Criteria

1. THE LinuxPlatform SHALL implement `open_read` by opening with `O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC` through rustix and checking the open handle is a regular file, returning `Unsupported` otherwise.
2. THE LinuxPlatform SHALL implement `create_new` with `OpenOptions::create_new`, so an existing name of any kind, including a dangling link, fails with `AlreadyExists`.
3. THE LinuxPlatform SHALL implement `read_link` with `std::fs::read_link` and `create_symlink` with `std::os::unix::fs::symlink`, keeping the target bytes unchanged.
4. THE LinuxPlatform SHALL implement `set_copied_meta` by copying the source's modified time with `utimensat` (`AT_SYMLINK_NOFOLLOW`) and its permission bits masked to `0o777`.
5. THE LinuxPlatform SHALL implement `remove_file` with `unlink` and `remove_dir` with `rmdir`.
6. THE PlatformWriter's `finish(durable: true)` SHALL call `fsync` on the file, and `finish(durable: false)` SHALL not.
7. THE LinuxPlatform SHALL implement Trash through `trash::delete` after the checks of Requirement 18.3 and 18.4.

### Requirement 21: Windows copy, link, and remove primitives

**User Story:** As the engine on Windows, I want copying and deleting to respect
reparse points and privileges, so that a junction never drags its target along.

#### Acceptance Criteria

1. THE WindowsPlatform SHALL implement `open_read` with `FILE_FLAG_OPEN_REPARSE_POINT` and the share mode `read_at` uses, and SHALL return `Unsupported` when the open handle is not a regular file.
2. THE WindowsPlatform SHALL implement `create_new` with `OpenOptions::create_new` on the verbatim path.
3. THE WindowsPlatform SHALL implement `read_link` returning the target and its `LinkKind`: `File`, `Directory`, or `Junction` read from the reparse tag.
4. WHEN `create_symlink` fails because the process lacks `SeCreateSymbolicLinkPrivilege`, THE WindowsPlatform SHALL return `PermissionDenied`, and the Provider SHALL report the link as `Skipped` during a Copy.
5. WHEN a Copy meets a junction, THE Provider SHALL report it as `Skipped` with `Unsupported { operation: "copy.junction" }`.
6. THE WindowsPlatform SHALL implement `set_copied_meta` by setting the modified time first and then the read-only and hidden attributes with `SetFileAttributesW`, keeping the copy's other attributes.
7. THE WindowsPlatform SHALL implement `remove_file` so that a directory symlink or junction is removed with `RemoveDirectoryW` and any other entry with `DeleteFileW`, never touching a link's target.
8. THE WindowsPlatform SHALL map OS errors 32 and 33 from every new primitive to `Io { kind: Busy }`.

### Requirement 22: Fake platform support

**User Story:** As a test author, I want the fake platform to model every new
primitive and to fail on demand, so that rollback and fallback are proven
without a real second disk.

#### Acceptance Criteria

1. THE Fake_Platform SHALL implement every primitive of Requirement 4.1 with the same no-replace, no-follow, and error semantics the real Platforms have.
2. THE Fake_Platform SHALL queue the raw watch events a real OS reports for each mutation, so that a watch sees `create_dir` as `Created` and `rename_noreplace` as a `MovedFrom`/`MovedTo` pair.
3. THE Fake_Platform builder SHALL offer `device(path)`, marking a subtree as a separate filesystem, so that `rename_noreplace` across the boundary returns `CrossDevice`.
4. THE Fake_Platform builder SHALL offer `special(path)`, adding an `EntryKind::Other` entry that `open_read` refuses and records as opened.
5. THE Fake_Platform SHALL offer `inject_fault(Fault)`, where a `Fault` names a set of operations, an optional path prefix, how many matching calls to let through first, the `PlatformError` to return, and whether it fires once or always.
6. THE Fault mechanism SHALL be able to fail any single `create_dir`, `create_new`, chunk write, writer finish, `create_symlink`, `set_copied_meta`, `open_read`, chunk read, `remove_file`, `remove_dir`, `rename_noreplace`, or `trash` call.
7. THE Fake_Platform SHALL record trashed entries and expose them through `trashed()`, and SHALL refuse Trash under a root added with `RootKind::Removable` or `RootKind::Network`.
8. THE Fake_Platform SHALL offer a write gate, so that a test can hold the Operation_Thread before a given chunk write and release it after calling `cancel()`.
9. THE Fake_Platform SHALL use the portable Name_Rules plus a 255-byte `TooLong` limit, on every host.

### Requirement 23: Contract cases and fixtures

**User Story:** As a maintainer, I want every operation behaviour checked on the
fake, Linux, and Windows by one suite, so that the platforms cannot drift.

#### Acceptance Criteria

1. THE Contract_Suite SHALL gain the cases listed in design §10.2, each comparing entries as sorted names or sets and never relying on enumeration order.
2. THE Capabilities type SHALL gain `operations`, `special_files`, `cross_device`, and `trash`; `Capabilities::all()` SHALL report every one and `Capabilities::none()` none.
3. WHEN a factory lacks a capability a case needs, THE Contract_Suite SHALL record the case as skipped with a reason.
4. THE FixtureNode type SHALL gain `Special { path }`, `ReadOnlyFile { path, bytes }`, and `OtherDevice { path }`, and every factory in the workspace SHALL build each one or report the matching capability as absent.
5. THE Linux and Windows contract tests SHALL list every skip they allow, and SHALL fail on any other skip.
6. THE StdPlatform test factory SHALL report `operations: false`, and its contract test SHALL allow exactly the operation cases to skip.
7. THE LinuxFixtureFactory SHALL report `cross_device: true` only when `/dev/shm` is a directory on a different device from the fixture root, and SHALL print the reason when it reports `false`.
8. THE WindowsFixtureFactory SHALL report `cross_device: false` and `special_files: false`.
9. THE Linux and Windows fixture factories SHALL report `trash: false`, so the Contract_Suite never fills a real Trash; real Trash SHALL be tested by platform tests that isolate or purge every entry they trash.
10. THE case-only rename case SHALL run on every factory, because on a case-sensitive filesystem it is an ordinary rename with the same observable result.

### Requirement 24: Property-based tests

**User Story:** As a maintainer, I want the invariants of naming, rollback, and
copying checked over generated inputs, so that edge cases are found by the
tests rather than by users.

#### Acceptance Criteria

1. THE test suite SHALL check, for any generated name accepted by `validate_name` and any set of taken names, that the chosen Conflict_Name passes `validate_name`, differs from every taken name, and keeps the original last extension.
2. THE test suite SHALL check, for any generated tree and any single injected Fault among the calls a clean copy of that tree makes, that a failed or cancelled Copy leaves the destination exactly as it was before the Item started and the source unchanged.
3. THE test suite SHALL check, for any generated tree, that a successful Copy produces a destination tree with the same names, kinds, sizes, bytes, and link targets as the source.
4. THE test suite SHALL check that `validate_name` never panics for any string, on the Fake_Platform, Linux, and the Windows rule set.
5. WHILE running on Linux, THE test suite SHALL check that any generated name `validate_name` accepts can be created as a directory in a temporary directory and listed back byte for byte.
6. THE test suite SHALL check, for any generated `PlatformError` including the new variants, that the Provider's mapping is total and follows the table in design §4.3.
7. THE property tests SHALL live in the locations listed in design §10.3, run at least 100 cases each, and use the existing `proptest` workspace dependency.

### Requirement 25: Documentation

**User Story:** As the next engineer, I want `engine.md` to describe what was
built, so that the specification and the code agree.

#### Acceptance Criteria

1. THE `docs/specs/engine.md` SHALL be updated for every detail listed in design §12, including the `ItemFailed.remaining` field, the `set_copied_meta` signature, the read-only delete rule, the move copy-half rule, and the Linux Per_Volume_Trash refusal.
2. THE `docs/specs/engine.md` §7.1 SHALL record what `trash` 5.4 does on a mount without a writable trash directory, stating whether the result was observed in a test or read from the crate source.
3. THE `docs/specs/engine.md` §7.2 SHALL record what `trash` 5.4 does on a fixed drive whose Recycle Bin is disabled, as observed in the Windows_VM.
4. THE `docs/specs/engine.md` SHALL record how the cross-device move was verified on Linux and on Windows.
5. THE `engine-fs-local` crate docs SHALL describe the operation pipeline, the new SPI obligations, and the new configuration fields.
6. Every new public item SHALL carry a doc comment that describes its contract, enforced by `#![warn(missing_docs)]`.

### Requirement 26: Quality gates and verification

**User Story:** As a judge building the submission, I want every claim backed by
an observed green run, so that what the repository says is true.

#### Acceptance Criteria

1. THE change SHALL pass `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` on Linux.
2. THE change SHALL pass `./tests/vm/windows/vm.sh test` in the Windows_VM without re-provisioning it.
3. THE change SHALL pass `make check-windows` on the Linux host.
4. THE task report SHALL state the observed exit status and test counts of each gate, and SHALL say when a gate could not be run instead of claiming it passed.
5. THE change SHALL add no `unwrap()` or `expect()` on filesystem, OS, or user input outside test code.
6. THE change SHALL keep the repository's Kiro metadata folder tracked in git and out of every ignore file.
