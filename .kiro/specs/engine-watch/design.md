# Design Document: engine-watch (slice E6, Jira MOR-15)

**Status:** Approved, design-first. Requirements are in `requirements.md`; tasks are derived from both.
**Crates touched:** `engine-fs-local`, `engine-platform-linux`, `engine-platform-windows`, workspace manifests. `engine-core` public API is unchanged (docs only).
**Last updated:** 2026-11-22

Labels used throughout, as the collaboration guide asks:

- **Decided** — fixed by the maintainer, or already in code or a merged spec.
- **Recommendation** — this design's proposal, with the reason. Items marked **⚑ confirm** need the maintainer's answer before implementation.
- **Unverified** — a claim not yet observed on a real system. Each one is on the VM checklist (§17).

Abbreviations, expanded once: **SPI** (Service Provider Interface — the internal `PlatformFs` trait the platform crates implement), **EFL** (`engine-fs-local`), **RDCW** (`ReadDirectoryChangesW`, the Windows call that reports directory changes), **inotify** (the Linux kernel facility for the same job), **MSRV** (Minimum Supported Rust Version), **AC** (acceptance criterion), **PBT** (property-based testing), **VM** (the Windows virtual machine test harness under `tests/vm/windows/`), **CI** (continuous integration), **fd** (file descriptor, a Linux handle number).

Section numbers used in cross-references (§N): 1 Overview · 2 The story, quoted · 3 Architecture · 4 Backend choice · 5 Components and Interfaces · 6 Data Models · 7 Opening a watch · 8 The watch thread · 9 Error Handling · 10 Linux and Windows specifics · 11 Test infrastructure · 12 Lint setup · 13 Breakage and impact · 14 Testing Strategy · 15 Correctness Properties · 16 Decisions · 17 Windows VM verification checklist · 18 Documentation changes · 19 Dependencies · 20 What to remember. Subsections keep their numbers (for example §8.3).

---

## Overview

Today `LocalFs::watch` checks that the path belongs to the provider and then returns `EngineError::Unsupported("watch")` (`crates/engine-fs-local/src/provider.rs:279`). This slice makes it return a working `WatchHandle` that produces `engine_core::ChangeEvent`s on Linux and Windows, so a view can refresh a folder without polling.

### 1.1 Watching a folder, in plain terms

A program can ask the operating system (OS) to be told when a directory changes. The OS answers with a stream of small notices such as "`report.txt` was created" or "`a.txt` was renamed to `b.txt`". Three facts shape everything below:

1. **Notices are advisory.** They say *that* something changed, not the new state. To show the new size of `report.txt`, the engine must ask for its metadata again (`lstat`).
2. **Notices come in bursts.** Saving one file in an editor can produce five or more notices within a few milliseconds. Collapsing a burst into one event is called **coalescing** or **debouncing**.
3. **Notices can be lost.** The OS keeps them in a fixed-size queue. When the queue fills, it drops them and reports an **overflow**. The only correct response is "re-read the whole directory", which the engine expresses as `ChangeEvent::RescanRequired`.

```text
User saves notes.md in an editor, inside a watched folder /home/ana/papers
  1. Editor writes .notes.md.swp, then renames it over notes.md
  2. Kernel queues: CREATE .notes.md.swp, MODIFY x3, MOVED_FROM .notes.md.swp, MOVED_TO notes.md
  3. Platform crate reads the queue and turns each notice into a RawWatchEvent (plain data)
  4. EFL collects raw events for 100 ms of quiet, then merges them per name
  5. Net effect: .notes.md.swp appeared and vanished (nothing); notes.md was replaced (one upsert)
  6. EFL stats notes.md once and sends one upsert to the view: ChangeEvent::Created { entry }, because
     the first notice for notes.md is MOVED_TO (inotify reports no removal of the old file); entry.id
     equals the old notes.md id, so the view replaces the entry (§6.1 treats Created and Modified alike)
```

### 1.2 What changes, in one paragraph

The SPI gains `PlatformFs::watch(dir) -> Box<dyn PlatformWatch>`, a synchronous, pull-style event source shaped like the existing `DirCursor`. The Linux crate implements it with the safe `rustix` inotify API. The Windows crate implements it by adapting the `notify` crate's RDCW backend, which keeps our code free of new `unsafe`. EFL owns everything portable: scope checks, the directory check, a dedicated watch thread per handle, rename pairing, merging, the `lstat` at delivery, identity, the bounded queue to the async consumer, and error mapping. The fake platform gains scripted changes so the contract suite can test watching without the OS.

---

## The story, quoted

The story file lives in an untracked directory, so the relevant text is quoted here.

> **Summary.** The engine reads directories on both platforms, but `watch` still returns `Unsupported`. That is the placeholder `engine.md` §5.3 allows until notifications exist. This story makes `Vfs::watch` produce real `ChangeEvent`s from `LocalFs` on Linux and Windows. The UI and plugins can then refresh a folder without polling.
>
> **Scope.** (1) Spec first […] Update `engine.md` §5.3 and §12 to match. (2) Add a watch method to `PlatformFs` that yields raw platform events. `engine-fs-local` turns them into `ChangeEvent` and handles debouncing […]. (3) Linux: build on inotify or an equivalent. Map queue overflow to `RescanRequired`. (4) Windows: build on `ReadDirectoryChangesW` or an equivalent. Map buffer overflow to `RescanRequired`. (5) `LocalFs::watch`: return a working `WatchHandle` for paths in scope. Out-of-scope paths are still rejected by `check_scope`. (6) Fake provider: support scripted events so the contract suite can test watch behaviour without depending on the OS.
>
> **Out of scope.** Live refresh in the UI or plugins (plugin-runtime task 19) · Exposing watch through the Lua plugin API · Non-local or remote providers · The cancellation, long-path and large-directory hardening tracked in the E7 story (`MOR-16`).

### 2.1 Acceptance criteria: original and reworded

Several story ACs cannot be met as written. The reworded form is what requirements and tests will use.

| # | Story AC (quoted) | Reworded AC | Why |
|---|---|---|---|
| S1 | "Creating, modifying, removing or renaming an entry in a watched directory produces `Created`, `Modified`, `Removed` or `Renamed` respectively." | An **isolated** create, modify, remove or rename (no other change to the same names within the debounce window) produces exactly one `Created`, `Modified`, `Removed` or `Renamed`. Overlapping changes produce the merged result of §8.3. | Debouncing merges by design; "create then delete within 100 ms" must produce nothing. |
| S2 | "Every `EntryId` and `VfsPath` in an event equals what `list` or `stat` returns for the same entry." | Every `Entry` in `Created`, `Modified` and `Renamed.new_entry` equals, in `id` and `path`, what `list` returns for that entry after the change. The `id`/`path` in `Removed` and `Renamed.old_*` equal what `list` returned for that entry **before** the change. | A removed entry cannot be listed or statted afterwards. |
| S3 | "Watcher overflow produces `RescanRequired { path }` on both platforms." | Kept. Also: a slow consumer that lets the engine's own queue fill receives `RescanRequired` instead of unbounded memory growth. | Two queues can overflow: the OS's and ours. |
| S4 | "Events for the same path within `debounce_ms` are merged into one." | Within one delivery window (§8.2), each name appears in **at most one** event, computed by the merge rules of §8.3. A `Renamed` counts for both of its names. A window closes after `debounce` of quiet, or at the latest `10 × debounce` after it opened. | Needs explicit rules; `Renamed` spans two paths; a pure trailing-edge debounce never fires under continuous writes. |
| S5 | "Deleting or renaming the watched directory itself behaves as the spec defines, and a test covers it." | Deleting, renaming or unmounting the watched directory produces `RescanRequired { path: watched }` followed by end of stream (`None`), within 5 s. A contract test covers delete and rename. | Defined in §8.7. |
| S6 | "`recursive: true` either works or returns `Unsupported`, as the spec decides." | `recursive: true` returns `Unsupported { operation: "watch.recursive" }` before any platform call. | Decision D3. |
| S7 | "Dropping a `WatchHandle` releases the OS watch. Calling `close()` twice is harmless. A test shows that no watcher thread or handle is left behind." | `close()` and drop never block. After either, the OS watch is released and the watch thread exits **within 5 s**; tests wait for this with a deadline. `close()` twice is harmless. A decorator counter proves release on every platform; a Linux-only test in its own test binary proves no inotify fd and no `morph-watch` thread remain. | `close()` is synchronous and often called from async code, so it cannot join a thread; release is therefore asynchronous. Process-wide counts are unreliable under cargo's parallel tests. |
| S8 | "Watching never blocks the async runtime." | Kept. Opening runs on the blocking pool; `next()` awaits a channel; `close()` sets a flag and wakes the thread. | — |
| S9 | "Watch cases are added to the contract suite and run against the fake provider, Linux and Windows." | Kept. Windows runs only through the VM harness (D-ci). | — |
| S10 | "The 'files that change during a watch' fixture from §9.2 exists." | Kept, as `FixtureChange` plus `FixtureFactory::apply` (§11). | — |
| S11 | "Tests wait for events with timeouts and never assume exact timing or ordering. Expected and actual events are sorted or matched as sets." | Kept. | — |
| S12 | "`cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass on Linux and on Windows." | Kept. Linux in CI and locally; Windows through `./tests/vm/windows/vm.sh test`. | D-ci. |
| S13 | "The spec is merged and every open decision below is recorded in it." | Kept: §15 records every decision. | — |

---

## Architecture

### 3.1 Crates and responsibilities

```mermaid
graph TD
    APP[app / plugin-host<br/>out of scope here] -->|Vfs::watch, WatchHandle::next| EFL
    subgraph engine-core [engine-core — contracts only, unchanged API]
        VFS[Vfs trait, WatchHandle, WatchStream]
        DTO[ChangeEvent, WatchOptions, Entry, EntryId, VfsPath]
    end
    subgraph EFL [engine-fs-local]
        LFS[LocalFs::watch<br/>scope, recursive, directory check]
        PUMP[watch thread 'morph-watch'<br/>pairing, merge, lstat, identity]
        COAL[Coalescer<br/>pure, no I/O]
        CHAN[bounded tokio mpsc]
        STREAM[LocalWatchStream: WatchStream]
        SPI[spi: PlatformFs::watch,<br/>PlatformWatch, WatchWaker, RawWatchEvent]
        FAKE[testing: FakePlatform scripted changes,<br/>FixtureChange, contract cases]
    end
    subgraph LIN [engine-platform-linux]
        LW[LinuxWatch<br/>rustix inotify + eventfd + poll]
    end
    subgraph WIN [engine-platform-windows]
        WW[WindowsWatch<br/>adapter over notify 9 RDCW backend]
    end
    EFL --> engine-core
    LIN --> SPI
    WIN --> SPI
    LFS --> PUMP
    PUMP --> COAL
    PUMP --> CHAN --> STREAM
    PUMP -->|next_events, lstat, canonicalize| SPI
```

Dependencies keep pointing inward: platform crates → EFL → `engine-core`. No OS handle, fd or `notify` type crosses a crate boundary; `RawWatchEvent` is plain data (`OsString` names and integer keys).

| Crate | Owns | Does not own |
|---|---|---|
| `engine-core` | `ChangeEvent`, `WatchOptions`, `WatchHandle`, `WatchStream` (all exist) | Any watcher code |
| `engine-fs-local` | `LocalFs::watch`, SPI types, debounce, rename pairing, merge, delivery `lstat`, identity, bounded queue, error mapping, liveness probe, fake platform, contract cases | OS calls |
| `engine-platform-linux` | `LinuxWatch`: inotify instance, mask, raw event translation, errno mapping, network-mount refusal | Merging, timing, identity |
| `engine-platform-windows` | `WindowsWatch`: `notify` configuration, `notify::Event` → `RawWatchEvent`, rename-half keying, error mapping | Merging, timing, identity |

### 3.2 Data flow from OS notice to `ChangeEvent`

```mermaid
sequenceDiagram
    participant C as Caller (async)
    participant L as LocalFs
    participant B as blocking pool
    participant P as PlatformFs
    participant T as watch thread (std)
    participant W as PlatformWatch
    participant Q as bounded channel

    C->>L: watch(path, options)
    L->>L: check_scope, recursive? → Unsupported
    L->>B: open (spawn_blocking)
    B->>P: canonicalize(path), lstat(canonical) is Directory?
    B->>P: watch(canonical) → Box<dyn PlatformWatch>
    B->>T: spawn "morph-watch" (owns W, Arc<P>)
    L-->>C: WatchHandle(LocalWatchStream)
    loop until closed / gone / error
        T->>W: next_events(max, timeout = next deadline)
        W-->>T: Vec<RawWatchEvent> (empty = timeout or wake)
        T->>T: Coalescer.push(now, events)
        alt window due
            T->>T: Coalescer.flush(now) → NetChange list
            T->>P: lstat(canonical_dir/name) per upserted name
            T->>Q: try_send(Ok(ChangeEvent)) per event
            Note over T,Q: Full → drop rest, send RescanRequired later
        end
    end
    C->>Q: next().await
    Q-->>C: Some(Ok(ChangeEvent))
    C->>T: close() → set flag + waker.wake() (never blocks)
    T->>W: drop → OS watch released
    T->>Q: drop sender → consumer then sees None
```

### 3.3 Threads per open watch

| Platform | Threads | OS resources |
|---|---|---|
| Linux | 1 (`morph-watch`, ours) | 1 inotify fd, 1 watch descriptor, 1 eventfd |
| Windows | 2 (`morph-watch`, ours; `notify-rs windows loop`, notify's) | 1 directory handle, 2 semaphores (inside `notify`) |
| Fake | 1 (`morph-watch`) | none |

Why a dedicated `std::thread` rather than `tokio::spawn_blocking`: a watch can live for hours, and the tokio blocking pool is meant for short calls. A runtime waits for its blocking tasks when it shuts down, so a long-lived loop there would hang shutdown. A plain thread also keeps time handling on `std::time`, which avoids the panic `tokio::time` raises on a runtime built without `enable_time` (gap 15).

---

## Backend choice (D1, D2)

### 4.1 Verified facts (checked 2026-11-22)

| Fact | Source |
|---|---|
| `notify` 9.0.0 published 2026-11-21, `rust_version` 1.91, edition 2024 | crates.io API |
| `notify` 8.2.0 published 2025-08-03, `rust_version` 1.77 | crates.io API |
| `rustix` 1.1.6 published 2026-10-27, `rust_version` 1.65; already in `Cargo.lock` (pulled in by `tempfile`) | crates.io API, `Cargo.lock:500` |
| `rustix::fs::inotify::{init, add_watch, remove_watch, Reader}` are safe functions; `Event` exposes `wd()`, `events()`, `cookie()`, `file_name() -> Option<&CStr>` | rustix 1.1.6 source, `src/fs/inotify.rs` |
| `rustix::event::{eventfd, poll, PollFd}` are safe | rustix 1.1.6 source |
| notify 8.2 Windows: the completion routine ignores `bytes_written`, so an overflow (success with 0 bytes) produces **no event**; `ERROR_NOTIFY_ENUM_DIR` falls into the "unknown error" arm, which logs and **silently unwatches**; deleting the watched directory unwatches silently | notify 8.2.0 source, `src/windows.rs:330-367` |
| notify 9.0 Windows: overflow in both forms (`ERROR_SUCCESS` with 0 bytes, and `ERROR_NOTIFY_ENUM_DIR`) emits an event with `Flag::Rescan`; deleting the watched directory emits `Remove(Folder)` for the watched path; other fatal errors are passed to the handler as `Err`; buffer is 64 KiB (the network limit) | notify 9.0.0 source, `src/windows.rs:50, 725-727, 943-998` |
| notify (both versions) opens the directory with `FILE_SHARE_READ \| FILE_SHARE_WRITE \| FILE_SHARE_DELETE` and does not request `FILE_NOTIFY_CHANGE_LAST_ACCESS` | notify source, `CreateFileW` and notify filter |
| notify 9.0 Windows emits rename halves as separate `Modify(Name(From))` and `Modify(Name(To))` events, never `Both` | notify 9.0.0 source, `src/windows.rs:832-833` |
| notify 9.0 Windows `Drop` sends `Stop` and wakes the loop thread; it does not join | notify 9.0.0 source, `src/windows.rs:1143-1150` |
| notify 9.0 Linux `Drop` calls `.unwrap()` on a channel send and a waker | notify 9.0.0 source, `src/inotify.rs:1845-1849` |
| notify 9.0 Linux pairs `MOVED_FROM`/`MOVED_TO` only when consecutive and then emits **three** events (`From`, `To`, `Both`); an unpaired `From` is never resolved | notify 9.0.0 source, `src/inotify.rs:619-705` |
| notify 9.0 default event mask is `CORE \| ACCESS_OPEN \| ACCESS_CLOSE`; `EventKindMask::CORE` excludes access events | notify 9.0.0 source, `src/config.rs:163-169, 266-279` |
| notify 9.0 Windows: a failure of the first `ReadDirectoryChangesW` (for example `ERROR_INVALID_FUNCTION`) is returned from `watch()` as an I/O error | notify 9.0.0 source, `src/windows.rs:569-575` |

### 4.2 Options compared

Option (a): `notify` 9.0 on both platforms. Option (b): `rustix` inotify on Linux, `notify` 9.0 on Windows. Writing our own RDCW module with `unsafe` is ruled out (D-unsafe).

| Criterion | (a) notify on both | (b) rustix on Linux + notify on Windows |
|---|---|---|
| New `unsafe` in our code | None | None. `rustix` exposes inotify, eventfd and poll as safe functions, so `engine-platform-linux` keeps `#![forbid(unsafe_code)]` |
| Fit with "platform yields raw events" | Poor on Linux: notify already pairs renames, emits `From`+`To`+`Both` for one rename, and hides the cookie behind a "tracker". EFL would have to undo notify's cooking before applying its own rules | Good: Linux hands EFL the raw kernel record (name, mask, cookie). Windows needs a small adapter either way |
| Rename pairing control | notify pairs only adjacent halves, never resolves an unpaired `From`, and emits duplicates we would have to drop | EFL pairs by cookie within the window, tolerating non-adjacent halves (inotify(7) calls pairing "inherently racy") |
| Mask control | Must set `EventKindMask::CORE`; still requests `IN_MODIFY` etc. as notify chooses | We choose the exact mask, including `IN_EXCL_UNLINK` and `IN_ONLYDIR` |
| Error mapping | `ENOSPC` arrives as `ErrorKind::MaxFilesWatch` (good); others as generic errors | We map each errno ourselves (§10) |
| Thread model | notify thread + mio poll per watcher, plus our thread | Linux: only our thread; it polls the inotify fd and an eventfd |
| Close/drop | Linux `Drop` can panic (`unwrap`) if notify's loop thread died | Drop closes two fds; cannot panic |
| MSRV | 1.91 on both | 1.91 (Windows crate); rustix 1.65 |
| Dependency weight on Linux | notify, notify-types, inotify, inotify-sys, mio, walkdir, xxhash-rust, log (new to the lockfile, except libc) | rustix (already in `Cargo.lock`), linux-raw-sys (already there) |
| Code we write | Less on Linux (adapter only) | About 300 lines more on Linux |
| Single event model on both OSes | Yes, nominally | No, but EFL normalises both into `RawWatchEvent`, which is the point of the SPI |

**Recommendation (D1, ⚑ confirm): option (b).** It is the only option that gives EFL raw cookies on Linux, avoids a panic path in `Drop`, adds no new crates to the Linux lockfile, and keeps `forbid(unsafe_code)` in the Linux crate. The extra Linux code is small and is covered by the same contract suite.

**Recommendation (D2, ⚑ confirm): `notify` 9.0, not 8.2, and raise the workspace `rust-version` from 1.85 to 1.91.** notify 8.2 loses overflow and `ERROR_NOTIFY_ENUM_DIR` silently on Windows (verified in source), so S3 cannot be met with it. The local toolchain is 1.99 and the VM's is 1.100, so nothing installed is affected; only the declared MSRV changes. Steering `tech.md` pins "notify 8.2 (stable line)" and is updated (§16).

Manifest changes (versions checked on crates.io 2026-11-22):

```toml
# Cargo.toml (workspace)
[workspace.package]
rust-version = "1.91"          # was 1.85; notify 9.0 requires 1.91 (D2)

[workspace.dependencies]
notify = { version = "9.0", default-features = false }   # Windows backend only
rustix = { version = "1.1", features = ["fs", "event"] } # Linux inotify, eventfd, poll
tokio  = { version = "1.54", default-features = false }  # unchanged

# crates/engine-fs-local/Cargo.toml
tokio = { workspace = true, features = ["rt", "sync"] }  # `sync` for the bounded mpsc

# crates/engine-platform-linux/Cargo.toml
[target.'cfg(target_os = "linux")'.dependencies]
rustix.workspace = true

# crates/engine-platform-windows/Cargo.toml
[target.'cfg(windows)'.dependencies]
notify.workspace = true        # windows-sys line unchanged; notify 9.0 also uses windows-sys ^0.61
```

`default-features = false` on `notify` drops `macos_fsevent`, which is irrelevant on Windows. Unverified: whether notify 9.0 compiles with every default feature off on `x86_64-pc-windows-gnu`; the existing CI cross type-check step answers it.

---

## Components and Interfaces

### 5.1 SPI additions (`crates/engine-fs-local/src/spi.rs`)

```rust
/// Pairs the two halves of one rename. Linux uses the inotify cookie;
/// Windows synthesises a key per watch. Only equality is meaningful.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RenameKey(pub u64);

/// Why the watched directory stopped being watchable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoneReason {
    /// The directory was deleted (`IN_DELETE_SELF`; RDCW `Remove` of the watched path).
    Deleted,
    /// The directory itself was moved (`IN_MOVE_SELF`).
    Moved,
    /// The filesystem holding it was unmounted (`IN_UNMOUNT`).
    Unmounted,
    /// The OS dropped the watch for another reason (`IN_IGNORED` without a prior cause).
    Revoked,
}

/// One notice from the OS, translated to plain data. `name` is the entry's
/// own native name: one path component, never a path, never lossy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawWatchEvent {
    Created { name: OsString },
    Modified { name: OsString },
    Removed { name: OsString },
    MovedFrom { name: OsString, key: RenameKey },
    MovedTo { name: OsString, key: RenameKey },
    /// The OS lost notices. Everything pending is unreliable.
    Overflow,
    /// The watched directory is gone. Always the last event of a watch.
    WatchedGone { reason: GoneReason },
}

/// Wakes a blocked `PlatformWatch::next_events` from another thread.
pub trait WatchWaker: Send + Sync {
    /// Never blocks. Harmless to call any number of times, and after the
    /// watch itself has been dropped.
    fn wake(&self);
}

/// A live, non-recursive watch on one directory. Dropping it releases the OS watch.
pub trait PlatformWatch: Send {
    /// Up to `max` raw events. Blocks until an event is available, `timeout`
    /// passes (`None` = no limit), or `wake` is called. An empty vector means
    /// "timed out or woken". `Err` is fatal: the caller drops the watch.
    fn next_events(&mut self, max: usize, timeout: Option<Duration>)
        -> PlatformResult<Vec<RawWatchEvent>>;

    /// A waker for this watch. Cloned `Arc`s refer to the same watch.
    fn waker(&self) -> Arc<dyn WatchWaker>;
}

pub trait PlatformFs: Send + Sync + 'static {
    // ... the five existing methods, unchanged ...

    /// Starts a non-recursive watch on `dir`.
    ///
    /// EFL passes an absolute, canonical path that `lstat` reported as a
    /// directory. The default returns `Unsupported { operation: "watch" }`,
    /// so a platform that cannot watch needs no code.
    fn watch(&self, dir: &Path) -> PlatformResult<Box<dyn PlatformWatch>> {
        let _ = dir;
        Err(PlatformError::Unsupported { operation: "watch".to_owned() })
    }
}
```

**Obligations on a `PlatformWatch`** (added to the SPI docs and the crate-level obligations list in `lib.rs`; the contract suite checks them where it can):

1. No method panics, on any input or OS reply.
2. `next_events` returns at most `max` events, and returns within 50 ms of `wake()`.
3. Names are single normal components in native form. Events for the watched directory itself carry no name and are either `WatchedGone` or dropped.
4. Lost notices are reported as `Overflow`, never dropped silently.
5. `WatchedGone` is the last event. Afterwards `next_events` returns empty vectors or `Err`.
6. Access-only notices (read, open, close-without-write, last-access time) are never reported.
7. Dropping the watch releases every OS resource and does not wait on another thread for more than a bounded, short time.
8. No OS handle, fd or third-party type escapes; everything returned is plain data.

Why pull rather than callbacks: it matches `DirCursor`, keeps the SPI synchronous (lib.rs invariant 1), and lets EFL decide when to block, which is how the debounce deadline is honoured without a timer service.

Why a default method: it keeps eight of the eleven implementors compiling unchanged (§13). The cost is that a decorator which forgets to forward would make a real platform look unsupported; §13 adds a test for exactly that.

### 5.2 EFL: `LocalFs::watch` and the stream (`crates/engine-fs-local/src/watch/`)

New private module tree:

| File | Contents |
|---|---|
| `watch/mod.rs` | `open_watch_blocking`, `LocalWatchStream`, `WatchShared` |
| `watch/pump.rs` | the `morph-watch` thread loop |
| `watch/coalesce.rs` | `Coalescer`, pure and clock-free (time is a parameter) |
| `watch/timing.rs` | `WatchTiming`, `effective_debounce` |
| `watch/deliver.rs` | `materialize` (net change → `ChangeEvent` with `lstat`) and the bounded sender |

```rust
/// What the consumer holds. Implements engine_core::WatchStream.
struct LocalWatchStream {
    rx: tokio::sync::mpsc::Receiver<Result<ChangeEvent>>,
    shared: Arc<WatchShared>,
}

/// State shared by the stream and the watch thread.
struct WatchShared {
    closed: AtomicBool,
    waker: Arc<dyn WatchWaker>,
}

#[async_trait]
impl WatchStream for LocalWatchStream {
    async fn next(&mut self) -> Option<Result<ChangeEvent>> {
        if self.shared.closed.load(Ordering::Acquire) { return None; }
        self.rx.recv().await            // None once the thread has exited and the queue is drained
    }
    fn close(&mut self) {
        // Never blocks: a flag, a wake, and closing our end of the channel.
        if !self.shared.closed.swap(true, Ordering::AcqRel) {
            self.shared.waker.wake();
        }
        self.rx.close();
    }
}

impl Drop for LocalWatchStream {
    fn drop(&mut self) { self.close(); }
}
```

`WatchHandle` already forwards `next`/`close` and drops the boxed stream, so `engine-core` needs no code change.

### 5.3 `LocalFsConfig` additions

```rust
pub struct LocalFsConfig {
    // ... existing five fields ...
    /// Debounce used when `WatchOptions::debounce_ms` is `None`. Default 100 ms.
    pub watch_debounce_default: Duration,
    /// Upper clamp for a requested debounce. Default 2 s. The lower clamp is 10 ms.
    pub watch_debounce_max: Duration,
    /// Events buffered for a consumer that is not reading. Default 256.
    pub watch_queue_capacity: usize,
    /// How often an idle watch re-checks that its directory is still where it was. Default 2 s.
    pub watch_liveness_interval: Duration,
}
```

### 5.4 Linux: `LinuxWatch` (`crates/engine-platform-linux/src/watch.rs`)

```rust
pub(crate) struct LinuxWatch {
    inotify: OwnedFd,              // inotify::init(CLOEXEC | NONBLOCK)
    wakeup: Arc<EventFdWaker>,     // eventfd(0, CLOEXEC | NONBLOCK)
    wd: i32,
    buf: Box<[MaybeUninit<u8>]>,   // 64 KiB read buffer
    backlog: VecDeque<RawWatchEvent>,
    gone: bool,
}

struct EventFdWaker(OwnedFd);
impl WatchWaker for EventFdWaker {
    fn wake(&self) { let _ = rustix::io::write(&self.0, &1u64.to_ne_bytes()); } // EAGAIN ignored
}
```

`LinuxPlatform` stays a stateless unit struct: each `watch()` call creates its own inotify instance (D16), so the existing `platform_is_stateless_send_and_sync` test stays valid.

**Watch mask:** `CREATE | DELETE | MODIFY | ATTRIB | CLOSE_WRITE | MOVED_FROM | MOVED_TO | DELETE_SELF | MOVE_SELF | ONLYDIR | DONT_FOLLOW | EXCL_UNLINK`. The kernel always adds `IN_Q_OVERFLOW`, `IN_IGNORED` and `IN_UNMOUNT`. `IN_ACCESS`, `IN_OPEN` and `IN_CLOSE_NOWRITE` are deliberately absent (gap 7): a view that re-reads a file on every event would otherwise trigger an event with its own read, forever.

| inotify bit (with a name) | `RawWatchEvent` |
|---|---|
| `IN_CREATE` | `Created` |
| `IN_DELETE` | `Removed` |
| `IN_MODIFY`, `IN_ATTRIB`, `IN_CLOSE_WRITE` | `Modified` |
| `IN_MOVED_FROM` | `MovedFrom { key: RenameKey(cookie) }` |
| `IN_MOVED_TO` | `MovedTo { key: RenameKey(cookie) }` |
| bits without a name (the directory itself, such as `IN_ATTRIB` on the watched dir) | dropped |
| `IN_Q_OVERFLOW` (wd −1) | `Overflow` |
| `IN_DELETE_SELF` | `WatchedGone { Deleted }` |
| `IN_MOVE_SELF` | `WatchedGone { Moved }` |
| `IN_UNMOUNT` | `WatchedGone { Unmounted }` |
| `IN_IGNORED` not preceded by one of the three above | `WatchedGone { Revoked }` |

Names come from `file_name()` as a `CStr`; `OsStr::from_bytes(cstr.to_bytes())` preserves non-UTF-8 bytes without `unsafe`.

**Network mounts (D15, ⚑ confirm).** inotify reports only changes made through the local kernel; on NFS, SMB/CIFS and sshfs, changes made by another machine never arrive (inotify(7)). `LinuxPlatform::roots` offers such shares as roots, so a silent watch there would look like a working one. `LinuxPlatform::watch` reads `/proc/self/mountinfo`, finds the mount with the longest mount point that is a prefix of `dir`, and returns `Unsupported { operation: "watch.network_filesystem" }` when its type is in the existing `NETWORK_FS` set (`crates/engine-platform-linux/src/roots.rs:50`). An unreadable mountinfo does not block the watch. This needs one new `pub(crate)` helper in `roots.rs` that reuses `parse_line` and `decode_mount_escapes`.

### 5.5 Windows: `WindowsWatch` (`crates/engine-platform-windows/src/watch.rs`)

```rust
pub(crate) struct WindowsWatch {
    _watcher: notify::ReadDirectoryChangesWatcher, // dropped last; Drop sends Stop, no join
    rx: std::sync::mpsc::Receiver<Msg>,
    waker: Arc<ChannelWaker>,                       // holds a SyncSender<Msg>
    overflowed: Arc<AtomicBool>,                    // set by the handler when the channel is full
    dir: PathBuf,                                   // the canonical dir passed in
    backlog: VecDeque<RawWatchEvent>,
    gone: bool,
}

enum Msg { Event(notify::Result<notify::Event>), Wake }
```

Configuration: `notify::Config::default().with_event_kinds(EventKindMask::CORE).with_follow_symlinks(false)`, `RecursiveMode::NonRecursive`, extended information off (default). The handler closure runs on notify's loop thread inside a completion routine, so it only does `try_send` into a `sync_channel(4096)`; when the channel is full it sets `overflowed`, which `next_events` reports as one `Overflow`.

| `notify::Event` (checked in this order) | `RawWatchEvent` |
|---|---|
| `need_rescan()` | `Overflow` |
| `Access(_)`, `Other` without rescan | dropped, whatever the path (before the parent check) |
| `Remove(_)` whose path equals the watched dir | `WatchedGone { Deleted }` (exempt from the parent check in the next row) |
| an event whose path's parent is not the watched dir | `Overflow` (conservative: something unexpected, re-read) |
| `Create(_)` | `Created` |
| `Remove(_)` | `Removed` |
| `Modify(Name(From))` | `MovedFrom { key: k }` with a fresh per-watch counter `k`, remembered as `last_from` |
| `Modify(Name(To))` | `MovedTo { key: last_from.take().unwrap_or(fresh) }` |
| any other `Modify(_)` | `Modified` |
| `Err(e)` with raw OS error 1 (`ERROR_INVALID_FUNCTION`) | `Err(Unsupported { "watch.filesystem" })` |
| `Err(e)` whose kind is `ErrorKind::Io(InvalidData)` | `Overflow`: notify reports a malformed notification record this way, then emits a rescan and keeps watching, so the watch is alive |
| any other `Err(e)` | `Err(platform_error(e))` (the crate's existing mapping, `src/error.rs:23`) |

The rows apply top to bottom, and the first matching row wins. `Access` events and `Other` events without a rescan are therefore dropped before the parent check, so they never become `Overflow` (Requirements 12.6 and 13.6). A `Remove` of the Canonical_Directory itself maps to `WatchedGone { Deleted }` before the parent check can turn it into `Overflow` (Requirements 13.6 and 20.3).

Any event other than `MovedTo` clears `last_from` — including the `Access` and `Other` events the table drops, which is why the early return clears it first — so a file moved out of the folder becomes an unpaired `MovedFrom`, which EFL turns into `Removed`. RDCW writes the old and new names of one rename next to each other in the same buffer; that adjacency is why the per-watch counter is enough (verified on build 26300, VM item V5: 200 of 200 renames paired).

---

## Data Models

| Type | Crate | Notes / validation |
|---|---|---|
| `RawWatchEvent`, `RenameKey`, `GoneReason` | EFL `spi` | Plain data. EFL validates every name with the existing `is_single_name` (`provider.rs`) before use; a bad name yields `Some(Err(Internal))` and the event is skipped |
| `WatchTiming { debounce, max_latency, pair_grace, liveness }` | EFL private | Built once per watch from `WatchOptions` and `LocalFsConfig` |
| `NetChange` | EFL private | `Upsert { name, label: Created \| Modified }`, `Delete { name }`, `Rename { from, to }`, `Rescan` |
| `ChangeEvent` | `engine-core` | Unchanged. Applied as state updates (D5) |
| `WatchOptions { recursive, debounce_ms }` | `engine-core` | Unchanged (no `include_hidden`, D9) |
| `FixtureChange` | EFL `testing` | §11 |
| `Capabilities.watch: bool` | EFL `testing` | §11 |

### 6.1 How a consumer applies events (D5)

A view keeps a map `EntryId → Entry` built from `list`. Events are applied as state updates keyed by id:

| Event | Apply as |
|---|---|
| `Created { entry }`, `Modified { entry }` | upsert `entry` by `entry.id` |
| `Removed { id, .. }` | delete `id` (no-op if absent) |
| `Renamed { old_id, new_entry, .. }` | delete `old_id`, then upsert `new_entry` |
| `RescanRequired { path }` | re-list `path` and replace the map |

This rule is what makes merging, atomic saves, hidden filtering and late `lstat` failures safe without special cases. `Created` versus `Modified` is a hint for presentation (for example, highlighting a new file); a correct consumer treats both as upserts. `Renamed` is a hint that lets a view keep the selection on the moved item.

Open the watch first, then list. Changes between `list` and `watch` would otherwise be missed; changes between `watch` and `list` are harmless because applying them to a fresh listing is idempotent.

---

## Opening a watch

```rust
async fn watch(&self, path: &VfsPath, options: WatchOptions) -> Result<WatchHandle> {
    self.check_scope(path)?;                                      // InvalidPath, no platform call
    if options.recursive {
        return Err(EngineError::unsupported("watch.recursive"));   // D3, no platform call
    }
    let timing = WatchTiming::new(options.debounce_ms, &self.config);
    let (platform, provider, owned) = (Arc::clone(&self.platform), self.id.clone(), path.clone());
    let capacity = self.config.watch_queue_capacity.max(1);
    let stream = blocking("watch", Some(path), move || {
        open_watch_blocking(platform, provider, owned, timing, capacity)
    }).await?;
    Ok(WatchHandle::new(Box::new(stream)))
}

fn open_watch_blocking<P: PlatformFs + ?Sized>(
    platform: Arc<P>, provider: ProviderId, dir: VfsPath, timing: WatchTiming, capacity: usize,
) -> Result<LocalWatchStream>
```

**Preconditions:** `dir` passed `check_scope`; `timing` is clamped; a tokio runtime is current (otherwise `blocking` returns `Internal`, as today).

**Steps:**

1. `canonical = platform.canonicalize(dir.as_path())` — `NotFound`, `PermissionDenied` map through `to_engine(_, "watch", dir)`.
2. `meta = platform.lstat(&canonical)`; if `meta.kind != Directory` → `NotDirectory { dir }`. A symlink to a directory is followed by step 1, as `list` does: opening a directory is navigation.
3. `pw = platform.watch(&canonical)`. `Unsupported { operation }` is passed through **without** the `"watch: "` prefix `to_engine` would add, so callers see exactly `watch`, `watch.network_filesystem` or `watch.filesystem`. Other errors use `to_engine`.
4. Create the channel `(tx, rx) = mpsc::channel(capacity)` and `WatchShared { closed: false, waker: pw.waker() }`.
5. Spawn `std::thread::Builder::new().name("morph-watch")` running `pump(...)`. A spawn error drops `pw` (releasing the OS watch) and returns `Io { Other, "watch <dir>: cannot start the watch thread: <err>" }`.

**Postconditions:** on `Ok`, exactly one OS watch and one `morph-watch` thread exist for this handle; on `Err`, none.

---

## The watch thread: debounce, pairing, merge, delivery

### 8.1 Timing (D4, ⚑ confirm)

```rust
const DEBOUNCE_MIN: Duration = Duration::from_millis(10);

/// Clamped like a page size: `Some(0)` becomes the minimum, huge values the maximum.
fn effective_debounce(requested_ms: Option<u64>, config: &LocalFsConfig) -> Duration {
    let max = config.watch_debounce_max.max(DEBOUNCE_MIN);
    let wanted = requested_ms.map_or(config.watch_debounce_default, Duration::from_millis);
    wanted.clamp(DEBOUNCE_MIN, max)
}

impl WatchTiming {
    fn new(requested_ms: Option<u64>, config: &LocalFsConfig) -> Self {
        let debounce = effective_debounce(requested_ms, config);
        Self {
            debounce,
            max_latency: debounce.saturating_mul(10), // 100 ms → 1 s; 2 s → 20 s
            pair_grace: debounce,
            liveness: config.watch_liveness_interval,
        }
    }
}
```

| Input | Effective debounce |
|---|---|
| `None` | 100 ms |
| `Some(0)` … `Some(9)` | 10 ms |
| `Some(250)` | 250 ms |
| `Some(u64::MAX)` | 2 s |

100 ms is long enough to swallow an editor's save sequence and short enough to feel immediate. The 10 × cap stops a file that is written continuously (a log, a download) from never producing an event.

### 8.2 Windows of time

A **window** opens with the first raw event after a flush. It is **due** when either:

- no raw event has arrived for `debounce` (quiet), or
- the window has been open for `max_latency` (cap), or
- it holds an `Overflow` or `WatchedGone` (immediately), or
- it holds more than `WINDOW_NAME_CAP = 4096` distinct names (treated as `Overflow`, so a mass change cannot grow memory without bound).

### 8.3 Merge rules

Each name's operations within a window fold into two facts: did the name exist **before** the window, and does it exist **after**. The first operation tells the "before", the last tells the "after".

| Operation | Implies before (if first) | Implies after (if last) |
|---|---|---|
| `Created`, `MovedTo` | absent | present |
| `Removed`, `MovedFrom` | present | absent |
| `Modified` | present | present |

| Before → after | Net change |
|---|---|
| absent → present | `Upsert { label: Created }` |
| present → absent | `Delete` |
| present → present | `Upsert { label: Modified }` |
| absent → absent | nothing |

Common sequences, worked out:

| Raw sequence for one name in one window | Result |
|---|---|
| Created, Modified, Modified | Created |
| Modified × 50 | Modified |
| Created, Removed | nothing |
| Modified, Removed | Removed |
| Removed, Created | Modified (same name, therefore same id; content replaced) |
| MovedTo (unpaired: came from outside) | Created |
| MovedFrom (unpaired: left the folder) | Removed |
| Overflow anywhere in the window | the whole window becomes one `RescanRequired` |

When a window holds both `Overflow` and `WatchedGone`, the flush is still `[Rescan]` with `gone` set; the watch thread then delivers only the final `RescanRequired` of §8.5 and ends the stream (`WatchedGone` wins, Requirements 13.9 and 15.2).

**Renames.** A `MovedFrom { a, k }` and `MovedTo { b, k }` with the same key in one window form a pair. The pair is emitted as `Rename { from: a, to: b }` only when all of these hold:

1. `a ≠ b`;
2. `a` existed before the window: its first operation in the window is `Removed`, `MovedFrom` or `Modified`;
3. the `MovedFrom` is the last operation on `a` in the window;
4. the `MovedTo` is the first operation on `b`, and every later operation on `b` is `Modified`.

Otherwise the pair is decomposed: the `MovedFrom` counts as a removal of `a` and the `MovedTo` as a creation of `b`, and both names fold by the tables above. Decomposition loses only the "rename" hint; under the apply rule of §6.1 the resulting state is the same.

| Raw sequence | Result |
|---|---|
| MovedFrom(a,k), MovedTo(b,k) | Renamed a → b |
| MovedFrom(a,k), MovedTo(b,k), Modified(b) | Renamed a → b (`new_entry` statted after the write) |
| MovedFrom(a,k), MovedTo(b,k), Removed(b) | Removed a |
| MovedFrom(a,k), MovedTo(b,k), MovedFrom(b,m), MovedTo(c,m) | Removed a, Created c |
| Created(tmp), Modified(tmp), MovedFrom(tmp,k), MovedTo(t,k) where `t` existed and the platform reports no removal of the old `t` (inotify) | **Created t** (first operation on `t` is `MovedTo`, so "absent before"; the id equals the replaced `t`'s id, so the upsert replaces it); tmp produces nothing (the pair fails condition 2 and is decomposed) |
| Removed(t), Created(tmp), Modified(tmp), MovedFrom(tmp,k), MovedTo(t,k) where the platform reports the removal of the old `t` | **Modified t**; tmp produces nothing |
| MovedFrom(tmp,k), MovedTo(t,k) where tmp was delivered in an earlier window and `t` existed | Renamed tmp → t; applying it deletes tmp and upserts t, replacing the old t |

**Rename onto an existing name (atomic save, gap 4).** inotify reports no deletion for the file that a rename overwrites, and on Windows the behaviour is **unverified** (V6). The design does not need to know: `new_entry.id` is derived from `canonical_dir + name`, so it equals the replaced entry's id, and the upsert in §6.1 replaces it. No snapshot of the directory is kept. The upsert's label depends on what the platform reports: `Created` when no removal of the replaced file arrives (the target's first operation is `MovedTo`), `Modified` when a removal arrives before the `MovedTo`. The apply rule treats both alike.

**Split pairs.** inotify(7) warns that the two halves are not guaranteed to be adjacent or even in the same `read`. Pairing therefore looks across the whole window, not at neighbours. When a window is flushed by the `max_latency` cap while an unpaired `MovedFrom` is younger than `pair_grace`, that name (with all its operations in the window, earlier and later) is carried into the next window instead of being emitted as a removal. The earlier operations are kept deliberately: they carry whether the name existed before the window, so a `Created` earlier in the same window still prevents a phantom rename for an id the consumer never saw.

**Output order.** Within one flush every name appears at most once, so order does not affect the state. For deterministic tests the flush is sorted: renames, deletes, creates, modifies, each by native name.

### 8.4 Coalescer interface

```rust
/// Pure: no clock, no I/O. Every method takes `now` explicitly, which is what
/// makes the merge rules property-testable with synthetic time.
pub(crate) struct Coalescer { /* ops per name, pending pairs, window start, last event, flags */ }

impl Coalescer {
    pub(crate) fn new(timing: WatchTiming) -> Self;

    /// Adds raw events that arrived at `now`.
    pub(crate) fn push(&mut self, now: Instant, events: impl IntoIterator<Item = RawWatchEvent>);

    /// When the current window becomes due, or `None` if nothing is pending.
    pub(crate) fn deadline(&self) -> Option<Instant>;

    /// Whether the window is due at `now`.
    pub(crate) fn is_due(&self, now: Instant) -> bool;

    /// Closes the window: pairs, folds, carries over young unpaired halves.
    pub(crate) fn flush(&mut self, now: Instant) -> Flush;
}

pub(crate) struct Flush {
    pub changes: Vec<NetChange>,  // at most one per name; or exactly [Rescan]
    pub gone: Option<GoneReason>,
}
```

**`flush` postconditions:**

- If the window contained `Overflow` or exceeded `WINDOW_NAME_CAP`: `changes == [Rescan]`.
- Otherwise each name occurs in at most one `NetChange`, where a `Rename` occupies both its names.
- Carried-over operations remain in the coalescer, in their original order, and `deadline()` is `Some`.
- `gone` is `Some` iff a `WatchedGone` was pushed; it is never cleared. A window with both `Overflow` and `WatchedGone` yields `changes == [Rescan]` and `gone == Some(_)`; `Flush::is_rescan()` reports the first part.

**Loop invariant of the fold:** after processing the first *i* operations of a name, `before` is fixed by operation 0 and `after` reflects operation *i − 1*.

### 8.5 The pump loop

```rust
fn pump<P: PlatformFs + ?Sized>(ctx: PumpCtx<P>, mut pw: Box<dyn PlatformWatch>) {
    // A panic must not take the process down or leave the consumer waiting forever.
    let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| run(&ctx, &mut *pw)));
    if outcome.is_err() {
        let _ = ctx.tx.try_send(Err(EngineError::Internal {
            message: format!("watch {}: watch thread panicked", ctx.dir.display()),
        }));
    }
    drop(pw);      // releases the OS watch on this thread, never on the caller's
    // `ctx.tx` drops here: the consumer drains what is queued, then sees None.
}

fn run<P: PlatformFs + ?Sized>(ctx: &PumpCtx<P>, pw: &mut dyn PlatformWatch) {
    let mut coal = Coalescer::new(ctx.timing);
    let mut rescan_pending = false;                              // at most one, Requirement 14.7
    let mut next_probe = Instant::now() + ctx.timing.liveness;
    loop {
        // `stopped()` = closed flag set, or the receiver closed (`tx.is_closed()`).
        if ctx.stopped() { return; }
        let now = Instant::now();
        let wake_at = [coal.deadline(), Some(next_probe),
                       rescan_pending.then(|| now + ctx.timing.debounce)]
            .into_iter().flatten().min();
        let timeout = wake_at.map(|t| t.saturating_duration_since(now));

        match pw.next_events(RAW_BATCH_MAX, timeout) {
            // `try_send`: if the queue is full the error is discarded, never waited on (Requirement 16.5).
            Err(err) => { let _ = ctx.tx.try_send(Err(ctx.engine_error(err))); return; }
            Ok(events) => coal.push(Instant::now(), events),
        }
        if ctx.stopped() { return; }

        let now = Instant::now();
        if now >= next_probe {
            next_probe = now + ctx.timing.liveness;
            if !ctx.still_in_place() { coal.push(now, [RawWatchEvent::WatchedGone { reason: GoneReason::Moved }]); }
        }

        // A pending rescan is always retried first, so it precedes every event
        // of a later flush (Requirement 14.6).
        if rescan_pending {
            rescan_pending = !try_send_rescan(&ctx.tx, &ctx.dir);
        }

        if coal.is_due(now) {
            let flush = coal.flush(now);
            if flush.gone.is_some() {
                // `WatchedGone` wins over `Overflow` (Requirements 13.9, 15.2): when the
                // flush is `[Rescan]` or a rescan is still pending, the final
                // `RescanRequired` is the only item sent for it.
                if !rescan_pending && !flush.is_rescan() {
                    let events = materialize(ctx, flush.changes);   // lstat per upsert, §8.6
                    let _ = send_all(&ctx.tx, events);              // a full queue is covered by the final rescan
                }
                deliver_final_rescan(ctx);                          // see below
                return;                                             // end of stream after the rescan
            }
            if rescan_pending {
                // The pending rescan could not be placed: this flush is dropped whole,
                // because the rescan that will follow covers it (Requirement 14.6).
                continue;
            }
            let events = materialize(ctx, flush.changes);           // lstat per upsert, §8.6
            rescan_pending = !send_all(&ctx.tx, events);            // false = channel was full
        }
    }
}

/// Places the final `RescanRequired`. Retries once per `debounce` for at most
/// `max_latency`, then gives up (Requirements 15.5, 15.9). Waits in slices of at
/// most 50 ms and returns at once when `ctx.stopped()` (Requirement 15.11), so the
/// 5 s release bound of Requirement 17.5 holds in this state too.
fn deliver_final_rescan<P: PlatformFs + ?Sized>(ctx: &PumpCtx<P>);
```

Every retry loop of the watch thread ends as soon as the closed flag is set or the receiver is closed. The pending-rescan retry runs inside the main loop, whose first check is `ctx.stopped()`, and its wait is a `next_events` timeout that `close()` interrupts through `wake()`. The final-rescan retry runs after `WatchedGone`, when `next_events` may return at once, so it sleeps in slices of at most 50 ms and re-checks `ctx.stopped()` before each attempt. Once `close()` has closed the receiver, every `try_send` fails with `Closed`, which also ends both retries.

`still_in_place` is the **liveness probe**: `canonicalize(dir) == canonical_dir` and `lstat(canonical_dir)` is a directory. It runs at most once per `liveness` interval (2 s), on this thread. It detects two cases the OS does not report: on Linux, a rename of an **ancestor** of the watched directory (inotify sends nothing); on Windows, a rename of the watched directory itself (**unverified** whether RDCW reports anything, V3). One limitation remains and is documented: if an ancestor is renamed and a new directory is created at the old path within one interval, the probe sees the same path and the watch keeps following the old directory.

When the watched directory is gone, the stream ends after a `RescanRequired` even if the queue is full: the thread retries once per `debounce`, for at most `max_latency`, to place it, then exits. A consumer that never reads does not keep the thread alive, and `close()` ends the retry at once.

### 8.6 Delivery: `lstat`, identity, and vanished entries (D10)

```rust
fn materialize<P: PlatformFs + ?Sized>(ctx: &PumpCtx<P>, changes: Vec<NetChange>)
    -> Vec<Result<ChangeEvent>>
```

The identity rules are the ones `list` uses in `fill` (`provider.rs:420-450`), extracted into one shared helper so the two cannot drift:

```rust
/// Shared by `list` (fill) and the watch thread.
fn entry_for_name<P: PlatformFs + ?Sized>(
    platform: &P, provider: &ProviderId,
    dir: &VfsPath, canonical_dir: &Path, name: &OsStr,
) -> std::result::Result<Entry, EntryError>;
// path = dir.join(name); meta = lstat(canonical_dir.join(name));
// id = entry_id(provider, canonical_dir, name); entry_from_meta(path, id, name, meta)
```

| Net change | Platform calls | Event |
|---|---|---|
| `Upsert { name, label }`, `lstat` OK | 1 `lstat` | `Created { entry }` or `Modified { entry }` |
| `Upsert`, `lstat` → `NotFound` | 1 `lstat` | `Removed { id, path }` — it is gone, and deleting an unknown id is a no-op |
| `Delete { name }` | none | `Removed { id: entry_id(canonical_dir, name), path: dir.join(name) }` |
| `Rename { from, to }`, `lstat(to)` OK | 1 `lstat` | `Renamed { old_id, old_path, new_entry }` |
| `Rename`, `lstat(to)` → `NotFound` | 1 `lstat` | `Removed { old }` |
| any `lstat` error other than `NotFound` | — | the whole flush becomes `RescanRequired { dir }` |
| `Rescan` | none | `RescanRequired { dir }` |

`stat` happens at delivery, after merging, not when the raw notice arrives: one call per name per window rather than one per notice, and the entry reflects the latest state.

Hidden entries (D9, ⚑ confirm) are delivered like any other, with `Entry.hidden` set from `PlatformMeta.hidden`. A view that hides them drops upserts where `hidden == true` and treats such an upsert as a delete. `Removed` and `Renamed.old_*` carry no hidden flag and need none: deleting an id the view never had is a no-op. This handles an entry that becomes hidden (Windows attribute change, or Linux rename `a` → `.a`) without changing `WatchOptions`.

Subdirectories (gap 8): a `Modified` for a subdirectory entry is delivered whenever the platform reports one. **Unverified:** a non-recursive RDCW watch may report a last-write change on a subdirectory when a file inside it changes; inotify does not. The event is still a correct upsert. Contract tests neither require nor forbid it (V4).

### 8.7 Lifecycle: close, drop, and end of stream

```mermaid
stateDiagram-v2
    [*] --> Open: watch() Ok
    Open --> Open: events delivered
    Open --> Closing: close() or drop (flag + wake, returns at once)
    Open --> Ending: WatchedGone / probe failed
    Open --> Failed: next_events Err
    Ending --> Exited: RescanRequired queued (or gave up after max_latency)
    Failed --> Exited: Some(Err) queued
    Closing --> Exited: thread sees flag within 50 ms
    Exited --> [*]: PlatformWatch dropped (OS watch released), sender dropped
```

| What the consumer sees from `next()` | When |
|---|---|
| `Some(Ok(event))` | normal delivery |
| `Some(Ok(RescanRequired { dir }))`, then `None` | watched directory deleted, moved, unmounted, or no longer at its path |
| `Some(Err(e))`, then `None` | the platform watch failed after opening |
| `Some(Err(Internal))`, stream continues | a platform returned an invalid name (SPI breach); that event is skipped |
| `None` immediately | after `close()` |

`close()` and drop take microseconds: an atomic swap, one `wake()` (an eventfd write on Linux, a `try_send` on Windows and in the fake), and `Receiver::close()`. The OS watch is released on the watch thread shortly afterwards, which is why S7 is worded with a deadline.

---

## Error Handling

### 9.1 Opening

| Situation | Linux | Windows | `EngineError` |
|---|---|---|---|
| Path of another provider | — | — | `InvalidPath` (existing `check_scope`), no platform call |
| `recursive: true` | — | — | `Unsupported { "watch.recursive" }`, no platform call |
| Path missing | `canonicalize` `ENOENT` | `canonicalize` | `NotFound { path }` |
| Path is a file (or a link to one) | `lstat` kind check in EFL | same | `NotDirectory { path }` |
| No read permission on the directory | `inotify_add_watch` `EACCES` | `CreateFileW` `ERROR_ACCESS_DENIED` | `PermissionDenied { path }` |
| inotify watch limit (`fs.inotify.max_user_watches`) | `inotify_add_watch` `ENOSPC` | — | `Io { Other, "watch <path>: inotify watch limit reached (fs.inotify.max_user_watches)" }` |
| inotify instance limit or fd limit | `inotify_init1` `EMFILE` / `ENFILE` | — | `Io { Other, "watch <path>: inotify instance limit (fs.inotify.max_user_instances) or open-file limit reached" }` |
| Network filesystem | mountinfo type in `NETWORK_FS` | — | `Unsupported { "watch.network_filesystem" }` (D15) |
| Filesystem cannot notify | — | `ERROR_INVALID_FUNCTION` from the first RDCW | `Unsupported { "watch.filesystem" }` |
| Thread cannot start | `std::thread::Builder::spawn` error | same | `Io { Other, "… cannot start the watch thread …" }` |
| No tokio runtime | — | — | `Internal` (existing `blocking` helper) |

`ENOSPC` must not go through `PlatformError::from_io`: std classifies it as `StorageFull`, which `from_io` maps to `IoKind::DiskFull` (`spi.rs`), and the user would be told the disk is full. The Linux crate therefore maps `add_watch` and `init` errnos explicitly before falling back to `from_io`. **Alternative (D17, ⚑ confirm):** add an `IoKind::LimitReached` variant to `engine-core` (it is `#[non_exhaustive]`, so adding is not breaking for matchers) so callers can branch on it. Recommended for a later slice; this one uses `Other` with a clear message.

### 9.2 While running

| Situation | Consumer sees |
|---|---|
| inotify `IN_Q_OVERFLOW`; RDCW success with 0 bytes; RDCW `ERROR_NOTIFY_ENUM_DIR` | `RescanRequired { dir }`, stream continues |
| Windows adapter channel full | `RescanRequired { dir }`, stream continues |
| EFL channel full (consumer not reading) | events of that flush dropped; one `RescanRequired { dir }` once space frees, placed before any event of a later flush; a later flush that arrives while the rescan is still pending is dropped whole (§8.5) |
| More than 4096 names in one window | `RescanRequired { dir }` |
| `lstat` at delivery fails with anything but `NotFound` | `RescanRequired { dir }` |
| Watched directory deleted / moved / unmounted / probe fails | `RescanRequired { dir }`, then `None` |
| Window holds both an overflow and `WatchedGone` | one final `RescanRequired { dir }`, then `None` (`WatchedGone` wins) |
| `next_events` returns `Err` | `Some(Err(to_engine(err, "watch", dir)))`, then `None`; if the queue is full the error is discarded and the consumer sees the queued events, then `None` |
| Watch thread panics | `Some(Err(Internal))`, then `None`; discarded the same way when the queue is full |

---

## Linux and Windows specifics the maintainer should know

| Topic | Linux (inotify) | Windows (RDCW via notify) |
|---|---|---|
| What is watched | an inode: a watch follows the directory if it moves | an open directory handle: also follows the directory (**unverified**, V3) |
| Rename halves | `IN_MOVED_FROM` + `IN_MOVED_TO`, same cookie, not guaranteed adjacent | `FILE_ACTION_RENAMED_OLD_NAME` + `NEW_NAME`, adjacent in one buffer, no cookie |
| Overflow | `IN_Q_OVERFLOW` when the queue (here `max_queued_events` = 16384) fills | success with 0 bytes, or `ERROR_NOTIFY_ENUM_DIR` |
| Duplicate notices | the kernel merges identical consecutive unread events | none documented |
| Not reported | changes through `mmap`; remote changes on network filesystems; anything below a mount placed on top of the watched dir | changes to the watched directory itself (Microsoft docs) |
| Limits | per-user instances (kernel default 128; this host 1024) and watches (this host 524288) | 64 KiB buffer limit for network directories (notify uses exactly 64 KiB) |
| Lock-in effect on other programs | none | the open handle uses `FILE_SHARE_DELETE`: deleting the folder and its parent works, but renaming the folder's parent is refused with `Access denied` while the watch is open (V2, observed on build 26300) |

---

## Test infrastructure: the "files that change during a watch" fixture

### 11.1 `FixtureChange` and `FixtureFactory::apply`

```rust
/// One change to a materialised fixture. Paths are relative to `FixtureEnv::root`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixtureChange {
    CreateFile { path: PathBuf, bytes: Vec<u8>, hidden: bool },
    CreateDir { path: PathBuf },
    Write { path: PathBuf, bytes: Vec<u8> },        // replaces the content
    Remove { path: PathBuf },                       // file, or directory with everything below
    Rename { from: PathBuf, to: PathBuf },          // may replace an existing `to` (atomic save)
}

pub trait FixtureFactory {
    type Platform: PlatformFs;
    fn build(&self, fixture: &Fixture) -> FixtureEnv<Self::Platform>;
    fn capabilities(&self) -> Capabilities;

    /// Applies `change` to an environment this factory built. The default
    /// refuses: a factory that reports `watch: true` must implement it.
    fn apply(&self, env: &FixtureEnv<Self::Platform>, change: &FixtureChange)
        -> Result<(), String> {
        let _ = (env, change);
        Err("this factory cannot apply changes".to_owned())
    }
}

/// Applies `change` under `root` with `std::fs`. Disk factories call this.
/// It never renames: a `CreateFile` with `hidden: true` must already have a
/// final component starting with `.`, otherwise it returns `Err` and creates
/// no file. On Windows such a file also gets the hidden attribute at creation
/// (`OpenOptionsExt::attributes`, no `unsafe`).
pub fn apply_on_disk(root: &Path, change: &FixtureChange) -> Result<(), String>;
```

`apply_on_disk` does not add a leading dot. The caller names a hidden file with a leading dot, so the path in the `FixtureChange`, the name on disk and the name in the fake agree on every platform, and `lstat` reports `hidden == true` on Linux (name rule) and on Windows (attribute). A hidden `CreateFile` whose final component lacks the dot is a test bug and is rejected (Requirement 22.4, 22.12).

The default refuses rather than writing to disk because the fake's root is `/` (or `C:\`): a default that used `std::fs` would write to the real root for any factory that forgot to override it.

The contract harness reaches the factory's own platform through the decorators: `factory.apply(&env_inner, change)`. The harness keeps the undecorated `FixtureEnv` view for this; `FixtureEnv::map_platform` already keeps root and guard.

`Capabilities` gains `pub watch: bool` (`all()` sets it, `none()` clears it) and the runner gains `Need::Watch`. Hidden-attribute flips on an existing file are not in `FixtureChange`: Linux has no such operation (hidden is a name rule), and Windows needs `attrib +h` through `std::process::Command`, so that case lives in the Windows platform tests and the fake's unit tests.

### 11.2 FakePlatform with scripted changes

`FakePlatform` is today an immutable `HashMap` (`testing/fake.rs:207`). It becomes:

```rust
#[derive(Debug, Clone)]
pub struct FakePlatform {
    shared: Arc<FakeShared>,       // clones share one tree and one set of watches
}
struct FakeShared {
    tree: RwLock<Tree>,            // the existing nodes, roots, batch sizes, metadata flag
    watches: Mutex<Vec<Weak<FakeWatchQueue>>>,
    next_key: AtomicU64,
}

impl FakePlatform {
    /// Changes the tree and queues the matching raw events, exactly as inotify
    /// would, for every open watch on an affected directory.
    pub fn apply(&self, change: &FixtureChange) -> PlatformResult<()>;
    /// Queues raw events for open watches on `dir` without touching the tree:
    /// overflow, split rename halves, `WatchedGone`, invalid names.
    pub fn inject(&self, dir: impl AsRef<Path>, events: impl IntoIterator<Item = RawWatchEvent>);
    /// How many watches are open (not yet dropped).
    pub fn open_watches(&self) -> usize;
}

impl FakePlatformBuilder {
    /// When more than `n` raw events are queued and unread, they are replaced
    /// by one `Overflow`, like the inotify queue.
    pub fn watch_queue_limit(self, n: usize) -> Self;
}
```

| `FixtureChange` | Tree effect | Raw events queued |
|---|---|---|
| `CreateFile` | adds a file | `Created(name)` to the parent's watches |
| `CreateDir` | adds a directory | `Created(name)` |
| `Write` | replaces bytes | `Modified(name)` |
| `Remove` | removes the node and its subtree | `Removed(name)` to the parent; `WatchedGone { Deleted }` to watches on the node or below |
| `Rename` within one dir | moves the node, replacing any `to` silently | `MovedFrom(a,k)`, `MovedTo(b,k)` to the dir's watches; if the moved node is a watched directory or an ancestor of one, also `WatchedGone { Moved }` to watches on the moved node or below |
| `Rename` across dirs | same | `MovedFrom` to the source dir, `MovedTo` to the destination dir; `WatchedGone { Moved }` to watches on the moved node or below |

A rename of a watched directory inside its own parent (the `watched_dir_renamed_ends_stream` case) therefore ends that watch exactly as a move to another directory does (Requirement 21.5).

Locks recover from poisoning, as the decorators already do. Enumeration order stays "order of addition". The module docs change from "immutable once built" to "clones share one tree; it changes only through `apply`".

### 11.3 Decorators

- `CountingPlatform::watch` records `PlatformOp::Watch` with the path, then forwards.
- `GatedPlatform::watch` forwards and wraps the result in a `GatedWatch` whose `Drop` increments a counter after the inner watch is dropped. New accessors: `watches_opened()`, `watch_drops()`. This is the cross-platform leak proof (S7).

---

## Lint setup (D-lint, decided)

The first implementation task, before any watch code:

```toml
# Cargo.toml (workspace root)
[workspace.lints.rust]
unsafe_code = "deny"

[workspace.lints.clippy]
undocumented_unsafe_blocks = "deny"

# every member: app, engine-core, engine-fs-local, engine-platform-linux,
# engine-platform-windows, plugin-host, view-host
[lints]
workspace = true
```

Compatibility with the existing attributes:

| Crate | Existing attribute | Result with the workspace `deny` |
|---|---|---|
| `engine-core`, `engine-fs-local`, `engine-platform-linux` | `#![forbid(unsafe_code)]` | Allowed: a crate may raise a command-line `deny` to `forbid`. Kept (stricter) |
| `engine-platform-windows` | `#![deny(unsafe_code)]` crate-wide, `#![allow(unsafe_code)]` in `src/volumes.rs` | Allowed: `deny` (unlike `forbid`) can be relaxed in a module. This is why the workspace uses `deny` |
| `app`, `plugin-host`, `view-host` | none | Now denied |

Cargo does not let a member combine `workspace = true` with its own `[lints.*]` entries; no member has any today. The three `unsafe` blocks in `volumes.rs` (lines 60, 68, 82) carry `// SAFETY:` comments. **Unverified:** that `undocumented_unsafe_blocks` accepts the comment placed above `let ok = unsafe {` at line 82; the existing CI step `cargo clippy -p engine-platform-windows --target x86_64-pc-windows-gnu -- -D warnings` checks it.

**Policy test** `crates/engine-core/tests/unsafe_policy.rs` (portable Rust, runs in `cargo test --workspace`):

1. Walks `crates/**/*.rs` from `CARGO_MANIFEST_DIR/../..`.
2. Fails if a file outside `APPROVED = ["crates/engine-platform-windows/src/volumes.rs"]` contains, after removing whitespace, `allow(unsafe_code`, `expect(unsafe_code`, `warn(unsafe_code`, or `,unsafe_code` inside such an attribute, or `allow(clippy::undocumented_unsafe_blocks`.
3. Fails if the root `Cargo.toml` lacks the two lint tables, or if any member `Cargo.toml` lacks `[lints]` with `workspace = true`.
4. Builds its own needles with `concat!` so the test file does not match itself.

The test lives in `engine-core` because it is the one crate every build compiles; it adds no dependency.

---

## Breakage and impact

| Change | Breaks or touches | Files |
|---|---|---|
| `PlatformFs::watch` (default `Unsupported`) | Compiles unchanged: `StdPlatform`, provider test doubles `CountingPlatform`, `RootsPlatform`, `MapPlatform`, `ListPlatform`, `Minimal`. Must override: `LinuxPlatform`, `WindowsPlatform`, `FakePlatform`, and both decorators | `engine-platform-linux/src/platform.rs`, `engine-platform-windows/src/platform.rs`, `engine-fs-local/src/testing/fake.rs`, `engine-fs-local/src/testing/decorators.rs`; untouched: `engine-fs-local/tests/support/std_platform.rs`, `engine-fs-local/src/provider.rs` tests, `engine-fs-local/src/spi.rs` tests |
| Decorators must forward `watch` | Without forwarding, the contract suite would report real platforms as unsupported. New test `decorators_forward_watch` opens a watch on `GatedPlatform<CountingPlatform<FakePlatform>>` and receives an event | `testing/decorators.rs` |
| `PlatformOp::Watch` | `PlatformOp` is public and exhaustive: a breaking addition for external exhaustive matches (none in the repository) | `testing/decorators.rs` |
| `Capabilities.watch` | Struct literals break | `engine-fs-local/tests/support/std_platform.rs:333` (`watch: false`), `engine-platform-linux/tests/support/mod.rs:153` (`true`), `engine-platform-windows/tests/support/windows_fixture.rs:162` (`true`); `contract.rs:376` uses `..Capabilities::none()` and is unaffected |
| `FixtureFactory::apply` (defaulted) | Factories reporting `watch: true` must implement it: fake factories in `testing/contract.rs` (doc example at ~155 and test `Factory` at ~302), `tests/contract_fake.rs:14`, `testing/fixture.rs:394`; disk factories in Linux and Windows test support | as listed |
| Skip whitelists | New watch case names must be accepted when `!capabilities.watch` | `engine-fs-local/tests/contract_std.rs:18-31`; `engine-platform-windows/tests/contract.rs:24` (`capability_is_absent` gains `"watch"`); `engine-platform-linux/tests/contract.rs` needs no change (Linux must not skip them) |
| Replaced tests | `watch_on_an_own_path_is_unsupported_and_never_calls_the_platform` (`provider.rs:942`) becomes `watch_without_platform_support_is_unsupported_watch` (uses a double with the default method); contract case `watch_is_unsupported` (`contract/cases.rs:745`) is removed | as listed |
| Contract case lists | `ALL: [&str; 19]` becomes 30 names (19 − `watch_is_unsupported` + 12 watch cases); `NEEDS_CAPABILITY: [&str; 5]` becomes 15 (5 + the 10 watch cases that need `watch`); the module's case table | `testing/contract.rs:259-290` and module doc |
| `LocalFsConfig` fields | The full struct literal in `provider.rs:701` test needs the new fields; `..LocalFsConfig::default()` users are unaffected | `provider.rs`, `tests/properties.rs:388` (unaffected) |
| `FakePlatform` internals | Clones now share state (no clone relies on independence today) | `testing/fake.rs` |
| `fill` refactor to `entry_for_name` | Behaviour unchanged; existing `list` tests guard it | `provider.rs` |
| Manifests | workspace `rust-version` 1.91, `rustix`, `notify`, tokio `sync` | root `Cargo.toml`, three crate manifests, `Cargo.lock` |
| Lints | every member manifest | seven `Cargo.toml` files |

`engine-core` source changes are documentation only (§16).

---

## Testing Strategy

CI is Linux-only (D-ci): `bitbucket-pipelines.yml` runs `cargo test --workspace`, Linux clippy, and a type-check plus clippy for `x86_64-pc-windows-gnu`. This slice leaves those steps exactly as they are, including the crate list of the Linux clippy step, and adds no Windows CI. Windows tests run only through `./tests/vm/windows/vm.sh test` (or `make test-windows-vm`); the VM is not rebuilt.

Wall-clock bounds in tests (Requirement 27.8): the contract bounds stay as specified, but a test that checks a bound below 1 s (such as the 100 ms `close()` bound) asserts against 1 s, ten times the contract bound, so a loaded machine does not cause false failures.

### 14.1 Unit tests (EFL)

- `effective_debounce`: `None`, `Some(0)`, boundaries, `u64::MAX`.
- `Coalescer`: every row of the §8.3 tables as a named test, plus deadline arithmetic with synthetic `Instant`s. No sleeping and no tokio test-util: time is a parameter, which replaces the paused-tokio-time idea of gap 22.
- `materialize`: `NotFound` → `Removed`; other errors → `RescanRequired`; ids equal `entry_id(canonical_dir, name)`.
- Stream: `close()` twice; `next()` after `close()` is `None`; drop releases (`watch_drops` reaches 1 within 5 s); `close()` returns within the 1 s test bound (contract bound 100 ms) while the thread is blocked.
- Open path: recursive and foreign paths make no platform call (`CountingPlatform`), file → `NotDirectory`, platform `Unsupported` operation passed through unprefixed.

### 14.2 Property-based tests (proptest, already a workspace dependency)

Generators: an initial set of names; a sequence of model operations (create, write, remove, rename within, rename over an existing name, move out, move in); a random split of the resulting raw events into arrival batches with random gaps; random debounce. Properties are listed in §15.

### 14.3 Contract cases (fake, Std, Linux, Windows)

| Case | Needs | Asserts |
|---|---|---|
| `watch_recursive_is_unsupported` | — | `Unsupported("watch.recursive")`, zero platform calls |
| `watch_of_file_or_missing_path_fails` | — | `NotDirectory`, `NotFound` |
| `watch_denied_is_permission_denied` | `watch`, `permission_denied` | `PermissionDenied` |
| `watch_reports_isolated_changes` | `watch` | create, write, remove, rename, each followed by waiting for its event (5 s timeout): `Created`, `Modified`, `Removed`, `Renamed` |
| `watch_event_identity_matches_list` | `watch` | S2 as reworded, ids and paths compared with `list` before/after |
| `watch_merges_a_burst` | `watch` | 50 writes with `debounce_ms: Some(1000)` give exactly one `Modified` (the 1 s debounce keeps all writes well inside one window on a loaded machine) |
| `watch_atomic_save_upserts_target` | `watch` | write tmp, rename over target; applying events to the pre-change listing equals the post-change listing (sorted by name) |
| `watch_reports_hidden_entries` | `watch` | creating a hidden file yields an event with `entry.hidden == true` |
| `watched_dir_removed_ends_stream` | `watch` | `RescanRequired { dir }` then `None` within 5 s |
| `watched_dir_renamed_ends_stream` | `watch` | same, within 5 s (Windows relies on the 2 s liveness probe) |
| `watch_close_releases_the_platform_watch` | `watch` | `close()` twice, `watch_drops() == 1` within 5 s |
| `watch_does_not_block_the_runtime` | `watch` | on the suite's current-thread runtime, a `list` completes while a `next()` is pending |

The existing `foreign_provider_path_never_reaches_platform` already covers `watch` on a foreign path. Every wait has a timeout; every multi-event comparison is a set or a state comparison.

### 14.4 Platform tests

- **Linux** (`engine-platform-linux/tests/`): SPI-level overflow (open a `LinuxWatch`, do not read, create 17 000 files, expect `Overflow`); `ENOSPC` mapping is never `DiskFull` (a PBT over errno values for the mapping function); network-mount refusal via the pure mountinfo helper; `IN_MOVE_SELF`, `IN_DELETE_SELF`. **Resource test in its own binary** `tests/watch_resources.rs` with a single `#[test]`: counts `/proc/self/fd` links to `anon_inode:inotify` and `/proc/self/task/*/comm` entries equal to `morph-watch`, opens three watches, closes them, and waits up to 5 s for both counts to return to the baseline.
- **Windows** (`engine-platform-windows/tests/`, VM only): rename and delete of the watched folder's parent and of the folder itself succeed while watching (V2); hidden attribute flip via `attrib +h` yields `Modified` with `hidden == true`; `notify` event mapping unit tests (including `need_rescan` → `Overflow` and raw error 1 → `Unsupported`).

### 14.5 Quality gates

`cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` run locally on a Linux host (the workspace-wide clippy is a local run, not a CI step); `./tests/vm/windows/vm.sh test` for Windows. Results are reported as observed.

---

## Correctness Properties

Each property quantifies over generated inputs (§14.2). The naive mapping *N* turns each raw event into one event in isolation (`Created`→upsert, `Removed`/`MovedFrom`→delete, `Modified`/`MovedTo`→upsert). `apply_net` applies the Coalescer's `NetChange`s to a set of names as name operations: an upsert adds the name, a delete removes it, a rename moves it. No Platform is involved. Each property names the requirements in `requirements.md` it validates and the story AC (§2.1) it supports. Every property is implemented as a `proptest` test with at least 100 cases (Requirement 25 criteria 1, 4 and 6).

Where each property's test lives:

| Property | Layer | Test location |
|---|---|---|
| 1–6, 8 | `Coalescer` (`pub(crate)`, synthetic `Instant`s) | `#[cfg(test)]` module of `crates/engine-fs-local/src/watch/coalesce.rs` |
| 7 | `effective_debounce` (private) | `#[cfg(test)]` module of `crates/engine-fs-local/src/watch/timing.rs` |
| 9, 10, 12 | Provider on `FakePlatform` (through `apply` and `inject`) | `crates/engine-fs-local/tests/watch_properties.rs` |
| 11 | Linux watch errno mapping (`pub(crate)`) | `#[cfg(test)]` module of `crates/engine-platform-linux/src/watch.rs`, a Linux_Platform test (Requirement 25.4) |

### Property 1: State equivalence

*For any* initial name set S₀, valid operation sequence, split of the raw events into arrival batches and debounce: after the last flush, `apply_net(S₀, Net_Changes of every flush)` has the same name set as `apply(S₀, N(raw))`, and both equal the name set of the final model.

Supports story ACs S1, S4.

**Validates: Requirements 5.10, 5.12, 5.2, 5.3, 5.4, 5.5, 5.6, 6.3, 6.4, 6.5, 7.2, 7.3, 10.4**

Requirements 5.10 and 5.12 are the primary targets. For 7.2, 7.3 and 10.4, this property covers only the merge part (the name set that the Coalescer's Net_Changes produce). Their id, Provider-delivery and per-Platform parts are covered by the contract cases of §14.3: `watch_atomic_save_upserts_target` for 7.2 and 7.3, and `watch_reports_isolated_changes` with `watch_atomic_save_upserts_target` for 10.4.

### Property 2: No lost change

*For any* window and any name that exists at the end of the window and was touched in it, the flush contains an upsert for that name (`Created`, `Modified`, or the destination of a `Rename`), unless the name was carried over to the next window.

Supports story ACs S1, S4.

**Validates: Requirements 5.11, 6.6**

### Property 3: One event per name

*For any* flush without overflow, each name occurs in at most one `NetChange`, a `Rename` occupying both of its names.

Supports story AC S4.

**Validates: Requirements 5.1**

### Property 4: Renames are real

*For any* `Rename { from: a, to: b }` emitted, `a ≠ b`, `a` is absent and `b` is present at the end of the window.

Supports story AC S1.

**Validates: Requirements 6.2, 6.8**

### Property 5: Overflow dominance

*For any* window that contains `Overflow`, or more than `WINDOW_NAME_CAP` distinct names, the flush is exactly `[Rescan]`.

Supports story AC S3.

**Validates: Requirements 4.9, 13.1, 13.2**

### Property 6: Bounded delay

*For any* raw event pushed at time t, `deadline()` is at most window_start + `max_latency`, and at least last_event + `debounce` whenever the cap has not been reached; the event is part of a flush no later than t + `max_latency` + `pair_grace`.

Supports story AC S4.

**Validates: Requirements 4.6, 4.7, 4.8, 4.10, 6.7**

### Property 7: Debounce clamp

*For any* `Option<u64>`, `effective_debounce` lies in [10 ms, `watch_debounce_max`], `None` maps to `watch_debounce_default`, `Some(n)` with n ms inside that range maps to exactly n ms, and the function is monotone in its argument.

Supports story AC S4.

**Validates: Requirements 4.2, 4.3, 4.4, 4.5, 4.13**

### Property 8: Pairing tolerates interleaving

*For any* pair `MovedFrom(a, k)`, `MovedTo(b, k)` in one window and any set of events on names other than `a` and `b` interleaved between the halves, the flush equals the flush of the pair alone combined with the flush of the interleaved events alone.

Supports story AC S1.

**Validates: Requirements 6.1, 6.9**

### Property 9: Identity matches list

*For any* fake scenario, every `Entry` in `Created`, `Modified` and `Renamed.new_entry` equals the `list` entry with the same name after the change in `id`, `path` and `kind`; every `Removed.id` and `Renamed.old_id` equals the `list` id of that name before the change.

Supports story AC S2.

**Validates: Requirements 7.1, 9.1, 9.2, 9.3, 9.4, 9.7, 9.8, 9.9**

### Property 10: Bounded queue

*For any* queue capacity and any consumer that stops reading and later resumes, the channel never holds more than `watch_queue_capacity` items (at least 1), and the sequence the consumer receives is a prefix of the full event sequence, then exactly one `RescanRequired`, then only events from flushes made after that `RescanRequired` was placed; no event is received twice.

Supports story ACs S3, S8.

**Validates: Requirements 14.1, 14.2, 14.3, 14.6, 14.7**

### Property 11: Watch error mapping totality

*For any* `i32` errno value, the Linux watch error mappings of inotify initialisation and of `inotify_add_watch` each return a `PlatformError` without panicking, and `ENOSPC`, `EMFILE` and `ENFILE` map to an `Io` error of kind `Other`, never to `IoKind::DiskFull`.

Supports the error table in §9.1.

**Validates: Requirements 19.9, 19.10, 19.11, 19.16, 25.4, 25.7**

### Property 12: Gone is final

*For any* raw sequence containing `WatchedGone`, with or without an `Overflow` in the same window, a reading consumer receives exactly one final `RescanRequired { path: watched }` for that window, then `None`, and nothing after it.

Supports story AC S5.

**Validates: Requirements 13.9, 15.1, 15.2, 15.8**

---

## Decisions

| # | Decision | Status | Rationale |
|---|---|---|---|
| D-unsafe | No new `unsafe` unless no safe alternative exists | **Decided** (maintainer) | — |
| D-lint | Workspace `unsafe_code = "deny"`, `undocumented_unsafe_blocks = "deny"`, `[lints] workspace = true` in every crate, crate-level `forbid` kept, policy test with an approved list; first task | **Decided** (maintainer) | §12 |
| D-ci | CI Linux-only; Windows verified only via the VM harness; fix steering | **Decided** (maintainer) | — |
| D-docs | Change existing specs only where their code changes; mark superseded, do not rewrite; update `engine.md` | **Decided** (maintainer) | — |
| D1 | Linux backend: `rustix` inotify; Windows backend: `notify` | Recommendation, ⚑ confirm | §4.2 |
| D2 | `notify` 9.0; workspace `rust-version` 1.85 → 1.91 | Recommendation, ⚑ confirm | notify 8.2 drops Windows overflow silently |
| D3 | `recursive: true` → `Unsupported("watch.recursive")`; resolves the `engine.md` §12 question for this slice | Recommendation, ⚑ confirm | inotify needs one watch per directory with a race on new subdirectories; RDCW reports subtree changes natively; doing one well and one badly would split the contract |
| D4 | Debounce: default 100 ms, clamp to 10 ms through `watch_debounce_max` (default 2 s), `Some(0)` → 10 ms, cap 10 × debounce | Recommendation, ⚑ confirm | §8.1 |
| D5 | Events are state updates keyed by `EntryId` (§6.1); `Created`/`Modified` and `Renamed` are hints | Recommendation, ⚑ confirm | Makes merging, atomic saves, hidden filtering and late `lstat` failures correct without snapshots |
| D6 | Merge rules of §8.3 | Recommendation | Follows from D5; covered by P1–P5 |
| D7 | Pair rename halves by key across the whole window; unpaired halves become `Removed`/`Created`; carry young unpaired `MovedFrom` over a capped flush | Recommendation | inotify(7) pairing race |
| D8 | Rename onto an existing name needs no special case | Recommendation | Same id, upsert replaces |
| D9 | Emit hidden entries; `WatchOptions` unchanged | Recommendation, ⚑ confirm | No `engine-core` change; correct under D5. Alternative: add `include_hidden` to `WatchOptions` (breaks struct literals; repo uses only `WatchOptions::default()`) |
| D10 | `lstat` at delivery; `NotFound` → `Removed`; other errors → `RescanRequired` | Recommendation | §8.6 |
| D11 | Exclude access/open/close-nowrite/last-access notices | Recommendation | Avoids read → event → read loops |
| D12 | Subdirectory `Modified` allowed, not asserted | Recommendation | Platform divergence, V4 |
| D13 | File → `NotDirectory`; missing → `NotFound`; denied → `PermissionDenied`; symlinked dir followed | Recommendation | Same as `list` |
| D14 | Watched directory deleted/moved/unmounted → `RescanRequired` then `None`; 2 s liveness probe | Recommendation, ⚑ confirm | Catches ancestor renames (Linux) and self-renames (Windows) that the OS does not report |
| D15 | Linux network filesystems → `Unsupported("watch.network_filesystem")` | Recommendation, ⚑ confirm | A watch that silently never fires is worse than a typed refusal; alternative: allow and document as advisory |
| D16 | Linux: one inotify instance per `watch()` call; `LinuxPlatform` stays stateless | Recommendation, ⚑ confirm (differs from the shared-instance suggestion) | A shared instance needs a demultiplexing thread and reference counting, because two watches on one directory share one watch descriptor and removing one would remove both. An explorer holds a handful of watches; the instance limit is reported with a clear error. Revisit if limits bite |
| D17 | Limits reported as `Io { Other }` with an explicit message; no new `IoKind` now | Recommendation, ⚑ confirm | Avoids the false "disk full"; a variant can be added later without breaking matchers |
| D18 | One `std::thread` per watch; tokio gains only `sync`; no `tokio::time` in production | Recommendation | §3.3 |
| D19 | `close()`/drop never block; release is asynchronous and tested with deadlines | Recommendation | S7 |
| D20 | EFL queue 256 events; window cap 4096 names; overflow → `RescanRequired` | Recommendation | Bounded memory |
| D21 | Capability discovery (`capabilities()`) deferred; `Unsupported` from `watch()` is the signal | Recommendation, ⚑ confirm | The method does not exist; `engine.md` §12 wrongly says it was added in E2; the name clashes with `testing::Capabilities` |
| D22 | `PlatformFs::watch` has a default `Unsupported` body; decorators must forward | Recommendation | §5.1, §13 |
| D23 | A platform error after opening ends the stream: `Some(Err)`, then `None` | Recommendation | A failed reader cannot recover |
| D24 | Test infrastructure: `FixtureChange`, defaulted `FixtureFactory::apply`, `Capabilities.watch`, shared-state `FakePlatform` | Recommendation | §11 |
| D25 | Open the watch before listing | Recommendation | §6.1 |

---

## Windows VM verification checklist

Run with `./tests/vm/windows/vm.sh test` (or `-p engine-platform-windows` while iterating); record results in the spec when observed.

**Observed 2026-11-23** on Windows 11 Pro build 26300 (guest `MORPH-W11`), on the MOR-15 branch (the feature commit plus the review fixes); the final verification of Requirement 29 ran on the branch head. Commands: `./tests/vm/windows/vm.sh test` (full workspace) and `./tests/vm/windows/vm.sh ssh '… cargo test -p engine-platform-windows … -- --nocapture'` for the exploratory probes. Raw evidence: `~/VMs/morph-windows/logs/test-20261123-*.log`, with the harness output that names the commit it packed saved alongside as `*.harness.txt`.

| # | Question | How to check | Design impact if the answer differs | Observed answer |
|---|---|---|---|---|
| V1 | What does a pending watch report when the watched directory is deleted? (notify 9 source says `Remove(Folder)` for the watched path) | `watched_dir_removed_ends_stream` | Adjust the adapter mapping | Deleting the watched directory succeeds, but the next `ReadDirectoryChangesW` fails with `ERROR_ACCESS_DENIED`; the adapter reports `WatchedGone { Deleted }` when the directory is gone, so the stream ends `RescanRequired` then `None`. Adapter and Requirement 20.7 updated. |
| V2 | Does watching lock the folder or its parent against rename/delete by another program? | Windows platform test renaming/deleting parent and folder while watching | If locked: document, or watch the parent instead | Deleting the watched folder, renaming it, and deleting its parent all succeed. Renaming the parent is refused with `Access denied` (os error 5) while the watch is open; the stream keeps running. Documented here, in §10 and in `engine.md` §7.2; Requirement 26.7 updated. |
| V3 | Does renaming the watched folder produce any notice? | `watched_dir_renamed_ends_stream` passing only via the probe vs earlier | None if the probe catches it within 5 s | `renaming_the_watched_directory_ends_stream` passes: the stream yields `RescanRequired` then `None` within 5 s. No change. |
| V4 | Does a non-recursive watch report `Modified` for a subdirectory when a file inside it changes? | Exploratory test, result logged | None (D12); document the observed behaviour | No event is reported for the subdirectory (`CHECKLIST V4: subdirectory change reported as []`), matching inotify. D12 stands; the contract neither requires nor forbids it. |
| V5 | Are `OLD_NAME`/`NEW_NAME` always adjacent for a same-folder rename? | `watch_reports_isolated_changes` and a 200-rename stress loop | If not: add a pairing window in the adapter | Yes. The raw probe shows `Modify(Name(From))` immediately followed by `Modify(Name(To))`, and a loop over 200 pre-existing files reports `200 of 200 renames paired as Renamed`. No pairing window needed. |
| V6 | Does rename-over-existing emit `REMOVED` for the replaced file? | `watch_atomic_save_upserts_target` with raw logging | None under D5; document | Yes: the raw probe shows `Remove(Any)` for the replaced target *before* the rename halves. Delivery is one `Modified` for the target (Requirement 7.5), never a `Created` for the temporary name. Documented; no code change. |
| V7 | How do overflow and `ERROR_INVALID_FUNCTION` surface through notify 9? | Adapter unit tests; overflow forced by a burst while the adapter is not read | Adjust mapping | A zero-byte completion / `ERROR_NOTIFY_ENUM_DIR` arrive as `need_rescan()` and map to `Overflow`; a forced 5 000-file burst while the adapter was not read reported `RescanRequired` (`CHECKLIST V7: forced burst rescanned = true`). `ERROR_INVALID_FUNCTION` maps to `Unsupported("watch.filesystem")` (unit tests). No change. |
| V8 | Are event names in on-disk case and long form (not 8.3 short names), so ids match `list`? | `watch_event_identity_matches_list` with a mixed-case name | If not: canonicalize names at delivery | Yes: `list` and the event both report `MixedCase.TXT` (`CHECKLIST V8`), and `watch_event_identity_matches_list` passes. No change. |
| V9 | Does `notify` 9.0 build with `default-features = false` on MSVC and GNU targets? | VM build and CI cross check | Enable the needed feature | Yes: the VM builds and runs the suite with `default-features = false` on `x86_64-pc-windows-msvc`, and the host checks/clippies `x86_64-pc-windows-gnu`. No change. |
| V10 | Does the watch thread and notify's loop thread exit after `close()`? | `watch_close_releases_the_platform_watch` | Investigate notify `Drop` | Yes: the contract case passes on Windows, `watch_stream`/`watch_runtime` pass, and the Linux resource test returns to its baseline within 5 s. No change. |

## Documentation changes

Only where the code this slice changes makes them wrong (D-docs).

**`docs/specs/engine.md`**

- §4.6: add the apply rule (§6.1), that events are hints plus state, and that `RescanRequired` also covers a full internal queue and a vanished watched directory.
- §5.3: default debounce 100 ms (`watch_debounce_default`), clamp to 10 ms through the configurable `watch_debounce_max` (default 2 s), `Some(0)` → 10 ms, cap 10 × debounce; `recursive: true` → `Unsupported("watch.recursive")`; hidden entries are delivered with `Entry.hidden`; remove "Until change notifications are implemented, a provider may return `Unsupported` for `watch`."
- §5.4: `next()` returns `None` after `close()`, after the stream ended (watched dir gone, after its `RescanRequired`), or after a fatal error (after its `Some(Err)`); for `LocalFs`, `Some(Err)` followed by `None` means the watch failed; `close()` never blocks and the OS watch is released shortly after on the provider's thread.
- §6: E-FS-011 status (implemented for local, non-recursive).
- §7.1: rustix inotify, mask, overflow mapping, network filesystems refused, ancestor rename caught by the probe, instance-per-watch.
- §7.2: `notify` 9 RDCW backend, both overflow forms, `ERROR_INVALID_FUNCTION` → `Unsupported`, share mode.
- §9.2: the "files that change during a watch" fixture is `FixtureChange` + `FixtureFactory::apply`.
- §10: E6 marked done when merged.
- §11: new decisions D9 onward: watch backends; events as state updates; non-recursive only; debounce defaults.
- §12: remove the recursive-watching open question; correct "is added in E2 as `fn capabilities(&self) -> Capabilities`" to "is not implemented; deferred (E6 decision D21)".

**`.kiro/steering/tech.md`**

- Watching row, Choice cell only: "`rustix` 1.1 inotify on Linux; `notify` 9.0 (RDCW backend) on Windows." The Layer cell and the Notes cell ("Change notifications only after the read path is stable") stay unchanged.
- "CI targets both Windows and Linux" and "CI runs the same suite on Linux and Windows" become: "CI runs on Linux only; Windows is verified through the VM harness (`tests/vm/windows/vm.sh`)."

**`.kiro/specs/engine-fs-local/` (mark superseded by `engine-watch`; do not rewrite)**

Each passage below describes code this slice changes. A marker is added next to it; the original text is kept word for word, so deleting the markers restores each file.

- `requirements.md`: the Introduction's out-of-scope sentence (~line 18), for its item "change notification (E6)" only; Requirement 15 "Watch placeholder". (Requirement 3's foreign-path rule, which names `watch`, stays true and is not touched.)
- `design.md`: out-of-scope line ~40, `watch(path, options)` section ~423-431, case-table row `watch_is_unsupported` ~580, traceability row "12 Watch" ~655, decision 21 "Watch SPI hook" ~687, decision 22 "tokio features: `rt` only" ~688 (tokio gains `sync`), future-work line ~700.
- `tasks.md` is not changed.
- The plugin-runtime spec and the Linux and Windows platform specs are not changed.

**Crate docs and manifest comments**

- `engine-fs-local/src/lib.rs`: replace "Watching (planned for E6)" with the shipped pipeline; add the `PlatformWatch` obligations to "Obligations on a `PlatformFs` implementation"; the `testing` feature list gains `FixtureChange`/`apply_on_disk`.
- `engine-fs-local/src/lib.rs` invariants (Requirements 33.7 and 33.9):
  - The obligation that no handles, descriptors or OS types escape names a `PlatformWatch` alongside a `DirCursor` as the only values that may hold an OS handle internally, and states that every `RawWatchEvent` is plain data.
  - The invariant "The SPI is synchronous" states that `PlatformWatch` methods, and the `lstat` and `canonicalize` calls made for an open watch (delivery and liveness probe), run on that watch's `morph-watch` thread, not on the tokio blocking pool; every other `PlatformFs` call still runs on `tokio::task::spawn_blocking` threads.
- `engine-fs-local/src/provider.rs`: module doc ("`watch` is the exception…") and the `watch` method doc.
- `engine-fs-local/Cargo.toml`: the comment "Normal builds keep tokio at `rt`" becomes "`rt` and `sync`".
- `engine-platform-linux/src/lib.rs`: "five synchronous questions" → six, add the `watch` row, replace "no runtime dependency beyond `engine-core` and `engine-fs-local`" with the `rustix` dependency (still no `unsafe`).
- `engine-platform-windows/src/lib.rs`: "five syscall-level operations" → six; Invariants: `unsafe` remains only in `volumes`; watching uses `notify`, whose `unsafe` lives in the dependency. The `windows-sys` comment "Only for drive enumeration" stays true because its features do not change.
- `engine-core/src/vfs/mod.rs`: `WatchStream::close` doc ("Stops watching and releases the OS watch") gains "without blocking; the release may complete shortly after"; `WatchHandle::next` doc names the three `None` cases.

---

## Dependencies

| Dependency | Version (crates.io, 2026-11-22) | Where | Why |
|---|---|---|---|
| `rustix` | 1.1.6, features `fs`, `event` | `engine-platform-linux` (Linux target) | Safe inotify, eventfd, poll |
| `notify` | 9.0.0, `default-features = false` | `engine-platform-windows` (Windows target) | Safe RDCW wrapper with overflow handling |
| `tokio` | 1.54 (unchanged), add feature `sync` | `engine-fs-local` | Bounded mpsc to the async consumer |
| `proptest` | 1.12 (unchanged) | dev | §15 |

---

## What to remember

1. Watch events are state updates keyed by `EntryId`: upsert on `Created`/`Modified`/`Renamed.new_entry`, delete on `Removed`/`Renamed.old_id`, re-list on `RescanRequired`. Every merge rule and edge case is checked against that.
2. Platforms report raw notices as plain data; EFL alone decides timing, pairing, merging and identity, using the same `canonical_dir + name` rule as `list`.
3. Closing never blocks; the OS watch is released on the watch thread shortly after, so tests wait with deadlines rather than assume instant release.
