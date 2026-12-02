//! `doc.read` and `doc.parse_date` contract tests (Requirements 28 to 31).

mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, VfsPath};
use engine_fs_local::testing::FakePlatform;
use plugin_host::{
    LocationEvent, Phase, PluginId, Responses, Runtime, RuntimeConfig, SessionId, TestValue,
};

use support::Harness;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/demo/bills")
            .join(name),
    )
    .expect("the fixture")
}

fn start(files: &[(&str, Vec<u8>)]) -> (Harness, Runtime, Responses) {
    let mut builder = FakePlatform::builder().dir("root").dir("root/sub");
    for (name, bytes) in files {
        builder = builder.file(format!("root/{name}"), bytes);
    }
    builder = builder.symlink("root/link.txt", "root/bill.xlsx");
    let harness = Harness::fake(builder.build());
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/fs")
                .to_path_buf(),
        ],
        fs: Some(harness.access.clone()),
        ..RuntimeConfig::default()
    });
    open(&mut runtime, &mut responses, &harness);
    (harness, runtime, responses)
}

fn entry(path: VfsPath, name: &str, kind: EntryKind, size: u64) -> Entry {
    Entry {
        id: EntryId::new(name),
        path,
        display_name: name.to_owned(),
        kind,
        size: Some(size),
        modified_at: None,
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden: false,
        symlink_target: None,
        details: Default::default(),
    }
}

fn open(runtime: &mut Runtime, responses: &mut Responses, harness: &Harness) {
    let location = harness.path("root");
    runtime.open_location(location.clone());
    runtime
        .add_page(DirectoryPage {
            path: location.clone(),
            entries: vec![
                entry(
                    harness.path("root/bill.xlsx"),
                    "bill.xlsx",
                    EntryKind::File,
                    5_000,
                ),
                entry(
                    harness.path("root/panic.panic"),
                    "panic.panic",
                    EntryKind::File,
                    5,
                ),
                entry(
                    harness.path("root/slow.slow"),
                    "slow.slow",
                    EntryKind::File,
                    5,
                ),
                entry(harness.path("root/sub"), "sub", EntryKind::Directory, 0),
                entry(
                    harness.path("root/link.txt"),
                    "link.txt",
                    EntryKind::Symlink,
                    0,
                ),
            ],
            next_cursor: None,
        })
        .expect("page");
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut plugin = None;
    while plugin.is_none() {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewChosen(_) = event {
                    plugin = runtime
                        .plugins()
                        .into_iter()
                        .find(|info| info.id.as_str() == "fs-probe")
                        .map(|info| info.id);
                }
            }
        }
        assert!(Instant::now() < deadline, "no view choice");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn plugin(runtime: &Runtime) -> PluginId {
    runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == "fs-probe")
        .expect("fs-probe")
        .id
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

fn code(value: &TestValue) -> Option<String> {
    field(value, "code").map(text)
}

fn id_of(runtime: &Runtime, plugin: &PluginId, name: &str) -> SessionId {
    let data = runtime.test_data(plugin).expect("data");
    let TestValue::Table(pairs) = field(&data, "entries").expect("entries") else {
        panic!("entries");
    };
    for (_, entry) in pairs {
        if text(field(entry, "name").expect("name")) == name {
            return SessionId::new(text(field(entry, "id").expect("id")));
        }
    }
    panic!("no {name}");
}

fn with_runtime(test: impl FnOnce(&Runtime, &PluginId, &SessionId)) {
    let (_harness, runtime, _responses) = start(&[
        ("bill.xlsx", fixture("bill-01-northwind.xlsx")),
        ("panic.panic", b"panic".to_vec()),
        ("slow.slow", b"slow".to_vec()),
    ]);
    let plugin = plugin(&runtime);
    let bill = id_of(&runtime, &plugin, "bill.xlsx");
    test(&runtime, &plugin, &bill);
}

#[test]
fn a_bill_reads_through_doc_read() {
    with_runtime(|runtime, plugin, bill| {
        let value = call(
            runtime,
            plugin,
            Phase::Update,
            "doc_read",
            &[string_arg(bill.as_str())],
        );
        let value = field(&value, "value").expect("a result");
        assert_eq!(
            field(value, "kind").map(text).as_deref(),
            Some("spreadsheet")
        );
        let TestValue::Table(tables) = field(value, "tables").expect("tables") else {
            panic!("tables");
        };
        assert_eq!(tables.len(), 1);
        assert!(field(&tables[0].1, "rows").is_some());
        assert_eq!(field(value, "truncated"), Some(&TestValue::Bool(false)));
    });
}

#[test]
fn every_phase_but_update_and_scrape_run_is_not_available() {
    with_runtime(|runtime, plugin, bill| {
        for phase in [Phase::Render, Phase::Matches, Phase::Init] {
            let value = call(
                runtime,
                plugin,
                phase,
                "doc_read",
                &[string_arg(bill.as_str())],
            );
            assert_eq!(code(&value).as_deref(), Some("NotAvailable"), "{phase}");
        }
    });
}

#[test]
fn unknown_links_and_folders_are_refused() {
    with_runtime(|runtime, plugin, _bill| {
        let unissued = SessionId::new("e999999");
        let value = call(
            runtime,
            plugin,
            Phase::Update,
            "doc_read",
            &[string_arg(unissued.as_str())],
        );
        assert_eq!(code(&value).as_deref(), Some("OutOfScope"));

        let link = id_of(runtime, plugin, "link.txt");
        let value = call(
            runtime,
            plugin,
            Phase::Update,
            "doc_read",
            &[string_arg(link.as_str())],
        );
        assert_eq!(code(&value).as_deref(), Some("OutOfScope"));

        let folder = id_of(runtime, plugin, "sub");
        let value = call(
            runtime,
            plugin,
            Phase::Update,
            "doc_read",
            &[string_arg(folder.as_str())],
        );
        assert_eq!(code(&value).as_deref(), Some("IsDirectory"));
    });
}

#[test]
fn option_ranges_raise_argument_errors() {
    with_runtime(|runtime, plugin, bill| {
        for (key, value) in [
            ("max_rows", TestValue::Integer(0)),
            ("max_text", TestValue::Integer(0)),
            ("pages", TestValue::Integer(21)),
        ] {
            let result = runtime.test_call_with(
                plugin,
                Phase::Update,
                "doc_read",
                &[string_arg(bill.as_str()), options(&[(key, value)])],
            );
            assert!(result.is_err(), "{key} should raise");
        }
    });
}

#[test]
fn the_third_read_in_one_entry_is_too_large() {
    with_runtime(|runtime, plugin, bill| {
        let value = call(
            runtime,
            plugin,
            Phase::ScrapeRun,
            "doc_three",
            &[string_arg(bill.as_str())],
        );
        assert_eq!(field(&value, "first"), Some(&TestValue::Bool(true)));
        assert_eq!(field(&value, "second"), Some(&TestValue::Bool(true)));
        assert_eq!(
            field(&value, "third").map(text).as_deref(),
            Some("TooLarge")
        );
    });
}

#[test]
fn a_reader_panic_is_internal_and_the_next_call_works() {
    with_runtime(|runtime, plugin, bill| {
        let panic = id_of(runtime, plugin, "panic.panic");
        let value = call(
            runtime,
            plugin,
            Phase::Update,
            "doc_read",
            &[string_arg(panic.as_str())],
        );
        assert_eq!(code(&value).as_deref(), Some("Internal"));

        let value = call(
            runtime,
            plugin,
            Phase::Update,
            "doc_read",
            &[string_arg(bill.as_str())],
        );
        assert!(field(&value, "value").is_some());
    });
}

#[test]
fn a_slow_reader_does_not_break_the_scrape_budget() {
    with_runtime(|runtime, plugin, _bill| {
        let slow = id_of(runtime, plugin, "slow.slow");
        let value = call(
            runtime,
            plugin,
            Phase::ScrapeRun,
            "doc_read",
            &[string_arg(slow.as_str())],
        );
        assert!(
            field(&value, "value").is_some(),
            "the reader should finish inside its own budget: {value:?}"
        );
    });
}

#[test]
fn a_closed_session_refuses_the_read() {
    let (_harness, mut runtime, _responses) =
        start(&[("bill.xlsx", fixture("bill-02-contoso.xlsx"))]);
    let plugin = plugin(&runtime);
    let bill = id_of(&runtime, &plugin, "bill.xlsx");
    runtime.close_location();
    let value = call(
        &runtime,
        &plugin,
        Phase::Update,
        "doc_read",
        &[string_arg(bill.as_str())],
    );
    assert_eq!(code(&value).as_deref(), Some("OutOfScope"));
}

#[test]
fn doc_parse_date_reads_the_documented_forms() {
    with_runtime(|runtime, plugin, _bill| {
        let value = call(
            runtime,
            plugin,
            Phase::Render,
            "doc_parse",
            &[string_arg("2026-12-15")],
        );
        assert!(matches!(
            field(&value, "value"),
            Some(TestValue::Integer(_))
        ));
        let value = call(
            runtime,
            plugin,
            Phase::Render,
            "doc_parse",
            &[string_arg("2026-02-30")],
        );
        assert_eq!(
            field(&value, "value"),
            None,
            "nil is not stored in the table"
        );
    });
}
