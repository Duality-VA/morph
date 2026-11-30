//! Shared local filesystem provider and platform SPI (EFL).
//!
//! This crate sits between the platform crates and `engine-core`. It defines
//! two things:
//!
//! 1. [`spi::PlatformFs`], a synchronous trait that `engine-platform-linux`
//!    (E3) and `engine-platform-windows` (E4) implement. It is the only seam
//!    that touches the operating system.
//! 2. [`provider::LocalFs`], the portable implementation of
//!    `engine_core::Vfs` on top of any `P: PlatformFs`. It owns async
//!    dispatch, scope checks, DTO conversion, hidden filtering, cursor
//!    pagination, identity derivation, and error context.
//!
//! The crate makes no syscalls of its own. Behind the `testing` feature it
//! also ships an in-memory fake platform and a reusable contract suite.
//!
//! # Three invariants
//!
//! - **The SPI is synchronous.** [`spi::PlatformFs`], [`spi::DirCursor`], and
//!   [`spi::PlatformWatch`] methods may block and carry no async code. Every
//!   `PlatformFs` call but the watch ones runs on a
//!   `tokio::task::spawn_blocking` thread; a watch's `next_events`, and the
//!   `lstat` and `canonicalize` calls made for an open watch (delivery and the
//!   liveness probe), run on that watch's own `morph-watch` thread, never on
//!   the blocking pool or a worker. A platform author never needs to learn
//!   async. Calling `LocalFs` outside a tokio runtime returns
//!   `EngineError::Internal` instead of panicking.
//! - **Display strings are lossy, paths are not.** `Entry::display_name` and
//!   `Entry::symlink_target` are lossy UTF-8 forms meant for presentation and
//!   error messages. Paths and ids are built from the native `OsString` name
//!   ([`spi::PlatformEntry::name`]), so a non-UTF-8 name survives listing
//!   byte for byte.
//! - **One `lstat` per entry.** When a [`spi::DirCursor`] supplies
//!   [`spi::PlatformEntry::meta`], listing makes no further metadata call.
//!   When it does not, `LocalFs` makes exactly one `lstat` for that entry. A
//!   platform that can fill `meta` cheaply (`d_type`, `FindFirstFile` data)
//!   removes that call without any change in this crate.
//!   This is a claim about *listing*. A `stat` costs two platform calls —
//!   one `lstat` plus one `canonicalize` of the parent — because an entry's
//!   id is the canonical parent plus its own unresolved name.
//!
//! # Obligations on a `PlatformFs` implementation
//!
//! These are the SPI contract for E3 and E4. The contract suite checks them.
//!
//! 1. No method panics on any input. OS errors map through
//!    [`spi::PlatformError::from_io`] unless the platform has a more precise
//!    classification.
//! 2. `lstat` never follows the final component. Parent components may be
//!    resolved.
//! 3. A [`spi::DirCursor`] never yields `.` or `..`, never returns more than
//!    `max` entries, and stays exhausted once it returns an empty batch.
//! 4. `read_at` returns at most `max_bytes` bytes. An offset at or past the end
//!    returns empty bytes, not an error. A directory returns
//!    [`spi::PlatformError::IsDirectory`].
//! 5. `canonicalize` and `roots` return absolute paths. A missing path returns
//!    [`spi::PlatformError::NotFound`].
//! 6. [`spi::PlatformMeta::hidden`] follows the platform's own rule (dotfile on
//!    Linux, attributes on Windows). This crate never inspects names to guess.
//! 7. No handles, descriptors, or OS types escape, except inside a
//!    [`spi::DirCursor`] or a [`spi::PlatformWatch`], which this crate owns and
//!    drops. Every [`spi::RawWatchEvent`] is plain data: an `OsString` name, an
//!    integer rename key, and a reason.
//! 8. A [`spi::PlatformWatch`] honours its own obligations: no method panics;
//!    `next_events` returns at most `max` events and keeps the surplus in
//!    arrival order; a pending event is returned without waiting; an empty
//!    vector means "timed out or woken"; `None` blocks until an event or a
//!    `wake()`; a blocked `next_events` returns within 50 ms of `wake()`;
//!    `Err` is fatal for that watch; names are single components in native
//!    form; lost notices become [`spi::RawWatchEvent::Overflow`] instead of a
//!    silent gap; `WatchedGone` is the last event; access-only notices are
//!    never reported; `wake()` never blocks and stays harmless after the watch
//!    is dropped; and dropping the watch releases every OS resource within 5 s.
//! 9. **Creating calls never replace.** `create_dir`, `create_new`,
//!    `create_symlink`, and `rename_noreplace` fail with
//!    [`spi::PlatformError::AlreadyExists`] when anything, including a
//!    dangling link, exists at the target.
//! 10. **No new call follows a final link.** `open_read` refuses a link;
//!     `remove_file` and `trash` act on the link itself; `rename_noreplace`
//!     moves the link itself.
//! 11. **`open_read` never blocks on a special file.** It returns
//!     [`spi::PlatformError::Unsupported`] for anything but a regular file, and
//!     it opens in a way that cannot block (Linux `O_NONBLOCK`).
//! 12. **Handles live only in readers and writers.** A [`spi::PlatformReader`]
//!     or [`spi::PlatformWriter`] is, with [`spi::DirCursor`] and
//!     [`spi::PlatformWatch`], the only place an OS handle may live. Dropping
//!     one releases the handle.
//! 13. **`trash` refuses rather than destroys.** Where no restorable trash
//!     exists it returns [`spi::PlatformError::Unsupported`] with operation
//!     `trash` without touching the entry.
//! 14. **`validate_name` is pure.** No syscall, no panic, deterministic.
//!
//! [`spi::PlatformFs`] is object-safe, so `LocalFs<dyn PlatformFs>` works.
//!
//! # Reads and `max_bytes: 0`
//!
//! `Vfs::read` returns at most `min(max_bytes, max_read_bytes)` bytes from
//! `offset`. `eof` is `true` exactly when `offset + bytes.len()` reaches the
//! file size, so an offset at or past the end gives empty bytes with
//! `eof: true` and no error. A request above
//! [`provider::LocalFsConfig::max_read_bytes`] is clamped: the caller sees
//! `eof: false` and continues from the new offset.
//!
//! `max_bytes: 0` is a probe. It returns empty bytes and
//! `eof = offset >= file size`, and it still touches the file: a missing path
//! is `NotFound` and a directory is `IsDirectory`. Use it to learn whether an
//! offset is at the end without transferring data.
//!
//! # Listing, cursors, and tokens
//!
//! `Vfs::list` filters hidden entries before paging, so a page is short only
//! when the directory is exhausted. A look-ahead entry decides whether a page
//! carries a `next_cursor`, so the last page is never empty unless the whole
//! listing is. Order is whatever the platform yields; this crate never sorts.
//!
//! A `next_cursor` is an opaque, **single-use** token (32 lowercase hex
//! characters that never encode a path). Resuming a listing consumes the
//! token and issues a fresh one with the next page, so two concurrent
//! requests cannot both resume the same listing. The token only resumes the
//! same directory with the same `include_hidden` value. `limit` may change
//! between pages.
//!
//! A parked listing holds an open [`spi::DirCursor`]. If the caller stops
//! paging, the listing is evicted after sitting idle for
//! [`provider::LocalFsConfig::cursor_ttl`] (60 seconds by default), or as the
//! least recently used one when [`provider::LocalFsConfig::max_open_cursors`]
//! (256 by default) is reached. Eviction runs lazily on each `list` call, so
//! there is no background task. Dropping the `list` future also closes the
//! cursor and invalidates the token.
//!
//! An unknown, used, expired, evicted, or mismatched token returns
//! `EngineError::InvalidPath` with the reason `unknown or expired cursor` or
//! `cursor belongs to a different listing`, because `engine-core` has no
//! cursor-specific error. An error while filling a page drops the listing, so
//! the caller restarts it.
//!
//! # Roots
//!
//! `Vfs::roots` returns one `Root` per distinct path the platform reports, in
//! the platform's order; a repeated path keeps its first occurrence. The root
//! id is `"root-"` plus the hex identity of the root path, so it is stable
//! across calls and restarts. A non-absolute root path is a platform bug and
//! gives `EngineError::Internal`; a platform failure gives `EngineError::Io`
//! with a message starting `roots:`.
//!
//! # Watching
//!
//! `Vfs::watch` opens a real watch on one directory. The pipeline:
//!
//! 1. The scope check runs first: a path of another provider is `InvalidPath`
//!    with no platform call. `recursive: true` returns
//!    `Unsupported("watch.recursive")` before any platform call.
//! 2. The directory opens on its Canonical_Directory: `canonicalize`, then
//!    `lstat` (a non-directory is `NotDirectory`), then `PlatformFs::watch`.
//!    A missing path is `NotFound`, an unreadable one `PermissionDenied`.
//! 3. One `morph-watch` thread per open watch polls the platform, so the async
//!    executor never waits on the OS.
//! 4. Raw events are debounced: 100 ms by default, clamped to 10 ms through
//!    `watch_debounce_max` (2 s by default), with a hard cap of ten times the
//!    debounce.
//! 5. Each delivery window merges its events per name: one upsert, delete, or
//!    rename per name, in a deterministic order.
//! 6. Every delivered name costs exactly one `lstat`, at delivery, so the
//!    `Entry` is current and a name that vanished becomes `Removed`.
//! 7. Events are sent through a bounded queue of `watch_queue_capacity`
//!    entries (256 by default). A consumer that stops reading costs bounded
//!    memory: the rest of that flush is dropped and one `RescanRequired` is
//!    queued once space frees.
//! 8. `RescanRequired` is also produced on an OS overflow, a delivery `lstat`
//!    error, and a window with more than 4096 distinct names.
//! 9. The stream ends after the watched directory is deleted, moved, or
//!    unmounted, and after a fatal platform error: `RescanRequired` (or
//!    `Some(Err(_))`) first, then `None`.
//!
//! `close()` and dropping a handle never block; the OS watch is released on
//! the watch thread shortly afterwards. One limitation remains: if an ancestor
//! of the watched directory is renamed and a new directory is created at the
//! old path within one `watch_liveness_interval`, the liveness probe sees the
//! same path and the watch keeps following the old directory instead of
//! ending.
//!
//! # Operations: copy, move, trash, delete
//!
//! `engine_core::Vfs::start` is the one entry point, and the shell is the only
//! caller. `LocalFs` validates the request's shape on the caller's thread, then
//! on a blocking thread canonicalizes the destination, derives an identity key
//! per source exactly as `stat` does, collapses duplicates, drops a source
//! strictly inside another for `Move`, `Trash`, and `DeletePermanently`, and
//! refuses a destination inside a source directory. A request that cannot run
//! returns `Err` and touches nothing.
//!
//! A named `morph-op` thread then runs the items in request order, sending
//! `engine_core::OperationEvent` values through a bounded queue. `Progress` is
//! throttled by `operation_progress_interval` and dropped when the queue is
//! full; every other event waits for space. The run ends with exactly one
//! `Finished`, including after a panic.
//!
//! Copy, and the copy half of a cross-device move, stream chunks of
//! `operation_chunk_size` bytes through one buffer per operation, record every
//! entry they create, and roll those back on failure or cancellation, newest
//! first. Nothing is overwritten: a taken name becomes `name (n)` through
//! `names::keep_both`. A move tries `rename_noreplace` first; a cross-device
//! rename is the signal to copy with durable finishing, then delete the source
//! without cancellation checks.
//!
//! `operation_queue_capacity` sets the queue size, where 0 means 1. The three
//! settings exist so tests can use small chunks and a controllable throttle;
//! the defaults are 1 MiB, 100 ms, and 64 events.
//!
//! # How to add a platform
//!
//! 1. Implement [`spi::PlatformFs`] and [`spi::DirCursor`] for the operating
//!    system, following the obligations above.
//! 2. Write a `FixtureFactory` that materialises a `Fixture` on that
//!    platform's disk and reports its `Capabilities`. For example, Linux CI
//!    running as root cannot produce `PermissionDenied`, so it reports
//!    `permission_denied: false`.
//! 3. Enable the `testing` feature in a dev-dependency and call
//!    `engine_fs_local::testing::run_contract_suite(&factory)` from an
//!    integration test.
//! 4. Wrap the platform with [`provider::LocalFs::new`] in the application.
//!
//! Passing the suite with no unexpected skips defines a conforming platform.
//! The report lists every skipped case with a reason, so a skip is never
//! mistaken for a pass.
//!
//! ```text
//! // tests/contract.rs, in the platform crate
//! #[test]
//! fn linux_platform_conforms() {
//!     let report = engine_fs_local::testing::run_contract_suite(&LinuxFactory);
//!     assert!(report.is_complete(), "skipped: {:?}", report.skipped);
//! }
//! ```
//!
//! # Features
//!
//! - `testing`: public `testing` module with `FakePlatform`, the
//!   `CountingPlatform` and `GatedPlatform` decorators, the fixture API
//!   (`Fixture`, `FixtureChange`, `FixtureFactory::apply`, `apply_on_disk`),
//!   and `run_contract_suite`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod blocking;
mod convert;
mod cursor;
mod edit;
mod error;
mod identity;
pub mod names;
mod ops;
pub mod provider;
pub mod spi;
#[cfg(feature = "testing")]
pub mod testing;
mod watch;
mod write;
