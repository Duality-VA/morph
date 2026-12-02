//! `Runtime::entries` tests (Requirement 28.1, 28.2, 28.7).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use engine_core::{ChangeEvent, DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::{
    Filters, LocationEntries, LocationEvent, PluginId, Responses, Runtime, RuntimeConfig,
    RuntimeError, SessionId, TestValue,
};
use proptest::prelude::*;
use view_model::filter::name_matches;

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
        details: Default::default(),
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

// ---------------------------------------------------------------------------
// Requirement 28.7: the projection the Shell reads equals what the plugin got.
// ---------------------------------------------------------------------------

fn data_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data")
}

fn data_entry(name: &str, hidden: bool) -> Entry {
    let mut entry = entry(name, EntryKind::File, hidden);
    entry.path = base().join(name).expect("child path");
    entry
}

fn data_folder(name: &str) -> Entry {
    let mut entry = data_entry(name, false);
    entry.kind = EntryKind::Directory;
    entry.size = None;
    entry
}

fn data_page(entries: Vec<Entry>) -> DirectoryPage {
    DirectoryPage {
        path: base(),
        entries,
        next_cursor: None,
    }
}

/// A runtime with the `notes-data` plugin, its view active and one expanded
/// folder, so both halves of Requirement 28.7 have something to compare.
fn data_session() -> (Runtime, PluginId) {
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![data_fixtures()],
        ..RuntimeConfig::default()
    });
    runtime.open_location(base());
    runtime
        .add_page(data_page(vec![
            data_entry("keep.md", false),
            data_entry(".hidden.md", true),
            data_folder("folder"),
        ]))
        .expect("the page");

    let plugin = wait_for_view(&mut runtime, &mut responses);
    let folder = runtime
        .entries()
        .expect("entries")
        .location
        .iter()
        .find(|(_, entry)| entry.display_name == "folder")
        .map(|(id, _)| id.clone())
        .expect("the folder is in the model");
    runtime
        .add_child_page(
            &folder,
            DirectoryPage {
                path: base().join("folder").expect("child path"),
                entries: vec![
                    data_entry("folder/one.txt", false),
                    data_entry("folder/.two.txt", true),
                ],
                next_cursor: None,
            },
        )
        .expect("the child page");
    (runtime, plugin)
}

/// Pumps the plugin responses until scoring picked the view, and returns it.
fn wait_for_view(runtime: &mut Runtime, responses: &mut Responses) -> PluginId {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        assert!(
            std::time::Instant::now() < deadline,
            "no view was chosen before the deadline"
        );
        if let Ok(response) = responses.try_recv() {
            let chosen = runtime
                .observe(&response)
                .into_iter()
                .any(|event| matches!(event, LocationEvent::ViewChosen(_)));
            if chosen {
                return runtime
                    .plugins()
                    .into_iter()
                    .find(|info| info.id.as_str() == "notes-data")
                    .expect("the fixture plugin loaded")
                    .id;
            }
        } else {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

fn table_field<'a>(value: &'a TestValue, name: &str) -> Option<&'a TestValue> {
    let TestValue::Table(pairs) = value else {
        return None;
    };
    pairs.iter().find_map(|(key, value)| match key {
        TestValue::String(key) if key == name.as_bytes() => Some(value),
        _ => None,
    })
}

fn string_field(value: &TestValue, name: &str) -> String {
    match table_field(value, name) {
        Some(TestValue::String(bytes)) => String::from_utf8_lossy(bytes).into_owned(),
        other => panic!("{name} is not a string: {other:?}"),
    }
}

/// The Session_Ids of one table of `{ id, name }` entries.
fn ids_of(value: Option<&TestValue>) -> BTreeSet<String> {
    let Some(TestValue::Table(pairs)) = value else {
        return BTreeSet::new();
    };
    pairs
        .iter()
        .map(|(_, entry)| string_field(entry, "id"))
        .collect()
}

fn session_ids(ids: impl IntoIterator<Item = SessionId>) -> BTreeSet<String> {
    ids.into_iter().map(|id| id.as_str().to_owned()).collect()
}

/// Whether an entry passes the Filters, as view.md §6.1 defines it.
fn passes(entry: &Entry, filters: &Filters) -> bool {
    (!entry.hidden || filters.show_hidden) && name_matches(&entry.display_name, &filters.name)
}

/// Both halves of Requirement 28.7 after one step.
fn check_projection(runtime: &Runtime, plugin: &PluginId, filters: &Filters) {
    let entries = runtime.entries().expect("entries");
    let data = runtime.test_data(plugin).expect("the plugin's data");

    let expected = session_ids(
        entries
            .location
            .iter()
            .filter(|(_, entry)| passes(entry, filters))
            .map(|(id, _)| id.clone()),
    );
    let actual = ids_of(table_field(&data, "entries"));
    assert_eq!(
        actual, expected,
        "the filtered location ids diverged from data.entries under {filters:?}"
    );

    let children = table_field(&data, "children");
    for (folder, group) in &entries.children {
        let expected = session_ids(
            group
                .iter()
                .filter(|(_, entry)| passes(entry, filters))
                .map(|(id, _)| id.clone()),
        );
        let actual = ids_of(children.and_then(|children| table_field(children, folder.as_str())));
        assert_eq!(
            actual, expected,
            "the filtered children of {folder:?} diverged from data.children"
        );
    }
}

#[derive(Debug, Clone)]
enum ProjectionOp {
    AddPage(u8),
    Remove(u8),
    Create(u8),
    Rescan,
    ShowHidden(bool),
    Filter(&'static str),
}

fn projection_operation() -> impl Strategy<Value = ProjectionOp> {
    prop_oneof![
        3 => (0u8..3).prop_map(ProjectionOp::AddPage),
        2 => (0u8..3).prop_map(ProjectionOp::Remove),
        2 => (0u8..4).prop_map(ProjectionOp::Create),
        1 => Just(ProjectionOp::Rescan),
        2 => any::<bool>().prop_map(ProjectionOp::ShowHidden),
        3 => prop::sample::select(vec!["", "one", ".", "KEEP", "zzz", "hidden"])
            .prop_map(ProjectionOp::Filter),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    // Feature: app-shell, Requirement 28.7: the filtered projection equals the
    // plugin's own data after any sequence of pages, Watch events and Filters.
    #[test]
    fn the_filtered_projection_equals_the_plugins_data(
        operations in prop::collection::vec(projection_operation(), 0..8),
    ) {
        let (mut runtime, plugin) = data_session();
        let mut filters = Filters::default();
        check_projection(&runtime, &plugin, &filters);

        let mut pages = 0u8;
        let mut created = 0u8;
        for operation in operations {
            match operation {
                ProjectionOp::AddPage(page) => {
                    pages = pages.wrapping_add(1);
                    let entries = vec![
                        data_entry(&format!("p{page}-{pages}.md"), false),
                        data_entry(&format!(".p{page}-{pages}.md"), true),
                    ];
                    runtime.add_page(data_page(entries)).expect("the page");
                }
                ProjectionOp::Remove(slot) => {
                    // Only an entry the model still holds can be removed.
                    let names = ["keep.md", ".hidden.md", "one.txt"];
                    let name = names[usize::from(slot)];
                    let held = runtime
                        .entries()
                        .expect("entries")
                        .location
                        .iter()
                        .chain(
                            runtime
                                .entries()
                                .expect("entries")
                                .children
                                .iter()
                                .flat_map(|(_, children)| children.iter()),
                        )
                        .any(|(_, entry)| entry.display_name == name);
                    if held {
                        runtime
                            .apply_event(ChangeEvent::Removed {
                                id: EntryId::new(name),
                                path: base().join(name).expect("child path"),
                            })
                            .expect("the removal");
                    }
                }
                ProjectionOp::Create(slot) => {
                    created = created.wrapping_add(1);
                    let name = format!("new{slot}-{created}.md");
                    let mut entry = data_entry(&name, created.is_multiple_of(3));
                    entry.id = EntryId::new(&name);
                    runtime
                        .apply_event(ChangeEvent::Created { entry })
                        .expect("the creation");
                }
                ProjectionOp::Rescan => {
                    runtime
                        .apply_event(ChangeEvent::RescanRequired { path: base() })
                        .expect("the rescan");
                }
                ProjectionOp::ShowHidden(show_hidden) => {
                    filters.show_hidden = show_hidden;
                    runtime.set_filters(filters.clone()).expect("the filters");
                }
                ProjectionOp::Filter(text) => {
                    filters.name = text.to_owned();
                    runtime.set_filters(filters.clone()).expect("the filters");
                }
            }
            check_projection(&runtime, &plugin, &filters);
        }
    }
}
