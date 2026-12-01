//! Runs the shared contract suite against `WindowsPlatform` on real NTFS.
//!
//! This is the gate E3/E4 are held to: the same cases, the same assertions, once
//! per platform. A skip is only acceptable when it names a capability this host
//! genuinely lacks, and every skip is printed with its reason.

#![cfg(windows)]

mod support;

use engine_fs_local::testing::{Capabilities, FixtureFactory, run_contract_suite};
use support::windows_fixture::WindowsFixtureFactory;

/// The capability named in a skip reason, which the suite writes as
/// ``the factory does not report the `name` capability``.
fn capability_named(reason: &str) -> Option<&str> {
    let start = reason.find('`')? + 1;
    let rest = &reason[start..];
    let end = rest.find('`')?;
    Some(&rest[..end])
}

/// Whether the host really lacks the capability a skip blames.
fn capability_is_absent(capabilities: Capabilities, name: &str) -> bool {
    match name {
        "symlinks" => !capabilities.symlinks,
        "symlink_traversal" => !capabilities.symlink_traversal,
        "permission_denied" => !capabilities.permission_denied,
        "non_utf8_names" => !capabilities.non_utf8_names,
        "controlled_roots" => !capabilities.controlled_roots,
        "watch" => !capabilities.watch,
        "operations" => !capabilities.operations,
        "special_files" => !capabilities.special_files,
        "cross_device" => !capabilities.cross_device,
        "trash" => !capabilities.trash,
        "faults" => !capabilities.faults,
        // `WindowsPlatform` keeps the SPI default for `disk_space`, so the
        // case is skipped with a reason rather than passed by accident.
        "disk_space" => true,
        _ => false,
    }
}

#[test]
fn windows_platform_passes_the_contract_suite() {
    let factory = WindowsFixtureFactory::new();
    let capabilities = factory.capabilities();

    let report = run_contract_suite(&factory);

    eprintln!(
        "contract suite: {} passed, {} skipped",
        report.passed.len(),
        report.skipped.len()
    );
    for (case, reason) in &report.skipped {
        eprintln!("  skipped {case}: {reason}");
    }

    assert!(!report.passed.is_empty(), "no contract case ran at all");

    // A skip must blame a capability this host really does not have. Anything
    // else is a platform defect dressed up as an environment limitation.
    for (case, reason) in &report.skipped {
        let named = capability_named(reason).unwrap_or_else(|| {
            panic!("skip for {case} does not name a capability: {reason}");
        });
        assert!(
            capability_is_absent(capabilities, named),
            "case {case} was skipped for `{named}`, but the probe reported that capability as present: {reason}"
        );
    }
}
