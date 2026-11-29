//! `Runtime::record_runtime_diagnostic` tests (Requirement 28.3).

use plugin_host::diagnostics::{MAX_TEXT_BYTES, RING_CAPACITY};
use plugin_host::{Runtime, RuntimeConfig, Severity};

fn start() -> Runtime {
    let (runtime, responses) = Runtime::start(RuntimeConfig {
        plugin_roots: Vec::new(),
        ..RuntimeConfig::default()
    });
    std::mem::forget(responses);
    runtime
}

#[test]
fn records_a_runtime_diagnostic_with_its_severity() {
    let runtime = start();
    runtime.record_runtime_diagnostic(Severity::Warning, "the opener failed");

    let diagnostics = runtime.runtime_diagnostics();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].severity, Severity::Warning);
    assert_eq!(diagnostics[0].message, "the opener failed");
    assert!(diagnostics[0].plugin.is_none(), "no plugin owns it");
}

#[test]
fn keeps_the_newest_runtime_diagnostics_in_order() {
    let runtime = start();
    for index in 0..=RING_CAPACITY {
        runtime.record_runtime_diagnostic(Severity::Info, format!("diagnostic {index}"));
    }

    let diagnostics = runtime.runtime_diagnostics();
    assert_eq!(diagnostics.len(), RING_CAPACITY);
    assert_eq!(diagnostics[0].message, "diagnostic 1");
    assert_eq!(
        diagnostics[RING_CAPACITY - 1].message,
        format!("diagnostic {RING_CAPACITY}")
    );
}

#[test]
fn caps_a_long_message_and_marks_it_truncated() {
    let runtime = start();
    runtime.record_runtime_diagnostic(Severity::Error, "x".repeat(MAX_TEXT_BYTES + 1));

    let diagnostics = runtime.runtime_diagnostics();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].message.len(), MAX_TEXT_BYTES);
    assert!(diagnostics[0].truncated);
}
