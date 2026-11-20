#![deny(unsafe_code)]
#![warn(missing_docs)]
// Scaffolding: every piece here is consumed by the step that follows it
// (roots, open_dir, lstat). Remove this line once the platform is complete, so
// genuinely dead code is caught again.
#![allow(
    dead_code,
    reason = "scaffolding for the following implementation steps"
)]

//! Windows implementation of the `PlatformFs` SPI.
//!
//! `engine-fs-local` owns everything portable: paging, hidden filtering, scope
//! checks, identity, async dispatch. This crate supplies the five syscall-level
//! operations Windows needs, and nothing else.
//!
//! On any non-Windows target this crate compiles to an empty library, so
//! `cargo test --workspace` keeps working on Linux and macOS.
//!
//! # Windows rules this crate owns
//!
//! - **Hidden** is the `FILE_ATTRIBUTE_HIDDEN` or `FILE_ATTRIBUTE_SYSTEM`
//!   attribute. A leading dot means nothing on Windows. A volume root is never
//!   hidden, because NTFS marks `C:\` itself with both attributes.
//! - **Junctions and symlinks** are reparse points. They are reported as
//!   [`engine_core::EntryKind::Symlink`] and never followed, except that
//!   opening a directory is navigation.
//! - **`\\?\` verbatim paths** are the long-path escape hatch. The OS reads
//!   their `.` and `..` literally, so they are never folded lexically.
//! - **Identity crosses case and spelling.** `C:\Fixture\Report.TXT` and
//!   `c:\fixture\report.txt` are one file and must yield one
//!   [`engine_core::EntryId`].
//! - **Sharing violations are `Busy`.** OS errors 32 and 33 mean another
//!   process holds the file, which the UI shows as "in use".
//!
//! # Invariants
//!
//! - `unsafe` is permitted in [`volumes`] only, because Win32 drive
//!   enumeration has no `std` equivalent. Every block there carries a
//!   `// SAFETY:` comment.
//! - No `unwrap` or `expect` on filesystem input outside tests.
//! - Every public item carries a contract doc comment.

#[cfg(windows)]
mod cursor;
#[cfg(windows)]
mod error;
#[cfg(windows)]
mod meta;
#[cfg(windows)]
mod path;
#[cfg(windows)]
mod platform;
#[cfg(windows)]
mod volumes;

#[cfg(windows)]
pub use platform::WindowsPlatform;
