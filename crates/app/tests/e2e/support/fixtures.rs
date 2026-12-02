//! Where the Fixture_Plugins the e2e suite loads live.

use std::path::{Path, PathBuf};

/// The repository's `tests/e2e/fixtures/plugins` directory.
#[must_use]
pub fn plugins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/e2e/fixtures/plugins")
}

/// The first Plugin_Directory: one `fixture-list` plugin.
#[must_use]
pub fn first_root() -> PathBuf {
    fixture("first")
}

/// The second Plugin_Directory: the same plugin id again, to exercise the
/// duplicate-id rule (Requirement 10.4).
#[must_use]
pub fn second_root() -> PathBuf {
    fixture("second")
}

/// A Plugin_Directory that does not exist (Requirement 10.3).
#[must_use]
pub fn missing_root() -> PathBuf {
    plugins().join("not-a-directory")
}

/// The root of the `data-probe` Fixture_Plugin (Requirement 9.8).
#[must_use]
pub fn data_probe_root() -> PathBuf {
    fixture("data-probe")
}

/// The root of the `two-views` Fixture_Plugin (Requirements 10.5, 11.2).
#[must_use]
pub fn two_views_root() -> PathBuf {
    fixture("two-views")
}

/// The root of the `tree` Fixture_Plugin (Requirement 13).
#[must_use]
pub fn tree_root() -> PathBuf {
    fixture("tree")
}

/// The root of the `scraper` Fixture_Plugin (Requirement 21).
#[must_use]
pub fn scraper_root() -> PathBuf {
    fixture("scraper")
}

/// The root of the `permissions` Fixture_Plugin, which declares and uses
/// `hidden_entries` (Requirement 47).
#[must_use]
pub fn permissions_root() -> PathBuf {
    fixture("permissions")
}

/// The root of the `buttons` Fixture_Plugin, a table whose Row_Button_Column
/// opens a row's entry in the editor (Requirement 49.10).
#[must_use]
pub fn buttons_root() -> PathBuf {
    fixture("buttons")
}

/// The root of the `games` Fixture_Plugin, whose cards show a poster `file`
/// field (Requirement 32.6).
#[must_use]
pub fn games_root() -> PathBuf {
    fixture("games")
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
    fixture("slow")
}

/// One Fixture_Plugin directory inside a root.
#[must_use]
pub fn fixture(id: &str) -> PathBuf {
    plugins().join(id)
}
