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
//! - **The SPI is synchronous.** [`spi::PlatformFs`] and [`spi::DirCursor`]
//!   methods may block and carry no async code. [`provider::LocalFs`] calls
//!   them only from `tokio::task::spawn_blocking` threads, so a platform
//!   author never needs to learn async. Calling `LocalFs` outside a tokio
//!   runtime returns `EngineError::Internal` instead of panicking.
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
//!    [`spi::DirCursor`], which this crate owns and drops.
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
//! # Watching (planned for E6)
//!
//! `Vfs::watch` currently runs the scope check and returns
//! `EngineError::Unsupported` with operation `watch`. It never panics and
//! never returns an empty handle, so callers can fall back to manual refresh.
//!
//! E6 will add an SPI method roughly shaped like
//! `fn watch(&self, path: &Path, recursive: bool) -> PlatformResult<Box<dyn PlatformWatch>>`.
//! The platform will yield raw events; this crate will convert them to
//! `ChangeEvent` and own debouncing. The method is not added now because the
//! event model is not designed yet, and adding it would freeze a guess into
//! the SPI that the platform crates implement.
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
//!   `CountingPlatform` and `GatedPlatform` decorators, the fixture API, and
//!   `run_contract_suite`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod blocking;
mod convert;
mod cursor;
mod error;
mod identity;
pub mod provider;
pub mod spi;
#[cfg(feature = "testing")]
pub mod testing;
