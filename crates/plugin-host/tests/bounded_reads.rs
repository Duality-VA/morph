//! Hung-read tests for the bounded plugin-host reads (Requirement 14.2, 14.3, 14.5).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use plugin_host::{Runtime, RuntimeConfig, Severity, bounded_read_hooks};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/choice")
}

fn start(roots: Vec<PathBuf>) -> Runtime {
    let (runtime, responses) = Runtime::start(RuntimeConfig {
        plugin_roots: roots,
        ..RuntimeConfig::default()
    });
    std::mem::forget(responses);
    runtime
}

#[test]
fn a_hung_plugin_root_times_out_and_the_others_still_load() {
    let hung = std::env::temp_dir().join("morph-hung-root");
    bounded_read_hooks::set_limit(Duration::from_millis(100));
    bounded_read_hooks::hang_on(&hung, Duration::from_secs(5));

    let started = Instant::now();
    let runtime = start(vec![hung.clone(), fixtures()]);
    let elapsed = started.elapsed();
    bounded_read_hooks::reset();

    assert!(
        elapsed < Duration::from_secs(2),
        "start returned in {elapsed:?}, not within the read limit"
    );
    assert!(
        !runtime.plugins().is_empty(),
        "the healthy root still loads its plugins"
    );
    let diagnostics = runtime.runtime_diagnostics();
    assert!(
        diagnostics.iter().any(|diagnostic| {
            diagnostic.severity == Severity::Warning && diagnostic.message.contains("timeout")
        }),
        "a timeout diagnostic names the hung root: {diagnostics:?}"
    );
}

#[test]
fn a_healthy_root_is_not_slowed_down() {
    let started = Instant::now();
    let runtime = start(vec![fixtures()]);
    let elapsed = started.elapsed();

    assert!(elapsed < Duration::from_secs(2), "took {elapsed:?}");
    assert!(!runtime.plugins().is_empty());
}
