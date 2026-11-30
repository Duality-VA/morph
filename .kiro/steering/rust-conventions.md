---
inclusion: fileMatch
fileMatchPattern: "**/*.rs"
---

# Rust conventions

## Shape of a module

1. `//!` module doc explaining the contract in one or two sentences.
2. Imports, grouped: `std`, external crates, then `crate::`.
3. Public types, then inherent impls, then trait impls.
4. Unit tests in `#[cfg(test)] mod tests` at the bottom.

## Types

- Newtypes for identity: `ProviderId`, `RootId`, `EntryId`. Do not pass bare `String` where an ID is meant.
- Enums for state, not booleans plus comments. `EntryKind::Symlink` beats `is_symlink: bool`.
- Derive `Debug, Clone, PartialEq, Eq` on DTOs unless there is a reason not to. Derive `thiserror::Error` on error enums.
- Make invalid states unrepresentable where it costs nothing; otherwise validate at the boundary and return `EngineError::InvalidPath`.

## Errors

- Public functions return `Result<T, EngineError>` (or a crate-local error type that converts into it).
- Never `panic!`, `unwrap()`, or `expect()` on data from the filesystem, a plugin, or the OS.
- `#[expect(unused, reason = "...")]` beats a silent `_` when a field exists for a future phase.
- Include the operation and path in error context so a log line is diagnosable.

## Async and blocking

- Anything that can block (I/O, plugin calls, hashing) runs off the UI thread.
- Do not hold a `MutexGuard` across an `.await`.
- Prefer `tokio::sync::mpsc` for engine → UI and UI → engine messages; the UI stays a pure state machine.

## Tests

- Name tests for the behaviour: `list_dir_excludes_hidden_when_disabled`, not `test_list_dir_2`.
- Deterministic: sort before asserting; never assert on OS enumeration order.
- Use the fake provider for logic and the real filesystem only for integration fixtures.
- Property-based tests belong where invariants matter: path normalisation round-trips, pagination coverage, error mapping totality.
- Run them with `make test`, or `make test ARGS="-p <crate>"` for one crate. One test by name:
  `cargo nextest run -p <crate> <fragment>`; the deeper mapping from `cargo test` flags
  is in `docs/references/testing.md`.
- Never rely on a process-local lock (`static Mutex`, `serial_test`) to keep two tests
  apart: nextest runs each test in its own process, so the lock guards nothing. Ask for
  a test group in `.config/nextest.toml` instead, as `recycle_bin.rs` does.

## Comments

Explain **why**, not what. A comment that restates the line below it should be deleted. Document the surprising invariant and the reason a workaround exists.
