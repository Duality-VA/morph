//! `Runtime::entries` tests (Requirement 28.1, 28.2).

use engine_core::{ChangeEvent, DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::{LocationEntries, Runtime, RuntimeConfig, RuntimeError};

fn base() -> VfsPath {
    VfsPath::new(
        ProviderId::new("test"),
        std::env::temp_dir().join("morph-entries-tests"),
    )
    .expect("absolute fixture path")
}

fn start() -> Runtime {
    let (runtime, responses) = Runtime::start(RuntimeConfig {
        plugin_roots: Vec::new(),
        ..RuntimeConfig::default()
    });
    // No plugins are loaded, so the response receiver is simply kept alive.
    std::mem::forget(responses);
    runtime
}

fn entry(name: &str, kind: EntryKind, hidden: bool) -> Entry {
    Entry {
        id: EntryId::new(name),
        path: VfsPath::new(ProviderId::new("test"), base().as_path().join(name))
            .expect("absolute entry path"),
        display_name: name.to_owned(),
        kind,
        size: Some(3),
        modified_at: None,
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden,
        symlink_target: None,
    }
}

fn page_at(path: VfsPath, entries: Vec<Entry>) -> DirectoryPage {
    DirectoryPage {
        path,
        entries,
        next_cursor: None,
    }
}

fn page(entries: Vec<Entry>) -> DirectoryPage {
    page_at(base(), entries)
}

fn names(entries: &LocationEntries) -> Vec<String> {
    entries
        .location
        .iter()
        .map(|(_, entry)| entry.display_name.clone())
        .collect()
}

#[test]
fn entries_without_a_location_session_is_a_protocol_error() {
    let runtime = start();
    match runtime.entries() {
        Err(RuntimeError::Protocol { message, .. }) => {
            assert_eq!(message, "no Location_Session is open");
        }
        other => panic!("expected a Protocol error, got {other:?}"),
    }
}

#[test]
fn entries_returns_the_location_in_model_order_with_hidden_entries() {
    let mut runtime = start();
    runtime.open_location(base());
    runtime
        .add_page(page(vec![
            entry("a.md", EntryKind::File, false),
            entry(".hidden", EntryKind::File, true),
            entry("docs", EntryKind::Directory, false),
        ]))
        .expect("page");

    let entries = runtime.entries().expect("entries");
    assert_eq!(names(&entries), vec!["a.md", ".hidden", "docs"]);
    assert!(
        entries
            .location
            .iter()
            .any(|(_, e)| e.display_name == ".hidden"),
        "hidden entries are part of the projection"
    );
    for (session, entry) in &entries.location {
        let (_, resolved) = runtime.resolve(session).expect("every id resolves");
        assert_eq!(resolved.as_ref().map(|e| &e.id), Some(&entry.id));
    }
}

#[test]
fn entries_groups_children_per_expanded_folder_in_page_order() {
    let mut runtime = start();
    runtime.open_location(base());
    runtime
        .add_page(page(vec![entry("docs", EntryKind::Directory, false)]))
        .expect("page");

    let folder = runtime.entries().expect("entries").location[0].0.clone();
    let folder_path = base().join("docs").expect("child folder path");
    runtime
        .add_child_page(
            &folder,
            page_at(
                folder_path,
                vec![
                    entry("docs/b.md", EntryKind::File, false),
                    entry("docs/c.md", EntryKind::File, false),
                ],
            ),
        )
        .expect("child page");

    let entries = runtime.entries().expect("entries");
    assert_eq!(entries.children.len(), 1);
    let (dir, children) = &entries.children[0];
    assert_eq!(dir, &folder);
    let child_names: Vec<_> = children
        .iter()
        .map(|(_, e)| e.display_name.as_str())
        .collect();
    assert_eq!(child_names, vec!["docs/b.md", "docs/c.md"]);
}

#[test]
fn entries_drops_a_removed_location_entry() {
    let mut runtime = start();
    runtime.open_location(base());
    runtime
        .add_page(page(vec![
            entry("a.md", EntryKind::File, false),
            entry("b.md", EntryKind::File, false),
        ]))
        .expect("page");

    runtime
        .apply_event(ChangeEvent::Removed {
            id: EntryId::new("a.md"),
            path: entry("a.md", EntryKind::File, false).path,
        })
        .expect("event");

    let entries = runtime.entries().expect("entries");
    assert_eq!(names(&entries), vec!["b.md"]);
}

#[test]
fn entries_are_cleared_by_a_new_location_session() {
    let mut runtime = start();
    runtime.open_location(base());
    runtime
        .add_page(page(vec![entry("a.md", EntryKind::File, false)]))
        .expect("page");

    let other = VfsPath::new(
        ProviderId::new("test"),
        std::env::temp_dir().join("morph-entries-tests-other"),
    )
    .expect("absolute path");
    runtime.open_location(other.clone());

    let entries = runtime.entries().expect("entries");
    assert!(entries.location.is_empty(), "a new session starts empty");
    assert!(entries.children.is_empty());
}
