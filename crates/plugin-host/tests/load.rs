//! Load and protocol tests.

use std::path::{Path, PathBuf};

use plugin_host::{
    LoadStatus, PluginId, Request, Response, Responses, Runtime, RuntimeConfig, RuntimeError,
    ScrapeBatch,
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
fn loaders_report_success_and_failure() {
    let (runtime, mut responses) = Runtime::start(config("load"));
    let mut stash = Vec::new();

    let statuses: Vec<(String, LoadStatus)> = runtime
        .plugins()
        .into_iter()
        .map(|info| (info.id.as_str().to_owned(), info.status))
        .collect();

    assert!(
        statuses
            .iter()
            .any(|(id, status)| id == "valid" && *status == LoadStatus::Loaded)
    );
    for failed in ["raises", "syntax-error", "returns-number"] {
        assert!(
            statuses
                .iter()
                .any(|(id, status)| id == failed && matches!(status, LoadStatus::Failed { .. })),
            "{failed} should fail: {statuses:?}"
        );
        let response = recv_for(&mut responses, &mut stash, failed, 1);
        assert!(
            matches!(response.result, Err(RuntimeError::Load { .. })),
            "{failed}: {:?}",
            response.result
        );
    }

    let valid = id(&runtime, "valid");
    assert!(runtime.diagnostics(&valid).is_ok());
}

#[test]
fn unsupported_requests_answer_protocol_and_keep_the_worker_alive() {
    let (mut runtime, mut responses) = Runtime::start(config("load"));
    let mut stash = Vec::new();
    let valid = id(&runtime, "valid");

    let first = runtime
        .send(&valid, Request::Scrape(ScrapeBatch::empty()))
        .expect("send scrape");
    let response = recv_for(&mut responses, &mut stash, "valid", first.get());
    assert!(matches!(
        response.result,
        Err(RuntimeError::Protocol { .. })
    ));

    let second = runtime.send(&valid, Request::Reload).expect("send reload");
    assert!(second.get() > first.get());
    let response = recv_for(&mut responses, &mut stash, "valid", second.get());
    assert!(matches!(response.result, Ok(plugin_host::Reply::Reloaded)));
}

#[test]
fn loading_an_already_loaded_plugin_is_a_protocol_error() {
    let (mut runtime, mut responses) = Runtime::start(config("load"));
    let mut stash = Vec::new();
    let valid = id(&runtime, "valid");

    let seq = runtime.send(&valid, Request::Load).expect("send load");
    let response = recv_for(&mut responses, &mut stash, "valid", seq.get());
    assert!(matches!(
        response.result,
        Err(RuntimeError::Protocol { .. })
    ));
}

#[test]
fn a_missing_root_yields_no_plugins() {
    let temp = tempfile::tempdir().expect("temp dir");
    let config = RuntimeConfig {
        plugin_roots: vec![temp.path().join("missing")],
        ..RuntimeConfig::default()
    };
    let (runtime, _responses) = Runtime::start(config);
    assert!(runtime.plugins().is_empty());
    assert!(!runtime.runtime_diagnostics().is_empty());
}

#[test]
fn an_entry_over_one_mib_is_refused() {
    let temp = tempfile::tempdir().expect("temp dir");
    let plugin_dir = temp.path().join("valid");
    copy_plugin(&fixture("load/valid"), &plugin_dir);
    std::fs::write(plugin_dir.join("init.lua"), "x".repeat(1024 * 1024 + 1))
        .expect("write large entry");

    let config = RuntimeConfig {
        plugin_roots: vec![temp.path().to_path_buf()],
        ..RuntimeConfig::default()
    };
    let (runtime, _responses) = Runtime::start(config);
    let info = runtime.plugins().into_iter().next().expect("plugin");
    assert!(
        matches!(info.status, LoadStatus::Failed { ref reason } if reason.contains("larger than")),
        "{:?}",
        info.status
    );
}

#[cfg(windows)]
#[test]
fn an_entry_with_the_wrong_letter_case_fails_to_load() {
    let (runtime, _responses) = Runtime::start(config("load"));
    let info = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == "entry-case")
        .expect("entry-case accepted by discovery on Windows");
    assert!(
        matches!(info.status, LoadStatus::Failed { ref reason } if reason.contains("on disk")),
        "{:?}",
        info.status
    );
}

fn copy_plugin(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).expect("create plugin directory");
    for file in ["plugin.toml", "init.lua"] {
        std::fs::copy(source.join(file), target.join(file)).expect("copy fixture file");
    }
}
