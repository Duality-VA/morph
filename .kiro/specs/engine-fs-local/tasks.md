# Implementation Plan

Feature: engine-fs-local (EFL), Jira MOR-6.

## Overview

Build the `PlatformFs` SPI and `LocalFs<P>` in `crates/engine-fs-local`, then
the fake platform, contract suite, real-disk test double, and property tests.
Each task leaves the workspace compiling. Tasks marked `*` are optional.

## Tasks

- [x] 1. Make the MOR-5 contracts available on this branch
  - Ask the user before any git operation, then bring `feature/MOR-5-define-core-filesystem-contracts` into the MOR-6 branch (merge or rebase, as the user chooses)
  - Confirm `crates/engine-core/src/{dto,error,path,vfs}/mod.rs` exist and `cargo test -p engine-core` passes; report the actual result
  - Do not edit any file under `crates/engine-core/`
  - _Requirements: 18.2_

- [x] 2. Manifest and crate skeleton
  - Check crates.io for current `tokio` and `async-trait` versions; add `tokio = { version = "1.54", default-features = false }` to the root `[workspace.dependencies]` (async-trait comes from MOR-5)
  - In `crates/engine-fs-local/Cargo.toml`: dependencies `engine-core`, `async-trait`, `tokio` (`rt`); feature `testing = []`; dev-dependencies `engine-fs-local` (self, `features = ["testing"]`), `proptest`, `tokio` (`rt-multi-thread`, `macros`, `time`)
  - Create modules `spi`, `provider`, `cursor`, `convert`, `identity`, `error`, `blocking`, and `testing` (behind `cfg(feature = "testing")`), each with a `//!` doc
  - Add `#![warn(missing_docs)]` to `lib.rs`
  - Confirm `cargo check --workspace --all-targets` passes
  - _Requirements: 18.1, 18.3, 18.4_

- [x] 3. Define the SPI
  - [x] 3.1 Platform-side types and `PlatformError`
    - `PlatformRoot`, `PlatformMeta`, `PlatformEntry`, `PlatformRead`, `PlatformError`, `PlatformResult` as in `design.md`
    - Hand-written `Display` and `std::error::Error` for `PlatformError` (no `thiserror`)
    - `PlatformError::from_io` with the classification table
    - Unit tests: every classified `io::ErrorKind`, plus one unclassified kind mapping to `Io`
    - _Requirements: 1.3, 1.4, 1.5_
  - [x] 3.2 `PlatformFs` and `DirCursor` traits
    - Signatures from `design.md`, with `&Path` arguments
    - Doc comments that state each obligation from the design's "Obligations" list
    - A compile-time test that `dyn PlatformFs` and `Box<dyn DirCursor>` are usable (object safety)
    - _Requirements: 1.1, 1.2, 1.6_

- [x] 4. Conversion, identity, and error mapping
  - [x] 4.1 `convert`: `PlatformMeta` to `Entry` and `PlatformRoot` to `Root`
    - `size` only for `File`, `symlink_target` only for `Symlink`, lossy `display_name`
    - `SystemTime` to signed ms: pre-epoch negative, out of range becomes `None`
    - Unit tests for each optional field both absent and present
    - _Requirements: 9.2, 9.4, 9.5, 9.6, 9.7, 12.2, 5.5_
  - [x] 4.2 `identity`: `EntryId` from canonical parent plus native name
    - `// MOR-5:` note on the `from_canonical_path` doc wording
    - Unit test: a symlink's id differs from its target's id
    - _Requirements: 11.1, 11.4_
  - [x] 4.3 `error::to_engine(err, op, path)` and the path-less `roots` variant
    - Message formats `"{op} {path}: {message}"` and an op prefix for `InvalidPath` and `Unsupported`
    - Unit tests: one per row of the mapping table
    - _Requirements: 13.1, 13.2, 13.3, 13.4, 13.6_
  - [x] 4.4 Property test for error-mapping totality
    - **Property P4: Error mapping totality**
    - **Validates: Requirements 13.7**
    - Generated `PlatformError` values (arbitrary strings), ops, and paths; enumerated `io::ErrorKind` values
  - [x] 4.5 Property test for timestamp conversion
    - **Property P5: Timestamp conversion**
    - **Validates: Requirements 9.6, 9.7**

- [x] 5. `LocalFs` shell, scope check, and blocking dispatch
  - `LocalFs<P: PlatformFs + ?Sized = dyn PlatformFs>`, `LocalFsConfig` with defaults 200 / 1000 / 16 MiB / 60 s / 256, `new` and `with_config`
  - `impl Vfs` with every method returning `Unsupported` for now, and `provider_id()`
  - Scope check before dispatch: a foreign path returns `InvalidPath` naming both provider ids
  - `blocking(op, path, f)`: `Handle::try_current()` (no runtime gives `Internal`), `spawn_blocking`, a panicked task gives `Internal`, a cancelled task gives `Cancelled`
  - Unit tests: foreign path rejected; no runtime gives `Internal`; a panicking closure gives `Internal`; `LocalFs` is `Send + Sync`
  - _Requirements: 2.1, 2.2, 2.3, 2.4, 3.1, 3.3, 4.1, 4.2, 4.3, 4.4_

- [x] 6. `stat` and `read`
  - [x] 6.1 `stat`
    - `lstat` first, then canonicalise the parent (or the path itself at a root), then `identity` and `convert`
    - Unit tests with a minimal in-test platform: file, directory, symlink not followed, root `display_name`, missing path gives `NotFound`
    - _Requirements: 9.1, 9.2, 9.8, 11.5, 13.5_
  - [x] 6.2 `read`
    - Clamp to `max_read_bytes`, check the returned length (`Internal` if over), compute `eof` with `saturating_add`
    - Document `max_bytes: 0` as a probe in the method and crate docs
    - Unit tests: the three MOR-6 AC-5 reads, past-the-end, `max_bytes: 0` on a file / missing path / directory, oversize platform reply
    - _Requirements: 10.1, 10.2, 10.3, 10.4, 10.5, 10.6, 10.7, 10.8_

- [x] 7. Cursor table
  - `CursorTable` with a `std::sync::Mutex<HashMap<String, CursorState>>`, crate-private `Clock` trait with a system clock and a manual test clock
  - `checkout(token, dir, include_hidden)` removes the token and checks it matches; `checkin(state)` mints a fresh 32-hex token (counter plus `RandomState` hash)
  - Lazy sweep on each call: drop entries idle longer than the TTL; when full, evict least recently used; drop evicted states outside the lock
  - Recover from mutex poisoning with `PoisonError::into_inner` instead of `unwrap`
  - Unit tests: token format and uniqueness, single use, unknown token, mismatched dir, mismatched `include_hidden`, TTL expiry with the manual clock (`abandoned_cursor_expires_after_ttl`), LRU eviction at capacity
  - _Requirements: 8.1, 8.2, 8.3, 8.4, 8.6, 8.7, 4.5_

- [x] 8. `list`
  - [x] 8.1 Open, fill, page, and park
    - `follow_symlinks: true` gives `Unsupported("list.follow_symlinks")`
    - Effective limit clamp; `open` canonicalises once and calls `open_dir`
    - `fill` to `limit + 1` with batch size `clamp(needed, 64, max_page_size)`: skip `.`/`..`, `lstat` when meta is missing, skip `NotFound`, filter hidden, push converted entries to `pending`
    - `next_cursor` is `None` and the state is dropped when `pending` is empty and the cursor exhausted; otherwise check in and return the token
    - Any error drops the state
    - Unit tests: 250/100 gives 100/100/50; 200/100 gives two pages; 150 entries half hidden with limit 10 gives 10 visible; `limit: Some(0)`; limit above max; `limit` changed mid-listing; `NotDirectory` for a file; no sorting (order preserved from the platform)
    - _Requirements: 6.1–6.13, 7.1–7.5, 8.5, 8.8, 8.9, 11.6, 11.7_
  - [x] 8.2 Property test for pagination coverage
    - **Property P1: Pagination coverage**
    - **Validates: Requirements 6.3, 6.4, 7.1, 7.3**
    - Generated entry counts 0..600, hidden masks, `include_hidden`, limits (None, 0, 1..1500), and batch-size patterns, run against `FakePlatform` (needs task 10.1; place in `tests/properties.rs`)

- [x] 9. `roots` and `watch`
  - `roots`: convert, dedupe by path keeping the first, `RootId = "root-" + identity hex`, non-absolute platform root gives `Internal`, platform failure gives `Io` starting with `roots:`
  - `watch`: scope check, then `EngineError::unsupported("watch")`; document the E6 SPI plan in the crate docs
  - Unit tests: two roots, duplicate roots, label fallback, stable ids across two calls, `watch` unsupported
  - _Requirements: 5.1–5.7, 13.6, 15.1, 15.2_

- [x] 10. Fake platform and contract suite (`testing` feature)
  - [x] 10.1 `FakePlatform`
    - In-memory tree with a builder: dirs, files, symlinks, hidden flags, denied paths, raw names (bytes on Unix, unpaired surrogate on Windows), batch-size pattern, with or without metadata
    - Root `/` on Unix and `C:\` on Windows
    - Obeys every SPI obligation; unit tests for its own behaviour
    - _Requirements: 16.1, 16.7_
  - [x] 10.2 Decorators, fixtures, and factory API
    - `CountingPlatform<P>` (records calls with paths), `GatedPlatform<P>` (blocks `next_batch`, counts cursor drops)
    - `Fixture`, `FixtureFactory`, `FixtureEnv`, `Capabilities`, `SuiteReport`
    - _Requirements: 16.2, 16.5_
  - [x] 10.3 Contract cases and `run_contract_suite`
    - Every case in the design's "Contract cases" table, comparing sorted names or sets
    - Missing capability puts the case in `skipped` with a reason
    - Includes `dropped_list_closes_cursor_and_invalidates_token`: drop the future via a timeout, release the gate, assert the cursor drop count and that the token is rejected
    - _Requirements: 3.2, 9.3, 11.2, 11.3, 12.1, 14.1–14.4, 16.3, 16.4, 16.6_
  - [x] 10.4 Run the suite against the fake
    - `tests/contract_fake.rs`, asserting zero skipped cases
    - _Requirements: 16.8_

- [x] 11. Real-disk run with a `std::fs` test double
  - `tests/support/std_platform.rs`: `StdPlatform` using `symlink_metadata`, `read_dir`, `File` seek and read, `canonicalize`, mapping errors with `PlatformError::from_io`
  - Factory writes each fixture into a unique temp dir and removes it on drop; hidden files use a dot prefix on Unix and `FILE_ATTRIBUTE_HIDDEN` via `OpenOptionsExt::attributes` on Windows; capabilities reflect the environment (no `permission_denied` when running as root)
  - `tests/contract_std.rs` runs `run_contract_suite` and asserts that ACs 2, 3, 5, 9, and 10 were not skipped on Linux
  - _Requirements: 16.9, 16.10_

- [x] 12. Remaining property tests (`tests/properties.rs`)
  - [x] 12.1 Identity stability
    - **Property P2: Identity stability**
    - **Validates: Requirements 11.2, 11.3, 11.4, 11.5**
  - [x] 12.2 Read bounds
    - **Property P3: Read bounds**
    - **Validates: Requirements 10.1, 10.2, 10.4, 10.5**
  - [x] 12.3 Native name round trip
    - **Property P6: Native name round trip**
    - **Validates: Requirements 12.1, 12.2**

- [x] 13. Crate documentation
  - Crate-level `//!`: SPI obligations, the three invariants (sync SPI, lossy display strings, one `lstat` per entry), `max_bytes: 0` meaning, cursor TTL and single-use tokens, the E6 watch plan, and "how to add a platform"
  - Every public item has a contract-level doc comment
  - Update the slice table in `docs/specs/engine.md` only to mark E2 done
  - _Requirements: 1.6, 1.7, 10.6, 18.4_

- [-] 14. Quality gates and MOR-5 recheck list
  - Run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo tree -p engine-fs-local -e normal --depth 1`; report the actual output
  - Confirm `git diff` shows no change under `crates/engine-core/`
  - List every `// MOR-5:` comment so the user can recheck them after MOR-5 merges
  - State plainly that Windows was not verified
  - _Requirements: 18.1, 18.2, 18.5, 18.6_

## Notes

- Every place that touches an engine-core item gets a `// MOR-5:` comment so it
  can be rechecked when MOR-5 merges (see "MOR-5 dependencies" in `design.md`).
- Task 1 changes git history. Ask the user before running it.
- Property tests 8.2 and 12.x need `FakePlatform` from task 10.1.
- Windows is not verified in this story; E4 adds Windows CI.

## Task Dependency Graph

Tasks in the same wave are independent of each other.

```json
{
  "waves": [
    { "id": 0, "tasks": ["1"] },
    { "id": 1, "tasks": ["2"] },
    { "id": 2, "tasks": ["3.1", "3.2"] },
    { "id": 3, "tasks": ["4.1", "4.2", "4.3", "4.4", "4.5", "10.1"] },
    { "id": 4, "tasks": ["5", "10.2"] },
    { "id": 5, "tasks": ["6.1", "6.2", "7", "9"] },
    { "id": 6, "tasks": ["8.1", "12.1", "12.2", "12.3"] },
    { "id": 7, "tasks": ["8.2", "10.3"] },
    { "id": 8, "tasks": ["10.4", "11"] },
    { "id": 9, "tasks": ["13"] },
    { "id": 10, "tasks": ["14"] }
  ]
}
```

```mermaid
flowchart TD
    T1[1 MOR-5 contracts on branch] --> T2[2 Manifest and skeleton]
    T2 --> T3[3 SPI]
    T3 --> T4[4 Convert, identity, errors]
    T4 --> T5[5 LocalFs shell]
    T5 --> T6[6 stat and read]
    T5 --> T7[7 Cursor table]
    T7 --> T8[8.1 list]
    T5 --> T9[9 roots and watch]
    T3 --> T101[10.1 FakePlatform]
    T101 --> T102[10.2 Decorators and fixtures]
    T6 --> T103[10.3 Contract cases]
    T8 --> T103
    T9 --> T103
    T102 --> T103
    T103 --> T104[10.4 Fake run]
    T103 --> T11[11 std test double run]
    T8 --> T82[8.2 P1 pagination]
    T101 --> T82
    T6 --> T12[12 P2, P3, P6]
    T101 --> T12
    T104 --> T13[13 Docs]
    T11 --> T13
    T13 --> T14[14 Quality gates]
```
