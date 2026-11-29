//! Where the Fixture_Plugins the e2e suite loads live.

use std::path::{Path, PathBuf};

/// The repository's `tests/e2e/fixtures/plugins` directory.
#[must_use]
pub fn plugins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/e2e/fixtures/plugins")
}

/// The first Plugin_Directory: one `fixture-list` plugin.
#[must_use]
pub fn first_root() -> PathBuf {
    plugins().join("first")
}

/// The second Plugin_Directory: the same plugin id again, to exercise the
/// duplicate-id rule (Requirement 10.4).
#[must_use]
pub fn second_root() -> PathBuf {
    plugins().join("second")
}

/// A Plugin_Directory that does not exist (Requirement 10.3).
#[must_use]
pub fn missing_root() -> PathBuf {
    plugins().join("not-a-directory")
}

/// The root of the `data-probe` Fixture_Plugin (Requirement 9.8).
#[must_use]
pub fn data_probe_root() -> PathBuf {
    plugins().join("data-probe")
}

/// The root of the `two-views` Fixture_Plugin (Requirements 10.5, 11.2).
#[must_use]
pub fn two_views_root() -> PathBuf {
    plugins().join("two-views")
}

/// The root of the `tree` Fixture_Plugin (Requirement 13).
#[must_use]
pub fn tree_root() -> PathBuf {
    plugins().join("tree")
}

/// The root of the `scraper` Fixture_Plugin (Requirement 21).
#[must_use]
pub fn scraper_root() -> PathBuf {
    plugins().join("scraper")
}

/// The root of the `raising-render` Fixture_Plugin, whose `render` always
/// raises (Requirement 26.12).
#[must_use]
pub fn raising_render_root() -> PathBuf {
    plugins().join("raising-render")
}

/// The root of the `slow-render` Fixture_Plugin, whose render blocks in a
/// `require` read the teardown test hangs (Requirement 3.7).
#[must_use]
pub fn slow_root() -> PathBuf {
    plugins().join("slow")
}

/// One Fixture_Plugin directory inside a root.
#[must_use]
pub fn fixture(id: &str) -> PathBuf {
    plugins().join(id)
}
