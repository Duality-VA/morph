//! Projection examples: one entry of each kind and name shape.

use engine_core::{Entry, EntryId, EntryKind, ProviderId, Timestamp, VfsPath};
use plugin_host::{SessionId, test_project};

fn path(name: &str) -> VfsPath {
    VfsPath::new(
        ProviderId::new("test"),
        std::env::temp_dir()
            .join("morph-projection-tests")
            .join(name),
    )
    .expect("absolute fixture path")
}

fn entry(name: &str, kind: EntryKind) -> Entry {
    Entry {
        id: EntryId::new(name),
        path: path(name),
        display_name: name.to_owned(),
        kind,
        size: Some(42),
        modified_at: Some(Timestamp::from_millis(1_700_000_000_000)),
        created_at: Some(Timestamp::from_millis(1_600_000_000_000)),
        accessed_at: Some(Timestamp::from_millis(1_800_000_000_000)),
        readonly: false,
        hidden: false,
        symlink_target: None,
        details: Default::default(),
    }
}

#[test]
fn a_file_has_its_last_extension_and_size() {
    let record = test_project(
        &SessionId::new("e1"),
        &entry("Report.TAR.GZ", EntryKind::File),
    );
    assert_eq!(record.id, "e1");
    assert_eq!(record.name, "Report.TAR.GZ");
    assert_eq!(record.kind, "file");
    assert_eq!(record.ext, "gz");
    assert_eq!(record.size, Some(42));
    assert_eq!(record.modified, Some(1_700_000_000_000));
    assert_eq!(record.created, Some(1_600_000_000_000));
    assert!(!record.hidden);
    assert!(!record.readonly);
}

#[test]
fn a_folder_has_no_extension_or_size() {
    let record = test_project(&SessionId::new("e2"), &entry("v1.2", EntryKind::Directory));
    assert_eq!(record.kind, "dir");
    assert_eq!(record.ext, "");
    assert_eq!(record.size, None);
}

#[test]
fn a_link_uses_the_link_rule_and_keeps_its_target_hint() {
    let mut link = entry("shortcut.md", EntryKind::Symlink);
    link.symlink_target = Some("notes.md".to_owned());
    let record = test_project(&SessionId::new("e3"), &link);
    assert_eq!(record.kind, "link");
    assert_eq!(record.ext, "md");
    assert_eq!(record.size, None);
    assert_eq!(record.link_target.as_deref(), Some("notes.md"));
}

#[test]
fn a_dotfile_has_no_extension() {
    let record = test_project(&SessionId::new("e4"), &entry(".bashrc", EntryKind::File));
    assert_eq!(record.ext, "");
    assert_eq!(record.name, ".bashrc");
}

#[test]
fn a_name_with_several_dots_uses_the_last_part() {
    let record = test_project(
        &SessionId::new("e5"),
        &entry("notes.config.JSON", EntryKind::File),
    );
    assert_eq!(record.ext, "json");
}

#[test]
fn a_trailing_dot_has_no_extension() {
    let record = test_project(&SessionId::new("e6"), &entry("notes.", EntryKind::File));
    assert_eq!(record.ext, "");
}
