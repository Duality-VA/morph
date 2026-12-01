//! Property 29: late responses from old workers change nothing.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use plugin_host::protocol::Slot;
use plugin_host::{LocationEvent, Response, Responses, Runtime, RuntimeConfig, RuntimeError};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/add")
}

fn copy_plugin(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination).expect("create plugin directory");
    for file in ["plugin.toml", "init.lua"] {
        std::fs::copy(source.join(file), destination.join(file)).expect("copy fixture file");
    }
}

fn next_response(responses: &mut Responses) -> Response {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Ok(response) = responses.try_recv() {
            return response;
        }
        assert!(Instant::now() < deadline, "no response");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn status_failed(runtime: &Runtime, plugin: &str) -> bool {
    runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == plugin)
        .is_some_and(|info| matches!(info.status, plugin_host::LoadStatus::Failed { .. }))
}

#[test]
fn a_late_saved_response_changes_nothing_after_replace() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let user_root = temp.path().join("plugins");
    copy_plugin(&fixtures().join("scored"), &user_root.join("scored"));
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![user_root.clone()],
        user_root: Some(user_root),
        ..RuntimeConfig::default()
    });
    let id = runtime.plugins().into_iter().next().expect("a plugin").id;
    let replacement = temp.path().join("replacement").join("scored");
    copy_plugin(&fixtures().join("scored"), &replacement);
    let prepared = plugin_host::prepare_plugin(&replacement).expect("prepared");
    runtime.replace_plugin(prepared).expect("replaced");
    let _ = next_response(&mut responses);

    let stale = Response {
        plugin: id.clone(),
        slot: Slot::Saved,
        seq: plugin_host::protocol::Seq::test_after(plugin_host::protocol::Seq::default()),
        result: Err(RuntimeError::Protocol {
            plugin: id.clone(),
            message: "late old-generation failure".to_owned(),
        }),
    };
    assert!(runtime.observe(&stale).is_empty());
    assert!(!status_failed(&runtime, id.as_str()));
}

#[test]
fn a_late_draft_response_changes_nothing_after_unload() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let user_root = temp.path().join("plugins");
    copy_plugin(&fixtures().join("scored"), &user_root.join("scored"));
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![user_root.clone()],
        user_root: Some(user_root),
        ..RuntimeConfig::default()
    });
    let id = runtime.plugins().into_iter().next().expect("a plugin").id;
    let draft_dir = temp.path().join("draft").join("scored");
    copy_plugin(&fixtures().join("scored"), &draft_dir);
    let prepared = plugin_host::prepare_plugin(&draft_dir).expect("prepared");
    runtime.load_draft(prepared).expect("draft starts");
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        let response = next_response(&mut responses);
        if runtime
            .observe(&response)
            .iter()
            .any(|event| matches!(event, LocationEvent::DraftLoaded { .. }))
        {
            break;
        }
    }
    let views = runtime.views();
    runtime.unload_draft(&id).expect("draft unloads");
    let restored = runtime.views();
    assert_eq!(restored.len(), views.len());
    let stale = Response {
        plugin: id.clone(),
        slot: Slot::Draft,
        seq: plugin_host::protocol::Seq::test_after(plugin_host::protocol::Seq::default()),
        result: Err(RuntimeError::Protocol {
            plugin: id.clone(),
            message: "late draft failure".to_owned(),
        }),
    };
    assert!(runtime.observe(&stale).is_empty());
    assert_eq!(runtime.views(), restored);
}
