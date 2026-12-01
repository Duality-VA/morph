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
            // `StdPlatform` keeps the SPI default, which is `Unsupported`.
            "disk_space_reports_volume_and_clamps_free_bytes" => true,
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
            // `StdPlatform` keeps the default `Unsupported` body for every
            // operation method, so its factory reports `operations: false`.
            "create_dir_returns_entry_matching_stat"
            | "create_dir_refuses_a_taken_name"
            | "create_dir_reports_the_broken_name_rule"
            | "create_dir_missing_or_file_parent"
            | "create_dir_foreign_provider_never_reaches_platform"
            | "create_dir_is_reported_by_the_watch"
            | "rename_returns_an_entry_with_a_new_id"
            | "rename_never_replaces"
            | "rename_to_the_same_name_is_a_noop"
            | "rename_case_only_leaves_one_entry"
            | "rename_of_a_link_renames_the_link"
            | "rename_root_and_missing_path"
            | "rename_is_reported_by_the_watch_as_renamed"
            | "start_rejects_a_destination_inside_a_source"
            | "start_rejects_bad_destinations"
            | "start_collapses_duplicates_and_nesting"
            | "start_with_no_sources_finishes_at_once"
            | "copy_into_its_own_folder_keeps_both"
            | "copy_conflict_names_follow_the_table"
            | "copy_of_a_tree_is_exact"
            | "copy_recreates_links_as_links"
            | "copy_skips_a_special_file_without_opening_it"
            | "copy_keeps_the_readonly_flag"
            | "copy_missing_source_fails_only_that_item"
            | "operation_finishes_exactly_once_and_last"
            | "move_on_one_device_is_a_rename"
            | "move_into_its_own_folder_is_a_noop"
            | "move_keeps_both_on_conflict"
            | "move_across_devices_leaves_one_copy"
            | "delete_permanently_removes_the_tree"
            | "delete_permanently_keeps_link_targets"
            | "delete_permanently_removes_a_readonly_file"
            | "trash_removes_the_entry_from_its_folder"
            | "cancel_twice_and_drop_are_harmless"
            | "write_create_new_writes_the_file_and_returns_its_entry"
            | "write_create_new_refuses_every_existing_entry"
            | "write_replace_swaps_the_bytes_and_returns_the_entry"
            | "write_replace_refuses_missing_folder_and_link_targets"
            | "write_refuses_invalid_names_without_touching_platform"
            | "write_enforces_the_one_mib_limit"
            | "write_foreign_parent_never_reaches_the_platform"
            | "write_failures_clean_up_and_keep_old_bytes" => !capabilities.operations,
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
