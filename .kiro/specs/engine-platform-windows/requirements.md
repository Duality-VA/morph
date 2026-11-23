# Requirements Document

Feature: engine-platform-windows, Jira MOR-8

## Introduction

`engine-platform-windows` implements the `PlatformFs` SPI from `engine-fs-local`
(MOR-6) for Windows, so that
`LocalFs::new(id, Arc::new(WindowsPlatform::new()))` lists drives and real
folders. It covers slice E4 of `docs/specs/engine.md`.

These requirements follow the implementation as reviewed on a Windows 11 host,
including three decisions that depart from the original story text:

- `SYSTEM` alone is metadata, not hiddenness (decision 2 in `design.md`).
- `FILE_ATTRIBUTE_READONLY` on a folder is not read-only access (decision 3).
- Verbatim prefixes are stripped unconditionally, whatever the path length
  (decision 5).

Out of scope: `ReadDirectoryChangesW` (E6), unmapped UNC shares and network
discovery, cloud-placeholder attributes, ACLs and owners, and any change to
`engine-core` or to the `PlatformFs` SPI.

## Glossary

- **Windows_Platform**: The `WindowsPlatform` type, which implements `PlatformFs`.
- **Windows_Cursor**: The `WindowsDirCursor` type, which implements `DirCursor`
  over `std::fs::ReadDir`.
- **Provider**: A `LocalFs<WindowsPlatform>` value, which implements
  `engine_core::Vfs`.
- **Volume_Enumerator**: The crate-private safe wrappers in `volumes.rs` around
  `GetLogicalDrives`, `GetDriveTypeW`, and `GetVolumeInformationW`.
- **Fixture_Factory**: The test-only `WindowsFixtureFactory`, which implements
  `FixtureFactory` on real temporary directories.
- **Contract_Suite**: The `run_contract_suite` function in the `testing` feature
  of `engine-fs-local`.
- **Usable_Profile**: The value of `USERPROFILE` when it is an absolute path.
- **Verbatim_Path**: An extended-length path beginning `\\?\C:\`.
- **Denial_Capable**: A test process for which an `icacls` deny ACE makes
  `read_dir` fail. An elevated process is not Denial_Capable.

## Requirements

### Requirement 1: Crate shape and dependencies

**User Story:** As a maintainer, I want the Windows crate to compile everywhere
and depend only on the engine crates plus one small Win32 crate, so that the
Linux build stays green and the dependency direction stays inward.

#### Acceptance Criteria

1. WHERE the build target is not Windows, THE engine-platform-windows crate SHALL
   compile to an empty library, so that `cargo test --workspace` builds on Linux.
2. THE engine-platform-windows crate SHALL declare only `engine-core` and
   `engine-fs-local` as normal dependencies.
3. THE engine-platform-windows crate SHALL declare `windows-sys` only for
   `cfg(windows)` targets, with the `Win32_Storage_FileSystem` and
   `Win32_System_WindowsProgramming` features.
4. THE engine-platform-windows crate SHALL declare only `engine-fs-local` with the
   `testing` feature, `proptest`, `tempfile`, and `tokio` as dev-dependencies.
5. THE engine-platform-windows crate SHALL deny `unsafe` outside `volumes.rs`, and
   every block there SHALL carry a `// SAFETY:` comment.
6. THE engine-platform-windows crate SHALL expose `WindowsPlatform`, with a
   `new()` constructor and a `Default` implementation, as its only public item.
7. THE Windows_Platform SHALL be `Send + Sync + 'static` and hold no state, so one
   value can serve any number of Providers.
8. THE engine-platform-windows crate SHALL deny `clippy::unwrap_used` and
   `clippy::expect_used` outside test code.
9. THE engine-platform-windows crate SHALL give every public item a doc comment
   that describes its contract, enforced by `#![warn(missing_docs)]`.
10. THE engine-platform-windows crate SHALL NOT change any file under
    `crates/engine-core/` or the `PlatformFs` SPI in
    `crates/engine-fs-local/src/spi.rs`.

### Requirement 2: Entry metadata

**User Story:** As a plugin author, I want each entry's kind, size, timestamps,
hidden flag, and read-only flag to match what Explorer shows, so that views do
not draw a lock on a normal folder or hide an infrastructure folder.

#### Acceptance Criteria

1. WHEN the Windows_Platform converts metadata read without following the final
   component, THE Windows_Platform SHALL report a reparse point as
   `EntryKind::Symlink`, a directory as `EntryKind::Directory`, a regular file as
   `EntryKind::File`, and anything else as `EntryKind::Other`.
2. THE Windows_Platform SHALL report `hidden` as true exactly when
   `FILE_ATTRIBUTE_HIDDEN` is set and the path is not a volume root.
3. THE Windows_Platform SHALL NOT treat `FILE_ATTRIBUTE_SYSTEM` alone as hidden.
4. THE Windows_Platform SHALL report `hidden` as false for a volume root, because
   NTFS marks `C:\` itself `HIDDEN | SYSTEM`.
5. THE Windows_Platform SHALL report `readonly` from `FILE_ATTRIBUTE_READONLY`
   only for entries whose kind is not `Directory`.
6. THE Windows_Platform SHALL report `size` from the metadata for a file and
   `None` for a directory.
7. THE Windows_Platform SHALL report `modified`, `accessed`, and `created` from
   the metadata, and `None` for a timestamp only when `std` returns an error.
8. WHEN an entry is a reparse point, THE Windows_Platform SHALL report the target
   in `link_target` without following it.
9. IF reading a reparse point's target fails, THEN THE Windows_Platform SHALL
   report `link_target` as `None` and the call SHALL still succeed.
10. WHEN an entry is not a reparse point, THE Windows_Platform SHALL report
    `link_target` as `None`.
11. WHEN `lstat` is called on a reparse point, THE Windows_Platform SHALL report
    the stored final component in `on_disk_name`, read without following the
    link. It SHALL report `None` when the lookup fails or the component contains
    `*` or `?`, and SHALL never report the link's target.

### Requirement 3: lstat and canonicalize

**User Story:** As the engine, I want `stat` to see the link itself and identity
to see the real path, so that links are reported, not followed, and one file has
one id whatever the spelling.

#### Acceptance Criteria

1. WHEN `lstat` is called, THE Windows_Platform SHALL return metadata for the
   final component without following it, as defined in Requirement 2.
2. WHEN `lstat` is called on a broken symlink or a broken junction, THE
   Windows_Platform SHALL return `EntryKind::Symlink` with its target and SHALL
   NOT return an error.
3. WHEN `canonicalize` is called on an existing path, THE Windows_Platform SHALL
   return the absolute path with every link resolved and the `\\?\` disk prefix
   removed.
4. IF `canonicalize` is called on a missing path or a dangling link, THEN THE
   Windows_Platform SHALL return `PlatformError::NotFound`.
5. THE verbatim strip SHALL apply to every `\\?\C:\…` path, including one whose
   plain form exceeds `MAX_PATH`, so that identity never depends on length.
6. THE verbatim strip SHALL leave UNC (`\\?\UNC\…`) and volume-GUID forms
   unchanged, because they have no plain equivalent.
7. THE Windows_Platform SHALL keep plain paths inside the engine; `std` re-adds
   the prefix at the syscall when the path is long.

### Requirement 4: Directory enumeration

**User Story:** As a user browsing a folder, I want the listing to stream in
batches with metadata, so that large directories page quickly.

#### Acceptance Criteria

1. WHEN `open_dir` is called on a directory, or on a link to a directory whose
   traversal the OS allows, THE Windows_Platform SHALL return a Windows_Cursor
   over that directory.
2. IF `open_dir` is called on a path that is not a directory, THEN THE
   Windows_Platform SHALL return `PlatformError::NotDirectory`.
3. IF `open_dir` is called on a missing path, THEN THE Windows_Platform SHALL
   return `PlatformError::NotFound`.
4. WHEN `next_batch(max)` is called, THE Windows_Cursor SHALL return at most `max`
   entries.
5. WHEN `next_batch(0)` is called, THE Windows_Cursor SHALL return
   `PlatformError::Unsupported`, because a zero-sized batch cannot make progress
   and an empty batch would falsely claim exhaustion. `LocalFs` never asks for
   zero (`fill` clamps to `MIN_BATCH`).
6. THE Windows_Cursor SHALL never yield the names `.` or `..`.
7. WHEN the Windows_Cursor has returned an empty batch, THE Windows_Cursor SHALL
   return an empty batch on every later call.
8. THE Windows_Cursor SHALL report each entry name as the native `OsString`, with
   no lossy conversion.
9. WHEN the metadata of an enumerated entry is available from the directory
   batch, THE Windows_Cursor SHALL fill `PlatformEntry::meta` with it.
10. IF the metadata of an enumerated entry cannot be read, THEN THE Windows_Cursor
    SHALL report `meta` as `None` and continue with the next entry.
11. IF the directory stream reports an error, THEN THE Windows_Cursor SHALL return
    that error mapped through the crate's `platform_error`, so errors 32 and 33
    are `Busy`.
12. WHEN a Windows_Cursor is dropped, THE Windows_Cursor SHALL release its
    directory stream without panicking.

### Requirement 5: Bounded reads

**User Story:** As a preview plugin, I want reads that return the bytes I asked
for, report `eof`, and classify a locked file honestly, so that previewing the
wrong entry cannot freeze a worker thread.

#### Acceptance Criteria

1. WHEN `read_at` is called, THE Windows_Platform SHALL check the kind of the
   followed path before opening it.
2. IF `read_at` targets a directory, THEN THE Windows_Platform SHALL return
   `PlatformError::IsDirectory`.
3. IF `read_at` targets a missing path or a broken link, THEN THE Windows_Platform
   SHALL return `PlatformError::NotFound`, unless the OS refuses traversal of the
   link, in which case it SHALL return `PlatformError::PermissionDenied`.
4. WHEN `read_at` has opened the file, THE Windows_Platform SHALL report
   `file_size` from the open handle.
5. WHEN `max_bytes` is 0 or `offset` is at or past the end of the file, THE
   Windows_Platform SHALL return empty bytes without reading, including for
   `offset = u64::MAX`.
6. WHEN `offset` is before the end of the file, THE Windows_Platform SHALL return
   the bytes from `offset` up to `min(max_bytes, file_size - offset)` bytes,
   stopping early only if the file shrank.
7. IF a positional read is interrupted, THEN THE Windows_Platform SHALL retry it.
8. WHEN another handle holds the file with no sharing, THE Windows_Platform SHALL
   return `PlatformError::Io { kind: IoKind::Busy }`.
9. THE Windows_Platform SHALL open files with read, write, and delete sharing, so
   another program can rename or replace a file while it is being previewed.
10. THE Windows_Platform SHALL compute offsets with checked arithmetic and SHALL
    NOT panic for any combination of `offset` and `max_bytes`.

### Requirement 6: Root discovery

**User Story:** As a user opening Morph, I want my profile folder and my drives
offered as starting points, so that I can reach my files in one click.

#### Acceptance Criteria

1. WHEN `roots` is called, THE Windows_Platform SHALL return `Ok`.
2. WHERE a Usable_Profile exists, THE Windows_Platform SHALL return it first as
   `RootKind::Home`.
3. IF `USERPROFILE` is missing, empty, or relative, THEN THE Windows_Platform
   SHALL omit the Home root and SHALL still return every drive.
4. THE Windows_Platform SHALL return fixed drives as `RootKind::Drive`, removable
   and optical drives as `RootKind::Removable`, and mapped network drives as
   `RootKind::Network`, in drive-letter order after the Home root.
5. THE Windows_Platform SHALL skip `DRIVE_NO_ROOT_DIR` and `DRIVE_UNKNOWN`.
6. WHEN a volume label is available for a fixed or removable drive, THE
   Windows_Platform SHALL report it as the root's label.
7. IF a volume label query fails, THEN THE Windows_Platform SHALL still list the
   drive, with no label.
8. THE Windows_Platform SHALL NOT query a label for a mapped network drive or an
   optical drive, so a disconnected share or empty optical media cannot stall;
   a removable drive is queried under the critical-error guard.
9. THE Windows_Platform SHALL return only absolute root paths.
10. WHEN `roots` is called on a normal desktop, THE Windows_Platform SHALL return
    in under one second.
11. THE Windows_Platform SHALL run every volume-label query with
    `SEM_FAILCRITICALERRORS` set for the calling thread, so an empty drive cannot
    raise a system dialog.

### Requirement 7: Error mapping

**User Story:** As a view, I want typed errors for missing, denied, busy, and
wrong-kind paths, so that I can show the right message without parsing strings.

#### Acceptance Criteria

1. THE Windows_Platform SHALL map every operating-system error through the
   crate's `platform_error`, except the kind checks in `read_at`.
2. WHEN a path does not exist, THE Provider SHALL return `EngineError::NotFound`
   from `list`, `stat`, and `read`.
3. WHEN a Denial_Capable process lists a directory with a deny-read ACE, THE
   Provider SHALL return `EngineError::PermissionDenied`.
4. WHEN a link's traversal is refused by Windows policy, THE Provider SHALL return
   `EngineError::PermissionDenied`, not `EngineError::Io`.
5. WHEN `list` is called on a regular file, THE Provider SHALL return
   `EngineError::NotDirectory`.
6. WHEN another handle holds a file with no sharing, THE Provider SHALL return
   `EngineError::Io` with `IoKind::Busy`.
7. THE Windows_Platform SHALL NOT panic on any path, including verbatim paths,
   non-Unicode names, and link loops.

### Requirement 8: Identity

**User Story:** As a view, I want one file to have one id however the path is
spelled, so that selection and navigation do not split one entry in two.

#### Acceptance Criteria

1. WHEN `stat` is called on a file or a directory, THE Provider SHALL derive the
   id from the canonical full path, so case and `\\?\` spellings share one
   `EntryId`.
2. WHEN `stat` is called on a file, a directory, or a link, THE Provider SHALL
   report the on-disk name in `display_name`, not the caller's spelling.
3. WHEN `stat` is called on a link, THE Provider SHALL derive the id from the
   canonical parent plus the link's on-disk final component when the platform
   reports one, and from the typed name otherwise, never from its target.
4. WHEN `list` returns an entry, THE Provider SHALL derive the id from
   `canonical(folder)` plus the enumerated name, so `stat(entry.path).id` equals
   `entry.id`.
5. THE agreement in criterion 4 SHALL hold for a path whose full length exceeds
   `MAX_PATH`.
6. THE case guarantee SHALL cover links when the platform reports
   `on_disk_name`, and SHALL fall back to the caller's spelling on a platform
   that makes no claim (Linux).

### Requirement 9: Behaviour through LocalFs on a real disk

**User Story:** As a user, I want listing, attributes, links, long paths, and odd
names to behave correctly on my actual disk, so that Morph can be trusted with
real folders.

#### Acceptance Criteria

1. WHEN the Provider lists a directory holding visible files, a hidden file, a
   SYSTEM-only file, and a dotfile with default options, THE Provider SHALL
   return the visible, SYSTEM-only, and dotfile entries.
2. WHEN the Provider lists `C:\` with default options, THE Provider SHALL report
   `hidden == false` and `kind == Directory` for the volume root.
3. WHEN the Provider pages a directory of 5,000 files with `limit: Some(500)` to
   exhaustion, THE Provider SHALL return 10 pages whose sorted concatenation
   equals the sorted set of created names.
4. WHEN the Provider lists or stats a symlink to a file, a symlink to a directory,
   a broken symlink, and a junction, THE Provider SHALL report all four as
   `EntryKind::Symlink` with `symlink_target` set and SHALL NOT return an error.
5. WHEN the Provider lists or reads through a junction, including a broken one,
   THE Provider SHALL return the target's entries when listing a live target,
   `NotFound` when traversal is allowed and the target is missing, and
   `PermissionDenied` when the OS refuses traversal; the expectation SHALL agree
   with a probe of a live junction on the same host.
6. WHEN the Provider stats and reads files whose full path exceeds 300
   characters, THE Provider SHALL succeed with the expected size and bytes.
7. WHEN the Provider stats a file through a lowercased path and a verbatim path,
   THE Provider SHALL return one `EntryId` and the on-disk `display_name`.
8. WHEN the Provider lists a file whose UTF-16 name contains an unpaired
   surrogate, THE Provider SHALL preserve the native name, report `U+FFFD` in the
   display name, and allow `stat` and `read` on the returned path.
9. WHEN the Provider reads an 8-byte file at `(4, 2)`, `(6, 100)`, and `(8, 1)`,
   THE Provider SHALL return 2 bytes with `eof == false`, 2 bytes with
   `eof == true`, and 0 bytes with `eof == true`.
10. WHEN the Provider reads a directory, THE Provider SHALL return
    `EngineError::IsDirectory`.
11. WHEN `stat` and `list` cover a file whose full path exceeds `MAX_PATH`, THE
    Provider SHALL return one `EntryId` from both calls.

### Requirement 10: Contract suite on a real disk

**User Story:** As a maintainer, I want the shared contract suite to pass against
the Windows platform on real NTFS directories, so that Windows behaves exactly
like the contract every provider follows.

#### Acceptance Criteria

1. THE Fixture_Factory SHALL build each fixture in its own `tempfile::TempDir`,
   with its root path canonicalized.
2. THE Fixture_Factory SHALL apply fixture nodes in order and SHALL apply a deny
   ACE to denied directories after every other node.
3. WHEN a fixture environment is dropped, THE Fixture_Factory SHALL remove the
   deny ACE and the temporary directory.
4. THE Fixture_Factory SHALL probe `symlinks`, `symlink_traversal`,
   `permission_denied`, and `non_utf8_names` on the host once, and SHALL report
   `controlled_roots` as false.
5. WHEN the Contract_Suite runs against the Fixture_Factory, THE Contract_Suite
   SHALL run every case it can and SHALL print each skip with its reason.
6. IF the Contract_Suite skips a case although the matching capability was probed
   as present, THEN the contract test SHALL fail.
7. WHEN Developer Mode is enabled and the process can create and traverse
   symlinks, THE Contract_Suite SHALL pass all 19 cases with no skips.

### Requirement 11: Property-based tests

**User Story:** As a maintainer, I want properties that generate path spellings
no fixture lists, so that verbatim handling holds for inputs nobody thought of.

#### Acceptance Criteria

1. THE test suite SHALL check that stripping a generated `\\?\C:\…` path yields an
   absolute path with the same tail, for short and long components (P1).
2. THE test suite SHALL check that re-prefixing a stripped path yields the
   original path (P1).
3. THE test suite SHALL check that stripping never produces a relative path (P1).

### Requirement 12: Example and quality gates

**User Story:** As a judge or reviewer, I want a command that lists a real folder
and green gates, so that I can see the Windows platform working end to end.

#### Acceptance Criteria

1. WHEN `cargo run -p engine-platform-windows --example ls -- <dir>` runs, THE
   example SHALL print each page of visible entries with kind, size, and display
   name, and exit with status 0.
2. IF a listing has more pages, THEN the example SHALL print how many entries were
   shown and that more remain, so a truncated view is never mistaken for the whole
   directory.
3. IF the `ls` example is given a missing path, THEN THE example SHALL print the
   typed error and exit with status 1.
4. IF the `ls` example is given no argument, THEN THE example SHALL print the
   roots and exit with status 0.
5. THE `bitbucket-pipelines.yml` file SHALL add `engine-platform-windows` to the
   scoped clippy list and to the Windows-target `cargo check` step.
6. WHEN the change is described as done, `cargo fmt --all --check`,
   `cargo clippy --workspace --all-targets -- -D warnings`, and
   `cargo test --workspace` SHALL have been run on Windows and Linux, and their
   actual results reported.

### Requirement 13: Windows tests in CI

**User Story:** As a maintainer, I want the Windows suite to run automatically,
so that a green cross-compile is never mistaken for a working Windows platform.

#### Acceptance Criteria

1. THE project SHALL run `cargo test --workspace` on a Windows host in CI, as
   required by E-FS-013, through a self-hosted Bitbucket runner in the `default`
   pipeline (the `windows` label).
2. IF the Windows runner is offline or the step cannot run, THEN THE PR
   description SHALL paste the Windows test summary and state that the run was
   manual.
3. THE `docs/specs/engine.md` slice table SHALL mark E4 done only after a recorded
   green Windows run.

### Requirement 14: Hardening, out of scope for this story

**User Story:** As a maintainer, I want the known Windows edge cases recorded, so
that the next story starts from a decision rather than rediscovering them.

#### Acceptance Criteria

1. THE project SHALL track final-component spelling for links as a follow-up
   (closed by MOR-14: `lstat` reports `PlatformMeta::on_disk_name`, read with
   `FindFirstFileW`).
2. THE project SHALL track verbatim conversion at every syscall, so names ending
   in a dot or space and reserved device names can be stat'ed.
3. THE project SHALL track `SetThreadErrorMode` around volume-label queries and
   lazy labels for removable media (closed by MOR-14: the query runs under
   `SEM_FAILCRITICALERRORS`; removable labels are queried under that guard, and
   optical and network drives are not queried).
4. THE project SHALL track the real-NTFS fixtures that `engine.md` §9.2 lists but
   this story does not cover (closed by MOR-14: broken junction, Unicode names
   with spaces, and read boundaries are integration tests through `LocalFs`).
5. THE project SHALL NOT expose cloud-placeholder attributes in this story.
