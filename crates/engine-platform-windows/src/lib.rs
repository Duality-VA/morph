#![deny(unsafe_code)]
#![warn(missing_docs)]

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
//! - `unsafe` is permitted in [`volumes`] only, because Win32 drive
//!   enumeration has no `std` equivalent. Every block there carries a
//!   `// SAFETY:` comment. Watching uses `notify`, whose `unsafe` code lives in
//!   that dependency and not in this crate.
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
mod watch;

#[cfg(windows)]
pub use platform::WindowsPlatform;
