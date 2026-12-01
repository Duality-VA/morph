//! The Preview_Worker and the shutdown path (Requirement 12.7).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::preview::{PreviewJob, PreviewOutcome};
use plugin_host::{LocationEvent, Responses, Runtime, RuntimeConfig};

fn write_plugin(root: &Path) -> PathBuf {
    let directory = root.join("preview-demo");
    std::fs::create_dir_all(&directory).expect("create plugin directory");
    std::fs::write(
        directory.join("plugin.toml"),
        "id = \"preview-demo\"\nname = \"Preview\"\nversion = \"0.1.0\"\napi_version = \"1\"\nentry = \"init.lua\"\n",
    )
    .expect("manifest");
    std::fs::write(
        directory.join("init.lua"),
        r#"
return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.column { children = { ui.text { text = "hello" } } }
            end,
        },
    },
}
"#,
    )
    .expect("entry");
    root.to_path_buf()
}

fn location() -> VfsPath {
    VfsPath::new(
        ProviderId::new("test"),
        std::env::temp_dir().join("morph-preview-tests"),
    )
    .expect("absolute")
}

fn page() -> DirectoryPage {
    DirectoryPage {
        path: location(),
        entries: vec![Entry {
            id: EntryId::new("a.md"),
            path: VfsPath::new(
                ProviderId::new("test"),
                std::env::temp_dir().join("morph-preview-tests/a.md"),
            )
            .expect("absolute"),
            display_name: "a.md".to_owned(),
            kind: EntryKind::File,
            size: Some(3),
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
        }],
        next_cursor: None,
    }
}

fn next_response(responses: &mut Responses) -> plugin_host::Response {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Ok(response) = responses.try_recv() {
            return response;
        }
        assert!(Instant::now() < deadline, "no response");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn wait_preview(runtime: &mut Runtime, responses: &mut Responses) -> PreviewOutcome {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        let response = next_response(responses);
        for event in runtime.observe(&response) {
            if let LocationEvent::PreviewDone { outcome, .. } = event {
                return outcome;
            }
        }
    }
    panic!("the preview did not finish");
}

#[test]
fn preview_render_reports_the_rendered_node() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let root = write_plugin(temp.path());
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![root.clone()],
        ..RuntimeConfig::default()
    });
    runtime.open_location(location());
    let _ = runtime.add_page(page()).expect("page");
    // Let the saved view score first.
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        let response = next_response(&mut responses);
        if runtime
            .observe(&response)
            .iter()
            .any(|event| matches!(event, LocationEvent::ViewChosen(_)))
        {
            break;
        }
    }

    let prepared = plugin_host::prepare_plugin(&root.join("preview-demo")).expect("prepared");
    let view = runtime
        .views()
        .into_iter()
        .find(|info| info.address.as_str() == "preview-demo.cards")
        .expect("the view")
        .address
        .view()
        .clone();
    let ticket = runtime
        .preview(prepared, PreviewJob::Render { view })
        .expect("the preview starts");
    let outcome = wait_preview(&mut runtime, &mut responses);
    match outcome {
        PreviewOutcome::Rendered {
            score, node, shown, ..
        } => {
            assert_eq!(score, 50.0);
            assert_eq!(shown, 1);
            assert!(matches!(node, view_model::node::ViewNode::Column(_)));
        }
        other => panic!("expected a render, got {other:?}"),
    }
    let _ = ticket;
}

#[test]
fn preview_worker_is_joined_by_shutdown_with_deadline() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let root = write_plugin(temp.path());
    let (mut runtime, _responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![root.clone()],
        ..RuntimeConfig::default()
    });
    let prepared = plugin_host::prepare_plugin(&root.join("preview-demo")).expect("prepared");
    runtime
        .preview(prepared, PreviewJob::Validate { files: Vec::new() })
        .expect("the preview starts");
    assert_eq!(runtime.live_workers(), 1);
    let report = runtime.shutdown_with_deadline(Duration::from_secs(5));
    assert_eq!(report.live_workers, 0);
}
