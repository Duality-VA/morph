//! Fs_Api tests: scope, limits, phase rules, timeout, and paging.

mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, VfsPath};
use engine_fs_local::testing::FakePlatform;
use plugin_host::{
    FsAccess, Grant, GrantSet, GrantSource, LocationEvent, Permission, Phase, PluginId, Responses,
    Runtime, RuntimeConfig, SessionId, TestValue,
};
use proptest::prelude::*;

use support::Harness;

fn fs_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fs")
}

fn start(fs: Option<FsAccess>) -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![fs_fixtures()],
        fs,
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

fn entry(path: VfsPath, name: &str, kind: EntryKind, hidden: bool) -> Entry {
    Entry {
        id: EntryId::new(name),
        path,
        display_name: name.to_owned(),
        kind,
        size: Some(5),
        modified_at: None,
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden,
        symlink_target: None,
        details: Default::default(),
    }
}

fn page(path: VfsPath, entries: Vec<Entry>) -> DirectoryPage {
    DirectoryPage {
        path,
        entries,
        next_cursor: None,
    }
}

fn choose(runtime: &mut Runtime, responses: &mut Responses) -> PluginId {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewChosen(_) = event {
                    return id(runtime, "fs-probe");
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

fn string_arg(value: &str) -> TestValue {
    TestValue::String(value.as_bytes().to_vec())
}

fn options(pairs: &[(&str, TestValue)]) -> TestValue {
    TestValue::Table(
        pairs
            .iter()
            .map(|(key, value)| (string_arg(key), value.clone()))
            .collect(),
    )
}

fn call(
    runtime: &Runtime,
    plugin: &PluginId,
    phase: Phase,
    function: &str,
    args: &[TestValue],
) -> TestValue {
    runtime
        .test_call_with(plugin, phase, function, args)
        .expect("test call")
}

fn code(value: &TestValue) -> Option<String> {
    field(value, "code").map(text)
}

fn value_of(value: &TestValue) -> Option<&TestValue> {
    field(value, "value")
}

fn error_code(value: &TestValue) -> String {
    code(value).unwrap_or_else(|| panic!("expected an error table, got {value:?}"))
}

fn data(runtime: &Runtime, plugin: &PluginId) -> TestValue {
    runtime.test_data(plugin).expect("test data")
}

fn entries_of(value: &TestValue) -> &[(TestValue, TestValue)] {
    let value = value_of(value).unwrap_or(value);
    let entries = field(value, "entries").expect("entries");
    let TestValue::Table(pairs) = entries else {
        panic!("entries is not a table");
    };
    pairs
}

fn id_by_name(data: &TestValue, name: &str) -> SessionId {
    let TestValue::Table(pairs) = field(data, "entries").expect("entries") else {
        panic!("entries is not a table");
    };
    for (_, entry) in pairs {
        if text(field(entry, "name").expect("name")) == name {
            return SessionId::new(text(field(entry, "id").expect("id")));
        }
    }
    panic!("no entry named {name:?}");
}

fn fake_platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("root")
        .file("root/a.txt", b"hello")
        .dir("root/sub")
        .file("root/sub/b.md", b"world")
        .symlink("root/link.txt", "root/a.txt")
        .hidden("root/hidden.txt")
        .build()
}

fn open_root(runtime: &mut Runtime, responses: &mut Responses, harness: &Harness) -> PluginId {
    let location = harness.path("root");
    runtime.open_location(location.clone());
    runtime
        .add_page(page(
            location.clone(),
            vec![
                entry(harness.path("root/a.txt"), "a.txt", EntryKind::File, false),
                entry(harness.path("root/sub"), "sub", EntryKind::Directory, false),
                entry(
                    harness.path("root/link.txt"),
                    "link.txt",
                    EntryKind::Symlink,
                    false,
                ),
                entry(
                    harness.path("root/hidden.txt"),
                    "hidden.txt",
                    EntryKind::File,
                    true,
                ),
            ],
        ))
        .expect("page");
    choose(runtime, responses)
}

#[test]
fn unissued_ended_and_link_ids_are_out_of_scope() {
    let harness = Harness::fake(fake_platform());
    let (mut runtime, mut responses) = start(Some(harness.access.clone()));
    let plugin = open_root(&mut runtime, &mut responses, &harness);
    let file = id_by_name(&data(&runtime, &plugin), "a.txt");
    let link = id_by_name(&data(&runtime, &plugin), "link.txt");

    let unissued = SessionId::new("e999999");
    for function in ["list", "stat", "read", "count"] {
        let result = call(
            &runtime,
            &plugin,
            Phase::Update,
            function,
            &[string_arg(unissued.as_str())],
        );
        assert_eq!(error_code(&result), "OutOfScope", "{function}");
    }

    let list = call(
        &runtime,
        &plugin,
        Phase::Update,
        "list",
        &[string_arg(link.as_str())],
    );
    assert_eq!(error_code(&list), "OutOfScope");
    let read = call(
        &runtime,
        &plugin,
        Phase::Update,
        "read",
        &[string_arg(link.as_str())],
    );
    assert_eq!(error_code(&read), "OutOfScope");
    let stat = call(
        &runtime,
        &plugin,
        Phase::Update,
        "stat",
        &[string_arg(link.as_str())],
    );
    assert!(
        code(&stat).is_none(),
        "stat on a link should work: {stat:?}"
    );

    runtime.close_location();
    for function in ["list", "stat", "read", "count"] {
        let result = call(
            &runtime,
            &plugin,
            Phase::Update,
            function,
            &[string_arg(file.as_str())],
        );
        assert_eq!(error_code(&result), "OutOfScope", "{function} after close");
    }
}

#[test]
fn count_pages_a_folder_and_cuts_at_max() {
    let platform = FakePlatform::builder()
        .dir("root")
        .dir("root/sub")
        .file("root/sub/a.txt", b"a")
        .file("root/sub/b.txt", b"b")
        .file("root/sub/c.txt", b"c")
        .file("root/sub/d.txt", b"d")
        .file("root/sub/e.txt", b"e")
        .file("root/top.txt", b"top")
        .build();
    let harness = Harness::fake(platform);
    let (mut runtime, mut responses) = start(Some(harness.access.clone()));
    let location = harness.path("root");
    runtime.open_location(location.clone());
    runtime
        .add_page(page(
            location,
            vec![
                entry(harness.path("root/sub"), "sub", EntryKind::Directory, false),
                entry(
                    harness.path("root/top.txt"),
                    "top.txt",
                    EntryKind::File,
                    false,
                ),
            ],
        ))
        .expect("page");
    let plugin = choose(&mut runtime, &mut responses);
    let sub = id_by_name(&data(&runtime, &plugin), "sub");

    let all = call(
        &runtime,
        &plugin,
        Phase::Update,
        "count",
        &[string_arg(sub.as_str())],
    );
    let all = value_of(&all).expect("count value");
    assert_eq!(field(all, "count"), Some(&TestValue::Integer(5)));
    assert_eq!(field(all, "cut"), Some(&TestValue::Bool(false)));

    let cut = call(
        &runtime,
        &plugin,
        Phase::Update,
        "count",
        &[
            string_arg(sub.as_str()),
            options(&[("max", TestValue::Integer(2))]),
        ],
    );
    let cut = value_of(&cut).expect("count value");
    assert_eq!(field(cut, "count"), Some(&TestValue::Integer(2)));
    assert_eq!(field(cut, "cut"), Some(&TestValue::Bool(true)));

    let file = id_by_name(&data(&runtime, &plugin), "top.txt");
    let result = call(
        &runtime,
        &plugin,
        Phase::Update,
        "count",
        &[string_arg(file.as_str())],
    );
    assert_eq!(error_code(&result), "NotDirectory");
}

#[test]
fn a_read_over_one_mib_is_too_large_without_a_vfs_call() {
    let harness = Harness::fake(fake_platform());
    let (mut runtime, mut responses) = start(Some(harness.access.clone()));
    let plugin = open_root(&mut runtime, &mut responses, &harness);
    let file = id_by_name(&data(&runtime, &plugin), "a.txt");
    let before = harness.calls();

    let result = call(
        &runtime,
        &plugin,
        Phase::Update,
        "read",
        &[
            string_arg(file.as_str()),
            options(&[("max_bytes", TestValue::Integer(1024 * 1024 + 1))]),
        ],
    );
    assert_eq!(error_code(&result), "TooLarge");
    assert_eq!(harness.calls(), before, "the Vfs must not be called");
    let message = text(field(&result, "message").expect("message"));
    assert!(!message.contains('/'), "{message}");
}

#[test]
fn fs_calls_outside_update_and_scrape_run_are_not_available() {
    let harness = Harness::fake(fake_platform());
    let (mut runtime, mut responses) = start(Some(harness.access.clone()));
    let plugin = open_root(&mut runtime, &mut responses, &harness);
    let file = id_by_name(&data(&runtime, &plugin), "a.txt");
    let before = harness.calls();

    for phase in [Phase::Load, Phase::Matches, Phase::Init, Phase::Render] {
        for function in ["list", "stat", "read", "count"] {
            let result = call(
                &runtime,
                &plugin,
                phase,
                function,
                &[string_arg(file.as_str())],
            );
            assert_eq!(error_code(&result), "NotAvailable", "{phase}/{function}");
        }
    }
    assert_eq!(harness.calls(), before, "no Vfs call may happen");
}

#[test]
fn a_stalled_vfs_times_out_and_the_worker_recovers() {
    let harness = Harness::stalling_once(fake_platform());
    let (mut runtime, mut responses) = start(Some(harness.access.clone()));
    let plugin = open_root(&mut runtime, &mut responses, &harness);
    let file = id_by_name(&data(&runtime, &plugin), "a.txt");

    let started = Instant::now();
    let result = call(
        &runtime,
        &plugin,
        Phase::Update,
        "stat",
        &[string_arg(file.as_str())],
    );
    let elapsed = started.elapsed();
    assert_eq!(error_code(&result), "Timeout");
    assert!(elapsed >= Duration::from_secs(2), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");

    let result = call(
        &runtime,
        &plugin,
        Phase::Update,
        "stat",
        &[string_arg(file.as_str())],
    );
    assert!(
        code(&result).is_none(),
        "the worker should recover: {result:?}"
    );
}

#[test]
fn fs_without_a_vfs_returns_unsupported() {
    let (mut runtime, mut responses) = start(None);
    let harness = Harness::fake(fake_platform());
    runtime.open_location(harness.path("root"));
    runtime
        .add_page(page(harness.path("root"), Vec::new()))
        .expect("page");
    let plugin = choose(&mut runtime, &mut responses);
    let result = call(
        &runtime,
        &plugin,
        Phase::Update,
        "stat",
        &[string_arg("e1")],
    );
    assert_eq!(error_code(&result), "Unsupported");
}

#[test]
fn paging_covers_ten_thousand_entries_exactly_once() {
    let mut builder = FakePlatform::builder().dir("big");
    for index in 0..10_000 {
        builder = builder.file(format!("big/{index:05}.txt"), b"");
    }
    let harness = Harness::fake(builder.build());
    let (mut runtime, mut responses) = start(Some(harness.access.clone()));
    let location = harness.path("big");
    runtime.open_location(location.clone());
    runtime.add_page(page(location, Vec::new())).expect("page");
    let plugin = choose(&mut runtime, &mut responses);
    let data = data(&runtime, &plugin);
    let location_data = field(&data, "location").expect("location");
    let location_id = text(field(location_data, "id").expect("location id"));

    let mut names = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut args = vec![string_arg(&location_id)];
        if let Some(token) = &cursor {
            args.push(options(&[
                ("limit", TestValue::Integer(1_000)),
                ("cursor", string_arg(token)),
            ]));
        } else {
            args.push(options(&[("limit", TestValue::Integer(1_000))]));
        }
        let result = call(&runtime, &plugin, Phase::Update, "list", &args);
        assert!(code(&result).is_none(), "{result:?}");
        for (_, entry) in entries_of(&result) {
            names.push(text(field(entry, "name").expect("name")));
        }
        let value = value_of(&result).expect("value");
        match field(value, "cursor") {
            Some(TestValue::String(bytes)) => {
                cursor = Some(String::from_utf8_lossy(bytes).into_owned());
            }
            _ => break,
        }
    }

    names.sort();
    names.dedup();
    assert_eq!(names.len(), 10_000);
    let expected: Vec<String> = (0..10_000).map(|index| format!("{index:05}.txt")).collect();
    assert_eq!(names, expected);
}

#[test]
fn a_missing_fs_function_raises() {
    let harness = Harness::fake(fake_platform());
    let (mut runtime, mut responses) = start(Some(harness.access.clone()));
    let plugin = open_root(&mut runtime, &mut responses, &harness);
    let error = runtime
        .test_call(&plugin, Phase::Update, "missing")
        .expect_err("missing function must raise");
    assert!(error.to_string().contains("fs.not_a_function"), "{error}");
}

fn find(
    runtime: &Runtime,
    plugin: &PluginId,
    dir: &SessionId,
    pattern: &str,
    pairs: &[(&str, TestValue)],
) -> TestValue {
    call(
        runtime,
        plugin,
        Phase::Update,
        "find",
        &[
            string_arg(dir.as_str()),
            string_arg(pattern),
            options(pairs),
        ],
    )
}

fn found_names(value: &TestValue) -> Vec<String> {
    entries_of(value)
        .iter()
        .map(|(_, entry)| text(field(entry, "name").expect("name")))
        .collect()
}

fn found_partial(value: &TestValue) -> bool {
    let value = value_of(value).expect("find value");
    match field(value, "partial") {
        Some(TestValue::Bool(partial)) => *partial,
        other => panic!("not a boolean: {other:?}"),
    }
}

fn location_id(data: &TestValue) -> SessionId {
    let location = field(data, "location").expect("location");
    SessionId::new(text(field(location, "id").expect("location id")))
}

fn find_platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("root")
        .dir("root/game10")
        .file("root/game10/poster.png", b"ten")
        .dir("root/game2")
        .file("root/game2/poster.png", b"two")
        .file("root/game2/info.json", b"{}")
        .dir("root/game1/sub")
        .file("root/game1/sub/poster.png", b"one")
        .dir("root/.secret")
        .file("root/.secret/poster.png", b"hidden")
        .hidden("root/.secret")
        .symlink("root/linkdir", "root/game2")
        .file("root/notes.txt", b"notes")
        .build()
}

#[test]
fn find_walks_breadth_first_sorts_by_path_and_cuts_at_the_limit() {
    let harness = Harness::fake(find_platform());
    let (mut runtime, mut responses) = start(Some(harness.access.clone()));
    let location = harness.path("root");
    runtime.open_location(location.clone());
    runtime.add_page(page(location, Vec::new())).expect("page");
    let plugin = choose(&mut runtime, &mut responses);
    let root = location_id(&data(&runtime, &plugin));

    let shallow = find(
        &runtime,
        &plugin,
        &root,
        "poster.*",
        &[("max_depth", TestValue::Integer(2))],
    );
    assert!(code(&shallow).is_none(), "{shallow:?}");
    assert_eq!(found_names(&shallow), ["poster.png", "poster.png"]);
    assert!(!found_partial(&shallow));

    let deep = find(
        &runtime,
        &plugin,
        &root,
        "poster.*",
        &[("max_depth", TestValue::Integer(3))],
    );
    assert_eq!(
        found_names(&deep),
        ["poster.png", "poster.png", "poster.png"],
        "natural order by path"
    );
    let paths: Vec<String> = entries_of(&deep)
        .iter()
        .map(|(_, entry)| text(field(entry, "name").expect("name")))
        .collect();
    assert_eq!(paths, ["poster.png", "poster.png", "poster.png"]);
    let ids: Vec<String> = entries_of(&deep)
        .iter()
        .map(|(_, entry)| text(field(entry, "id").expect("id")))
        .collect();
    assert_eq!(ids.len(), 3);

    // The first is game1/sub/poster.png, then game2, then game10.
    let mut contents = Vec::new();
    for id in &ids {
        let read = call(&runtime, &plugin, Phase::Update, "read", &[string_arg(id)]);
        assert!(code(&read).is_none(), "a find id is readable: {read:?}");
        contents.push(text(field(&read, "bytes").expect("bytes")));
    }
    assert_eq!(contents, ["one", "two", "ten"]);

    let resolved = runtime
        .resolve_id(&SessionId::new(&ids[0]))
        .expect("a find id resolves without a Vfs call");
    assert_eq!(resolved.name, "poster.png");
    assert_eq!(resolved.bytes, Some(3));
    assert_eq!(resolved.kind, EntryKind::File);

    let notes = find(&runtime, &plugin, &root, "notes.txt", &[]);
    let note = entries_of(&notes)[0].1.clone();
    let note = text(field(&note, "id").expect("id"));
    let doc = call(
        &runtime,
        &plugin,
        Phase::Update,
        "doc_read",
        &[string_arg(&note), options(&[])],
    );
    assert!(
        code(&doc).is_none(),
        "a find id is readable by doc.read: {doc:?}"
    );
    let doc = value_of(&doc).expect("doc value");
    assert_eq!(field(doc, "kind").map(text), Some("text".to_owned()));

    let limited = find(
        &runtime,
        &plugin,
        &root,
        "poster.*",
        &[
            ("max_depth", TestValue::Integer(3)),
            ("limit", TestValue::Integer(1)),
        ],
    );
    assert_eq!(found_names(&limited), ["poster.png"]);
    assert!(found_partial(&limited), "more matches than the limit");
}

#[test]
fn find_does_not_descend_links_or_show_hidden_entries() {
    let harness = Harness::fake(find_platform());
    let (mut runtime, mut responses) = start(Some(harness.access.clone()));
    let location = harness.path("root");
    runtime.open_location(location.clone());
    runtime.add_page(page(location, Vec::new())).expect("page");
    let plugin = choose(&mut runtime, &mut responses);
    let root = location_id(&data(&runtime, &plugin));

    let links = find(
        &runtime,
        &plugin,
        &root,
        "*",
        &[("max_depth", TestValue::Integer(3))],
    );
    let names = found_names(&links);
    assert!(names.contains(&"linkdir".to_owned()));

    // game2's poster appears once through its real folder, never through the link.
    let posters = find(
        &runtime,
        &plugin,
        &root,
        "poster.png",
        &[("max_depth", TestValue::Integer(3))],
    );
    assert_eq!(
        found_names(&posters).len(),
        3,
        "game1/sub, game2 and game10; not linkdir"
    );
    assert!(!found_names(&posters).is_empty());

    let hidden = find(
        &runtime,
        &plugin,
        &root,
        "poster.png",
        &[("max_depth", TestValue::Integer(1))],
    );
    assert!(
        found_names(&hidden).is_empty(),
        "hidden entries stay hidden"
    );

    let noted = find(&runtime, &plugin, &root, "notes", &[]);
    assert_eq!(found_names(&noted), ["notes.txt"]);
}

#[test]
fn find_refuses_a_file_an_unknown_id_and_a_bad_pattern() {
    let harness = Harness::fake(find_platform());
    let (mut runtime, mut responses) = start(Some(harness.access.clone()));
    let location = harness.path("root");
    runtime.open_location(location.clone());
    runtime.add_page(page(location, Vec::new())).expect("page");
    let plugin = choose(&mut runtime, &mut responses);
    let root = location_id(&data(&runtime, &plugin));

    let found = find(&runtime, &plugin, &root, "notes.txt", &[]);
    assert_eq!(found_names(&found), ["notes.txt"]);
    let note = entries_of(&found)[0].1.clone();
    let note = SessionId::new(text(field(&note, "id").expect("id")));
    let file = find(&runtime, &plugin, &note, "*", &[]);
    assert_eq!(error_code(&file), "NotDirectory");

    let unknown = SessionId::new("e999999");
    let result = find(&runtime, &plugin, &unknown, "*", &[]);
    assert_eq!(error_code(&result), "OutOfScope");

    let empty = runtime
        .test_call_with(
            &plugin,
            Phase::Update,
            "find",
            &[string_arg(root.as_str()), string_arg(""), options(&[])],
        )
        .expect_err("an empty pattern is an argument error");
    assert!(empty.to_string().contains("pattern"), "{empty}");
}

fn hidden_platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("root")
        .dir("root/private")
        .file("root/private/secret.txt", b"secret")
        .hidden("root/private")
        .hidden("root/private/secret.txt")
        .dir("root/visible")
        .file("root/visible/open.txt", b"open")
        .build()
}

fn grant(plugin: &PluginId) -> GrantSet {
    let mut grants = GrantSet::new();
    grants.insert(
        plugin.clone(),
        Permission::HiddenEntries,
        Grant {
            source: GrantSource::User,
            granted_at_ms: 0,
        },
    );
    grants
}

fn list_names_and_hidden(value: &TestValue) -> Vec<(String, bool)> {
    entries_of(value)
        .iter()
        .map(|(_, entry)| {
            (
                text(field(entry, "name").expect("name")),
                matches!(field(entry, "hidden"), Some(TestValue::Bool(true))),
            )
        })
        .collect()
}

#[test]
fn hidden_entries_need_the_grant_and_the_toggle() {
    let harness = Harness::fake(hidden_platform());
    let (mut runtime, mut responses) = start(Some(harness.access.clone()));
    let location = harness.path("root");
    runtime.open_location(location.clone());
    runtime.add_page(page(location, Vec::new())).expect("page");
    let plugin = choose(&mut runtime, &mut responses);
    let root = location_id(&data(&runtime, &plugin));

    // Without the grant the option is refused before any Vfs call.
    let before = harness.calls();
    let refused = find(
        &runtime,
        &plugin,
        &root,
        "*",
        &[("include_hidden", TestValue::Bool(true))],
    );
    assert_eq!(error_code(&refused), "NotGranted");
    assert_eq!(harness.calls(), before, "no Vfs call for a refusal");

    // With the grant the hidden folder and file are listed and flagged.
    runtime.set_grants(grant(&plugin));
    let listed = call(
        &runtime,
        &plugin,
        Phase::Update,
        "list",
        &[
            string_arg(root.as_str()),
            options(&[("include_hidden", TestValue::Bool(true))]),
        ],
    );
    assert!(code(&listed).is_none(), "the hidden listing: {listed:?}");
    let names = list_names_and_hidden(&listed);
    assert!(names.contains(&("private".to_owned(), true)), "{names:?}");
    assert!(names.contains(&("visible".to_owned(), false)), "{names:?}");

    let found = find(
        &runtime,
        &plugin,
        &root,
        "secret.txt",
        &[
            ("include_hidden", TestValue::Bool(true)),
            ("max_depth", TestValue::Integer(2)),
        ],
    );
    assert_eq!(found_names(&found), ["secret.txt"]);
    let secret = entries_of(&found)[0].1.clone();
    let secret = SessionId::new(text(field(&secret, "id").expect("id")));
    assert!(
        runtime.resolve_id(&secret).is_none(),
        "the toggle is off, so a hidden id is not drawn"
    );

    // Revoke: the kept id is refused until the toggle is on or the grant returns.
    runtime.set_grants(GrantSet::new());
    let stat = call(
        &runtime,
        &plugin,
        Phase::Update,
        "stat",
        &[string_arg(secret.as_str())],
    );
    assert_eq!(error_code(&stat), "NotGranted");
    assert!(runtime.resolve_id(&secret).is_none());

    runtime
        .set_filters(plugin_host::Filters {
            show_hidden: true,
            ..plugin_host::Filters::default()
        })
        .expect("filters");
    let stat = call(
        &runtime,
        &plugin,
        Phase::Update,
        "stat",
        &[string_arg(secret.as_str())],
    );
    assert!(code(&stat).is_none(), "the toggle allows it: {stat:?}");
    assert!(runtime.resolve_id(&secret).is_some());

    // Forgetting the hidden id makes it unknown, not merely refused.
    runtime.forget_hidden();
    assert!(runtime.resolve_id(&secret).is_none());
    let stat = call(
        &runtime,
        &plugin,
        Phase::Update,
        "stat",
        &[string_arg(secret.as_str())],
    );
    assert_eq!(error_code(&stat), "OutOfScope");
}

#[test]
fn a_non_boolean_include_hidden_is_an_argument_error() {
    let harness = Harness::fake(hidden_platform());
    let (mut runtime, mut responses) = start(Some(harness.access.clone()));
    let location = harness.path("root");
    runtime.open_location(location.clone());
    runtime.add_page(page(location, Vec::new())).expect("page");
    let plugin = choose(&mut runtime, &mut responses);
    let root = location_id(&data(&runtime, &plugin));
    let error = runtime
        .test_call_with(
            &plugin,
            Phase::Update,
            "list",
            &[
                string_arg(root.as_str()),
                options(&[("include_hidden", TestValue::Integer(1))]),
            ],
        )
        .expect_err("a non-boolean option raises");
    assert!(error.to_string().contains("include_hidden"), "{error}");
}

// Feature: plugin-mode, Property 18: Child_Counts are capped and shown consistently
proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(16))]

    #[test]
    fn count_is_capped_by_max(files in 0usize..30, max in 1i64..40) {
        let mut builder = FakePlatform::builder().dir("root").dir("root/sub");
        for index in 0..files {
            builder = builder.file(format!("root/sub/f{index}.txt"), b"x");
        }
        let harness = Harness::fake(builder.build());
        let (mut runtime, mut responses) = start(Some(harness.access.clone()));
        let location = harness.path("root");
        runtime.open_location(location.clone());
        runtime
            .add_page(page(
                location,
                vec![entry(
                    harness.path("root/sub"),
                    "sub",
                    EntryKind::Directory,
                    false,
                )],
            ))
            .expect("page");
        let plugin = choose(&mut runtime, &mut responses);
        let sub = id_by_name(&data(&runtime, &plugin), "sub");
        let result = call(
            &runtime,
            &plugin,
            Phase::Update,
            "count",
            &[
                string_arg(sub.as_str()),
                options(&[("max", TestValue::Integer(max))]),
            ],
        );
        let result = value_of(&result).expect("a count table");
        let count = match field(result, "count") {
            Some(TestValue::Integer(count)) => *count,
            other => panic!("not an integer: {other:?}"),
        };
        let cut = match field(result, "cut") {
            Some(TestValue::Bool(cut)) => *cut,
            other => panic!("not a boolean: {other:?}"),
        };
        prop_assert_eq!(count, (files as i64).min(max));
        prop_assert_eq!(cut, files as i64 > max);
    }
}
