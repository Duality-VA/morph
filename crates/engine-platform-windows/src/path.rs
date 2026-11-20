//! Path rules for Windows spellings.
//!
//! Two rules live here, both of them pure functions so they can be tested
//! without touching a disk:
//!
//! - **Verbatim stripping.** `std::fs::canonicalize` returns `\\?\C:\…`. The
//!   platform strips that prefix when the remaining path is a valid ordinary
//!   path within `MAX_PATH`, and keeps it otherwise. Stripping keeps an entry's
//!   identity equal to the drive root that `roots()` reports, and keeps error
//!   messages readable.
//! - **Drive-root detection.** A path with no parent is a volume root, which is
//!   what exempts `C:\` from the hidden-attribute rule.
//!
//! Empty until the path step lands.
