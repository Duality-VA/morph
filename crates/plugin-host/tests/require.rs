//! Restricted `require` tests.

use std::path::{Path, PathBuf};

use plugin_host::{LoadStatus, Runtime, RuntimeConfig};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn config(root: &str) -> RuntimeConfig {
    RuntimeConfig {
        plugin_roots: vec![fixture(root)],
        ..RuntimeConfig::default()
    }
}

fn id(runtime: &Runtime, plugin: &str) -> plugin_host::PluginId {
    runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == plugin)
        .expect("known plugin")
        .id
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
fn require_caches_a_module() {
    let (runtime, _responses) = Runtime::start(config("require"));
    let messages = messages(&runtime, "require-ok");
    assert!(
        messages.iter().any(|message| message == "ok=true loads=1"),
        "{messages:?}"
    );
}

#[test]
fn require_refuses_escapes_and_missing_modules() {
    let (runtime, _responses) = Runtime::start(config("require"));
    let messages = messages(&runtime, "require-escape");

    for name in ["../x", "/x", "lfs", "socket.core", "views.missing"] {
        assert!(
            messages
                .iter()
                .any(|message| message.starts_with(&format!("{name} => false:"))),
            "{name} missing in {messages:?}"
        );
    }
}

#[test]
fn a_looping_module_hits_the_load_budget() {
    let (runtime, _responses) = Runtime::start(config("require"));
    let info = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == "require-loop")
        .expect("plugin");
    assert!(
        matches!(info.status, LoadStatus::Failed { .. }),
        "{:?}",
        info.status
    );
    let messages = messages(&runtime, "require-loop");
    assert!(
        messages
            .iter()
            .any(|message| message.contains("budget") || message.contains("exceeded")),
        "{messages:?}"
    );
}

#[cfg(windows)]
#[test]
fn require_with_the_wrong_letter_case_is_reported() {
    let (runtime, _responses) = Runtime::start(config("require"));
    let messages = messages(&runtime, "require-case");
    assert!(
        messages
            .iter()
            .any(|message| message.contains("Views.Cards") && message.contains("stored as")),
        "{messages:?}"
    );
}

#[test]
fn require_does_not_follow_a_link_outside_the_plugin() {
    let temp = tempfile::tempdir().expect("temp dir");
    let plugin_dir = temp.path().join("require-ok");
    std::fs::create_dir_all(plugin_dir.join("views")).expect("create views");
    for file in ["plugin.toml", "init.lua"] {
        std::fs::copy(
            fixture("require/require-ok").join(file),
            plugin_dir.join(file),
        )
        .expect("copy fixture");
    }

    let outside = temp.path().join("outside");
    std::fs::create_dir_all(&outside).expect("create outside");
    std::fs::write(outside.join("cards.lua"), "return {}\n").expect("write module");
    std::fs::remove_dir_all(plugin_dir.join("views")).expect("remove views");

    #[cfg(unix)]
    let created = std::os::unix::fs::symlink(&outside, plugin_dir.join("views")).is_ok();
    #[cfg(windows)]
    let created = std::os::windows::fs::symlink_dir(&outside, plugin_dir.join("views")).is_ok();
    #[cfg(not(any(unix, windows)))]
    let created = false;

    if !created {
        return;
    }

    let config = RuntimeConfig {
        plugin_roots: vec![temp.path().to_path_buf()],
        ..RuntimeConfig::default()
    };
    let (runtime, _responses) = Runtime::start(config);
    let messages = messages(&runtime, "require-ok");
    if messages.iter().any(|message| {
        message.contains("untrusted mount point") || message.contains("os error 448")
    }) {
        // Windows 11 24H2+ cannot traverse an unprivileged symlink at all; see
        // the VM README. The escape is refused, just one layer earlier.
        return;
    }
    assert!(
        messages
            .iter()
            .any(|message| message.contains("outside the plugin directory")),
        "{messages:?}"
    );
}
