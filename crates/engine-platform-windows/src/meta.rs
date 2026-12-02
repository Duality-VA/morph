//! Attribute-to-metadata conversion.
//!
//! Windows describes an entry with `FILE_ATTRIBUTE_*` bits, not with a leading
//! dot. This module is the single place those bits become
//! [`PlatformMeta::hidden`] and [`PlatformMeta::readonly`], so `LocalFs` never
//! has to know about attributes.
//!
//! # Rules
//!
//! - **Hidden** is `FILE_ATTRIBUTE_HIDDEN` alone. `FILE_ATTRIBUTE_SYSTEM` is
//!   ignored: Explorer shows `C:\Windows\Fonts`, and a name is not a reason to
//!   hide a folder. A leading dot means nothing on Windows.
//! - **A volume root is never hidden.** NTFS marks `C:\` itself with both
//!   attributes; honouring them would let a filter hide an entire drive.
//! - **`readonly` is a file rule.** Windows sets `FILE_ATTRIBUTE_READONLY` on
//!   `Documents`, `Desktop` and `Downloads` to mean "this folder has a
//!   `desktop.ini` customisation", not "cannot write". Reporting it as
//!   read-only would draw a lock on the user's main folders.
//! - **Kind** is decided by the file type, not the attributes. A reparse point
//!   in the final component is [`EntryKind::Symlink`] whether it is a symlink
//!   or a junction, because both redirect a path.
//! - **`link_target`** is read only for a reparse point, and never followed.
//! - **A link's stored name** is reported in `on_disk_name`: the caller passes
//!   the enumerated name during a listing, and `lstat` asks the find API. It is
//!   never read from the link's target.

use std::ffi::OsString;
use std::os::windows::fs::MetadataExt;
use std::path::Path;

use engine_core::EntryKind;
use engine_fs_local::spi::PlatformMeta;

use crate::path::{is_volume_root, to_verbatim};

/// `FILE_ATTRIBUTE_READONLY`
const ATTRIBUTE_READONLY: u32 = 0x0000_0001;
/// `FILE_ATTRIBUTE_HIDDEN`
const ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;
/// `FILE_ATTRIBUTE_SYSTEM`
const ATTRIBUTE_SYSTEM: u32 = 0x0000_0004;
/// `FILE_ATTRIBUTE_ARCHIVE`
const ATTRIBUTE_ARCHIVE: u32 = 0x0000_0020;

/// Whether these attributes make an entry hidden by Explorer's rule.
///
/// `SYSTEM` is deliberately ignored. It marks infrastructure (`C:\Windows\Fonts`
/// is `S R`, `$Recycle.Bin` is `S H`), and treating it as hidden removes folders
/// a user expects to see.
fn is_hidden(attributes: u32) -> bool {
    attributes & ATTRIBUTE_HIDDEN != 0
}

/// Converts metadata into the platform-neutral shape.
///
/// `path` is needed for one decision only: whether the entry is a volume root.
/// A directory reports no size; the length of a directory record is filesystem
/// bookkeeping, not something a user reads.
///
/// `on_disk_name` is the candidate final component supplied by the caller: the
/// enumerated name during a listing, or the stored name from
/// [`crate::volumes::on_disk_name`] for an `lstat`. It is kept only for a link.
pub(crate) fn to_platform_meta(
    path: &Path,
    meta: &std::fs::Metadata,
    on_disk_name: Option<OsString>,
) -> PlatformMeta {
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
        readonly: kind != EntryKind::Directory && attributes & ATTRIBUTE_READONLY != 0,
        hidden: !is_volume_root(path) && is_hidden(attributes),
        // Only a reparse point has a target, and reading it never follows the
        // target. A read failure leaves the hint empty rather than failing the
        // whole stat: the entry is still usable. The verbatim form matters here
        // too: a link named `link.` is only reachable through it.
        link_target: if kind == EntryKind::Symlink {
            let native = to_verbatim(path);
            std::fs::read_link(native.as_ref()).ok()
        } else {
            None
        },
        // Windows has no permission bits. The owner is a security identifier
        // that needs the account-lookup API to turn into a name, which this
        // crate does not call, so it is left unread rather than shown as a SID.
        details: engine_core::EntryDetails {
            mode: None,
            owner: None,
            group: None,
            system: Some(attributes & ATTRIBUTE_SYSTEM != 0),
            archive: Some(attributes & ATTRIBUTE_ARCHIVE != 0),
        },
        on_disk_name: if kind == EntryKind::Symlink {
            on_disk_name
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
        assert!(to_platform_meta(&path, &meta, None).hidden);
    }

    #[test]
    fn system_alone_is_visible() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = file_with_attributes(dir.path(), "system.txt", ATTRIBUTE_SYSTEM);
        let meta = fs::symlink_metadata(&path).expect("metadata");
        assert!(
            !to_platform_meta(&path, &meta, None).hidden,
            "SYSTEM alone must not hide an entry: Explorer shows C:\\Windows\\Fonts"
        );
    }

    #[test]
    fn dotfile_is_not_hidden_on_windows() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = plain_file(dir.path(), ".dotfile");
        let meta = fs::symlink_metadata(&path).expect("metadata");
        assert!(
            !to_platform_meta(&path, &meta, None).hidden,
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
        let converted = to_platform_meta(path, &meta, None);
        assert_eq!(converted.kind, EntryKind::Directory);
        assert!(
            !converted.hidden,
            "NTFS marks C:\\ HIDDEN|SYSTEM; honouring that would hide a drive"
        );
    }

    #[test]
    fn readonly_attribute_is_reported_for_a_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = file_with_attributes(dir.path(), "ro.txt", ATTRIBUTE_READONLY);
        let meta = fs::symlink_metadata(&path).expect("metadata");
        assert!(to_platform_meta(&path, &meta, None).readonly);
    }

    #[test]
    fn readonly_on_a_directory_is_not_reported() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("customised");
        // Windows sets READONLY on folders that carry a desktop.ini; it does not
        // mean the folder cannot be written to.
        std::fs::create_dir(&path).expect("create dir");
        let mut permissions = fs::metadata(&path).expect("metadata").permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).expect("set readonly");

        let meta = fs::symlink_metadata(&path).expect("metadata");
        let converted = to_platform_meta(&path, &meta, None);
        assert_eq!(converted.kind, EntryKind::Directory);
        assert!(
            !converted.readonly,
            "READONLY on a folder means desktop.ini, not read-only access"
        );
    }

    #[test]
    fn directory_reports_no_size() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = fs::symlink_metadata(dir.path()).expect("metadata");
        assert_eq!(to_platform_meta(dir.path(), &path, None).size, None);
    }

    #[test]
    fn file_reports_its_size() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("sized.bin");
        fs::write(&path, b"12345").expect("write");
        let meta = fs::symlink_metadata(&path).expect("metadata");
        assert_eq!(to_platform_meta(&path, &meta, None).size, Some(5));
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
        let converted = to_platform_meta(&link, &meta, crate::volumes::on_disk_name(&link));
        assert_eq!(converted.kind, EntryKind::Symlink);
        assert!(
            converted.link_target.is_some(),
            "a junction must report its target without being followed"
        );
        assert_eq!(
            converted.on_disk_name.as_deref(),
            Some(std::ffi::OsStr::new("link")),
            "the stored final component is what identity needs"
        );
    }
}
