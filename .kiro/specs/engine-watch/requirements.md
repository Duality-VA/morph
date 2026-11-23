# Requirements Document

Feature: engine-watch (slice E6, Jira MOR-15)

## Introduction

Today `LocalFs::watch` checks the path's provider and then returns
`EngineError::Unsupported("watch")`. This feature makes it return a working
`WatchHandle` that produces `engine_core::ChangeEvent`s on Linux and Windows, so
a view can refresh a folder without polling.

The story's summary, quoted: "This story makes `Vfs::watch` produce real
`ChangeEvent`s from `LocalFs` on Linux and Windows. The UI and plugins can then
refresh a folder without polling." Several story acceptance criteria cannot be
met as written; `design.md` §2.1 rewords them (labelled S1 to S13), and these
requirements use the reworded form. A criterion that implements a story
criterion names it in brackets, for example "(story S3)".

These requirements are derived from the approved `design.md`. Decisions marked
"⚑ confirm" in `design.md` §16 (D1, D2, D3, D4, D5, D9, D14, D15, D16, D17,
D21) are still awaiting the maintainer's confirmation. These requirements use
the design's recommended value for each of them. If a decision changes, the
requirements that cite it change with it.

The `engine-core` public API is unchanged; its source changes are documentation
only.

Out of scope: live refresh in the UI or plugins (plugin-runtime task 19);
exposing watch through the Lua plugin API; non-local or remote providers;
recursive watching beyond returning `Unsupported`; capability discovery through a
`capabilities()` method (D21); the cancellation, long-path and large-directory
hardening of the E7 story (MOR-16); Windows CI.

## Glossary

- **EFL**: the `engine-fs-local` crate.
- **Platform**: any implementation of the `PlatformFs` trait.
- **Linux_Platform**: `LinuxPlatform` in `engine-platform-linux`.
- **Windows_Platform**: `WindowsPlatform` in `engine-platform-windows`.
- **Fake_Platform**: `FakePlatform` in the EFL `testing` feature.
- **Provider**: a `LocalFs<P>` value, which implements `engine_core::Vfs`.
- **Platform_Watch**: a value implementing the `PlatformWatch` trait: one live, non-recursive OS watch on one directory.
- **Watch_Waker**: a value implementing the `WatchWaker` trait, which unblocks a waiting `PlatformWatch::next_events` from another thread.
- **Raw_Event**: a `RawWatchEvent` value: one OS notice translated to plain data.
- **Watched_Directory**: the `VfsPath` passed to `Vfs::watch`, in the caller's spelling.
- **Canonical_Directory**: the result of `PlatformFs::canonicalize` applied to the Watched_Directory when the watch opens.
- **Watch_Thread**: the dedicated `std::thread` named `morph-watch` that EFL starts for each open watch.
- **Watch_Stream**: `LocalWatchStream`, the EFL type behind a `WatchHandle` returned by the Provider.
- **Consumer**: the code that calls `WatchHandle::next` and `close`.
- **Coalescer**: the pure, clock-free EFL component that collects Raw_Events into Windows and merges them.
- **Window**: the set of Raw_Events collected between two flushes of the Coalescer.
- **Flush**: closing a Window and producing its net changes.
- **Net_Change**: one merged result of a Flush: an upsert (labelled created or modified), a delete, a rename, or a rescan.
- **Effective_Debounce**: the debounce a watch uses: `WatchOptions::debounce_ms` (or `watch_debounce_default` when absent), clamped to the range 10 ms through `watch_debounce_max`.
- **Max_Latency**: ten times the Effective_Debounce.
- **Pair_Grace**: a duration equal to the Effective_Debounce, during which an unpaired rename half may wait for its partner.
- **Window_Name_Cap**: 4096 distinct names in one Window.
- **Apply_Rule**: the rule of `design.md` §6.1 by which a Consumer applies events to a map from `EntryId` to `Entry`: upsert on `Created`, `Modified` and `Renamed.new_entry`; delete on `Removed` and `Renamed.old_id`; re-list on `RescanRequired`.
- **Isolated_Change**: a create, modify, remove or rename with no other change to the same names within one Effective_Debounce.
- **Liveness_Probe**: the Watch_Thread's periodic check that the Watched_Directory still canonicalises to the Canonical_Directory and is still a directory.
- **Queue_Capacity**: the configured `watch_queue_capacity`, raised to at least 1.
- **Contract_Suite**: the `run_contract_suite` function in the EFL `testing` feature.
- **Fixture_Change**: a `FixtureChange` value describing one change to a materialised fixture.
- **VM_Harness**: the existing Windows virtual-machine test harness, run as `./tests/vm/windows/vm.sh test`.
- **Policy_Test**: the test `crates/engine-core/tests/unsafe_policy.rs`.
- **Approved_Unsafe_List**: the list of source files allowed to relax the `unsafe_code` lint; today exactly `crates/engine-platform-windows/src/volumes.rs`.

## Requirements

### Requirement 1: Unsafe-code lint policy

**User Story:** As the maintainer, I want the rule on `unsafe` code enforced by the compiler and by a test, so that no crate can quietly start using `unsafe` and every existing `unsafe` block stays documented.

#### Acceptance Criteria

1. THE root `Cargo.toml` SHALL contain a `[workspace.lints.rust]` table with the entry `unsafe_code = "deny"`.
2. THE root `Cargo.toml` SHALL contain a `[workspace.lints.clippy]` table with the entry `undocumented_unsafe_blocks = "deny"`.
3. THE manifest of each of the seven workspace members (`app`, `engine-core`, `engine-fs-local`, `engine-platform-linux`, `engine-platform-windows`, `plugin-host`, `view-host`) SHALL contain a `[lints]` table with the entry `workspace = true`.
4. THE crate roots of `engine-core`, `engine-fs-local`, and `engine-platform-linux` SHALL each keep the crate-level attribute `#![forbid(unsafe_code)]`.
5. THE crate root of `engine-platform-windows` SHALL keep the crate-level attribute `#![deny(unsafe_code)]`.
6. THE crate `engine-platform-windows` SHALL relax the `unsafe_code` lint in exactly one file, `src/volumes.rs`, and in no other file.
7. THE lint change of criteria 1 to 3 SHALL be task 1 in the engine-watch task list and SHALL be completed before any file of the EFL watch module or any Platform `watch` implementation is added.
8. THE Policy_Test SHALL be the file `crates/engine-core/tests/unsafe_policy.rs` and SHALL scan every `.rs` file under the repository's `crates/` directory, locating the repository root from the `engine-core` manifest directory.
9. THE Policy_Test SHALL compare file paths with the Approved_Unsafe_List by relative path components rather than by separator characters, so that the same files are approved on Linux and on Windows.
10. IF a scanned file outside the Approved_Unsafe_List contains, after all whitespace is removed, `allow(unsafe_code`, `expect(unsafe_code`, `warn(unsafe_code`, `,unsafe_code` (the lint named as a later item of a lint attribute), or `allow(clippy::undocumented_unsafe_blocks`, THEN THE Policy_Test SHALL fail with a message naming that file and the matched pattern.
11. IF the root `Cargo.toml` lacks either lint table of criteria 1 and 2, or either table lacks its `deny` entry, THEN THE Policy_Test SHALL fail with a message naming the missing table or entry.
12. IF any member manifest lacks a `[lints]` table with `workspace = true`, THEN THE Policy_Test SHALL fail with a message naming that manifest.
13. IF the Policy_Test finds zero `.rs` files under `crates/`, or cannot read the root `Cargo.toml` or a member manifest, THEN THE Policy_Test SHALL fail rather than pass.
14. THE Policy_Test SHALL build each search pattern with `concat!`, so that the Policy_Test file does not match its own patterns.
15. THE Policy_Test SHALL be written in portable Rust, SHALL add no dependency or dev-dependency to any manifest, and SHALL run as part of `cargo test --workspace` on Linux and on Windows.
16. THE feature SHALL add no new `unsafe` block to any workspace crate, and on completion THE Approved_Unsafe_List SHALL contain exactly one entry, `crates/engine-platform-windows/src/volumes.rs`.
17. IF a later change finds no safe alternative to `unsafe` code, THEN that change SHALL add the affected file to the Approved_Unsafe_List and SHALL place a `// SAFETY:` comment directly above every `unsafe` block in that file.
18. THE three `unsafe` blocks in `crates/engine-platform-windows/src/volumes.rs` (the calls to `GetLogicalDrives`, `GetDriveTypeW`, and `GetVolumeInformationW`) SHALL each carry a `// SAFETY:` comment, so that `cargo clippy -p engine-platform-windows --target x86_64-pc-windows-gnu -- -D warnings` reports no `undocumented_unsafe_blocks` diagnostic.

### Requirement 2: Watch SPI and raw event model

**User Story:** As a platform crate author, I want a small synchronous watch interface that returns plain data, so that I can add watching to a platform without learning async, timing, merging, or identity rules.

#### Acceptance Criteria

1. THE EFL SHALL add to `PlatformFs` the method `watch(&self, dir: &Path) -> PlatformResult<Box<dyn PlatformWatch>>`, and `PlatformFs` SHALL remain usable as a trait object (`dyn PlatformFs`) after the addition.
2. WHERE a Platform does not override `PlatformFs::watch`, THE default body SHALL return `PlatformError::Unsupported { operation: "watch" }` for every `dir` without accessing the filesystem, so that the Platform compiles with no source change.
3. THE EFL SHALL expose a public `PlatformWatch` trait, bounded by `Send`, with exactly the methods `next_events(&mut self, max: usize, timeout: Option<Duration>) -> PlatformResult<Vec<RawWatchEvent>>` and `waker(&self) -> Arc<dyn WatchWaker>`.
4. THE EFL SHALL expose a public `WatchWaker` trait, bounded by `Send + Sync`, with exactly the method `wake(&self)`.
5. THE EFL SHALL expose `RawWatchEvent` with exactly the variants `Created { name }`, `Modified { name }`, `Removed { name }`, `MovedFrom { name, key }`, `MovedTo { name, key }`, `Overflow`, and `WatchedGone { reason }`, where `name` is an `OsString`, `key` is a `RenameKey`, and `reason` is a `GoneReason`.
6. THE EFL SHALL expose `RenameKey(u64)`, whose only defined meaning is equality between the two halves of one rename, and `GoneReason` with exactly the variants `Deleted`, `Moved`, `Unmounted`, and `Revoked`.
7. THE types `RawWatchEvent`, `RenameKey`, and `GoneReason` SHALL implement `Debug`, `Clone`, `PartialEq`, and `Eq`, and SHALL contain no OS handle, file descriptor, or third-party type.
8. WHEN the Provider calls `PlatformFs::watch`, THE Provider SHALL pass the Canonical_Directory, an absolute path that `lstat` reported as a directory.
9. WHEN `next_events` is called with a given `max`, THE Platform_Watch SHALL return a vector of at most `max` events.
10. IF more events are pending than `max`, THEN THE Platform_Watch SHALL keep the surplus events, in arrival order, and return them from later `next_events` calls instead of discarding them.
11. WHEN `next_events` is called while at least one event is pending, THE Platform_Watch SHALL return a non-empty vector without waiting for `timeout` to elapse.
12. WHEN `timeout` is `Some(d)` and `d` elapses with no event pending and no `wake()` call, THE Platform_Watch SHALL return `Ok` with an empty vector.
13. WHILE `timeout` is `None`, THE Platform_Watch SHALL block in `next_events` until an event is pending or `wake()` is called.
14. WHEN `wake()` is called while `next_events` is blocked, THE Platform_Watch SHALL return from `next_events` within 50 ms, with `Ok` holding an empty vector if no event is pending.
15. IF `next_events` returns `Err`, THEN THE Watch_Thread SHALL treat that watch as failed, make no further `next_events` call on it, and drop it.
16. THE Platform_Watch SHALL report every entry name in `Created`, `Modified`, `Removed`, `MovedFrom`, and `MovedTo` as one normal path component in native form: non-empty, without a path separator, root, or drive prefix, not `.` or `..`, and holding the on-disk name without lossy conversion.
17. WHEN the OS reports a notice about the Watched_Directory itself, THE Platform_Watch SHALL report it only as `WatchedGone`, or not report it.
18. IF the OS loses notices, THEN THE Platform_Watch SHALL report `Overflow` rather than omit the loss.
19. WHEN the Platform_Watch returns `WatchedGone`, THE `WatchedGone` SHALL be the last event in that vector, and every later `next_events` call SHALL return `Ok` with an empty vector or `Err`.
20. THE Platform_Watch SHALL NOT report access-only notices: read, open, close without write, and last-access time changes.
21. THE Platform_Watch SHALL NOT panic in `next_events`, `waker`, or drop, for any input or OS reply.
22. WHEN a Platform_Watch is dropped, THE Platform_Watch SHALL release every OS resource it holds within 5 s.
23. WHEN `wake()` is called, THE Watch_Waker SHALL return without blocking.
24. WHEN `wake()` is called repeatedly, including after the Platform_Watch has been dropped, THE Watch_Waker SHALL not panic, and SHALL cause no event to be reported.
25. WHEN `waker()` is called more than once on one Platform_Watch, THE returned values SHALL each wake that same Platform_Watch.
26. THE EFL documentation of `PlatformWatch` and the EFL crate-level list of `PlatformFs` obligations SHALL state the obligations of criteria 9 to 14 and 16 to 24, including that an empty vector from `next_events` means "timed out or woken" and that `Err` is fatal for that watch.

### Requirement 3: Opening a watch

**User Story:** As a view, I want `watch` to accept exactly the directories `list` accepts and to fail with the same typed errors, so that I can open a watch with the path I am about to list.

#### Acceptance Criteria

1. IF `watch` receives a path whose provider differs from the Provider id, THEN THE Provider SHALL return `EngineError::InvalidPath` through the existing scope check, with zero Platform calls, whatever the value of `recursive`.
2. IF `watch` receives a path that passes the scope check and `recursive: true`, THEN THE Provider SHALL return `EngineError::Unsupported` with operation `watch.recursive`, with zero Platform calls (story S6).
3. IF the Watched_Directory does not exist, including a symlink whose target does not exist, THEN THE Provider SHALL return `EngineError::NotFound` carrying the Watched_Directory in the caller's spelling, without calling `PlatformFs::watch`.
4. IF the Watched_Directory is a file, or a symlink whose target is a file, THEN THE Provider SHALL return `EngineError::NotDirectory` carrying the Watched_Directory in the caller's spelling, without calling `PlatformFs::watch`.
5. IF the Watched_Directory is a directory the process may not read, so that `canonicalize`, `lstat`, or `PlatformFs::watch` reports permission denied, THEN THE Provider SHALL return `EngineError::PermissionDenied` carrying the Watched_Directory in the caller's spelling.
6. WHEN `watch` targets a symlink whose target is a directory, THE Provider SHALL pass the Canonical_Directory of the target to `PlatformFs::watch`, as `list` does, and SHALL return `Ok`.
7. IF `PlatformFs::watch` returns `PlatformError::Unsupported { operation }`, THEN THE Provider SHALL return `EngineError::Unsupported` with exactly that operation (for example `watch`, `watch.network_filesystem`, or `watch.filesystem`), without a `watch: ` prefix.
8. IF `PlatformFs::watch` returns an error other than `Unsupported` or permission denied, THEN THE Provider SHALL map it with the existing error mapping using operation `watch` and the Watched_Directory in the caller's spelling.
9. IF the Watch_Thread cannot be started, THEN THE Provider SHALL drop the Platform_Watch before returning and SHALL return `EngineError::Io` of kind `Other` with message `watch <dir>: cannot start the watch thread: <error>`, where `<dir>` is the Watched_Directory and `<error>` is the thread-start error.
10. WHEN `watch` returns `Ok`, THE Provider SHALL have called `PlatformFs::watch` exactly once and started exactly one Watch_Thread for that handle.
11. WHEN `watch` returns `Err`, THE Provider SHALL leave zero open Platform_Watches and zero running Watch_Threads from that call at the moment `watch` returns.
12. IF no tokio runtime is current when `watch` is awaited for a path that passes the scope check with `recursive: false`, THEN THE Provider SHALL return `EngineError::Internal` without panicking and without calling the Platform.
13. WHERE a Platform keeps the default `PlatformFs::watch`, THE Provider SHALL return `EngineError::Unsupported` with operation `watch` for an existing directory in scope opened with `recursive: false`.
14. WHEN `watch` receives an existing, readable directory in scope with `recursive: false`, THE Provider SHALL call `canonicalize` on the Watched_Directory, then `lstat` on the Canonical_Directory, then `PlatformFs::watch` with the Canonical_Directory, each exactly once and in that order, and SHALL return `Ok(WatchHandle)`.

### Requirement 4: Debounce timing

**User Story:** As a view, I want bursts of notices collapsed after a short quiet period, with a hard limit on delay, so that an editor save yields one event and a file written continuously still yields events.

#### Acceptance Criteria

1. THE EFL SHALL add to `LocalFsConfig` the fields `watch_debounce_default` (a duration, default 100 ms), `watch_debounce_max` (a duration, default 2 s), `watch_queue_capacity` (a count, default 256), and `watch_liveness_interval` (a duration, default 2 s), and `LocalFsConfig::default()` SHALL return those defaults.
2. WHEN `watch` is called with `debounce_ms` set to `None`, THE Provider SHALL use `watch_debounce_default`, clamped to the range 10 ms through the upper bound (the larger of `watch_debounce_max` and 10 ms), as the Effective_Debounce for the whole life of that watch.
3. WHEN `watch` is called with `debounce_ms` set to `Some(n)` where `n` is below 10, including `Some(0)`, THE Provider SHALL use 10 ms as the Effective_Debounce.
4. WHEN `watch` is called with `debounce_ms` set to `Some(n)` where `n` ms exceeds the upper bound (the larger of `watch_debounce_max` and 10 ms), THE Provider SHALL use that upper bound as the Effective_Debounce, including for `Some(u64::MAX)`, without panicking or overflowing.
5. THE Provider SHALL compute the Effective_Debounce so that for any two values `Some(a)` and `Some(b)` with `a ≤ b`, the Effective_Debounce for `Some(a)` is less than or equal to the Effective_Debounce for `Some(b)`.
6. WHEN the Coalescer receives the first Raw_Event after it was created or last flushed, THE Coalescer SHALL open a Window whose start time is that Raw_Event's arrival time, and SHALL report no deadline and no due Window while no Raw_Event is pending; a push of an empty batch (the result of a `next_events` timeout or wake) SHALL open no Window.
7. WHEN the time passed to the Coalescer is at least one Effective_Debounce after the arrival time of the most recent Raw_Event in the open Window, THE Coalescer SHALL report the Window as due; unless criterion 8 or 9 applies, THE Coalescer SHALL report the Window as not due at any earlier time.
8. WHEN the time passed to the Coalescer is at least Max_Latency (ten times the Effective_Debounce, computed without overflow or panic) after the Window's start time, THE Coalescer SHALL report the Window as due, even if Raw_Events arrived less than one Effective_Debounce earlier.
9. WHEN a Window holds an `Overflow`, a `WatchedGone`, or more than Window_Name_Cap distinct names, THE Coalescer SHALL report the Window as due at the arrival time of the Raw_Event that caused the condition.
10. THE Coalescer SHALL include every Raw_Event in a Flush no later than Max_Latency plus Pair_Grace after that Raw_Event's arrival time, measured on the times passed to the Coalescer.
11. THE Coalescer SHALL take the current time as an explicit parameter of every method that depends on time, and SHALL read no clock itself.
12. THE Coalescer SHALL perform no I/O and no Platform call.
13. WHEN `watch` is called with `debounce_ms` set to `Some(n)` where `n` ms lies in the range 10 ms through the upper bound (the larger of `watch_debounce_max` and 10 ms), THE Provider SHALL use exactly `n` ms as the Effective_Debounce (for example, `Some(250)` yields 250 ms).
14. WHILE a Window is open, THE Watch_Thread SHALL wait in `next_events` no longer than the time remaining until the Coalescer's deadline, and SHALL flush the Window at its first check at or after that deadline.

### Requirement 5: Merging within a Window

**User Story:** As a view, I want each name reported at most once per Window with its net effect, so that I refresh each entry once and transient files never appear.

#### Acceptance Criteria

1. WHEN a Window is flushed that holds no `Overflow` and no more than Window_Name_Cap distinct names, THE Coalescer SHALL produce at most one Net_Change per name, where a rename counts as a Net_Change for both its source name and its destination name (story S4).
2. WHEN a Window is flushed, THE Coalescer SHALL decide whether a name existed before the Window from the first operation on that name in the Window: `Created` and `MovedTo` mean absent; `Removed`, `MovedFrom`, and `Modified` mean present.
3. WHEN a name was absent before the Window, is present after it, and is not part of a rename the Coalescer produces under Requirement 6, THE Coalescer SHALL produce exactly one upsert labelled created for that name.
4. WHEN a name was present before the Window, is absent after it, and is not part of a rename the Coalescer produces under Requirement 6, THE Coalescer SHALL produce exactly one delete for that name.
5. WHEN a name was present before the Window, is present after it, and is not part of a rename the Coalescer produces under Requirement 6, THE Coalescer SHALL produce exactly one upsert labelled modified for that name, including when the sequence is `Removed` followed by `Created`.
6. WHEN a name was absent before the Window and is absent after it, THE Coalescer SHALL produce no Net_Change for that name.
7. WHEN an Isolated_Change occurs in a Watched_Directory, THE Provider SHALL deliver, within 5 s of the change, exactly one event of the matching kind: `Created` for a create, `Modified` for a modify, `Removed` for a remove, and `Renamed` for a rename whose source and destination are both in the Watched_Directory (story S1).
8. WHEN a file that existed before the Window is written 50 times, with no gap between consecutive writes of one Effective_Debounce or more and all writes completed within Max_Latency of the first, THE Provider SHALL deliver exactly one `Modified` event for that file and no `Created` or `Removed` event for it.
9. THE Coalescer SHALL order the Net_Changes of one Flush as renames, then deletes, then upserts labelled created, then upserts labelled modified; within each group it SHALL sort in ascending order of native name, sorting renames by their source name.
10. FOR ALL initial name sets, valid operation sequences, splits of the Raw_Events into arrival batches, and Effective_Debounce values, applying the Coalescer's Net_Changes after the last Flush, as name operations (upsert adds, delete removes, rename moves), SHALL produce the same name set as applying each Raw_Event on its own (`Created`, `Modified`, and `MovedTo` as upsert; `Removed` and `MovedFrom` as delete), and both name sets SHALL equal the final name set.
11. WHEN a name exists at the end of a Window and was touched in that Window, THE Coalescer SHALL produce for that name an upsert labelled created, an upsert labelled modified, or the destination of a rename, unless the name was carried over to the next Window under Requirement 6.
12. WHEN a Window is flushed, THE Coalescer SHALL decide whether a name exists after the Window from the last operation on that name in the Window: `Created`, `MovedTo`, and `Modified` mean present; `Removed` and `MovedFrom` mean absent.
13. WHEN a file is created and then removed in the Watched_Directory within one Window, THE Provider SHALL deliver no event naming that file.
14. WHEN an Isolated_Change produces its event under criterion 7, THE Provider SHALL deliver no other event naming the affected names within the following 5 s.

### Requirement 6: Rename pairing

**User Story:** As a view that keeps the selection on a moved item, I want the two halves of a rename recognised as one rename even when other notices arrive between them, so that selection follows the file.

#### Acceptance Criteria

1. WHEN one Window contains a `MovedFrom { name: a, key: k }` and a `MovedTo { name: b, key: k }` with equal `RenameKey` values, THE Coalescer SHALL treat the two Raw_Events as one rename pair, regardless of how many Raw_Events for other names arrived between them and regardless of whether they arrived in the same `next_events` batch.
2. WHEN a rename pair from `a` to `b` meets all of the following conditions: `a` differs from `b`; `a` was present before the Window under Requirement 5.2; the `MovedFrom` is the last operation on `a` in the Window; the `MovedTo` is the first operation on `b` in the Window; and every operation on `b` after the `MovedTo` is `Modified`, THE Coalescer SHALL produce exactly one rename Net_Change from `a` to `b` and no other Net_Change for `a` or `b` in that Flush.
3. IF a rename pair fails any condition of criterion 2, THEN THE Coalescer SHALL fold the `MovedFrom` as a removal of `a` and the `MovedTo` as a creation of `b` under Requirement 5, and SHALL produce no rename Net_Change for that pair; for example, `MovedFrom(a,k), MovedTo(b,k), Removed(b)` yields one delete of `a`, and `MovedFrom(a,k), MovedTo(b,k), MovedFrom(b,m), MovedTo(c,m)` yields one delete of `a` and one upsert labelled created for `c`.
4. IF a `MovedTo { name: b, key: k }` has no `MovedFrom` with key `k` in the same Window, THEN THE Coalescer SHALL fold it as a creation of `b` under Requirement 5.
5. IF a `MovedFrom { name: a, key: k }` has no `MovedTo` with key `k` in the same Window and is not carried over under criterion 6, THEN THE Coalescer SHALL fold it as a removal of `a` under Requirement 5.
6. IF a Window is flushed only because it has been open for Max_Latency, and it contains an unpaired `MovedFrom` for name `a` that arrived less than Pair_Grace before the Flush time, THEN THE Coalescer SHALL keep every operation on `a` in that Window — the earlier ones, that `MovedFrom`, and every later one — in their original arrival order, as the first operations of the next Window. Keeping the earlier operations preserves whether `a` existed before the Window under Requirement 5.2, so an earlier `Created` still prevents a phantom rename for an id the Consumer never saw.
7. WHEN a Flush carries over at least one name under criterion 6, THE Coalescer SHALL return a deadline from `deadline()` immediately after that Flush, and SHALL include the carried operations in a Flush no later than Max_Latency plus Pair_Grace after the carried `MovedFrom` arrived.
8. FOR ALL rename Net_Changes the Coalescer produces from `a` to `b`, `a` SHALL differ from `b`, the last operation on `a` in the Window SHALL imply `a` absent, and the last operation on `b` in the Window SHALL imply `b` present, under Requirements 5.2 and 5.12.
9. FOR ALL rename pairs `MovedFrom(a, k)`, `MovedTo(b, k)` in one Window and all sets of Raw_Events on names other than `a` and `b`, carrying no `RenameKey` equal to `k`, interleaved between the two halves, the Flush SHALL equal the Flush of the pair alone combined with the Flush of the interleaved Raw_Events alone.
10. WHEN a name is carried over under criterion 6, THE Coalescer SHALL produce no Net_Change for that name in the Flush that carried it over.
11. WHEN the `MovedTo` with key `k` arrives in the Window that holds a carried-over `MovedFrom` with key `k`, THE Coalescer SHALL pair the two as in criterion 1 and decide the result by criteria 2 and 3.

### Requirement 7: Atomic saves and rename onto an existing name

**User Story:** As a user who edits files with editors that save through a temporary file, I want the target file reported as changed, so that the view shows the new content and never shows the temporary file.

#### Acceptance Criteria

1. WHEN an entry in the Watched_Directory is renamed onto the name of an existing entry in the same Watched_Directory, THE Provider SHALL deliver for the target name a `Created`, `Modified`, or `Renamed` event whose `Entry.id` (`new_entry.id` for `Renamed`) equals the id `list` returned for the replaced entry before the rename, and whose `path` equals the Watched_Directory joined with the target name, so that the Apply_Rule replaces the old entry whichever of the three labels the merge rules of Requirements 5 and 6 produce.
2. WHEN a temporary file is created, written one or more times, and renamed over an existing target in the Watched_Directory, all within one Window, THE Provider SHALL deliver for that Window exactly one upsert event (`Created` or `Modified`) for the target name, whose `Entry.id` equals the id `list` returned for the replaced entry before the save; the event is `Created` when the Platform reports no removal of the target in that Window, because the target's first operation is then `MovedTo` (absent before, under Requirement 5.2), and `Modified` when the Platform reports that removal as in criterion 5; the Apply_Rule treats both alike.
3. WHEN a temporary file is created, written one or more times, and renamed over an existing target in the Watched_Directory, all within one Window, THE Provider SHALL deliver no event whose id or path refers to the temporary name.
4. WHERE the Platform reports no removal for the entry that a rename replaces, WHEN a file whose `Created` event was delivered in an earlier Window is renamed over an existing target as an Isolated_Change, THE Provider SHALL deliver exactly one `Renamed` event, with `old_id` and `old_path` of the temporary name and `new_entry` for the target name, and no `Removed` event for the target name.
5. IF the Platform reports a removal of the replaced target in the same Window as a rename over that target, before the rename's `MovedTo`, THEN THE Provider SHALL deliver `Removed` for the temporary name if it was delivered in an earlier Window, nothing for the temporary name otherwise, and an upsert labelled `Modified` for the target name, instead of `Renamed` or `Created`, as the merge rules of Requirement 5 and Requirement 6 criterion 3 produce when the target's first operation in the Window is that removal.
6. WHEN the Watch_Thread delivers the events for a rename onto an existing name, THE Watch_Thread SHALL make exactly one `PlatformFs::lstat` call, on the target name, and no directory enumeration call through the Platform, apart from calls made by the Liveness_Probe, so that no snapshot of the directory is needed.
7. WHEN the contract case `watch_atomic_save_upserts_target` opens the watch, lists the Watched_Directory, performs an atomic save, and applies every event received within 5 s of the save to that listing with the Apply_Rule, THE Contract_Suite SHALL assert that the resulting entries, sorted by name, equal the listing taken after the save in each entry's name, `id`, and `kind`, on the Fake_Platform, the Linux_Platform, and the Windows_Platform.

### Requirement 8: Metadata at delivery and vanished entries

**User Story:** As a view, I want each delivered entry to reflect its latest state and an entry that vanished before delivery to be reported as removed, so that I never show a stale or missing file.

#### Acceptance Criteria

1. WHEN a Window is flushed, THE Watch_Thread SHALL call `PlatformFs::lstat` exactly once for each upserted name of that Flush, on the Canonical_Directory joined with that name, after merging.
2. WHEN a Window is flushed, THE Watch_Thread SHALL call `PlatformFs::lstat` exactly once for each rename destination of that Flush, on the Canonical_Directory joined with the destination name, after merging.
3. WHILE a Window is open, THE Watch_Thread SHALL make no `PlatformFs::lstat` call for the names in that Window, so that 50 `Modified` Raw_Events for one name within one Window cause exactly one `lstat` call for that name.
4. WHEN `lstat` of an upserted name succeeds, THE Watch_Thread SHALL deliver `Created` for an upsert labelled created, or `Modified` for an upsert labelled modified, carrying the `Entry` that the shared entry helper of Requirement 9 builds from that `lstat` result.
5. IF `lstat` of an upserted name returns `NotFound`, THEN THE Watch_Thread SHALL deliver `Removed` whose `id` is derived from the Canonical_Directory and that name and whose `path` is the Watched_Directory joined with that name, and SHALL deliver no `Created` or `Modified` for that name in that Flush.
6. WHEN `lstat` of a rename destination succeeds, THE Watch_Thread SHALL deliver `Renamed` whose `old_id` is derived from the Canonical_Directory and the source name, whose `old_path` is the Watched_Directory joined with the source name, and whose `new_entry` is built from that `lstat` result by the shared entry helper.
7. IF `lstat` of a rename destination returns `NotFound`, THEN THE Watch_Thread SHALL deliver one `Removed` carrying the source name's id and path, and SHALL deliver no event for the destination name in that Flush.
8. WHEN a Net_Change is a delete, THE Watch_Thread SHALL deliver `Removed` whose `id` is derived from the Canonical_Directory and the name and whose `path` is the Watched_Directory joined with the name, without any Platform call.
9. IF any `lstat` at delivery returns an error other than `NotFound`, THEN THE Watch_Thread SHALL deliver exactly one `RescanRequired` with the Watched_Directory in place of every event of that Flush, deliver no other event from that Flush, and keep the stream open.
10. WHEN a Flush is delivered and no `lstat` at delivery returned an error other than `NotFound`, THE Watch_Thread SHALL deliver exactly one `ChangeEvent` per Net_Change, in the order of the Flush, subject to the bounded-queue rules of Requirement 14.
11. IF a Platform_Watch returns a name that is not exactly one normal path component (an empty name, `.`, `..`, an absolute path, or a name of more than one component), THEN THE Watch_Thread SHALL deliver one `Some(Err(EngineError::Internal))` for that Raw_Event.
12. WHEN the Watch_Thread delivers the error of criterion 11, THE Watch_Thread SHALL exclude that Raw_Event from the Coalescer and keep the stream open, so that later valid Raw_Events are still delivered.

### Requirement 9: Identity and path agreement with list

**User Story:** As a view that tracks entries by id, I want every id and path in an event to match what `list` reports, so that I can apply events to a listing without translation.

#### Acceptance Criteria

1. WHEN the Provider delivers `Created` or `Modified` for a name, THE `Entry` in that event SHALL equal, in `id`, `path`, and `kind`, the entry for the same name returned by a `list` of the same `VfsPath` that was passed to `watch`, where that `list` is taken after the event is received and before any further change to that name (story S2).
2. WHEN the Provider delivers `Removed` for a name, THE `id` and `path` in that event SHALL equal the `id` and `path` of the entry for the same name returned by a `list` of the same `VfsPath` that was passed to `watch`, where that `list` is taken after the watch opened and before the change (story S2).
3. THE Provider SHALL derive the id in `Created.entry`, `Modified.entry`, `Removed.id`, `Renamed.old_id`, and `Renamed.new_entry` from the Provider id, the Canonical_Directory, and the entry's native name by the same rule `list` uses, including for a `Removed` delivered without any Platform call.
4. THE Provider SHALL set the path in `Created.entry`, `Modified.entry`, `Removed.path`, `Renamed.old_path`, and `Renamed.new_entry` to the Watched_Directory, in the caller's spelling, joined with the entry's native name, including when the Watched_Directory is a symlink to a directory.
5. THE EFL SHALL compute the `Entry` for a name in `list` and in watch delivery with one shared helper, so that the two cannot diverge.
6. WHEN `list` uses the shared helper, THE EFL SHALL keep every `list` test that existed before this feature passing, without any change to that test's source.
7. WHEN an event concerns a name that is not valid UTF-8, THE last component of the event path, and of `Renamed.old_path` for a `Renamed`, SHALL equal the entry's native name byte-for-byte, with no lossy conversion.
8. WHEN the Provider delivers `Renamed` from name `a` to name `b`, THE `Renamed.new_entry` SHALL equal, in `id`, `path`, and `kind`, the entry for `b` returned by a `list` of the same `VfsPath` that was passed to `watch`, where that `list` is taken after the event is received and before any further change to `b` (story S2).
9. WHEN the Provider delivers `Renamed` from name `a` to name `b`, THE `Renamed.old_id` and `Renamed.old_path` SHALL equal the `id` and `path` of the entry for `a` returned by a `list` of the same `VfsPath` that was passed to `watch`, where that `list` is taken after the watch opened and before the rename (story S2).

### Requirement 10: Events as state updates

**User Story:** As a plugin or view author, I want a single documented rule for applying events, so that merging, atomic saves, hidden filtering and late failures are handled without special cases in my code.

#### Acceptance Criteria

1. THE `engine.md` specification SHALL define the Apply_Rule on a Consumer-held map from `EntryId` to `Entry` that the Consumer builds from `list`, and SHALL state that on `Created { entry }` and on `Modified { entry }` the Consumer inserts `entry` under `entry.id`, replacing any entry already held under that id.
2. THE `engine.md` specification SHALL state that a correct Consumer applies `Created` and `Modified` as the same upsert, that the distinction between them is only a presentation hint (for example, highlighting a new entry), and that `Renamed` is a presentation hint that lets a view keep its selection on the moved entry.
3. THE `engine.md` specification SHALL state that a Consumer opens the watch before listing the directory, and that events for changes made between opening the watch and listing are harmless because applying them to the newer listing leaves the map unchanged.
4. FOR ALL sequences of Fixture_Changes to entries inside a Watched_Directory (excluding changes to the Watched_Directory itself), on any Platform whose factory reports the `watch` capability, THE Provider's delivered events SHALL meet the following condition. Apply them in delivery order with the Apply_Rule, starting from the map built from a `list` taken before the first change, and stop once the Flush following the last change has been delivered or 5 s have passed, whichever comes first. The resulting set of entry names SHALL then equal the set of names returned by a `list` taken after the last change, with both sets sorted by native name before comparison.
5. THE `engine.md` specification SHALL state that on `Removed { id, .. }` the Consumer deletes the entry held under `id`, and that the deletion has no effect when the map holds no entry under `id`.
6. THE `engine.md` specification SHALL state that on `Renamed { old_id, new_entry, .. }` the Consumer first deletes the entry held under `old_id`, with no effect when absent, and then inserts `new_entry` under `new_entry.id`, in that order.
7. THE `engine.md` specification SHALL state that on `RescanRequired { path }` the Consumer lists `path` again and replaces the entire map with the result of that listing, discarding every entry it held before.

### Requirement 11: Hidden entries

**User Story:** As a view that hides dotfiles, I want hidden entries reported with their hidden flag, so that I can filter them without a separate watch option.

#### Acceptance Criteria

1. WHEN the Provider delivers `Created`, `Modified`, or `Renamed`, THE Provider SHALL set `Entry.hidden` in `Created`, `Modified`, and `Renamed.new_entry` to the `PlatformMeta.hidden` value returned by the delivery `lstat` of Requirement 8, whether that value is true or false.
2. THE Provider SHALL apply the merging, rename-pairing, and delivery rules of Requirements 5 through 8 to hidden entries exactly as to entries that are not hidden, and SHALL NOT omit or delay any event because its entry is hidden.
3. THE feature SHALL leave `WatchOptions` with exactly its existing fields `recursive` and `debounce_ms`, adding no `include_hidden` field and no other field that filters hidden entries (D9).
4. WHERE the Windows_Platform is used, WHEN `FILE_ATTRIBUTE_HIDDEN` is set on an existing entry in the Watched_Directory and no other change touches that name within one Effective_Debounce, THE Provider SHALL deliver exactly one `Modified` for that entry whose `Entry.hidden` is true.
5. THE `engine.md` specification SHALL state that a Consumer that hides hidden entries treats an upsert (`Created`, `Modified`, or `Renamed.new_entry`) whose `Entry.hidden` is true as a delete of that `Entry.id`, and applies `Removed` and `Renamed.old_id` unchanged, where deleting an id absent from its map has no effect.
6. WHEN an Isolated_Change creates a hidden file in the Watched_Directory, THE Provider SHALL deliver exactly one `Created` for that file whose `Entry.hidden` is true.
7. WHERE the Linux_Platform is used, WHEN an Isolated_Change renames an entry `a` in the Watched_Directory to a name beginning with `.` in the same directory, THE Provider SHALL deliver exactly one `Renamed` whose `old_id` equals the id `list` reported for `a` before the change and whose `new_entry.hidden` is true.

### Requirement 12: Excluded notices

**User Story:** As a preview view that re-reads a file on change, I want reads and opens not reported as changes, so that my own reads never cause an endless refresh loop.

#### Acceptance Criteria

1. WHEN the Linux_Platform opens a watch, THE Linux_Platform SHALL register the inotify watch on the Canonical_Directory with exactly the mask `IN_CREATE | IN_DELETE | IN_MODIFY | IN_ATTRIB | IN_CLOSE_WRITE | IN_MOVED_FROM | IN_MOVED_TO | IN_DELETE_SELF | IN_MOVE_SELF | IN_ONLYDIR | IN_DONT_FOLLOW | IN_EXCL_UNLINK`, with no other bit set, so that the mask contains none of `IN_ACCESS`, `IN_OPEN`, and `IN_CLOSE_NOWRITE`.
2. WHEN the Windows_Platform opens a watch, THE Windows_Platform SHALL configure `notify` with `EventKindMask::CORE`.
3. THE Windows_Platform SHALL use no `notify` configuration that requests the last-access notification filter (`FILE_NOTIFY_CHANGE_LAST_ACCESS`), so that a change to an entry's last-access time alone produces no Raw_Event.
4. WHEN a file in the Watched_Directory is opened for reading only, read to its end, and closed, by any process including the Consumer, and no create, write, removal, rename, or attribute change touches that name, THE Provider SHALL deliver no event naming that file within 5 s after the close.
5. WHEN a Platform_Watch reports `Modified` for the name of a subdirectory entry of the Watched_Directory, THE Provider SHALL deliver the upsert that Requirements 5 and 8 produce for that name, carrying an `Entry` whose `kind` is directory, and SHALL NOT drop the upsert because the entry is a subdirectory.
6. IF `notify` reports an event of kind `Access`, or an event of kind `Other` that does not request a rescan, THEN THE Windows_Platform SHALL drop that event and return no Raw_Event for it.
7. THE Contract_Suite SHALL contain no assertion that requires, and no assertion that forbids, a `Modified` event for a subdirectory entry after a change inside that subdirectory (D12).
8. WHEN `list` is called on the Watched_Directory, or `stat` is called on the Watched_Directory or an entry in it, while a watch on the Watched_Directory is open and no entry in the Watched_Directory changes, THE Provider SHALL deliver no event within 5 s after the call returns.

### Requirement 13: Overflow

**User Story:** As a view, I want any lost notice reported as a request to re-read the folder, so that the view is never silently out of date.

#### Acceptance Criteria

1. WHEN a Window that contains at least one `Overflow` is flushed, THE Coalescer SHALL produce a Flush whose Net_Changes are exactly one rescan. THE Coalescer SHALL discard every other operation pending in that Window, including operations carried over under Requirement 6 criterion 6 (story S3).
2. WHEN a Window that holds more than Window_Name_Cap (4096) distinct names is flushed, THE Coalescer SHALL produce a Flush whose Net_Changes are exactly one rescan, as for an `Overflow`. The distinct names are counted over every Raw_Event pushed into the Coalescer for that Window, with both names of a `MovedFrom`/`MovedTo` pair counted and carried-over names included.
3. WHEN inotify reports an `IN_Q_OVERFLOW` record, THE Linux_Platform SHALL return exactly one `RawWatchEvent::Overflow` for that record, and SHALL keep returning the Raw_Events of later inotify records from later `next_events` calls.
4. WHEN `notify` reports an event that requests a rescan, THE Windows_Platform SHALL return exactly one `RawWatchEvent::Overflow` for that event, ahead of the mappings of Requirement 20 criterion 3. An event requests a rescan when `need_rescan()` is true, which includes the rescan events `notify` 9.0 emits for a `ReadDirectoryChangesW` completion with zero bytes and for `ERROR_NOTIFY_ENUM_DIR`.
5. IF the Windows_Platform's internal channel of 4096 messages is full when the `notify` handler runs, THEN THE Windows_Platform SHALL return exactly one `Overflow` from the next `next_events` call that returns a non-empty vector, however many messages were dropped. THE Windows_Platform SHALL report one further `Overflow` only after the channel becomes full again.
6. IF `notify` reports an event that Requirement 12 criterion 6 does not drop and whose path's parent is not the Canonical_Directory, THEN THE Windows_Platform SHALL return `Overflow` in place of that event. Events that Requirement 12 criterion 6 drops (`Access` events, and `Other` events that do not request a rescan) are dropped first, whatever their path, and never become `Overflow`. A `Remove` whose path equals the Canonical_Directory is exempt and SHALL be mapped to `WatchedGone { Deleted }` under Requirement 20 criterion 3.
7. WHERE the Fake_Platform is built with `watch_queue_limit(n)`, WHEN a queued Raw_Event makes the number of unread Raw_Events for one watch exceed `n`, THE Fake_Platform SHALL replace all unread Raw_Events of that watch with exactly one `Overflow`, and SHALL queue Raw_Events that arrive later after that `Overflow`.
8. WHEN the Coalescer produces a rescan for a Window, THE Provider SHALL deliver exactly one `RescanRequired` for that Window, whose `path` is the Watched_Directory in the caller's spelling. THE Provider SHALL deliver no `Created`, `Modified`, `Removed`, or `Renamed` event from that Window. Delivery SHALL happen within 5 s of the Platform_Watch returning the `Overflow`, or of the Raw_Event that took the Window past Window_Name_Cap, subject to the bounded-queue rules of Requirement 14 and apart from the final `RescanRequired` of Requirement 15.
9. WHEN the Provider has delivered a `RescanRequired` under criterion 8, THE Provider SHALL keep the stream open, unless the Window also holds a `WatchedGone`, in which case Requirement 15 applies. Otherwise, the next `next()` call SHALL NOT return `None` because of the overflow, and an Isolated_Change made after the `RescanRequired` was received SHALL produce its event under Requirement 5 criterion 7 within 5 s (story S3).
10. WHEN a Window that holds exactly Window_Name_Cap (4096) distinct names and no `Overflow` is flushed, THE Coalescer SHALL produce its Net_Changes under Requirements 5 and 6 and SHALL produce no rescan.

### Requirement 14: Bounded queue to the Consumer

**User Story:** As the application, I want a Consumer that stops reading to cost bounded memory, so that a stalled view cannot exhaust the process.

#### Acceptance Criteria

1. THE Watch_Thread SHALL send every item for the Consumer through one bounded channel per watch, so that the channel never holds more than Queue_Capacity undelivered items. This covers `Ok(ChangeEvent)` items, including `RescanRequired`, and `Err` items. A configured `watch_queue_capacity` of 0 yields a capacity of 1.
2. IF the channel is full when the Watch_Thread tries to send an event of a Flush, THEN THE Watch_Thread SHALL drop that event and every later event of the same Flush. Events of that Flush already placed in the channel SHALL stay queued, in Flush order, for the Consumer (story S3).
3. FOR ALL Queue_Capacity values and all Consumers that stop reading and later resume, the received sequence SHALL meet the following condition. Let the full event sequence be the events that each Flush would deliver to a Consumer that never stops reading, in Flush order. The received sequence SHALL then be a prefix of the full event sequence, followed by exactly one `RescanRequired` with the Watched_Directory, followed only by events from Flushes made after that `RescanRequired` was placed. No event SHALL be received twice.
4. WHEN the Watch_Thread sends any item other than the final `RescanRequired` of Requirement 15, THE Watch_Thread SHALL return from the send attempt without waiting for the Consumer to read. A Consumer that never reads SHALL therefore not stop the Watch_Thread from calling `next_events`, running the Liveness_Probe, or observing `close()`.
5. WHILE a `RescanRequired` is pending under criterion 2, THE Watch_Thread SHALL try to place it at least once per Effective_Debounce until it is placed. It SHALL therefore be placed no later than one Effective_Debounce after the Consumer frees a slot in the channel.
6. WHILE a `RescanRequired` is pending under criterion 2, WHEN a later Window is flushed, THE Watch_Thread SHALL place the pending `RescanRequired` before any event of that Flush. If the `RescanRequired` cannot be placed, THE Watch_Thread SHALL drop every event of that Flush.
7. WHILE a `RescanRequired` is pending under criterion 2, IF the channel is found full again, or the final `RescanRequired` of Requirement 15 becomes due, THEN THE Watch_Thread SHALL keep exactly one pending `RescanRequired` and deliver at most one `RescanRequired` for that period, instead of queuing a second one.

### Requirement 15: Watched directory deleted, moved, or unmounted

**User Story:** As a view, I want to be told when the folder I watch disappears and then see the stream end, so that I can navigate away instead of waiting for events that will never come.

#### Acceptance Criteria

1. WHEN the Watched_Directory is deleted, moved, or unmounted, or an ancestor of it is renamed, while its watch is open, not closed, and the channel to the Consumer is not full, THE Provider SHALL deliver, within 5 s of the change with `watch_liveness_interval` at its default of 2 s, one final `RescanRequired` whose path is the Watched_Directory in the caller's spelling (story S5).
2. WHEN a Platform_Watch returns `WatchedGone` with any reason (`Deleted`, `Moved`, `Unmounted`, or `Revoked`), THE Watch_Thread SHALL flush the current Window at once, without waiting for the Effective_Debounce to pass, deliver that Flush's events under Requirement 8, and then deliver the final `RescanRequired`, even when that Window also holds an `Overflow`. When the Window holds an `Overflow`, the final `RescanRequired` is the only `RescanRequired` delivered for that Window (Requirement 13 criterion 9).
3. WHILE a watch is open, THE Watch_Thread SHALL run the Liveness_Probe on the Watch_Thread at its first loop pass at or after `watch_liveness_interval` has passed since the watch opened or since the previous probe. This applies even when no Raw_Event arrives. THE Watch_Thread SHALL NOT run the probe more than once per `watch_liveness_interval`, and each run SHALL make exactly one `canonicalize` call on the Watched_Directory and one `lstat` call on the Canonical_Directory.
4. IF a Liveness_Probe's `canonicalize` of the Watched_Directory fails, or returns a path that differs from the Canonical_Directory, or its `lstat` of the Canonical_Directory fails or reports a kind other than directory, THEN THE Watch_Thread SHALL treat the watch as gone with reason `Moved` and proceed as in criterion 2.
5. WHILE the channel is full when the final `RescanRequired` is due, THE Watch_Thread SHALL retry placing it once per Effective_Debounce, for at most Max_Latency measured from the moment it became due.
6. THE EFL crate-level documentation SHALL state the remaining limitation: if an ancestor of the Watched_Directory is renamed and a new directory is created at the old path within one `watch_liveness_interval`, the watch keeps following the old directory and does not end.
7. THE Contract_Suite SHALL include the cases `watched_dir_removed_ends_stream`, which removes the Watched_Directory with a `Remove` Fixture_Change, and `watched_dir_renamed_ends_stream`, which renames the Watched_Directory to a new name in the same parent with a `Rename` Fixture_Change. Each case SHALL assert that, within 5 s of the change, `next()` yields `RescanRequired` with the Watched_Directory and then `None`. Both cases SHALL run on the Fake_Platform, the Linux_Platform, and the Windows_Platform through the VM_Harness (story S5).
8. WHEN the final `RescanRequired` has been placed in the channel, THE Watch_Thread SHALL exit and release the Platform_Watch under Requirement 16 criterion 3. After the Consumer receives the final `RescanRequired`, THE Watch_Stream SHALL return `None` from that `next()` call onward, and SHALL deliver no event after the final `RescanRequired`.
9. IF the final `RescanRequired` cannot be placed within Max_Latency of becoming due, THEN THE Watch_Thread SHALL exit without delivering it, and THE Watch_Stream SHALL return the items already queued, followed by `None`.
10. IF a Liveness_Probe finds that the Watched_Directory still canonicalises to the Canonical_Directory and that the Canonical_Directory is still a directory, THEN THE Watch_Thread SHALL keep the stream open and deliver no `RescanRequired` because of that probe.
11. WHEN the closed flag of the Watch_Stream is set or the Watch_Stream's receiver is closed, THE Watch_Thread SHALL stop every retry loop at once and exit, including the retry of the final `RescanRequired` under criterion 5 and the retry of a pending `RescanRequired` under Requirement 14 criterion 5, so that the 5 s release bound of Requirement 17 criterion 5 holds in every state of the Watch_Thread.

### Requirement 16: Errors while running

**User Story:** As a Consumer, I want a failed watch to report its error once and then end, so that I can fall back to manual refresh.

#### Acceptance Criteria

1. IF `next_events` returns `Err` after the watch opened, THEN THE Watch_Thread SHALL deliver, within 5 s of that return, exactly one `Some(Err(e))`. `e` is the error produced by the existing error mapping with operation `watch` and the Watched_Directory in the caller's spelling. THE Watch_Thread SHALL place it after every event already queued to the Consumer, and SHALL NOT flush the Raw_Events of the open Window (D23).
2. IF the Watch_Thread panics, THEN THE Watch_Thread SHALL catch the panic and deliver exactly one `Some(Err(EngineError::Internal))`, whose message names the Watched_Directory and states that the Watch_Thread panicked, after every event already queued to the Consumer.
3. WHEN the Watch_Thread exits for any reason (`close()` or drop, the final `RescanRequired` of Requirement 15 placed or given up, `next_events` returning `Err`, or a caught panic), THE Watch_Thread SHALL drop the Platform_Watch on the Watch_Thread before dropping its sender. As a result, whenever `next()` returns `None` for a reason other than `close()`, `GatedPlatform::watch_drops()` already equals 1 for that watch.
4. WHEN the Consumer has received the `Some(Err)` of criterion 1 or criterion 2, THE Watch_Stream SHALL return `None` from the next `next()` call within 5 s, and SHALL return no `Some(Ok)` and no further `Some(Err)` for that watch.
5. IF the channel to the Consumer is full when the `Some(Err)` of criterion 1 or criterion 2 is due, THEN THE Watch_Thread SHALL discard that error without blocking and exit, so that the Consumer receives the queued events and then `None`.
6. WHEN the Watch_Thread of one watch panics, THE process SHALL keep running. Every other open watch on the same Provider SHALL keep delivering events, and a `list` call on that Provider SHALL complete with the same result it would give without the panic.

### Requirement 17: Close, drop, and release

**User Story:** As a view that closes a watch from async code, I want `close()` and drop to return at once and still release everything, so that navigation never stalls and nothing leaks.

#### Acceptance Criteria

1. WHEN `close()` is called, THE Watch_Stream SHALL return to its caller within 100 ms without waiting for the Watch_Thread, the Platform_Watch, or the OS. This holds while the Watch_Thread is blocked in `next_events` with `timeout` set to `None`, and also after the Watch_Thread has already exited.
2. WHEN `close()` is called a second or later time on the same Watch_Stream, THE Watch_Stream SHALL return within 100 ms without panicking, without calling `wake()` again, and without increasing the number of Platform_Watch drops beyond 1 (story S7).
3. WHEN `next()` is called after `close()`, THE Watch_Stream SHALL return `None` without waiting, including when events were queued before `close()` was called, and SHALL return `None` on every later `next()` call.
4. WHEN a `WatchHandle` is dropped without a prior `close()`, THE Watch_Stream SHALL perform the steps of criteria 1, 9, and 10, and criteria 5 and 11 SHALL then apply. WHEN a `WatchHandle` is dropped after `close()`, criterion 2 SHALL apply.
5. WHEN `close()` is called or the `WatchHandle` is dropped, THE Watch_Thread SHALL drop the Platform_Watch, and with it release the OS watch, within 5 s (story S7). The drop SHALL happen on the Watch_Thread and never on the caller's thread. The 5 s limit holds whether the Watch_Thread is waiting in `next_events`, waiting for a Window deadline, delivering a Flush, or retrying the final `RescanRequired` of Requirement 15.
6. THE Contract_Suite case `watch_close_releases_the_platform_watch` SHALL run on every Platform whose factory reports the `watch` capability. It SHALL open one watch through the gating decorator, call `close()` twice, assert that `watches_opened()` equals 1, and assert that `watch_drops()` reaches exactly 1 within 5 s of the first `close()` and still equals 1 at the end of the case.
7. THE Linux_Platform tests SHALL include `tests/watch_resources.rs`, a test binary with exactly one `#[test]`. The test SHALL record baseline counts of two things: links in `/proc/self/fd` whose target is `anon_inode:inotify`, and entries under `/proc/self/task/*/comm` equal to `morph-watch`. It SHALL then open three watches through the Provider, assert that each count equals its baseline plus 3, and close all three watches. It SHALL poll for at most 5 s and pass only if both counts return to their baselines within that time.
8. THE `engine-core` documentation of `WatchStream::close` SHALL state that `close` does not block and that the release of the OS watch may complete shortly after `close` returns.
9. WHEN `close()` is called for the first time on a Watch_Stream, THE Watch_Stream SHALL set its closed flag and call `wake()` on the Watch_Waker exactly once.
10. WHEN `close()` is called for the first time on a Watch_Stream, THE Watch_Stream SHALL close its receiver, so that every later send by the Watch_Thread fails at once instead of waiting for space in the channel.
11. WHEN `close()` is called or the `WatchHandle` is dropped, THE Watch_Thread SHALL make no further `next_events` call once it has observed the closed flag or the closed receiver, and SHALL exit within 5 s (story S7).

### Requirement 18: Non-blocking runtime use

**User Story:** As the application, I want watching to stay off the async executor and independent of tokio's timer, so that the event loop never stalls and no runtime configuration can make watching panic.

#### Acceptance Criteria

1. WHEN `watch` is awaited for a path that passes the scope check with `recursive: false`, THE Provider SHALL run the opening steps of the watch (the `canonicalize`, `lstat`, and `PlatformFs::watch` calls of Requirement 3.14, then the Watch_Thread start) inside one `tokio::task::spawn_blocking` task, and SHALL make none of those calls on the thread that polls the `watch` future (story S8).
2. WHEN `next()` is called, THE Watch_Stream SHALL only read its closed flag and then await a receive on the channel, and SHALL make no Platform call, no blocking wait, and no thread join on the calling thread.
3. THE EFL SHALL run each watch's loop, including every `next_events` call, every delivery `lstat` call of Requirement 8, and every Liveness_Probe call, on that watch's Watch_Thread, a `std::thread` named `morph-watch`, and SHALL NOT run that loop on a tokio worker thread or in the tokio blocking pool.
4. THE EFL watch code, excluding items compiled only under `#[cfg(test)]`, SHALL measure every duration, deadline, and arrival time with `std::time::Instant` and `std::time::Duration`, and SHALL reference no `tokio::time` item.
5. WHEN a watch is opened on a tokio runtime built without `enable_time` and an Isolated_Change then occurs in the Watched_Directory, THE Provider SHALL return `Ok(WatchHandle)` from `watch` and deliver the matching event of Requirement 5.7 within 5 s of the change, without panicking.
6. WHILE a `next()` call is pending on a current-thread tokio runtime and no event is queued for it, THE Provider SHALL complete a `list` call of the Watched_Directory awaited on the same runtime within 5 s.
7. WHEN a tokio runtime on which a watch was opened is shut down or dropped while that watch's `WatchHandle` is still open, THE Provider SHALL let the runtime shutdown complete within 5 s, without the shutdown waiting for the Watch_Thread to exit.
8. WHEN `close()` is called or the `WatchHandle` is dropped on a tokio runtime built without `enable_time`, THE Watch_Stream SHALL return without panicking.
9. WHEN an Isolated_Change occurs in the Watched_Directory after the `list` call of criterion 6 has completed, THE Provider SHALL complete the still-pending `next()` call with the matching event of Requirement 5.7 within 5 s of the change.

### Requirement 19: Linux backend

**User Story:** As a Linux user, I want watching built directly on inotify with safe bindings, so that the engine receives raw kernel records without new `unsafe` code and without adding packages that are not already in `Cargo.lock`.

#### Acceptance Criteria

1. THE Linux_Platform SHALL implement `PlatformFs::watch` using only the safe `rustix` inotify, eventfd and poll functions, with no dependency on the `notify` crate. As a result, `engine-platform-linux` keeps `#![forbid(unsafe_code)]` (Requirement 1.4) and adds no package to `Cargo.lock` that was absent before this feature (D1).
2. WHEN `PlatformFs::watch` is called, THE Linux_Platform SHALL create a new inotify instance and a new eventfd, both close-on-exec and non-blocking. Both SHALL be owned only by the returned Platform_Watch and shared with no other watch, so that `LinuxPlatform` remains a stateless unit struct (D16).
3. WHEN inotify reports a record that carries an entry name, THE Linux_Platform SHALL turn that record into exactly one Raw_Event, whether or not `IN_ISDIR` is set:
   - `IN_CREATE` becomes `Created`.
   - `IN_DELETE` becomes `Removed`.
   - `IN_MODIFY`, `IN_ATTRIB` and `IN_CLOSE_WRITE` become `Modified`.
   - `IN_MOVED_FROM` becomes `MovedFrom` with `RenameKey(cookie)`.
   - `IN_MOVED_TO` becomes `MovedTo` with `RenameKey(cookie)`.
4. WHEN inotify reports a record without an entry name whose bits are not `IN_Q_OVERFLOW`, `IN_DELETE_SELF`, `IN_MOVE_SELF`, `IN_UNMOUNT` or `IN_IGNORED` (for example `IN_ATTRIB` on the Watched_Directory itself), THE Linux_Platform SHALL report no Raw_Event for that record.
5. THE Linux_Platform SHALL build each Raw_Event name from the raw bytes of the inotify record's name, stopping before the first NUL byte, so that the `OsString` equals the on-disk name byte-for-byte, including names that are not valid UTF-8.
6. WHEN `wake()` is called, THE Linux_Platform SHALL add 1 to the eventfd counter and ignore a full counter (`EAGAIN`) and any other write error without panicking. A `next_events` call that is blocked SHALL then return within 50 ms (Requirement 2.14).
7. IF the mount whose mount point, after escape decoding, is the longest whole-component prefix of the directory passed to `watch` has a filesystem type that exactly matches an entry of the existing network filesystem set used for roots, THEN THE Linux_Platform SHALL return `PlatformError::Unsupported { operation: "watch.network_filesystem" }` and leave no inotify instance or eventfd open (D15). "Whole-component" means that `/mnt/nfs` is a prefix of `/mnt/nfs/a` but not of `/mnt/nfsdata`.
8. IF `/proc/self/mountinfo` cannot be read, or none of its parseable lines has a mount point that is a whole-component prefix of the directory, THEN THE Linux_Platform SHALL open the watch as if the filesystem were local. Unparseable lines SHALL be skipped.
9. IF `inotify_add_watch` fails with `ENOSPC`, THEN THE Linux_Platform SHALL return a `PlatformError` `Io` of kind `Other` whose message names `fs.inotify.max_user_watches`. The Provider's existing mapping (Requirement 3.8) then yields the message `watch <path>: inotify watch limit reached (fs.inotify.max_user_watches)`, where `<path>` is the Watched_Directory (D17).
10. IF inotify initialisation fails with `EMFILE` or `ENFILE`, THEN THE Linux_Platform SHALL return a `PlatformError` `Io` of kind `Other` whose message names both `fs.inotify.max_user_instances` and the open-file limit.
11. THE Linux_Platform SHALL map `ENOSPC`, `EMFILE` and `ENFILE` from inotify initialisation and from `inotify_add_watch` explicitly, before any fallback to `PlatformError::from_io`, so that none of them is reported as `IoKind::DiskFull`.
12. IF `inotify_add_watch` fails with `EACCES`, THEN THE Linux_Platform SHALL return `PlatformError::PermissionDenied`.
13. THE Linux_Platform SHALL locate the mount for criterion 7 with one `pub(crate)` helper in `roots.rs`. The helper SHALL take the mountinfo contents and the directory as inputs and perform no I/O. It SHALL reuse the existing `parse_line` and `decode_mount_escapes` functions.
14. WHEN inotify reports a record without an entry name for the watched descriptor, THE Linux_Platform SHALL map it as follows and then follow Requirement 2.19 for every later call:
   - `IN_DELETE_SELF` becomes `WatchedGone { Deleted }`.
   - `IN_MOVE_SELF` becomes `WatchedGone { Moved }`.
   - `IN_UNMOUNT` becomes `WatchedGone { Unmounted }`.
   - `IN_IGNORED` becomes `WatchedGone { Revoked }`, but only when none of those three was reported earlier on the same watch.
15. WHEN `next_events` returns after the eventfd became readable, THE Linux_Platform SHALL reset the eventfd counter to zero. The next `next_events` call then blocks until an event is pending, `wake()` is called again, or `timeout` elapses (Requirement 2.13).
16. IF an inotify, eventfd or poll call fails with an errno that criteria 9 to 12 do not name, THEN THE Linux_Platform SHALL return the error as mapped by `PlatformError::from_io`, without panicking. One exception applies inside `next_events`: `EINTR` and `EAGAIN` SHALL count as "no event pending" and SHALL NOT produce `Err`.

### Requirement 20: Windows backend

**User Story:** As a Windows user, I want watching built on a maintained `ReadDirectoryChangesW` wrapper that reports overflow, so that the engine gets reliable notices without new `unsafe` code in our crates.

#### Acceptance Criteria

1. THE Windows_Platform SHALL implement `PlatformFs::watch` as an adapter over one `notify` 9.0 `ReadDirectoryChangesWatcher` per call. That watcher SHALL watch exactly the Canonical_Directory passed by the Provider and SHALL be configured with `RecursiveMode::NonRecursive`, `EventKindMask::CORE`, `follow_symlinks(false)` and extended information off (D1, D2).
2. THE `notify` handler of the Windows_Platform SHALL pass each `notify` event or error into a bounded channel of 4096 messages with a non-blocking send. The handler SHALL NOT block, panic or make any Platform call. When that send fails because the channel is full, the handler SHALL record the loss so that Requirement 13 criterion 5 reports it as `Overflow`.
3. WHEN `notify` reports an event that requests no rescan, THE Windows_Platform SHALL map it as follows. A `Remove` of any kind whose path equals the Canonical_Directory becomes `WatchedGone { Deleted }`, and this check takes precedence over Requirement 13 criterion 6. Of the remaining events, whose path's parent is the Canonical_Directory, `Create` becomes `Created`, `Remove` becomes `Removed`, `Modify(Name(From))` becomes `MovedFrom`, `Modify(Name(To))` becomes `MovedTo`, and any other `Modify` becomes `Modified`. In each case `name` is the final component of the event path, kept as an `OsString` without lossy conversion.
4. WHEN `notify` reports `Modify(Name(From))`, THE Windows_Platform SHALL return `MovedFrom` with a key taken from a per-watch counter that no earlier event of that Platform_Watch carried, and SHALL remember that key.
5. WHEN `notify` reports any event other than `Modify(Name(To))`, THE Windows_Platform SHALL forget the remembered key. As a result, a file moved out of the Watched_Directory becomes an unpaired `MovedFrom`, which Requirement 6 criterion 5 folds into a removal.
6. IF `notify` reports an error with raw OS error 1 (`ERROR_INVALID_FUNCTION`), THEN THE Windows_Platform SHALL return `PlatformError::Unsupported { operation: "watch.filesystem" }`. It SHALL return that error from `PlatformFs::watch` when the error occurs while the watch opens, and from `next_events` when it occurs after `PlatformFs::watch` has returned `Ok`.
7. IF `notify` reports any other error, THEN THE Windows_Platform SHALL map it with the crate's existing error mapping, so that access denied becomes `PlatformError::PermissionDenied` as Requirement 3 criterion 5 expects. It SHALL return the mapped error from `PlatformFs::watch` while opening, or from `next_events` afterwards. The one exception is an error reported from `next_events` when the Canonical_Directory no longer exists: the Windows_Platform SHALL then return `WatchedGone { reason: Deleted }` instead of the mapped error, because Windows 11 build 26300 fails the next `ReadDirectoryChangesW` with `ERROR_ACCESS_DENIED` after the watched directory or one of its ancestors is deleted (VM item V1), and Requirement 15.1 requires the stream to end with `RescanRequired` followed by `None`. The second exception is an error whose kind is `std::io::ErrorKind::InvalidData`: `notify` 9 reports a malformed notification record that way and then emits a rescan while it keeps watching, so the Windows_Platform SHALL report `Overflow` for it instead of a fatal error (Requirement 13 criterion 5).
8. THE crate `engine-platform-windows` SHALL keep `unsafe` code only in `src/volumes.rs`; any `unsafe` needed for watching SHALL live in the `notify` dependency.
9. WHEN `notify` reports `Modify(Name(To))`, THE Windows_Platform SHALL return `MovedTo` carrying the key remembered under criterion 4 if one is remembered, or else a key that no earlier event of that Platform_Watch carried, and SHALL then forget the remembered key.
10. WHEN `wake()` is called on the Windows_Platform's Watch_Waker, THE Watch_Waker SHALL place a wake message in the channel of criterion 2 with a non-blocking send and SHALL ignore a full or disconnected channel, so that a blocked `next_events` returns within 50 ms as Requirement 2 criterion 14 requires.
11. IF the `notify` watcher cannot be created or cannot start watching the Canonical_Directory, THEN THE Windows_Platform SHALL return `Err` from `PlatformFs::watch` and SHALL hold no directory handle, thread or channel from that call once `PlatformFs::watch` has returned.

### Requirement 21: Fake platform with scripted changes

**User Story:** As a contract-suite author, I want an in-memory platform whose tree changes and whose watches receive matching notices, so that watch behaviour is tested without the OS.

#### Acceptance Criteria

1. THE Fake_Platform SHALL hold its tree, its set of open Platform_Watches, and its `RenameKey` counter in state shared by all of its clones, so that a change applied through one clone is visible to every `PlatformFs` method called on any other clone, and a Platform_Watch opened through one clone receives the Raw_Events queued by `apply` or `inject` called on any clone.
2. WHEN `PlatformFs::watch` is called on the Fake_Platform with a path naming an existing directory in its tree, THE Fake_Platform SHALL return, without reading or writing the real filesystem, a Platform_Watch that meets Requirement 2 criteria 9 to 14, 19, and 21 to 25.
3. WHEN `FakePlatform::apply(change)` returns `Ok`, THE Fake_Platform SHALL have changed its tree as the Fixture_Change describes, and SHALL have queued Raw_Events to every Platform_Watch that was open at the time of the call and whose directory equals the parent directory of a changed path. A `CreateFile` entry carries the hidden flag given by `hidden`, which `lstat` reports as `PlatformMeta.hidden`. `Remove` of a directory also removes every entry below it. Each queued Raw_Event's `name` is the last component of the changed path. The events are `Created` for `CreateFile` and `CreateDir`, `Modified` for `Write`, `Removed` for `Remove`, and for `Rename` one `MovedFrom` followed by one `MovedTo`, both carrying the same `RenameKey`, which differs from every key that the Fake_Platform or any of its clones issued before.
4. WHEN `Remove` deletes a watched directory or an ancestor of one, THE Fake_Platform SHALL queue exactly one `WatchedGone { reason: Deleted }` to each Platform_Watch whose directory is the removed directory or lies below it, in addition to the `Removed` of criterion 3.
5. WHEN `Rename` moves a watched directory or an ancestor of one, THE Fake_Platform SHALL queue exactly one `WatchedGone { reason: Moved }` to each Platform_Watch whose directory is the moved directory or lies below it, in addition to the events of criterion 3.
6. WHEN `Rename` targets a name that already exists in the destination directory, THE Fake_Platform SHALL replace the existing node with the moved node and SHALL queue no `Removed` for the replaced name, as inotify does.
7. WHEN `FakePlatform::inject(dir, events)` is called, THE Fake_Platform SHALL append the given Raw_Events, in the given order and without validating their names, to every Platform_Watch open on `dir` (none when no Platform_Watch is open on `dir`), subject to Requirement 2 criterion 19, and SHALL leave the tree unchanged.
8. THE Fake_Platform SHALL expose `open_watches()`, which returns the number of Platform_Watches that `watch` returned on that Fake_Platform or any of its clones and that have not been dropped, with each drop reflected in the count by the time that drop returns.
9. IF a thread panicked while holding a lock of the Fake_Platform, THEN THE Fake_Platform SHALL recover that lock, so that later calls to `apply`, `inject`, `open_watches`, and every `PlatformFs` method complete without panicking.
10. THE Fake_Platform module documentation SHALL state that clones share one tree and that the tree changes only through `apply`, and SHALL no longer state that a `FakePlatform` is immutable once built.
11. WHEN `Rename` moves an entry from directory A to a different directory B, THE Fake_Platform SHALL queue the `MovedFrom` only to the Platform_Watches on A and the `MovedTo` only to the Platform_Watches on B.
12. THE Fake_Platform SHALL enumerate the entries of a directory in the order in which they were added to it, including entries added by `apply`.
13. IF `apply` receives a Fixture_Change whose parent directory does not exist, a `Write` or `Remove` whose `path` does not exist, or a `Rename` whose `from` does not exist, THEN THE Fake_Platform SHALL return `Err`, leave the tree unchanged, and queue no Raw_Event.
14. WHEN `apply` or `inject` queues a Raw_Event to a Fake_Platform Platform_Watch whose `next_events` call is blocked, THE Platform_Watch SHALL return from that call within 50 ms with a non-empty vector.

### Requirement 22: Fixture mutation API and watch capability

**User Story:** As a platform crate author, I want one way to describe file changes for any fixture, so that the same watch contract cases run on the fake platform and on real disks.

#### Acceptance Criteria

1. WHERE the `testing` feature is enabled, THE EFL SHALL expose a public `FixtureChange` enum that implements `Debug`, `Clone`, `PartialEq`, and `Eq`, with exactly the variants `CreateFile { path, bytes, hidden }`, `CreateDir { path }`, `Write { path, bytes }`, `Remove { path }`, and `Rename { from, to }`. In these variants every `path`, `from`, and `to` is a `PathBuf` relative to `FixtureEnv::root`, `bytes` is a `Vec<u8>`, and `hidden` is a `bool`.
2. THE `FixtureFactory` trait SHALL gain the method `apply(&self, env: &FixtureEnv<Self::Platform>, change: &FixtureChange) -> Result<(), String>`. Its default body SHALL return `Err` for every `env` and `change`, SHALL create, modify, or remove no file or directory on any disk, and SHALL make no Platform call, so that every existing factory compiles without a source change.
3. WHERE the `testing` feature is enabled, THE EFL SHALL expose `apply_on_disk(root: &Path, change: &FixtureChange) -> Result<(), String>`, which applies the change with `std::fs` to `root` joined with each relative path. `CreateFile` SHALL create a new file containing exactly `bytes`. `CreateDir` SHALL create one directory. `Write` SHALL replace the file's entire content with `bytes`. `Remove` SHALL remove a file, or a directory together with everything below it. `Rename` SHALL move `from` to `to`, replacing an existing file at `to`.
4. WHEN `apply_on_disk` applies a `CreateFile` with `hidden: true`, THE EFL SHALL create the file under the final component of `path`, which begins with `.`, on every platform. On Windows, it SHALL also set `FILE_ATTRIBUTE_HIDDEN` in the same call that creates the file, without `unsafe` code, so that a following `lstat` of that file reports `PlatformMeta.hidden` as true on the Linux_Platform and on the Windows_Platform.
5. THE `Capabilities` struct SHALL gain the public field `watch: bool`. `Capabilities::all()` SHALL set it to true, and `Capabilities::none()` and `Capabilities::default()` SHALL set it to false.
6. WHERE a factory reports `watch: true`, THE factory SHALL override `FixtureFactory::apply`, so that after `apply` returns `Ok` the next Platform call on that environment observes the change, including `PlatformMeta.hidden` being true for a file created with `hidden: true`. The Fake_Platform factories SHALL implement this by calling `FakePlatform::apply` with no disk access. The Linux and Windows disk factories SHALL implement it by calling `apply_on_disk` with the environment's root.
7. EVERY Fake_Platform factory in the EFL, the Linux disk factory, and the Windows disk factory SHALL report `watch: true`, and THE `std::fs` test-double factory SHALL report `watch: false`.
8. THE EFL `std::fs` contract test and the Windows contract test SHALL accept a skipped case that needs `Need::Watch` only when the factory's capabilities report `watch: false`. If such a case is skipped while `watch` is true, the test SHALL fail with a message naming the case.
9. THE "files that change during a watch" fixture of `engine.md` §9.2 SHALL be provided by `FixtureChange` together with `FixtureFactory::apply` (story S10), with no other fixture type added for that purpose.
10. WHEN the Contract_Suite runs a case that needs `Need::Watch` against a factory whose capabilities report `watch: false`, THE Contract_Suite SHALL not run that case. It SHALL list the case in `SuiteReport::skipped` with a reason naming the missing `watch` capability, and SHALL not list it in `SuiteReport::passed`.
11. IF the Linux contract test's report lists any of the twelve watch cases of Requirement 24.1 in `SuiteReport::skipped`, THEN THE Linux contract test SHALL fail with a message naming that case. The one exception is `watch_denied_is_permission_denied`, which may be skipped only when the Linux factory reports `permission_denied: false` (Requirement 24.4).
12. IF `apply_on_disk` cannot apply a change, THEN `apply_on_disk` SHALL return `Err` with a message naming the change variant and the affected path, without panicking. Such failures include a missing parent directory, a missing `Rename` source, an I/O error, and a `CreateFile` with `hidden: true` whose final path component does not begin with `.`. In the last case it SHALL create no file.

### Requirement 23: Decorators forward watch

**User Story:** As a contract-suite author, I want the recording and gating decorators to pass watches through and count them, so that a real platform is never mistaken for one without watch support and leaks are visible.

#### Acceptance Criteria

1. WHEN `watch(dir)` is called on a `CountingPlatform`, THE `CountingPlatform` SHALL record exactly one call with operation `PlatformOp::Watch` and path equal to `dir` as the caller passed it, before forwarding, and SHALL then forward `watch(dir)` exactly once to the wrapped Platform. THE `CountingPlatform` SHALL record no call for `next_events`, `waker`, or `wake` on the returned Platform_Watch.
2. WHEN `watch(dir)` is called on a `GatedPlatform` and the wrapped Platform's `watch(dir)` returns `Ok`, THE `GatedPlatform` SHALL return that Platform_Watch wrapped in a `GatedWatch` and SHALL increase the value returned by `watches_opened()` by exactly 1 before returning. THE `GatedPlatform` SHALL not wait on its `Gate` during `watch`.
3. THE `GatedPlatform` decorator SHALL expose `watches_opened()`, the number of `GatedWatch` values it has returned, and `watch_drops()`, the number of those values that have been dropped. Both SHALL return 0 for a newly built `GatedPlatform`.
4. THE EFL SHALL include the test `decorators_forward_watch`. The test SHALL open a watch through a Provider whose Platform is `GatedPlatform<CountingPlatform<FakePlatform>>`, then create one file in the Watched_Directory with `FakePlatform::apply`. It SHALL then assert all of the following: a `Created` event for that file's name is received within 5 s; `count(PlatformOp::Watch)` on the `CountingPlatform` equals 1; `watches_opened()` equals 1; and, after `close()` on the handle, `watch_drops()` reaches 1 within 5 s.
5. IF the wrapped Platform's `watch(dir)` returns `Err`, THEN THE `CountingPlatform` and THE `GatedPlatform` SHALL each return that error unchanged, including `PlatformError::Unsupported` with its original operation. In this case THE `GatedPlatform` SHALL leave `watches_opened()` unchanged and SHALL create no `GatedWatch`.
6. WHEN `next_events(max, timeout)` or `waker()` is called on a `GatedWatch`, THE `GatedWatch` SHALL forward the call with the same arguments to the inner Platform_Watch and return the inner result unchanged. THE `GatedWatch` SHALL not wait on the `Gate` during either call.
7. WHEN a `GatedWatch` is dropped, THE `GatedWatch` SHALL first drop the inner Platform_Watch and SHALL then increase the value returned by `watch_drops()` by exactly 1, so that each `GatedWatch` adds exactly 1 to the count over its lifetime.

### Requirement 24: Watch contract cases

**User Story:** As a platform crate author, I want watch behaviour checked by the shared contract suite, so that "watch works" means the same checks passed on every platform.

#### Acceptance Criteria

1. THE Contract_Suite SHALL register exactly twelve watch cases, each under the name listed here, and each case SHALL pass only when the assertions of the named requirement criteria hold, as listed in `design.md` §14.3:
   - `watch_recursive_is_unsupported`: Requirement 3.2. The case receives `EngineError::Unsupported` with operation `watch.recursive`, and the counting decorator records zero Platform calls.
   - `watch_of_file_or_missing_path_fails`: Requirements 3.3 and 3.4. A missing path yields `NotFound` and a file yields `NotDirectory`, each carrying the Watched_Directory in the caller's spelling, and the counting decorator records no `PlatformOp::Watch`.
   - `watch_denied_is_permission_denied`: Requirement 3.5.
   - `watch_reports_isolated_changes`: Requirement 5.7. The case performs a create, a write, a remove, and a rename as four sequential Isolated_Changes. It waits for each change's event before making the next change.
   - `watch_event_identity_matches_list`: Requirements 9.1, 9.2, 9.8, and 9.9.
   - `watch_merges_a_burst`: Requirement 5.8, with `debounce_ms: Some(1000)` (Requirement 27 criterion 8).
   - `watch_atomic_save_upserts_target`: Requirement 7.7.
   - `watch_reports_hidden_entries`: Requirement 11.6.
   - `watched_dir_removed_ends_stream`: Requirement 15.1, for deletion.
   - `watched_dir_renamed_ends_stream`: Requirement 15.1, for rename.
   - `watch_close_releases_the_platform_watch`: Requirements 17.2, 17.3, and 17.6. The case calls `close()` twice, `next()` returns `None`, and `watch_drops()` reaches 1 within 5 s.
   - `watch_does_not_block_the_runtime`: Requirement 18.6, on the suite's current-thread runtime.
2. THE Contract_Suite SHALL mark every watch case except `watch_recursive_is_unsupported` and `watch_of_file_or_missing_path_fails` as needing the `watch` capability. It SHALL also mark `watch_denied_is_permission_denied` as needing the `permission_denied` capability. WHEN a factory lacks a needed capability, THE Contract_Suite SHALL list the case as skipped, with a reason naming the missing capability, and SHALL NOT list it as passed.
3. WHEN the EFL test suite runs the Contract_Suite against the Fake_Platform with a factory that reports `Capabilities::all()`, THE suite report SHALL list zero skipped cases, and SHALL list every registered case as passed, including all twelve watch cases (story S9).
4. WHEN the Linux_Platform tests run the Contract_Suite against real temporary directories, every watch case SHALL pass (story S9). The single exception is `watch_denied_is_permission_denied`. That case may be skipped, and only when the factory reports `permission_denied: false`. This matches the existing allowed skip for `denied_path_is_permission_denied`.
5. WHEN the Windows_Platform tests run the Contract_Suite through the VM_Harness, every watch case SHALL pass, except a case skipped because a capability named in criterion 2 is absent, with the skip reason recorded in the suite report (story S9).
6. THE EFL SHALL remove the contract case `watch_is_unsupported` from the suite registration, from the module's case table, and from the suite's own case-list tests. On completion, the list of all cases SHALL hold 30 names in run order (the 19 existing names, minus `watch_is_unsupported`, plus the twelve watch cases). The list of cases that need a capability SHALL hold the 5 existing names plus the 10 watch cases of criterion 2. The module's case table SHALL list each watch case with its needed capabilities.
7. THE EFL SHALL replace the provider test `watch_on_an_own_path_is_unsupported_and_never_calls_the_platform` with `watch_without_platform_support_is_unsupported_watch`, and no test with the old name SHALL remain. THE replacement test SHALL use a test double that keeps the default `PlatformFs::watch`. It SHALL assert that `watch` of an existing in-scope directory with `recursive: false` returns `EngineError::Unsupported` with operation exactly `watch` (Requirement 3.13).
8. THE existing case `foreign_provider_path_never_reaches_platform` SHALL continue to cover `watch` on a foreign directory. It SHALL call `watch` with `recursive: false` and with `recursive: true`, and SHALL assert `EngineError::InvalidPath` for both calls. It SHALL also assert that the counting decorator records zero Platform calls and that `watches_opened()` stays 0 (Requirement 3.1).
9. IF a watch case observes no expected event or end of stream within 5 s, THEN THE Contract_Suite SHALL fail that case with a message that begins with ``contract case `<name>` failed`` and names the missing event, and SHALL NOT wait longer than 5 s for that event.
10. THE watch cases SHALL make every change to the fixture through `FixtureFactory::apply` on the factory's undecorated environment, so that the same case body runs unchanged on the Fake_Platform and on real disks.

### Requirement 25: Property-based tests

**User Story:** As the maintainer, I want the merge, timing, identity and queue rules checked against generated inputs, so that edge cases that hand-written tests miss are caught.

#### Acceptance Criteria

1. THE EFL test suite SHALL include at least one property test, written with `proptest`, for each of Properties 1 to 10 and Property 12 of `design.md` §15, and each such test SHALL fail when any generated case violates its property.
2. THE generators for the property tests of Properties 1 to 6 and Property 8 SHALL produce all of the following:
   - An initial name set of 0 to 16 names, drawn from a pool of 24 distinct names.
   - A sequence of 0 to 64 model operations: create, write, remove, rename within the directory, rename over an existing name, move out, and move in. Each operation must be valid for the model state that the earlier operations leave: create and move in target an absent name; write, remove, and move out target a present name; rename within the directory moves a present name to an absent name; rename over an existing name moves a present name onto a different present name.
   - A split of the resulting Raw_Events into consecutive arrival batches of 1 to 16 Raw_Events each. The two halves of one rename may fall into different batches, with Raw_Events on other names between them.
   - A gap of 0 to 2 × Max_Latency between consecutive batches.
   - An Effective_Debounce of 10 ms through 2000 ms in whole milliseconds.

   The generator for the Property 7 test SHALL produce a requested `debounce_ms` of any `Option<u64>` value, including `None`.
3. WHILE a property test exercises the Coalescer (Properties 1 to 6 and Property 8), THE test SHALL take one base `Instant` at its start and SHALL compute every later `Instant` it passes to the Coalescer as that base plus a generated offset. The test SHALL read no clock after taking the base `Instant`, and SHALL NOT sleep.
4. THE Linux_Platform tests SHALL include a `proptest` property test for Property 11. For every generated `i32` errno value, the watch error mapping of inotify initialisation and the watch error mapping of `inotify_add_watch` SHALL each return a `PlatformError` without panicking.
5. EACH property test SHALL carry, directly above the test function, a comment of the form `Feature: engine-watch, Property N: <title>`, where `N` is a number from 1 to 12 and `<title>` matches the heading of Property `N` in `design.md` §15 exactly. Every one of Properties 1 to 12 SHALL be named by at least one such comment.
6. THE property tests of criteria 1 and 4 SHALL each run at least 100 generated cases under `cargo test --workspace`, with no environment variable or command-line flag set.
7. WHEN the Property 11 test runs, THE test SHALL also check `ENOSPC`, `EMFILE`, and `ENFILE` explicitly, alongside the generated values. THE test SHALL fail if either mapping turns any of those three into `IoKind::DiskFull`, or into any `PlatformError` other than an `Io` error of kind `Other`.
8. THE generator for the Property 5 test SHALL produce two kinds of Window. The first kind holds the sequences of criterion 2 with one `Overflow` inserted at a generated position. The second kind holds no `Overflow` and touches 4097 to 4160 distinct names.

### Requirement 26: Unit and platform tests

**User Story:** As the maintainer, I want the specific rules and the platform edge cases covered by named tests, so that a regression points at the rule it broke.

#### Acceptance Criteria

1. THE EFL SHALL include unit tests of `effective_debounce`. With `LocalFsConfig::default()`, they SHALL assert that `None` yields 100 ms, `Some(0)` yields 10 ms, `Some(9)` yields 10 ms, `Some(10)` yields 10 ms, `Some(250)` yields 250 ms, `Some(2000)` yields 2 s, `Some(2001)` yields 2 s, and `Some(u64::MAX)` yields 2 s without panicking. With `watch_debounce_max` set to 5 ms, they SHALL assert that `Some(1000)` yields 10 ms, because the upper bound is the larger of `watch_debounce_max` and 10 ms (Requirement 4.2 to 4.4 and 4.13).
2. THE EFL SHALL include exactly one Coalescer unit test for each row of the "common sequences" table and of the rename table in `design.md` §8.3, and each test's name SHALL identify its row. Each test SHALL push the row's Raw_Event sequence into one Window and flush it, using a preceding flushed Window for the parts of a row that state an earlier delivery. Each test SHALL then assert that the Flush's Net_Changes equal exactly the row's result, with no further Net_Change, and that a row whose result is a rescan yields exactly one rescan.
3. THE EFL SHALL include delivery unit tests. Each test SHALL use a Platform whose `lstat` returns a scripted result. The tests SHALL assert the following:
   - An upsert whose `lstat` returns `NotFound` yields exactly one `Removed` and no `Created` or `Modified` for that name.
   - A rename whose destination `lstat` returns `NotFound` yields exactly one `Removed` carrying the source name's id and path.
   - A delete yields `Removed` with zero Platform calls.
   - An `lstat` error other than `NotFound` (for example `PermissionDenied`) yields exactly one `RescanRequired` carrying the Watched_Directory in place of every event of that Flush.
   - Every delivered id equals the id that `list`'s rule derives from the Provider id, the Canonical_Directory, and the name.
   - Every delivered path equals the Watched_Directory joined with the name.
4. THE EFL SHALL include open-path unit tests that record Platform calls with `CountingPlatform`. The tests SHALL assert the following:
   - A watch with `recursive: true` returns `EngineError::Unsupported` with operation `watch.recursive` and records zero Platform operations.
   - A watch on a foreign-provider path returns `EngineError::InvalidPath` and records zero Platform operations.
   - A watch on a file returns `EngineError::NotDirectory` carrying the Watched_Directory in the caller's spelling and records no `PlatformOp::Watch`.
   - A Platform returning `PlatformError::Unsupported { operation: "watch.network_filesystem" }` yields `EngineError::Unsupported` whose operation is exactly `watch.network_filesystem`, with no `watch: ` prefix.
5. THE Linux_Platform tests SHALL include an overflow test that opens a Platform_Watch through `PlatformFs::watch` on a temporary directory. The test SHALL create 17 000 files in it, which is more than the default `fs.inotify.max_queued_events` of 16 384, without calling `next_events` during creation. The test SHALL then call `next_events` repeatedly with a finite timeout and pass only if a `RawWatchEvent::Overflow` is returned within 5 s.
6. THE Linux_Platform tests SHALL include the following three tests:
   - Renaming the watched temporary directory SHALL make `next_events` return `WatchedGone { reason: Moved }` as the last event of its vector within 5 s.
   - Removing the watched temporary directory SHALL make `next_events` return `WatchedGone { reason: Deleted }` as the last event of its vector within 5 s.
   - Mountinfo text given to the pure mountinfo helper of Requirement 19.13 SHALL be classified as a network filesystem exactly when the longest mount point that is a prefix of the directory has a type in the existing network filesystem set. The test input SHALL include a local mount nested under a network mount, and a mount point that contains an escaped space.
7. THE Windows_Platform tests, run through the VM_Harness, SHALL include tests that, while a watch is open, rename the Watched_Directory, delete the Watched_Directory, rename its parent, and delete its parent, each in a fresh fixture. Renaming and deleting the Watched_Directory, and deleting its parent, SHALL succeed without a sharing violation, and the stream SHALL then yield `RescanRequired` with the Watched_Directory followed by `None` within 5 s. Renaming the parent SHALL be refused with a permission error while the watch is open, and the test SHALL assert that refusal and that the stream keeps running afterwards (VM item V2, observed on Windows 11 build 26300).
8. THE EFL SHALL include Coalescer deadline unit tests that use synthetic `Instant` values, do not sleep, and use an Effective_Debounce `d` of 100 ms. The tests SHALL assert the following:
   - With no pending Raw_Event, `deadline()` is `None` and the Window is not due.
   - After one push at `t0`, `deadline()` equals `t0 + d`, the Window is not due at `t0 + d − 1 ms`, and it is due at `t0 + d`.
   - With pushes every `d / 2` from `t0`, the Window is due at `t0 + 10 × d`.
   - A push of `Overflow` or `WatchedGone` at `t1` makes the Window due at `t1`.
   - After a Flush that carries over a name under Requirement 6.6, `deadline()` is `Some`.
9. THE EFL SHALL include Watch_Stream unit tests on the Fake_Platform wrapped in `GatedPlatform`. The tests SHALL assert the following:
   - A second `close()` returns without panicking.
   - `next()` after `close()` returns `None`.
   - `close()` returns within 1 s while the Watch_Thread is blocked in `next_events`; this test bound is ten times the 100 ms contract bound of Requirement 17.1, under Requirement 27 criterion 8.
   - After a `WatchHandle` is dropped, `watch_drops()` reaches 1 within 5 s.
10. THE Windows_Platform tests SHALL include, run through the VM_Harness, the following tests:
    - Setting the hidden attribute with `attrib +h` on an existing file in the Watched_Directory SHALL yield, within 5 s, exactly one `Modified` for that file whose `Entry.hidden` is true.
    - The `notify` event mapping SHALL produce the following results:
      - an event with `need_rescan()` maps to `Overflow`;
      - `Remove` of the Canonical_Directory maps to `WatchedGone { Deleted }`;
      - `Create` maps to `Created`, and any other `Remove` maps to `Removed`;
      - `Modify(Name(From))` followed by `Modify(Name(To))` maps to `MovedFrom` and `MovedTo` with equal keys;
      - `Modify(Name(To))` with no remembered key maps to `MovedTo` with a fresh key;
      - any other `Modify` maps to `Modified`;
      - `Access` events, and `Other` events that do not request a rescan, are dropped;
      - an event whose path's parent is not the Canonical_Directory maps to `Overflow`;
      - an error with raw OS error 1 maps to `PlatformError::Unsupported { operation: "watch.filesystem" }`.

### Requirement 27: Test timing and matching discipline

**User Story:** As a maintainer running tests on loaded machines, I want watch tests that never depend on exact timing or order, so that they fail only when behaviour is wrong.

#### Acceptance Criteria

1. WHEN a watch test waits for an expected event or for end of stream (`next()` returning `None`), THE watch test SHALL stop waiting at the first matching result or 5 s after the triggering change or call completed, whichever comes first (story S11). A watch test is any test that opens a watch through the Provider or opens a Platform_Watch directly; Coalescer tests are excluded because they use synthetic time under Requirement 25.3.
2. THE watch tests SHALL compare a result of more than one event either as a multiset of events, counting each distinct event, or as the map that the Apply_Rule produces from those events. Before comparing, they SHALL remove any `Modified` event for a subdirectory entry that no change in the test targeted (Requirement 12.5). They SHALL compare entry lists only after sorting both lists by native name, and SHALL NOT assert the delivery order of events for different names (story S11).
3. WHEN a watch test checks asynchronous release through `watch_drops()`, `open_watches()`, the count of `anon_inode:inotify` links, or the count of `morph-watch` threads, THE watch test SHALL re-check the value until it equals the expected value or 5 s have passed since `close()` or drop returned. It SHALL NOT decide pass or fail from a single check made right after `close()` or drop.
4. THE watch tests SHALL create each on-disk fixture at test time in a fresh temporary directory that no other test uses. They SHALL remove that directory when the test ends, whether the test passes or fails.
5. IF the 5 s limit of criterion 1 or criterion 3 passes without the awaited result, THEN THE watch test SHALL fail with a message that names the awaited event, end of stream, or counter value, and lists the events received up to that point.
6. WHEN a watch test asserts that no event names a given entry (Requirements 5.13, 5.14, and 12.4), THE watch test SHALL collect events until 5 s have passed since the change completed or until the stream ends, whichever comes first. It SHALL fail if any collected event has an `id` or `path` that refers to that entry.
7. WHEN a watch test needs two changes to fall in different Windows (an Isolated_Change, or a file whose `Created` was delivered in an earlier Window as in Requirement 7.4), THE watch test SHALL wait under criterion 1 for the event of the first change before making the second. It SHALL NOT use a fixed sleep instead of that wait.
8. WHERE a watch test checks an upper wall-clock bound below 1 s, such as the 100 ms of Requirement 17.1, THE watch test SHALL assert against 1 s, ten times that contract bound, so that a loaded machine does not cause false failures; the contract bounds themselves stay as the requirements state them. THE burst test of Requirement 5.8 (contract case `watch_merges_a_burst`) SHALL open its watch with `debounce_ms: Some(1000)`, so that the 50 writes fall well within one Window.

### Requirement 28: Dependencies and manifests

**User Story:** As a reviewer, I want every new dependency pinned to a checked version and limited to the crate that needs it, so that the dependency graph stays small and the inward-pointing architecture holds.

#### Acceptance Criteria

1. THE `[workspace.package]` table of the root `Cargo.toml` SHALL set `rust-version = "1.91"`, replacing the previous value `"1.85"`, because `notify` 9.0 declares a minimum Rust version of 1.91 (D2).
2. THE `[workspace.dependencies]` table of the root `Cargo.toml` SHALL contain the entries `notify = { version = "9.0", default-features = false }` and `rustix = { version = "1.1", features = ["fs", "event"] }`, so that `Cargo.lock` resolves `notify` to a 9.x release and `rustix` to a 1.x release no lower than 1.1. The existing `tokio = { version = "1.54", default-features = false }` entry SHALL stay unchanged.
3. THE `engine-platform-linux` manifest SHALL declare `rustix.workspace = true` only in the `[target.'cfg(target_os = "linux")'.dependencies]` table. It SHALL give `rustix` no version or features of its own, and SHALL NOT declare `rustix` in `[dependencies]` or declare `notify` in any table.
4. THE `engine-platform-windows` manifest SHALL declare `notify.workspace = true` only in the `[target.'cfg(windows)'.dependencies]` table, SHALL give `notify` no version or features of its own, and SHALL NOT declare `rustix` in any table. Its `windows-sys` entry SHALL keep version `0.61.2` and exactly the features `Win32_Storage_FileSystem` and `Win32_System_WindowsProgramming`.
5. THE `tokio` entry in the `[dependencies]` table of the `engine-fs-local` manifest SHALL enable exactly the features `rt` and `sync`. The `testing` feature SHALL enable no tokio feature other than `tokio/time`. The tokio features of its `[dev-dependencies]` SHALL stay `rt-multi-thread`, `macros`, and `time`. The manifest SHALL declare neither `notify` nor `rustix`.
6. THE feature SHALL change files under `crates/engine-core/src/` only in doc comments (`///` and `//!`), and SHALL add, remove, or alter no item, signature, type, or function body there. The only other `engine-core` changes allowed are the Policy_Test file of Requirement 1.8 and the `[lints]` table of Requirement 1.3. The `engine-core` manifest SHALL gain no dependency or dev-dependency.
7. THE public items of `engine-fs-local`, `engine-platform-linux`, and `engine-platform-windows` SHALL contain no type from `notify` or `rustix`, no `OwnedFd`, `BorrowedFd`, or `RawFd`, and no Windows handle type, either as a field or in a signature. This makes the SPI types of Requirement 2.7 the only watch data that crosses a crate boundary.
8. THE manifest of each of the seven workspace members SHALL keep `rust-version.workspace = true` and SHALL set no `rust-version` of its own, so that every member declares 1.91.
9. THE feature SHALL add `notify` and `rustix` as described in criteria 2 to 4 and no other third-party crate, to `[workspace.dependencies]` or to any member's `[dependencies]`, target-specific dependency, or `[dev-dependencies]` table. THE feature SHALL add no tokio feature other than `sync` to any member's `[dependencies]` table.
10. WHEN `cargo tree -e normal` is run for `engine-core`, `engine-fs-local`, and `engine-platform-linux` on the `x86_64-unknown-linux-gnu` target, THE output SHALL contain no `notify` crate. THE output for `engine-core` and `engine-fs-local` SHALL also contain no `rustix`, `engine-platform-linux`, or `engine-platform-windows` crate, so that dependencies point only inward.

### Requirement 29: Verification and quality gates

**User Story:** As the maintainer, I want the change verified on Linux in CI and on Windows through the existing virtual machine, with results reported as observed, so that "done" means it was actually run on both systems.

#### Acceptance Criteria

1. WHEN the change is described as done, THE verification report SHALL state the observed exit status of each of `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`, run locally on a Linux host on the commit described as done with no uncommitted changes to tracked files, together with the passed, failed, and ignored test counts printed by `cargo test`, and each of the three exit statuses SHALL be 0 (story S12).
2. WHEN the change is described as done, THE verification report SHALL state the observed exit status and the per-target summary of `./tests/vm/windows/vm.sh test`, run without a `-p` filter on the same commit as criterion 1, as the Windows verification, and that exit status SHALL be 0; a run limited with `-p` SHALL NOT count as the Windows verification (story S12).
3. THE feature SHALL add no CI job or step that runs on a Windows host or runner, in `bitbucket-pipelines.yml` or in any file under `.github/workflows/`.
4. THE feature SHALL run Windows tests only through the existing VM_Harness entry point `./tests/vm/windows/vm.sh`, and SHALL NOT reinstall Windows, re-run the one-time provisioning, boot or modify the golden image directly, or install another hypervisor.
5. WHEN the change is described as done, THE `design.md` §17 checklist SHALL record, for each of the items V1 to V10, the observed answer, the commit on which it was observed, and the VM_Harness command or test that produced it, and no item SHALL be left without a recorded answer.
6. THE Linux CI configuration in `bitbucket-pipelines.yml` SHALL keep every step it has before this feature, unchanged: `cargo test --workspace`, the Linux `cargo clippy` step with `-D warnings` over the crates it lints today, and the `cargo check` and `cargo clippy -p engine-platform-windows … -- -D warnings` steps for the `x86_64-pc-windows-gnu` target. The workspace-wide `cargo clippy` of criterion 1 is a local run on a Linux host and SHALL NOT be added to CI by this feature.
7. IF any command of criterion 1 or 2 exits with a non-zero status, or was not run on the commit described as done, THEN THE change SHALL NOT be described as done, and THE verification report SHALL name each failing or missing command and, for test commands, each failing test.
8. IF an observed answer recorded under criterion 5 differs from the assumption stated for that item in `design.md` §17, THEN THE design change named in that item's "Design impact" column SHALL be made in `design.md`, and in every requirement it affects, before the change is described as done.

### Requirement 30: Engine specification updates

**User Story:** As a reader of `engine.md`, I want the data-layer contract to describe watching as built, so that the specification and the code agree.

#### Acceptance Criteria

1. THE `docs/specs/engine.md` §4.6 SHALL contain the Apply_Rule statements required by Requirement 10 criteria 1, 2, 3, 5, 6, and 7. It SHALL also state that each event carries state to apply (the `Entry`, `EntryId`, and `VfsPath` values) together with a presentation hint (whether the event is `Created` or `Modified`, and whether it is a `Renamed`), and that a correct Consumer relies only on the state.
2. THE `docs/specs/engine.md` §5.3 SHALL state, for the Provider, each of the following:
   - (a) `debounce_ms: None` means `watch_debounce_default`, default 100 ms.
   - (b) `debounce_ms: Some(n)` is clamped to the range 10 ms through `watch_debounce_max`, default 2 s.
   - (c) `Some(0)` through `Some(9)` mean 10 ms.
   - (d) A Window is flushed no later than Max_Latency, ten times the Effective_Debounce, after it opens.
   - (e) `recursive: true` returns `Unsupported` with operation `watch.recursive` before any Platform call.
   - (f) Hidden entries are delivered like other entries, with `Entry.hidden` set, and `WatchOptions` has no field that filters them.
   - (g) A Consumer that hides hidden entries applies the rule of Requirement 11 criterion 5.
3. THE `docs/specs/engine.md` §5.4 SHALL state each of the following:
   - (a) `next()` returns `None` in exactly three cases for the Provider: on every call after `close()`; after the `RescanRequired` that follows the Watched_Directory being deleted, moved, or unmounted, or the Liveness_Probe failing; and after the single `Some(Err)` that follows a failure of the platform watch or a panic of the Watch_Thread.
   - (b) A `Some(Err(EngineError::Internal))` for an invalid name from the platform leaves the stream open.
   - (c) `close()` and drop do not block and return within 100 ms.
   - (d) The OS watch is released, and the Watch_Thread exits, within 5 s after `close()` or drop.
4. THE `docs/specs/engine.md` §6 row for E-FS-011 SHALL state that the requirement is implemented by `LocalFs` for non-recursive watches on Linux and Windows. The row's ID and requirement text SHALL stay unchanged.
5. THE `docs/specs/engine.md` §7.1 SHALL replace "Use inotify or an equivalent watcher for change notifications." with statements of the following:
   - (a) Watching uses the safe `rustix` inotify API.
   - (b) The registered mask is exactly the one in Requirement 12 criterion 1, and `IN_ACCESS`, `IN_OPEN`, and `IN_CLOSE_NOWRITE` are excluded.
   - (c) `IN_Q_OVERFLOW` produces `RescanRequired`.
   - (d) A directory on a mount whose type is in the network filesystem set returns `Unsupported` with operation `watch.network_filesystem`.
   - (e) A rename of an ancestor of the Watched_Directory, which inotify does not report, is detected by the Liveness_Probe within one `watch_liveness_interval` (default 2 s) and ends the stream after `RescanRequired`.
   - (f) Each watch uses its own inotify instance.
6. THE `docs/specs/engine.md` §7.2 SHALL replace "Use `ReadDirectoryChangesW` or an equivalent watcher." with statements of the following:
   - (a) Watching uses the `notify` 9.0 `ReadDirectoryChangesW` backend, non-recursive.
   - (b) Both overflow forms produce `RescanRequired`: a completion with zero bytes, and `ERROR_NOTIFY_ENUM_DIR`.
   - (c) `ERROR_INVALID_FUNCTION` returns `Unsupported` with operation `watch.filesystem`.
   - (d) The watched directory is opened with the share mode `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`.
7. THE `docs/specs/engine.md` §9.2 fixture item "Files that change during a watch" SHALL name `FixtureChange` together with `FixtureFactory::apply` as the fixture that provides it.
8. WHEN the engine-watch change is merged, THE `docs/specs/engine.md` §10 row for E6 SHALL carry the marker `(done)` in its Deliverable column, in the same form as the E2, E3, and E4 rows.
9. THE `docs/specs/engine.md` §11 SHALL gain at least four rows, numbered consecutively from D9, each with a non-empty Decision and Rationale. The rows SHALL record:
   - (a) The watch backends: `rustix` 1.1 inotify on Linux and `notify` 9.0 on Windows.
   - (b) Events are applied as state updates keyed by `EntryId`.
   - (c) Watching is non-recursive only, and `recursive: true` returns `Unsupported` with operation `watch.recursive`.
   - (d) The debounce defaults: 100 ms default, a clamp to 10 ms through `watch_debounce_max` (default 2 s), and a cap of ten times the debounce.

   Rows D1 through D8 SHALL remain unchanged.
10. THE `docs/specs/engine.md` §12 "Still open" list SHALL no longer contain the question "Should recursive watching be part of the first watcher implementation?", and every other question in that list SHALL remain unchanged.
11. THE `docs/specs/engine.md` §4.6 SHALL list every cause of `RescanRequired`:
    - (a) An OS watcher overflow.
    - (b) A full Provider queue to the Consumer, under Requirement 14 criterion 2.
    - (c) More than Window_Name_Cap distinct names in one Window.
    - (d) A delivery `lstat` error other than `NotFound`.
    - (e) The Watched_Directory deleted, moved, or unmounted.

    §4.6 SHALL also state that the stream ends after the `RescanRequired` for cause (e) and stays open after the others.
12. THE `docs/specs/engine.md` §5.3 SHALL no longer contain the sentence "Until change notifications are implemented, a provider may return `Unsupported` for `watch`.", and SHALL keep the statement that a provider that cannot support recursive watching returns `Unsupported`.
13. THE `docs/specs/engine.md` §12 resolved entry "`Cancelled` and capability discovery" SHALL replace the claim that capability discovery "is added in E2 as `fn capabilities(&self) -> Capabilities`" with three statements: capability discovery is not implemented; it is deferred by engine-watch decision D21; and `Unsupported` returned from `watch` is the signal that watching is unavailable. The sentence on `Cancelled` SHALL stay unchanged.

### Requirement 31: Steering updates

**User Story:** As a contributor guided by the steering files, I want them to state the watch backends and the real CI setup, so that I follow rules the code actually obeys.

#### Acceptance Criteria

1. THE row of the "Runtime stack" table in `.kiro/steering/tech.md` whose Layer cell is "Watching" SHALL name `rustix` 1.1 inotify as the Linux backend and `notify` 9.0 (RDCW backend) as the Windows backend in its Choice cell, and SHALL no longer name `notify` 8.2 or "stable line".
2. THE "Environment facts" bullet of `.kiro/steering/tech.md` that today reads "Development happens on Windows with PowerShell; CI targets both Windows and Linux." SHALL keep its statement that development happens on Windows with PowerShell, and SHALL replace "CI targets both Windows and Linux" with a statement that CI runs on Linux only and that Windows is verified through the VM_Harness (`tests/vm/windows/vm.sh`).
3. THE "Testing expectations" bullet of `.kiro/steering/tech.md` that today reads "CI runs the same suite on Linux and Windows." SHALL be replaced by a statement that CI runs on Linux only and that Windows is verified through the VM_Harness (`tests/vm/windows/vm.sh`).
4. WHEN the edits of criteria 1 to 3 are complete, `.kiro/steering/tech.md` SHALL contain no statement that CI runs on Windows or targets Windows.
5. THE version numbers named in the Watching row under criterion 1 SHALL equal the `rustix` and `notify` versions that the root `Cargo.toml` declares under Requirement 28 criterion 2 (`1.1` and `9.0`).
6. THE feature SHALL change no line of `.kiro/steering/tech.md` other than those of criteria 1 to 3, including its front matter. Within the Watching row, it SHALL change only the Choice cell, and SHALL keep the Layer cell and the Notes cell ("Change notifications only after the read path is stable") unchanged. THE feature SHALL change no other file under `.kiro/steering/`.

### Requirement 32: Superseded parts of the engine-fs-local spec

**User Story:** As a reader of the earlier engine-fs-local spec, I want the parts that watching replaced marked as superseded, so that I know which text no longer applies without losing the record of what was decided then.

#### Acceptance Criteria

1. THE `.kiro/specs/engine-fs-local/requirements.md` SHALL contain a superseded marker on the line directly below the heading "### Requirement 15: Watch placeholder", and SHALL keep that heading, its user story, and its criteria 1 and 2 word for word. A superseded marker is added text that says the marked item is superseded and names the `engine-watch` spec.
2. THE `.kiro/specs/engine-fs-local/design.md` SHALL mark two bullets with a superseded marker, either appended to the bullet's own line or placed on the line directly after it, and SHALL keep each bullet's text word for word. The bullets are the out-of-scope bullet "Change notification (E6). `watch()` returns `Unsupported`." and the follow-up bullet "E6: `PlatformFs::watch` and the event conversion described above."
3. THE `.kiro/specs/engine-fs-local/requirements.md` Requirement 3 "Scope enforcement" SHALL stay unchanged byte for byte and SHALL carry no superseded marker, because its foreign-path rule for `watch` stays true under engine-watch Requirement 3 criterion 1.
4. THE feature SHALL change `.kiro/specs/engine-fs-local/requirements.md` and `.kiro/specs/engine-fs-local/design.md` only by adding the superseded markers of criteria 1, 2, 5, 6, and 8. Deleting those markers SHALL restore each file byte for byte to its content before the feature. Every other file under `.kiro/specs/engine-fs-local/`, including `tasks.md`, SHALL stay unchanged byte for byte.
5. THE `.kiro/specs/engine-fs-local/design.md` SHALL contain a superseded marker on the line directly below the heading "### `watch(path, options)`". That marker SHALL apply to the whole section up to the next heading, and the section's text SHALL be kept word for word.
6. THE `.kiro/specs/engine-fs-local/design.md` SHALL append a superseded marker to the last cell of four table rows, without changing any existing cell text. The rows are the contract-case row `watch_is_unsupported`, the traceability row "12 Watch", the decision row "21 | Watch SPI hook", and the decision row "22 | tokio features" (superseded because `engine-fs-local` gains the tokio feature `sync` under Requirement 28 criterion 5).
7. THE feature SHALL leave every file under `.kiro/specs/plugin-runtime/`, `.kiro/specs/engine-platform-linux/`, and `.kiro/specs/engine-platform-windows/` unchanged byte for byte.
8. THE `.kiro/specs/engine-fs-local/requirements.md` SHALL contain a superseded marker on the line directly after the "Out of scope" sentence of its Introduction ("Out of scope: OS syscalls (E3/E4), change notification (E6), sorting, caching, UI, plugins, and any change to `engine-core`."). That marker SHALL state that only the item "change notification (E6)" is superseded by the `engine-watch` spec, and the sentence SHALL be kept word for word.

### Requirement 33: Crate documentation and manifest comments

**User Story:** As a reader of the source, I want crate docs and manifest comments that describe the shipped behaviour, so that no comment contradicts the code.

#### Acceptance Criteria

1. THE `engine-fs-local/src/lib.rs` crate documentation SHALL contain no heading `Watching (planned for E6)` and no text stating that `Vfs::watch` returns `Unsupported` for every path in scope or proposing a future SPI shape. In their place it SHALL contain a `Watching` section that names each of these steps of the watch pipeline: the scope check; `recursive: true` returning `Unsupported("watch.recursive")`; opening on the Canonical_Directory; one Watch_Thread per open watch; debouncing with a default of 100 ms clamped to 10 ms through `watch_debounce_max`; merging per name within a Window; one `lstat` per delivered name at delivery; the bounded queue of Queue_Capacity events; `RescanRequired` on overflow or a full queue; and end of stream after the Watched_Directory is gone or after a fatal error.
2. THE `engine-fs-local/src/provider.rs` module documentation SHALL contain no sentence stating that `watch` returns `Unsupported` after the scope check. THE `LocalFs::watch` method SHALL carry a `///` doc comment that states: the scope check; `recursive: true` returning `Unsupported("watch.recursive")` with no platform call; `NotFound`, `NotDirectory` and `PermissionDenied` for a missing, non-directory or unreadable path; a platform `Unsupported` operation passed through without a `watch: ` prefix; and `Ok(WatchHandle)` for an existing, readable directory in scope.
3. THE comment on tokio features in `engine-fs-local/Cargo.toml` SHALL state that normal builds keep tokio at `rt` and `sync`, and SHALL still state that `tokio/time` is enabled by the `testing` feature only.
4. THE `engine-platform-linux/src/lib.rs` crate documentation SHALL describe six synchronous SPI methods instead of five. Its SPI method table SHALL contain a `watch` row naming `rustix` inotify, eventfd and poll. It SHALL replace the sentence "no runtime dependency beyond `engine-core` and `engine-fs-local`" with a sentence that names `rustix` as a dependency and states that the crate still contains no `unsafe` code.
5. THE `engine-platform-windows/src/lib.rs` crate documentation SHALL describe six syscall-level operations including `watch`, instead of five. Its Invariants list SHALL state that `unsafe` remains permitted in `volumes` only, and that watching uses `notify`, whose `unsafe` code lives in that dependency and not in this crate.
6. THE `engine-core/src/vfs/mod.rs` documentation of `WatchHandle::next` SHALL replace "or `None` once the watch is closed" with the three cases in which `next` returns `None`: after `close()`; after the stream has ended following its `RescanRequired` because the Watched_Directory is gone; and after a fatal error following its `Some(Err)`.
7. THE "Obligations on a `PlatformFs` implementation" list in `engine-fs-local/src/lib.rs` SHALL include the Platform_Watch obligations of Requirement 2 criterion 26. Its obligation that no handles, descriptors or OS types escape SHALL name a Platform_Watch alongside a `DirCursor` as the only values that may hold an OS handle internally, and SHALL state that every Raw_Event is plain data.
8. THE `testing` entry in the Features section of `engine-fs-local/src/lib.rs` SHALL list `FixtureChange` and `apply_on_disk`, in addition to the items it lists today (`FakePlatform`, `CountingPlatform`, `GatedPlatform`, the fixture API and `run_contract_suite`).
9. THE "The SPI is synchronous" invariant in `engine-fs-local/src/lib.rs` SHALL state that `PlatformWatch` methods, and the `lstat` and `canonicalize` calls made for an open watch, run on that watch's Watch_Thread and not on the tokio blocking pool, while every other `PlatformFs` call still runs on `tokio::task::spawn_blocking` threads.
