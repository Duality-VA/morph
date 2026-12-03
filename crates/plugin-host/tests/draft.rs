//! The Draft_Plugin slot shadows its Saved_Plugin (Requirement 12.2, 12.3).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::{
    LoadStatus, LocationEvent, Responses, Runtime, RuntimeConfig, ViewAddress, ViewChoice,
};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/add")
}

fn copy_plugin(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination).expect("create plugin directory");
    for file in ["plugin.toml", "init.lua"] {
        std::fs::copy(source.join(file), destination.join(file)).expect("copy fixture file");
    }
}

fn draft_plugin(directory: &Path) {
    copy_plugin(&fixtures().join("scored"), directory);
    std::fs::write(
        directory.join("init.lua"),
        r#"
return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 0 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.column { children = { ui.text { text = "draft" } } }
            end,
        },
    },
}
"#,
    )
    .expect("write the draft entry");
}

fn location() -> VfsPath {
    VfsPath::new(
        ProviderId::new("test"),
        std::env::temp_dir().join("morph-draft-tests"),
    )
    .expect("absolute fixture path")
}

fn page() -> DirectoryPage {
    DirectoryPage {
        path: location(),
        entries: vec![Entry {
            id: EntryId::new("a.md"),
            path: VfsPath::new(
                ProviderId::new("test"),
                std::env::temp_dir().join("morph-draft-tests/a.md"),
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

fn next_response(responses: &mut Responses) -> plugin_host::Response {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        if let Ok(response) = responses.try_recv() {
            return response;
        }
        assert!(std::time::Instant::now() < deadline, "no response");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn wait_draft_failed(runtime: &mut Runtime, responses: &mut Responses) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        let response = next_response(responses);
        for event in runtime.observe(&response) {
            if let LocationEvent::DraftLoaded {
                result,
                diagnostics,
                ..
            } = event
            {
                assert!(result.is_err(), "the broken draft fails");
                assert!(
                    diagnostics.iter().any(|diagnostic| matches!(
                        diagnostic.severity,
                        plugin_host::Severity::Error
                    )),
                    "the failure carries a diagnostic"
                );
                return;
            }
        }
    }
    panic!("the broken reload did not answer");
}

fn wait_draft_loaded(runtime: &mut Runtime, responses: &mut Responses) -> Vec<ViewAddress> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while std::time::Instant::now() < deadline {
        let response = next_response(responses);
        for event in runtime.observe(&response) {
            if let LocationEvent::DraftLoaded { result, .. } = event {
                match result {
                    Ok(infos) => {
                        return infos.into_iter().map(|info| info.address).collect();
                    }
                    Err(error) => panic!("the draft did not load: {error}"),
                }
            }
        }
    }
    panic!("the draft load did not answer");
}

fn start(saved_root: &Path) -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![saved_root.to_path_buf()],
        ..RuntimeConfig::default()
    })
}

#[test]
fn draft_shadows_saved_views_and_unload_restores_them() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let saved_root = temp.path().join("plugins");
    copy_plugin(&fixtures().join("scored"), &saved_root.join("scored"));
    let draft_dir = temp.path().join("draft").join("scored");
    draft_plugin(&draft_dir);

    let (mut runtime, mut responses) = start(&saved_root);
    let plugin_id = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == "scored")
        .expect("the saved plugin")
        .id;
    let saved: Vec<String> = runtime
        .views()
        .into_iter()
        .map(|view| view.address.as_str().to_owned())
        .collect();
    assert_eq!(saved, vec!["scored.grid".to_owned()]);

    let prepared = plugin_host::prepare_plugin(&draft_dir).expect("prepared draft");
    runtime.load_draft(prepared).expect("the draft starts");
    let draft_views = wait_draft_loaded(&mut runtime, &mut responses);
    assert_eq!(
        draft_views
            .iter()
            .map(|address| address.as_str().to_owned())
            .collect::<Vec<_>>(),
        vec!["scored.cards".to_owned()]
    );
    assert!(
        runtime
            .views()
            .iter()
            .all(|view| view.address.as_str() != "scored.grid"),
        "the saved view is shadowed"
    );
    assert!(
        runtime.views().iter().all(|view| view.draft),
        "the draft views carry the draft mark"
    );

    runtime.unload_draft(&plugin_id).expect("the draft unloads");
    assert_eq!(
        runtime
            .views()
            .into_iter()
            .map(|view| view.address.as_str().to_owned())
            .collect::<Vec<_>>(),
        vec!["scored.grid".to_owned()],
        "the saved view is offered again"
    );
    assert!(runtime.views().iter().all(|view| !view.draft));
}

#[test]
fn draft_views_are_offered_with_zero_score() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let saved_root = temp.path().join("plugins");
    copy_plugin(&fixtures().join("scored"), &saved_root.join("scored"));
    let draft_dir = temp.path().join("draft").join("scored");
    draft_plugin(&draft_dir);

    let (mut runtime, mut responses) = start(&saved_root);
    runtime.open_location(location());
    let _ = runtime.add_page(page()).expect("page");
    // Wait for the saved choice.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut chosen = None;
    while std::time::Instant::now() < deadline && chosen.is_none() {
        let response = next_response(&mut responses);
        for event in runtime.observe(&response) {
            if let LocationEvent::ViewChosen(choice) = event {
                chosen = Some(choice);
            }
        }
    }
    let saved: ViewChoice = chosen.expect("the saved view was chosen");

    let prepared = plugin_host::prepare_plugin(&draft_dir).expect("prepared draft");
    runtime.load_draft(prepared).expect("the draft starts");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while std::time::Instant::now() < deadline {
        let response = next_response(&mut responses);
        for event in runtime.observe(&response) {
            if let LocationEvent::ViewChosen(choice) = event
                && choice
                    .offered
                    .iter()
                    .any(|view| view.address.as_str() == "scored.cards")
            {
                let cards = choice
                    .offered
                    .iter()
                    .find(|view| view.address.as_str() == "scored.cards")
                    .expect("the draft view is offered");
                assert_eq!(cards.score, 0.0, "a zero score is kept for display");
                return;
            }
        }
    }
    panic!(
        "the draft view was never offered; saved offered {:?}",
        saved
            .offered
            .iter()
            .map(|view| view.address.as_str())
            .collect::<Vec<_>>()
    );
}

#[test]
fn draft_views_stay_offered_after_navigating_to_another_folder() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let saved_root = temp.path().join("plugins");
    copy_plugin(&fixtures().join("scored"), &saved_root.join("scored"));
    let draft_dir = temp.path().join("draft").join("scored");
    draft_plugin(&draft_dir);
    let (mut runtime, mut responses) = start(&saved_root);
    let prepared = plugin_host::prepare_plugin(&draft_dir).expect("prepared draft");
    runtime.load_draft(prepared).expect("draft starts");
    let _ = wait_draft_loaded(&mut runtime, &mut responses);

    for name in ["one", "two"] {
        let path = VfsPath::new(
            ProviderId::new("test"),
            std::env::temp_dir().join(format!("morph-draft-nav-{name}")),
        )
        .expect("absolute");
        runtime.open_location(path.clone());
        let _ = runtime.add_page(DirectoryPage {
            path,
            entries: Vec::new(),
            next_cursor: None,
        });
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut offered = None;
        while Instant::now() < deadline && offered.is_none() {
            let response = next_response(&mut responses);
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewChosen(choice) = event {
                    offered = Some(choice.offered);
                }
            }
        }
        let offered = offered.expect("a choice");
        assert!(
            offered
                .iter()
                .any(|view| view.address.as_str() == "scored.cards"),
            "{name}: the draft view stays offered"
        );
    }
}

#[test]
fn a_reloaded_draft_forgets_the_previous_loads_diagnostics() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let saved_root = temp.path().join("plugins");
    copy_plugin(&fixtures().join("scored"), &saved_root.join("scored"));
    let draft_dir = temp.path().join("draft").join("scored");
    draft_plugin(&draft_dir);
    let manifest = draft_dir.join("plugin.toml");
    let clean = std::fs::read_to_string(&manifest).expect("manifest");
    let (mut runtime, mut responses) = start(&saved_root);

    std::fs::write(&manifest, format!("{clean}\nunknown_key = true\n")).expect("warn");
    let warned = plugin_host::prepare_plugin(&draft_dir).expect("prepared draft");
    runtime.load_draft(warned).expect("the draft starts");
    let _ = wait_draft_loaded(&mut runtime, &mut responses);
    let plugin = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == "scored")
        .expect("the draft plugin")
        .id;
    assert!(
        runtime
            .diagnostics(&plugin)
            .expect("diagnostics")
            .iter()
            .any(|diagnostic| matches!(diagnostic.severity, plugin_host::Severity::Warning)),
        "the unknown manifest key warns"
    );

    std::fs::write(&manifest, clean).expect("fix it");
    let fixed = plugin_host::prepare_plugin(&draft_dir).expect("prepared draft");
    runtime.load_draft(fixed).expect("the fixed draft starts");
    let _ = wait_draft_loaded(&mut runtime, &mut responses);
    assert!(
        runtime
            .diagnostics(&plugin)
            .expect("diagnostics")
            .is_empty(),
        "the previous load's warning is gone"
    );
}

#[test]
fn a_failed_draft_load_keeps_the_previous_views_and_reports_it() {
    let temp = tempfile::tempdir().expect("a temporary directory");
    let saved_root = temp.path().join("plugins");
    copy_plugin(&fixtures().join("scored"), &saved_root.join("scored"));
    let draft_dir = temp.path().join("draft").join("scored");
    draft_plugin(&draft_dir);
    let (mut runtime, mut responses) = start(&saved_root);
    let plugin_id = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == "scored")
        .expect("the saved plugin")
        .id;
    let prepared = plugin_host::prepare_plugin(&draft_dir).expect("prepared draft");
    runtime.load_draft(prepared).expect("draft starts");
    let _ = wait_draft_loaded(&mut runtime, &mut responses);

    std::fs::write(draft_dir.join("init.lua"), "return { views = { nope } }").expect("break it");
    let broken = plugin_host::prepare_plugin(&draft_dir).expect("still preparable");
    runtime.load_draft(broken).expect("the reload starts");
    wait_draft_failed(&mut runtime, &mut responses);
    assert!(
        runtime
            .views()
            .iter()
            .any(|view| view.address.as_str() == "scored.cards"),
        "the previous draft views stay on screen"
    );

    // A reload after a failure used to record the failure as the saved
    // plugin's status, because it captured the current status instead of the
    // one from the first draft load.
    let broken_again = plugin_host::prepare_plugin(&draft_dir).expect("still preparable");
    runtime
        .load_draft(broken_again)
        .expect("the second reload starts");
    wait_draft_failed(&mut runtime, &mut responses);

    // Closing the project after a failed reload must show the saved plugin,
    // not the draft's failure; the saved worker was fine all along.
    runtime.unload_draft(&plugin_id).expect("the draft unloads");
    let status = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id == plugin_id)
        .expect("the saved plugin is still registered")
        .status;
    assert!(
        matches!(status, LoadStatus::Loaded),
        "closing the project reports the saved plugin, got {status:?}"
    );
}
