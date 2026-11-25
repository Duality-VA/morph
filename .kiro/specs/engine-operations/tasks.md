# Implementation Plan

Feature: engine-operations (slices E8, E9, E10), Jira MOR-17 and MOR-18.

## Overview

Add file operations to the engine in the order the dependencies allow: the
`engine-core` contract, the SPI and error mapping, filename rules and conflict
naming, the fake platform and fixtures, `create_dir` and `rename`, the Linux and
Windows primitives, an E8 checkpoint, the operation engine (`start`, copy, move,
delete, rollback, progress, cancellation), Trash on Linux and on Windows,
real-disk operation tests, documentation, and the final gates. Each task leaves
the workspace compiling.

Sub-tasks marked `*` are optional test-only work. Contract cases, Properties 1
to 8, the fake-only tests that prove a story acceptance criterion, the unsafe
policy test, and the VM pinning tests are required.

Exactly one new file may relax `unsafe_code`:
`crates/engine-platform-windows/src/ffi_ops.rs` (task 7.2). Every other crate
keeps its current lint level.

## Tasks

- [x] 1. `engine-core` contract
  - [x] 1.1 Add `NameRule` and the three error variants (`crates/engine-core/src/error/mod.rs`)
    - `NameRule` with the eight variants of design §4.3, `#[non_exhaustive]`, `Debug, Clone, Copy, PartialEq, Eq`, and `Display` with the message table of design §4.3 (control characters rendered as `U+00XX`)
    - `EngineError::AlreadyExists { path }`, `InvalidName { name, reason }`, `DestinationInsideSource { source_dir, destination }` with the messages of design §4.3; confirm `thiserror` 2.0 compiles the variant without treating any field as a cause
    - `EngineError::code(&self) -> &'static str` returning the variant name for all twelve variants
    - _Requirements: 3.1, 3.2, 3.3, 3.5_
  - [x] 1.2 Write error unit tests
    - Extend `every_variant_renders_a_useful_message` with the three variants; one test per `NameRule` message; `code()` distinct over every variant (a hand-listed array, so a new variant is a deliberate edit)
    - _Requirements: 3.4, 3.6_
  - [x] 1.3 Add the operation DTOs (`crates/engine-core/src/operation.rs`)
    - `OperationKind`, `OperationRequest`, `OperationEvent` (with `ItemFailed.remaining`), `OperationSummary` (`Default`), `CompletedItem`, exactly as design §4.2, with contract doc comments
    - `#[non_exhaustive]` on `OperationKind` and `OperationEvent`; derives per Requirement 2.5
    - _Requirements: 2.1, 2.2, 2.3, 2.4, 2.5, 2.6_
  - [x] 1.4 Add `OperationStream`, `OperationHandle`, and the three `Vfs` methods (`crates/engine-core/src/vfs/mod.rs`)
    - `OperationStream: Send` (`async fn next`, `fn cancel(&self)`); `OperationHandle { new, next, cancel }`, `Debug` prints `OperationHandle`; docs state `None` after `Finished`, `cancel` repeatable, drop cancels
    - `Vfs::create_dir`, `rename`, `start` with default bodies returning `Unsupported("create_dir" | "rename" | "start")`; each doc says only the shell calls it and plugins have no write access
    - Re-export every new type from `crates/engine-core/src/lib.rs`
    - _Requirements: 1.1, 1.2, 1.5, 2.7, 2.8, 2.9, 2.10_
  - [x] 1.5 Write `vfs` unit tests
    - `vfs_is_object_safe` still compiles; a provider with only the read methods returns the three `Unsupported` names; `OperationHandle` over a scripted stream returns its events, then `None`, and accepts `cancel()` twice
    - Confirm `cargo tree -p engine-core` shows no tokio, platform, UI, or plugin crate
    - _Requirements: 1.2, 1.3, 1.4, 2.9_

- [x] 2. SPI primitives, error mapping, decorators, configuration
  - [x] 2.1 Add the SPI types and methods (`crates/engine-fs-local/src/spi.rs`)
    - `LinkKind`, `PlatformLink`, `PlatformReader`, `PlatformWriter` (`finish(self: Box<Self>, durable)`), `PlatformError::{AlreadyExists, CrossDevice}` with `Display` arms
    - The eleven `PlatformFs` methods of design §5.1 with default bodies (`Unsupported` naming the method; `validate_name` → `names::portable_rules`, stubbed until task 3.1 if needed)
    - `from_io`: `ErrorKind::AlreadyExists` → `AlreadyExists`, `CrossesDevices` → `CrossDevice`; `DirectoryNotEmpty` stays `Io { Other }`
    - _Requirements: 4.1, 4.2, 4.3, 4.4, 4.5, 4.6, 4.7, 4.10_
  - [x] 2.2 Write SPI unit tests
    - Trait objects for `PlatformReader` and `PlatformWriter`; the `Minimal` double returns `Unsupported` with the right name for every new primitive and touches nothing; `from_io` arms for `AlreadyExists`, `CrossesDevices`, `DirectoryNotEmpty`; `Display` for the new variants
    - _Requirements: 4.2, 4.5, 4.6, 4.7, 4.12_
  - [x] 2.3 Extend the error mapping (`crates/engine-fs-local/src/error.rs`)
    - Rows 8 and 9 of design §4.3; `to_engine_exact_unsupported` keeping `trash` unprefixed
    - Update the existing `p4_*` properties and the `ALL_KINDS` expectation for `AlreadyExists` and `CrossesDevices`
    - _Requirements: 4.8, 4.9, 18.9_
  - [x] 2.4 Write property test for error mapping totality
    - **Property 6: Error mapping is total**
    - **Validates: Requirements 4.5, 4.6, 4.7, 4.8, 4.9, 24.6**
    - Extend the `platform_error()` strategy with both new variants; at least 100 cases; comment `Feature: engine-operations, Property 6: Error mapping is total`
    - _Requirements: 24.7_
  - [x] 2.5 Forward the new methods through the decorators (`crates/engine-fs-local/src/testing/decorators.rs`)
    - `PlatformOp` gains the fourteen variants of design §5.3; `CountingPlatform` records every new method (destination path for `RenameNoReplace` and `CreateSymlink`) and forwards once; `GatedPlatform` forwards unchanged
    - Unit test per method: recorded op and path, result passed through
    - _Requirements: 4.11_
  - [x] 2.6 Add the configuration fields (`crates/engine-fs-local/src/provider.rs`)
    - `operation_chunk_size` (1 MiB, clamp 4 KiB ..= 16 MiB), `operation_progress_interval` (100 ms), `operation_queue_capacity` (64, 0 → 1); update `Default` and the struct literal in the provider tests
    - _Requirements: 12.8_
  - [x] 2.7 Update the obligation list in `crates/engine-fs-local/src/lib.rs`
    - Obligations 9 to 14 of design §5.2, including readers and writers as the new handle owners
    - _Requirements: 4.10, 25.5_

- [x] 3. Filename rules and conflict naming
  - [x] 3.1 Implement the portable rules and conflict naming (`crates/engine-fs-local/src/names.rs`)
    - `pub fn portable_rules(&OsStr) -> Result<(), NameRule>` in the order of design §6.1
    - `split_name` and `conflict_name` on the native encoding (`OsStrExt` on Unix, `encode_wide`/`from_wide` on Windows), no `unsafe`, no lossy conversion
    - A `keep_both` helper that runs the loop of design §6.2 over a caller-supplied creating closure, validating `n >= 1` candidates, shortening the stem on `TooLong`, stopping at `(9999)` with `AlreadyExists`
    - _Requirements: 5.1, 5.9, 5.11, 15.1, 15.2, 15.3, 15.4, 15.5, 15.6, 15.8_
  - [x] 3.2 Write unit tests for the portable rules and the naming table
    - Every portable rule and its precedence; `report.pdf`, `photos` (directory), `.bashrc`, `archive.tar.gz`, `notes.`; `report (1).pdf` then `(2)`; a stem shortened to fit 255 bytes on a character boundary; a non-UTF-8 stem keeps its bytes (Unix)
    - _Requirements: 5.1, 5.8, 15.3, 15.4, 15.5, 15.8_
  - [x] 3.3 Write property test for `validate_name` totality (portable and fake rules)
    - **Property 4: `validate_name` is total**
    - **Validates: Requirements 5.8, 5.9, 24.4**
    - Any `String` and, on Unix, any `Vec<u8>`; assert no panic and that the reported rule is the first broken one by an independent reference check; at least 100 cases
  - [x] 3.4 Write property test for conflict naming
    - **Property 1: Conflict names are valid, fresh, and keep the extension**
    - **Validates: Requirements 15.3, 15.4, 15.5, 15.8, 24.1**
    - Generator: accepted names up to 255 bytes, file or directory, a taken set that includes the original and up to 20 numbered variants; `keep_both` over an in-memory taken set; at least 100 cases; in `crates/engine-fs-local/tests/operations_properties.rs`
  - [x] 3.5 Implement the Linux rules (`crates/engine-platform-linux/src/names.rs`)
    - `portable_rules`, then `TooLong` above 255 bytes; wire into `LinuxPlatform::validate_name`; unit tests at 255 and 256 bytes and a multi-byte name; Property 4 run against the Linux rules
    - _Requirements: 5.2, 5.9_
  - [x] 3.6 Implement the Windows rules (`crates/engine-platform-windows/src/names.rs`)
    - One rule function over UTF-16 units; `validate` for `&OsStr` (Windows) and `validate_windows_name_str` for `&str` (every target); `lib.rs` declares `mod names;` without `#[cfg(windows)]`, with `#[cfg_attr(not(windows), allow(dead_code))]`
    - Unit tests on every target: each forbidden character, U+0001 and U+001F, every reserved name with and without an extension and in mixed case, `COM¹`, `LPT³`, `COM0` accepted, trailing dot and space, 255 vs 256 UTF-16 units with a non-BMP character, precedence (`a\0b` → `Nul`, `con.` → `ReservedName`); Property 4 run against the Windows rules
    - _Requirements: 5.3, 5.4, 5.5, 5.6, 5.7, 5.8, 5.9, 5.10, 5.11_

- [x] 4. Fake platform and fixtures
  - [x] 4.1 Model special files, link kinds, read-only entries, and devices (`crates/engine-fs-local/src/testing/fake.rs`)
    - `NodeKind::Special`, `Symlink { target, kind }`, `Node.readonly`; builder `special`, `readonly`, `device`, `symlink_of_kind`; device lookup by longest marked prefix
    - _Requirements: 22.3, 22.4_
  - [x] 4.2 Implement the new primitives on the fake
    - `create_dir`, `rename_noreplace` (cross-device checked before the target), `open_read` (refuses links and specials, records `opened_for_read`), `create_new` (dangling link counts as taken), readers and writers over node bytes, `read_link`, `create_symlink`, `set_copied_meta` (readonly, hidden), `remove_file`, `remove_dir` (non-empty → `Io { Other }`), `trash` (into `trashed()`, refusing `Removable` and `Network` roots), `validate_name` (portable + 255 bytes)
    - Denied directories refuse creation inside them; a missing parent is `NotFound`; a file parent is `NotDirectory`
    - Queue the raw watch events of design §9.1 for every mutation
    - _Requirements: 22.1, 22.2, 22.7, 22.9_
  - [x] 4.3 Add faults, call counts, and the write gate
    - `Fault` with the builder and `COPY_OPS` of design §9.2; `inject_fault`, `clear_faults`, `call_count`, `hold_write(n) -> Gate`; faults also fire inside readers and writers; a fired fault changes nothing
    - _Requirements: 22.5, 22.6, 22.8_
  - [x] 4.4 Write fake unit tests
    - One test per primitive for success, taken name, missing parent, link not followed; cross-device rename; each `COPY_OPS` member can be failed once and always; `hold_write` blocks and releases; events queued per the design §9.1 table
    - _Requirements: 22.1, 22.2, 22.3, 22.5, 22.6, 22.8_
  - [x] 4.5 Extend the fixture API (`crates/engine-fs-local/src/testing/fixture.rs`)
    - `FixtureNode::{Special, ReadOnlyFile, OtherDevice}` and the `Fixture` builders; `Capabilities::{operations, special_files, cross_device, trash}` in `all()` and `none()`
    - Update the fake factory in the `contract.rs` doc example and `tests/contract_fake.rs`
    - _Requirements: 23.2, 23.4_
  - [x] 4.6 Update the real-disk factories for the new nodes
    - `StdFixtureFactory` (`crates/engine-fs-local/tests/support/std_platform.rs`): `operations: false`, new nodes ignored
    - `LinuxFixtureFactory`: FIFO through `rustix::fs::mknodat`, `0o444` read-only files, `OtherDevice` as a `/dev/shm` temporary directory owned by the environment guard plus a symlink at the fixture path; `cross_device` true only when `/dev/shm` is a directory on another device, printing the reason otherwise; `trash: false`
    - `WindowsFixtureFactory`: read-only attribute; `special_files: false`, `cross_device: false`, `trash: false`
    - _Requirements: 23.4, 23.6, 23.7, 23.8, 23.9_

- [x] 5. `create_dir` and `rename` in the Provider
  - [x] 5.1 Implement `LocalFs::create_dir` and `LocalFs::rename` (`crates/engine-fs-local/src/edit.rs`, `provider.rs`)
    - Pipelines and error-path choices of design §7.1 and §7.2; the no-op check before validation; root refusal; result from `stat_blocking`
    - _Requirements: 6.1, 6.2, 6.3, 6.4, 6.5, 6.6, 6.7, 7.1, 7.2, 7.3, 7.4, 7.5, 7.6, 7.7_
  - [x] 5.2 Add the create and rename contract cases (`crates/engine-fs-local/src/testing/contract/cases.rs`)
    - The thirteen `create_dir_*` and `rename_*` cases of design §10.2 with their needs; add them to the module table in `contract.rs`
    - _Requirements: 6.1, 6.2, 6.3, 6.4, 6.5, 6.6, 6.8, 7.1, 7.2, 7.3, 7.5, 7.6, 7.7, 7.8, 7.9, 23.1, 23.3, 23.10_
  - [x] 5.3 Run the new cases against the fake and `StdPlatform`
    - `contract_fake.rs` completes with no skip; `contract_std.rs` allows exactly the operation cases to skip
    - _Requirements: 23.5, 23.6_

- [x] 6. Linux primitives
  - [x] 6.1 Implement `create_dir` and `rename_noreplace` (`crates/engine-platform-linux/src/ops.rs`)
    - `mkdir`; `renameat_with(.., RenameFlags::NOREPLACE)`; the pure `noreplace_outcome(errno)` of design §8.1 with the `EINVAL`/`ENOSYS` fallback and a comment on its race; `reject_overlong` on every path
    - _Requirements: 8.1, 8.2, 8.3, 8.4, 8.5, 8.6_
  - [x] 6.2 Implement the copy, link, metadata, and remove primitives
    - `open_read` through `rustix::fs::open` with `RDONLY | NOFOLLOW | NONBLOCK | CLOEXEC` and the regular-file check; reader; `create_new`; writer with `finish(durable)` → `sync_all`; `read_link`; `create_symlink`; `set_copied_meta` with `utimensat(SYMLINK_NOFOLLOW)` and `mode & 0o777`; `remove_file`; `remove_dir`
    - Add the `process` feature to the workspace `rustix` entry if task 10 needs it here first
    - _Requirements: 8.6, 8.7, 20.1, 20.2, 20.3, 20.4, 20.5, 20.6_
  - [x] 6.3 Write Linux unit tests
    - `noreplace_outcome` for every row; `open_read` on a FIFO returns `Unsupported` within 1 s on a helper thread; `open_read` on a link returns `Unsupported`; `create_new` on a dangling link is `AlreadyExists`; mode bits kept and setuid dropped; overlong paths rejected by every primitive
    - _Requirements: 8.3, 8.5, 8.6, 20.1, 20.2, 20.4_
  - [x] 6.4 Update the Linux contract test (`crates/engine-platform-linux/tests/contract.rs`)
    - Allowed skips: the cross-device case only when the factory reports `cross_device: false`, and the trash case; any other skip fails
    - _Requirements: 23.5, 23.7_
  - [x] 6.5 Write property test for creatable names
    - **Property 5: Accepted names are creatable on Linux**
    - **Validates: Requirements 5.2, 5.11, 24.5**
    - In `crates/engine-platform-linux/tests/properties.rs`: generated names (ASCII, spaces, dots, multi-byte, up to 255 bytes) filtered by `validate_name`; `create_dir` in a `TempDir`, list back, compare bytes; at least 100 cases

- [x] 7. Windows primitives
  - [x] 7.1 Extend Windows error classification (`crates/engine-platform-windows/src/error.rs`)
    - 80, 183 → `AlreadyExists`; 17 → `CrossDevice`; 1314 → `PermissionDenied`; unit tests per code
    - _Requirements: 9.3, 9.4, 21.4, 21.8_
  - [x] 7.2 Add `ffi_ops.rs` and approve it in the unsafe policy
    - `move_file_no_replace` (`MoveFileExW`, flags 0) and `set_attributes` (`SetFileAttributesW`), NUL-terminated wide strings, `// SAFETY:` above each block, `#![allow(unsafe_code)]` at the top as in `volumes.rs`
    - Add the file to `APPROVED` in `crates/engine-core/tests/unsafe_policy.rs` and explain why in its module doc; run the policy test
    - _Requirements: 9.2, 9.5, 9.6_
  - [x] 7.3 Add `reparse_tag` and `volume_kind` to `volumes.rs`
    - `reparse_tag` shares `on_disk_name`'s search-handle code; `volume_kind` uses `GetVolumePathNameW`, then `GetDriveTypeW`/`drive_kind`, UNC → `Network`; unit tests on `C:\` and a UNC string
    - _Requirements: 18.3, 21.3_
  - [x] 7.4 Implement the primitives (`crates/engine-platform-windows/src/ops.rs`)
    - Every row of the design §8.2 table, each on `to_verbatim` paths; `open_read` with `FILE_FLAG_OPEN_REPARSE_POINT`; `set_copied_meta` times first, then attributes; `remove_file` uses `remove_dir` for a directory link or junction
    - _Requirements: 9.1, 9.2, 21.1, 21.2, 21.3, 21.4, 21.6, 21.7, 21.8_
  - [x] 7.5 Update the Windows contract test (`crates/engine-platform-windows/tests/contract.rs`)
    - Allowed skips: the special-file case, the cross-device case, the trash case; any other skip fails
    - _Requirements: 23.5, 23.8_
  - [x] 7.6 Check the Windows build from Linux
    - `make check-windows` and `cargo clippy -p engine-platform-windows --target x86_64-pc-windows-gnu -- -D warnings` if the target is installed; report the observed result or say the target is missing
    - _Requirements: 26.3, 26.4_

- [x] 8. Checkpoint: E8 complete
  - Run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` on Linux, and `./tests/vm/windows/vm.sh test`; report the observed exit statuses and test counts
  - Confirm the case-only rename case passed in the VM and the unsafe policy lists exactly three files (`ffi_ops.rs`, `volumes.rs`, `recycle_policy.rs`)
  - Ensure all tests pass, ask the user if questions arise.
  - _Requirements: 9.6, 9.7, 26.1, 26.2, 26.4_

- [x] 9. The operation engine
  - [x] 9.1 Implement validation and the `Plan` (`crates/engine-fs-local/src/ops/plan.rs`)
    - Steps 1 to 8 of design §7.3; scope and shape checks on the caller's thread; one `blocking("start")` call for the rest; identity keys as `stat_blocking` derives ids
    - Unit tests on the fake: duplicate spellings collapse, nesting dropped for Move/Trash/Delete and kept for Copy, inside-source refused for a symlinked destination
    - _Requirements: 10.1, 10.2, 10.3, 10.4, 10.5, 10.6, 10.7, 10.9, 10.10_
  - [x] 9.2 Implement the stream, sink, and runner (`ops/mod.rs`, `ops/sink.rs`, `ops/runner.rs`)
    - `LocalOperationStream` (cancel token, `done`, synthesised `Finished` on a closed channel, cancel on drop); `EventSink` with the throttle, `try_send` for progress, `blocking_send` for everything else, counters; the runner loop of design §7.4 with `catch_unwind` per Item and around the whole run; the `morph-op` thread; `Vfs::start` on `LocalFs`
    - Comment at the `blocking_send` call that `morph-op` never enters a runtime
    - _Requirements: 10.8, 11.1, 11.2, 11.3, 11.4, 11.5, 11.6, 11.7, 11.8, 11.9, 11.10, 12.1, 12.2, 12.6, 13.3, 13.4, 13.5, 13.7_
  - [x] 9.3 Implement the walk helpers and the counting walk (`ops/walk.rs`, `ops/count.rs`)
    - `list_dir_checked(dir, expected)` with the canonical re-check of design §7.7; `count` over all Items of a Copy using `lstat` data only, cancellable per entry, best effort on listing errors
    - _Requirements: 12.3, 12.7, 13.1, 14.11, 19.4_
  - [x] 9.4 Implement the Created_Set and rollback (`ops/rollback.rs`)
    - Newest-first removal, `NotFound` counts as removed, continue past failures, return what remains
    - _Requirements: 17.1, 17.2, 17.3, 17.4, 17.5_
  - [x] 9.5 Implement Copy (`ops/copy.rs`)
    - `copy_item`, the iterative walk, `copy_file`, `skip_or_fail`, the deepest-first directory metadata pass, `keep_both` at the top level for files, directories, and links; one reused chunk buffer; writer dropped before rollback; progress with `bytes_total` raised when a file grows
    - _Requirements: 12.5, 13.1, 13.2, 14.1, 14.2, 14.3, 14.4, 14.5, 14.6, 14.7, 14.8, 14.9, 14.10, 14.12, 15.1, 15.7, 21.4, 21.5_
  - [x] 9.6 Implement Move (`ops/moving.rs`)
    - No-op check; `rename_noreplace` with `keep_both`; cross-device fallback with `add_bytes_total`, `copy_item(MoveFallback)`, durable finish, then `delete_tree` without cancellation checks; `remaining = [copy]` on a failed source delete
    - _Requirements: 12.4, 13.8, 16.1, 16.2, 16.3, 16.4, 16.5, 16.6, 16.7, 16.8_
  - [x] 9.7 Implement permanent delete and the Trash item (`ops/delete.rs`, `ops/trash.rs`)
    - Iterative post-order `delete_tree` with `list_dir_checked`; read-only files removed like others; one `platform.trash` call per Item with the unprefixed `trash` mapping
    - _Requirements: 13.6, 17.6, 18.2, 18.3, 18.9, 18.10, 19.1, 19.2, 19.3, 19.4, 19.5, 19.7_
  - [x] 9.8 Add the operation contract cases
    - The `start_*`, `copy_*`, `operation_*`, `move_*`, `delete_*`, `trash_*`, and `cancel_*` cases of design §10.2 with their needs; extend the module table; update the allowed-skip lists of `contract_std.rs`, the Linux contract test, and the Windows contract test
    - _Requirements: 10.2, 10.3, 10.4, 10.5, 10.6, 10.7, 10.8, 10.9, 11.3, 11.4, 11.5, 11.6, 13.7, 14.1, 14.2, 14.3, 14.4, 14.9, 14.10, 15.1, 15.3, 15.4, 16.1, 16.2, 16.6, 16.8, 18.2, 19.1, 19.2, 19.3, 19.5, 19.7, 23.1, 23.3, 23.5, 23.6_
  - [x] 9.9 Write the fake-only operation tests (`crates/engine-fs-local/tests/operations_fake.rs`)
    - Every test in the second table of design §10.2, including the story checks: cancellation within one chunk with no partial file and `cancelled: true`; injected failure after the copy in a cross-device move leaves `ItemFailed` and the source; `Finished` exactly once and last; Trash on removable and network roots deletes nothing
    - _Requirements: 1.2, 11.7, 11.9, 12.1, 12.3, 12.4, 12.5, 13.2, 13.4, 13.5, 13.6, 14.7, 14.11, 16.3, 16.4, 16.5, 17.3, 17.4, 18.3, 18.9, 19.4, 21.4, 21.5_
  - [x] 9.10 Write property test for rollback
    - **Property 2: Rollback restores the destination**
    - **Validates: Requirements 13.2, 17.1, 17.2, 17.3, 17.5, 24.2**
    - Tree generator and snapshot of design §10.3; `k` from a clean run's `call_count(Fault::COPY_OPS)`; a second strategy for cancellation via `hold_write`; at least 100 cases; in `operations_properties.rs`
  - [x] 9.11 Write property test for an exact copy
    - **Property 3: A successful copy is exact**
    - **Validates: Requirements 14.1, 14.2, 14.3, 14.9, 24.3**
  - [x] 9.12 Write property test for no overwrite
    - **Property 7: Nothing is overwritten**
    - **Validates: Requirements 15.1, 15.2, 16.1, 6.4, 7.2**
    - Destinations generated to collide with every source name and its `(1)`, `(2)` variants; Copy and Move
  - [x] 9.13 Write property test for cross-device move conservation
    - **Property 8: A cross-device move keeps one complete copy**
    - **Validates: Requirements 16.2, 16.3, 16.4, 16.5**
    - Source under a `device(..)` subtree; any single fault over every op the move makes
  - [x] 9.14 Write property test for the event stream shape
    - **Property 9: The event stream has one shape**
    - **Validates: Requirements 11.3, 11.4, 11.5, 11.6, 12.2, 12.5**
  - [x] 9.15 Write property test for deletes staying inside the item
    - **Property 10: A delete stays inside the item**
    - **Validates: Requirements 19.1, 19.2, 19.3**

- [x] 10. Trash on Linux
  - [x] 10.1 Add the `trash` dependency
    - Root manifest: `trash = { version = "5.4", default-features = false, features = ["freedesktop", "coinit_apartmentthreaded"] }` with a comment; check crates.io for the current 5.4.x first and record the version observed; if `freedesktop` does not build without `jiff`, use the default features and record why
    - `engine-platform-linux`: `trash.workspace = true` under the Linux target table; workspace `rustix` gains `process`
    - _Requirements: 18.1_
  - [x] 10.2 Add `mount_kind` and `mount_point_of` (`crates/engine-platform-linux/src/roots.rs`)
    - Longest component-wise mount prefix; `NETWORK_FS` → `Network`, below `/media` or `/run/media` → `Removable`; unit tests on synthetic `mountinfo`, including escaped spaces and non-UTF-8 bytes
    - _Requirements: 18.3_
  - [x] 10.3 Implement Linux Trash (`crates/engine-platform-linux/src/trash.rs`)
    - The flow of design §8.3: refusal for `Removable`/`Network`, home trash location, device comparison, `per_volume_trash_usable`, pure `trash_plan`, `trash::delete`, the error mapping table
    - Unit tests for every `trash_plan` combination and every error mapping row
    - _Requirements: 18.3, 18.4, 18.6, 18.10, 20.7_
  - [x] 10.4 Write the Linux Trash tests in child processes (`crates/engine-platform-linux/tests/linux_trash.rs`)
    - The parent re-runs the test binary with `--exact <name>`, `MORPH_TRASH_CHILD=1`, and `XDG_DATA_HOME` in a temporary directory on the fixture's filesystem; the child trashes a file through `LocalFs` and asserts `Trash/files/<name>` plus a `.trashinfo` whose `Path=` is the original
    - A second child trashes a file on `/dev/shm` when it is another device and asserts it lands in `/dev/shm/.Trash-$uid/files`, then removes only what it created; skipped with a printed reason otherwise
    - A link is trashed as the link; its target stays
    - _Requirements: 18.4, 18.7, 18.10, 25.2_

- [x] 11. Trash on Windows
  - [x] 11.1 Add the dependency on Windows
    - `engine-platform-windows`: `trash.workspace = true` under the Windows target table
    - _Requirements: 18.1_
  - [x] 11.2 Implement Windows Trash (`crates/engine-platform-windows/src/trash.rs`)
    - `volume_kind` refusal, existence check, `trash::delete(strip_verbatim(path))`, the `HRESULT` mapping of design §8.3 with unit tests
    - _Requirements: 18.3, 18.5, 18.6, 18.10_
  - [x] 11.3 Write the Recycle Bin round-trip test (`crates/engine-platform-windows/tests/recycle_bin.rs`)
    - Trash a uniquely named file through `LocalFs`; find it with `trash::os_limited::list` by name and original parent; purge exactly that item with `trash::os_limited::purge_all`
    - _Requirements: 18.8_
  - [x] 11.4 Write the pinning tests for a disabled or full Recycle Bin (`crates/engine-platform-windows/tests/recycle_bin.rs`)
    - `trash_with_recycle_bin_disabled_keeps_the_file` and `trash_too_large_for_recycle_bin_keeps_the_file`: set `NukeOnDelete` or `MaxCapacity` for every per-volume key under `HKCU\...\BitBucket\Volume` with `reg.exe`, restore the old values in a drop guard, trash a file, and record whether it was kept, recycled, or deleted; skip with a printed reason when no key exists
    - **Observed** (VM, Windows 11 Pro build 26300; confirmed on a second machine, build 26200): `NukeOnDelete = 1` **deleted** the entry and `MaxCapacity = 1` **recycled** the 64 KiB fixture — both with `failed = 0`, because `MaxCapacity` is in megabytes, not bytes. The disabled case is a silent permanent delete; the capacity case hid the second one until the unit was fixed (the 2 MiB fixture is deleted, not kept). The observation is recorded in `engine.md` §7.2
    - The file is gated behind `MORPH_WINDOWS_TRASH_TESTS` (the VM harness sets it) because it rewrites the machine's Recycle Bin configuration; every scenario purges what it recycles before returning
    - _Requirements: 25.3_
  - [x] 11.5 Add a registry pre-check only if task 11.4 observed a silent permanent delete
    - Task 11.4 **did** observe one, on both machines, so the pre-check exists: `crates/engine-platform-windows/src/recycle_policy.rs` reads `NukeOnDelete` and `MaxCapacity` for the item's volume (`GetVolumePathNameW` + `GetVolumeNameForVolumeMountPointW` + `RegGetValueW`) and the platform returns `Unsupported { operation: "trash" }` when the Recycle Bin would not keep the entry; task 11.4's tests expect `Kept` with `failed = 1`, a 64 KiB positive control pins the megabyte unit, and `engine.md` §7.2 records the behaviour. The file joins `ffi_ops.rs` and `volumes.rs` on the approved-`unsafe` list
    - **Re-review decision (recorded)**: a Windows 11 Home build 26200 laptop then showed the two remaining holes are real — `MaxCapacity = 0` permanently deleted a 1 KiB file and a directory (zero is a literal limit, not the global default), and a 3 MiB directory under `MaxCapacity = 1` was permanently deleted while the API returned success. With the user's delete-confirmation dialog on, the shell asks first and a cancel keeps the tree (`0x80270000`); with it off — the VM — the same call deletes silently, so the engine must not rely on the dialog. The chosen fix is tree-size accounting in the pre-check: a directory's files are summed with a walk that stops once the total crosses the capacity (cost bounded by `MaxCapacity`, links counted as themselves, never followed), a configured zero refuses every entry, and an unreadable tree is refused rather than passed to the shell. Pinned by `trash_directory_too_large_for_recycle_bin_keeps_the_tree`, `a_directory_that_fits_the_capacity_is_recycled`, and `trash_with_zero_capacity_keeps_the_file`
    - _Requirements: 18.3, 25.3_

- [x] 12. Real-disk operation tests
  - [x] 12.1 Write the Linux operation tests (`crates/engine-platform-linux/tests/linux_ops.rs`)
    - A FIFO inside a copied folder is skipped and never opened (`CountingPlatform`), siblings copied; cross-device move between a `TempDir` and `/dev/shm` leaves exactly one complete copy (skip with a reason on one device); delete of a folder with links keeps the targets; read-only file deleted
    - _Requirements: 14.4, 16.2, 19.3, 19.5, 25.4_
  - [x] 12.2 Write the Windows operation tests (`crates/engine-platform-windows/tests/operations.rs`)
    - The Windows list of design §10.4: case-only rename, refusals with the right rule, junction skipped, file symlink copied, read-only and hidden kept, `share_mode(0)` file → `Io { Busy }`, folder with a directory symlink and a junction deleted with targets intact
    - _Requirements: 5.4, 5.5, 5.6, 7.8, 9.7, 19.2, 19.6, 21.1, 21.3, 21.5, 21.6, 21.7_
  - [x] 12.3 Add the manual cross-volume test on both platforms
    - `#[ignore]` `cross_volume_move_manual` reading `MORPH_XVOL_DIR`; it fails with a clear message when the variable is unset; run it once on a Windows machine with a second volume and record the result, date, and machine in `engine.md` §9.2, or record that it has not been run yet
    - _Requirements: 25.4_

- [x] 13. Documentation
  - [x] 13.1 Update `docs/specs/engine.md`
    - Every row of design §12 in the section it names; the error code table in §4.7; the Linux rename fallback race in §7.1; the Trash findings in §7.1 and §7.2 with "observed" or "read from source" stated; the cross-device verification in §9.2; mark E8, E9, E10 done in §10 only after task 14 is green; bump "Last updated"
    - _Requirements: 3.7, 8.4, 25.1, 25.2, 25.3, 25.4_
  - [x] 13.2 Update the crate docs
    - `engine-fs-local/src/lib.rs`: the operation pipeline, obligations 9 to 14, the three config fields, the new `testing` items; platform crate docs: the new primitives and the Trash rules; `contract.rs` module table
    - _Requirements: 25.5, 25.6_

- [x] 14. Final gates
  - Run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` on Linux; `make check-windows`; `./tests/vm/windows/vm.sh test`
  - Report each observed exit status and test count; say which gate could not run instead of claiming it passed
  - Confirm no `unwrap()`/`expect()` on filesystem, OS, or user input outside tests (`rg` over the changed files), and that the Kiro metadata folder is still tracked and absent from every ignore file
  - Ensure all tests pass, ask the user if questions arise.
  - _Requirements: 26.1, 26.2, 26.3, 26.4, 26.5, 26.6_

## Task Dependency Graph

Tasks in the same wave are independent of each other and touch different
files. Waves run in order.

```json
{
  "waves": [
    { "id": 0, "tasks": ["1.1", "1.3"] },
    { "id": 1, "tasks": ["1.2", "1.4"] },
    { "id": 2, "tasks": ["1.5", "2.1"] },
    { "id": 3, "tasks": ["2.2", "2.3", "2.5", "2.6", "3.1"] },
    { "id": 4, "tasks": ["2.4", "2.7", "3.2", "3.5", "3.6"] },
    { "id": 5, "tasks": ["3.3", "4.1"] },
    { "id": 6, "tasks": ["3.4", "4.2"] },
    { "id": 7, "tasks": ["4.3", "4.5"] },
    { "id": 8, "tasks": ["4.4", "4.6"] },
    { "id": 9, "tasks": ["5.1"] },
    { "id": 10, "tasks": ["5.2", "6.1", "7.1", "7.2", "7.3"] },
    { "id": 11, "tasks": ["5.3", "6.2", "7.4"] },
    { "id": 12, "tasks": ["6.3", "6.4", "6.5", "7.5", "7.6"] },
    { "id": 13, "tasks": ["8"] },
    { "id": 14, "tasks": ["9.1", "9.3", "9.4"] },
    { "id": 15, "tasks": ["9.2"] },
    { "id": 16, "tasks": ["9.5", "9.7"] },
    { "id": 17, "tasks": ["9.6"] },
    { "id": 18, "tasks": ["9.8", "9.9"] },
    { "id": 19, "tasks": ["9.10"] },
    { "id": 20, "tasks": ["9.11"] },
    { "id": 21, "tasks": ["9.12"] },
    { "id": 22, "tasks": ["9.13"] },
    { "id": 23, "tasks": ["9.14"] },
    { "id": 24, "tasks": ["9.15", "10.1"] },
    { "id": 25, "tasks": ["10.2", "11.1"] },
    { "id": 26, "tasks": ["10.3", "11.2"] },
    { "id": 27, "tasks": ["10.4", "11.3", "12.1"] },
    { "id": 28, "tasks": ["11.4", "12.2"] },
    { "id": 29, "tasks": ["11.5", "12.3"] },
    { "id": 30, "tasks": ["13.1", "13.2"] },
    { "id": 31, "tasks": ["14"] }
  ]
}
```

```mermaid
flowchart TD
    T1[1 engine-core contract] --> T2[2 SPI, mapping, decorators, config]
    T1 --> T3[3 Name rules and conflict naming]
    T2 --> T3
    T2 --> T4[4 Fake platform and fixtures]
    T3 --> T4
    T4 --> T5[5 create_dir and rename]
    T5 --> T6[6 Linux primitives]
    T5 --> T7[7 Windows primitives]
    T6 --> T8[8 Checkpoint E8]
    T7 --> T8
    T8 --> T9[9 Operation engine]
    T9 --> T10[10 Trash on Linux]
    T9 --> T11[11 Trash on Windows]
    T10 --> T12[12 Real-disk operation tests]
    T11 --> T12
    T12 --> T13[13 Documentation]
    T13 --> T14[14 Final gates]
```

## Notes

- Task 1 changes only `engine-core`; nothing downstream needs to change until
  task 2 adds SPI methods, because every new `Vfs` method has a default body.
- Tasks 6 and 7 can run in parallel after task 5; tasks 10 and 11 can run in
  parallel after task 9.
- Task 11.5 exists only if the VM contradicts what the `trash` source says.
- `tests/vm/windows/vm.sh` is used as is: no re-provisioning, no shared
  folders, tests run as `dev`.
