//! Budget tests: loops, memory, and the idle check.

use std::path::{Path, PathBuf};

use plugin_host::{
    BudgetKind, LoadStatus, Phase, Reply, Response, Responses, Runtime, RuntimeConfig, RuntimeError,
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

fn id(runtime: &Runtime, plugin: &str) -> plugin_host::PluginId {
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
fn loops_and_memory_bombs_fail_with_a_budget_error() {
    let (mut runtime, mut responses) = Runtime::start(config("budget"));
    let mut stash = Vec::new();

    for plugin in ["infinite-loop", "pcall-loop"] {
        let response = recv_for(&mut responses, &mut stash, plugin, 1);
        assert!(
            matches!(
                response.result,
                Err(RuntimeError::Budget {
                    phase: Phase::Load,
                    kind: BudgetKind::Instructions | BudgetKind::WallClock,
                    ..
                })
            ),
            "{plugin}: {:?}",
            response.result
        );
        let status = runtime
            .plugins()
            .into_iter()
            .find(|info| info.id.as_str() == plugin)
            .expect("plugin")
            .status;
        assert!(
            matches!(status, LoadStatus::Failed { .. }),
            "{plugin}: {status:?}"
        );
    }

    let response = recv_for(&mut responses, &mut stash, "memory-bomb", 1);
    assert!(
        matches!(
            response.result,
            Err(RuntimeError::Budget {
                phase: Phase::Load,
                kind: BudgetKind::Memory,
                ..
            })
        ),
        "memory-bomb: {:?}",
        response.result
    );

    let response = recv_for(&mut responses, &mut stash, "fake-memory", 1);
    assert!(
        matches!(response.result, Err(RuntimeError::Load { .. })),
        "a plugin's own memory message must stay a Load error: {:?}",
        response.result
    );

    let valid = id(&runtime, "valid");
    let status = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == "valid")
        .expect("valid")
        .status;
    assert_eq!(status, LoadStatus::Loaded);

    let seq = runtime.reload(&valid).expect("reload valid");
    let response = recv_for(&mut responses, &mut stash, "valid", seq.get());
    assert!(matches!(response.result, Ok(Reply::Reloaded)));
}

#[test]
fn an_idle_worker_consumes_no_budget() {
    let (mut runtime, mut responses) = Runtime::start(config("budget"));
    let mut stash = Vec::new();
    let valid = id(&runtime, "valid");

    let first = runtime.reload(&valid).expect("first reload");
    let response = recv_for(&mut responses, &mut stash, "valid", first.get());
    assert!(matches!(response.result, Ok(Reply::Reloaded)));

    std::thread::sleep(std::time::Duration::from_millis(350));

    let second = runtime.reload(&valid).expect("second reload");
    let response = recv_for(&mut responses, &mut stash, "valid", second.get());
    assert!(matches!(response.result, Ok(Reply::Reloaded)));
}
