//! Module-contract and view-registry tests (requirements 2 and 3).

use std::path::{Path, PathBuf};

use plugin_host::{
    LoadStatus, Phase, PluginId, Reply, Response, Responses, Runtime, RuntimeConfig, RuntimeError,
    Severity, TestValue,
};

fn bridge() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bridge")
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

fn status(runtime: &Runtime, plugin: &str) -> LoadStatus {
    runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == plugin)
        .expect("known plugin")
        .status
}

fn views_for(runtime: &Runtime, plugin: &str) -> Vec<plugin_host::ViewInfo> {
    runtime
        .views()
        .into_iter()
        .filter(|view| view.address.plugin().as_str() == plugin)
        .collect()
}

fn messages(runtime: &Runtime, plugin: &str) -> Vec<String> {
    runtime
        .diagnostics(&id(runtime, plugin))
        .expect("diagnostics")
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect()
}

#[test]
fn missing_empty_and_non_sequence_views_fail_the_load() {
    let (runtime, _responses) = start(bridge());
    for plugin in ["no-views", "empty-views", "non-sequence"] {
        assert!(
            matches!(status(&runtime, plugin), LoadStatus::Failed { .. }),
            "{plugin}: {:?}",
            status(&runtime, plugin)
        );
        assert!(
            messages(&runtime, plugin)
                .iter()
                .any(|message| message.contains("views")),
            "{plugin}: {:?}",
            messages(&runtime, plugin)
        );
        assert!(views_for(&runtime, plugin).is_empty());
    }
}

#[test]
fn a_missing_required_key_skips_only_that_view() {
    let (runtime, _responses) = start(bridge());
    assert_eq!(status(&runtime, "missing-keys"), LoadStatus::Loaded);
    assert!(views_for(&runtime, "missing-keys").is_empty());
    let messages = messages(&runtime, "missing-keys");
    for key in ["id", "title", "matches", "init", "render"] {
        assert!(
            messages
                .iter()
                .any(|message| message.contains(&format!("`{key}`"))),
            "no diagnostic for {key}: {messages:?}"
        );
    }
}

#[test]
fn wrong_types_are_rejected_with_a_diagnostic() {
    let (runtime, _responses) = start(bridge());
    assert_eq!(status(&runtime, "wrong-types"), LoadStatus::Loaded);
    assert!(views_for(&runtime, "wrong-types").is_empty());
    let messages = messages(&runtime, "wrong-types");
    assert!(
        messages
            .iter()
            .filter(|message| message.contains("must be"))
            .count()
            >= 8,
        "{messages:?}"
    );
}

#[test]
fn an_unknown_key_warns_but_registers_the_view() {
    let (runtime, _responses) = start(bridge());
    assert_eq!(status(&runtime, "unknown-key"), LoadStatus::Loaded);
    let views = views_for(&runtime, "unknown-key");
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].address.as_str(), "unknown-key.kept");

    let diagnostics = runtime
        .diagnostics(&id(&runtime, "unknown-key"))
        .expect("diagnostics");
    assert!(
        diagnostics.iter().any(|diagnostic| {
            diagnostic.severity == Severity::Warning
                && diagnostic.message.contains("unknown key")
                && diagnostic.message.contains("bogus")
        }),
        "{diagnostics:?}"
    );
}

#[test]
fn a_duplicate_id_keeps_the_first_view() {
    let (runtime, _responses) = start(bridge());
    assert_eq!(status(&runtime, "duplicate-id"), LoadStatus::Loaded);
    let views = views_for(&runtime, "duplicate-id");
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].title, "First");
    let messages = messages(&runtime, "duplicate-id");
    assert!(
        messages
            .iter()
            .any(|message| message.contains("duplicate view id") && message.contains("view 1")),
        "{messages:?}"
    );
}

#[test]
fn the_registry_is_sorted_by_address_and_carries_title_and_icon() {
    let (runtime, _responses) = start(bridge());
    assert_eq!(status(&runtime, "two-valid"), LoadStatus::Loaded);
    let views = views_for(&runtime, "two-valid");
    assert_eq!(
        views
            .iter()
            .map(|view| view.address.as_str())
            .collect::<Vec<_>>(),
        ["two-valid.alpha", "two-valid.beta"]
    );
    assert_eq!(views[0].title, "Alpha");
    assert_eq!(views[1].title, "Beta");
    assert_eq!(
        views[1].icon,
        view_model::icon::ViewIcon::Host(view_model::icon::IconName::Folder)
    );
    assert_eq!(
        views[0].icon,
        view_model::icon::ViewIcon::Host(view_model::icon::IconName::Views)
    );
    assert!(
        runtime
            .views()
            .windows(2)
            .all(|pair| pair[0].address < pair[1].address)
    );
}

#[test]
fn an_unknown_icon_falls_back_to_views_with_one_warning() {
    let (runtime, _responses) = start(bridge());
    assert_eq!(status(&runtime, "unknown-icon"), LoadStatus::Loaded);
    let views = views_for(&runtime, "unknown-icon");
    assert_eq!(views.len(), 1);
    assert_eq!(
        views[0].icon,
        view_model::icon::ViewIcon::Host(view_model::icon::IconName::Views)
    );

    let plugin = id(&runtime, "unknown-icon");
    let messages: Vec<String> = runtime
        .diagnostics(&plugin)
        .expect("diagnostics")
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect();
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.contains("not-an-icon"))
            .count(),
        1,
        "{messages:?}"
    );
}

#[test]
fn metamethod_reads_do_not_run_plugin_code() {
    let (runtime, _responses) = start(bridge());
    assert_eq!(status(&runtime, "metamethods"), LoadStatus::Loaded);
    let views = views_for(&runtime, "metamethods");
    assert_eq!(views.len(), 1);
    assert_eq!(views[0].address.as_str(), "metamethods.guarded");

    let plugin = id(&runtime, "metamethods");
    assert_eq!(
        runtime
            .test_call(&plugin, Phase::Load, "get_metamethod_calls")
            .expect("test call"),
        TestValue::Integer(0)
    );
}

#[test]
fn a_reload_replaces_the_registry_and_a_failed_reload_removes_it() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path().join("plugins");
    std::fs::create_dir_all(root.join("two-valid")).expect("create plugin dir");
    for file in ["plugin.toml", "init.lua"] {
        std::fs::copy(
            bridge().join("two-valid").join(file),
            root.join("two-valid").join(file),
        )
        .expect("copy fixture");
    }

    let (mut runtime, _responses) = start(root.clone());
    let plugin = id(&runtime, "two-valid");
    assert_eq!(views_for(&runtime, "two-valid").len(), 2);

    let seq = runtime.reload(&plugin).expect("reload");
    let _ = seq;
    wait_loaded(&runtime, "two-valid");
    assert_eq!(views_for(&runtime, "two-valid").len(), 2);

    std::fs::write(root.join("two-valid/init.lua"), "return { views = {} }\n")
        .expect("break the entry");
    let seq = runtime.reload(&plugin).expect("reload broken");
    let _ = seq;
    wait_for(&runtime, "two-valid", |status| {
        matches!(status, LoadStatus::Failed { .. })
    });
    assert!(views_for(&runtime, "two-valid").is_empty());
}

fn wait_loaded(runtime: &Runtime, plugin: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let status = status(runtime, plugin);
        if matches!(status, LoadStatus::Loaded | LoadStatus::Failed { .. }) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out: {status:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn wait_for(runtime: &Runtime, plugin: &str, done: impl Fn(&LoadStatus) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let status = status(runtime, plugin);
        if done(&status) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out: {status:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[allow(dead_code)]
fn drain(_: &mut Responses) -> Option<Response> {
    None
}

#[allow(dead_code)]
fn reply_is_loaded(response: &Response) -> bool {
    matches!(response.result, Ok(Reply::Loaded | Reply::Reloaded))
}

#[allow(dead_code)]
fn protocol(error: RuntimeError) -> bool {
    matches!(error, RuntimeError::Protocol { .. })
}
