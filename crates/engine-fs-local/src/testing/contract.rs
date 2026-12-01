//! The contract suite: [`run_contract_suite`] runs every case against one
//! platform, through a [`FixtureFactory`].
//!
//! The suite wraps the factory's platform in a [`CountingPlatform`] and a
//! [`GatedPlatform`], serves it through a [`LocalFs`](crate::provider::LocalFs),
//! and checks the behaviour that `engine_core::Vfs` promises. A platform
//! conforms when the suite passes with no unexpected skips.
//!
//! # Cases
//!
//! | Case | Needs |
//! |---|---|
//! | `roots_have_ids_kind_and_provider` | `controlled_roots` for exact counts |
//! | `disk_space_reports_volume_and_clamps_free_bytes` | `supports_disk_space` |
//! | `paging_covers_directory_exactly` | |
//! | `paging_exact_multiple_has_no_empty_page` | |
//! | `hidden_filter_fills_full_pages` | |
//! | `symlinks_reported_not_followed` | `symlinks` |
//! | `read_respects_bounds` | |
//! | `read_directory_is_is_directory` | |
//! | `read_zero_bytes_probes_eof` | |
//! | `foreign_provider_path_never_reaches_platform` | |
//! | `missing_path_is_not_found` | |
//! | `denied_path_is_permission_denied` | `permission_denied` |
//! | `identity_ignores_spelling` | |
//! | `identity_through_symlinked_dir_matches` | `symlinks`, `symlink_traversal` |
//! | `symlink_identity_uses_link_parent` | `symlinks` |
//! | `non_utf8_names_survive_listing` | `non_utf8_names` |
//! | `dropped_list_closes_cursor_and_invalidates_token` | |
//! | `watch_recursive_is_unsupported` | |
//! | `watch_of_file_or_missing_path_fails` | |
//! | `watch_denied_is_permission_denied` | `watch`, `permission_denied` |
//! | `watch_reports_isolated_changes` | `watch` |
//! | `watch_event_identity_matches_list` | `watch` |
//! | `watch_merges_a_burst` | `watch` |
//! | `watch_atomic_save_upserts_target` | `watch` |
//! | `watch_reports_hidden_entries` | `watch` |
//! | `watched_dir_removed_ends_stream` | `watch` |
//! | `watched_dir_renamed_ends_stream` | `watch` |
//! | `watch_close_releases_the_platform_watch` | `watch` |
//! | `watch_does_not_block_the_runtime` | `watch` |
//! | `stale_or_mismatched_cursor_is_rejected` | |
//! | `create_dir_returns_entry_matching_stat` | `operations` |
//! | `create_dir_refuses_a_taken_name` | `operations`; `symlinks` for the dangling-link variant |
//! | `create_dir_reports_the_broken_name_rule` | `operations` |
//! | `create_dir_missing_or_file_parent` | `operations` |
//! | `create_dir_foreign_provider_never_reaches_platform` | `operations` |
//! | `create_dir_is_reported_by_the_watch` | `operations`, `watch` |
//! | `rename_returns_an_entry_with_a_new_id` | `operations` |
//! | `rename_never_replaces` | `operations` |
//! | `rename_to_the_same_name_is_a_noop` | `operations` |
//! | `rename_case_only_leaves_one_entry` | `operations` |
//! | `rename_of_a_link_renames_the_link` | `operations`, `symlinks` |
//! | `rename_root_and_missing_path` | `operations` |
//! | `rename_is_reported_by_the_watch_as_renamed` | `operations`, `watch` |
//! | `start_rejects_a_destination_inside_a_source` | `operations` |
//! | `start_rejects_bad_destinations` | `operations` |
//! | `start_collapses_duplicates_and_nesting` | `operations` |
//! | `start_with_no_sources_finishes_at_once` | `operations` |
//! | `copy_into_its_own_folder_keeps_both` | `operations` |
//! | `copy_conflict_names_follow_the_table` | `operations` |
//! | `copy_of_a_tree_is_exact` | `operations` |
//! | `copy_recreates_links_as_links` | `operations`, `symlinks` |
//! | `copy_skips_a_special_file_without_opening_it` | `operations`, `special_files` |
//! | `copy_keeps_the_readonly_flag` | `operations` |
//! | `copy_missing_source_fails_only_that_item` | `operations` |
//! | `operation_finishes_exactly_once_and_last` | `operations` |
//! | `move_on_one_device_is_a_rename` | `operations` |
//! | `move_into_its_own_folder_is_a_noop` | `operations` |
//! | `move_keeps_both_on_conflict` | `operations` |
//! | `move_across_devices_leaves_one_copy` | `operations`, `cross_device` |
//! | `delete_permanently_removes_the_tree` | `operations` |
//! | `delete_permanently_keeps_link_targets` | `operations`, `symlinks` |
//! | `delete_permanently_removes_a_readonly_file` | `operations` |
//! | `trash_removes_the_entry_from_its_folder` | `operations`, `trash` |
//! | `cancel_twice_and_drop_are_harmless` | `operations` |
//! | `write_create_new_writes_the_file_and_returns_its_entry` | `operations` |
//! | `write_create_new_refuses_every_existing_entry` | `operations` |
//! | `write_replace_swaps_the_bytes_and_returns_the_entry` | `operations` |
//! | `write_replace_refuses_missing_folder_and_link_targets` | `operations` |
//! | `write_refuses_invalid_names_without_touching_platform` | `operations` |
//! | `write_enforces_the_one_mib_limit` | `operations` |
//! | `write_foreign_parent_never_reaches_the_platform` | `operations` |
//! | `write_failures_clean_up_and_keep_old_bytes` | `operations`, `faults` |
//!
//! Cases compare entries as sorted names or sets, never by enumeration order.

mod cases;
mod support;

use std::any::Any;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};

use tokio::runtime::{Builder, Runtime};

use crate::testing::{Capabilities, FixtureFactory, SuiteReport};
use support::CaseResult;

/// A capability a case needs. A case whose capability the factory lacks is
/// skipped, not passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Need {
    Symlinks,
    /// The factory can create a symlink *and traverse it*. Windows 11 24H2
    /// and later let an unprivileged process create a symlink but refuse to
    /// traverse it (`ERROR_UNTRUSTED_MOUNT_POINT`, os error 448), so creation
    /// alone is a weaker property than the traversal cases depend on.
    SymlinkTraversal,
    PermissionDenied,
    NonUtf8Names,
    /// The factory's platform can open a working watch and change its tree
    /// while one is open.
    Watch,
    /// The factory's platform implements the file-operation primitives.
    Operations,
    /// The factory can create a special file, such as a FIFO.
    SpecialFiles,
    /// The factory can place a fixture entry on another device.
    CrossDevice,
    /// The factory's platform has a restorable trash.
    Trash,
    /// The factory can inject a platform failure for the write-cleanup case.
    Faults,
    /// The factory's platform implements `PlatformFs::disk_space`.
    DiskSpace,
}

impl Need {
    fn name(self) -> &'static str {
        match self {
            Self::Symlinks => "symlinks",
            Self::SymlinkTraversal => "symlink_traversal",
            Self::PermissionDenied => "permission_denied",
            Self::NonUtf8Names => "non_utf8_names",
            Self::Watch => "watch",
            Self::Operations => "operations",
            Self::SpecialFiles => "special_files",
            Self::CrossDevice => "cross_device",
            Self::Trash => "trash",
            Self::Faults => "faults",
            Self::DiskSpace => "disk_space",
        }
    }

    fn is_met_by<F: FixtureFactory>(self, capabilities: &Capabilities, factory: &F) -> bool {
        match self {
            Self::Symlinks => capabilities.symlinks,
            Self::SymlinkTraversal => capabilities.symlink_traversal,
            Self::PermissionDenied => capabilities.permission_denied,
            Self::NonUtf8Names => capabilities.non_utf8_names,
            Self::Watch => capabilities.watch,
            Self::Operations => capabilities.operations,
            Self::SpecialFiles => capabilities.special_files,
            Self::CrossDevice => capabilities.cross_device,
            Self::Trash => capabilities.trash,
            Self::Faults => capabilities.faults,
            Self::DiskSpace => factory.supports_disk_space(),
        }
    }
}

/// Fails the suite with the name of the case that failed.
fn fail(case: &str, message: &str) -> ! {
    panic!("contract case `{case}` failed: {message}");
}

/// The text of a panic payload, when it has any.
fn panic_text(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "the case panicked".to_owned()
    }
}

/// Runs cases one at a time and records the outcome of each.
struct Runner {
    runtime: Runtime,
    capabilities: Capabilities,
    report: SuiteReport,
}

impl Runner {
    /// Runs `body` unless the factory lacks a capability in `needs`, in which
    /// case the case is recorded as skipped. A failure, or a panic from the
    /// factory or the platform, ends the suite with a panic that names `name`.
    fn case<F: FixtureFactory>(
        &mut self,
        factory: &F,
        name: &'static str,
        needs: &[Need],
        body: impl Future<Output = CaseResult>,
    ) {
        if let Some(missing) = needs
            .iter()
            .find(|n| !n.is_met_by(&self.capabilities, factory))
        {
            self.report.skip(
                name,
                format!(
                    "the factory does not support the `{}` capability",
                    missing.name()
                ),
            );
            return;
        }
        match catch_unwind(AssertUnwindSafe(|| self.runtime.block_on(body))) {
            Ok(Ok(())) => self.report.pass(name),
            Ok(Err(message)) => fail(name, &message),
            Err(payload) => fail(name, &panic_text(payload.as_ref())),
        }
    }
}

/// Registers one case. The case function and the case name are the same
/// identifier.
macro_rules! case {
    ($runner:ident, $factory:ident, [$($need:expr),*], $name:ident) => {
        $runner.case($factory, stringify!($name), &[$($need),*], cases::$name($factory))
    };
}

/// Runs every contract case against the platform that `factory` builds, and
/// reports what ran.
///
/// - A case that passes is listed in [`SuiteReport::passed`].
/// - A case that needs a capability the factory does not report is listed in
///   [`SuiteReport::skipped`] with a reason, and is not counted as passed.
/// - A case that fails ends the suite with a panic whose message starts
///   with ``contract case `<name>` failed``. A panic raised by the factory or the
///   platform during a case gets the same prefix.
///
/// The suite owns a small tokio runtime, so call it from a plain `#[test]`,
/// not from inside another runtime.
///
/// ```
/// use engine_fs_local::testing::{
///     run_contract_suite, Capabilities, FakePlatform, Fault, Fixture, FixtureChange, FixtureEnv,
///     FixtureFactory, FixtureNode,
/// };
///
/// struct Factory;
///
/// impl FixtureFactory for Factory {
///     type Platform = FakePlatform;
///
///     fn build(&self, fixture: &Fixture) -> FixtureEnv<FakePlatform> {
///         let mut builder = FakePlatform::builder();
///         for node in fixture.nodes() {
///             builder = match node {
///                 FixtureNode::Dir { path } => builder.dir(path),
///                 FixtureNode::File { path, bytes, hidden } => {
///                     let builder = builder.file(path, bytes);
///                     if *hidden { builder.hidden(path) } else { builder }
///                 }
///                 FixtureNode::Symlink { path, target } => builder.symlink(path, target),
///                 FixtureNode::Denied { path } => builder.deny(path),
///                 FixtureNode::Special { path } => builder.special(path),
///                 FixtureNode::ReadOnlyFile { path, bytes } => {
///                     builder.file(path, bytes).readonly(path)
///                 }
///                 FixtureNode::OtherDevice { path } => builder.device(path),
///                 FixtureNode::RawName { dir, stem, bytes } => {
///                     builder.file(dir.join(Fixture::raw_name(stem)), bytes)
///                 }
///             };
///         }
///         for (path, space) in fixture.volumes() {
///             builder = builder.volume(path, space.total, space.available);
///         }
///         FixtureEnv::new(builder.build(), FakePlatform::root())
///     }
///
///     fn capabilities(&self) -> Capabilities {
///         Capabilities::all()
///     }
///
///     fn supports_disk_space(&self) -> bool {
///         true
///     }
///
///     fn apply(
///         &self,
///         env: &FixtureEnv<FakePlatform>,
///         change: &FixtureChange,
///     ) -> Result<(), String> {
///         env.platform().apply(change).map_err(|err| err.to_string())
///     }
///
///     fn inject_fault(
///         &self,
///         env: &FixtureEnv<FakePlatform>,
///         fault: Fault,
///     ) -> Result<(), String> {
///         env.platform().inject_fault(fault);
///         Ok(())
///     }
/// }
///
/// let report = run_contract_suite(&Factory);
/// assert!(report.is_complete());
/// ```
pub fn run_contract_suite<F: FixtureFactory>(factory: &F) -> SuiteReport {
    let runtime = match Builder::new_current_thread().enable_time().build() {
        Ok(runtime) => runtime,
        Err(err) => fail("runtime", &format!("cannot build a tokio runtime: {err}")),
    };
    let mut runner = Runner {
        runtime,
        capabilities: factory.capabilities(),
        report: SuiteReport::new(),
    };

    case!(runner, factory, [], roots_have_ids_kind_and_provider);
    case!(runner, factory, [], paging_covers_directory_exactly);
    case!(runner, factory, [], paging_exact_multiple_has_no_empty_page);
    case!(runner, factory, [], hidden_filter_fills_full_pages);
    case!(
        runner,
        factory,
        [Need::Symlinks],
        symlinks_reported_not_followed
    );
    case!(runner, factory, [], read_respects_bounds);
    case!(runner, factory, [], read_directory_is_is_directory);
    case!(runner, factory, [], read_zero_bytes_probes_eof);
    case!(
        runner,
        factory,
        [],
        foreign_provider_path_never_reaches_platform
    );
    case!(runner, factory, [], missing_path_is_not_found);
    case!(
        runner,
        factory,
        [Need::PermissionDenied],
        denied_path_is_permission_denied
    );
    case!(runner, factory, [], identity_ignores_spelling);
    case!(runner, factory, [], stat_agrees_with_list_on_long_paths);
    case!(
        runner,
        factory,
        [Need::Symlinks, Need::SymlinkTraversal],
        identity_through_symlinked_dir_matches
    );
    case!(
        runner,
        factory,
        [Need::Symlinks],
        symlink_identity_uses_link_parent
    );
    case!(
        runner,
        factory,
        [Need::NonUtf8Names],
        non_utf8_names_survive_listing
    );
    case!(
        runner,
        factory,
        [],
        dropped_list_closes_cursor_and_invalidates_token
    );
    case!(runner, factory, [], watch_recursive_is_unsupported);
    case!(runner, factory, [], watch_of_file_or_missing_path_fails);
    case!(
        runner,
        factory,
        [Need::Watch, Need::PermissionDenied],
        watch_denied_is_permission_denied
    );
    case!(
        runner,
        factory,
        [Need::Watch],
        watch_reports_isolated_changes
    );
    case!(
        runner,
        factory,
        [Need::Watch],
        watch_event_identity_matches_list
    );
    case!(runner, factory, [Need::Watch], watch_merges_a_burst);
    case!(
        runner,
        factory,
        [Need::Watch],
        watch_atomic_save_upserts_target
    );
    case!(runner, factory, [Need::Watch], watch_reports_hidden_entries);
    case!(
        runner,
        factory,
        [Need::Watch],
        watched_dir_removed_ends_stream
    );
    case!(
        runner,
        factory,
        [Need::Watch],
        watched_dir_renamed_ends_stream
    );
    case!(
        runner,
        factory,
        [Need::Watch],
        watch_close_releases_the_platform_watch
    );
    case!(
        runner,
        factory,
        [Need::Watch],
        watch_does_not_block_the_runtime
    );
    case!(runner, factory, [], stale_or_mismatched_cursor_is_rejected);

    case!(
        runner,
        factory,
        [Need::Operations],
        create_dir_returns_entry_matching_stat
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        create_dir_refuses_a_taken_name
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        create_dir_reports_the_broken_name_rule
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        create_dir_missing_or_file_parent
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        create_dir_foreign_provider_never_reaches_platform
    );
    case!(
        runner,
        factory,
        [Need::Operations, Need::Watch],
        create_dir_is_reported_by_the_watch
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        rename_returns_an_entry_with_a_new_id
    );
    case!(runner, factory, [Need::Operations], rename_never_replaces);
    case!(
        runner,
        factory,
        [Need::Operations],
        rename_to_the_same_name_is_a_noop
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        rename_case_only_leaves_one_entry
    );
    case!(
        runner,
        factory,
        [Need::Operations, Need::Symlinks],
        rename_of_a_link_renames_the_link
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        rename_root_and_missing_path
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        rename_is_reported_by_the_watch_as_renamed
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        start_rejects_a_destination_inside_a_source
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        start_rejects_bad_destinations
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        start_collapses_duplicates_and_nesting
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        start_with_no_sources_finishes_at_once
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        copy_into_its_own_folder_keeps_both
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        copy_conflict_names_follow_the_table
    );
    case!(runner, factory, [Need::Operations], copy_of_a_tree_is_exact);
    case!(
        runner,
        factory,
        [Need::Operations, Need::Symlinks],
        copy_recreates_links_as_links
    );
    case!(
        runner,
        factory,
        [Need::Operations, Need::SpecialFiles],
        copy_skips_a_special_file_without_opening_it
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        copy_keeps_the_readonly_flag
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        copy_missing_source_fails_only_that_item
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        operation_finishes_exactly_once_and_last
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        move_on_one_device_is_a_rename
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        move_into_its_own_folder_is_a_noop
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        move_keeps_both_on_conflict
    );
    case!(
        runner,
        factory,
        [Need::Operations, Need::CrossDevice],
        move_across_devices_leaves_one_copy
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        delete_permanently_removes_the_tree
    );
    case!(
        runner,
        factory,
        [Need::Operations, Need::Symlinks],
        delete_permanently_keeps_link_targets
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        delete_permanently_removes_a_readonly_file
    );
    case!(
        runner,
        factory,
        [Need::Operations, Need::Trash],
        trash_removes_the_entry_from_its_folder
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        cancel_twice_and_drop_are_harmless
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        write_create_new_writes_the_file_and_returns_its_entry
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        write_create_new_refuses_every_existing_entry
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        write_replace_swaps_the_bytes_and_returns_the_entry
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        write_replace_refuses_missing_folder_and_link_targets
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        write_refuses_invalid_names_without_touching_platform
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        write_enforces_the_one_mib_limit
    );
    case!(
        runner,
        factory,
        [Need::Operations],
        write_foreign_parent_never_reaches_the_platform
    );
    case!(
        runner,
        factory,
        [Need::Operations, Need::Faults],
        write_failures_clean_up_and_keep_old_bytes
    );
    runner.case(
        factory,
        "disk_space_reports_volume_and_clamps_free_bytes",
        &[Need::DiskSpace],
        support::disk_space_reports_volume_and_clamps_free_bytes(factory),
    );

    runner.report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakePlatform, Fault, Fixture, FixtureChange, FixtureEnv, FixtureNode};

    /// Every case, in the order the suite runs them.
    const ALL: [&str; 73] = [
        "roots_have_ids_kind_and_provider",
        "paging_covers_directory_exactly",
        "paging_exact_multiple_has_no_empty_page",
        "hidden_filter_fills_full_pages",
        "symlinks_reported_not_followed",
        "read_respects_bounds",
        "read_directory_is_is_directory",
        "read_zero_bytes_probes_eof",
        "foreign_provider_path_never_reaches_platform",
        "missing_path_is_not_found",
        "denied_path_is_permission_denied",
        "identity_ignores_spelling",
        "stat_agrees_with_list_on_long_paths",
        "identity_through_symlinked_dir_matches",
        "symlink_identity_uses_link_parent",
        "non_utf8_names_survive_listing",
        "dropped_list_closes_cursor_and_invalidates_token",
        "watch_recursive_is_unsupported",
        "watch_of_file_or_missing_path_fails",
        "watch_denied_is_permission_denied",
        "watch_reports_isolated_changes",
        "watch_event_identity_matches_list",
        "watch_merges_a_burst",
        "watch_atomic_save_upserts_target",
        "watch_reports_hidden_entries",
        "watched_dir_removed_ends_stream",
        "watched_dir_renamed_ends_stream",
        "watch_close_releases_the_platform_watch",
        "watch_does_not_block_the_runtime",
        "stale_or_mismatched_cursor_is_rejected",
        "create_dir_returns_entry_matching_stat",
        "create_dir_refuses_a_taken_name",
        "create_dir_reports_the_broken_name_rule",
        "create_dir_missing_or_file_parent",
        "create_dir_foreign_provider_never_reaches_platform",
        "create_dir_is_reported_by_the_watch",
        "rename_returns_an_entry_with_a_new_id",
        "rename_never_replaces",
        "rename_to_the_same_name_is_a_noop",
        "rename_case_only_leaves_one_entry",
        "rename_of_a_link_renames_the_link",
        "rename_root_and_missing_path",
        "rename_is_reported_by_the_watch_as_renamed",
        "start_rejects_a_destination_inside_a_source",
        "start_rejects_bad_destinations",
        "start_collapses_duplicates_and_nesting",
        "start_with_no_sources_finishes_at_once",
        "copy_into_its_own_folder_keeps_both",
        "copy_conflict_names_follow_the_table",
        "copy_of_a_tree_is_exact",
        "copy_recreates_links_as_links",
        "copy_skips_a_special_file_without_opening_it",
        "copy_keeps_the_readonly_flag",
        "copy_missing_source_fails_only_that_item",
        "operation_finishes_exactly_once_and_last",
        "move_on_one_device_is_a_rename",
        "move_into_its_own_folder_is_a_noop",
        "move_keeps_both_on_conflict",
        "move_across_devices_leaves_one_copy",
        "delete_permanently_removes_the_tree",
        "delete_permanently_keeps_link_targets",
        "delete_permanently_removes_a_readonly_file",
        "trash_removes_the_entry_from_its_folder",
        "cancel_twice_and_drop_are_harmless",
        "write_create_new_writes_the_file_and_returns_its_entry",
        "write_create_new_refuses_every_existing_entry",
        "write_replace_swaps_the_bytes_and_returns_the_entry",
        "write_replace_refuses_missing_folder_and_link_targets",
        "write_refuses_invalid_names_without_touching_platform",
        "write_enforces_the_one_mib_limit",
        "write_foreign_parent_never_reaches_the_platform",
        "write_failures_clean_up_and_keep_old_bytes",
        "disk_space_reports_volume_and_clamps_free_bytes",
    ];

    /// The cases that need a capability.
    const NEEDS_CAPABILITY: [&str; 58] = [
        "symlinks_reported_not_followed",
        "denied_path_is_permission_denied",
        "identity_through_symlinked_dir_matches",
        "symlink_identity_uses_link_parent",
        "non_utf8_names_survive_listing",
        "watch_denied_is_permission_denied",
        "watch_reports_isolated_changes",
        "watch_event_identity_matches_list",
        "watch_merges_a_burst",
        "watch_atomic_save_upserts_target",
        "watch_reports_hidden_entries",
        "watched_dir_removed_ends_stream",
        "watched_dir_renamed_ends_stream",
        "watch_close_releases_the_platform_watch",
        "watch_does_not_block_the_runtime",
        "create_dir_returns_entry_matching_stat",
        "create_dir_refuses_a_taken_name",
        "create_dir_reports_the_broken_name_rule",
        "create_dir_missing_or_file_parent",
        "create_dir_foreign_provider_never_reaches_platform",
        "create_dir_is_reported_by_the_watch",
        "rename_returns_an_entry_with_a_new_id",
        "rename_never_replaces",
        "rename_to_the_same_name_is_a_noop",
        "rename_case_only_leaves_one_entry",
        "rename_of_a_link_renames_the_link",
        "rename_root_and_missing_path",
        "rename_is_reported_by_the_watch_as_renamed",
        "start_rejects_a_destination_inside_a_source",
        "start_rejects_bad_destinations",
        "start_collapses_duplicates_and_nesting",
        "start_with_no_sources_finishes_at_once",
        "copy_into_its_own_folder_keeps_both",
        "copy_conflict_names_follow_the_table",
        "copy_of_a_tree_is_exact",
        "copy_recreates_links_as_links",
        "copy_skips_a_special_file_without_opening_it",
        "copy_keeps_the_readonly_flag",
        "copy_missing_source_fails_only_that_item",
        "operation_finishes_exactly_once_and_last",
        "move_on_one_device_is_a_rename",
        "move_into_its_own_folder_is_a_noop",
        "move_keeps_both_on_conflict",
        "move_across_devices_leaves_one_copy",
        "delete_permanently_removes_the_tree",
        "delete_permanently_keeps_link_targets",
        "delete_permanently_removes_a_readonly_file",
        "trash_removes_the_entry_from_its_folder",
        "cancel_twice_and_drop_are_harmless",
        "write_create_new_writes_the_file_and_returns_its_entry",
        "write_create_new_refuses_every_existing_entry",
        "write_replace_swaps_the_bytes_and_returns_the_entry",
        "write_replace_refuses_missing_folder_and_link_targets",
        "write_refuses_invalid_names_without_touching_platform",
        "write_enforces_the_one_mib_limit",
        "write_foreign_parent_never_reaches_the_platform",
        "write_failures_clean_up_and_keep_old_bytes",
        "disk_space_reports_volume_and_clamps_free_bytes",
    ];

    /// A factory over `FakePlatform` that reports the capabilities it is given.
    struct Factory {
        capabilities: Capabilities,
        /// Build an empty tree whatever the fixture says, to make cases fail.
        ignore_fixture: bool,
        /// Batch-size pattern of the fake cursor. Empty means "as many as asked".
        batch_sizes: Vec<usize>,
        /// Whether enumerated entries carry metadata.
        with_metadata: bool,
        /// Whether the case that queries capacity runs.
        supports_disk_space: bool,
    }

    impl FixtureFactory for Factory {
        type Platform = FakePlatform;

        fn build(&self, fixture: &Fixture) -> FixtureEnv<FakePlatform> {
            let mut builder = FakePlatform::builder()
                .batch_sizes(self.batch_sizes.iter().copied())
                .with_metadata(self.with_metadata);
            for node in fixture.nodes().iter().filter(|_| !self.ignore_fixture) {
                builder = match node {
                    FixtureNode::Dir { path } => builder.dir(path),
                    FixtureNode::File {
                        path,
                        bytes,
                        hidden,
                    } => {
                        let builder = builder.file(path, bytes);
                        if *hidden {
                            builder.hidden(path)
                        } else {
                            builder
                        }
                    }
                    FixtureNode::Symlink { path, target } => builder.symlink(path, target),
                    FixtureNode::Denied { path } => builder.deny(path),
                    FixtureNode::Special { path } => builder.special(path),
                    FixtureNode::ReadOnlyFile { path, bytes } => {
                        builder.file(path, bytes).readonly(path)
                    }
                    FixtureNode::OtherDevice { path } => builder.device(path),
                    FixtureNode::RawName { dir, stem, bytes } => {
                        builder.file(dir.join(Fixture::raw_name(stem)), bytes)
                    }
                };
            }
            if !self.ignore_fixture {
                for (path, space) in fixture.volumes() {
                    builder = builder.volume(path, space.total, space.available);
                }
            }
            FixtureEnv::new(builder.build(), FakePlatform::root())
        }

        fn capabilities(&self) -> Capabilities {
            self.capabilities
        }

        fn supports_disk_space(&self) -> bool {
            self.supports_disk_space
        }

        fn apply(
            &self,
            env: &FixtureEnv<FakePlatform>,
            change: &FixtureChange,
        ) -> Result<(), String> {
            env.platform().apply(change).map_err(|err| err.to_string())
        }

        fn inject_fault(&self, env: &FixtureEnv<FakePlatform>, fault: Fault) -> Result<(), String> {
            env.platform().inject_fault(fault);
            Ok(())
        }
    }

    fn factory(capabilities: Capabilities) -> Factory {
        Factory {
            capabilities,
            ignore_fixture: false,
            batch_sizes: Vec::new(),
            with_metadata: true,
            supports_disk_space: true,
        }
    }

    #[test]
    fn every_case_runs_and_passes_against_the_fake() {
        let report = run_contract_suite(&factory(Capabilities::all()));
        assert_eq!(report.passed, ALL);
        assert!(report.is_complete(), "skipped: {:?}", report.skipped);
    }

    #[test]
    fn a_missing_capability_skips_the_case_with_a_reason() {
        let mut limited = factory(Capabilities::none());
        limited.supports_disk_space = false;
        let report = run_contract_suite(&limited);

        let skipped: Vec<&str> = report.skipped.iter().map(|(name, _)| *name).collect();
        assert_eq!(skipped, NEEDS_CAPABILITY, "skipped cases, in run order");
        for (name, reason) in &report.skipped {
            assert!(!reason.is_empty(), "{name} has no reason");
            assert!(!report.did_pass(name), "{name} was counted as passed");
        }
        assert_eq!(report.passed.len(), ALL.len() - NEEDS_CAPABILITY.len());
        assert!(!report.is_complete());
    }

    /// Creating a symlink is not the same as traversing one: Windows 11 24H2+
    /// lets an unprivileged process create a symlink but refuses to traverse
    /// it. A factory that can create but not traverse skips only the case
    /// that travels *through* a symlink; the two cases that only stat the
    /// link still run.
    #[test]
    fn missing_symlink_traversal_skips_only_the_traversal_case() {
        let caps = Capabilities {
            symlinks: true,
            symlink_traversal: false,
            ..Capabilities::none()
        };
        let report = run_contract_suite(&factory(caps));

        assert!(report.did_pass("symlinks_reported_not_followed"));
        assert!(report.did_pass("symlink_identity_uses_link_parent"));
        assert!(report.was_skipped("identity_through_symlinked_dir_matches"));
        assert!(
            !report.did_pass("identity_through_symlinked_dir_matches"),
            "a skipped case is not counted as passed"
        );
    }

    #[test]
    #[should_panic(expected = "contract case `paging_covers_directory_exactly` failed")]
    fn a_failing_case_panics_with_its_name() {
        let broken = Factory {
            ignore_fixture: true,
            ..factory(Capabilities::all())
        };
        let _ = run_contract_suite(&broken);
    }

    #[test]
    fn suite_passes_with_odd_batches_and_no_enumeration_metadata() {
        let awkward = Factory {
            batch_sizes: vec![1, 3, 7],
            with_metadata: false,
            ..factory(Capabilities::all())
        };
        let report = run_contract_suite(&awkward);
        assert_eq!(report.passed, ALL);
        assert!(report.is_complete(), "skipped: {:?}", report.skipped);
    }
}
