//! Data_Withheld tests (Requirement 25.4, R26.18).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{ChangeEvent, DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::{
    Action, ActionKey, ActionOutcome, ActionValue, DropReason, LocationEvent, Responses, Runtime,
    RuntimeConfig, ViewInstanceId,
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
