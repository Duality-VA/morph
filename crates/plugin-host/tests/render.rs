//! Rendering tests: init, render, update, failures and pacing (R26.4).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::{
    Action, ActionKey, ActionOutcome, ActionValue, LoadStatus, LocationEvent, PluginId, Request,
    Responses, Runtime, RuntimeConfig, ScrapeBatch, Seq, ViewInstanceId, ViewNode,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/render")
        .join(name)
}

fn start(roots: &[&str]) -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: roots.iter().map(|root| fixture(root)).collect(),
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    })
}

fn path(name: &str) -> VfsPath {
    VfsPath::new(
        ProviderId::new("fake"),
        std::env::temp_dir().join("morph-render").join(name),
    )
    .expect("absolute")
}

fn entry(name: &str) -> Entry {
    Entry {
        id: EntryId::new(name),
        path: path(name),
        display_name: name.to_owned(),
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
}

fn id(runtime: &Runtime, plugin: &str) -> PluginId {
    runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == plugin)
        .expect("known plugin")
        .id
}

/// Opens one location with one entry.
fn open(runtime: &mut Runtime) {
    let location = path("root");
    runtime.open_location(location.clone());
    runtime
        .add_page(DirectoryPage {
            path: location,
            entries: vec![entry("a.txt")],
            next_cursor: None,
        })
        .expect("page");
}

#[derive(Debug)]
struct Observed {
    rendered: Vec<(ViewInstanceId, Seq, ViewNode)>,
    failed: Vec<(ViewInstanceId, plugin_host::Phase, String)>,
    chosen: bool,
}

fn drive(runtime: &mut Runtime, responses: &mut Responses, timeout: Duration) -> Observed {
    let deadline = Instant::now() + timeout;
    let mut observed = Observed {
        rendered: Vec::new(),
        failed: Vec::new(),
        chosen: false,
    };
    while Instant::now() < deadline {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                match event {
                    LocationEvent::ViewChosen(_) => observed.chosen = true,
                    LocationEvent::Rendered(view) => {
                        observed
                            .rendered
                            .push((view.instance, view.render_id, view.node));
                    }
                    LocationEvent::ViewFailed(failed) => {
                        observed
                            .failed
                            .push((failed.instance, failed.phase, failed.reason));
                    }
                    _ => {}
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
        if observed.chosen && (!observed.rendered.is_empty() || !observed.failed.is_empty()) {
            break;
        }
    }
    observed
}

#[test]
fn init_then_render_reports_a_view_node() {
    let (mut runtime, mut responses) = start(&["basic"]);
    open(&mut runtime);
    let observed = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    assert!(observed.chosen, "a view was chosen");
    assert_eq!(observed.rendered.len(), 1, "{:?}", observed.failed);
    let (instance, render_id, node) = &observed.rendered[0];
    assert!(instance.get() > 0);
    assert!(render_id.get() > 0);
    assert!(matches!(node, ViewNode::Column(_)), "{node:?}");
}

#[test]
fn a_custom_action_reaches_update_with_the_current_data() {
    let (mut runtime, mut responses) = start(&["basic"]);
    open(&mut runtime);
    let plugin = id(&runtime, "basic");
    let observed = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id, _) = observed.rendered[0].clone();

    let mut fields = BTreeMap::new();
    fields.insert(
        ActionKey::Name("type".to_owned()),
        ActionValue::String("notes.open".to_owned()),
    );
    let action = Action::new(fields).expect("action");
    let delivery = runtime
        .deliver_action(instance, render_id, action)
        .expect("delivery");
    assert_eq!(delivery.outcome, ActionOutcome::QueuedForUpdate);

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut saw_second = false;
    while Instant::now() < deadline && !saw_second {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(view) = event
                    && view.instance == instance
                    && view.render_id > render_id
                {
                    saw_second = true;
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(saw_second, "update caused another render");
    assert_eq!(
        runtime
            .plugins()
            .into_iter()
            .find(|info| info.id == plugin)
            .map(|info| info.status),
        Some(LoadStatus::Loaded)
    );
}

#[test]
fn render_failures_leave_the_plugin_loaded_and_the_host_answering() {
    for (fixture_name, phase) in [
        ("raises", plugin_host::Phase::Render),
        ("loops", plugin_host::Phase::Render),
        ("memory", plugin_host::Phase::Render),
    ] {
        let (mut runtime, mut responses) = start(&[fixture_name]);
        open(&mut runtime);
        let observed = drive(&mut runtime, &mut responses, Duration::from_secs(10));
        assert_eq!(observed.failed.len(), 1, "{fixture_name}: {observed:?}");
        let (_, failed_phase, reason) = &observed.failed[0];
        assert_eq!(*failed_phase, phase, "{fixture_name}");
        assert!(!reason.contains('\n'), "{fixture_name}: {reason}");

        let plugin = id(&runtime, fixture_name);
        let status = runtime
            .plugins()
            .into_iter()
            .find(|info| info.id == plugin)
            .map(|info| info.status);
        assert_eq!(
            status,
            Some(LoadStatus::Loaded),
            "{fixture_name} stays loaded"
        );
        let diagnostics = runtime.diagnostics(&plugin).expect("diagnostics");
        assert_eq!(
            diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Error)
                .count(),
            1,
            "{fixture_name}: {diagnostics:?}"
        );
    }
}

#[test]
fn a_looping_update_fails_its_instance() {
    let (mut runtime, mut responses) = start(&["update-loops"]);
    open(&mut runtime);
    let observed = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id, _) = observed.rendered[0].clone();

    let mut fields = BTreeMap::new();
    fields.insert(
        ActionKey::Name("type".to_owned()),
        ActionValue::String("notes.open".to_owned()),
    );
    let action = Action::new(fields).expect("action");
    runtime
        .deliver_action(instance, render_id, action)
        .expect("delivery");

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut failed = None;
    while Instant::now() < deadline && failed.is_none() {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewFailed(view) = event {
                    failed = Some(view);
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let failed = failed.expect("the instance failed");
    assert_eq!(failed.phase, plugin_host::Phase::Update);
}

#[test]
fn the_host_answers_a_matches_request_after_a_failure() {
    let (mut runtime, mut responses) = start(&["raises", "second"]);
    open(&mut runtime);
    let observed = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    assert_eq!(observed.failed.len(), 1);

    // A second Location drives a fresh Matches round; the failed instance must
    // not stop the Runtime answering it.
    runtime.close_location();
    open(&mut runtime);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut rendered = false;
    while Instant::now() < deadline && !rendered {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewChosen(_) = event {
                    rendered = true;
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(rendered, "the host answers within 5 seconds");
}

#[test]
fn a_failed_reload_ends_the_view_instance() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path().join("plugins");
    std::fs::create_dir_all(root.join("basic")).expect("plugin dir");
    for file in ["plugin.toml", "init.lua"] {
        std::fs::copy(
            fixture("basic").join("basic").join(file),
            root.join("basic").join(file),
        )
        .expect("copy fixture");
    }
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![root.clone()],
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    });
    open(&mut runtime);
    let observed = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id, _) = observed.rendered[0].clone();
    let plugin = id(&runtime, "basic");

    std::fs::write(root.join("basic/init.lua"), "this is not lua").expect("break the entry");
    let reload = runtime.reload(&plugin).expect("reload");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut failed = false;
    while Instant::now() < deadline && !failed {
        if let Ok(response) = responses.try_recv()
            && response.plugin == plugin
            && response.seq == reload
        {
            let _ = runtime.observe(&response);
            assert!(matches!(
                response.result,
                Err(plugin_host::RuntimeError::Load { .. })
            ));
            failed = true;
        }
    }
    assert!(failed, "the reload failed");

    let mut fields = BTreeMap::new();
    fields.insert(
        ActionKey::Name("type".to_owned()),
        ActionValue::String("notes.open".to_owned()),
    );
    let delivery = runtime
        .deliver_action(instance, render_id, Action::new(fields).expect("action"))
        .expect("delivery");
    assert_eq!(
        delivery.outcome,
        ActionOutcome::Dropped(plugin_host::DropReason::Stale),
        "the failed reload ended the View_Instance"
    );
}

#[test]
fn the_worker_rejects_a_scrape_for_an_ended_instance_without_lua() {
    let (mut runtime, mut responses) = start(&["basic"]);
    open(&mut runtime);
    let observed = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, _, _) = observed.rendered[0].clone();
    let plugin = id(&runtime, "basic");
    let seq = runtime
        .send(&plugin, Request::Scrape(ScrapeBatch::empty()))
        .expect("send");
    let response = loop {
        if let Ok(response) = responses.try_recv()
            && response.plugin == plugin
            && response.seq == seq
        {
            break response;
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    assert!(matches!(
        response.result,
        Err(plugin_host::RuntimeError::Protocol { .. })
    ));
    let _ = instance;
}

/// R6.5 end to end with the real spacing: a change that arrives while the
/// previous Render is recent is parked by the Worker, and the two `render`
/// starts stay at least 100 ms apart. Every other test sets the spacing to
/// zero, so this is the only place the parking runs.
#[test]
fn the_worker_parks_a_render_until_the_spacing_passes() {
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![fixture("basic")],
        test_hooks: true,
        // No spacing override: the real 100 ms.
        ..RuntimeConfig::default()
    });
    open(&mut runtime);
    let observed = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    assert_eq!(observed.rendered.len(), 1, "{:?}", observed.failed);
    let plugin = id(&runtime, "basic");

    // A data change right after the first render: the Worker parks the
    // second Render until the spacing passes.
    runtime
        .apply_event(engine_core::ChangeEvent::Created {
            entry: entry("b.txt"),
        })
        .expect("event");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut second_rendered = false;
    while Instant::now() < deadline && !second_rendered {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(_) = event {
                    second_rendered = true;
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(second_rendered, "the parked render never ran");
    let starts = runtime
        .test_worker_stats(&plugin)
        .expect("stats")
        .render_starts;
    assert_eq!(starts.len(), 2, "two render starts");
    let gap = starts[1]
        .checked_duration_since(starts[0])
        .expect("ordered starts");
    assert!(
        gap >= Duration::from_millis(95),
        "the renders started {gap:?} apart, under the spacing"
    );
}
