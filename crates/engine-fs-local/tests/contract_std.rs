//! Runs the contract suite against `StdPlatform` on real temporary
//! directories, generated at test time and removed on drop.

#[path = "support/std_platform.rs"]
mod std_platform;

use engine_fs_local::testing::{Fixture, FixtureFactory, run_contract_suite};
use std_platform::StdFactory;

#[test]
fn contract_suite_passes_against_the_std_double() {
    let factory = StdFactory::new();
    let report = run_contract_suite(&factory);
    assert!(!report.passed.is_empty(), "the suite ran no cases");

    // A case may be skipped only when the host lacks its capability.
    let capabilities = factory.capabilities();
    for (case, reason) in &report.skipped {
        let expected = match *case {
            "symlinks_reported_not_followed" | "symlink_identity_uses_link_parent" => {
                !capabilities.symlinks
            }
            // Windows 11 24H2+ lets an unprivileged process create a symlink
            // but refuses to traverse it (`ERROR_UNTRUSTED_MOUNT_POINT`,
            // os error 448), so creation is a weaker property than this
            // case needs.
            "identity_through_symlinked_dir_matches" => !capabilities.symlink_traversal,
            "denied_path_is_permission_denied" => !capabilities.permission_denied,
            "non_utf8_names_survive_listing" => !capabilities.non_utf8_names,
            // `StdPlatform` keeps the default `watch`, so every watch case
            // may be skipped when the factory reports `watch: false`.
            "watch_denied_is_permission_denied" => {
                !capabilities.watch || !capabilities.permission_denied
            }
            "watch_reports_isolated_changes"
            | "watch_event_identity_matches_list"
            | "watch_merges_a_burst"
            | "watch_atomic_save_upserts_target"
            | "watch_reports_hidden_entries"
            | "watched_dir_removed_ends_stream"
            | "watched_dir_renamed_ends_stream"
            | "watch_close_releases_the_platform_watch"
            | "watch_does_not_block_the_runtime" => !capabilities.watch,
            _ => false,
        };
        assert!(expected, "unexpected skip of `{case}`: {reason}");
    }
}

/// On Linux the cases for ACs 2, 3, 5, 9, and 10 must run, not be skipped.
#[cfg(target_os = "linux")]
#[test]
fn linux_runs_acs_2_3_5_9_and_10() {
    let report = run_contract_suite(&StdFactory::new());
    let required = [
        // AC 2
        "paging_covers_directory_exactly",
        "paging_exact_multiple_has_no_empty_page",
        // AC 3
        "hidden_filter_fills_full_pages",
        // AC 5
        "read_respects_bounds",
        "read_directory_is_is_directory",
        // AC 9
        "identity_ignores_spelling",
        "identity_through_symlinked_dir_matches",
        "symlink_identity_uses_link_parent",
        // AC 10
        "non_utf8_names_survive_listing",
    ];
    for case in required {
        assert!(
            !report.was_skipped(case),
            "`{case}` was skipped: {:?}",
            report.skipped
        );
        assert!(report.did_pass(case), "`{case}` did not pass");
    }
}

#[test]
fn environment_directory_is_removed_on_drop() {
    let factory = StdFactory::new();
    let fixture = Fixture::new()
        .dir("a")
        .file("a/x.txt", b"x")
        .denied("locked");
    let env = factory.build(&fixture);
    let root = env.root().to_path_buf();
    assert!(root.join("a/x.txt").is_file(), "fixture was not written");
    drop(env);
    assert!(!root.exists(), "{} was not removed", root.display());
}
