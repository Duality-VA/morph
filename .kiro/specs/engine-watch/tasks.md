# Implementation Plan

Feature: engine-watch (slice E6), Jira MOR-15.

## Overview

Make `LocalFs::watch` return a working `WatchHandle` on Linux and Windows. The
order follows `design.md`: the unsafe-code lint policy first, then manifests,
the SPI, decorators, the pure `Coalescer`, the shared entry helper, the
`morph-watch` thread and stream, the fake platform, the fixture mutation API,
the contract cases, the Linux backend on `rustix`, the Windows backend on
`notify` 9.0, documentation, and verification. Each task leaves the workspace
compiling. Sub-tasks marked `*` are optional test-only work; the policy test,
the contract cases, and the close/leak tests are required.

No task adds `unsafe` code. The Approved_Unsafe_List stays exactly
`crates/engine-platform-windows/src/volumes.rs` (Requirement 1.16).

## Tasks

- [x] 1. Unsafe-code lint policy (complete before any watch code)
  - [x] 1.1 Add the workspace lint tables and opt every member in
    - Root `Cargo.toml`: `[workspace.lints.rust] unsafe_code = "deny"` and `[workspace.lints.clippy] undocumented_unsafe_blocks = "deny"`
    - Add `[lints]` with `workspace = true` to the manifests of `app`, `engine-core`, `engine-fs-local`, `engine-platform-linux`, `engine-platform-windows`, `plugin-host`, `view-host`; first confirm no member has its own `[lints.*]` table (Cargo rejects mixing them)
    - Keep `#![forbid(unsafe_code)]` in `engine-core`, `engine-fs-local`, `engine-platform-linux` and `#![deny(unsafe_code)]` in `engine-platform-windows`; keep the single `#![allow(unsafe_code)]` in `engine-platform-windows/src/volumes.rs`
    - Check that the three `unsafe` blocks in `volumes.rs` (`GetLogicalDrives`, `GetDriveTypeW`, `GetVolumeInformationW`) each have a `// SAFETY:` comment directly above them; move the comment above `let ok = unsafe {` if clippy does not accept its current position
    - _Requirements: 1.1, 1.2, 1.3, 1.4, 1.5, 1.6, 1.18_
  - [x] 1.2 Write the Policy_Test `crates/engine-core/tests/unsafe_policy.rs`
    - Locate the repository root from `CARGO_MANIFEST_DIR/../..`; walk every `.rs` file under `crates/` with `std::fs` only
    - Compare paths against `APPROVED = ["crates/engine-platform-windows/src/volumes.rs"]` by `Path::components`, not by separator characters
    - After removing all whitespace, fail on `allow(unsafe_code`, `expect(unsafe_code`, `warn(unsafe_code`, `,unsafe_code`, `allow(clippy::undocumented_unsafe_blocks` outside the list, naming the file and pattern
    - Fail if the root manifest lacks either lint table or its `deny` entry, if any member manifest lacks `[lints]` with `workspace = true`, if zero `.rs` files are found, or if any manifest cannot be read
    - Build every needle with `concat!` so the test does not match itself; add no dependency or dev-dependency
    - Document in the test module that a later change needing `unsafe` adds its file to `APPROVED` and puts `// SAFETY:` above every block
    - _Requirements: 1.8, 1.9, 1.10, 1.11, 1.12, 1.13, 1.14, 1.15, 1.16, 1.17_
  - [x] 1.3 Verify the lint policy before any watch code exists
    - Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` on Linux; run `make check-windows` and `cargo clippy -p engine-platform-windows --target x86_64-pc-windows-gnu -- -D warnings` if the target is installed
    - Report the observed exit statuses and test counts; if the Windows target is not installed, say so instead of claiming the check passed
    - No file of `crates/engine-fs-local/src/watch/` and no platform `watch` implementation may be added until this sub-task passes
    - _Requirements: 1.7, 1.18_

- [x] 2. Manifests and dependencies
  - [x] 2.1 Pin `notify` 9.0 and `rustix` 1.1 and raise the MSRV
    - Before writing versions, check crates.io for the current `notify` 9.0.x and `rustix` 1.1.x releases and their `rust_version` (observed while planning, 2026-11-22: `notify` 9.0.0, `rustix` 1.1.6); record what you observe in the task report
    - Root `Cargo.toml`: `rust-version = "1.91"`; `notify = { version = "9.0", default-features = false }`; `rustix = { version = "1.1", features = ["fs", "event"] }`; leave the `tokio` entry unchanged
    - `engine-platform-linux`: `rustix.workspace = true` only under `[target.'cfg(target_os = "linux")'.dependencies]`
    - `engine-platform-windows`: `notify.workspace = true` only under `[target.'cfg(windows)'.dependencies]`; leave `windows-sys` at `0.61.2` with its two features
    - `engine-fs-local`: tokio features `rt` and `sync`; `testing` still adds only `tokio/time`; dev-dependency features unchanged; update the tokio comment to "`rt` and `sync`" while keeping the `tokio/time`-only-under-`testing` statement
    - Every member keeps `rust-version.workspace = true`; update `Cargo.lock` and confirm `cargo check --workspace --all-targets` and `make check-windows` pass
    - _Requirements: 28.1, 28.2, 28.3, 28.4, 28.5, 28.8, 28.9, 33.3_

- [x] 3. Watch SPI and raw event model
  - [x] 3.1 Add the SPI types and the defaulted `PlatformFs::watch` in `crates/engine-fs-local/src/spi.rs`
    - `RenameKey(pub u64)`, `GoneReason { Deleted, Moved, Unmounted, Revoked }`, `RawWatchEvent` with exactly the seven variants of `design.md` §5.1, all deriving `Debug, Clone, PartialEq, Eq` (plus `Copy, Hash` where the design shows them)
    - `WatchWaker: Send + Sync` with `wake(&self)`; `PlatformWatch: Send` with `next_events(&mut self, max, timeout)` and `waker(&self)`
    - `PlatformFs::watch(&self, dir: &Path)` with a default body returning `PlatformError::Unsupported { operation: "watch" }` and touching no filesystem
    - Doc comments state the obligations: at most `max` events, surplus kept in order, non-empty return when events are pending, empty vector means "timed out or woken", `None` timeout blocks, return within 50 ms of `wake()`, `Err` is fatal, single-component native names, `Overflow` instead of silent loss, `WatchedGone` last, no access-only notices, no panics, release within 5 s on drop, `wake()` never blocks and is harmless after drop
    - _Requirements: 2.1, 2.2, 2.3, 2.4, 2.5, 2.6, 2.7, 2.9, 2.10, 2.11, 2.12, 2.13, 2.14, 2.16, 2.17, 2.18, 2.19, 2.20, 2.21, 2.22, 2.23, 2.24, 2.25, 2.26_
  - [x] 3.2 Write SPI unit tests
    - `dyn PlatformFs` and `Box<dyn PlatformWatch>` stay usable as trait objects; a minimal double with no `watch` override returns `Unsupported("watch")`
    - _Requirements: 2.1, 2.2_

- [x] 4. Decorators forward watch
  - [x] 4.1 Forward `watch` through `CountingPlatform` and `GatedPlatform` (`crates/engine-fs-local/src/testing/decorators.rs`)
    - `PlatformOp::Watch`; `CountingPlatform::watch` records one call with the caller's path, then forwards once; nothing recorded for `next_events`, `waker`, `wake`
    - `GatedPlatform::watch` wraps an `Ok` result in `GatedWatch` and increments `watches_opened()` without waiting on the gate; an `Err` passes through unchanged and creates no `GatedWatch`
    - `GatedWatch` forwards `next_events` and `waker` unchanged without the gate; its `Drop` drops the inner watch first, then increments `watch_drops()`
    - Counters start at 0; locks recover from poisoning as today
    - _Requirements: 23.1, 23.2, 23.3, 23.5, 23.6, 23.7_
  - [x] 4.2 Write decorator unit tests with a scripted inner watch
    - Recorded call and path, error passthrough including `Unsupported` with its operation, forwarding of arguments and results, drop order
    - _Requirements: 23.1, 23.5, 23.6, 23.7_
  - [x] 4.3 Write the test `decorators_forward_watch` (`crates/engine-fs-local/tests/decorators_watch.rs`)
    - Provider over `GatedPlatform<CountingPlatform<FakePlatform>>`; create one file with `FakePlatform::apply`; assert `Created` within 5 s, `count(PlatformOp::Watch) == 1`, `watches_opened() == 1`, and `watch_drops()` reaching 1 within 5 s of `close()`
    - Needs tasks 8.4 and 9.2; the dependency graph schedules it after them
    - _Requirements: 23.4, 27.1, 27.3_

- [x] 5. Debounce timing and the pure Coalescer
  - [x] 5.1 Add the watch config fields and `WatchTiming`
    - `LocalFsConfig`: `watch_debounce_default` (100 ms), `watch_debounce_max` (2 s), `watch_queue_capacity` (256), `watch_liveness_interval` (2 s); update the full struct literal in the `provider.rs` tests
    - Create `crates/engine-fs-local/src/watch/mod.rs` (private module, `//!` doc) and `watch/timing.rs`: `DEBOUNCE_MIN = 10 ms`, `effective_debounce` (upper bound = `max(watch_debounce_max, 10 ms)`, `Some(0..=9)` → 10 ms, no overflow for `u64::MAX`), `WatchTiming { debounce, max_latency = debounce.saturating_mul(10), pair_grace = debounce, liveness }`
    - Only `std::time` types
    - _Requirements: 4.1, 4.2, 4.3, 4.4, 4.5, 4.8, 4.13, 18.4_
  - [x] 5.2 Write `effective_debounce` unit tests
    - `None` → 100 ms, `Some(0)`, `Some(9)`, `Some(10)` → 10 ms, `Some(250)` → 250 ms, `Some(2000)`, `Some(2001)`, `Some(u64::MAX)` → 2 s; with `watch_debounce_max = 5 ms`, `Some(1000)` → 10 ms
    - _Requirements: 26.1_
  - [x] 5.3 Write property test for the debounce clamp (`watch/timing.rs`)
    - **Property 7: Debounce clamp**
    - **Validates: Requirements 4.2, 4.3, 4.4, 4.5, 4.13**
    - Generator: any `Option<u64>`, including `None`; at least 100 cases; comment `Feature: engine-watch, Property 7: Debounce clamp`
  - [x] 5.4 Implement the `Coalescer` (`crates/engine-fs-local/src/watch/coalesce.rs`)
    - `NetChange { Upsert { name, label }, Delete, Rename { from, to }, Rescan }`, `Flush { changes, gone }` with `is_rescan()`, `WINDOW_NAME_CAP = 4096`
    - `push(now, events)`, `deadline()`, `is_due(now)`, `flush(now)`; no clock read, no I/O; an empty push opens no Window
    - Window rules: due after `debounce` of quiet, at `max_latency` after the start, immediately on `Overflow`, `WatchedGone`, or more than 4096 distinct names (exactly 4096 is not a rescan)
    - Fold per name by first and last operation (`design.md` §8.3 tables); pair `MovedFrom`/`MovedTo` by key across the whole Window under the four rename conditions, otherwise decompose; carry a young unpaired `MovedFrom` (and later operations on that name) over a cap-forced flush, keep `deadline()` `Some`, pair it in the next Window
    - `Overflow` or the name cap yields exactly `[Rescan]` and discards everything pending, including carried names; `gone` is set once and never cleared, also when the flush is `[Rescan]`
    - Output order: renames, deletes, created, modified, each by native name (renames by source)
    - _Requirements: 4.6, 4.7, 4.8, 4.9, 4.10, 4.11, 4.12, 5.1, 5.2, 5.3, 5.4, 5.5, 5.6, 5.9, 5.10, 5.11, 5.12, 6.1, 6.2, 6.3, 6.4, 6.5, 6.6, 6.7, 6.8, 6.9, 6.10, 6.11, 13.1, 13.2, 13.10, 15.2_
  - [x] 5.5 Write one Coalescer unit test per row of the §8.3 tables
    - One named test per row of the "common sequences" and rename tables; rows that state an earlier delivery use a preceding flushed Window; assert the exact Net_Change list
    - _Requirements: 26.2, 5.13, 7.2, 7.3, 7.4, 7.5_
  - [x] 5.6 Write Coalescer deadline unit tests with synthetic `Instant`s
    - `d = 100 ms`: no pending event → `None`, not due; one push at `t0` → due at `t0 + d`, not at `t0 + d − 1 ms`; pushes every `d / 2` → due at `t0 + 10d`; `Overflow`/`WatchedGone` at `t1` → due at `t1`; carry-over keeps `deadline()` `Some`
    - _Requirements: 26.8_
  - [x] 5.7 Write property test for state equivalence, with the shared model generator
    - **Property 1: State equivalence**
    - **Validates: Requirements 5.10, 5.12, 5.2, 5.3, 5.4, 5.5, 5.6, 6.3, 6.4, 6.5, 7.2, 7.3, 10.4**
    - Generator in the `coalesce.rs` test module: 0–16 initial names from a pool of 24; 0–64 valid model operations (create, write, remove, rename within, rename over existing, move out, move in); batches of 1–16 raw events with split rename halves allowed; gaps 0–2 × `max_latency`; debounce 10–2000 ms
    - One base `Instant`, offsets only, no sleeping; at least 100 cases; comment `Feature: engine-watch, Property 1: State equivalence`
    - _Requirements: 25.1, 25.2, 25.3, 25.5, 25.6_
  - [x] 5.8 Write property test for no lost change
    - **Property 2: No lost change**
    - **Validates: Requirements 5.11, 6.6**
  - [x] 5.9 Write property test for one event per name
    - **Property 3: One event per name**
    - **Validates: Requirements 5.1**
  - [x] 5.10 Write property test for real renames
    - **Property 4: Renames are real**
    - **Validates: Requirements 6.2, 6.8**
  - [x] 5.11 Write property test for overflow dominance
    - **Property 5: Overflow dominance**
    - **Validates: Requirements 4.9, 13.1, 13.2**
    - Two Window kinds: generated sequences with one `Overflow` at a generated position, and windows with no `Overflow` touching 4097–4160 distinct names
    - _Requirements: 25.8_
  - [x] 5.12 Write property test for bounded delay
    - **Property 6: Bounded delay**
    - **Validates: Requirements 4.6, 4.7, 4.8, 4.10, 6.7**
  - [x] 5.13 Write property test for pairing under interleaving
    - **Property 8: Pairing tolerates interleaving**
    - **Validates: Requirements 6.1, 6.9**

- [x] 6. Shared entry helper
  - [x] 6.1 Extract `entry_for_name` from `fill` in `crates/engine-fs-local/src/provider.rs`
    - `path = dir.join(name)`, `lstat(canonical_dir.join(name))`, `id = entry_id(provider, canonical_dir, name)`, `entry_from_meta`; `fill` calls it
    - Every existing `list` test passes with no change to its source
    - _Requirements: 9.3, 9.5, 9.6_

- [x] 7. Checkpoint: lint policy, SPI, Coalescer
  - Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` on Linux and report the actual results.
  - Ensure all tests pass, ask the user if questions arise.

- [x] 8. Watch thread, `LocalWatchStream`, and `LocalFs::watch`
  - [x] 8.1 Implement `LocalWatchStream` and `WatchShared` (`watch/mod.rs`)
    - `next()` reads the closed flag, then awaits the bounded `tokio::sync::mpsc` receiver; no platform call, no blocking wait, no join
    - First `close()` swaps the flag, calls `wake()` exactly once, and closes the receiver; later calls do nothing; `Drop` calls `close()`; `next()` after `close()` is `None` even with queued items
    - _Requirements: 17.1, 17.2, 17.3, 17.4, 17.9, 17.10, 18.2, 18.8_
  - [x] 8.2 Implement delivery (`watch/deliver.rs`)
    - `materialize`: one `lstat` per upsert and rename destination via `entry_for_name`; `NotFound` on an upsert → `Removed`; on a rename destination → `Removed` of the source; delete → `Removed` with no platform call; any other `lstat` error → the whole flush becomes one `RescanRequired { dir }`; `Rescan` → `RescanRequired { dir }`
    - Ids from the provider id, Canonical_Directory and native name; paths from the Watched_Directory in the caller's spelling; `Entry.hidden` from `PlatformMeta.hidden`; hidden entries handled like any other
    - `send_all` with `try_send` only: stop at the first full slot and report it; `try_send_rescan`
    - _Requirements: 8.1, 8.2, 8.4, 8.5, 8.6, 8.7, 8.8, 8.9, 8.10, 9.1, 9.2, 9.3, 9.4, 9.7, 9.8, 9.9, 11.1, 11.2, 12.5, 14.1, 14.2, 14.4_
  - [x] 8.3 Implement the `morph-watch` loop (`watch/pump.rs`)
    - `pump` wraps `run` in `catch_unwind`; on panic sends one `Internal` naming the directory with `try_send`; drops the Platform_Watch on this thread before the sender
    - `run`: check `stopped()` (closed flag or closed receiver) before and after each `next_events`; timeout = earliest of Coalescer deadline, next liveness probe, pending-rescan retry; never call `next_events` after `Err`
    - Validate every name with `is_single_name` before `push`; an invalid name yields one `Some(Err(Internal))`, is excluded, and the stream stays open
    - Liveness probe at most once per `watch_liveness_interval`: one `canonicalize` of the Watched_Directory and one `lstat` of the Canonical_Directory; mismatch or failure pushes `WatchedGone { Moved }`
    - Bounded queue: a full channel drops the rest of the flush and sets one pending rescan, retried at least once per debounce, placed before any later flush's events; a later flush is dropped whole while the rescan cannot be placed; never more than one pending
    - Gone: flush at once, deliver its events unless the flush is `[Rescan]` or a rescan is pending, then `deliver_final_rescan` (retry once per debounce for at most `max_latency`, sleep in slices of at most 50 ms, stop at once on `stopped()`), then exit
    - `next_events` `Err` → one `Some(Err(to_engine(err, "watch", dir)))` via `try_send`, discarded if full; open Window not flushed; exit
    - Only `std::time`; no `tokio::time`
    - _Requirements: 2.15, 4.14, 8.3, 8.11, 8.12, 13.8, 13.9, 14.3, 14.4, 14.5, 14.6, 14.7, 15.1, 15.2, 15.3, 15.4, 15.5, 15.8, 15.9, 15.10, 15.11, 16.1, 16.2, 16.3, 16.4, 16.5, 16.6, 17.5, 17.11, 18.3, 18.4_
  - [x] 8.4 Implement `LocalFs::watch` and `open_watch_blocking` and replace the provider test
    - Scope check, then `recursive: true` → `Unsupported("watch.recursive")`, both with zero platform calls; build `WatchTiming`; run the open steps in one `blocking` (`spawn_blocking`) call
    - `canonicalize` → `lstat` (not a directory → `NotDirectory`) → `PlatformFs::watch(canonical)`, each once and in that order; `Unsupported { operation }` passed through without the `watch: ` prefix; other errors through `to_engine(_, "watch", dir)`
    - Channel capacity `max(watch_queue_capacity, 1)`; spawn the thread named `morph-watch`; on spawn failure drop the Platform_Watch and return `Io { Other, "watch <dir>: cannot start the watch thread: <err>" }`
    - Replace `watch_on_an_own_path_is_unsupported_and_never_calls_the_platform` with `watch_without_platform_support_is_unsupported_watch` (a double that keeps the default `watch`; asserts `Unsupported` with operation exactly `watch`)
    - _Requirements: 2.8, 3.1, 3.2, 3.3, 3.4, 3.5, 3.6, 3.7, 3.8, 3.9, 3.10, 3.11, 3.12, 3.13, 3.14, 18.1, 24.7_
  - [x] 8.5 Write delivery unit tests with a scripted-`lstat` platform
    - Upsert + `NotFound` → one `Removed`; rename destination `NotFound` → one `Removed` of the source; delete → zero platform calls; `PermissionDenied` → exactly one `RescanRequired` for the whole flush; ids and paths follow `list`'s rule
    - _Requirements: 26.3, 8.5, 8.7, 8.8, 8.9_
  - [x] 8.6 Write open-path unit tests with `CountingPlatform`
    - `recursive: true` and a foreign path record zero operations; a file gives `NotDirectory` with no `PlatformOp::Watch`; `Unsupported("watch.network_filesystem")` passes through unprefixed; no runtime gives `Internal`; call order `canonicalize`, `lstat`, `watch`
    - _Requirements: 26.4, 3.12, 3.14_
  - [x] 8.7 Write the Watch_Stream close, drop and release tests (`crates/engine-fs-local/tests/watch_stream.rs`)
    - Fake wrapped in `GatedPlatform`: second `close()` does not panic and does not raise `watch_drops()` above 1; `next()` after `close()` is `None`; `close()` returns within 1 s while the thread is blocked in `next_events`; dropping a `WatchHandle` brings `watch_drops()` to 1 within 5 s; poll counters with a 5 s deadline, never a single check
    - Needs task 9.2
    - _Requirements: 26.9, 17.1, 17.2, 17.3, 17.4, 17.5, 17.11, 27.3, 27.8_
  - [x] 8.8 Write runtime and failure tests (`crates/engine-fs-local/tests/watch_runtime.rs`)
    - Runtime without `enable_time`: open, receive an event, `close()` without panic; dropping the runtime with a handle open completes within 5 s
    - A double whose `next_events` returns `Err` → one `Some(Err)` then `None`, and `watch_drops()` is already 1 when `None` arrives; full queue discards the error; a double whose `next_events` panics → one `Internal`, then `None`, other watches and `list` on the same Provider unaffected
    - Needs task 9.2
    - _Requirements: 16.1, 16.2, 16.3, 16.4, 16.5, 16.6, 18.5, 18.7, 18.8_
  - [x] 8.9 Write property test for identity agreement with `list` (`crates/engine-fs-local/tests/watch_properties.rs`)
    - **Property 9: Identity matches list**
    - **Validates: Requirements 7.1, 9.1, 9.2, 9.3, 9.4, 9.7, 9.8, 9.9**
    - Needs task 9.2; at least 100 cases; comment `Feature: engine-watch, Property 9: Identity matches list`
  - [x] 8.10 Write property test for the bounded queue
    - **Property 10: Bounded queue**
    - **Validates: Requirements 14.1, 14.2, 14.3, 14.6, 14.7**
  - [x] 8.11 Write property test for gone being final
    - **Property 12: Gone is final**
    - **Validates: Requirements 13.9, 15.1, 15.2, 15.8**

- [x] 9. Fake platform with a mutable tree and scripted changes
  - [x] 9.1 Define `FixtureChange` (`crates/engine-fs-local/src/testing/fixture.rs`)
    - Exactly `CreateFile { path, bytes, hidden }`, `CreateDir { path }`, `Write { path, bytes }`, `Remove { path }`, `Rename { from, to }` with relative `PathBuf`s; derives `Debug, Clone, PartialEq, Eq`; exported from `testing`
    - Defined here because `FakePlatform::apply` takes it; the rest of the fixture API follows in task 11
    - _Requirements: 22.1_
  - [x] 9.2 Make `FakePlatform` shared and mutable, implement its watch, and drop the old contract case
    - `FakePlatform { shared: Arc<FakeShared> }` with `RwLock<Tree>`, a list of open watch queues, and an `AtomicU64` key counter; locks recover from poisoning; enumeration stays in order of addition
    - `apply(&FixtureChange)`: change the tree and queue raw events per the §11.2 table (hidden flag on `CreateFile`; subtree removal; `WatchedGone { Deleted }`/`{ Moved }` to watches on or below a removed or moved directory; rename over an existing name queues no `Removed`; cross-directory rename sends `MovedFrom` and `MovedTo` to the respective watches; fresh key per rename); invalid parent/source/target → `Err`, no change, no event
    - `inject(dir, events)` without validation and without touching the tree; `open_watches()`; `FakePlatformBuilder::watch_queue_limit(n)` collapsing unread events to one `Overflow`
    - `FakeWatch` meets the `PlatformWatch` obligations, including returning within 50 ms when an event is queued or `wake()` is called
    - Module docs: clones share one tree that changes only through `apply`; remove "immutable once built"
    - Remove `watch_is_unsupported` from `cases.rs`, the `case!` registration, the module case table, and the case-list tests in `testing/contract.rs`, because the fake now supports watching and that case would fail
    - _Requirements: 13.7, 21.1, 21.2, 21.3, 21.4, 21.5, 21.6, 21.7, 21.8, 21.9, 21.10, 21.11, 21.12, 21.13, 21.14, 24.6_
  - [x] 9.3 Write FakePlatform unit tests
    - Shared state across clones, every `apply` row, `inject` order, `open_watches` after drop, poisoned-lock recovery, `watch_queue_limit`, rejected changes leave the tree and queues untouched, 50 ms wake
    - _Requirements: 21.1, 21.3, 21.4, 21.5, 21.6, 21.7, 21.8, 21.9, 21.11, 21.12, 21.13, 21.14, 13.7_
  - [x] 9.4 Write Provider integration tests on the fake (`crates/engine-fs-local/tests/watch_fake.rs`)
    - Create-then-remove yields nothing; rename over an existing target with and without an injected prior `Removed` (labels `Created`/`Modified`/`Renamed` as Requirement 7 states, one `lstat`, no `open_dir`); invalid injected name → one `Internal`, stream continues; injected `Overflow` → one `RescanRequired`, stream stays open; `Overflow` + `WatchedGone` → one final `RescanRequired` then `None`; slow consumer with a small queue; liveness probe counts and probe-detected move; final-rescan give-up after `max_latency`; subdirectory `Modified` delivered with `kind` directory
    - _Requirements: 5.13, 7.4, 7.5, 7.6, 8.11, 8.12, 12.5, 13.8, 13.9, 14.5, 14.6, 14.7, 15.2, 15.3, 15.4, 15.5, 15.9, 15.10_

- [x] 10. Checkpoint: watch pipeline on the fake
  - Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` on Linux and report the actual results.
  - Ensure all tests pass, ask the user if questions arise.

- [x] 11. Fixture mutation API and the `watch` capability
  - [x] 11.1 Add `FixtureFactory::apply`, `apply_on_disk`, `Capabilities.watch`, and `Need::Watch`
    - `apply` default returns `Err`, touches no disk, makes no platform call
    - `apply_on_disk(root, change)` with `std::fs`: create, create dir, replace content, remove file or tree, rename replacing a file; a hidden `CreateFile` needs a final component starting with `.` (otherwise `Err`, no file); on Windows set `FILE_ATTRIBUTE_HIDDEN` at creation with `OpenOptionsExt::attributes`; every error names the variant and path
    - `Capabilities.watch` (`all()` true, `none()`/`default()` false); `Need::Watch` in the runner; a skipped case is listed in `SuiteReport::skipped` with a reason naming `watch`, never in `passed`
    - The harness keeps the undecorated `FixtureEnv` for `factory.apply`
    - _Requirements: 22.2, 22.3, 22.4, 22.5, 22.9, 22.10, 22.12_
  - [x] 11.2 Update every factory and skip whitelist
    - Fake factories (`testing/contract.rs` doc example and test `Factory`, `tests/contract_fake.rs`, `testing/fixture.rs`) implement `apply` with `FakePlatform::apply` and report `watch: true`
    - `tests/support/std_platform.rs`: `watch: false`; `tests/contract_std.rs` accepts a skip of the ten `watch`-needing case names only when `watch` is false, and fails otherwise naming the case
    - Linux `tests/support/mod.rs`: `apply` via `apply_on_disk`, `watch: true`; `tests/contract.rs` fails on any skip of the twelve watch cases except `watch_denied_is_permission_denied` when `permission_denied` is false
    - Windows `tests/support/windows_fixture.rs`: `apply` via `apply_on_disk`, `watch: false` until task 15.2; `tests/contract.rs` `capability_is_absent` gains `"watch"`
    - _Requirements: 22.6, 22.7, 22.8, 22.11, 24.4_
  - [x] 11.3 Write `apply_on_disk` unit tests
    - Each variant on a temp dir; hidden file without a leading dot rejected and not created; missing parent and missing rename source return `Err` naming the variant and path
    - _Requirements: 22.3, 22.4, 22.12_

- [x] 12. Watch contract cases
  - [x] 12.1 Add harness support for watch cases (`testing/contract/support.rs`)
    - Wait helpers that stop at the first match or 5 s after the trigger, failing with ``contract case `<name>` failed`` plus the awaited item and the events received so far
    - Polling helper for counters with a 5 s deadline; an Apply_Rule model (map `EntryId` → `Entry`) that drops untargeted subdirectory `Modified` events; an absence collector that waits 5 s or until end of stream; comparisons sorted by native name
    - Every on-disk fixture lives in a fresh temporary directory removed at the end of the case, pass or fail (the factories' `FixtureEnv` guard already does this; new disk tests in 13.x and 15.x use the same guard or `tempfile`)
    - _Requirements: 24.9, 24.10, 27.1, 27.2, 27.3, 27.4, 27.5, 27.6, 27.7_
  - [x] 12.2 Write the open-path and change cases (`testing/contract/cases.rs`)
    - `watch_recursive_is_unsupported`, `watch_of_file_or_missing_path_fails`, `watch_denied_is_permission_denied`, `watch_reports_isolated_changes` (four sequential changes, each awaited), `watch_event_identity_matches_list`, `watch_merges_a_burst` (`debounce_ms: Some(1000)`, 50 writes, exactly one `Modified`)
    - Extend `foreign_provider_path_never_reaches_platform` to call `watch` with `recursive` false and true, assert `InvalidPath`, zero platform calls, `watches_opened() == 0`
    - No assertion requires or forbids a subdirectory `Modified`
    - _Requirements: 24.1, 3.1, 3.2, 3.3, 3.4, 3.5, 5.7, 5.8, 5.14, 9.1, 9.2, 9.8, 9.9, 10.4, 12.7, 24.8, 27.8_
  - [x] 12.3 Write the save, hidden, lifecycle and runtime cases (`testing/contract/cases.rs`)
    - `watch_atomic_save_upserts_target` (Apply_Rule on the pre-save listing equals the post-save listing in name, `id`, `kind`), `watch_reports_hidden_entries`, `watched_dir_removed_ends_stream`, `watched_dir_renamed_ends_stream` (`RescanRequired` then `None` within 5 s), `watch_close_releases_the_platform_watch` (`close()` twice, `next()` is `None`, `watches_opened() == 1`, `watch_drops()` reaches and stays 1), `watch_does_not_block_the_runtime` (a `list` completes while `next()` is pending, then the pending `next()` receives a later change)
    - _Requirements: 24.1, 7.7, 10.4, 11.6, 15.1, 15.7, 17.2, 17.3, 17.6, 18.6, 18.9_
  - [x] 12.4 Register the twelve cases (`testing/contract.rs`)
    - `ALL` holds 30 names in run order; `NEEDS_CAPABILITY` holds the 5 existing plus 10 watch names; every watch case except the first two needs `watch`, and `watch_denied_is_permission_denied` also needs `permission_denied`; update the module case table and the case-list tests
    - Execute after task 13.2 (the dependency graph does this), so the Linux contract test does not see watch cases while `LinuxPlatform` still returns `Unsupported`
    - _Requirements: 24.1, 24.2, 24.6_
  - [x] 12.5 Assert the full suite on the fake (`tests/contract_fake.rs`)
    - Zero skipped cases with `Capabilities::all()`; every registered case passed, including the twelve watch cases
    - _Requirements: 24.3_

- [x] 13. Linux backend on `rustix`
  - [x] 13.1 Add the pure mount lookup helper (`engine-platform-linux/src/roots.rs`)
    - `pub(crate)` function taking mountinfo text and a directory, no I/O, reusing `parse_line` and `decode_mount_escapes`; longest whole-component prefix wins; unparseable lines skipped; returns whether the type is in `NETWORK_FS`
    - _Requirements: 19.7, 19.8, 19.13_
  - [x] 13.2 Implement `LinuxWatch` and `LinuxPlatform::watch` (`engine-platform-linux/src/watch.rs`, `platform.rs`)
    - Read `/proc/self/mountinfo`; a network filesystem returns `Unsupported("watch.network_filesystem")` before any fd is created; unreadable mountinfo does not block
    - New inotify instance and eventfd per call (`CLOEXEC | NONBLOCK`); exact mask of Requirement 12.1; `LinuxPlatform` stays a stateless unit struct
    - `next_events`: `poll` on both fds with the timeout; reset the eventfd after it fires; translate records per the §5.4 table (named records → one event each, nameless non-self records dropped, `IN_Q_OVERFLOW` → `Overflow`, self records → `WatchedGone`, `IN_IGNORED` → `Revoked` only without a prior cause); names from raw bytes up to the first NUL; keep a backlog for `max`; `EINTR`/`EAGAIN` mean no event
    - Errno mapping before `from_io`: `ENOSPC` names `fs.inotify.max_user_watches`, `EMFILE`/`ENFILE` name `fs.inotify.max_user_instances` and the open-file limit, all `Io { Other }`; `EACCES` → `PermissionDenied`
    - `EventFdWaker::wake` writes 1 and ignores every error; no `unsafe`, no `notify`, no fd or `rustix` type in a public item; update the crate's object-safety or statelessness tests if they list SPI methods
    - _Requirements: 12.1, 19.1, 19.2, 19.3, 19.4, 19.5, 19.6, 19.7, 19.8, 19.9, 19.10, 19.11, 19.12, 19.14, 19.15, 19.16, 2.9, 2.10, 2.11, 2.14, 2.19, 2.21, 2.22, 2.23, 28.7_
  - [x] 13.3 Write the mountinfo helper test
    - Network type detected only for the longest whole-component prefix; a local mount nested under a network mount; `/mnt/nfs` versus `/mnt/nfsdata`; a mount point with an escaped space
    - _Requirements: 26.6, 19.7, 19.13_
  - [x] 13.4 Write property test for watch error mapping totality (`engine-platform-linux/src/watch.rs`)
    - **Property 11: Watch error mapping totality**
    - **Validates: Requirements 19.9, 19.10, 19.11, 19.16, 25.4, 25.7**
    - Any `i32` errno for both the init and the add-watch mapping; explicit `ENOSPC`, `EMFILE`, `ENFILE` checks that the result is `Io` of kind `Other`, never `DiskFull`; at least 100 cases
  - [x] 13.5 Write Linux watch tests (`engine-platform-linux/tests/linux_watch.rs`)
    - SPI level: 17 000 files without reading → `Overflow` within 5 s; renaming and removing the watched dir → `WatchedGone { Moved }` / `{ Deleted }` last in the vector; `wake()` returns a blocked `next_events` within 50 ms; non-UTF-8 names round-trip
    - Provider level: reading a file and calling `list`/`stat` produce no event within 5 s; renaming `a` to `.a` gives one `Renamed` with `new_entry.hidden`; non-UTF-8 event paths match `list`
    - _Requirements: 26.5, 26.6, 2.14, 13.3, 19.5, 19.6, 9.7, 11.7, 12.4, 12.8_
  - [x] 13.6 Write the resource test `engine-platform-linux/tests/watch_resources.rs`
    - One `#[test]` in its own binary: baseline counts of `anon_inode:inotify` links in `/proc/self/fd` and `morph-watch` entries in `/proc/self/task/*/comm`; open three watches through the Provider, assert baseline + 3 for both; close all three; poll up to 5 s for both counts to return to baseline
    - _Requirements: 17.7, 27.3_

- [x] 14. Checkpoint: Linux backend and contract suite
  - Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` on Linux and report the actual results, including that the Linux contract test ran all twelve watch cases.
  - Ensure all tests pass, ask the user if questions arise.

- [x] 15. Windows backend on `notify` 9.0
  - [x] 15.1 Implement `WindowsWatch` and `WindowsPlatform::watch` (`engine-platform-windows/src/watch.rs`, `platform.rs`)
    - One `ReadDirectoryChangesWatcher` per call on the Canonical_Directory: `RecursiveMode::NonRecursive`, `EventKindMask::CORE`, `follow_symlinks(false)`, extended information off, no last-access filter
    - Handler only `try_send`s into a `sync_channel(4096)`; a full channel sets `overflowed`, reported as one `Overflow` per full episode
    - A pure mapping function applied top to bottom (`design.md` §5.5): `need_rescan()` → `Overflow`; `Access` and non-rescan `Other` dropped; `Remove` of the watched dir → `WatchedGone { Deleted }`; foreign parent → `Overflow`; `Create`, `Remove`, `Name(From)` (fresh key, remembered), `Name(To)` (remembered or fresh key, then forgotten), other `Modify`; any non-`To` event forgets the key; names as `OsString` without lossy conversion
    - Raw OS error 1 → `Unsupported("watch.filesystem")`; other errors through the crate's `platform_error`; both from `watch()` while opening and from `next_events` afterwards; a failed open holds nothing
    - `ChannelWaker::wake` `try_send`s `Msg::Wake` and ignores full or disconnected; no `unsafe` outside `volumes.rs`; no `notify` type in a public item; confirm with `make check-windows` and the windows-gnu clippy command locally
    - _Requirements: 12.2, 12.3, 12.6, 13.4, 13.5, 13.6, 20.1, 20.2, 20.3, 20.4, 20.5, 20.6, 20.7, 20.8, 20.9, 20.10, 20.11, 28.7_
  - [x] 15.2 Report the `watch` capability for the Windows disk factory
    - `tests/support/windows_fixture.rs`: `watch: true`
    - _Requirements: 22.7, 24.5_
  - [x] 15.3 Write `notify` mapping unit tests (`engine-platform-windows/src/watch.rs`)
    - Every row of the mapping list in Requirement 26.10, including the foreign-parent `Overflow` and the raw error 1 mapping
    - _Requirements: 26.10, 12.6, 13.4, 13.6, 20.3, 20.4, 20.5, 20.6, 20.9_
  - [x] 15.4 Write the Windows checklist tests (`engine-platform-windows/tests/watch.rs`)
    - Share mode: in fresh fixtures, rename and delete the watched dir and its parent while watching; each succeeds and the stream yields `RescanRequired` then `None` within 5 s (V1, V2, V3)
    - Exploratory, logged with `eprintln!` and not asserted: subdirectory `Modified` (V4), a 200-rename loop checking pairing (V5), raw events for rename over an existing file (V6), forced overflow with an unread adapter (V7), a mixed-case name compared with `list` (V8)
    - Kept required because task 16.2 needs their output to answer the checklist
    - _Requirements: 26.7, 29.5_
  - [x] 15.5 Write the hidden-attribute test (`engine-platform-windows/tests/watch.rs`)
    - `attrib +h` on an existing file through `std::process::Command` yields exactly one `Modified` with `Entry.hidden` true within 5 s
    - _Requirements: 26.10, 11.4_

- [x] 16. Windows verification through the VM harness and the V1–V10 checklist
  - [x] 16.1 Run the Windows tests in the existing VM
    - Read `docs/references/windows-test-environment.md` first; do not re-provision, boot the golden image, use `--fresh` without reason, or add Windows CI
    - `vm.sh test` packs `HEAD` into a git bundle, so uncommitted work is not tested: ask the user before creating any commit
    - Run `./tests/vm/windows/vm.sh test -p engine-platform-windows` and `-p engine-fs-local` while iterating; fix failures in the tree, not in the VM; report the observed per-target summaries; `vm.sh down` when finished
    - _Requirements: 24.5, 29.4_
  - [x] 16.2 Record V1–V10 in `design.md` §17 and apply any design impact
    - For each item: the observed answer, the commit, and the command or test that produced it; no item left blank
    - Where an answer differs from the assumption, make the change named in the "Design impact" column in `design.md`, in every affected requirement, and in the code and tests, then rerun the affected Linux and VM tests
    - _Requirements: 29.5, 29.8_

- [x] 17. Documentation
  - [x] 17.1 Update `docs/specs/engine.md`
    - §4.6: the Apply_Rule (upsert, delete, rename order, rescan), state plus presentation hint, open before list, every `RescanRequired` cause and which ones end the stream
    - §5.3: debounce defaults and clamp, `Max_Latency`, `recursive: true` → `Unsupported("watch.recursive")`, hidden entries delivered with `Entry.hidden` and the hiding-consumer rule; remove the "Until change notifications are implemented…" sentence, keep the recursive `Unsupported` statement
    - §5.4: the three `None` cases, invalid-name `Internal` keeps the stream open, `close()`/drop return within 100 ms, release within 5 s
    - §6 E-FS-011 status; §7.1 and §7.2 backend statements; §9.2 fixture names `FixtureChange` + `FixtureFactory::apply`; §10 E6 `(done)`; §11 rows D9 onward (backends, state updates, non-recursive, debounce defaults) with D1–D8 unchanged; §12 remove the recursive question and correct the capability-discovery claim (D21), `Cancelled` sentence unchanged
    - _Requirements: 10.1, 10.2, 10.3, 10.5, 10.6, 10.7, 11.5, 30.1, 30.2, 30.3, 30.4, 30.5, 30.6, 30.7, 30.8, 30.9, 30.10, 30.11, 30.12, 30.13_
  - [x] 17.2 Update `.kiro/steering/tech.md`
    - Watching row, Choice cell only: `rustix` 1.1 inotify on Linux, `notify` 9.0 (RDCW backend) on Windows; Layer and Notes cells unchanged
    - The Environment facts CI clause and the Testing expectations CI bullet: CI runs on Linux only; Windows is verified through `tests/vm/windows/vm.sh`
    - No other line of `tech.md`, including front matter, and no other steering file changes
    - _Requirements: 31.1, 31.2, 31.3, 31.4, 31.5, 31.6_
  - [x] 17.3 Add superseded markers to the engine-fs-local spec
    - `requirements.md`: a marker on the line after the Introduction's out-of-scope sentence (only "change notification (E6)" superseded) and on the line below "### Requirement 15: Watch placeholder"; Requirement 3 untouched
    - `design.md`: the two bullets, the line below "### `watch(path, options)`", and the last cell of the rows `watch_is_unsupported`, "12 Watch", "21 | Watch SPI hook", "22 | tokio features"
    - Original text kept word for word; deleting the markers restores each file byte for byte; `tasks.md` and the plugin-runtime, engine-platform-linux and engine-platform-windows specs unchanged
    - _Requirements: 32.1, 32.2, 32.3, 32.4, 32.5, 32.6, 32.7, 32.8_
  - [x] 17.4 Update crate docs
    - `engine-fs-local/src/lib.rs`: replace "Watching (planned for E6)" with the shipped pipeline; add the `PlatformWatch` obligations; name `PlatformWatch` beside `DirCursor` in the no-escaping-handles obligation and state that raw events are plain data; extend "The SPI is synchronous" for the `morph-watch` thread; list `FixtureChange` and `apply_on_disk` under `testing`; state the ancestor-rename limitation of the liveness probe
    - `engine-fs-local/src/provider.rs`: module doc and the `LocalFs::watch` doc comment
    - `engine-platform-linux/src/lib.rs`: six SPI methods, `watch` row, `rustix` dependency, still no `unsafe`
    - `engine-platform-windows/src/lib.rs`: six operations; `unsafe` only in `volumes`, watching's `unsafe` lives in `notify`
    - `engine-core/src/vfs/mod.rs`: `WatchStream::close` does not block and release may finish shortly after; `WatchHandle::next` names the three `None` cases; doc comments only
    - _Requirements: 2.26, 15.6, 17.8, 28.6, 33.1, 33.2, 33.4, 33.5, 33.6, 33.7, 33.8, 33.9_

- [x] 18. Final verification
  - [x] 18.1 Run the Linux gates on the commit to be described as done
    - Ask the user before committing; with no uncommitted changes to tracked files, run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and report exit statuses and passed/failed/ignored counts
    - `cargo tree -e normal` for `engine-core`, `engine-fs-local`, `engine-platform-linux` on `x86_64-unknown-linux-gnu`: no `notify`; no `rustix` or platform crate under `engine-core` or `engine-fs-local`
    - Confirm with `git diff` against the starting commit: `crates/engine-core/src/` changes are doc comments only and `WatchOptions` still has exactly `recursive` and `debounce_ms`; `bitbucket-pipelines.yml` and `.github/workflows/` unchanged; only the allowed lines of `tech.md` and the engine-fs-local spec changed; the Policy_Test passes with `APPROVED` holding only `volumes.rs`
    - _Requirements: 1.16, 11.3, 28.6, 28.10, 29.1, 29.3, 29.6, 31.6, 32.4, 32.7_
  - [x] 18.2 Run the full Windows suite in the VM on the same commit
    - `./tests/vm/windows/vm.sh test` without `-p`; report the exit status and per-target summary; a `-p` run does not count
    - If any command of 18.1 or 18.2 fails or was not run on that commit, do not describe the change as done; name each failing command and test
    - _Requirements: 29.2, 29.4, 29.7_

## Notes

- Tasks marked `*` are optional test-only sub-tasks. The Policy_Test (1.2),
  `decorators_forward_watch` (4.3), the close/drop tests (8.7), the contract
  cases (12.x), the resource test (13.6), and the Windows checklist tests (15.4)
  are required.
- Several tests need code from a later task (noted as "Needs task …"); the
  dependency graph schedules them after that code.
- Task 12.4 registers the watch cases only after 13.2, because the Linux
  contract test refuses watch-case skips and the Linux factory reports
  `watch: true` from task 11.2. Run the tasks in graph order, not list order,
  for 12.4 and 13.x.
- The Windows disk factory reports `watch: false` until 15.2, so VM runs before
  then skip watch cases with a recorded reason.
- `vm.sh test` tests `HEAD`, not the working tree. Every VM run therefore needs
  a commit, and every commit needs the user's approval first.
- Report every command result as observed. Windows is verified only through
  `./tests/vm/windows/vm.sh`; no task adds a Windows CI job.

## Task Dependency Graph

```json
{
  "waves": [
    { "id": 0, "tasks": ["1.1"] },
    { "id": 1, "tasks": ["1.2"] },
    { "id": 2, "tasks": ["1.3"] },
    { "id": 3, "tasks": ["2.1"] },
    { "id": 4, "tasks": ["3.1"] },
    { "id": 5, "tasks": ["3.2", "4.1", "5.1"] },
    { "id": 6, "tasks": ["4.2", "5.2", "5.4", "6.1"] },
    { "id": 7, "tasks": ["5.3", "5.5", "8.1"] },
    { "id": 8, "tasks": ["5.6", "8.2"] },
    { "id": 9, "tasks": ["5.7", "8.3"] },
    { "id": 10, "tasks": ["5.8", "8.4"] },
    { "id": 11, "tasks": ["5.9", "8.5", "8.6", "9.1"] },
    { "id": 12, "tasks": ["5.10", "9.2"] },
    { "id": 13, "tasks": ["5.11", "9.3", "4.3", "8.7", "11.1"] },
    { "id": 14, "tasks": ["5.12", "8.8", "9.4", "11.2", "13.1"] },
    { "id": 15, "tasks": ["5.13", "8.9", "11.3", "13.2"] },
    { "id": 16, "tasks": ["8.10", "12.1", "13.3", "13.4"] },
    { "id": 17, "tasks": ["8.11", "12.2", "13.5", "13.6"] },
    { "id": 18, "tasks": ["12.3", "15.1"] },
    { "id": 19, "tasks": ["12.4", "15.3"] },
    { "id": 20, "tasks": ["12.5", "15.2", "15.4"] },
    { "id": 21, "tasks": ["15.5"] },
    { "id": 22, "tasks": ["16.1"] },
    { "id": 23, "tasks": ["16.2"] },
    { "id": 24, "tasks": ["17.1", "17.2", "17.3", "17.4"] },
    { "id": 25, "tasks": ["18.1"] },
    { "id": 26, "tasks": ["18.2"] }
  ]
}
```
