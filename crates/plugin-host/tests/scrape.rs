//! Scraper tests: first frame, progress, fields, rescraping and cancellation (R26.8).

mod support;

use support::Harness;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{
    ChangeEvent, DirectoryPage, Entry, EntryId, EntryKind, ProviderId, Timestamp, VfsPath,
};
use plugin_host::{LocationEvent, PluginId, Responses, Runtime, RuntimeConfig, TestValue};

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
}
