//! `Runtime::shutdown_with_deadline` tests (Requirement 28.4, 28.5, 28.7).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::{LocationEvent, Runtime, RuntimeConfig, bounded_read_hooks};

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

/// The root of the Fixture_Plugin whose `render` blocks in a `require` read.
fn slow_fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/slow-render")
}

fn location() -> VfsPath {
    VfsPath::new(
        ProviderId::new("test"),
        std::env::temp_dir().join("morph-shutdown-deadline"),
    )
    .expect("absolute fixture path")
}

fn page() -> DirectoryPage {
    DirectoryPage {
        path: location(),
        entries: vec![Entry {
            id: EntryId::new("a.txt"),
            path: location().join("a.txt").expect("child path"),
            display_name: "a.txt".to_owned(),
            kind: EntryKind::File,
            size: Some(1),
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

/// One worker hangs past the deadline (Requirement 28.7).
///
/// The worker is blocked in the `require` read its `render` performs, so the
/// read limit is left far above the deadline: it is the worker, not the bounded
/// read, that has to outlive it.
#[test]
fn a_worker_that_hangs_past_the_deadline_is_detached_within_500_ms() {
    // `sandbox::resolve_module` canonicalises the module path, so the hook has
    // to name the path the read really uses (a verbatim path on Windows).
    let module = std::fs::canonicalize(slow_fixture().join("slow-render").join("slow.lua"))
        .expect("the hung module exists");
    bounded_read_hooks::set_limit(Duration::from_secs(30));
    bounded_read_hooks::hang_on(&module, Duration::from_secs(2));

    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![slow_fixture()],
        // Render the instance as soon as it activates, so the worker enters the
        // hung read without waiting for the frame's spacing.
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    });
    runtime.open_location(location());
    runtime.add_page(page()).expect("the page");

    // Score the views and let the chosen instance render, which is where the
    // worker enters the hung read.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut chosen = false;
    while !chosen {
        assert!(Instant::now() < deadline, "no view was chosen in time");
        match responses.try_recv() {
            Ok(response) => {
                chosen = runtime
                    .observe(&response)
                    .iter()
                    .any(|event| matches!(event, LocationEvent::ViewChosen(_)));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(2)),
        }
    }
    // The worker cannot answer `Rendered` while it is blocked in the hung read,
    // so drain until the window closes and prove it never answered.
    let drained = Instant::now() + Duration::from_secs(2);
    while Instant::now() < drained {
        match responses.try_recv() {
            Ok(response) => {
                let rendered = runtime
                    .observe(&response)
                    .iter()
                    .any(|event| matches!(event, LocationEvent::Rendered(_)));
                assert!(
                    !rendered,
                    "the render answered, so the hung read did not block the worker"
                );
            }
            Err(_) => std::thread::sleep(Duration::from_millis(2)),
        }
    }

    let limit = Duration::from_millis(200);
    let started = Instant::now();
    let report = runtime.shutdown_with_deadline(limit);
    let elapsed = started.elapsed();
    bounded_read_hooks::reset();

    assert!(
        elapsed >= limit,
        "it waited for the worker, took {elapsed:?}"
    );
    assert!(
        elapsed < limit + Duration::from_millis(500),
        "detaching took {elapsed:?}, more than 500 ms past the deadline"
    );
    assert_eq!(report.live_workers, 1, "the hung worker is counted");
    assert!(
        report.joins.is_empty(),
        "no worker finished before the deadline"
    );
}
