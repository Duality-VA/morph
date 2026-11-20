# Implementation Plan

Feature: engine-platform-linux, Jira MOR-7.

## Overview

Implement `LinuxPlatform` and `LinuxDirCursor` in `crates/engine-platform-linux`
using `std` only, then root discovery from `/proc/self/mountinfo`, a real-disk
fixture factory for the shared contract suite, Linux integration tests,
property tests, and an `ls` example. Each task leaves the workspace compiling.
No task edits `crates/engine-core/` or `crates/engine-fs-local/src/spi.rs`.

## Tasks

- [x] 1. Manifest and crate skeleton
  - Check crates.io for the current `tempfile` version and its `rust-version` (the workspace declares 1.85); add `tempfile = "<major.minor>"` to the root `[workspace.dependencies]`
  - In `crates/engine-platform-linux/Cargo.toml`: dependencies `engine-core`, `engine-fs-local`; dev-dependencies `engine-fs-local` (workspace, `features = ["testing"]`), `proptest`, `tempfile`, `tokio` (`rt-multi-thread`, `macros`, `time`)
  - `src/lib.rs`: `#![cfg(target_os = "linux")]`, `#![forbid(unsafe_code)]`, `#![warn(missing_docs)]`, `#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]`, a `//!` crate doc, and `pub use platform::LinuxPlatform`
  - Create modules `platform`, `cursor`, `meta`, `roots`, each with a `//!` doc
  - `LinuxPlatform`: unit struct, `Debug, Clone, Copy, Default`, `pub const fn new()`, doc comment stating it is stateless; `impl PlatformFs` with every method returning `PlatformError::Unsupported` until its task replaces it
  - Unit test: `LinuxPlatform` is `Send + Sync + 'static` and usable as `Arc<dyn PlatformFs>`
  - Confirm `cargo check --workspace --all-targets` passes and report the actual result
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 1.5, 1.6, 1.7, 1.8, 1.9_

- [x] 2. Metadata conversion (`meta.rs`)
  - `pub(crate) fn meta_from(md: &Metadata, name: Option<&OsStr>, link_path: &Path) -> PlatformMeta`
  - Kind mapping with symlink checked first; `Other` for FIFO, socket, block and char devices
  - `hidden` from the final component's bytes (`OsStrExt::as_bytes().starts_with(b".")`); `None` name is not hidden
  - `size: Some(md.len())`; `modified`, `accessed`, `created` through `.ok()`, never substituting one for another
  - `readonly` from `Permissions::readonly`; `link_target` from `read_link` only for symlinks, `None` when `read_link` fails
  - Unit tests on a `tempfile` directory: file, directory, dotfile, symlink with target, broken symlink, a Unix socket via `UnixListener::bind` as `Other`, `created` equal to `md.created().ok()`
  - _Requirements: 2.1, 2.2, 2.3, 2.4, 2.5, 2.6, 2.7, 2.8, 2.9, 2.10_

- [x] 3. `lstat` and `canonicalize`
  - `lstat`: `symlink_metadata` mapped through `from_io`, then `meta_from(&md, path.file_name(), path)`
  - `canonicalize`: `std::fs::canonicalize` mapped through `from_io`
  - Unit tests: symlink not followed, broken symlink succeeds as `Symlink`, missing path gives `NotFound`, `canonicalize` resolves a symlinked directory to an absolute path, dangling link gives `NotFound`
  - _Requirements: 3.1, 3.2, 3.3, 3.4, 8.1_

- [x] 4. Directory enumeration (`cursor.rs` and `open_dir`)
  - `LinuxDirCursor { dir: PathBuf, entries: ReadDir, exhausted: bool }` implementing `DirCursor`
  - `next_batch(max)`: `max == 0` or exhausted returns empty and sets `exhausted`; pull at most `max` entries; set `exhausted` when `ReadDir` ends; `name = entry.file_name()`; `meta = entry.metadata().ok().map(...)` through `meta_from`; iterator error returns `from_io`
  - `open_dir`: `std::fs::read_dir` mapped through `from_io`, boxed cursor
  - Comment why no `.`/`..` filter is needed (`ReadDir` never yields them)
  - Unit tests: batches never exceed `max` (sizes 1, 3, 7), stays empty after exhaustion, `next_batch(0)` is empty, names are native `OsString`, `meta` filled for each entry, `open_dir` on a symlink to a directory enters it, on a file gives `NotDirectory`, on a missing path gives `NotFound`
  - _Requirements: 4.1, 4.2, 4.3, 4.4, 4.5, 4.6, 4.7, 4.8, 4.9, 4.10, 4.11, 4.12_

- [x] 5. Bounded reads (`read_at`)
  - `std::fs::metadata` first: directory gives `IsDirectory`; non-regular file gives `Unsupported { operation }` naming `fifo`, `socket`, `block device` or `char device` via `FileTypeExt`; both before any `open`
  - `File::open`, then `file.metadata()` re-check for a regular file; `file_size` from the handle
  - Early return of empty bytes when `max_bytes == 0` or `offset >= file_size`, before any `pread`
  - `wanted = min(max_bytes, file_size - offset)`, `usize::try_from`, `Vec::try_reserve_exact` (failure gives `Io { kind: Other }`)
  - `FileExt::read_at` loop: retry `Interrupted`, stop on 0, `checked_add` on the offset, truncate to `filled`
  - Comment why the type check precedes `open` (FIFO open blocks; `/dev/zero` never ends)
  - Unit tests: the 8-byte file reads `(4, 2)`, `(6, 100)`, `(8, 1)`; `offset = u64::MAX`; `max_bytes == 0` on a file and on a directory; directory gives `IsDirectory`; a socket gives `Unsupported`; missing path and broken symlink give `NotFound`; read through a symlink to a file
  - _Requirements: 5.1, 5.2, 5.3, 5.4, 5.5, 5.6, 5.7, 5.8, 5.9, 5.10_

- [x] 6. Root discovery (`roots.rs`)
  - [x] 6.1 Mountinfo parsing and classification
    - Private `MountLine { mount_point: PathBuf, fs_type: Vec<u8> }`
    - `decode_mount_escapes(&[u8]) -> Vec<u8>`: backslash plus exactly three octal digits fitting a byte; any other backslash kept
    - `parse_mountinfo(&[u8]) -> Vec<PlatformRoot>`: split on `\n` and `' '`, skip empty fields, field 5 is the mount point, fs type follows the lone `-` at index 6 or later; skip short or malformed lines with bounds-checked access only; `OsString::from_vec` for the path; skip non-absolute paths
    - Classification in order: pseudo set skipped; network types give `Network`; strictly below `/media` or `/run/media` (component-wise) gives `Removable`; strictly below `/mnt` gives `Drive`; everything else skipped
    - Label is the lossy final component
    - Unit tests: fixtures copied from a desktop with `/run/media`, a server with NFS, a container with `overlay`; `/media/usb\040disk` gives `/media/usb disk` `Removable`; non-UTF-8 mount point survives; `/mnt` itself and `/mntx` skipped; `tmpfs` at `/mnt/ram` skipped; garbage and truncated lines skipped
    - _Requirements: 7.1, 7.2, 7.3, 7.4, 7.5, 7.6, 7.7, 7.8, 7.9, 7.10, 7.11, 7.12_
  - [x] 6.2 Property test for mountinfo totality
    - **Property P1: Mountinfo totality**
    - **Validates: Requirements 7.3, 7.6, 11.1**
    - Arbitrary byte vectors, plus biased generators for lone `-` fields and trailing backslashes; every returned root is absolute and `Removable`, `Drive`, or `Network`
  - [x] 6.3 Property test for escape round trip
    - **Property P2: Escape round trip**
    - **Validates: Requirements 7.4, 11.2**
    - Test helper `kernel_mangle` escapes space, tab, newline and backslash as `\040`, `\011`, `\012`, `\134`; `decode_mount_escapes(kernel_mangle(b)) == b` for arbitrary bytes
  - [x] 6.4 Property test for classification
    - **Property P3: Classification**
    - **Validates: Requirements 7.7, 7.8, 7.9, 7.10, 7.11, 11.3**
    - Generated well-formed lines: mount point under `/media`, `/run/media`, `/mnt`, a home-like path, or elsewhere; fs type from pseudo, network and ordinary sets; 0–3 optional tags; expected outcome computed from the table independently of the parser
  - [x] 6.5 Root assembly and `roots()`
    - `usable_home() -> Option<PathBuf>`: `std::env::home_dir()` kept only when absolute and `metadata().is_dir()`
    - `assemble_roots(home: Option<PathBuf>, mounts: Option<Vec<PlatformRoot>>) -> Vec<PlatformRoot>`: Home (`"Home"` label) first, then `/` (`Filesystem`, no label), then mounts; drop later duplicate paths
    - `LinuxPlatform::roots`: read `/proc/self/mountinfo` as bytes with `.ok()`, always return `Ok`
    - Comment why `$HOME` is validated (empty under `sudo` and cron)
    - Unit tests: no home, relative home, empty home, home that is also a mount, mount equal to `/`, no mountinfo gives home and `/`
    - _Requirements: 6.1, 6.2, 6.3, 6.4, 6.5, 6.6, 6.7, 6.8_
  - [x] 6.6 Property test for root assembly
    - **Property P4: Root assembly**
    - **Validates: Requirements 6.2, 6.3, 6.4, 6.5, 6.6, 6.8, 11.4**
    - Generated home (absent, absolute, relative, empty) and mount lists with deliberate duplicates; `/` exactly once, Home first exactly when home is absolute, no duplicate paths, first-occurrence order, only absolute paths
    - `assemble_roots` receives `home` already filtered for directory existence, so the property tests the absolute-path rule only

- [x] 7. Checkpoint: platform complete
  - Run `cargo fmt --all --check`, `cargo clippy -p engine-platform-linux --all-targets -- -D warnings`, and `cargo test -p engine-platform-linux`; report the actual results
  - Ensure all tests pass; ask the user if questions arise

- [x] 8. Fixture factory and contract suite
  - `tests/support/mod.rs` (with `#![cfg(target_os = "linux")]` in each including test file): `LinuxFixtureFactory` implementing `FixtureFactory<Platform = LinuxPlatform>`
  - `build`: `tempfile::TempDir`, canonicalized root; apply nodes in order (dirs, files, symlinks to `root.join(target)`, raw-name files); denied directories created first and set to `000` after all other nodes
  - Guard struct holding the `TempDir` and the denied list; its `Drop` restores mode `755` before the `TempDir` field drops
  - Capabilities probed once at construction: `symlinks`, `symlink_traversal`, `permission_denied` (mode `000` then `read_dir` must fail), `non_utf8_names`; `controlled_roots: false`
  - Shared helper `denial_capable() -> bool` for task 9
  - `tests/contract.rs`: `contract_suite_passes_on_real_disk` runs `run_contract_suite`, prints every skip with its reason to stderr, and fails on any skip except `denied_path_is_permission_denied` when `permission_denied` is false
  - Test: dropping an environment that contains a denied directory removes the temp directory
  - _Requirements: 10.1, 10.2, 10.3, 10.4, 10.5, 10.6, 10.7_

- [x] 9. Linux integration tests (`tests/linux.rs`)
  - Build `LocalFs::new(ProviderId::new("local"), Arc::new(LinuxPlatform::new()))`; compare sorted names or sets only
  - `roots_start_with_home_then_filesystem_root`: when a usable home exists, roots 0 and 1 are `Home` and `Filesystem` (`/`); every path absolute; no root on a pseudo filesystem
  - `listing_hides_dotfiles_by_default_and_shows_them_on_request`: 3 files, 1 subdirectory, 1 dotfile; 4 then 5 entries with correct `kind` and `size`
  - `large_directory_pages_cover_every_name_once`: 5,000 files, `limit: Some(500)`, 10 pages
  - `symlinks_are_reported_not_followed` and `listing_a_directory_link_enters_it`
  - `fifo_is_other_and_read_is_unsupported_without_blocking`: `mkfifo` via `std::process::Command` (fail with a clear message if missing); `read` under `tokio::time::timeout(1 s)`; on timeout open the FIFO for writing to release the thread, then fail; `socket_is_other`
  - `read_bounds_on_disk`, `read_at_u64_max_offset_is_empty`, `read_directory_is_is_directory`
  - `non_utf8_name_survives_list_stat_and_read` for `b"bad\xffname"`
  - `missing_path_is_not_found`, `open_dir_on_file_is_not_directory`, `denied_directory_is_permission_denied` (when not denial-capable, prints the reason and asserts the listing succeeds instead of returning early)
  - `modified_is_present_and_created_matches_statx`: `created` from `stat` and from `list` both equal `symlink_metadata(p).created().ok()`
  - `created_is_never_copied_from_modified_or_accessed`: with mtime and atime moved to 2001, `created_at` equals neither and is later than both when present
  - _Requirements: 6.1, 6.4, 6.8, 8.2, 8.3, 8.4, 8.5, 9.1, 9.2, 9.3, 9.4, 9.5, 9.6, 9.7, 9.8, 9.9, 9.10, 9.11, 9.12_

- [x] 10. Disk-backed property tests (`tests/properties.rs`, 32 cases each)
  - [x] 10.1 Property test for paging coverage on disk
    - **Property P5: Paging coverage on disk**
    - **Validates: Requirements 4.4, 4.6, 9.3, 11.5**
    - 0..300 files with a random dotfile mask, random `include_hidden`, `limit` in 1..=150, paged through `LocalFs<LinuxPlatform>`
  - [x] 10.2 Property test for read bounds on disk
    - **Property P6: Read bounds on disk**
    - **Validates: Requirements 5.6, 5.7, 5.10, 11.6**
    - File length 0..256, offset 0..300 plus `u64::MAX`, `max_bytes` 0..300, calling `LinuxPlatform::read_at` directly; expected slice uses saturating addition
  - [x] 10.3 Property test for native names and the dotfile rule
    - **Property P7: Native names and the dotfile rule**
    - **Validates: Requirements 2.2, 4.8, 11.7**
    - Generated byte names of 1..=255 bytes without `/` or NUL, excluding `.` and `..`; listed through `LinuxDirCursor` via `open_dir`

- [x] 11. `ls` example (`examples/ls.rs`)
  - Linux: `std::path::absolute` on the argument, `VfsPath::new`, page through `LocalFs<LinuxPlatform>::list` with defaults, sort by display name, print kind, size (or `-`) and display name per line
  - Exit codes through `std::process::ExitCode`: 0 on success, 1 with the typed error on failure, 2 with usage when no argument
  - Non-Linux: `#[cfg(not(target_os = "linux"))] fn main()` prints "Linux only" and exits non-zero
  - No `anyhow`, no `unwrap` on input
  - _Requirements: 12.1, 12.2, 12.3, 12.4_

- [x] 12. CI and documentation
  - `bitbucket-pipelines.yml`: add `-p engine-platform-linux` to the clippy step and to the Windows-target `cargo check` step; update the header comment that lists which crates are linted
  - Crate-level `//!` docs: what the crate implements, the Linux rules (dotfile hidden, byte names, `created` from `statx`, `read_at` refuses special files), root discovery order and fallback, the empty build on non-Linux targets, and a usage snippet with `LocalFs::new`
  - `docs/specs/engine.md` slice table: mark E3 done; change nothing else in that file
  - _Requirements: 1.8, 12.5, 12.7_

- [x] 13. Final checkpoint: quality gates
  - Run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo tree -p engine-platform-linux -e normal --depth 1`; report the actual output
  - Run `cargo check -p engine-platform-linux --all-targets --target x86_64-pc-windows-gnu` if the target is installed; otherwise say it was not run
  - Run `cargo run -p engine-platform-linux --example ls -- "$HOME"` and the same with a missing path; record both outputs and exit codes for the PR
  - Run the contract test with `--show-output` and record the actual `SuiteReport` skips
  - Confirm `git diff` shows no change under `crates/engine-core/` or in `crates/engine-fs-local/src/spi.rs`
  - Ensure all tests pass; ask the user if questions arise
  - _Requirements: 1.2, 1.9, 12.6_

## Notes

- The requirements adopt the design's recommended defaults, including three
  departures from the story: `/mnt` mounts are `Drive`, `parse_mountinfo` takes
  bytes, and Home is omitted when `$HOME` is not an absolute directory.
- If any task finds that the `PlatformFs` SPI cannot express what it needs,
  stop and report it. Do not edit `spi.rs` or `engine-core` (story scope).
- Tasks touching the same file run in separate waves so parallel subagents do
  not overwrite each other's edits: `platform.rs` (1, 3, 4, 5, 6.5),
  `roots.rs` (6.1–6.6), and `tests/properties.rs` (10.1–10.3).
- The FIFO test needs `mkfifo` from coreutils, present in the `rust:1` CI image.
- Windows behaviour is only type-checked here; MOR-8 owns the Windows platform.

## Task Dependency Graph

Tasks in the same wave are independent of each other and touch different files.

```json
{
  "waves": [
    { "id": 0, "tasks": ["1"] },
    { "id": 1, "tasks": ["2", "6.1"] },
    { "id": 2, "tasks": ["3", "6.2"] },
    { "id": 3, "tasks": ["4", "6.3"] },
    { "id": 4, "tasks": ["5", "6.4"] },
    { "id": 5, "tasks": ["6.5"] },
    { "id": 6, "tasks": ["6.6"] },
    { "id": 7, "tasks": ["7"] },
    { "id": 8, "tasks": ["8", "11"] },
    { "id": 9, "tasks": ["9", "10.1"] },
    { "id": 10, "tasks": ["10.2"] },
    { "id": 11, "tasks": ["10.3"] },
    { "id": 12, "tasks": ["12"] },
    { "id": 13, "tasks": ["13"] }
  ]
}
```

```mermaid
flowchart TD
    T1[1 Skeleton] --> T2[2 meta]
    T1 --> T61[6.1 mountinfo parser]
    T2 --> T3[3 lstat, canonicalize]
    T3 --> T4[4 cursor, open_dir]
    T4 --> T5[5 read_at]
    T61 --> T62[6.2 P1]
    T62 --> T63[6.3 P2]
    T63 --> T64[6.4 P3]
    T64 --> T65[6.5 roots]
    T5 --> T65
    T65 --> T66[6.6 P4]
    T66 --> T7[7 Checkpoint]
    T7 --> T8[8 Factory, contract suite]
    T7 --> T11[11 ls example]
    T8 --> T9[9 Integration tests]
    T7 --> T101[10.1 P5]
    T101 --> T102[10.2 P6]
    T102 --> T103[10.3 P7]
    T9 --> T12[12 CI and docs]
    T103 --> T12
    T11 --> T12
    T12 --> T13[13 Final gates]
```
