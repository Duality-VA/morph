//! Repro checks for the PR-13 review findings on MOR-21.
//!
//! Each test asserts the behaviour the spec requires: the render/data
//! wiring (Requirement 6.2), the `ui`/`action` constructor contracts
//! (Requirements 9, 15), the worker's stale-instance answers (R5.4, R6.8),
//! the Instance failure rules (Requirement 8) and the phase budgets
//! (Requirement 3). A failure of one of these tests confirms the
//! corresponding review finding.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{ChangeEvent, DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::{
    Action, ActionKey, ActionValue, LoadStatus, LocationEvent, Phase, PluginId, Reply, Responses,
    Runtime, RuntimeConfig, SkipReason, TestValue, ViewNode,
};

fn fixture(root: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/render")
        .join(root)
}

fn start(roots: &[PathBuf], cap: Option<usize>) -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: roots.to_vec(),
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        test_data_entry_cap: cap,
        ..RuntimeConfig::default()
    })
}

fn path(name: &str) -> VfsPath {
    VfsPath::new(
        ProviderId::new("fake"),
        std::env::temp_dir().join("morph-pr13").join(name),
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

fn open(runtime: &mut Runtime, names: &[&str]) {
    let location = path("root");
    runtime.open_location(location.clone());
    runtime
        .add_page(DirectoryPage {
            path: location,
            entries: names.iter().map(|name| entry(name)).collect(),
            next_cursor: None,
        })
        .expect("page");
}

fn id(runtime: &Runtime, plugin: &str) -> PluginId {
    runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == plugin)
        .expect("known plugin")
        .id
}

#[derive(Default, Debug)]
struct Observed {
    rendered: Vec<(plugin_host::ViewInstanceId, plugin_host::Seq)>,
    node: Option<ViewNode>,
    failed: Vec<(plugin_host::ViewInstanceId, Phase, String)>,
    withheld: usize,
    restored: usize,
    chosen: bool,
}

fn drive(runtime: &mut Runtime, responses: &mut Responses, timeout: Duration) -> Observed {
    let deadline = Instant::now() + timeout;
    let mut observed = Observed::default();
    while Instant::now() < deadline {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                match event {
                    LocationEvent::ViewChosen(_) => observed.chosen = true,
                    LocationEvent::Rendered(view) => {
                        observed.node.get_or_insert(view.node);
                        observed.rendered.push((view.instance, view.render_id));
                    }
                    LocationEvent::ViewFailed(view) => {
                        observed
                            .failed
                            .push((view.instance, view.phase, view.reason));
                    }
                    LocationEvent::DataWithheld { .. } => observed.withheld += 1,
                    LocationEvent::DataRestored { .. } => observed.restored += 1,
                    _ => {}
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
        if observed.chosen && !observed.rendered.is_empty() {
            break;
        }
    }
    observed
}

/// B1: a watch event applied is a Data change, so the view re-renders
/// without the Caller doing anything else (Requirement 6.2).
#[test]
fn a_data_change_schedules_a_render() {
    let (mut runtime, mut responses) = start(&[fixture("basic")], None);
    open(&mut runtime, &["a.txt"]);
    let first = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    assert_eq!(first.rendered.len(), 1, "{:?}", first.failed);

    runtime
        .apply_event(ChangeEvent::Created {
            entry: entry("b.txt"),
        })
        .expect("event");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut second = None;
    while Instant::now() < deadline && second.is_none() {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(view) = event
                    && view.render_id > first.rendered[0].1
                {
                    second = Some(view.render_id);
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(second.is_some(), "the data change never re-rendered");
}

/// B1: a filter change is a Data change too (Requirement 6.2), and the
/// `set_filters` call must not lose the events the change produced.
#[test]
fn a_filter_change_schedules_a_render() {
    let (mut runtime, mut responses) = start(&[fixture("basic")], None);
    open(&mut runtime, &["a.txt"]);
    let first = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    assert_eq!(first.rendered.len(), 1);

    runtime
        .set_filters(plugin_host::Filters {
            show_hidden: false,
            name: "a".to_owned(),
        })
        .expect("filters");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut second = None;
    while Instant::now() < deadline && second.is_none() {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(view) = event
                    && view.render_id > first.rendered[0].1
                {
                    second = Some(view.render_id);
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(second.is_some(), "the filter change never re-rendered");
}

/// B2: `ui.spacer` copies a table argument, `grow` included (R9.2), and
/// `ui.divider` accepts a table without raising (R9.3, R9.8).
#[test]
fn spacer_grows_and_divider_accepts_a_table() {
    let (mut runtime, mut responses) = start(&[fixture("probes")], None);
    open(&mut runtime, &["a.txt"]);
    let observed = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    assert_eq!(observed.rendered.len(), 1, "{:?}", observed.failed);
    let Some(node) = observed.node else {
        panic!("no ViewNode");
    };
    let ViewNode::Column(layout) = &node else {
        panic!("not a column: {node:?}");
    };
    assert!(
        matches!(layout.children[0], ViewNode::Spacer { grow: true }),
        "ui.spacer({{ grow = true }}) kept its grow: {:?}",
        layout.children[0]
    );
    assert!(matches!(layout.children[1], ViewNode::Divider));
}

/// B2 helper: unused when the node comes back from `drive`.
#[allow(dead_code)]
fn rendered_node(runtime: &mut Runtime, responses: &mut Responses, timeout: Duration) -> ViewNode {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(view) = event {
                    return view.node;
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    panic!("no ViewNode before the deadline");
}

/// R4.1: reading an unknown key and assigning any key, new or existing, of a
/// locked namespace raises. Assigning an existing key used to bypass
/// `__newindex` on a plain table.
#[test]
fn locked_namespaces_refuse_every_assignment() {
    let (runtime, _responses) = start(&[fixture("probes")], None);
    let plugin = id(&runtime, "probes");
    for (probe, needle) in [
        ("probe_assign_existing", "ui.text cannot be assigned"),
        ("probe_assign_new", "ui.image cannot be assigned"),
        ("probe_read_missing", "ui.missing is not defined"),
        ("probe_assign_fmt", "fmt.date cannot be assigned"),
        ("probe_assign_log", "log.extra cannot be assigned"),
        ("probe_assign_host", "host.platform cannot be assigned"),
        ("probe_assign_fs", "fs.extra cannot be assigned"),
    ] {
        let error = runtime
            .test_call(&plugin, Phase::Render, probe)
            .expect_err(&format!("{probe} raised"));
        let message = error.to_string();
        assert!(message.contains(needle), "{probe}: {message}");
    }
}

/// B3 / R15.4: `action.select` checks its keys by collecting them, never by
/// walking a plugin-chosen index range, so a huge key costs one entry.
#[test]
fn action_select_keys_are_checked_without_walking_the_range() {
    let (runtime, _responses) = start(&[fixture("probes")], None);
    let plugin = id(&runtime, "probes");

    let started = Instant::now();
    let error = runtime
        .test_call(&plugin, Phase::Render, "probe_select_huge")
        .expect_err("a huge key must raise");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the check walked the index range"
    );
    let message = error.to_string();
    assert!(
        message.contains("1000000000"),
        "the offending key is named: {message}"
    );
    assert!(
        message.contains("action.select"),
        "the function is named: {message}"
    );

    for (probe, needle) in [
        ("probe_select_gap", "found key 3"),
        ("probe_select_nonstring", "must be a string"),
    ] {
        let error = runtime
            .test_call(&plugin, Phase::Render, probe)
            .expect_err(probe);
        assert!(error.to_string().contains(needle), "{probe}: {error}");
    }

    for probe in ["probe_select_ok", "probe_select_empty"] {
        let value = runtime
            .test_call(&plugin, Phase::Render, probe)
            .unwrap_or_else(|error| panic!("{probe}: {error}"));
        let TestValue::Table(pairs) = &value else {
            panic!("{probe} returned {value:?}");
        };
        assert!(
            pairs
                .iter()
                .any(|(key, _)| matches!(key, TestValue::String(text) if text == b"type")),
            "{probe} built a host.select table: {value:?}"
        );
    }
}

/// B8 / R5.4: a reload that shrinks the view list leaves no stale
/// `WorkerInstance`; a late Scrape for the pre-reload View_Instance is
/// answered cancelled instead of indexing the new view list.
#[test]
fn a_late_scrape_for_a_reloaded_instance_is_answered_cancelled() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path().join("reload-shrink");
    std::fs::create_dir_all(&dir).expect("plugin dir");
    let two_views = r#"
return {
    views = {
        {
            id = "low",
            title = "Low",
            matches = function(ctx) return 1 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "low" }) end,
        },
        {
            id = "high",
            title = "High",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "high" }) end,
        },
    },
}
"#;
    let one_view = r#"
return {
    views = {
        {
            id = "low",
            title = "Low",
            matches = function(ctx) return 1 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "low" }) end,
        },
    },
}
"#;
    std::fs::write(dir.join("plugin.toml"), "id = \"reload-shrink\"\nname = \"reload-shrink\"\nversion = \"0.1.0\"\napi_version = \"1\"\nentry = \"init.lua\"\n").expect("manifest");
    std::fs::write(dir.join("init.lua"), two_views).expect("entry");

    let root = temp.path().to_path_buf();
    let (mut runtime, mut responses) = start(&[root], None);
    open(&mut runtime, &["a.txt"]);
    let observed = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    assert_eq!(observed.rendered.len(), 1, "{:?}", observed.failed);
    let old_instance = observed.rendered[0].0;
    let plugin = id(&runtime, "reload-shrink");

    // Reload with a smaller view list, but do not feed the reply to the
    // Runtime yet, so the old View_Instance is still live on the Runtime side
    // while the Worker has already reloaded.
    std::fs::write(dir.join("init.lua"), one_view).expect("rewrite the entry");
    let reload = runtime.reload(&plugin).expect("reload");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut held = Vec::new();
    let mut reloaded = false;
    while Instant::now() < deadline && !reloaded {
        if let Ok(response) = responses.try_recv() {
            if response.plugin == plugin && response.seq == reload {
                assert!(matches!(response.result, Ok(Reply::Reloaded)));
                // Hold the reply: observing it would start the rescore, and
                // the probe must reach the Worker first.
                held.push(response);
                reloaded = true;
            } else {
                held.push(response);
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(reloaded, "the reload never answered");

    // The probe: a Scrape for the pre-reload View_Instance. A stale
    // WorkerInstance would index the new, shorter view list and panic; the
    // answer must be a silent cancellation.
    let probe = runtime
        .send(
            &plugin,
            plugin_host::Request::Scrape(plugin_host::ScrapeBatch::probe(old_instance, "x")),
        )
        .expect("send the probe");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut probe_answer = None;
    while Instant::now() < deadline && probe_answer.is_none() {
        if let Ok(response) = responses.try_recv() {
            if response.plugin == plugin && response.seq == probe {
                probe_answer = Some(response.result);
            } else {
                held.push(response);
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(probe_answer.is_some(), "the probe was never answered");
    let answer = probe_answer.expect("the probe answer");
    assert!(
        matches!(
            answer,
            Ok(Reply::Skipped {
                reason: SkipReason::Cancelled
            })
        ),
        "the stale instance was not answered cancelled: {answer:?}"
    );

    // The reload stays healthy: feeding the held replies back re-chooses a
    // view and renders again.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut rendered_again = false;
    while Instant::now() < deadline && !rendered_again {
        let response = held.pop().or_else(|| responses.try_recv().ok());
        if let Some(response) = response {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(_) = event {
                    rendered_again = true;
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(rendered_again, "the reloaded plugin never rendered");
    assert_eq!(
        runtime
            .plugins()
            .into_iter()
            .find(|info| info.id == plugin)
            .map(|info| info.status),
        Some(LoadStatus::Loaded)
    );
}

/// Requirement 3.1 end to end: an `init` that never returns fails its
/// View_Instance with the Init phase, one error Diagnostic, and the Plugin
/// stays loaded.
#[test]
fn an_init_budget_breach_fails_the_instance() {
    let (mut runtime, mut responses) = start(&[fixture("init-loops")], None);
    open(&mut runtime, &["a.txt"]);
    let observed = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    assert_eq!(observed.failed.len(), 1, "{observed:?}");
    assert_eq!(observed.failed[0].1, Phase::Init);
    assert!(
        observed.rendered.is_empty(),
        "no ViewNode for a failed init"
    );

    let plugin = id(&runtime, "init-loops");
    assert_eq!(
        runtime
            .plugins()
            .into_iter()
            .find(|info| info.id == plugin)
            .map(|info| info.status),
        Some(LoadStatus::Loaded)
    );
    let errors = runtime
        .diagnostics(&plugin)
        .expect("diagnostics")
        .into_iter()
        .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Error)
        .count();
    assert_eq!(errors, 1, "exactly one error Diagnostic (R8.2)");
}

/// R8.3: an action for a Failed_Instance is refused with
/// `RuntimeError::Protocol` instead of an outcome.
#[test]
fn a_failed_instance_refuses_actions_with_an_error() {
    let (mut runtime, mut responses) = start(&[fixture("update-loops")], None);
    open(&mut runtime, &["a.txt"]);
    let observed = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    assert_eq!(observed.rendered.len(), 1, "{:?}", observed.failed);
    let (instance, render_id) = observed.rendered[0];

    // The delivered update never returns, so its budget breach fails the
    // View_Instance (Requirement 8.1).
    let mut fields = BTreeMap::new();
    fields.insert(
        ActionKey::Name("type".to_owned()),
        ActionValue::String("notes.open".to_owned()),
    );
    let action = Action::new(fields).expect("action");
    runtime
        .deliver_action(instance, render_id, action.clone())
        .expect("the first delivery is queued");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut failed = false;
    while Instant::now() < deadline && !failed {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewFailed(_) = event {
                    failed = true;
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(failed, "the looping update never failed the instance");

    let error = runtime
        .deliver_action(instance, render_id, action)
        .expect_err("a failed instance refuses the action");
    assert!(
        matches!(error, plugin_host::RuntimeError::Protocol { .. }),
        "{error}"
    );
}
