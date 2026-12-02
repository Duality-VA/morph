//! Scraper tests: first frame, progress, fields, rescraping and cancellation (R26.8).

mod support;

use support::Harness;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{
    ChangeEvent, DirectoryPage, Entry, EntryId, EntryKind, ProviderId, Timestamp, VfsPath,
};
use engine_fs_local::testing::{FakePlatform, FixtureChange};
use plugin_host::{
    Grant, GrantSet, GrantSource, LocationEvent, Permission, PluginId, Responses, Runtime,
    RuntimeConfig, SessionId, TestValue,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/scrape")
        .join(name)
}

fn start(root: &str) -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![fixture(root)],
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    })
}

fn start_with_fs(root: &str, fs: plugin_host::FsAccess) -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![fixture(root)],
        fs: Some(fs),
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    })
}

fn folder_entry(harness: &Harness, relative: &str, modified: i64) -> Entry {
    let path = harness.path(relative);
    Entry {
        id: EntryId::new(relative),
        path,
        display_name: relative.rsplit('/').next().unwrap_or(relative).to_owned(),
        kind: EntryKind::Directory,
        size: None,
        modified_at: Some(Timestamp::from_millis(modified)),
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden: false,
        symlink_target: None,
        details: Default::default(),
    }
}

fn open_folder(harness: &Harness, runtime: &mut Runtime, folder: Entry) {
    let location = harness.path("root");
    runtime.open_location(location.clone());
    runtime
        .add_page(DirectoryPage {
            path: location,
            entries: vec![folder],
            next_cursor: None,
        })
        .expect("page");
}

fn last_fields(seen: &Seen) -> &BTreeMap<String, TestValue> {
    &seen.fields.last().expect("fields").1
}

fn path(name: &str) -> VfsPath {
    VfsPath::new(
        ProviderId::new("fake"),
        std::env::temp_dir().join("morph-scrape-tests").join(name),
    )
    .expect("absolute")
}

fn entry(name: &str) -> Entry {
    Entry {
        id: EntryId::new(name),
        path: path(name),
        display_name: name.to_owned(),
        kind: EntryKind::File,
        size: Some(10),
        modified_at: Some(Timestamp::from_millis(1)),
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden: false,
        symlink_target: None,
        details: Default::default(),
    }
}

fn id(runtime: &Runtime, plugin: &str) -> PluginId {
    runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == plugin)
        .expect("known plugin")
        .id
}

fn open(runtime: &mut Runtime, entries: Vec<Entry>) {
    let location = path("root");
    runtime.open_location(location.clone());
    runtime
        .add_page(DirectoryPage {
            path: location,
            entries,
            next_cursor: None,
        })
        .expect("page");
}

#[derive(Default, Debug)]
struct Seen {
    rendered: usize,
    progress: Vec<(u32, u32, Option<String>)>,
    fields: Vec<(String, BTreeMap<String, TestValue>)>,
    warnings: usize,
    failed: usize,
}

fn pump(runtime: &mut Runtime, responses: &mut Responses, seen: &mut Seen, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    let plugin = runtime.plugins().into_iter().map(|info| info.id).next();
    while Instant::now() < deadline {
        if let Ok(response) = responses.try_recv() {
            seen.warnings = plugin
                .as_ref()
                .and_then(|plugin| runtime.diagnostics(plugin).ok())
                .map(|diagnostics| {
                    diagnostics
                        .iter()
                        .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Warning)
                        .count()
                })
                .unwrap_or(0);
            for event in runtime.observe(&response) {
                match event {
                    LocationEvent::Rendered(_) => seen.rendered += 1,
                    LocationEvent::ScrapeProgress { progress, .. } => {
                        let stopped = progress.stopped.map(|stop| match stop {
                            plugin_host::ScrapeStop::Failures => "failures".to_owned(),
                            plugin_host::ScrapeStop::Limit => "limit".to_owned(),
                        });
                        seen.progress.push((progress.done, progress.total, stopped));
                    }
                    LocationEvent::Fields { entries, .. } => {
                        for (id, fields) in entries {
                            let fields = fields
                                .into_iter()
                                .map(|(name, value)| {
                                    (name.as_str().to_owned(), field_test_value(value))
                                })
                                .collect::<BTreeMap<_, _>>();
                            seen.fields.push((id.as_str().to_owned(), fields));
                        }
                    }
                    LocationEvent::ViewFailed(_) => seen.failed += 1,
                    _ => {}
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
        if let Some((done, total, _)) = seen.progress.last()
            && done == total
            && *done > 0
        {
            break;
        }
    }
}

fn field_test_value(value: view_model::value::FieldValue) -> TestValue {
    match value {
        view_model::value::FieldValue::Text(text) => TestValue::String(text.into_bytes()),
        view_model::value::FieldValue::Number(number) => TestValue::Number(number),
        view_model::value::FieldValue::Bool(value) => TestValue::Bool(value),
        view_model::value::FieldValue::Time(value) => TestValue::Integer(value),
        view_model::value::FieldValue::List(items) => TestValue::Table(
            items
                .into_iter()
                .enumerate()
                .map(|(index, item)| {
                    (
                        TestValue::Integer(index as i64 + 1),
                        TestValue::String(item.into_bytes()),
                    )
                })
                .collect(),
        ),
        view_model::value::FieldValue::File(id) => TestValue::String(id.as_str().into()),
    }
}

#[test]
fn fields_arrive_after_the_first_view_node() {
    let (mut runtime, mut responses) = start("scraper");
    open(&mut runtime, vec![entry("a.txt")]);
    let plugin = id(&runtime, "scraper");
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );

    assert!(seen.rendered >= 1, "a ViewNode was reported first");
    assert!(!seen.fields.is_empty(), "{seen:?}");
    let fields = &seen.fields[0].1;
    assert_eq!(
        fields.get("title"),
        Some(&TestValue::String(b"T:a.txt".to_vec()))
    );
    assert_eq!(fields.get("count"), Some(&TestValue::Number(3.0)));
    assert!(!fields.contains_key("undeclared"));

    let stats = runtime.test_worker_stats(&plugin).expect("stats");
    assert_eq!(stats.run, 1, "one run");
    assert_eq!(stats.wants, 1, "one wants");
    assert!(
        !stats.scrape_before_render,
        "no Scrape batch may reach the worker before the first render"
    );
    assert!(
        seen.progress
            .iter()
            .any(|(done, total, _)| *done == 1 && *total == 1)
    );
    assert!(seen.warnings >= 1, "the undeclared field warned");
}

#[test]
fn changing_one_files_modified_time_rescrapes_only_it() {
    let (mut runtime, mut responses) = start("scraper");
    open(&mut runtime, vec![entry("a.txt"), entry("b.txt")]);
    let plugin = id(&runtime, "scraper");
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    let before = runtime.test_worker_stats(&plugin).expect("stats").run;
    assert_eq!(before, 2);

    let mut changed = entry("a.txt");
    changed.modified_at = Some(Timestamp::from_millis(2));
    runtime
        .apply_event(ChangeEvent::Modified { entry: changed })
        .expect("event");
    let mut seen2 = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen2,
        Duration::from_secs(15),
    );
    let after = runtime.test_worker_stats(&plugin).expect("stats").run;
    assert_eq!(after, before + 1, "only the changed entry ran again");
}

#[test]
fn revisiting_a_scraped_folder_hits_the_cache() {
    let (mut runtime, mut responses) = start("scraper");
    open(&mut runtime, vec![entry("a.txt")]);
    let plugin = id(&runtime, "scraper");
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    let runs = runtime.test_worker_stats(&plugin).expect("stats").run;
    assert_eq!(runs, 1);

    runtime.close_location();
    open(&mut runtime, vec![entry("a.txt")]);
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    let after = runtime.test_worker_stats(&plugin).expect("stats").run;
    assert_eq!(after, runs, "no run for an unchanged entry");
    assert!(!seen.fields.is_empty(), "the cached fields were applied");
    assert_eq!(
        seen.fields[0].1.get("title"),
        Some(&TestValue::String(b"T:a.txt".to_vec()))
    );
}

#[test]
fn a_nil_run_settles_the_entry_with_no_fields() {
    let (mut runtime, mut responses) = start("scraper");
    open(&mut runtime, vec![entry("nil.txt"), entry("skip.txt")]);
    let plugin = id(&runtime, "scraper");
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );

    let stats = runtime.test_worker_stats(&plugin).expect("stats");
    assert_eq!(stats.run, 1, "skip.txt is not wanted; nil.txt ran once");
    assert_eq!(stats.wants, 2);
    assert!(
        seen.fields.iter().all(|(_, fields)| fields.is_empty()),
        "nil settles with no fields: {:?}",
        seen.fields
    );
    let data = runtime.test_data(&plugin).expect("data");
    let entries = field(&data, "entries").expect("entries");
    let TestValue::Table(entries) = entries else {
        panic!("not a table");
    };
    for (_, entry) in entries {
        let fields = field(entry, "fields").expect("fields");
        let TestValue::Table(pairs) = fields else {
            panic!("not a table");
        };
        assert!(pairs.is_empty(), "no fields were written");
    }
}

#[test]
fn closing_the_location_stops_further_run_calls() {
    let (mut runtime, mut responses) = start("scraper");
    open(&mut runtime, vec![entry("a.txt"), entry("b.txt")]);
    let plugin = id(&runtime, "scraper");
    runtime.close_location();
    let runs = runtime
        .test_worker_stats(&plugin)
        .map(|stats| stats.run)
        .unwrap_or(0);
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(2),
    );
    let after = runtime
        .test_worker_stats(&plugin)
        .map(|stats| stats.run)
        .unwrap_or(0);
    assert_eq!(after, runs, "nothing ran after close");

    // Every queued Scrape is answered as cancelled without running Lua.
    let seq = runtime
        .send(
            &plugin,
            plugin_host::Request::Scrape(plugin_host::ScrapeBatch::empty()),
        )
        .expect("send");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Ok(response) = responses.try_recv()
            && response.plugin == plugin
            && response.seq == seq
        {
            assert!(matches!(
                response.result,
                Err(plugin_host::RuntimeError::Protocol { .. })
            ));
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("no answer to the empty batch");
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

fn scrape_stopped(runtime: &Runtime, plugin: &PluginId) -> Option<String> {
    let data = runtime.test_data(plugin).expect("data");
    let scrape = field(&data, "scrape")?;
    match field(scrape, "stopped")? {
        TestValue::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

#[test]
fn closing_the_location_cancels_an_in_progress_batch() {
    use engine_fs_local::testing::FakePlatform;

    let mut builder = FakePlatform::builder().dir("root");
    for index in 0..40 {
        builder = builder.file(format!("root/{index:05}.txt"), b"x");
    }
    let harness = Harness::delaying(builder.build(), Duration::from_millis(15));
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![fixture("slow")],
        fs: Some(harness.access.clone()),
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    });
    let location = harness.path("root");
    runtime.open_location(location.clone());
    let entries: Vec<Entry> = (0..40)
        .map(|index| {
            let name = format!("{index:05}.txt");
            Entry {
                id: EntryId::new(&name),
                path: harness.path(format!("root/{name}")),
                display_name: name,
                kind: EntryKind::File,
                size: Some(1),
                modified_at: None,
                created_at: None,
                accessed_at: None,
                readonly: false,
                hidden: false,
                symlink_target: None,
                details: Default::default(),
            }
        })
        .collect();
    runtime
        .add_page(DirectoryPage {
            path: location,
            entries,
            next_cursor: None,
        })
        .expect("page");
    let plugin = id(&runtime, "slow");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut rendered = false;
    while Instant::now() < deadline && !rendered {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(_) = event {
                    rendered = true;
                }
            }
        }
    }
    assert!(rendered);
    std::thread::sleep(Duration::from_millis(40));
    runtime.close_location();
    std::thread::sleep(Duration::from_millis(300));
    let settled = runtime.test_worker_stats(&plugin).expect("stats").run;
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_millis(700),
    );
    let after = runtime.test_worker_stats(&plugin).expect("stats").run;
    assert_eq!(after, settled, "no run after the cancellation settled");
    assert!(seen.fields.is_empty(), "cancelled results are not reported");
}

#[test]
fn a_snapshot_after_data_restore_keeps_the_fields() {
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![fixture("scraper")],
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        test_data_entry_cap: Some(2),
        ..RuntimeConfig::default()
    });
    open(&mut runtime, vec![entry("a.txt"), entry("b.txt")]);
    let plugin = id(&runtime, "scraper");
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    assert_eq!(
        entry_field(&runtime, &plugin, "a.txt", "title"),
        Some(TestValue::String(b"T:a.txt".to_vec()))
    );

    runtime
        .apply_event(ChangeEvent::Created {
            entry: entry("c.txt"),
        })
        .expect("grow past the cap");
    runtime
        .apply_event(ChangeEvent::Removed {
            id: EntryId::new("c.txt"),
            path: path("c.txt"),
        })
        .expect("shrink again");
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    // No new Fields event is needed: the restored Snapshot carries them (S12).
    assert_eq!(
        entry_field(&runtime, &plugin, "a.txt", "title"),
        Some(TestValue::String(b"T:a.txt".to_vec())),
        "the Snapshot kept the settled fields"
    );
}

fn entry_field(
    runtime: &Runtime,
    plugin: &PluginId,
    name: &str,
    field_name: &str,
) -> Option<TestValue> {
    let data = runtime.test_data(plugin).expect("data");
    let TestValue::Table(entries) = field(&data, "entries")? else {
        return None;
    };
    for (_, entry) in entries {
        if matches!(field(entry, "name"), Some(TestValue::String(bytes)) if bytes == name.as_bytes())
        {
            let fields = field(entry, "fields")?;
            return field(fields, field_name).cloned();
        }
    }
    None
}

#[test]
fn twenty_consecutive_failures_stop_with_failures() {
    let (mut runtime, mut responses) = start("failing");
    let entries: Vec<Entry> = (0..25)
        .map(|index| entry(&format!("f{index}.txt")))
        .collect();
    open(&mut runtime, entries);
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(30),
    );
    let stopped = seen
        .progress
        .iter()
        .filter_map(|(_, _, stopped)| stopped.clone())
        .next();
    assert_eq!(stopped.as_deref(), Some("failures"), "{:?}", seen.progress);
    let plugin = id(&runtime, "failing");
    assert_eq!(
        scrape_stopped(&runtime, &plugin).as_deref(),
        Some("failures"),
        "data.scrape records the stop reason"
    );
}

#[test]
fn a_slow_batch_still_serves_an_update_within_one_batch() {
    use engine_fs_local::testing::FakePlatform;

    let mut builder = FakePlatform::builder().dir("root");
    for index in 0..40 {
        builder = builder.file(format!("root/{index:05}.txt"), b"x");
    }
    let platform = builder.build();
    let harness = Harness::delaying(platform, Duration::from_millis(15));
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![fixture("slow")],
        fs: Some(harness.access.clone()),
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    });
    let location = harness.path("root");
    runtime.open_location(location.clone());
    let entries: Vec<Entry> = (0..40)
        .map(|index| {
            let name = format!("{index:05}.txt");
            Entry {
                id: EntryId::new(&name),
                path: harness.path(format!("root/{name}")),
                display_name: name,
                kind: EntryKind::File,
                size: Some(1),
                modified_at: None,
                created_at: None,
                accessed_at: None,
                readonly: false,
                hidden: false,
                symlink_target: None,
                details: Default::default(),
            }
        })
        .collect();
    runtime
        .add_page(DirectoryPage {
            path: location,
            entries,
            next_cursor: None,
        })
        .expect("page");
    let plugin = id(&runtime, "slow");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut view = None;
    while Instant::now() < deadline && view.is_none() {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(rendered) = event {
                    view = Some((rendered.instance, rendered.render_id));
                }
            }
        }
    }
    let (instance, render_id) = view.expect("first ViewNode");
    // Let the first batch start, then deliver while it runs.
    std::thread::sleep(Duration::from_millis(30));
    let mut fields = BTreeMap::new();
    fields.insert(
        plugin_host::ActionKey::Name("type".to_owned()),
        plugin_host::ActionValue::String("notes.open".to_owned()),
    );
    let action = plugin_host::Action::new(fields).expect("action");
    runtime
        .deliver_action(instance, render_id, action)
        .expect("delivery");

    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if let Ok(response) = responses.try_recv() {
            let _ = runtime.observe(&response);
        }
        let stats = runtime.test_worker_stats(&plugin).expect("stats");
        if stats.update == 1 {
            assert!(
                stats.run <= 25,
                "the update was served within the first batch, not after {} runs",
                stats.run
            );
            return;
        }
    }
    panic!("the update was never served");
}

#[test]
fn five_thousand_run_calls_stop_with_the_limit() {
    let (mut runtime, mut responses) = start("scraper");
    let entries: Vec<Entry> = (0..5_000)
        .map(|index| entry(&format!("{index:05}.txt")))
        .collect();
    open(&mut runtime, entries);
    let deadline = Instant::now() + Duration::from_secs(60);
    let plugin = id(&runtime, "scraper");
    let mut stopped = None;
    while Instant::now() < deadline && stopped.is_none() {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ScrapeProgress { progress, .. } = event
                    && let Some(reason) = progress.stopped
                {
                    stopped = Some(reason);
                }
            }
        }
    }
    assert_eq!(stopped, Some(plugin_host::ScrapeStop::Limit));
    assert_eq!(
        runtime.test_worker_stats(&plugin).expect("stats").run,
        5_000
    );
    assert_eq!(
        scrape_stopped(&runtime, &plugin).as_deref(),
        Some("limit"),
        "data.scrape records the stop reason"
    );
    // R21.4: the stop is recorded as one warning Diagnostic.
    let warnings: Vec<_> = runtime
        .diagnostics(&plugin)
        .expect("diagnostics")
        .into_iter()
        .filter(|diagnostic| {
            diagnostic.severity == plugin_host::Severity::Warning
                && diagnostic.message.contains("scrape job stopped")
        })
        .collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
}

/// R21.3: the twenty-failure stop is recorded as one error Diagnostic.
#[test]
fn the_failure_stop_is_recorded_once() {
    let (mut runtime, mut responses) = start("failing");
    let entries: Vec<Entry> = (0..25)
        .map(|index| entry(&format!("f{index}.txt")))
        .collect();
    open(&mut runtime, entries);
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(30),
    );
    let plugin = id(&runtime, "failing");
    let errors: Vec<_> = runtime
        .diagnostics(&plugin)
        .expect("diagnostics")
        .into_iter()
        .filter(|diagnostic| {
            diagnostic.severity == plugin_host::Severity::Error
                && diagnostic.message.contains("scrape job stopped")
        })
        .collect();
    assert_eq!(errors.len(), 1, "one stop error, not one per failure");
}

/// B7 / R19.1: a data change that arrives before the first ViewNode must not
/// put a Scrape batch on the worker. The batch used to be sent as soon as an
/// instance existed, racing the first Render.
#[test]
fn no_scrape_request_before_the_first_view_node_under_a_data_change() {
    let (mut runtime, mut responses) = start("scraper");
    open(&mut runtime, vec![entry("a.txt")]);
    let plugin = id(&runtime, "scraper");

    // Drive only to the View_Instance; do not observe the Init reply, so no
    // Render has been sent when the data change lands.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut chosen = false;
    while Instant::now() < deadline && !chosen {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewChosen(_) = event {
                    chosen = true;
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(chosen, "no view was chosen");

    runtime
        .apply_event(ChangeEvent::Created {
            entry: entry("b.txt"),
        })
        .expect("event");
    // Leave the replies unobserved: the first Render is never sent, so any
    // batch the Runtime put on the channel is handled before it.
    std::thread::sleep(Duration::from_millis(200));
    let stats = runtime.test_worker_stats(&plugin);
    let scrapes = stats.as_ref().map(|stats| stats.scrapes).unwrap_or(0);
    let before_render = stats
        .as_ref()
        .map(|stats| stats.scrape_before_render)
        .unwrap_or(false);
    assert_eq!(
        scrapes, 0,
        "B7: a Scrape batch reached the worker before the first ViewNode"
    );
    assert!(!before_render);

    // Driving normally still scrapes everything, after the render.
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    assert!(seen.rendered >= 1);
    assert_eq!(
        runtime.test_worker_stats(&plugin).expect("stats").run,
        2,
        "both entries scraped after the first frame"
    );
}

/// R20.9: fields settled while Data was withheld — the batch was in flight
/// when the cap landed — are stored and reach the restored Snapshot.
#[test]
fn fields_settled_while_withheld_reach_the_restored_snapshot() {
    use engine_fs_local::testing::FakePlatform;

    let mut builder = FakePlatform::builder().dir("root");
    builder = builder.file("root/a.txt", b"x").file("root/b.txt", b"y");
    let harness = Harness::delaying(builder.build(), Duration::from_millis(15));
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![fixture("slow")],
        fs: Some(harness.access.clone()),
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        test_data_entry_cap: Some(2),
        ..RuntimeConfig::default()
    });
    let location = harness.path("root");
    runtime.open_location(location.clone());
    let entries: Vec<Entry> = ["a.txt", "b.txt"]
        .into_iter()
        .map(|name| Entry {
            id: EntryId::new(name),
            path: harness.path(format!("root/{name}")),
            display_name: name.to_owned(),
            kind: EntryKind::File,
            size: Some(1),
            modified_at: Some(Timestamp::from_millis(1)),
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        })
        .collect();
    runtime
        .add_page(DirectoryPage {
            path: location,
            entries,
            next_cursor: None,
        })
        .expect("page");
    let plugin = id(&runtime, "slow");

    // Wait for the first frame, then let the batch start: each `run` spends
    // 15 ms blocked in fs.read.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut rendered = false;
    while Instant::now() < deadline && !rendered {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(_) = event {
                    rendered = true;
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(rendered, "no first frame");
    std::thread::sleep(Duration::from_millis(5));

    // The cap lands while the batch is in flight.
    let events = runtime
        .apply_event(ChangeEvent::Created {
            entry: Entry {
                id: EntryId::new("c.txt"),
                path: harness.path("root/c.txt"),
                display_name: "c.txt".to_owned(),
                kind: EntryKind::File,
                size: Some(1),
                modified_at: Some(Timestamp::from_millis(1)),
                created_at: None,
                accessed_at: None,
                readonly: false,
                hidden: false,
                symlink_target: None,
                details: Default::default(),
            },
        })
        .expect("over the cap");
    assert!(
        events
            .iter()
            .any(|event| matches!(event, LocationEvent::DataWithheld { .. }))
    );

    // The report settles while Data is withheld: the entries' tables were
    // released under the cap, so the settled fields live only in the
    // instance and the cache — they must survive into the restored
    // Snapshot (the review's item 18).
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    assert_eq!(runtime.test_worker_stats(&plugin).expect("stats").run, 2);

    // Shrink back under the cap: the restored Snapshot must carry the
    // withheld-settled fields (the review's item 18).
    let events = runtime
        .apply_event(ChangeEvent::Removed {
            id: EntryId::new("c.txt"),
            path: harness.path("root/c.txt"),
        })
        .expect("back under the cap");
    assert!(
        events
            .iter()
            .any(|event| matches!(event, LocationEvent::DataRestored { .. })),
        "{events:?}"
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(response) = responses.try_recv() {
            let _ = runtime.observe(&response);
        }
        if matches!(runtime.test_data(&plugin), Ok(TestValue::Table(_))) {
            break;
        }
        assert!(Instant::now() < deadline, "the snapshot never arrived");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        entry_field(&runtime, &plugin, "a.txt", "title"),
        Some(TestValue::String(b"a.txt".to_vec())),
        "the fields settled while withheld reached the restored Snapshot"
    );
    assert_eq!(
        entry_field(&runtime, &plugin, "b.txt", "title"),
        Some(TestValue::String(b"b.txt".to_vec()))
    );
}

/// Requirement 18: a broken `scrape` declaration skips only its View and
/// records one error per broken View, naming the View_Address and the first
/// failing key in `version`, `fields`, `wants`, `run` order.
#[test]
fn broken_scrape_declarations_skip_only_their_view() {
    let (mut runtime, mut responses) = start("bad-scrape");
    let plugin = id(&runtime, "bad-scrape");

    let diagnostics = runtime.diagnostics(&plugin).expect("diagnostics");
    let errors: Vec<&plugin_host::Diagnostic> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Error)
        .collect();
    assert_eq!(errors.len(), 4, "one error per broken view: {errors:?}");
    for (view, key) in [
        ("neg-version", "`version` must be a non-negative integer"),
        ("no-fields", "`fields` must declare 1 to 16 fields"),
        ("bad-type", "has an unknown type"),
        ("no-run", "`run` must be a function"),
    ] {
        assert!(
            errors
                .iter()
                .any(|diagnostic| diagnostic.message.contains(view)
                    && diagnostic.message.contains(key)),
            "{view} named {key:?}: {:?}",
            errors
                .iter()
                .map(|diagnostic| diagnostic.message.clone())
                .collect::<Vec<_>>()
        );
    }

    // Only the valid view is registered: drive the scoring round, then the
    // offered list holds exactly the surviving view.
    open(&mut runtime, vec![entry("a.txt")]);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut chosen = false;
    while Instant::now() < deadline && !chosen {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewChosen(choice) = &event
                    && choice.active.is_some()
                {
                    chosen = true;
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(chosen, "the surviving view was never chosen");
    let offered = runtime.offered_views().expect("views");
    let offered: Vec<String> = offered
        .iter()
        .map(|view| view.address.view().as_str().to_owned())
        .collect();
    assert_eq!(offered, vec!["fine".to_owned()], "{offered:?}");

    // The surviving view works end to end.
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    assert!(seen.rendered >= 1, "the surviving view renders");
    assert_eq!(runtime.test_worker_stats(&plugin).expect("stats").run, 1);
}

/// Requirement 3.2 and 3.3 end to end: a `run` that exceeds its budget is a
/// Scrape_Failure with a warning, and a `wants` that exceeds its budget is
/// treated as not wanted.
#[test]
fn wants_and_run_budget_breaches_are_scrape_failures() {
    let (mut runtime, mut responses) = start("budget");
    open(&mut runtime, vec![entry("a.txt")]);
    let run_budget = id(&runtime, "run-budget");
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    assert!(seen.rendered >= 1);
    assert_eq!(
        runtime.test_worker_stats(&run_budget).expect("stats").run,
        1
    );
    let warnings: Vec<String> = runtime
        .diagnostics(&run_budget)
        .expect("diagnostics")
        .into_iter()
        .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Warning)
        .map(|diagnostic| diagnostic.message)
        .collect();
    assert!(
        warnings
            .iter()
            .any(|message| message.contains("`run` exceeded its budget")),
        "{warnings:?}"
    );
    // The failed entry got no fields.
    assert!(seen.fields.is_empty(), "{:?}", seen.fields);

    // The wants-budget view: chosen by the Caller, its looping `wants` makes
    // every entry not wanted, and `run` is never called.
    let offered = runtime.offered_views().expect("views");
    let wants_view = offered
        .iter()
        .find(|view| view.address.plugin().as_str() == "wants-budget")
        .expect("the wants-budget view is offered");
    let address = wants_view.address.clone();
    runtime.choose_view(&address).expect("choose");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut rendered = false;
    while Instant::now() < deadline && !rendered {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(_) = event {
                    rendered = true;
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(rendered, "the wants-budget view never rendered");
    let wants_budget = id(&runtime, "wants-budget");
    // Wait for the warning itself, not only the call counter: the two are
    // written a few instructions apart, and polling the counter alone raced
    // the warning write under load (review nit on this test).
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut warnings: Vec<String>;
    loop {
        if let Ok(response) = responses.try_recv() {
            let _ = runtime.observe(&response);
        }
        warnings = runtime
            .diagnostics(&wants_budget)
            .expect("diagnostics")
            .into_iter()
            .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Warning)
            .map(|diagnostic| diagnostic.message)
            .collect();
        if warnings
            .iter()
            .any(|message| message.contains("`wants` failed, breached its budget"))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "`wants` never warned: {warnings:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        runtime.test_worker_stats(&wants_budget).expect("stats").run,
        0,
        "`run` was called after `wants` breached"
    );
}

/// R21.4: the `run` cap counts every Scrape_Job of the Location_Session. A
/// second View_Instance of the same session inherits the exhausted budget
/// and stops before its first `run`.
#[test]
fn the_run_limit_counts_the_whole_location_session() {
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![fixture("limit-session")],
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        test_scrape_run_limit: Some(2),
        ..RuntimeConfig::default()
    });
    open(&mut runtime, vec![entry("a.txt"), entry("b.txt")]);
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut stopped = None;
    while Instant::now() < deadline && stopped.is_none() {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ScrapeProgress { progress, .. } = event
                    && let Some(reason) = progress.stopped
                {
                    stopped = Some(reason);
                }
            }
        }
    }
    assert_eq!(stopped, Some(plugin_host::ScrapeStop::Limit));
    let alpha = id(&runtime, "alpha");
    assert_eq!(runtime.test_worker_stats(&alpha).expect("stats").run, 2);
    assert_eq!(
        scrape_stopped(&runtime, &alpha).as_deref(),
        Some("limit"),
        "data.scrape records the stop"
    );

    // Choosing the other view starts a second View_Instance of the same
    // Location_Session: its Scrape_Job must not run once.
    let offered = runtime.offered_views().expect("views");
    let beta_view = offered
        .iter()
        .find(|view| view.address.plugin().as_str() == "beta")
        .expect("the beta view is offered");
    let address = beta_view.address.clone();
    runtime.choose_view(&address).expect("choose");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut rendered = false;
    while Instant::now() < deadline && !rendered {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(_) = event {
                    rendered = true;
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(rendered, "the second view rendered");
    let beta = id(&runtime, "beta");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        runtime.test_worker_stats(&beta).expect("stats").run,
        0,
        "the session budget was spent by the first View_Instance"
    );
    assert_eq!(
        scrape_stopped(&runtime, &beta).as_deref(),
        Some("limit"),
        "data.scrape records the session stop for the second view"
    );
    let warnings: Vec<String> = runtime
        .diagnostics(&beta)
        .expect("diagnostics")
        .into_iter()
        .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Warning)
        .map(|diagnostic| diagnostic.message)
        .collect();
    assert!(
        warnings
            .iter()
            .any(|message| message.contains("scrape job stopped")),
        "the session stop was recorded once for the second view: {warnings:?}"
    );
}

#[test]
fn a_granted_scraper_reads_a_hidden_poster_and_a_revoke_stops_it() {
    let harness = Harness::fake(
        FakePlatform::builder()
            .dir("root")
            .dir("root/game")
            .file("root/game/.poster.png", b"png")
            .hidden("root/game/.poster.png")
            .build(),
    );
    let (mut runtime, mut responses) = start_with_fs("hidden-scraper", harness.access.clone());
    let plugin = id(&runtime, "hidden-scraper");
    open_folder(
        &harness,
        &mut runtime,
        folder_entry(&harness, "root/game", 1_000),
    );

    // No grant: include_hidden is refused, so the scraper returns nothing.
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    assert!(
        !last_fields(&seen).contains_key("hidden_name"),
        "a hidden entry needs the grant: {seen:?}"
    );

    let mut grants = GrantSet::new();
    grants.insert(
        plugin.clone(),
        Permission::HiddenEntries,
        Grant {
            source: GrantSource::User,
            granted_at_ms: 0,
        },
    );
    runtime.set_grants(grants);
    let updated = folder_entry(&harness, "root/game", 2_000);
    runtime
        .apply_event(ChangeEvent::Modified { entry: updated })
        .expect("modified event");
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    assert_eq!(
        last_fields(&seen).get("hidden_name"),
        Some(&TestValue::String(b".poster.png".to_vec())),
        "the granted scraper sees the hidden entry: {seen:?}"
    );
    assert!(
        !last_fields(&seen).contains_key("poster"),
        "a hidden file id is dropped while the toggle is off"
    );

    // Revoke: the cached fields go, and the next scrape has no poster.
    runtime.set_grants(GrantSet::new());
    runtime.discard_scrape_cache(&plugin);
    runtime.forget_hidden();
    let updated = folder_entry(&harness, "root/game", 3_000);
    runtime
        .apply_event(ChangeEvent::Modified { entry: updated })
        .expect("modified event");
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    assert!(
        !last_fields(&seen).contains_key("hidden_name"),
        "after the revoke the hidden entry is refused again: {seen:?}"
    );
}

fn folder_platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("root")
        .dir("root/game")
        .file("root/game/poster.png", b"png")
        .build()
}

#[test]
fn folder_rescrapes_when_its_modified_time_changes() {
    let harness = Harness::fake(folder_platform());
    let (mut runtime, mut responses) = start_with_fs("folder-scraper", harness.access.clone());
    open_folder(
        &harness,
        &mut runtime,
        folder_entry(&harness, "root/game", 1_000),
    );

    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    assert_eq!(
        last_fields(&seen).get("title"),
        Some(&TestValue::String(b"game:1000".to_vec())),
        "{seen:?}"
    );
    assert!(last_fields(&seen).contains_key("poster"));

    let updated = folder_entry(&harness, "root/game", 2_000);
    runtime
        .apply_event(ChangeEvent::Modified { entry: updated })
        .expect("modified event");
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    assert_eq!(
        last_fields(&seen).get("title"),
        Some(&TestValue::String(b"game:2000".to_vec())),
        "a new folder time is a new cache key and a rescrape"
    );
}

#[test]
fn a_cached_file_value_is_reissued_after_a_new_location_session() {
    let harness = Harness::fake(folder_platform());
    let (mut runtime, mut responses) = start_with_fs("folder-scraper", harness.access.clone());
    let plugin = id(&runtime, "folder-scraper");
    open_folder(
        &harness,
        &mut runtime,
        folder_entry(&harness, "root/game", 1_000),
    );

    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    let first = match last_fields(&seen).get("poster") {
        Some(TestValue::String(bytes)) => {
            SessionId::new(String::from_utf8_lossy(bytes).into_owned())
        }
        other => panic!("no poster: {other:?}"),
    };
    assert_eq!(
        runtime.resolve_id(&first).expect("first id").name,
        "poster.png"
    );
    let runs_before = runtime.test_worker_stats(&plugin).expect("stats").run;

    runtime.close_location();
    open_folder(
        &harness,
        &mut runtime,
        folder_entry(&harness, "root/game", 1_000),
    );
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    let second = match last_fields(&seen).get("poster") {
        Some(TestValue::String(bytes)) => {
            SessionId::new(String::from_utf8_lossy(bytes).into_owned())
        }
        other => panic!("no poster after the new session: {other:?}"),
    };
    assert_ne!(first, second, "the cache re-issues a current id");
    assert!(
        runtime.resolve_id(&first).is_none(),
        "the earlier session's id is gone"
    );
    assert_eq!(
        runtime.resolve_id(&second).expect("current id").name,
        "poster.png"
    );
    assert_eq!(
        runtime.test_worker_stats(&plugin).expect("stats").run,
        runs_before,
        "the second scrape was a cache hit"
    );
}

#[test]
fn a_removed_poster_makes_the_field_missing() {
    let harness = Harness::fake(folder_platform());
    let (mut runtime, mut responses) = start_with_fs("folder-scraper", harness.access.clone());
    open_folder(
        &harness,
        &mut runtime,
        folder_entry(&harness, "root/game", 1_000),
    );

    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    assert!(last_fields(&seen).contains_key("poster"));

    harness.apply(&FixtureChange::Remove {
        path: "root/game/poster.png".into(),
    });
    let updated = folder_entry(&harness, "root/game", 2_000);
    runtime
        .apply_event(ChangeEvent::Modified { entry: updated })
        .expect("modified event");
    let mut seen = Seen::default();
    pump(
        &mut runtime,
        &mut responses,
        &mut seen,
        Duration::from_secs(15),
    );
    assert!(
        !last_fields(&seen).contains_key("poster"),
        "the rescrape finds no poster: {seen:?}"
    );
    assert!(
        last_fields(&seen).contains_key("title"),
        "the other fields survive"
    );
}
