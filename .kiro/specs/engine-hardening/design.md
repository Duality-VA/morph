# Design Document

Feature: engine-hardening, Jira MOR-16.

## Overview

MOR-14 closed the Windows hardening items. This story closes the remaining E7
gaps without changing the public `Vfs` shape:

| Gap | Change |
| --- | --- |
| Linux paths over `PATH_MAX` | Test and document the existing typed rejection |
| 10,000-entry directory | Raise the real-disk paging tests from 5,000 to 10,000 |
| Cancelling `stat`, `read`, `roots` | Prove the existing detached-blocking behaviour, no new token |
| Stale `Cancelled` doc | One doc correction |

## Decisions

1. **Reject Linux paths over `PATH_MAX`; do not support them.** Supporting them
   needs `openat`-style traversal relative to directory handles, which is a
   separate design and a new SPI shape. `std::fs` alone is not enough: for a
   long path whose first missing component is reached first, `realpath` can
   return `ENOENT`, so `list` would say `NotFound` while `stat` says
   `InvalidPath`. `LinuxPlatform` therefore checks the byte length before each
   path-taking syscall (`canonicalize`, `open_dir`, `lstat`, `read_at` and
   `watch`) and returns `PlatformError::InvalidPath { reason }` naming 4096
   bytes. The provider maps it to `EngineError::InvalidPath`. The test builds a
   >4096-byte absolute path and asserts the typed error for `stat`, `list`,
   `read` and `watch`.

2. **10,000 real entries, 500 per page.** The existing tests create 5,000 files.
   Raise both to 10,000 and assert 20 pages, each at most 500 entries, with the
   sorted concatenation equal to the sorted names. The engine already holds one
   page plus the platform's `ReadDir`; the test does not ask it to materialise
   the directory.

3. **Dropping the future is the cancellation contract.** `blocking` calls
   `handle.spawn_blocking(f).await`. Dropping the caller's future drops the
   `JoinHandle`, which detaches the blocking task; the closure owns an `Arc` of
   the platform and its inputs, so it can finish safely and release whatever it
   opened. There is no shared mutable state to cancel. The new tests use a
   `Parking_Platform` whose `lstat`, `read_at` or `roots` waits on a channel:
   start the future, poll it once to spawn the task, drop it, assert the drop is
   immediate, release the platform, wait for a completion flag, then make a
   second request and assert it succeeds. This covers `stat`, `read` and `roots`
   without changing production code.

4. **`Cancelled` is real.** `blocking.rs` maps a `JoinError` with
   `is_cancelled()` to `EngineError::Cancelled` when runtime shutdown cancels
   the task. The doc comment in `engine-core/src/error/mod.rs` is stale; correct
   it and keep the existing runtime-shutdown test.

## Test placement

- Linux long path: `crates/engine-platform-linux/tests/linux.rs` (or a small
  unit test in `engine-fs-local` against `LinuxPlatform`), using a generated
  path, not a real deep tree.
- Large directory: `crates/engine-platform-windows/tests/integration.rs` and
  `crates/engine-platform-linux/tests/linux.rs`.
- Cancellation: a new `crates/engine-fs-local/tests/cancellation.rs` with a
  purpose-built `Parking_Platform`, so the test does not depend on timing a real
  disk.
- No new dependencies and no `unsafe`.

## Quality gates

`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D
warnings`, `cargo test --workspace` on Windows and Linux; the Windows GNU
check and clippy; the existing GitHub Actions Linux and Windows jobs.
