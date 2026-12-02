//! The entry projection: engine `Entry` values to the plain data plugins see.
//!
//! Why this file exists: requirement 5 fixes one table shape and one `ext` rule, and this is the only place that decides them.

use engine_core::{Entry, EntryKind, Timestamp};

use crate::session::SessionId;

/// The plain-data form of one engine entry.
///
/// The Lua table is built from this in `bridge`; nothing here holds a Lua value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EntryRecord {
    pub(crate) id: SessionId,
    pub(crate) name: String,
    pub(crate) kind: &'static str,
    pub(crate) ext: String,
    pub(crate) size: Option<i64>,
    pub(crate) modified: Option<i64>,
    pub(crate) created: Option<i64>,
    pub(crate) accessed: Option<i64>,
    pub(crate) hidden: bool,
    pub(crate) readonly: bool,
    pub(crate) link_target: Option<String>,
    /// Permission bits as `rwxr-xr-x`, where the platform has them.
    pub(crate) mode: Option<String>,
    /// Permission bits as `0755`, where the platform has them.
    pub(crate) mode_octal: Option<String>,
    pub(crate) owner: Option<String>,
    pub(crate) group: Option<String>,
    /// The Windows `SYSTEM` attribute; `None` elsewhere.
    pub(crate) system: Option<bool>,
    /// The Windows `ARCHIVE` attribute; `None` elsewhere.
    pub(crate) archive: Option<bool>,
}

/// Projects one entry with its host-issued id.
pub(crate) fn project(id: &SessionId, entry: &Entry) -> EntryRecord {
    EntryRecord {
        id: id.clone(),
        name: entry.display_name.clone(),
        kind: kind_name(entry.kind),
        ext: ext_of(&entry.display_name, entry.kind),
        size: file_size(entry),
        modified: entry.modified_at.map(Timestamp::as_millis),
        created: entry.created_at.map(Timestamp::as_millis),
        accessed: entry.accessed_at.map(Timestamp::as_millis),
        hidden: entry.hidden,
        readonly: entry.readonly,
        link_target: entry.symlink_target.clone(),
        mode: entry.details.mode_symbolic(),
        mode_octal: entry.details.mode_octal(),
        owner: entry.details.owner.clone(),
        group: entry.details.group.clone(),
        system: entry.details.system,
        archive: entry.details.archive,
    }
}

/// The `kind` text of requirement 5.3.
pub(crate) fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::File => "file",
        EntryKind::Directory => "dir",
        EntryKind::Symlink => "link",
        // `EntryKind` is non-exhaustive: a future kind must not break Lua.
        EntryKind::Other => "other",
        _ => "other",
    }
}

/// The `ext` rule of requirement 5.4 (B-8).
pub(crate) fn ext_of(name: &str, kind: EntryKind) -> String {
    if !matches!(kind, EntryKind::File | EntryKind::Symlink) {
        return String::new();
    }
    match name.rfind('.') {
        Some(index) if index > 0 && index + 1 < name.len() => name[index + 1..].to_lowercase(),
        _ => String::new(),
    }
}

fn file_size(entry: &Entry) -> Option<i64> {
    if !matches!(entry.kind, EntryKind::File) {
        return None;
    }
    entry.size.map(|size| size.min(i64::MAX as u64) as i64)
}

/// The [`EntryRecord`] fields a test may inspect. Only with `test-hooks`.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestEntryRecord {
    /// The Session_Id.
    pub id: String,
    /// The display name.
    pub name: String,
    /// The `kind` text.
    pub kind: String,
    /// The `ext` text.
    pub ext: String,
    /// The size in bytes for a file.
    pub size: Option<i64>,
    /// The modification time in epoch milliseconds.
    pub modified: Option<i64>,
    /// The creation time in epoch milliseconds.
    pub created: Option<i64>,
    /// The hidden flag.
    pub hidden: bool,
    /// The read-only flag.
    pub readonly: bool,
    /// The symlink target hint.
    pub link_target: Option<String>,
}

/// Projects one entry for a test. Only with `test-hooks`.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
pub fn test_project(id: &SessionId, entry: &Entry) -> TestEntryRecord {
    let record = project(id, entry);
    TestEntryRecord {
        id: record.id.as_str().to_owned(),
        name: record.name,
        kind: record.kind.to_owned(),
        ext: record.ext,
        size: record.size,
        modified: record.modified,
        created: record.created,
        hidden: record.hidden,
        readonly: record.readonly,
        link_target: record.link_target,
    }
}

#[cfg(test)]
mod tests {
    use engine_core::{EntryId, ProviderId, VfsPath};

    use super::*;

    fn entry(name: &str, kind: EntryKind) -> Entry {
        Entry {
            id: EntryId::new(name),
            path: VfsPath::new(
                ProviderId::new("test"),
                std::env::temp_dir().join("morph-projection").join("entry"),
            )
            .expect("absolute"),
            display_name: name.to_owned(),
            kind,
            size: Some(12),
            modified_at: Some(Timestamp::from_millis(1_000)),
            created_at: None,
            accessed_at: Some(Timestamp::from_millis(2_000)),
            readonly: true,
            hidden: true,
            symlink_target: None,
            details: Default::default(),
        }
    }

    #[test]
    fn ext_uses_the_last_suffix_for_files_and_links() {
        assert_eq!(ext_of("Report.TAR.GZ", EntryKind::File), "gz");
        assert_eq!(ext_of(".config.json", EntryKind::File), "json");
        assert_eq!(ext_of("ÄBC.MD", EntryKind::File), "md");
        assert_eq!(ext_of("report.MD", EntryKind::Symlink), "md");
    }

    #[test]
    fn ext_is_empty_for_dotfiles_trailing_dots_and_folders() {
        assert_eq!(ext_of(".bashrc", EntryKind::File), "");
        assert_eq!(ext_of("notes.", EntryKind::File), "");
        assert_eq!(ext_of("v1.2", EntryKind::Directory), "");
        assert_eq!(ext_of("v1.2", EntryKind::Other), "");
    }

    #[test]
    fn the_projection_omits_access_time_and_sizes_folders() {
        let id = SessionId::new("e1");
        let file = project(&id, &entry("a.txt", EntryKind::File));
        assert_eq!(file.id, id);
        assert_eq!(file.name, "a.txt");
        assert_eq!(file.kind, "file");
        assert_eq!(file.ext, "txt");
        assert_eq!(file.size, Some(12));
        assert_eq!(file.modified, Some(1_000));
        assert_eq!(file.created, None);
        assert!(file.hidden);
        assert!(file.readonly);

        let folder = project(&id, &entry("dir", EntryKind::Directory));
        assert_eq!(folder.kind, "dir");
        assert_eq!(folder.size, None);
        assert_eq!(folder.ext, "");
    }

    #[test]
    fn an_oversized_file_saturates_instead_of_panicking() {
        let mut file = entry("big", EntryKind::File);
        file.size = Some(u64::MAX);
        let record = project(&SessionId::new("e1"), &file);
        assert_eq!(record.size, Some(i64::MAX));
    }
}
