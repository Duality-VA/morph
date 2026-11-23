# Implementation Plan

Feature: engine-hardening, Jira MOR-16.

## Overview

Close the remaining E7 gaps after MOR-14: document and test the Linux
`PATH_MAX` rejection, raise the large-directory tests to 10,000 entries, prove
drop-based cancellation for `stat`, `read` and `roots`, and correct the stale
`Cancelled` doc. No public API and no dependency changes.

## Tasks

- [x] 1. Spec and stale doc
  - Add `.kiro/specs/engine-hardening/` with requirements, design and tasks
  - Change the `EngineError::Cancelled` doc to state that `LocalFs` produces it
    when runtime shutdown cancels the blocking task behind a call — the
    producer lives in `engine-fs-local/src/blocking.rs` — and that a caller
    that drops its own future does not receive it
  - _Requirements: 3.5, 3.6_

- [x] 2. Linux paths over `PATH_MAX`
  - Add `reject_overlong` to `LinuxPlatform` and call it before
    `canonicalize`, `open_dir`, `lstat`, `read_at` and `watch`; return
    `PlatformError::InvalidPath` with the limit in the reason
  - Add a test with a >4096-byte absolute path; assert `stat`, `list`, `read`
    and `watch` return `InvalidPath` and do not panic
  - Record the rejection in `docs/specs/engine.md` §7.1
  - _Requirements: 1.1–1.5_

- [x] 3. Large directories
  - Raise the Windows fixture from 5,000 to 10,000 files; assert 20 pages of at
    most 500, each name exactly once, sorted comparison
  - Do the same for the Linux real-disk test
  - _Requirements: 2.1–2.5_

- [x] 4. Cancellation for `stat`, `read` and `roots`
  - Add `crates/engine-fs-local/tests/cancellation.rs` with a
    `Parking_Platform` that waits on a channel
  - For each call: start the future, poll once to spawn the blocking task, drop
    the future, assert the drop is immediate, release the platform, wait for the
    completion flag, then make a second request and assert success
  - Add a cursor-continuity case on the fake platform
  - _Requirements: 3.1–3.4_

- [x] 5. Final gates
  - `cargo fmt --all --check`: pass on Windows and WSL
  - `cargo clippy --workspace --all-targets -- -D warnings`: pass on both
  - `cargo test --workspace`: 317 passed on Windows, 310 on WSL
  - `cargo check` / `clippy` for `x86_64-pc-windows-gnu`: pass
  - _Requirements: 4.1–4.3_

## Notes

- MOR-14 already covers the Windows link spelling, verbatim paths, drive
  enumeration and real-NTFS fixtures. Those are not repeated here.
- The Linux long-path decision is rejection, not support; supporting needs a
  separate `openat`-style design.
- Dropping the future is already the cancellation mechanism; the task is to
  prove it, not to add a token.
