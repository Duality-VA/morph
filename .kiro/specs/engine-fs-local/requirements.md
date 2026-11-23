# Requirements Document

Feature: engine-fs-local (EFL)

## Introduction

`engine-fs-local` (EFL) is the portable middle layer of Morph's filesystem
engine (Jira MOR-6). It defines the synchronous `PlatformFs` SPI that the Linux
and Windows crates implement, and `LocalFs<P>`, which turns any `PlatformFs`
into the async `engine_core::Vfs` contract. It also ships an in-memory fake
platform and a reusable contract suite.

These requirements are derived from the approved design (`design.md`). They
adopt the design's recommended defaults in "Decisions to confirm". Every
engine-core item they rely on comes from MOR-5, which is still in review;
`design.md` lists those items under "MOR-5 dependencies — recheck after merge".

Out of scope: OS syscalls (E3/E4), change notification (E6), sorting, caching,
UI, plugins, and any change to `engine-core`.

> Superseded: only the item "change notification (E6)" is superseded by the
> `engine-watch` spec. Every other item of this sentence still applies.

## Glossary

- **EFL** — the `engine-fs-local` crate.
- **Platform** — any implementation of the `PlatformFs` trait.
- **Provider** — a `LocalFs<P>` value, which implements `engine_core::Vfs`.
- **Provider id** — the `ProviderId` a Provider was constructed with.
- **Foreign path** — a `VfsPath` whose `provider()` differs from the Provider id.
- **Visible entry** — an entry that is not hidden, or any entry when `include_hidden` is true.
- **Cursor token** — the opaque string returned as `DirectoryPage.next_cursor`.
- **Canonical parent** — the parent directory of an entry with every symlink resolved by `PlatformFs::canonicalize`.
- **Effective limit** — `options.limit` (or the configured default page size when absent), clamped to the range 1 through the configured maximum page size.
- **Contract suite** — the `run_contract_suite` function in the `testing` feature.

## Requirements

### Requirement 1: PlatformFs SPI

**User Story:** As a platform crate author (E3/E4), I want one small synchronous trait with documented obligations, so that I can add an operating system without learning async, pagination, or engine DTO rules.

#### Acceptance Criteria

1. THE EFL SHALL expose a public, object-safe `PlatformFs` trait with the synchronous methods `roots`, `open_dir`, `lstat`, `read_at`, and `canonicalize`, bounded by `Send + Sync + 'static`.
2. THE EFL SHALL expose a public `DirCursor` trait, bounded by `Send`, with a `next_batch(max)` method that returns at most `max` entries, where an empty result means the enumeration is exhausted.
3. THE EFL SHALL expose the public types `PlatformRoot`, `PlatformMeta`, `PlatformEntry`, `PlatformRead`, `PlatformError`, and `PlatformResult`, none of which contains an OS handle, file descriptor, or OS-specific type.
4. THE EFL SHALL represent entry names in `PlatformEntry` as `OsString`, so that native bytes are never converted lossily at the SPI.
5. THE EFL SHALL provide `PlatformError::from_io`, which maps `std::io::ErrorKind` values `NotFound`, `PermissionDenied`, `NotADirectory`, `IsADirectory`, `InvalidInput`, `InvalidFilename`, and `Unsupported` to their corresponding `PlatformError` variants, and maps every other kind to `PlatformError::Io` carrying the error's message.
6. THE EFL crate documentation SHALL state the Platform obligations: no panics on any input; `lstat` does not follow the final component; `DirCursor` never yields `.` or `..` and stays exhausted after an empty batch; `read_at` returns at most `max_bytes` bytes, returns empty bytes at or past end of file, and returns `IsDirectory` for a directory; `canonicalize` and `roots` return absolute paths; `PlatformMeta.hidden` follows the platform's own rule; dropping a `DirCursor` releases its OS resources.
7. THE EFL crate documentation SHALL include a "how to add a platform" section stating that a conforming Platform passes the Contract suite.

### Requirement 2: Provider construction and configuration

**User Story:** As the application shell, I want to build a Provider from any Platform with sensible defaults, so that wiring the engine takes one call.

#### Acceptance Criteria

1. THE EFL SHALL expose `LocalFs<P: PlatformFs + ?Sized = dyn PlatformFs>` with a constructor `LocalFs::new(ProviderId, Arc<P>)` and a constructor `LocalFs::with_config(ProviderId, Arc<P>, LocalFsConfig)`.
2. THE EFL SHALL implement `engine_core::Vfs` for `LocalFs<P>`, and `provider_id()` SHALL return the Provider id given at construction.
3. WHEN `LocalFs::new` is used THEN THE Provider SHALL use a default page size of 200, a maximum page size of 1000, a maximum read of 16 MiB, a cursor idle TTL of 60 seconds, and a maximum of 256 open cursors.
4. THE Provider SHALL be `Send + Sync`, so that a `Box<dyn Vfs>` built from it can be shared across tasks.

### Requirement 3: Scope enforcement

**User Story:** As the engine, I want requests for another provider's paths rejected before any OS access, so that one provider can never act on another's namespace.

#### Acceptance Criteria

1. WHEN `list`, `stat`, `read`, or `watch` receives a Foreign path THEN THE Provider SHALL return `EngineError::InvalidPath` whose reason names both provider ids.
2. WHEN a Foreign path is rejected THEN THE Provider SHALL NOT invoke any `PlatformFs` method for that request.
3. THE Provider SHALL perform the scope check before dispatching any blocking work.

### Requirement 4: Non-blocking dispatch

**User Story:** As the application, I want every filesystem call to run off the async executor, so that the event loop never stalls on disk I/O.

#### Acceptance Criteria

1. THE Provider SHALL invoke every `PlatformFs` and `DirCursor` method that performs I/O inside `tokio::task::spawn_blocking`, never on the calling task.
2. IF no tokio runtime is available when a Provider method is awaited THEN THE Provider SHALL return `EngineError::Internal` and SHALL NOT panic.
3. IF a blocking Platform call panics THEN THE Provider SHALL return `EngineError::Internal` naming the operation and path.
4. IF a blocking task is cancelled by runtime shutdown THEN THE Provider SHALL return `EngineError::Cancelled`.
5. THE Provider SHALL NOT hold a mutex guard across an `.await` point.

### Requirement 5: Root discovery

**User Story:** As a user, I want to see the places I can start browsing, with stable ids and correct kinds, so that the sidebar is predictable.

#### Acceptance Criteria

1. WHEN `roots()` is called THEN THE Provider SHALL return one `Root` per distinct path reported by `PlatformFs::roots`, in the Platform's order.
2. WHEN the Platform reports the same path more than once THEN THE Provider SHALL keep only the first occurrence.
3. THE Provider SHALL set each `Root.path.provider()` to the Provider id and each `Root.kind` to the `RootKind` supplied by the Platform.
4. THE Provider SHALL derive each non-empty `RootId` deterministically from the root path, so that the same root has the same id across calls and process restarts.
5. WHEN a `PlatformRoot` has no label THEN THE Provider SHALL use the root path's display string as `display_name`.
6. IF the Platform reports a root path that is not absolute THEN THE Provider SHALL return `EngineError::Internal`.
7. WHEN a fake Platform reports two roots THEN `roots()` SHALL return exactly two `Root` values with non-empty ids, the reported kinds, and the Provider id (MOR-6 AC-1).

### Requirement 6: Directory listing and pagination

**User Story:** As a view, I want to page through any directory without the engine loading it all at once, so that very large folders stay responsive.

#### Acceptance Criteria

1. WHEN `list` is called without a cursor THEN THE Provider SHALL open the directory through `PlatformFs::open_dir` and return at most Effective limit entries.
2. WHEN the directory has more Visible entries after the returned page THEN THE Provider SHALL return a Cursor token in `next_cursor`; otherwise `next_cursor` SHALL be `None`.
3. WHEN the caller pages to exhaustion THEN the concatenation of all pages SHALL equal the set of Visible entries, with no duplicates and no omissions.
4. THE Provider SHALL return exactly Effective limit entries on every page except the last, and SHALL return an empty last page only when the directory has no Visible entries.
5. WHEN a fake directory of 250 entries is paged with `limit: Some(100)` THEN THE Provider SHALL return three pages of 100, 100, and 50 entries, with `next_cursor` set to `None` only on the third (MOR-6 AC-2).
6. WHEN a fake directory of 200 entries is paged with `limit: Some(100)` THEN THE Provider SHALL return exactly two pages.
7. WHEN `limit` is `Some(0)` THEN THE Provider SHALL treat it as 1; WHEN `limit` exceeds the maximum page size THEN THE Provider SHALL use the maximum page size.
8. WHEN an entry from `DirCursor` has no metadata THEN THE Provider SHALL obtain it with one `PlatformFs::lstat` call for that entry.
9. IF that `lstat` returns `NotFound` THEN THE Provider SHALL omit the entry; IF it returns any other error THEN THE Provider SHALL fail the request with the mapped error.
10. THE Provider SHALL return entries in the order the Platform yields them and SHALL NOT sort them.
11. WHEN `list` targets a file THEN THE Provider SHALL return `EngineError::NotDirectory`.
12. WHEN `options.follow_symlinks` is true THEN THE Provider SHALL return `EngineError::Unsupported` with operation `list.follow_symlinks`.
13. THE Provider SHALL keep at most Effective limit plus the maximum page size entries buffered per open cursor.

### Requirement 7: Hidden entry filtering

**User Story:** As a user, I want hidden files excluded by default and full pages either way, so that a folder full of dotfiles still shows a full screen of results.

#### Acceptance Criteria

1. WHEN `include_hidden` is false THEN THE Provider SHALL exclude every entry whose `PlatformMeta.hidden` is true.
2. WHEN `include_hidden` is true THEN THE Provider SHALL include hidden entries with `Entry.hidden` set to true.
3. THE Provider SHALL apply hidden filtering before pagination, so that only the last page can hold fewer than Effective limit entries.
4. WHEN a directory holds 150 entries with every second hidden and `list` is called with `limit: Some(10)` and `include_hidden: false` THEN THE Provider SHALL return exactly 10 Visible entries (MOR-6 AC-3).
5. THE Provider SHALL take the hidden flag only from `PlatformMeta.hidden` and SHALL NOT infer it from entry names.

### Requirement 8: Cursor lifecycle

**User Story:** As the engine, I want cursor state bounded and tokens safe to mishandle, so that abandoned or replayed listings can neither leak resources nor corrupt pagination.

#### Acceptance Criteria

1. THE Provider SHALL mint Cursor tokens that are opaque, contain no path information, and are 32 lowercase hexadecimal characters.
2. THE Provider SHALL treat each Cursor token as single-use: WHEN a token is presented THEN it SHALL become invalid, and any continuation page SHALL carry a new token.
3. IF a presented Cursor token is unknown, already used, or expired THEN THE Provider SHALL return `EngineError::InvalidPath` with reason `unknown or expired cursor`.
4. IF a presented Cursor token was issued for a different directory or a different `include_hidden` value THEN THE Provider SHALL return `EngineError::InvalidPath` with reason `cursor belongs to a different listing`.
5. WHEN a resumed request changes only `limit` THEN THE Provider SHALL continue the listing with the new Effective limit.
6. WHEN a parked cursor has been idle longer than the configured TTL THEN THE Provider SHALL evict it on the next `list` call and drop its `DirCursor`.
7. WHEN parking a cursor would exceed the configured maximum of open cursors THEN THE Provider SHALL evict the least recently used cursor first.
8. WHEN the last page of a listing is returned THEN THE Provider SHALL drop its `DirCursor` immediately rather than park it.
9. IF a `list` request fails after its cursor was opened or resumed THEN THE Provider SHALL drop that cursor, and its token SHALL remain invalid.

### Requirement 9: Metadata and symlinks

**User Story:** As a user, I want symlinks shown as symlinks with their target, so that I can see what a link points to without the explorer silently walking into it.

#### Acceptance Criteria

1. WHEN `stat` is called THEN THE Provider SHALL obtain metadata with `PlatformFs::lstat` and SHALL NOT follow a final-component symlink.
2. WHEN an entry is a symlink THEN THE Provider SHALL report `kind == EntryKind::Symlink` and set `symlink_target` to the lossy display string of the link target.
3. WHEN a directory containing a symlink to a file is listed with default options, and when `stat` targets that link, THEN THE Provider SHALL NOT call `read_at` on the link, and SHALL NOT call `canonicalize` on the link path (MOR-6 AC-4).
4. WHEN an entry's kind is not `File` THEN THE Provider SHALL set `size` to `None`.
5. WHEN an entry's kind is not `Symlink` THEN THE Provider SHALL set `symlink_target` to `None`.
6. THE Provider SHALL convert each available timestamp to signed Unix epoch milliseconds, representing pre-epoch times as negative values.
7. IF a timestamp falls outside the range of signed 64-bit milliseconds THEN THE Provider SHALL report that timestamp as `None`.
8. WHEN `stat` targets a provider root THEN THE Provider SHALL use the root path's display string as `display_name`.

### Requirement 10: Bounded reads

**User Story:** As a preview view, I want byte ranges with an accurate end-of-file flag, so that I can read large files in chunks without loading them whole.

#### Acceptance Criteria

1. WHEN `read` is called THEN THE Provider SHALL request at most `min(max_bytes, configured maximum read)` bytes from `PlatformFs::read_at` at `offset`.
2. THE Provider SHALL set `eof` to true exactly when `offset + bytes.len()` is greater than or equal to the file size reported in `PlatformRead`.
3. WHEN an 8-byte file is read with `offset: 4, max_bytes: 2` THEN THE Provider SHALL return 2 bytes with `eof == false`; WHEN read with `offset: 6, max_bytes: 100` THEN 2 bytes with `eof == true`; WHEN read with `offset: 8` THEN empty bytes with `eof == true` (MOR-6 AC-5).
4. WHEN `offset` is past the end of the file THEN THE Provider SHALL return empty bytes with `eof == true` and no error.
5. WHEN `max_bytes` is 0 THEN THE Provider SHALL return empty bytes with `eof == (offset >= file size)` and SHALL still return `NotFound` for a missing path and `IsDirectory` for a directory (MOR-6 AC-6).
6. THE crate documentation SHALL state the meaning of `max_bytes: 0`.
7. WHEN `read` targets a directory THEN THE Provider SHALL return `EngineError::IsDirectory`.
8. IF the Platform returns more bytes than requested THEN THE Provider SHALL return `EngineError::Internal`.

### Requirement 11: Entry identity

**User Story:** As a view that tracks selection, I want an entry's id to stay the same however its path was spelled, so that selection survives navigation through aliases.

#### Acceptance Criteria

1. THE Provider SHALL derive every `EntryId` with `EntryId::from_canonical_path` applied to the Canonical parent joined with the entry's own native name.
2. WHEN the same directory is reached as `a/./b/..` and as `a` THEN listing it SHALL produce identical `EntryId`s (MOR-6 AC-9).
3. WHEN the same directory is reached through a symlinked directory and through its real path THEN listing it SHALL produce identical `EntryId`s.
4. WHEN an entry is a symlink THEN its `EntryId` SHALL derive from the link's Canonical parent and its own name, and SHALL NOT derive from the resolved target.
5. WHEN `stat` and `list` report the same entry THEN they SHALL report the same `EntryId`.
6. THE Provider SHALL set `Entry.path` to the requested directory joined with the entry name, preserving the caller's spelling.
7. WHEN `list` is called without a cursor THEN THE Provider SHALL canonicalise the directory once for that listing and reuse the result for every page.

### Requirement 12: Native name preservation

**User Story:** As a Linux user, I want files with non-UTF-8 names to stay openable, so that the explorer never corrupts or loses them.

#### Acceptance Criteria

1. WHEN a listed entry has a non-UTF-8 name THEN `Entry.path` SHALL hold the original native name byte-for-byte (MOR-6 AC-10).
2. WHEN a listed entry has a non-UTF-8 name THEN `display_name` SHALL be the lossy UTF-8 form of that name.
3. THE Provider SHALL use display strings only for presentation fields and error messages, never to build a path or an id.

### Requirement 13: Error mapping

**User Story:** As a caller, I want typed errors that say which operation failed on which path, so that I can react to the variant and still diagnose from a log line.

#### Acceptance Criteria

1. THE Provider SHALL map `PlatformError::NotFound`, `PermissionDenied`, `NotDirectory`, and `IsDirectory` to the `EngineError` variant of the same name carrying the requested `VfsPath`.
2. THE Provider SHALL map `PlatformError::Io { message }` to `EngineError::Io` with message `"{op} {path}: {message}"`.
3. THE Provider SHALL map `PlatformError::InvalidPath { reason }` to `EngineError::InvalidPath` with the path's display string and reason prefixed by the operation name.
4. THE Provider SHALL map `PlatformError::Unsupported { operation }` to `EngineError::Unsupported` with the operation prefixed by the Provider operation name.
5. WHEN a nonexistent path is requested THEN THE Provider SHALL return `EngineError::NotFound`; WHEN a permission-denied path is requested THEN THE Provider SHALL return `EngineError::PermissionDenied`; neither SHALL panic (MOR-6 AC-8).
6. WHEN `PlatformFs::roots` fails THEN THE Provider SHALL return `EngineError::Io` whose message starts with `roots:`.
7. THE error mappings SHALL be total: every `PlatformError` value and every `io::ErrorKind` SHALL map to exactly one result without panicking.
8. THE EFL SHALL NOT call `unwrap`, `expect`, or `panic!` on data from a Platform, a filesystem, or a caller.

### Requirement 14: Cancellation

**User Story:** As a view, I want to abandon a slow listing when the user navigates away, so that the UI moves on immediately and no resources leak.

#### Acceptance Criteria

1. WHEN the caller drops an in-flight `list` future THEN control SHALL return to the caller without waiting for the Platform call to finish.
2. WHEN a dropped `list` request's blocking call finishes THEN THE Provider SHALL drop that request's `DirCursor`.
3. WHEN a `list` request with a cursor is dropped in flight THEN that Cursor token SHALL be invalid for later requests.
4. WHEN a `list` future is dropped THEN THE Provider SHALL NOT panic and SHALL leave every other parked cursor usable (MOR-6 AC-11).

### Requirement 15: Watch placeholder
> Superseded in full by the `engine-watch` spec: `watch` now returns a working handle.

**User Story:** As a caller, I want a clear typed answer that watching is not available yet, so that I can fall back to manual refresh.

#### Acceptance Criteria

1. WHEN `watch` is called with a path owned by the Provider THEN THE Provider SHALL return `EngineError::Unsupported` with operation `watch` (MOR-6 AC-12).
2. THE Provider SHALL NOT panic in `watch` and SHALL NOT return an empty `WatchHandle`.

### Requirement 16: Fake platform and contract suite

**User Story:** As an E3/E4 author, I want one function that runs the whole contract against my Platform, so that "done" means passing the same checks as every other platform.

#### Acceptance Criteria

1. WHERE the `testing` feature is enabled, THE EFL SHALL expose `FakePlatform`, an in-memory Platform that performs no disk access and supports directories, files, symlinks, hidden entries, permission-denied entries, non-UTF-8 names, configurable batch sizes, and entries with or without metadata.
2. WHERE the `testing` feature is enabled, THE EFL SHALL expose `Fixture`, `FixtureFactory`, `Capabilities`, `SuiteReport`, and `run_contract_suite(&factory)`, so that a third-party Platform can run the whole suite with one call (MOR-6 AC-16).
3. THE Contract suite SHALL cover MOR-6 ACs 1 through 12 and cursor rejection, as listed in `design.md` under "Contract cases".
4. WHEN a factory lacks a capability that a case needs THEN THE Contract suite SHALL report that case in `SuiteReport.skipped` with a reason, and SHALL NOT count it as passed.
5. THE Contract suite SHALL wrap the factory's Platform in call-recording and gating decorators, so that ACs 4, 7, and 11 are checked on any Platform.
6. THE Contract suite SHALL compare entries as sorted names or sets, never by enumeration order.
7. THE FakePlatform SHALL use `/` as its root on Unix and `C:\` on Windows, so that it runs on both CI targets.
8. THE EFL test suite SHALL run the Contract suite against `FakePlatform` with zero skipped cases.
9. THE EFL test suite SHALL run the Contract suite against a `std::fs`-based test double on real temporary directories, covering at least ACs 2, 3, 5, 9, and 10.
10. THE EFL tests SHALL generate fixtures at test time and remove them afterwards, rather than commit them under `tests/fixtures/`.

### Requirement 17: Property-based tests

**User Story:** As a maintainer, I want the core invariants checked against generated inputs, so that edge cases unit tests miss are caught before a platform depends on them.

#### Acceptance Criteria

1. THE EFL SHALL include a property test showing that, for generated entry counts, hidden masks, `include_hidden` values, limits (including none and 0), and batch-size patterns, paging to exhaustion satisfies Requirement 6 criteria 3 and 4 and Requirement 7 criterion 1.
2. THE EFL SHALL include a property test showing that `EntryId`s are stable across generated path spellings and symlinked-parent aliases, and that a symlink's id differs from its target's.
3. THE EFL SHALL include a property test showing that, for generated file lengths, offsets, and `max_bytes`, returned bytes equal the expected slice and `eof` follows Requirement 10 criterion 2.
4. THE EFL SHALL include a property test showing that both error mappings in Requirement 13 are total.
5. THE EFL SHALL include a property test showing timestamp conversion as defined in Requirement 9 criteria 6 and 7.
6. THE EFL SHALL include a property test showing that generated non-UTF-8 names round-trip through `Entry.path` unchanged.

### Requirement 18: Dependencies, documentation, and quality gates

**User Story:** As a reviewer and hackathon judge, I want the crate's boundaries and quality checks verifiable from a clean checkout, so that the architecture claims can be checked rather than trusted.

#### Acceptance Criteria

1. THE EFL SHALL have normal dependencies on `engine-core`, `async-trait`, and `tokio` (feature `rt`) only (MOR-6 AC-14).
2. THE EFL change SHALL NOT modify any file under `crates/engine-core/`.
3. THE EFL SHALL enable integration tests through a self dev-dependency with the `testing` feature, so that `cargo test --workspace` runs the contract and property tests without extra flags.
4. THE EFL SHALL declare `#![warn(missing_docs)]`, and every public item SHALL carry a doc comment describing its contract (MOR-6 AC-15).
5. WHEN the change is described as done THEN `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` SHALL have been run on Linux and their actual results reported (MOR-6 AC-13).
6. THE EFL tests SHALL compile and pass on Windows without code changes. Until E4 adds Windows CI, the PR SHALL state that Windows was not verified.
