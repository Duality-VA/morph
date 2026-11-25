#![deny(unsafe_code)]
#![warn(missing_docs)]

//! Windows implementation of the `PlatformFs` SPI.
//!
//! `engine-fs-local` owns everything portable: paging, hidden filtering, scope
//! checks, identity, async dispatch. This crate supplies the syscall-level
//! operations Windows needs, and nothing else.
//!
//! On any non-Windows target this crate compiles to just the filename rules, so
//! `cargo test --workspace` keeps working on Linux and macOS.
//!
//! # Windows rules this crate owns
//!
//! - **Hidden** is `FILE_ATTRIBUTE_HIDDEN` alone. `FILE_ATTRIBUTE_SYSTEM` is
//!   ignored, because Explorer shows `C:\Windows\Fonts` and infra bits are not a
//!   reason to hide a folder. A leading dot means nothing on Windows. A volume
//!   root is never hidden, because NTFS marks `C:\` itself with both
//!   attributes.
//! - **`readonly` is a file rule.** On a folder the bit means "has a
//!   `desktop.ini` customisation", not "cannot write".
//! - **Junctions and symlinks** are reparse points. They are reported as
//!   [`engine_core::EntryKind::Symlink`] and never followed, except that
//!   opening a directory is navigation.
//! - **`\\?\` verbatim paths** are the long-path escape hatch. The OS reads
//!   their `.` and `..` literally, so they are never folded lexically. Plain
//!   paths stay plain inside the engine and are rewritten at each syscall
//!   (`path::to_verbatim`), so a name Win32 would otherwise rewrite — `trail.`,
//!   `name `, `nul.txt` — stays reachable.
//! - **Identity crosses case and spelling for files and directories.**
//!   `C:\Fixture\Report.TXT` and `c:\fixture\report.txt` are one file and yield
//!   one [`engine_core::EntryId`]. A link's own final component is read with
//!   `FindFirstFileW`, which returns the stored spelling without following the
//!   link, so one link has one id as well.
//! - **Sharing violations are `Busy`.** OS errors 32 and 33 mean another
//!   process holds the file, which the UI shows as "in use".
//!
//! # Invariants
//!
//! - `unsafe` is permitted in [`volumes`], [`ffi_ops`], and [`recycle_policy`]
//!   only: Win32 drive enumeration has no `std` equivalent, and neither has a
//!   non-replacing rename (`MoveFileExW`), setting the hidden attribute on an
//!   existing entry (`SetFileAttributesW`), or reading the registry policy
//!   that decides whether the Recycle Bin would keep an entry
//!   (`RegGetValueW`, `GetVolumeNameForVolumeMountPointW`). Every block there
//!   carries a `// SAFETY:` comment, and
//!   `crates/engine-core/tests/unsafe_policy.rs` lists exactly those three
//!   files. Watching uses `notify`, whose `unsafe` code lives in that dependency
//!   and not in this crate.
//! - No `unwrap` or `expect` on filesystem input outside tests.
//! - Every public item carries a contract doc comment.

#[cfg(windows)]
mod cursor;
#[cfg(windows)]
mod error;
#[cfg(windows)]
mod ffi_ops;
#[cfg(windows)]
mod meta;
#[cfg_attr(not(windows), allow(dead_code))]
mod names;
#[cfg(windows)]
mod ops;
#[cfg(windows)]
mod path;
#[cfg(windows)]
mod platform;
#[cfg_attr(not(windows), allow(dead_code))]
mod recycle_policy;
#[cfg(windows)]
mod trash;
#[cfg_attr(not(windows), allow(dead_code))]
mod trash_error;
#[cfg(windows)]
mod volumes;
#[cfg(windows)]
mod watch;

#[cfg(windows)]
pub use platform::WindowsPlatform;
