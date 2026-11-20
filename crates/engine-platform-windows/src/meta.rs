//! Attribute-to-metadata conversion.
//!
//! Windows describes an entry with `FILE_ATTRIBUTE_*` bits, not with a leading
//! dot. This module is the single place those bits become
//! [`PlatformMeta::hidden`] and [`PlatformMeta::readonly`], so `LocalFs` never
//! has to know about attributes.
//!
//! # Rules
//!
//! - **Hidden** is `FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM`. A leading
//!   dot is not hidden on Windows.
//! - **A volume root is never hidden.** NTFS marks `C:\` itself with both
//!   attributes; honouring them would let a filter hide an entire drive.
//! - **Kind** is decided by the file type, not the attributes. A reparse point
//!   in the final component is [`EntryKind::Symlink`] whether it is a symlink
//!   or a junction, because both redirect a path.
//! - **`link_target`** is read only for a reparse point, and never followed.

use std::os::windows::fs::MetadataExt;
use std::path::Path;

use engine_core::EntryKind;
use engine_fs_local::spi::PlatformMeta;

/// `FILE_ATTRIBUTE_READONLY`
const ATTRIBUTE_READONLY: u32 = 0x0000_0001;
/// `FILE_ATTRIBUTE_HIDDEN`
const ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;
/// `FILE_ATTRIBUTE_SYSTEM`
const ATTRIBUTE_SYSTEM: u32 = 0x0000_0004;

/// Whether these attributes make an entry hidden by Windows' own rule.
///
/// `SYSTEM` counts as hidden because `$Recycle.Bin` and `System Volume
/// Information` carry it without `HIDDEN`, and both are noise in a browser.
fn is_hidden(attributes: u32) -> bool {
    attributes & (ATTRIBUTE_HIDDEN | ATTRIBUTE_SYSTEM) != 0
}

/// Whether a path is a volume root, which is exempt from the hidden rule.
///
/// `C:\` has no parent, so a path with no final name is a root.
fn is_volume_root(path: &Path) -> bool {
    path.parent().is_none()
}

/// Converts metadata into the platform-neutral shape.
///
/// `path` is needed for one decision only: whether the entry is a volume root.
/// A directory reports no size; the length of a directory record is filesystem
/// bookkeeping, not something a user reads.
pub(crate) fn to_platform_meta(path: &Path, meta: &std::fs::Metadata) -> PlatformMeta {
    let file_type = meta.file_type();

    let kind = if file_type.is_symlink() {
        EntryKind::Symlink
    } else if file_type.is_dir() {
        EntryKind::Directory
    } else {
        EntryKind::File
    };

    let attributes = meta.file_attributes();

    PlatformMeta {
        kind,
        size: if kind == EntryKind::File {
            Some(meta.len())
        } else {
            None
        },
        modified: meta.modified().ok(),
        created: meta.created().ok(),
        accessed: meta.accessed().ok(),
        readonly: attributes & ATTRIBUTE_READONLY != 0,
        hidden: !is_volume_root(path) && is_hidden(attributes),
        // Only a reparse point has a target, and reading it never follows the
        // target. A read failure leaves the hint empty rather than failing the
        // whole stat: the entry is still usable.
        link_target: if kind == EntryKind::Symlink {
            std::fs::read_link(path).ok()
        } else {
            None
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;

    /// Creates a file with the given attribute bits at creation time.
    fn file_with_attributes(dir: &Path, name: &str, attributes: u32) -> std::path::PathBuf {
        let path = dir.join(name);
        OpenOptions::new()
            .create(true)
            .write(true)
            .attributes(attributes)
            .open(&path)
            .expect("create fixture file");
        path
    }

    fn plain_file(dir: &Path, name: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        fs::write(&path, b"x").expect("write fixture file");
        path
    }

    #[test]
    fn hidden_attribute_is_hidden() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = file_with_attributes(dir.path(), "hidden.txt", ATTRIBUTE_HIDDEN);
        let meta = fs::symlink_metadata(&path).expect("metadata");
        assert!(to_platform_meta(&path, &meta).hidden);
    }

    #[test]
    fn system_attribute_is_hidden_too() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = file_with_attributes(dir.path(), "system.txt", ATTRIBUTE_SYSTEM);
        let meta = fs::symlink_metadata(&path).expect("metadata");
        assert!(
            to_platform_meta(&path, &meta).hidden,
            "SYSTEM carries hiddenness for $Recycle.Bin and friends"
        );
    }

    #[test]
    fn dotfile_is_not_hidden_on_windows() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = plain_file(dir.path(), ".dotfile");
        let meta = fs::symlink_metadata(&path).expect("metadata");
        assert!(
            !to_platform_meta(&path, &meta).hidden,
            "a leading dot means nothing on Windows"
        );
    }

    #[test]
    fn volume_root_is_never_hidden() {
        let path = Path::new(r"C:\");
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(err) => panic!("C:\\ must exist on a Windows host: {err}"),
        };
        let converted = to_platform_meta(path, &meta);
        assert_eq!(converted.kind, EntryKind::Directory);
        assert!(
            !converted.hidden,
            "NTFS marks C:\\ HIDDEN|SYSTEM; honouring that would hide a drive"
        );
    }

    #[test]
    fn readonly_attribute_is_reported() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = file_with_attributes(dir.path(), "ro.txt", ATTRIBUTE_READONLY);
        let meta = fs::symlink_metadata(&path).expect("metadata");
        assert!(to_platform_meta(&path, &meta).readonly);
    }

    #[test]
    fn directory_reports_no_size() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = fs::symlink_metadata(dir.path()).expect("metadata");
        assert_eq!(to_platform_meta(dir.path(), &path).size, None);
    }

    #[test]
    fn file_reports_its_size() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("sized.bin");
        fs::write(&path, b"12345").expect("write");
        let meta = fs::symlink_metadata(&path).expect("metadata");
        assert_eq!(to_platform_meta(&path, &meta).size, Some(5));
    }

    #[test]
    fn junction_is_a_symlink_with_a_target() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("target");
        fs::create_dir(&target).expect("create target");
        let link = dir.path().join("link");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target)
            .status()
            .expect("run mklink");
        assert!(status.success(), "mklink /J does not need elevation");

        let meta = fs::symlink_metadata(&link).expect("metadata");
        let converted = to_platform_meta(&link, &meta);
        assert_eq!(converted.kind, EntryKind::Symlink);
        assert!(
            converted.link_target.is_some(),
            "a junction must report its target without being followed"
        );
    }
}
