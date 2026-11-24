//! Reload tests.

use std::path::{Path, PathBuf};

use plugin_host::{
    LoadStatus, PluginId, Reply, Request, Response, Responses, Runtime, RuntimeConfig, RuntimeError,
};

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

fn id(runtime: &Runtime, plugin: &str) -> PluginId {
    runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == plugin)
        .expect("known plugin")
        .id
}

fn recv_for(
    responses: &mut Responses,
    stash: &mut Vec<Response>,
    plugin: &str,
    seq: u64,
) -> Response {
    if let Some(index) = stash
        .iter()
        .position(|response| response.plugin.as_str() == plugin && response.seq.get() == seq)
    {
        return stash.remove(index);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        while let Ok(response) = responses.try_recv() {
            if response.plugin.as_str() == plugin && response.seq.get() == seq {
                return response;
            }
            stash.push(response);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no response for {plugin} seq {seq}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn reload_discards_module_level_state() {
    let (mut runtime, mut responses) = Runtime::start(config("reload"));
    let mut stash = Vec::new();
    let counter = id(&runtime, "counter");

    let before = runtime.diagnostics(&counter).expect("diagnostics");
    assert_eq!(
        before
            .iter()
            .filter(|diagnostic| diagnostic.message == "1")
            .count(),
        1,
        "{before:?}"
    );

    let seq = runtime.reload(&counter).expect("reload");
    let response = recv_for(&mut responses, &mut stash, "counter", seq.get());
    assert!(matches!(response.result, Ok(Reply::Reloaded)));

    let after = runtime.diagnostics(&counter).expect("diagnostics");
    assert_eq!(
        after
            .iter()
            .filter(|diagnostic| diagnostic.message == "1")
            .count(),
        2,
        "{after:?}"
    );
    assert!(after.len() > before.len(), "diagnostics survive reload");
}

#[test]
fn load_on_a_loaded_plugin_is_a_protocol_error_and_keeps_the_state() {
    let (mut runtime, mut responses) = Runtime::start(config("reload"));
    let mut stash = Vec::new();
    let counter = id(&runtime, "counter");
    let before = runtime.diagnostics(&counter).expect("diagnostics").len();

    let seq = runtime.send(&counter, Request::Load).expect("send load");
    let response = recv_for(&mut responses, &mut stash, "counter", seq.get());
    assert!(matches!(
        response.result,
        Err(RuntimeError::Protocol { .. })
    ));

    let after = runtime.diagnostics(&counter).expect("diagnostics").len();
    assert_eq!(before, after, "a repeated Load must not reset the state");
}

#[test]
fn reload_does_not_reread_the_manifest() {
    let temp = tempfile::tempdir().expect("temp dir");
    let plugin_dir = temp.path().join("counter");
    copy_plugin(&fixture("reload/counter"), &plugin_dir);

    let config = RuntimeConfig {
        plugin_roots: vec![temp.path().to_path_buf()],
        ..RuntimeConfig::default()
    };
    let (mut runtime, mut responses) = Runtime::start(config);
    let mut stash = Vec::new();
    let counter = id(&runtime, "counter");

    std::fs::write(
        plugin_dir.join("plugin.toml"),
        "id = \"counter\"\nname = \"counter\"\nversion = \"0.1.0\"\napi_version = \"1\"\nentry = \"missing.lua\"\n",
    )
    .expect("rewrite manifest");

    let seq = runtime.reload(&counter).expect("reload");
    let response = recv_for(&mut responses, &mut stash, "counter", seq.get());
    assert!(
        matches!(response.result, Ok(Reply::Reloaded)),
        "{:?}",
        response.result
    );
}

#[test]
fn reload_with_a_broken_entry_fails_the_plugin() {
    let temp = tempfile::tempdir().expect("temp dir");
    let plugin_dir = temp.path().join("counter");
    copy_plugin(&fixture("reload/counter"), &plugin_dir);

    let config = RuntimeConfig {
        plugin_roots: vec![temp.path().to_path_buf()],
        ..RuntimeConfig::default()
    };
    let (mut runtime, mut responses) = Runtime::start(config);
    let mut stash = Vec::new();
    let counter = id(&runtime, "counter");

    std::fs::write(plugin_dir.join("init.lua"), "error(\"broken\")\n").expect("break entry");

    let seq = runtime.reload(&counter).expect("reload");
    let response = recv_for(&mut responses, &mut stash, "counter", seq.get());
    assert!(matches!(response.result, Err(RuntimeError::Load { .. })));

    let status = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == "counter")
        .expect("plugin")
        .status;
    assert!(matches!(status, LoadStatus::Failed { .. }), "{status:?}");
}

fn copy_plugin(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).expect("create plugin directory");
    for file in ["plugin.toml", "init.lua"] {
        std::fs::copy(source.join(file), target.join(file)).expect("copy fixture file");
    }
}
