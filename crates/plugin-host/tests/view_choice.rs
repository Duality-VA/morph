//! Matches scoring and view-choice tests (requirements 13 and 14).

use std::path::{Path, PathBuf};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::{
    LoadStatus, LocationEvent, LostReason, PluginId, Responses, Runtime, RuntimeConfig,
    RuntimeError, ViewAddress, ViewChoice,
};

fn choice_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/choice")
}

fn start(root: PathBuf) -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![root],
        ..RuntimeConfig::default()
    })
}

fn id(runtime: &Runtime, plugin: &str) -> PluginId {
    runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == plugin)
        .expect("known plugin")
        .id
}

fn base() -> PathBuf {
    std::env::temp_dir().join("morph-choice-tests")
}

fn location() -> VfsPath {
    VfsPath::new(ProviderId::new("test"), base()).expect("absolute fixture path")
}

fn page() -> DirectoryPage {
    DirectoryPage {
        path: location(),
        entries: vec![Entry {
            id: EntryId::new("a.md"),
            path: VfsPath::new(ProviderId::new("test"), base().join("a.md")).expect("absolute"),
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

fn open_and_score(runtime: &mut Runtime, responses: &mut Responses) -> ViewChoice {
    runtime.open_location(location());
    let _ = runtime.add_page(page()).expect("page");
    next_choice(runtime, responses)
}

fn next_choice(runtime: &mut Runtime, responses: &mut Responses) -> ViewChoice {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let response = next_response(responses, deadline);
        for event in runtime.observe(&response) {
            if let LocationEvent::ViewChosen(choice) = event {
                return choice;
            }
        }
    }
}

fn next_response(responses: &mut Responses, deadline: std::time::Instant) -> plugin_host::Response {
    loop {
        if let Ok(response) = responses.try_recv() {
            return response;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no response before the deadline"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn address(runtime: &Runtime, text: &str) -> ViewAddress {
    runtime
        .views()
        .into_iter()
        .find(|view| view.address.as_str() == text)
        .expect("registered view")
        .address
}

fn messages(runtime: &Runtime, plugin: &PluginId) -> Vec<String> {
    runtime
        .diagnostics(plugin)
        .expect("diagnostics")
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect()
}

#[test]
fn equal_scores_resolve_by_address_and_failures_score_zero() {
    let (mut runtime, mut responses) = start(choice_fixtures());
    let choice = open_and_score(&mut runtime, &mut responses);

    let ties: Vec<&str> = choice
        .offered
        .iter()
        .filter(|view| view.score == 50.0)
        .map(|view| view.address.as_str())
        .collect();
    assert_eq!(ties, ["alpha.slow", "zeta.tie"]);
    assert_eq!(
        choice.active.as_ref().map(ViewAddress::as_str),
        Some("alpha.high")
    );

    let alpha = id(&runtime, "alpha");
    let alpha_messages = messages(&runtime, &alpha);
    for view in ["boom", "nan", "other"] {
        assert!(
            alpha_messages
                .iter()
                .any(|message| message.contains("matches")),
            "{view}: {alpha_messages:?}"
        );
    }
    assert!(
        alpha_messages
            .iter()
            .any(|message| message.contains("clamped")),
        "{alpha_messages:?}"
    );
    let endless = id(&runtime, "endless");
    assert!(
        messages(&runtime, &endless)
            .iter()
            .any(|message| message.contains("budget")),
        "{:?}",
        messages(&runtime, &endless)
    );
    let status = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id == endless)
        .expect("endless")
        .status;
    assert_eq!(status, LoadStatus::Loaded);
}

#[test]
fn a_remembered_view_beats_a_higher_score() {
    let (mut runtime, mut responses) = start(choice_fixtures());
    let explorer = id(&runtime, "explorer");
    let list = address(&runtime, "explorer.list");

    let choice = open_and_score(&mut runtime, &mut responses);
    assert_eq!(
        choice.active.as_ref().map(ViewAddress::as_str),
        Some("alpha.high")
    );
    runtime.choose_view(&list).expect("remember explorer.list");
    assert_eq!(
        runtime.offered_views().expect("offered").len(),
        choice.offered.len()
    );

    let choice = open_and_score(&mut runtime, &mut responses);
    assert_eq!(choice.active.as_ref(), Some(&list));
    assert!(choice.lost.is_none());
    assert_eq!(explorer.as_str(), "explorer");
}

#[test]
fn a_failed_remembered_plugin_reports_the_lost_view() {
    let temp = tempfile::tempdir().expect("temp dir");
    for name in ["alpha", "zeta", "notes", "explorer", "endless"] {
        copy_plugin(name, temp.path());
    }
    let (mut runtime, mut responses) = start(temp.path().to_path_buf());
    let explorer = id(&runtime, "explorer");
    let list = address(&runtime, "explorer.list");

    let _ = open_and_score(&mut runtime, &mut responses);
    runtime.choose_view(&list).expect("remember explorer.list");

    std::fs::write(
        temp.path().join("explorer/init.lua"),
        "return { views = {} }\n",
    )
    .expect("break the reload");
    let seq = runtime.reload(&explorer).expect("reload");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let response = next_response(&mut responses, deadline);
        if response.plugin == explorer && response.seq == seq {
            assert!(matches!(response.result, Err(RuntimeError::Load { .. })));
        }
        for event in runtime.observe(&response) {
            if let LocationEvent::ViewChosen(choice) = event {
                assert_eq!(
                    choice.lost.as_ref().map(|lost| lost.reason),
                    Some(LostReason::PluginFailed)
                );
                assert_eq!(
                    choice.lost.as_ref().map(|lost| lost.address.as_str()),
                    Some("explorer.list")
                );
                return;
            }
        }
    }
}

#[test]
fn choosing_an_unoffered_view_is_a_protocol_error() {
    let (mut runtime, mut responses) = start(choice_fixtures());
    let _ = open_and_score(&mut runtime, &mut responses);
    let boom = address(&runtime, "alpha.boom");
    let error = runtime.choose_view(&boom).expect_err("not offered");
    assert!(matches!(error, RuntimeError::Protocol { .. }));
}

fn copy_plugin(name: &str, destination: &Path) {
    let source = choice_fixtures().join(name);
    let target = destination.join(name);
    std::fs::create_dir_all(&target).expect("create plugin dir");
    for file in ["plugin.toml", "init.lua"] {
        std::fs::copy(source.join(file), target.join(file)).expect("copy fixture");
    }
}
