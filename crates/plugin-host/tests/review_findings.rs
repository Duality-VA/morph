//! Repro checks for the PR-#10 review findings on MOR-20 at 801c23c.
//!
//! Each test asserts the behaviour the spec requires (Requirement 6.7, the
//! `ViewChosen` doc / R14.1, and the reload/data-bridge contract). A failure
//! of one of these tests confirms the corresponding review finding.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{ChangeEvent, DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::{
    Filters, LocationEvent, PluginId, Reply, Response, Responses, Runtime, RuntimeConfig,
    RuntimeError, SessionId, TestValue,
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

fn base(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("morph-findings-{tag}"))
}

fn location(tag: &str) -> VfsPath {
    VfsPath::new(provider(), base(tag)).expect("absolute fixture path")
}

fn path(tag: &str, name: &str) -> VfsPath {
    VfsPath::new(provider(), base(tag).join(name)).expect("absolute fixture path")
}

fn entry(tag: &str, name: &str, kind: EntryKind, hidden: bool) -> Entry {
    Entry {
        id: EntryId::new(name),
        path: path(tag, name),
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

fn child_entry(tag: &str, name: &str, hidden: bool) -> Entry {
    let mut entry = entry(tag, name, EntryKind::File, hidden);
    entry.id = EntryId::new(format!("folder/{name}"));
    entry.path = path(tag, &format!("folder/{name}"));
    entry
}

fn page(tag: &str, entries: Vec<Entry>, more: bool) -> DirectoryPage {
    DirectoryPage {
        path: location(tag),
        entries,
        next_cursor: more.then(|| "next".to_owned()),
    }
}

/// Adds pages, lets scoring choose, and returns the active plugin.
fn choose_notes(runtime: &mut Runtime, responses: &mut Responses) -> PluginId {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        while let Ok(response) = responses.try_recv() {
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
            Instant::now() < deadline,
            "no view choice before the deadline"
        );
        std::thread::sleep(Duration::from_millis(2));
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

fn entries_of(data: &TestValue) -> &TestValue {
    field(data, "entries").expect("data.entries")
}

fn snapshot_of(runtime: &Runtime, plugin: &PluginId) -> TestValue {
    runtime.test_data(plugin).expect("test data")
}

fn first_id(value: &TestValue) -> SessionId {
    let TestValue::Table(pairs) = value else {
        panic!("not a table: {value:?}");
    };
    id_of(&pairs.first().expect("one entry").1)
}

fn child_names(data: &TestValue, dir: &SessionId) -> Vec<String> {
    let children = field(data, "children").expect("data.children");
    let array = field(children, dir.as_str()).expect("expanded folder");
    names(array)
}

/// Finding 1: `set_filters` must refresh the children of expanded folders
/// (Requirement 6.7), not only `Visible_Entries`.
#[test]
fn filters_refresh_expanded_children() {
    let tag = "children";
    let (mut runtime, mut responses) = start();
    runtime.open_location(location(tag));
    runtime
        .add_page(page(
            tag,
            vec![entry(tag, "folder", EntryKind::Directory, false)],
            false,
        ))
        .expect("page");
    let plugin = choose_notes(&mut runtime, &mut responses);
    let folder = first_id(entries_of(&snapshot_of(&runtime, &plugin)));

    runtime
        .add_child_page(
            &folder,
            DirectoryPage {
                path: path(tag, "folder"),
                entries: vec![
                    child_entry(tag, "a.txt", false),
                    child_entry(tag, "secret.txt", true),
                    child_entry(tag, "b.txt", false),
                ],
                next_cursor: None,
            },
        )
        .expect("child page");
    assert_eq!(
        child_names(&snapshot_of(&runtime, &plugin), &folder),
        ["a.txt", "b.txt"],
        "the hidden child is filtered when the folder is expanded"
    );

    // Showing hidden entries must recompute the children as well.
    runtime
        .set_filters(Filters {
            show_hidden: true,
            name: String::new(),
        })
        .expect("show hidden");
    assert_eq!(
        child_names(&snapshot_of(&runtime, &plugin), &folder),
        ["a.txt", "secret.txt", "b.txt"],
        "R6.7: the hidden rule applies to child entries the same way"
    );

    // So must a name filter.
    runtime
        .set_filters(Filters {
            show_hidden: true,
            name: "B".to_owned(),
        })
        .expect("name filter");
    assert_eq!(
        child_names(&snapshot_of(&runtime, &plugin), &folder),
        ["b.txt"],
        "R6.7: the name filter applies to child entries the same way"
    );
}

/// A re-sent child page upserts its entries instead of duplicating them
/// (the location-page upsert rule, R6.2, applied to children).
#[test]
fn a_readded_child_page_does_not_duplicate_children() {
    let tag = "dedup";
    let (mut runtime, mut responses) = start();
    runtime.open_location(location(tag));
    runtime
        .add_page(page(
            tag,
            vec![entry(tag, "folder", EntryKind::Directory, false)],
            false,
        ))
        .expect("page");
    let plugin = choose_notes(&mut runtime, &mut responses);
    let folder = first_id(entries_of(&snapshot_of(&runtime, &plugin)));

    runtime
        .add_child_page(
            &folder,
            DirectoryPage {
                path: path(tag, "folder"),
                entries: vec![child_entry(tag, "a.txt", false)],
                next_cursor: None,
            },
        )
        .expect("first child page");
    runtime
        .add_child_page(
            &folder,
            DirectoryPage {
                path: path(tag, "folder"),
                entries: vec![
                    child_entry(tag, "a.txt", false),
                    child_entry(tag, "b.txt", false),
                ],
                next_cursor: None,
            },
        )
        .expect("re-added child page");

    let data = snapshot_of(&runtime, &plugin);
    assert_eq!(
        child_names(&data, &folder),
        ["a.txt", "b.txt"],
        "a re-added page must not duplicate a child"
    );
}

/// Delete-on-death: when a removed id was an expanded folder, everything
/// filed under it goes with it — `data.children` and the expanded marker.
#[test]
fn children_die_with_a_removed_folder() {
    let tag = "removed";
    let (mut runtime, mut responses) = start();
    runtime.open_location(location(tag));
    runtime
        .add_page(page(
            tag,
            vec![entry(tag, "folder", EntryKind::Directory, false)],
            false,
        ))
        .expect("page");
    let plugin = choose_notes(&mut runtime, &mut responses);
    let folder = first_id(entries_of(&snapshot_of(&runtime, &plugin)));
    runtime
        .add_child_page(
            &folder,
            DirectoryPage {
                path: path(tag, "folder"),
                entries: vec![child_entry(tag, "a.txt", false)],
                next_cursor: None,
            },
        )
        .expect("child page");
    let data = snapshot_of(&runtime, &plugin);
    assert_eq!(child_names(&data, &folder), ["a.txt"]);

    runtime
        .apply_event(ChangeEvent::Removed {
            id: EntryId::new("folder"),
            path: path(tag, "folder"),
        })
        .expect("removed");

    let data = snapshot_of(&runtime, &plugin);
    let children = field(&data, "children").expect("data.children");
    assert!(
        field(children, folder.as_str()).is_none(),
        "the dead folder's children go with it"
    );
    assert!(!names(entries_of(&data)).contains(&"folder".to_owned()));
}

/// Delete-on-death for a rename: the old id dies, so its children go with it;
/// the renamed folder is listed fresh under its new entry.
#[test]
fn children_die_with_a_renamed_folder() {
    let tag = "renamed";
    let (mut runtime, mut responses) = start();
    runtime.open_location(location(tag));
    runtime
        .add_page(page(
            tag,
            vec![entry(tag, "folder", EntryKind::Directory, false)],
            false,
        ))
        .expect("page");
    let plugin = choose_notes(&mut runtime, &mut responses);
    let folder = first_id(entries_of(&snapshot_of(&runtime, &plugin)));
    runtime
        .add_child_page(
            &folder,
            DirectoryPage {
                path: path(tag, "folder"),
                entries: vec![child_entry(tag, "a.txt", false)],
                next_cursor: None,
            },
        )
        .expect("child page");
    let data = snapshot_of(&runtime, &plugin);
    assert_eq!(child_names(&data, &folder), ["a.txt"]);

    runtime
        .apply_event(ChangeEvent::Renamed {
            old_id: EntryId::new("folder"),
            old_path: path(tag, "folder"),
            new_entry: entry(tag, "moved", EntryKind::Directory, false),
        })
        .expect("renamed");

    let data = snapshot_of(&runtime, &plugin);
    let children = field(&data, "children").expect("data.children");
    assert!(
        field(children, folder.as_str()).is_none(),
        "the old id's children go with it"
    );
    assert_eq!(names(entries_of(&data)), ["moved"]);
}

/// The Data cap: past the cap the Runtime withholds Data and reports it; a
/// session that shrinks below the cap gets its Data back.
#[test]
fn the_data_cap_withholds_data_and_restores_it() {
    let temp = tempfile::tempdir().expect("temp dir");
    copy_plugin(
        &data_fixtures().join("notes-data"),
        &temp.path().join("notes-data"),
    );
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![temp.path().to_path_buf()],
        test_data_entry_cap: Some(3),
        ..RuntimeConfig::default()
    });
    let tag = "cap";
    runtime.open_location(location(tag));
    runtime
        .add_page(page(
            tag,
            vec![
                entry(tag, "a.txt", EntryKind::File, false),
                entry(tag, "b.txt", EntryKind::File, false),
                entry(tag, "c.txt", EntryKind::File, false),
            ],
            false,
        ))
        .expect("page");
    let plugin = choose_notes(&mut runtime, &mut responses);
    assert_eq!(
        names(entries_of(&snapshot_of(&runtime, &plugin))),
        ["a.txt", "b.txt", "c.txt"]
    );

    // A fourth visible entry crosses the cap: Data is released and reported.
    runtime
        .add_page(page(
            tag,
            vec![entry(tag, "d.txt", EntryKind::File, false)],
            true,
        ))
        .expect("over-cap page");
    assert!(
        matches!(snapshot_of(&runtime, &plugin), TestValue::Nil),
        "data must be withheld past the cap"
    );
    let capped: Vec<String> = runtime
        .diagnostics(&plugin)
        .expect("diagnostics")
        .into_iter()
        .filter(|diagnostic| diagnostic.message.contains("data is withheld"))
        .map(|diagnostic| diagnostic.message)
        .collect();
    assert_eq!(capped.len(), 1, "one cap diagnostic: {capped:?}");

    // A filter that keeps everything visible stays over the cap.
    runtime
        .set_filters(Filters {
            show_hidden: false,
            name: "txt".to_owned(),
        })
        .expect("filter that keeps everything");
    assert!(
        matches!(snapshot_of(&runtime, &plugin), TestValue::Nil),
        "still over the cap"
    );
    // A filter that shrinks the view below the cap restores Data.
    runtime
        .set_filters(Filters {
            show_hidden: false,
            name: "a".to_owned(),
        })
        .expect("filter that shrinks the view");
    let data = snapshot_of(&runtime, &plugin);
    assert_eq!(
        names(entries_of(&data)),
        ["a.txt"],
        "data returns once the session is under the cap"
    );
}

fn copy_plugin(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).expect("create plugin directory");
    for file in ["plugin.toml", "init.lua"] {
        std::fs::copy(source.join(file), target.join(file)).expect("copy fixture file");
    }
}

fn write_plugin(root: &Path, plugin_id: &str, score: i64) {
    let dir = root.join(plugin_id);
    std::fs::create_dir_all(&dir).expect("plugin directory");
    std::fs::write(
        dir.join("plugin.toml"),
        format!(
            "id = \"{plugin_id}\"\nname = \"{plugin_id}\"\nversion = \"0.1.0\"\napi_version = \"1\"\nentry = \"init.lua\"\n"
        ),
    )
    .expect("manifest");
    std::fs::write(
        dir.join("init.lua"),
        format!(
            "return {{\n  views = {{\n    {{\n      id = 'view',\n      title = 'view',\n      matches = function(ctx) return {score} end,\n      init = function(ctx) return {{}} end,\n      render = function(state, data) return nil end,\n    }},\n  }},\n}}\n"
        ),
    )
    .expect("entry");
}

/// Finding 2: an error answer for one pending Matches while another plugin is
/// still pending must not choose a view (`ViewChosen` doc, R14.1).
#[test]
fn a_view_is_not_chosen_while_another_plugin_is_pending() {
    let temp = tempfile::tempdir().expect("temp dir");
    write_plugin(temp.path(), "bad", 30);
    write_plugin(temp.path(), "slow", 100);
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![temp.path().to_path_buf()],
        ..RuntimeConfig::default()
    });
    let tag = "pending";
    runtime.open_location(location(tag));
    runtime
        .add_page(page(
            tag,
            vec![entry(tag, "a.txt", EntryKind::File, false)],
            false,
        ))
        .expect("page");

    // Collect both Matches answers without feeding them to observe, so both
    // plugins stay pending on the score board.
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut scored: Vec<Response> = Vec::new();
    while scored.len() < 2 {
        while let Ok(response) = responses.try_recv() {
            if matches!(response.result, Ok(Reply::Scored(_))) {
                scored.push(response);
            } else {
                runtime.observe(&response);
            }
        }
        assert!(Instant::now() < deadline, "both matches never answered");
        std::thread::sleep(Duration::from_millis(2));
    }
    let bad = scored
        .iter()
        .find(|response| response.plugin.as_str() == "bad")
        .expect("bad answered");
    let slow = scored
        .iter()
        .find(|response| response.plugin.as_str() == "slow")
        .expect("slow answered");

    // An error answer for one pending Matches (a worker panic, say) while the
    // other plugin is still pending: no view may be chosen yet.
    let error = Response {
        plugin: bad.plugin.clone(),
        slot: plugin_host::protocol::Slot::Saved,
        seq: bad.seq,
        result: Err(RuntimeError::Protocol {
            plugin: bad.plugin.clone(),
            message: "synthetic worker failure during matches".to_owned(),
        }),
    };
    let events = runtime.observe(&error);
    assert!(
        events.is_empty(),
        "a view was chosen while slow was still pending: {events:?}"
    );

    // The remaining answer completes the board; only now is a view chosen.
    let events = runtime.observe(slow);
    let choices: Vec<_> = events
        .into_iter()
        .filter_map(|event| match event {
            LocationEvent::ViewChosen(choice) => Some(choice),
            _ => None,
        })
        .collect();
    assert_eq!(choices.len(), 1, "exactly one choice once complete");
    assert_eq!(
        choices[0].active.as_ref().map(|view| view.as_str()),
        Some("slow.view"),
        "the only scoring view wins once every view has a score"
    );
}

/// Finding 3: a Data patch that lands between a reload and the next Snapshot
/// must not be reported as a plugin error (the host caused it).
#[test]
fn a_data_patch_between_reload_and_snapshot_causes_no_error() {
    let tag = "reload";
    let (mut runtime, mut responses) = start();
    runtime.open_location(location(tag));
    runtime
        .add_page(page(
            tag,
            vec![
                entry(tag, "a.txt", EntryKind::File, false),
                entry(tag, "b.txt", EntryKind::File, false),
            ],
            false,
        ))
        .expect("page");
    let plugin = choose_notes(&mut runtime, &mut responses);

    // Reload, but do not observe the reply yet, so no M12 snapshot is sent.
    let seq = runtime.reload(&plugin).expect("reload");
    let deadline = Instant::now() + Duration::from_secs(15);
    let reloaded = loop {
        let mut found = None;
        while let Ok(response) = responses.try_recv() {
            if response.plugin == plugin
                && response.seq.get() == seq.get()
                && matches!(response.result, Ok(Reply::Reloaded))
            {
                found = Some(response);
                break;
            }
            runtime.observe(&response);
        }
        if let Some(response) = found {
            break response;
        }
        assert!(
            Instant::now() < deadline,
            "no Reloaded reply before the deadline"
        );
        std::thread::sleep(Duration::from_millis(2));
    };

    // A watch event lands while the bridge still holds keys from the old Lua.
    runtime
        .apply_event(ChangeEvent::Modified {
            entry: entry(tag, "b.txt", EntryKind::File, false),
        })
        .expect("modified");

    // The patch must not be reported as a plugin error.
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        let errors: Vec<String> = runtime
            .diagnostics(&plugin)
            .expect("diagnostics")
            .into_iter()
            .filter(|diagnostic| diagnostic.message.contains("cannot apply a data update"))
            .map(|diagnostic| diagnostic.message)
            .collect();
        assert!(
            errors.is_empty(),
            "a host-caused data patch was reported as a plugin error: {errors:?}"
        );
        if Instant::now() > deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    // The M12 snapshot after the reload repairs the data bridge.
    runtime.observe(&reloaded);
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let repaired = match runtime.test_data(&plugin).expect("test data") {
            TestValue::Table(_) => true,
            TestValue::Nil => false,
            other => panic!("unexpected test data: {other:?}"),
        };
        if repaired {
            break;
        }
        assert!(Instant::now() < deadline, "the data was never repaired");
        std::thread::sleep(Duration::from_millis(2));
    }
    let data = snapshot_of(&runtime, &plugin);
    assert_eq!(
        names(entries_of(&data)),
        ["a.txt", "b.txt"],
        "the post-reload snapshot restores the data, including the modification"
    );
}
