//! Drop joins workers. Kept in its own test binary so the process-wide worker
//! counter is changed by this test only.

use std::path::{Path, PathBuf};

use plugin_host::{Runtime, RuntimeConfig};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn dropping_the_runtime_joins_every_worker() {
    let config = RuntimeConfig {
        plugin_roots: vec![fixture("load")],
        ..RuntimeConfig::default()
    };

    {
        let (runtime, _responses) = Runtime::start(config);
        assert!(runtime.live_workers() > 0);
    }

    assert_eq!(
        plugin_host::live_worker_threads(),
        0,
        "every worker thread must be joined when the runtime is dropped"
    );
}
