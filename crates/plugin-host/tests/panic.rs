//! Panic boundary and thread-name tests.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use plugin_host::{
    JoinOutcome, LoadStatus, PluginId, Reply, Response, Responses, Runtime, RuntimeConfig,
    RuntimeError, TestFault,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn config(root: &str) -> RuntimeConfig {
    RuntimeConfig {
        plugin_roots: vec![fixture(root)],
        test_hooks: true,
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
fn a_panic_inside_a_callback_is_not_swallowed_by_pcall() {
    let (mut runtime, mut responses) = Runtime::start(config("panic"));
    let mut stash = Vec::new();
    let panic = id(&runtime, "panic");

    let status = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == "panic")
        .expect("plugin")
        .status;
    assert!(matches!(status, LoadStatus::Failed { .. }), "{status:?}");

    let response = recv_for(&mut responses, &mut stash, "panic", 1);
    assert!(matches!(
        response.result,
        Err(RuntimeError::Protocol { .. })
    ));

    let valid = id(&runtime, "valid");
    let seq = runtime.reload(&valid).expect("reload valid");
    let response = recv_for(&mut responses, &mut stash, "valid", seq.get());
    assert!(matches!(response.result, Ok(Reply::Reloaded)));
    assert!(
        runtime
            .diagnostics(&panic)
            .expect("diagnostics")
            .iter()
            .any(|diagnostic| diagnostic.message.contains("test-hooks panic"))
    );
}

#[test]
fn reload_after_a_panic_spawns_a_fresh_worker() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path().to_path_buf();
    for name in ["panic", "valid"] {
        let source = fixture("panic").join(name);
        let target = root.join(name);
        std::fs::create_dir_all(&target).expect("create plugin directory");
        for file in ["plugin.toml", "init.lua"] {
            std::fs::copy(source.join(file), target.join(file)).expect("copy fixture");
        }
    }

    let config = RuntimeConfig {
        plugin_roots: vec![root.clone()],
        test_hooks: true,
        ..RuntimeConfig::default()
    };
    let (mut runtime, mut responses) = Runtime::start(config);
    let mut stash = Vec::new();
    let panic = id(&runtime, "panic");

    std::fs::write(
        root.join("panic/init.lua"),
        r#"return { views = { { id = "default", title = "Default", matches = function(ctx) return 0 end, init = function(ctx) return {} end, render = function(state, data) return nil end } } }
"#,
    )
    .expect("fix entry");

    let seq = runtime.reload(&panic).expect("reload panicked plugin");
    let response = recv_for(&mut responses, &mut stash, "panic", seq.get());
    assert!(
        matches!(response.result, Ok(Reply::Reloaded)),
        "{:?}",
        response.result
    );
    assert!(runtime.diagnostics(&panic).is_ok());
}

#[test]
fn the_worker_thread_is_named_after_the_plugin() {
    let (runtime, _responses) = Runtime::start(config("panic"));
    let thread_probe = id(&runtime, "thread-probe");
    let messages: Vec<String> = runtime
        .diagnostics(&thread_probe)
        .expect("diagnostics")
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect();

    assert!(
        messages.iter().any(|message| message == "thread-probe"),
        "{messages:?}"
    );
    assert!(
        !messages
            .iter()
            .any(|message| message == std::thread::current().name().unwrap_or("main test thread")),
        "{messages:?}"
    );
}

#[test]
fn start_cannot_hang_when_a_worker_dies_before_the_loop() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path().to_path_buf();
    for id in ["good", "panic-before", "exit-before"] {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).expect("create plugin directory");
        std::fs::write(
            dir.join("plugin.toml"),
            format!(
                "id = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\napi_version = \"1\"\nentry = \"init.lua\"\n"
            ),
        )
        .expect("write manifest");
        std::fs::write(
            dir.join("init.lua"),
            r#"return { views = { { id = "default", title = "Default", matches = function(ctx) return 0 end, init = function(ctx) return {} end, render = function(state, data) return nil end } } }
"#,
        )
        .expect("write entry");
    }

    let mut faults = BTreeMap::new();
    faults.insert("panic-before".to_owned(), TestFault::PanicBeforeLoop);
    faults.insert("exit-before".to_owned(), TestFault::ExitBeforeLoop);
    let config = RuntimeConfig {
        plugin_roots: vec![root],
        user_root: None,
        fs: None,
        zone: None,
        test_hooks: true,
        test_faults: faults,
        test_data_entry_cap: None,
        test_scrape_run_limit: None,
        test_render_spacing: None,
        test_wall_clock_scale: None,
    };

    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(Runtime::start(config));
    });

    let (runtime, _responses) = receiver
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("start returned before the deadline");

    let statuses: Vec<(String, LoadStatus)> = runtime
        .plugins()
        .into_iter()
        .map(|info| (info.id.as_str().to_owned(), info.status))
        .collect();
    assert!(
        statuses
            .iter()
            .any(|(id, status)| id == "good" && *status == LoadStatus::Loaded)
    );
    for failed in ["panic-before", "exit-before"] {
        assert!(
            statuses
                .iter()
                .any(|(id, status)| id == failed && matches!(status, LoadStatus::Failed { .. })),
            "{failed}: {statuses:?}"
        );
    }

    let report = runtime.shutdown();
    assert_eq!(report.live_workers, 0);
    assert!(
        report
            .joins
            .iter()
            .any(|join| join.plugin.as_str() == "panic-before"
                && matches!(join.outcome, JoinOutcome::Panicked { .. }))
    );
}
