//! Shutdown tests.

use std::path::{Path, PathBuf};

use plugin_host::{
    JoinOutcome, Reply, Request, Response, Responses, Runtime, RuntimeConfig, RuntimeError,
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
fn shutdown_joins_every_worker() {
    let (runtime, _responses) = Runtime::start(config("load"));
    let live = runtime.live_workers();
    assert!(live > 0);

    let report = runtime.shutdown();
    assert_eq!(report.live_workers, 0);
    assert_eq!(report.joins.len(), live);
    assert!(
        report
            .joins
            .iter()
            .all(|join| join.outcome == JoinOutcome::Clean)
    );
}

#[test]
fn a_stopped_worker_rejects_later_requests() {
    let (mut runtime, mut responses) = Runtime::start(config("load"));
    let mut stash = Vec::new();
    let valid = id(&runtime, "valid");

    let seq = runtime
        .send(&valid, Request::Shutdown)
        .expect("send shutdown");
    let response = recv_for(&mut responses, &mut stash, "valid", seq.get());
    assert!(matches!(response.result, Ok(Reply::Stopped)));

    assert!(matches!(
        runtime.send(&valid, Request::Scrape(ScrapeBatch::empty())),
        Err(RuntimeError::Protocol { .. })
    ));
}

#[test]
fn shutdown_is_bounded_by_the_running_budget() {
    let (mut runtime, _responses) = Runtime::start(config("budget"));
    let looping = id(&runtime, "infinite-loop");
    runtime.reload(&looping).expect("start a looping reload");

    let started = std::time::Instant::now();
    let report = runtime.shutdown();
    let elapsed = started.elapsed();

    assert_eq!(report.live_workers, 0);
    assert!(
        elapsed < std::time::Duration::from_secs(3),
        "shutdown took {elapsed:?}"
    );
}

#[test]
fn shutdown_answers_queued_requests_without_running_them() {
    let (mut runtime, mut responses) = Runtime::start(config("budget"));
    let mut stash = Vec::new();
    let looping = id(&runtime, "infinite-loop");

    runtime.reload(&looping).expect("start a looping reload");
    let queued = runtime
        .send(&looping, Request::Scrape(ScrapeBatch::empty()))
        .expect("queue a scrape behind the reload");
    let also_queued = runtime
        .send(&looping, Request::Load)
        .expect("queue a load behind the reload");

    let report = runtime.shutdown();
    assert_eq!(report.live_workers, 0);

    for seq in [queued, also_queued] {
        let response = recv_for(&mut responses, &mut stash, "infinite-loop", seq.get());
        match response.result {
            Err(RuntimeError::Protocol { message, .. }) => {
                assert!(message.contains("shutting down"), "{message}");
            }
            other => panic!("expected a shutdown protocol error, got {other:?}"),
        }
    }
}
