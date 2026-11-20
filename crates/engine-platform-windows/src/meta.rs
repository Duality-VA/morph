//! Attribute-to-metadata conversion.
//!
//! Windows describes an entry with `FILE_ATTRIBUTE_*` bits, not with a leading
//! dot. This module turns `std::fs::Metadata` into [`PlatformMeta`] so the rule
//! lives in exactly one place.
//!
//! Rules this module will own:
//!
//! - `hidden` is `FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM`, and is forced
//!   to `false` for a volume root, because NTFS marks `C:\` itself with both.
//! - `readonly` is `FILE_ATTRIBUTE_READONLY`.
//! - `kind` is `Directory`, `File`, or `Symlink`; a reparse point in the final
//!   component is `Symlink` whether it is a symlink or a junction.
//! - `link_target` is read only for reparse points, never followed.
//!
//! Empty until the metadata step lands.

use engine_fs_local::spi::PlatformMeta;

/// Converts metadata into the platform-neutral shape.
///
/// Not implemented yet: the metadata step fills this in together with the
/// volume-root exception, so both rules are written and tested at once.
#[allow(dead_code, reason = "implemented in the metadata step")]
pub(crate) fn to_platform_meta(meta: &std::fs::Metadata) -> PlatformMeta {
    // Compiles today and never panics: the caller decides what an empty meta
    // means once the real conversion exists.
    PlatformMeta {
        kind: if meta.is_dir() {
            engine_core::EntryKind::Directory
        } else {
            engine_core::EntryKind::File
        },
        size: meta.len().into(),
        modified: meta.modified().ok(),
        created: meta.created().ok(),
        accessed: meta.accessed().ok(),
        readonly: meta.permissions().readonly(),
        hidden: false,
        link_target: None,
    }
}
