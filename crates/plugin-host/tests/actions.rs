//! Action delivery tests (Requirement 16, R26.5).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::{
    Action, ActionKey, ActionOutcome, ActionValue, DropReason, LocationEvent, Responses, Runtime,
    RuntimeConfig, SessionId, TestValue, ViewInstanceId,
};
use view_model::action::SessionId as ViewSessionId;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/render/basic")
}

fn host_fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/actions/host-actions")
}

fn start_host() -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![host_fixture()],
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    })
}

fn start() -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![fixture()],
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    })
}

fn path(name: &str) -> VfsPath {
    VfsPath::new(
        ProviderId::new("fake"),
        std::env::temp_dir().join("morph-actions").join(name),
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

fn pump(runtime: &mut Runtime, responses: &mut Responses, timeout: Duration) -> Vec<LocationEvent> {
    let deadline = Instant::now() + timeout;
    let mut events = Vec::new();
    while Instant::now() < deadline {
        if let Ok(response) = responses.try_recv() {
            events.extend(runtime.observe(&response));
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
        if events
            .iter()
            .any(|event| matches!(event, LocationEvent::Rendered(_)))
        {
            break;
        }
    }
    events
}

fn first_rendered(events: &[LocationEvent]) -> (ViewInstanceId, plugin_host::Seq) {
    events
        .iter()
        .find_map(|event| match event {
            LocationEvent::Rendered(view) => Some((view.instance, view.render_id)),
            _ => None,
        })
        .expect("a rendered view")
}

fn entry_ids(runtime: &Runtime) -> Vec<SessionId> {
    let plugin = runtime.plugins()[0].id.clone();
    let data = runtime.test_data(&plugin).expect("data");
    let TestValue::Table(pairs) = data else {
        panic!("not a table");
    };
    let entries = pairs
        .iter()
        .find_map(|(key, value)| match key {
            TestValue::String(key) if key == b"entries" => Some(value),
            _ => None,
        })
        .expect("entries");
    let TestValue::Table(entries) = entries else {
        panic!("not a table");
    };
    entries
        .iter()
        .filter_map(|(_, entry)| {
            let TestValue::Table(fields) = entry else {
                return None;
            };
            fields.iter().find_map(|(key, value)| match (key, value) {
                (TestValue::String(key), TestValue::String(value)) if key == b"id" => {
                    Some(SessionId::new(String::from_utf8_lossy(value).into_owned()))
                }
                _ => None,
            })
        })
        .collect()
}

fn custom(action_type: &str) -> Action {
    let mut fields = BTreeMap::new();
    fields.insert(
        ActionKey::Name("type".to_owned()),
        ActionValue::String(action_type.to_owned()),
    );
    Action::new(fields).expect("action")
}

fn padded(size: usize) -> Action {
    let mut fields = BTreeMap::new();
    fields.insert(
        ActionKey::Name("type".to_owned()),
        ActionValue::String("x".to_owned()),
    );
    // type key (4) + "x" (1) + "pad" key (3) = 8 bytes of overhead.
    fields.insert(
        ActionKey::Name("pad".to_owned()),
        ActionValue::String("x".repeat(size - 8)),
    );
    Action::new(fields).expect("action")
}

fn host_action(action_type: &str, pairs: &[(&str, &str)]) -> Action {
    let mut fields = BTreeMap::new();
    fields.insert(
        ActionKey::Name("type".to_owned()),
        ActionValue::String(action_type.to_owned()),
    );
    for (key, value) in pairs {
        fields.insert(
            ActionKey::Name((*key).to_owned()),
            ActionValue::String((*value).to_owned()),
        );
    }
    Action::new(fields).expect("action")
}

fn button_actions(node: &view_model::node::ViewNode, out: &mut Vec<String>) {
    use view_model::node::ViewNode;
    match node {
        ViewNode::Button {
            on_press: Some(action),
            ..
        } => {
            out.push(format!("{}:{:?}", action.action_type(), action.route()));
        }
        ViewNode::Column(layout) | ViewNode::Row(layout) => {
            for child in &layout.children {
                button_actions(child, out);
            }
        }
        ViewNode::Container { child, .. } | ViewNode::Scrollable { child, .. } => {
            button_actions(child, out);
        }
        _ => {}
    }
}

#[test]
fn only_host_actions_issued_in_the_same_render_are_kept() {
    let (mut runtime, mut responses) = start_host();
    open(&mut runtime, &["e1"]);
    let events = pump(&mut runtime, &mut responses, Duration::from_secs(10));
    let rendered = events
        .iter()
        .find_map(|event| match event {
            LocationEvent::Rendered(view) => Some(view),
            _ => None,
        })
        .expect("a rendered view");
    let mut actions = Vec::new();
    button_actions(&rendered.node, &mut actions);
    assert!(
        actions
            .iter()
            .any(|action| action.starts_with("host.open_uri")),
        "the same-render URI action was dropped: {actions:?}"
    );
    assert!(
        actions
            .iter()
            .any(|action| action.starts_with("host.open_with")),
        "the same-render Open_With action was dropped: {actions:?}"
    );
    assert_eq!(
        actions
            .iter()
            .filter(|action| action.starts_with("host.open_uri")
                || action.starts_with("host.open_with"))
            .count(),
        2,
        "a hand-built or stale host action was kept: {actions:?}"
    );

    let plugin = runtime.plugins()[0].id.clone();
    let diagnostics = runtime.diagnostics(&plugin).expect("diagnostics");
    assert!(
        diagnostics.iter().any(|diagnostic| diagnostic
            .message
            .contains("host.open_uri must come from action.open_uri in the same render")),
        "{diagnostics:?}"
    );
    assert!(
        diagnostics.iter().any(|diagnostic| diagnostic
            .message
            .contains("host.open_with must come from action.open_with in the same render")),
        "{diagnostics:?}"
    );
}

#[test]
fn a_pressed_uri_action_reaches_the_caller() {
    let (mut runtime, mut responses) = start_host();
    open(&mut runtime, &["e1"]);
    let events = pump(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id) = first_rendered(&events);
    let delivery = runtime
        .deliver_action(
            instance,
            render_id,
            host_action("host.open_uri", &[("uri", "https://example.org/x")]),
        )
        .expect("delivery");
    assert_eq!(delivery.outcome, ActionOutcome::Host);
    let uri = delivery
        .events
        .iter()
        .find_map(|event| match event {
            LocationEvent::OpenUriRequested { uri, .. } => Some(uri.clone()),
            _ => None,
        })
        .expect("a URI request");
    assert_eq!(uri, "https://example.org/x");
}

#[test]
fn a_pressed_open_with_action_names_the_entry_and_role() {
    let (mut runtime, mut responses) = start_host();
    open(&mut runtime, &["e1"]);
    let events = pump(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id) = first_rendered(&events);
    let id = entry_ids(&runtime).remove(0);
    let delivery = runtime
        .deliver_action(
            instance,
            render_id,
            host_action("host.open_with", &[("id", id.as_str()), ("role", "editor")]),
        )
        .expect("delivery");
    assert_eq!(delivery.outcome, ActionOutcome::Host);
    let (requested, role) = delivery
        .events
        .iter()
        .find_map(|event| match event {
            LocationEvent::OpenWithRequested { id, role, .. } => Some((id.clone(), *role)),
            _ => None,
        })
        .expect("an Open_With request");
    assert_eq!(requested, id);
    assert_eq!(role, view_model::action::Role::Editor);
}

#[test]
fn an_open_with_for_an_unknown_entry_is_dropped() {
    let (mut runtime, mut responses) = start_host();
    open(&mut runtime, &["e1"]);
    let events = pump(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id) = first_rendered(&events);
    let delivery = runtime
        .deliver_action(
            instance,
            render_id,
            host_action(
                "host.open_with",
                &[("id", "never-issued"), ("role", "editor")],
            ),
        )
        .expect("delivery");
    assert_eq!(
        delivery.outcome,
        ActionOutcome::Dropped(DropReason::UnknownEntry)
    );
    assert!(delivery.events.is_empty());
}

#[test]
fn host_open_reaches_the_caller_and_sends_no_update() {
    let (mut runtime, mut responses) = start();
    open(&mut runtime, &["a.txt"]);
    let events = pump(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id) = first_rendered(&events);
    let ids = entry_ids(&runtime);
    let delivery = runtime
        .deliver_action(
            instance,
            render_id,
            Action::open(ViewSessionId::new(ids[0].as_str())),
        )
        .expect("delivery");
    assert_eq!(delivery.outcome, ActionOutcome::Host);
    let opened = delivery
        .events
        .iter()
        .find_map(|event| match event {
            LocationEvent::OpenRequested { id, .. } => Some(id.clone()),
            _ => None,
        })
        .expect("open request");
    assert_eq!(opened, ids[0]);

    let plugin = runtime.plugins()[0].id.clone();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(runtime.test_worker_stats(&plugin).expect("stats").update, 0);
}

#[test]
fn host_select_reports_the_kept_selection_and_unknown_ids_are_dropped() {
    let (mut runtime, mut responses) = start();
    open(&mut runtime, &["a.txt", "b.txt"]);
    let events = pump(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id) = first_rendered(&events);
    let ids = entry_ids(&runtime);
    let action = Action::select([
        ViewSessionId::new(ids[0].as_str()),
        ViewSessionId::new("never-issued"),
    ]);
    let delivery = runtime
        .deliver_action(instance, render_id, action)
        .expect("delivery");
    assert_eq!(delivery.outcome, ActionOutcome::Host);
    let selection = delivery
        .events
        .iter()
        .find_map(|event| match event {
            LocationEvent::SelectionChanged { ids, .. } => Some(ids.clone()),
            _ => None,
        })
        .expect("selection");
    assert_eq!(selection, vec![ids[0].clone()]);
}

#[test]
fn a_custom_action_reaches_update_with_the_current_data() {
    let (mut runtime, mut responses) = start();
    open(&mut runtime, &["a.txt"]);
    let events = pump(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id) = first_rendered(&events);
    let delivery = runtime
        .deliver_action(instance, render_id, custom("notes.open"))
        .expect("delivery");
    assert_eq!(delivery.outcome, ActionOutcome::QueuedForUpdate);

    let plugin = runtime.plugins()[0].id.clone();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if runtime.test_worker_stats(&plugin).expect("stats").update == 1 {
            return;
        }
        let _ = pump(&mut runtime, &mut responses, Duration::from_millis(20));
    }
    panic!("update never ran");
}

#[test]
fn a_stale_instance_or_render_id_is_dropped_without_a_diagnostic() {
    let (mut runtime, mut responses) = start();
    open(&mut runtime, &["a.txt"]);
    let events = pump(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id) = first_rendered(&events);
    let plugin = runtime.plugins()[0].id.clone();
    let before = runtime.diagnostics(&plugin).expect("diagnostics").len();

    runtime
        .deliver_action(instance, render_id, custom("notes.open"))
        .expect("first delivery");
    // Wait for the second ViewNode, then use the old Render_Id.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut second = None;
    while Instant::now() < deadline && second.is_none() {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(view) = event {
                    second = Some(view.render_id);
                }
            }
        }
    }
    let second = second.expect("second render");
    let delivery = runtime
        .deliver_action(instance, render_id, custom("notes.open"))
        .expect("stale delivery");
    assert_eq!(delivery.outcome, ActionOutcome::Dropped(DropReason::Stale));
    assert!(second > render_id);

    runtime.close_location();
    let delivery = runtime
        .deliver_action(instance, second, custom("notes.open"))
        .expect("ended instance");
    assert_eq!(delivery.outcome, ActionOutcome::Dropped(DropReason::Stale));
    assert_eq!(
        runtime.diagnostics(&plugin).expect("diagnostics").len(),
        before,
        "no diagnostic for a stale action"
    );
}

#[test]
fn the_size_limit_is_exact() {
    let (mut runtime, mut responses) = start();
    open(&mut runtime, &["a.txt"]);
    let events = pump(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id) = first_rendered(&events);

    let accepted = runtime
        .deliver_action(instance, render_id, padded(4_096))
        .expect("delivery");
    assert_eq!(accepted.outcome, ActionOutcome::QueuedForUpdate);

    // A second action uses the same Render_Id; the first did not change it.
    let dropped = runtime
        .deliver_action(instance, render_id, padded(4_097))
        .expect("delivery");
    assert_eq!(
        dropped.outcome,
        ActionOutcome::Dropped(DropReason::TooLarge { size: 4_097 })
    );
}

/// R16.3: an over-sized action is dropped with one warning Diagnostic naming
/// the action type and the size.
#[test]
fn an_oversized_action_records_a_warning_diagnostic() {
    let (mut runtime, mut responses) = start();
    open(&mut runtime, &["a.txt"]);
    let events = pump(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id) = first_rendered(&events);
    let plugin = runtime.plugins()[0].id.clone();

    let before = runtime
        .diagnostics(&plugin)
        .expect("diagnostics")
        .into_iter()
        .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Warning)
        .count();
    let dropped = runtime
        .deliver_action(instance, render_id, padded(4_097))
        .expect("delivery");
    assert!(matches!(
        dropped.outcome,
        ActionOutcome::Dropped(DropReason::TooLarge { size: 4_097 })
    ));
    let warnings: Vec<_> = runtime
        .diagnostics(&plugin)
        .expect("diagnostics")
        .into_iter()
        .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Warning)
        .collect();
    assert_eq!(warnings.len(), before + 1, "{warnings:?}");
    assert!(
        warnings[before].message.contains("4097"),
        "the size is named: {}",
        warnings[before].message
    );
}

/// R16.6: an action `Action::route` rejects is dropped with a warning.
#[test]
fn a_rejected_host_action_is_dropped_with_a_warning() {
    let (mut runtime, mut responses) = start();
    open(&mut runtime, &["a.txt"]);
    let events = pump(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id) = first_rendered(&events);

    let delivery = runtime
        .deliver_action(instance, render_id, custom("host.refresh"))
        .expect("delivery");
    match &delivery.outcome {
        ActionOutcome::Dropped(DropReason::Rejected { reason }) => {
            assert!(reason.contains("host.refresh"), "{reason}");
        }
        other => panic!("the action was not rejected: {other:?}"),
    }
    let plugin = runtime.plugins()[0].id.clone();
    assert!(
        runtime
            .diagnostics(&plugin)
            .expect("diagnostics")
            .iter()
            .any(
                |diagnostic| diagnostic.severity == plugin_host::Severity::Warning
                    && diagnostic.message.contains("host.refresh")
            ),
        "the rejection warned"
    );
}

/// R16.6: a `host.open` that names no entry of the Location_Session is
/// dropped as UnknownEntry with one warning.
#[test]
fn a_host_open_for_an_unknown_entry_is_dropped() {
    let (mut runtime, mut responses) = start();
    open(&mut runtime, &["a.txt"]);
    let events = pump(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id) = first_rendered(&events);

    let delivery = runtime
        .deliver_action(
            instance,
            render_id,
            Action::open(ViewSessionId::new("never-issued")),
        )
        .expect("delivery");
    assert_eq!(
        delivery.outcome,
        ActionOutcome::Dropped(DropReason::UnknownEntry)
    );
}

/// R7.6: a view without `update` drops plugin actions with the NoUpdate
/// reason and records exactly one info Diagnostic per View_Instance.
#[test]
fn a_view_without_update_drops_plugin_actions_with_one_info_diagnostic() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/render/second");
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![root],
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    });
    open(&mut runtime, &["a.txt"]);
    let events = pump(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id) = first_rendered(&events);
    let plugin = runtime.plugins()[0].id.clone();

    let first = runtime
        .deliver_action(instance, render_id, custom("notes.open"))
        .expect("delivery");
    assert_eq!(
        first.outcome,
        ActionOutcome::Dropped(DropReason::NoUpdate),
        "{:?}",
        first.outcome
    );
    let second = runtime
        .deliver_action(instance, render_id, custom("notes.other"))
        .expect("delivery");
    assert_eq!(second.outcome, ActionOutcome::Dropped(DropReason::NoUpdate));

    let infos: Vec<_> = runtime
        .diagnostics(&plugin)
        .expect("diagnostics")
        .into_iter()
        .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Info)
        .collect();
    assert_eq!(infos.len(), 1, "exactly one info Diagnostic (C-5)");
    assert!(
        infos[0].message.contains("notes.open"),
        "the first dropped action is named: {}",
        infos[0].message
    );
}

/// R16.2: a Render_Id newer than the last reported one is stale too, not
/// just an older one.
#[test]
fn a_render_id_from_the_future_is_stale() {
    let (mut runtime, mut responses) = start();
    open(&mut runtime, &["a.txt"]);
    let events = pump(&mut runtime, &mut responses, Duration::from_secs(10));
    let (instance, render_id) = first_rendered(&events);
    let future = render_id.test_after().test_after();
    let delivery = runtime
        .deliver_action(instance, future, custom("notes.open"))
        .expect("delivery");
    assert_eq!(delivery.outcome, ActionOutcome::Dropped(DropReason::Stale));
}
