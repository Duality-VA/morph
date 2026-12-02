//! Data_Withheld tests (Requirement 25.4, R26.18).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{ChangeEvent, DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::{
    Action, ActionKey, ActionOutcome, ActionValue, DropReason, LocationEvent, Responses, Runtime,
    RuntimeConfig, TestValue, ViewInstanceId,
};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/render/basic")
}

fn start() -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![fixture()],
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        test_data_entry_cap: Some(2),
        ..RuntimeConfig::default()
    })
}

fn path(name: &str) -> VfsPath {
    VfsPath::new(
        ProviderId::new("fake"),
        std::env::temp_dir().join("morph-withheld").join(name),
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

fn drive(
    runtime: &mut Runtime,
    responses: &mut Responses,
    timeout: Duration,
) -> Vec<LocationEvent> {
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

#[test]
fn data_is_withheld_and_restored_around_the_cap() {
    let (mut runtime, mut responses) = start();
    let location = path("root");
    runtime.open_location(location.clone());
    runtime
        .add_page(DirectoryPage {
            path: location.clone(),
            entries: vec![entry("a.txt"), entry("b.txt")],
            next_cursor: None,
        })
        .expect("page");
    let events = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    let rendered = events
        .iter()
        .find_map(|event| match event {
            LocationEvent::Rendered(view) => Some((view.instance, view.render_id)),
            _ => None,
        })
        .expect("rendered");
    let plugin = runtime.plugins()[0].id.clone();

    // Grow past the cap.
    let events = runtime
        .apply_event(ChangeEvent::Created {
            entry: entry("c.txt"),
        })
        .expect("event");
    let withheld = events
        .iter()
        .find_map(|event| match event {
            LocationEvent::DataWithheld { visible, cap, .. } => Some((*visible, *cap)),
            _ => None,
        })
        .expect("withheld event");
    assert_eq!(withheld, (3, 2));

    let before = runtime.test_worker_stats(&plugin).expect("stats");
    std::thread::sleep(Duration::from_millis(100));
    let after = runtime.test_worker_stats(&plugin).expect("stats");
    assert_eq!(after.render, before.render, "no Render while withheld");
    assert_eq!(after.update, before.update, "no Update while withheld");

    let delivery = runtime
        .deliver_action(rendered.0, rendered.1, custom())
        .expect("delivery");
    assert_eq!(
        delivery.outcome,
        ActionOutcome::Dropped(DropReason::DataWithheld)
    );

    // Shrink back to the cap.
    let events = runtime
        .apply_event(ChangeEvent::Removed {
            id: EntryId::new("c.txt"),
            path: path("c.txt"),
        })
        .expect("event");
    assert!(
        events
            .iter()
            .any(|event| matches!(event, LocationEvent::DataRestored { .. })),
        "{events:?}"
    );
    let events = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, LocationEvent::Rendered(_))),
        "render resumed after restore"
    );
    let _: ViewInstanceId = rendered.0;
}

fn custom() -> Action {
    let mut fields = BTreeMap::new();
    fields.insert(
        ActionKey::Name("type".to_owned()),
        ActionValue::String("notes.open".to_owned()),
    );
    Action::new(fields).expect("action")
}

/// B4: Data_Withheld belongs to one Location_Session. A session that opens
/// over the cap starts withheld, and the withheld state must not survive
/// into the next Location_Session (R25.4, R25.7).
#[test]
fn a_session_that_starts_over_the_cap_waits_and_the_next_session_is_clean() {
    let (mut runtime, mut responses) = start();
    // The first session opens over the cap: no init, no render.
    let location = path("root");
    runtime.open_location(location.clone());
    let events = runtime
        .add_page(DirectoryPage {
            path: location,
            entries: vec![entry("a.txt"), entry("b.txt"), entry("c.txt")],
            next_cursor: None,
        })
        .expect("page");
    assert!(
        events
            .iter()
            .any(|event| matches!(event, LocationEvent::DataWithheld { .. })),
        "the capped session reported the start: {events:?}"
    );
    let _ = drive(&mut runtime, &mut responses, Duration::from_millis(200));
    let plugin = runtime.plugins()[0].id.clone();
    assert!(
        matches!(runtime.test_data(&plugin).expect("data"), TestValue::Nil),
        "Data was withheld"
    );

    // A second Data change while still capped reports no second start.
    let events = runtime
        .apply_event(ChangeEvent::Created {
            entry: entry("d.txt"),
        })
        .expect("event");
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, LocationEvent::DataWithheld { .. })),
        "R25.7: no further start event while withheld"
    );

    // The next Location_Session must start clean, not inherited Waiting.
    let other = path("other");
    runtime.open_location(other.clone());
    let events = runtime
        .add_page(DirectoryPage {
            path: other,
            entries: vec![entry("only.txt")],
            next_cursor: None,
        })
        .expect("page");
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, LocationEvent::DataWithheld { .. })),
        "the fresh session is not capped"
    );
    let events = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, LocationEvent::Rendered(_))),
        "the fresh session renders: the withheld state did not leak (B4)"
    );
}

/// B5: capping must not resurrect a Failed_Instance. A restore re-runs
/// `init` only when init never completed; a failed instance stays failed
/// (R25.8, R8.3).
#[test]
fn a_failed_instance_stays_failed_across_withheld_and_restore() {
    let (mut runtime, mut responses) = start_with(&["raises"], 2);
    let location = path("root");
    runtime.open_location(location.clone());
    runtime
        .add_page(DirectoryPage {
            path: location,
            entries: vec![entry("a.txt"), entry("b.txt")],
            next_cursor: None,
        })
        .expect("page");
    let mut events = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    let failed = events
        .iter()
        .filter(|event| matches!(event, LocationEvent::ViewFailed(_)))
        .count();
    assert_eq!(failed, 1, "the raising view failed once");

    // Cross the cap, then shrink back. The failed instance must not be
    // resurrected by a restore.
    runtime
        .apply_event(ChangeEvent::Created {
            entry: entry("c.txt"),
        })
        .expect("over the cap");
    runtime
        .apply_event(ChangeEvent::Removed {
            id: EntryId::new("c.txt"),
            path: path("c.txt"),
        })
        .expect("back under the cap");
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if let Ok(response) = responses.try_recv() {
            events.extend(runtime.observe(&response));
        } else {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, LocationEvent::ViewFailed(_)))
            .count(),
        1,
        "B5: the restore resurrected the failed instance"
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, LocationEvent::Rendered(_))),
        "a failed instance renders nothing after the restore"
    );
}

/// B6: `set_filters` must report the Data_Withheld and Data_Restored events
/// its refresh produces (R25.1), instead of dropping them.
#[test]
fn set_filters_reports_withheld_and_restored_events() {
    let (mut runtime, mut responses) = start();
    let location = path("root");
    runtime.open_location(location.clone());
    let events = runtime
        .add_page(DirectoryPage {
            path: location,
            entries: vec![entry("a.txt"), entry("b.txt"), entry("c.txt")],
            next_cursor: None,
        })
        .expect("page");
    assert!(
        events
            .iter()
            .any(|event| matches!(event, LocationEvent::DataWithheld { .. })),
        "the page over the cap reported the start"
    );

    // A filter that shrinks the visible set below the cap restores Data, and
    // the event must come back from the set_filters call itself.
    let events = runtime
        .set_filters(plugin_host::Filters {
            show_hidden: false,
            name: "a".to_owned(),
        })
        .expect("filters");
    assert!(
        events
            .iter()
            .any(|event| matches!(event, LocationEvent::DataRestored { .. })),
        "B6: set_filters dropped its Data_Restored event: {events:?}"
    );
    let events = drive(&mut runtime, &mut responses, Duration::from_secs(10));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, LocationEvent::Rendered(_))),
        "the restored session rendered"
    );
}

fn start_with(roots: &[&str], cap: usize) -> (Runtime, Responses) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/render");
    Runtime::start(RuntimeConfig {
        plugin_roots: roots.iter().map(|name| root.join(name)).collect(),
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        test_data_entry_cap: Some(cap),
        ..RuntimeConfig::default()
    })
}
