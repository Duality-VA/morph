//! Conversion from `std::fs::Metadata` to
//! [`PlatformMeta`](engine_fs_local::spi::PlatformMeta).
//!
//! One function serves both `lstat` and the directory cursor, so the kind
//! mapping, the dotfile rule, and the timestamp rules are defined once.

use std::ffi::OsStr;
use std::fs::{self, Metadata};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use engine_core::EntryKind;
use engine_fs_local::spi::PlatformMeta;

/// Converts metadata that was read **without following a final symlink**.
///
/// `name` is the entry's final path component, used only for the dotfile rule;
/// pass `None` when there is none (the filesystem root). `link_path` is read
/// with [`fs::read_link`] only when the entry is a symlink; when that read
/// fails — the link was replaced between the two calls — `link_target` is
/// `None` and the call still succeeds.
pub(crate) fn meta_from(md: &Metadata, name: Option<&OsStr>, link_path: &Path) -> PlatformMeta {
    let file_type = md.file_type();
    // The symlink test comes first: `symlink_metadata` reports the link
    // itself, and both `is_file` and `is_dir` are false for that.
    let kind = if file_type.is_symlink() {
        EntryKind::Symlink
    } else if file_type.is_dir() {
        EntryKind::Directory
    } else if file_type.is_file() {
        EntryKind::File
    } else {
        // A FIFO, socket, block device, or character device: the SPI has no
        // more specific kind.
        EntryKind::Other
    };

    PlatformMeta {
        kind,
        size: Some(md.len()),
        modified: md.modified().ok(),
        // On Linux `std` obtains this from `statx` `STATX_BTIME`. When the
        // kernel or the filesystem records no birth time the call errors, and
        // the field stays `None`; it is never filled from `modified` or
        // `ctime`.
        created: md.created().ok(),
        accessed: md.accessed().ok(),
        readonly: md.permissions().readonly(),
        hidden: is_hidden(name),
        link_target: if kind == EntryKind::Symlink {
            fs::read_link(link_path).ok()
        } else {
            None
        },
        details: engine_core::EntryDetails {
            // The low twelve bits: rwx for three classes, plus setuid, setgid
            // and the sticky bit. The file-type bits above them are dropped.
            mode: Some(md.mode() & 0o7777),
            owner: Some(crate::ids::user_name(md.uid())),
            group: Some(crate::ids::group_name(md.gid())),
            system: None,
            archive: None,
        },
        // Linux cannot read a link's own stored name without following it, and
        // the typed name is the stored name only on a case-sensitive
        // filesystem. Making no claim keeps the engine's fallback honest.
        on_disk_name: None,
    }
}

/// Whether a final path component is hidden: its bytes start with `.`.
fn is_hidden(name: Option<&OsStr>) -> bool {
    name.is_some_and(|name| name.as_bytes().starts_with(b"."))
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use tempfile::TempDir;

    use super::*;

    fn metadata_of(path: &Path) -> Metadata {
        fs::symlink_metadata(path).expect("test setup: metadata")
    }

    #[test]
    fn regular_file_is_a_file_with_its_size() {
        let dir = TempDir::new().expect("test setup: temp dir");
        let path = dir.path().join("a.txt");
        fs::write(&path, b"12345").expect("test setup: write");

        let meta = meta_from(&metadata_of(&path), path.file_name(), &path);
        assert_eq!(meta.kind, EntryKind::File);
        assert_eq!(meta.size, Some(5));
        assert!(!meta.readonly);
        assert!(!meta.hidden);
        assert_eq!(meta.link_target, None);
    }

    #[test]
    fn directory_is_a_directory() {
        let dir = TempDir::new().expect("test setup: temp dir");
        let path = dir.path().join("sub");
        fs::create_dir(&path).expect("test setup: create dir");

        let meta = meta_from(&metadata_of(&path), path.file_name(), &path);
        assert_eq!(meta.kind, EntryKind::Directory);
    }

    #[test]
    fn leading_dot_makes_an_entry_hidden() {
        let dir = TempDir::new().expect("test setup: temp dir");
        let path = dir.path().join(".hidden");
        fs::write(&path, b"").expect("test setup: write");

        assert!(meta_from(&metadata_of(&path), path.file_name(), &path).hidden);
        // Without a name there is no dotfile rule to apply.
        assert!(!meta_from(&metadata_of(&path), None, &path).hidden);
    }

    #[test]
    fn symlink_is_reported_with_its_target() {
        let dir = TempDir::new().expect("test setup: temp dir");
        let target = dir.path().join("target");
        fs::write(&target, b"x").expect("test setup: write");
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&target, &link).expect("test setup: symlink");

        let meta = meta_from(&metadata_of(&link), link.file_name(), &link);
        assert_eq!(meta.kind, EntryKind::Symlink);
        assert_eq!(meta.link_target, Some(target));
        // A non-dot name stays visible even when the link is broken.
        assert!(!meta.hidden);
    }

    #[test]
    fn broken_symlink_is_still_a_symlink_with_its_target() {
        let dir = TempDir::new().expect("test setup: temp dir");
        let link = dir.path().join(".dangling");
        std::os::unix::fs::symlink(dir.path().join("missing"), &link).expect("test setup: symlink");

        let meta = meta_from(&metadata_of(&link), link.file_name(), &link);
        assert_eq!(meta.kind, EntryKind::Symlink);
        assert_eq!(meta.link_target, Some(dir.path().join("missing")));
        assert!(meta.hidden);
    }

    #[test]
    fn socket_is_other_without_a_link_target() {
        let dir = TempDir::new().expect("test setup: temp dir");
        let path = dir.path().join("sock");
        let _listener = UnixListener::bind(&path).expect("test setup: bind socket");

        let meta = meta_from(&metadata_of(&path), path.file_name(), &path);
        assert_eq!(meta.kind, EntryKind::Other);
        assert_eq!(meta.link_target, None);
    }

    #[test]
    fn created_matches_what_std_reports_and_never_substitutes_another_time() {
        let dir = TempDir::new().expect("test setup: temp dir");
        let path = dir.path().join("a.txt");
        fs::write(&path, b"x").expect("test setup: write");

        let md = metadata_of(&path);
        let meta = meta_from(&md, path.file_name(), &path);
        assert_eq!(meta.created, md.created().ok());
        assert_eq!(meta.modified, md.modified().ok());
        assert_eq!(meta.accessed, md.accessed().ok());
        assert!(meta.modified.is_some(), "a fresh file has a mtime");
    }

    #[test]
    fn readonly_follows_the_permission_bits() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempDir::new().expect("test setup: temp dir");
        let path = dir.path().join("a.txt");
        fs::write(&path, b"x").expect("test setup: write");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).expect("test setup: chmod");

        assert!(meta_from(&metadata_of(&path), path.file_name(), &path).readonly);
    }
}
