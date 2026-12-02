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
            details: Default::default(),
        }],
        next_cursor: None,
    }
}

fn write_custom(root: &Path, id: &str, init: &str) -> PathBuf {
    let directory = root.join(id);
    std::fs::create_dir_all(&directory).expect("create plugin directory");
    std::fs::write(
        directory.join("plugin.toml"),
        format!(
            "id = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\napi_version = \"1\"\nentry = \"init.lua\"\n"
        ),
    )
    .expect("manifest");
    std::fs::write(directory.join("init.lua"), init).expect("entry");
    root.to_path_buf()
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(future)
}

#[test]
fn preview_render_cuts_at_five_thousand_entries() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let root = write_plugin(temp.path());
    block_on(async {
        let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
            plugin_roots: vec![root.clone()],
            ..RuntimeConfig::default()
        });
        let path = location();
        runtime.open_location(path.clone());
        let entries: Vec<Entry> = (0..5_001)
            .map(|index| Entry {
                id: EntryId::new(format!("entry-{index}")),
                path: VfsPath::new(
                    ProviderId::new("test"),
                    std::env::temp_dir().join(format!("morph-preview-tests/entry-{index}")),
                )
                .expect("absolute"),
                display_name: format!("entry-{index}.txt"),
                kind: EntryKind::File,
                size: Some(1),
                modified_at: None,
                created_at: None,
                accessed_at: None,
                readonly: false,
                hidden: false,
                symlink_target: None,
                details: Default::default(),
            })
            .collect();
        let _ = runtime.add_page(DirectoryPage {
            path,
            entries,
            next_cursor: None,
        });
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
        runtime
            .preview(prepared, PreviewJob::Render { view })
            .expect("the preview starts");
        match wait_preview(&mut runtime, &mut responses) {
            PreviewOutcome::Rendered { shown, cut_at, .. } => {
                assert_eq!(shown, 5_000);
                assert_eq!(cut_at, Some(5_000));
            }
            other => panic!("expected a render, got {other:?}"),
        }
    });
}

#[test]
fn scraper_wants_receives_folder_entries() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let root = write_custom(
        temp.path(),
        "folder-scan",
        r#"
return {
    views = {
        {
            id = "cards",
            title = "Folders",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.column { children = { ui.text { text = "folders" } } }
            end,
            scrape = {
                version = 1,
                fields = { items = "number" },
                wants = function(entry) return entry.kind == "dir" end,
                run = function(entry) return { items = 7 } end,
            },
        },
    },
}
"#,
    );
    block_on(async {
        let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
            plugin_roots: vec![root.clone()],
            ..RuntimeConfig::default()
        });
        let path = location();
        runtime.open_location(path.clone());
        let folder_path = VfsPath::new(
            ProviderId::new("test"),
            std::env::temp_dir().join("morph-preview-tests/folder"),
        )
        .expect("absolute");
        let page = DirectoryPage {
            path,
            entries: vec![Entry {
                id: EntryId::new("folder"),
                path: folder_path,
                display_name: "folder".to_owned(),
                kind: EntryKind::Directory,
                size: None,
                modified_at: None,
                created_at: None,
                accessed_at: None,
                readonly: false,
                hidden: false,
                symlink_target: None,
                details: Default::default(),
            }],
            next_cursor: None,
        };
        let _ = runtime.add_page(page);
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
        let folder = runtime
            .entries()
            .expect("entries")
            .location
            .iter()
            .find(|(_, entry)| entry.display_name == "folder")
            .map(|(id, _)| id.clone())
            .expect("the folder id");
        let prepared = plugin_host::prepare_plugin(&root.join("folder-scan")).expect("prepared");
        runtime
            .preview(
                prepared,
                PreviewJob::Scrape {
                    entries: vec![folder],
                },
            )
            .expect("the preview starts");
        match wait_preview(&mut runtime, &mut responses) {
            PreviewOutcome::Scraped { entries, .. } => {
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].wants, Some(true));
                assert_eq!(
                    entries[0].fields,
                    vec![("items".to_owned(), "7".to_owned())]
                );
            }
            other => panic!("expected a scrape, got {other:?}"),
        }
    });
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
