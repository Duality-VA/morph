# Requirements Document

Feature: engine-hardening, Jira MOR-16

## Introduction

The read path works on Linux and Windows. The Windows hardening items from
MOR-8 were closed by MOR-14 (merged as `3263ab8`). This story closes the
remaining E7 gaps: Linux paths over `PATH_MAX`, a 10,000-entry directory,
cancelling `stat`, `read` and `roots`, and one stale doc comment.

Out of scope: write operations, cooperative cancellation for copy/move/delete,
change notifications, Windows CI, and cloud-placeholder attributes.

## Glossary

- **Provider**: A `LocalFs<P>` value.
- **Blocking_Task**: The `spawn_blocking` closure behind one provider call.
- **Dropped_Future**: The caller's async future, dropped before its blocking
  task completes.
- **PATH_MAX**: The Linux limit on one path string, 4096 bytes on the reference
  kernel.
- **Parking_Platform**: A test-only `PlatformFs` whose calls wait on a channel
  until the test releases them.

## Requirements

### Requirement 1: Linux long paths

**User Story:** As a user with a deeply nested project, I want a path over
`PATH_MAX` to fail predictably, so that a hostile path cannot panic or be
silently truncated.

#### Acceptance Criteria

1. WHEN `stat`, `list` or `read` is called with an absolute Linux path whose
   bytes reach `PATH_MAX`, THE Provider SHALL return `EngineError::InvalidPath`
   with a reason naming the limit.
2. THE Provider SHALL NOT panic, truncate, or resolve a different path for such
   a path.
3. THE Linux_Platform SHALL check the path length before each path-taking
   syscall and return `PlatformError::InvalidPath`; the Provider SHALL map it to
   `EngineError::InvalidPath`. No new error variant is added.
4. THE test suite SHALL construct a path over 4096 bytes without creating it and
   assert the typed error for `stat` and `list`.
5. `docs/specs/engine.md` §7.1 SHALL record that paths over `PATH_MAX` are
   rejected with `InvalidPath`, not supported.

### Requirement 2: Large directories

**User Story:** As a user opening a huge folder, I want every entry exactly
once, with memory bounded by the page size, so that the engine does not load
the whole directory.

#### Acceptance Criteria

1. WHEN the Provider pages a generated directory of 10,000 entries with
   `limit: Some(500)` to exhaustion, THE Provider SHALL return 20 pages.
2. THE sorted concatenation of the pages SHALL equal the sorted set of created
   names, with no duplicate and no missing name.
3. THE page's `entries.len()` SHALL never exceed `limit`.
4. THE test SHALL run on real NTFS on Windows and on real Linux, not only on the
   fake platform.
5. THE test SHALL sort names before comparing; it SHALL NOT rely on OS order.

### Requirement 3: Cancellation for `stat`, `read` and `roots`

**User Story:** As a view, I want to abandon an in-flight metadata, read, or
root request without stalling or leaking, so that navigation stays responsive.

#### Acceptance Criteria

1. WHEN the caller drops an in-flight `stat`, `read` or `roots` future, THE
   caller's future SHALL complete its drop immediately; it SHALL NOT wait for
   the blocking task.
2. THE Blocking_Task SHALL continue to own everything it touches, finish its
   work, and release every handle it opened; it SHALL NOT panic or touch freed
   state.
3. A later request on the same Provider SHALL succeed, and existing listing
   cursors SHALL remain usable.
4. THE test suite SHALL use a Parking_Platform that blocks until released, drop
   the future, release the platform, and assert the completion and a subsequent
   successful request.
5. THE `Cancelled` doc comment in `engine-core/src/error/mod.rs` SHALL state
   that `LocalFs` produces it when runtime shutdown cancels the blocking task
   behind a call — the producer lives in `engine-fs-local/src/blocking.rs` —
   and that a caller that drops its own future does not receive it; it SHALL
   NOT say nothing produces it.
6. THE existing `blocking.rs` test for runtime shutdown SHALL continue to pass.

### Requirement 4: Quality gates

**User Story:** As a maintainer, I want the same gates on both platforms, so
that the hardening is observed, not assumed.

#### Acceptance Criteria

1. `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D
   warnings` and `cargo test --workspace` SHALL pass on Windows and Linux.
2. THE Windows `x86_64-pc-windows-gnu` check and clippy SHALL pass.
3. THE change SHALL NOT add a dependency or an `unsafe` block.
