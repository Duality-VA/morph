//! Data-bridge examples: paging, filters, children, selection and table identity.

use std::path::{Path, PathBuf};

use engine_core::{ChangeEvent, DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::{
    Filters, LocationEvent, PluginId, Responses, Runtime, RuntimeConfig, RuntimeError, SessionId,
    TestValue,
};

fn data_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data")
}

fn start() -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![data_fixtures()],
        ..RuntimeConfig::default()
    })
}

fn id(runtime: &Runtime, plugin: &str) -> PluginId {
    runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == plugin)
        .expect("known plugin")
        .id
}

fn provider() -> ProviderId {
    ProviderId::new("test")
}

fn base() -> PathBuf {
    std::env::temp_dir().join("morph-data-tests")
}

fn path(name: &str) -> VfsPath {
    VfsPath::new(provider(), base().join(name)).expect("absolute fixture path")
}

fn location() -> VfsPath {
    VfsPath::new(provider(), base()).expect("absolute fixture path")
}

fn entry(name: &str, kind: EntryKind, hidden: bool) -> Entry {
    Entry {
        id: EntryId::new(name),
        path: path(name),
        display_name: name.to_owned(),
        kind,
        size: (kind == EntryKind::File).then_some(9),
        modified_at: None,
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden,
        symlink_target: None,
        details: Default::default(),
    }
}

fn child_entry(name: &str) -> Entry {
    let mut entry = entry(name, EntryKind::File, false);
    entry.id = EntryId::new(format!("folder/{name}"));
    entry.path = path(&format!("folder/{name}"));
    entry
}

fn page(entries: Vec<Entry>, more: bool) -> DirectoryPage {
    DirectoryPage {
        path: location(),
        entries,
        next_cursor: more.then(|| "next".to_owned()),
    }
}

/// Adds pages, lets scoring choose, and returns the active plugin.
fn choose_notes(runtime: &mut Runtime, responses: &mut Responses) -> PluginId {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewChosen(choice) = event {
                    assert_eq!(
                        choice.active.as_ref().map(|view| view.as_str()),
                        Some("notes-data.cards")
                    );
                    return id(runtime, "notes-data");
                }
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no view choice before the deadline"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn field<'a>(value: &'a TestValue, name: &str) -> Option<&'a TestValue> {
    let TestValue::Table(pairs) = value else {
        return None;
    };
    pairs.iter().find_map(|(key, value)| match key {
        TestValue::String(key) if key == name.as_bytes() => Some(value),
        _ => None,
    })
}

fn text(value: &TestValue) -> String {
    match value {
        TestValue::String(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        other => panic!("not a string: {other:?}"),
    }
}

fn names(value: &TestValue) -> Vec<String> {
    let TestValue::Table(pairs) = value else {
        panic!("not a table: {value:?}");
    };
    pairs
        .iter()
        .map(|(_, entry)| text(field(entry, "name").expect("entry has a name")))
        .collect()
}

fn id_of(value: &TestValue) -> SessionId {
    SessionId::new(text(field(value, "id").expect("entry has an id")))
}

fn entries(data: &TestValue) -> &TestValue {
    field(data, "entries").expect("data.entries")
}

fn snapshot(runtime: &Runtime, plugin: &PluginId) -> TestValue {
    runtime.test_data(plugin).expect("test data")
}

fn first_id(value: &TestValue) -> SessionId {
    let TestValue::Table(pairs) = value else {
        panic!("not a table: {value:?}");
    };
    id_of(&pairs.first().expect("one entry").1)
}

fn second_id(value: &TestValue) -> SessionId {
    let TestValue::Table(pairs) = value else {
        panic!("not a table: {value:?}");
    };
    id_of(&pairs.get(1).expect("two entries").1)
}

#[test]
fn pages_append_visible_entries_in_order() {
    let (mut runtime, mut responses) = start();
    runtime.open_location(location());
    runtime
        .add_page(page(
            vec![
                entry("a.txt", EntryKind::File, false),
                entry("b.txt", EntryKind::File, false),
            ],
            true,
        ))
        .expect("first page");
    runtime
        .add_page(page(vec![entry("c.txt", EntryKind::File, false)], false))
        .expect("last page");
    let plugin = choose_notes(&mut runtime, &mut responses);

    let data = snapshot(&runtime, &plugin);
    assert_eq!(names(entries(&data)), ["a.txt", "b.txt", "c.txt"]);
    assert_eq!(
        field(&data, "loading").expect("loading"),
        &TestValue::Bool(false)
    );
    let location_data = field(&data, "location").expect("location");
    assert_eq!(
        text(field(location_data, "name").expect("name")),
        self::location().display_name().expect("name")
    );
    assert_eq!(
        text(field(location_data, "display_path").expect("display")),
        self::location().display().to_string()
    );
}

#[test]
fn the_hidden_toggle_and_name_filter_recompute_data() {
    let (mut runtime, mut responses) = start();
    runtime.open_location(location());
    runtime
        .add_page(page(
            vec![
                entry("keep.md", EntryKind::File, false),
                entry("secret.md", EntryKind::File, true),
                entry("other.txt", EntryKind::File, false),
            ],
            false,
        ))
        .expect("page");
    let plugin = choose_notes(&mut runtime, &mut responses);
    assert_eq!(
        names(entries(&snapshot(&runtime, &plugin))),
        ["keep.md", "other.txt"]
    );

    runtime
        .set_filters(Filters {
            show_hidden: true,
            name: String::new(),
        })
        .expect("show hidden");
    assert_eq!(
        names(entries(&snapshot(&runtime, &plugin))),
        ["keep.md", "secret.md", "other.txt"]
    );

    runtime
        .set_filters(Filters {
            show_hidden: true,
            name: "SEC".to_owned(),
        })
        .expect("filter");
    assert_eq!(names(entries(&snapshot(&runtime, &plugin))), ["secret.md"]);
}

#[test]
fn a_rescan_clears_data_and_sets_loading() {
    let (mut runtime, mut responses) = start();
    runtime.open_location(location());
    runtime
        .add_page(page(vec![entry("a.txt", EntryKind::File, false)], false))
        .expect("page");
    let plugin = choose_notes(&mut runtime, &mut responses);

    runtime
        .apply_event(ChangeEvent::RescanRequired { path: location() })
        .expect("rescan");
    let data = snapshot(&runtime, &plugin);
    assert!(names(entries(&data)).is_empty());
    assert_eq!(
        field(&data, "loading").expect("loading"),
        &TestValue::Bool(true)
    );

    runtime
        .add_page(page(vec![entry("b.txt", EntryKind::File, false)], false))
        .expect("fresh page");
    assert_eq!(names(entries(&snapshot(&runtime, &plugin))), ["b.txt"]);
}

#[test]
fn children_are_added_and_collapsed() {
    let (mut runtime, mut responses) = start();
    runtime.open_location(location());
    runtime
        .add_page(page(
            vec![entry("folder", EntryKind::Directory, false)],
            false,
        ))
        .expect("page");
    let plugin = choose_notes(&mut runtime, &mut responses);

    let data = snapshot(&runtime, &plugin);
    let folder = first_id(entries(&data));
    runtime
        .add_child_page(
            &folder,
            DirectoryPage {
                path: path("folder"),
                entries: vec![child_entry("a.txt")],
                next_cursor: None,
            },
        )
        .expect("child page");

    let data = snapshot(&runtime, &plugin);
    let children = field(&data, "children").expect("children");
    let array = field(children, folder.as_str()).expect("expanded folder");
    assert_eq!(names(array), ["a.txt"]);

    runtime.collapse(&folder).expect("collapse");
    let data = snapshot(&runtime, &plugin);
    let children = field(&data, "children").expect("children");
    assert!(field(children, folder.as_str()).is_none());
}

#[test]
fn selection_drops_ids_that_leave_the_model() {
    let (mut runtime, mut responses) = start();
    runtime.open_location(location());
    runtime
        .add_page(page(
            vec![
                entry("a.txt", EntryKind::File, false),
                entry("b.txt", EntryKind::File, false),
            ],
            false,
        ))
        .expect("page");
    let plugin = choose_notes(&mut runtime, &mut responses);
    let data = snapshot(&runtime, &plugin);
    let first = first_id(entries(&data));
    runtime
        .set_selection(&[first.clone(), SessionId::new("not-issued")])
        .expect("selection");

    let data = snapshot(&runtime, &plugin);
    let selection = field(&data, "selection").expect("selection");
    let TestValue::Table(pairs) = selection else {
        panic!("selection is not a table");
    };
    assert_eq!(pairs.len(), 1);
    assert!(matches!(&pairs[0].0, TestValue::String(id) if id == first.as_str().as_bytes()));

    runtime
        .apply_event(ChangeEvent::Removed {
            id: EntryId::new("a.txt"),
            path: path("a.txt"),
        })
        .expect("removed");
    let data = snapshot(&runtime, &plugin);
    let selection = field(&data, "selection").expect("selection");
    let TestValue::Table(pairs) = selection else {
        panic!("selection is not a table");
    };
    assert!(pairs.is_empty());
}

#[test]
fn a_modified_entry_keeps_the_identity_of_an_untouched_one() {
    let (mut runtime, mut responses) = start();
    runtime.open_location(location());
    runtime
        .add_page(page(
            vec![
                entry("a.txt", EntryKind::File, false),
                entry("b.txt", EntryKind::File, false),
            ],
            false,
        ))
        .expect("page");
    let plugin = choose_notes(&mut runtime, &mut responses);
    let data = snapshot(&runtime, &plugin);
    let first = first_id(entries(&data));
    let second = second_id(entries(&data));

    let before = runtime
        .test_table_identity(&plugin, &first)
        .expect("identity");
    runtime
        .apply_event(ChangeEvent::Modified {
            entry: entry("b.txt", EntryKind::File, false),
        })
        .expect("modified");
    let after = runtime
        .test_table_identity(&plugin, &first)
        .expect("identity");
    assert_eq!(before, after);
    assert!(matches!(before, TestValue::Integer(_)));
    assert_ne!(
        runtime
            .test_table_identity(&plugin, &second)
            .expect("identity"),
        TestValue::Nil
    );
}

#[test]
#[ignore = "reports the Lua cost of Data; run with cargo nextest run -p plugin-host --run-ignored all --no-capture"]
fn measure_the_lua_cost_of_data() {
    for count in [10_000_usize, 50_000] {
        let (mut runtime, mut responses) = start();
        let plugin = id(&runtime, "notes-data");
        let baseline = memory(&runtime, &plugin);
        runtime.open_location(location());
        let entries = (0..count)
            .map(|index| entry(&format!("e{index:05}.txt"), EntryKind::File, false))
            .collect();
        runtime.add_page(page(entries, false)).expect("page");
        let plugin = choose_notes(&mut runtime, &mut responses);
        let after = memory(&runtime, &plugin);
        let delta = after.saturating_sub(baseline);
        println!(
            "{count} entries: {delta} bytes total, {} bytes per entry",
            delta / count as i64
        );
    }
}

fn memory(runtime: &Runtime, plugin: &PluginId) -> i64 {
    match runtime.test_lua_memory(plugin).expect("lua memory") {
        TestValue::Integer(value) => value,
        other => panic!("not an integer: {other:?}"),
    }
}

#[test]
fn a_page_for_another_folder_is_rejected() {
    let (mut runtime, _responses) = start();
    runtime.open_location(location());
    let error = runtime
        .add_page(DirectoryPage {
            path: path("elsewhere"),
            entries: Vec::new(),
            next_cursor: None,
        })
        .expect_err("foreign page");
    assert!(matches!(error, RuntimeError::Protocol { .. }));
}
