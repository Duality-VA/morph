//! Linux implementation of the platform SPI from `engine-fs-local` (slice E3).
//!
//! This crate provides [`LinuxPlatform`], the
//! [`PlatformFs`](engine_fs_local::spi::PlatformFs) implementation that
//! [`LocalFs`](engine_fs_local::provider::LocalFs) uses on Linux. Everything
//! portable — paging, hidden filtering, identity, scope checks, async dispatch,
//! and error context — already lives in `engine-fs-local`; this crate answers
//! six synchronous questions:
//!
//! | SPI method | Linux mechanism |
//! |---|---|
//! | `roots` | `std::env::home_dir`, `/`, and `/proc/self/mountinfo` |
//! | `open_dir` | `std::fs::read_dir` wrapped in a [`DirCursor`](engine_fs_local::spi::DirCursor) |
//! | `lstat` | `std::fs::symlink_metadata` plus `std::fs::read_link` |
//! | `read_at` | a type check, `File::open`, and `FileExt::read_at` (`pread`) |
//! | `canonicalize` | `std::fs::canonicalize` (`realpath`) |
//! | `watch` | `rustix` inotify, an eventfd, and `poll` |
//!
//! [`LinuxPlatform`] is stateless, so one value can serve any number of
//! providers and threads. Every method blocks; `LocalFs` calls it only from
//! blocking threads, and a watch's own thread for the watch calls. The crate
//! depends on `rustix` for the safe inotify, eventfd and poll bindings, and
//! still contains no `unsafe` code.
//!
//! # Linux rules this crate implements
//!
//! - **Dotfiles are hidden.** An entry is hidden exactly when the bytes of its
//!   final path component start with `.`. The rule uses the name only, so it
//!   also holds for broken links and for entries whose metadata could not be
//!   read.
//! - **Names are bytes.** Directory enumeration reports each name as the
//!   native `OsString`, never a lossy conversion, so a name that is not valid
//!   Unicode survives listing, `stat`, and `read`.
//! - **Symlinks are reported, not followed.** `lstat` and the directory cursor
//!   report a final-component symlink as
//!   [`EntryKind::Symlink`](engine_core::EntryKind) with its target.
//!   `open_dir`, `read_at`, and `canonicalize` follow, as the SPI requires.
//! - **`created` is the birth time or nothing.** It comes from the `statx`
//!   birth time when the kernel and filesystem record one, and is `None`
//!   otherwise. It is never filled in from `modified` or `ctime`.
//! - **Reads cannot hang.** `read_at` checks the file type before opening the
//!   file, so a FIFO (whose `open` blocks until a writer appears) and an
//!   endless device file return
//!   [`PlatformError::Unsupported`](engine_fs_local::spi::PlatformError) without
//!   being opened.
//!
//! # Trash
//!
//! `trash` moves one entry to the freedesktop.org Trash through the `trash`
//! crate, and refuses with `Unsupported` and operation `trash` where no
//! restorable trash can hold it: removable media, a network share, or another
//! device whose mount has no per-volume trash to create. A link is trashed as
//! the link, never as its target.
//!
//! # Roots
//!
//! `roots` never fails. It returns, in order:
//!
//! 1. the home directory as `RootKind::Home` with the label `"Home"`, when
//!    `std::env::home_dir()` is an absolute path that names an existing
//!    directory;
//! 2. `/` as `RootKind::Filesystem` with no label;
//! 3. the mounts from `/proc/self/mountinfo` that are useful to a user:
//!    network shares anywhere, anything strictly below `/media` or
//!    `/run/media` as `RootKind::Removable`, and anything strictly below
//!    `/mnt` as `RootKind::Drive`.
//!
//! Pseudo filesystems (`proc`, `sysfs`, `cgroup2`, `tmpfs`, `squashfs`,
//! `overlay`, and the rest of the set in `roots.rs`) are never offered. When
//! `$HOME` is empty, relative, or not a directory — as under `sudo` or cron —
//! the home root is omitted rather than reported relative. When
//! `/proc/self/mountinfo` is missing or unreadable, the result is the home root
//! (if any) and `/`. A path that repeats an earlier root's path is dropped, so
//! the first occurrence keeps its kind and label.
//!
//! # Non-Linux targets
//!
//! On any target that is not Linux the crate compiles to an empty library, so
//! `cargo test --workspace` stays green on Windows. The tests and the `ls`
//! example are gated the same way, and the example exits non-zero with a
//! "Linux only" message.
//!
//! # Usage
//!
//! ```text
//! use std::sync::Arc;
//! use engine_core::{ListOptions, ProviderId, Vfs, VfsPath};
//! use engine_fs_local::provider::LocalFs;
//! use engine_platform_linux::LinuxPlatform;
//!
//! let fs = LocalFs::new(ProviderId::new("local"), Arc::new(LinuxPlatform::new()));
//! let root = VfsPath::new(ProviderId::new("local"), "/")?;
//! let page = fs.list(&root, ListOptions::default()).await?;
//! ```
//!
//! To see it end to end, run
//! `cargo run -p engine-platform-linux --example ls -- /some/directory`.

// Off Linux this crate compiles to nothing, so the links in these docs name
// items that are not there. They resolve where the crate is built, which is
// also the only place the dependencies that define them are declared. This
// comes before the crate-level `cfg`, which strips every attribute after it.
#![cfg_attr(not(target_os = "linux"), allow(rustdoc::broken_intra_doc_links))]
#![cfg(target_os = "linux")]
#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod cursor;
mod ids;
mod meta;
mod names;
mod ops;
mod platform;
mod roots;
mod trash;
mod watch;

pub use platform::LinuxPlatform;
