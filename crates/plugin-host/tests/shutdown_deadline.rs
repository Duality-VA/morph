//! `Runtime::shutdown_with_deadline` tests (Requirement 28.4, 28.5, 28.7).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use plugin_host::{Runtime, RuntimeConfig};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/choice")
}

fn start() -> Runtime {
    let (runtime, responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![fixtures()],
        ..RuntimeConfig::default()
    });
    std::mem::forget(responses);
    runtime
}

#[test]
fn a_healthy_runtime_joins_every_worker() {
    let runtime = start();
    let plugins = runtime.plugins().len();
    assert!(plugins > 0, "the fixture root loads at least one plugin");

    let report = runtime.shutdown_with_deadline(Duration::from_secs(5));
    assert_eq!(report.live_workers, 0);
    assert_eq!(report.joins.len(), plugins);
}

#[test]
fn a_zero_deadline_detaches_the_running_workers_and_reports_the_count() {
    let runtime = start();
    let plugins = runtime.plugins().len();

    let started = Instant::now();
    let report = runtime.shutdown_with_deadline(Duration::ZERO);
    let elapsed = started.elapsed();

    assert!(
        elapsed < Duration::from_secs(2),
        "detaching must not wait for the workers, took {elapsed:?}"
    );
    // A zero deadline detaches whatever is still running, but a worker may win
    // the race and join before the first check. Either way every worker is
    // accounted for exactly once.
    assert_eq!(
        report.live_workers + report.joins.len(),
        plugins,
        "every worker is either joined or detached"
    );
    assert!(
        report.live_workers > 0,
        "a zero deadline cannot join them all"
    );
}

#[test]
fn a_detached_runtime_does_not_block_on_drop() {
    let runtime = start();

    // `shutdown_with_deadline` consumes the runtime, so the drop happens before
    // it returns; the elapsed bound therefore proves Drop did not join the
    // detached workers.
    let started = Instant::now();
    let report = runtime.shutdown_with_deadline(Duration::ZERO);
    let elapsed = started.elapsed();

    assert!(report.live_workers > 0);
    assert!(
        elapsed < Duration::from_secs(2),
        "the detached workers must not be joined, took {elapsed:?}"
    );
}
