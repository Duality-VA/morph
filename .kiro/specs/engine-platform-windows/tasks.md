# Implementation Plan

Feature: engine-platform-windows, Jira MOR-8.

## Overview

Implement `WindowsPlatform` and `WindowsDirCursor` in
`crates/engine-platform-windows` using `std`, with `windows-sys` only for drive
enumeration. Then add a real-NTFS fixture factory for the shared contract suite,
Windows integration tests, property tests, an `ls` example, and the gates. Each
task leaves the workspace compiling. No task edits `crates/engine-core/` or
`crates/engine-fs-local/src/spi.rs`.

## Tasks

- [x] 1. Manifest and crate skeleton
  - `crates/engine-platform-windows/Cargo.toml`: `engine-core`, `engine-fs-local`;
    target-specific `windows-sys` 0.61 with `Win32_Storage_FileSystem` and
    `Win32_System_WindowsProgramming`; dev-dependencies `engine-fs-local`
    (`testing`), `proptest`, `tempfile` (workspace), `tokio`
  - `src/lib.rs`: `#![deny(unsafe_code)]`, `#![warn(missing_docs)]`, crate doc,
    `#[cfg(windows)]` modules, `pub use platform::WindowsPlatform`
  - `WindowsPlatform` is a stateless unit struct with `new()` and `Default`
  - _Requirements: 1.1–1.10_

- [x] 2. Metadata conversion (`meta.rs`)
  - Kind from the file type, reparse points first
  - `hidden = HIDDEN` alone, with the volume-root exemption; `SYSTEM` ignored
  - `readonly = kind != Directory && READONLY != 0`
  - `size` from metadata for files, `None` for directories; timestamps through
    `.ok()`, never substituting one for another
  - `link_target` through `read_link` only for reparse points, `None` on failure
  - Unit tests: hidden, SYSTEM-only visible, read-only file, read-only folder,
    volume root, directory size, junction kind and target
  - _Requirements: 2.1–2.10_

- [x] 3. `lstat` and `canonicalize` (`platform.rs`, `path.rs`)
  - `lstat` through `symlink_metadata`, mapped through `platform_error`
  - `canonicalize` through `std::fs::canonicalize`, then `strip_verbatim`
  - `strip_verbatim` strips every `\\?\C:\…` regardless of length; leaves UNC and
    volume-GUID forms alone
  - `is_volume_root` as `path.parent().is_none()`
  - Unit tests: link not followed, broken link, missing path, verbatim strip,
    drive root, long tail
  - _Requirements: 3.1–3.7_

- [x] 4. Directory enumeration (`cursor.rs`, `open_dir`)
  - `WindowsDirCursor { entries: ReadDir }` implementing `DirCursor`
  - `next_batch(max)`: `max == 0` → `Unsupported`; stream errors through
    `platform_error`; metadata from `DirEntry::metadata()`, `None` on failure
  - `open_dir` maps a file to `NotDirectory` and a missing path to `NotFound`
  - Unit tests: batch limits, exhaustion, zero limit, native names, metadata
  - _Requirements: 4.1–4.12_

- [x] 5. Error mapping (`error.rs`)
  - `platform_error`: 32 and 33 → `Io { kind: Busy }`, then
    `PlatformError::from_io`
  - Every platform call, including the cursor, uses it
  - Unit tests for both codes and for fall-through
  - _Requirements: 7.1, 7.6_

- [x] 6. Bounded reads (`read_at`)
  - Followed metadata first: directory → `IsDirectory`, broken link → `NotFound`
  - Open with read/write/delete sharing; `file_size` from the handle
  - Empty result for `max_bytes == 0` or `offset >= file_size`, including
    `u64::MAX`
  - `FileExt::seek_read` loop, retry `Interrupted`, checked offset arithmetic
  - Unit tests: `(4, 2)`, `(6, 100)`, `(8, _)`, `u64::MAX`, directory, locked
    handle → `Busy`, rename while reading
  - _Requirements: 5.1–5.10_

- [x] 7. Root discovery (`platform.rs`, `volumes.rs`)
  - `home_root_from(Option<OsString>)` keeps only a non-empty absolute path
  - Drives A–Z with `GetLogicalDrives`, `GetDriveTypeW`, and a label query for
    fixed and removable drives only
  - `DRIVE_FIXED` → `Drive`, `DRIVE_REMOVABLE` and `DRIVE_CDROM` → `Removable`,
    `DRIVE_REMOTE` → `Network`; unknown and no-root skipped
  - `// SAFETY:` comments on every Win32 block
  - Unit tests: home absolute, relative, empty, missing; drive-type mapping;
    roots order and under one second
  - _Requirements: 6.1–6.10, 1.3, 1.5_

- [x] 8. Identity agreement (`engine-fs-local/src/provider.rs`, `identity.rs`)
  - `stat` canonicalises the whole path for files and directories, takes
    `display_name` from `canonical.file_name()`, and keeps the typed parent plus
    typed name for links
  - Contract case `stat_agrees_with_list_on_long_paths` runs on every platform
  - Integration case for a folder under `MAX_PATH` holding a file over it
  - `design.md` and `identity.rs` document the link exception
  - _Requirements: 8.1–8.6, 9.11_

- [x] 9. Fixture factory and contract suite
  - `tests/support/windows_fixture.rs`: real `TempDir`, canonical root, hidden
    files through `OpenOptionsExt::attributes`, symlinks and junctions through
    `mklink`, denied directories through `icacls /deny` removed on drop
  - Capability probe at construction: `symlinks`, `symlink_traversal`,
    `permission_denied`, `non_utf8_names`; `controlled_roots: false`
  - `tests/contract.rs` prints every skip with its reason and fails when a case
    skips although the capability probe said it was available
  - _Requirements: 10.1–10.7_

- [x] 10. Windows integration tests (`tests/integration.rs`)
  - AC 1 roots through `LocalFs`
  - AC 2–3 volume root visibility, hidden/SYSTEM/dotfile, READONLY folder
  - AC 4 5,000-entry paging
  - AC 5–6 links listed not followed; junction traversal compared with a
    `std::fs::read_dir` probe, `PermissionDenied` when the OS refuses
  - AC 7 paths over 300 characters
  - AC 8 case and verbatim identity, on-disk display name
  - AC 9 unpaired surrogate names
  - AC 10 read bounds and `eof` through the Provider; directory `IsDirectory`
  - AC 11 deny-read ACE through `icacls`, failing rather than silently passing
    when the probe says denial is possible
  - AC 8 + 1.2 `stat`/`list` identity over `MAX_PATH`
  - _Requirements: 9.1–9.11, 7.2–7.5_

- [x] 11. Property tests (`path.rs`)
  - **Property P1: Verbatim strip round trip**
  - **Validates: Requirements 11.1–11.3**
  - Generated components 0..16 plus an optional 200–300 character component:
    stripped paths are absolute, equal the plain spelling, and re-prefix to the
    original
  - _Requirements: 11.1–11.3_

- [x] 12. `ls` example (`examples/ls.rs`)
  - Page through `LocalFs<WindowsPlatform>::list`, print kind, size, and display
    name per entry
  - Print a "more entries" line when a page cursor remains; print roots when no
    argument is given
  - Exit 0 on success, 1 with the typed error, 2 on bad usage
  - _Requirements: 12.1–12.4_

- [x] 13. CI lines and documentation
  - `bitbucket-pipelines.yml`: add `engine-platform-windows` to the four-crate
    clippy command and to the Windows-target `cargo check`
  - `docs/specs/engine.md` §7.2: hidden-only rule and folder read-only rule;
    slice table E4 marked done after the 2026-11-21 Windows run (48 unit, 3
    contract, 13 integration; contract suite 19 passed, 0 skipped)
  - Crate docs list the Windows rules and invariants
  - Spec folder `.kiro/specs/engine-platform-windows/` added
  - _Requirements: 12.5–12.6, 13.3_

- [x] 14. Review fixes
  - Junction test probes traversal policy; never skips silently
  - `strip_verbatim` unconditional; `MAX_PATH` and `wide_len` removed; proptest
    covers long tails
  - `stat`/`list` identity contract case; `display_name` from disk
  - Hidden rule, folder read-only rule, and comments corrected
  - `cursor.rs` uses `platform_error`
  - Relative `USERPROFILE` skipped and unit-tested
  - ACL test uses the capability probe and fails when denial is possible but not
    applied
  - `ls` example reports truncation; `tempfile` moved to the workspace
  - _Requirements: 2.2–2.5, 3.5–3.7, 4.11, 6.3, 7.3, 8.1–8.6, 9.5, 9.9,_
    _10.4–10.7, 12.2_

- [x] 15. Final checkpoint: quality gates
  - `cargo fmt --all --check`
  - `cargo clippy --workspace --all-targets -- -D warnings` on Windows
  - `cargo test --workspace` on Windows and in WSL
  - `cargo check`/`clippy` for `x86_64-pc-windows-gnu` on the Linux host
  - Record the actual output for the PR
  - _Requirements: 12.6_

## Follow-ups

- [ ] 16. Run the Windows suite in CI (Requirement 13)
  - Custom self-hosted Windows run on 2026-11-23 at `4801a79`: 62 unit,
    3 contract, 19 integration, all green. The run does not record the machine
    or account, and it can traverse junctions, so it is not the strict
    standard-user environment.
  - Reference Windows VM at `882b38c`: 311 passed, 1 failed
    (`a_broken_junction_is_reported_and_its_target_is_missing`). The test now
    probes traversal before deleting the target.
  - The promoted `default` run is blocked by the workspace's build-minute
    quota until the monthly reset; no cloud minutes are available before then.
  - A GitHub Actions `windows-latest` job is added for a visible check. It runs
    as an administrator, so the reference VM remains the strict standard-user
    check. This task stays open until that job (or a promoted run) is green.

- [x] 17. Final-component spelling for links (Requirement 14.1)
  - Design note: [`link-on-disk-name.md`](link-on-disk-name.md); approved as
    option 1, an optional `PlatformMeta::on_disk_name`
  - `lstat` fills it for a link with `FindFirstFileW`; the cursor uses the
    enumerated name; Linux reports `None`
  - EFL `stat` uses it for a link's id and `display_name`
  - Requirement 8.6 and the "links are not covered" notes are gone
  - Integration covers a trailing-dot junction name, and a case-sensitive
    directory holding `MyLink` and `mylink` as two distinct entries
  - Contract suite: 19/19, 0 skipped when run elevated (the three symlink
    cases); 16/19 with three explained skips as a standard user. It checks
    `stat` and `list` agree on `display_name`; case-variant spelling is
    Windows-only by nature and lives in the Windows integration test.

- [x] 18. Verbatim paths at the syscall boundary (Requirement 14.2)
  - `path::to_verbatim` rewrites absolute disk and UNC paths for every OS call
    in `WindowsPlatform`; the engine keeps plain paths for identity and display
  - Conversion is skipped for an existing namespace prefix, a relative or
    drive-relative path, and a path still containing `..`
  - Unit and property tests: always absolute, never double-prefixed, round trip
    through `strip_verbatim`
  - Integration: `trail.`, `name `, `nul.txt` and a `folder.` directory are
    listed, stat'ed, read, and `list`/`stat` agree on their ids

- [x] 19. Drive enumeration hardening (Requirement 14.3)
  - `SetThreadErrorMode(SEM_FAILCRITICALERRORS)` wraps every label query and
    restores the previous mode on drop
  - Labels are queried for fixed and removable drives; optical and network
    drives are offered without one, and every query runs under the guard
  - A scripted `VolumeSource` covers removable, optical, network, unmounted, and
    failing-label paths without hardware

- [x] 20. Real-NTFS fixtures the spec lists (Requirement 14.4)
  - Broken junction: still listed with its target; `stat` reports the link;
    `read` and `list` return `NotFound` when traversal is allowed and the target
    is gone, or `PermissionDenied` when the OS refuses traversal; the parent
    keeps listing. The test probes a live junction before deleting the target.
  - Unicode names and spaces: listed, stat'ed and read, with the native name
    preserved
  - Read boundaries through `LocalFs`: middle, at the end, past the end, and
    `max_bytes: 0`
  - A true symlink cannot be created as a standard user; an elevated contract
    run covers those cases

## Notes

- The requirements adopt three departures from the story text, agreed with the
  reviewer: hidden is `HIDDEN` alone, folder `READONLY` is not read-only access,
  and verbatim stripping is unconditional.
- Windows behaviour is executed on a Windows host here; the Linux host only
  cross-checks `x86_64-pc-windows-gnu`.
- Task 16 is the only structural gap against E-FS-013.
