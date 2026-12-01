//! The shared contract suite, run against `LinuxPlatform` on real temporary
//! directories.
//!
//! A case that needs a capability this host lacks is skipped with a reason,
//! never passed by accident. On Linux only `denied_path_is_permission_denied`
//! may skip, and only when the process can read a mode-`000` directory anyway
//! (root, for example).

#![cfg(target_os = "linux")]

mod support;

use engine_fs_local::testing::{
    Capabilities, Fixture, FixtureFactory, SuiteReport, run_contract_suite,
};
use support::{LinuxFixtureFactory, denial_capable};

/// The cases a process that is not denial-capable may skip.
const DENIAL_SKIPS: [&str; 2] = [
    "denied_path_is_permission_denied",
    "watch_denied_is_permission_denied",
];

/// Whether `case` may skip on a host with `capabilities`.
fn allowed_skip(capabilities: &Capabilities, case: &str) -> bool {
    match case {
        "denied_path_is_permission_denied" | "watch_denied_is_permission_denied" => {
            !capabilities.permission_denied
        }
        // The real-disk factories report `trash: false`: a test must never
        // fill the maintainer's Trash.
        "trash_removes_the_entry_from_its_folder" => !capabilities.trash,
        "move_across_devices_leaves_one_copy" => !capabilities.cross_device,
        "copy_skips_a_special_file_without_opening_it" => !capabilities.special_files,
        // Only the in-memory fake can inject a failing platform call.
        "write_failures_clean_up_and_keep_old_bytes" => !capabilities.faults,
        // Only the in-memory fake overrides `supports_disk_space`; the real
        // platform keeps the SPI default for this case.
        "disk_space_reports_volume_and_clamps_free_bytes" => true,
        _ => false,
    }
}

#[test]
fn contract_suite_passes_on_real_disk() {
    let factory = LinuxFixtureFactory::new();
    let report = run_contract_suite(&factory);
    report_skips(&report);

    assert!(!report.passed.is_empty(), "the suite ran no cases");

    // The probe and the factory must agree on what this host can express.
    let capabilities = factory.capabilities();
    let capable = denial_capable();
    assert_eq!(capable, capabilities.permission_denied);

    for (case, reason) in &report.skipped {
        assert!(
            allowed_skip(&capabilities, case),
            "unexpected skip of `{case}`: {reason}"
        );
    }
    if capable && capabilities.operations && capabilities.cross_device && capabilities.special_files
    {
        // The real-disk factory never fills the maintainer's Trash, and only
        // the in-memory fake can inject a failing platform call, so those three
        // cases are the only acceptable skips on such a host.
        for (case, reason) in &report.skipped {
            assert!(
                matches!(
                    *case,
                    "trash_removes_the_entry_from_its_folder"
                        | "write_failures_clean_up_and_keep_old_bytes"
                        | "disk_space_reports_volume_and_clamps_free_bytes"
                ),
                "unexpected skip of `{case}`: {reason}"
            );
        }
    }
    if capable {
        for case in DENIAL_SKIPS {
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
