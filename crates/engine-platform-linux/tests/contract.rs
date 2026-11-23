//! The shared contract suite, run against `LinuxPlatform` on real temporary
//! directories.
//!
//! A case that needs a capability this host lacks is skipped with a reason,
//! never passed by accident. On Linux only `denied_path_is_permission_denied`
//! may skip, and only when the process can read a mode-`000` directory anyway
//! (root, for example).

#![cfg(target_os = "linux")]

mod support;

use engine_fs_local::testing::{Fixture, FixtureFactory, SuiteReport, run_contract_suite};
use support::{LinuxFixtureFactory, denial_capable};

/// The only cases a process that is not denial-capable may skip.
const ALLOWED_SKIPS: [&str; 2] = [
    "denied_path_is_permission_denied",
    "watch_denied_is_permission_denied",
];

#[test]
fn contract_suite_passes_on_real_disk() {
    let factory = LinuxFixtureFactory::new();
    let report = run_contract_suite(&factory);
    report_skips(&report);

    assert!(!report.passed.is_empty(), "the suite ran no cases");

    // The probe and the factory must agree on what this host can express.
    let capable = denial_capable();
    assert_eq!(capable, factory.capabilities().permission_denied);

    for (case, reason) in &report.skipped {
        assert!(
            ALLOWED_SKIPS.contains(case) && !capable,
            "unexpected skip of `{case}`: {reason}"
        );
    }
    if capable {
        assert!(report.is_complete(), "skipped: {:?}", report.skipped);
        for case in ALLOWED_SKIPS {
            assert!(
                report.did_pass(case),
                "case `{case}` did not run on a denial-capable host"
            );
        }
    }
}

/// Prints every skip with its reason, so `--show-output` makes a skip visible.
fn report_skips(report: &SuiteReport) {
    for (case, reason) in &report.skipped {
        eprintln!("contract case `{case}` skipped: {reason}");
    }
}

#[test]
fn environment_directory_is_removed_on_drop() {
    let factory = LinuxFixtureFactory::new();
    let fixture = Fixture::new()
        .dir("a")
        .file("a/x.txt", b"x")
        .denied("locked");
    let env = factory.build(&fixture);
    let root = env.root().to_path_buf();
    assert!(
        root.join("a/x.txt").is_file(),
        "the fixture was not written"
    );
    drop(env);
    assert!(!root.exists(), "{} was not removed", root.display());
}
