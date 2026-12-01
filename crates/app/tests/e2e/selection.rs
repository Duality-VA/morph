//! Automatic view selection, switcher order and session choice with the
//! shipped plugins (Requirement 27).
//!
//! The driver boots over the Repository_Root's `plugins/`, so the Runtime
//! loads both shipped plugins and no stand-in (27.7).

use morph::message::Msg;
use view_host::{FrameMessage, ViewChoiceId};

use crate::support::demo;
use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, open_path};

/// A Shell that loaded both shipped plugins from the repository.
fn driver() -> HeadlessDriver {
    let mut driver =
        HeadlessDriver::over_platform(demo::demo_platform(), vec![demo::repo_plugins()])
            .expect("a driver over the shipped plugins");
    driver.boot();
    driver
}

/// The active view's address.
fn active(driver: &HeadlessDriver) -> Option<String> {
    driver
        .state()
        .active_view
        .as_ref()
        .map(|address| address.as_str().to_owned())
}

/// The switcher's rows as `(address, title, active)`.
fn switcher(driver: &HeadlessDriver) -> Vec<(String, String, bool)> {
    driver
        .state()
        .frame
        .pane
        .views
        .iter()
        .map(|view| (view.id.as_str().to_owned(), view.title.clone(), view.active))
        .collect()
}

/// The offered views as `(address, score)`.
fn offered(driver: &HeadlessDriver) -> Vec<(String, f64)> {
    driver
        .state()
        .offered
        .iter()
        .map(|view| (view.address.as_str().to_owned(), view.score))
        .collect()
}

/// Opens `relative` and waits until `address` is the active view and its
/// Definition has been rendered.
fn open_and_wait(driver: &mut HeadlessDriver, relative: &str, address: &str) {
    open_path(driver, &fake_path(relative));
    driver.wait_until(|state| {
        state
            .active_view
            .as_ref()
            .is_some_and(|active| active.as_str() == address)
            && state.template.is_some()
    });
    assert_eq!(active(driver).as_deref(), Some(address));
}

/// Chooses `id` in the switcher and waits for it to render.
fn choose(driver: &mut HeadlessDriver, id: &str) {
    driver.send(Msg::Frame(FrameMessage::ViewChosen(ViewChoiceId::new(id))));
    driver.wait_until(|state| {
        state
            .active_view
            .as_ref()
            .is_some_and(|active| active.as_str() == id)
            && state.template.is_some()
    });
    assert_eq!(active(driver).as_deref(), Some(id));
}

/// With both shipped plugins loaded, the Notes_Fixture selects `notes.cards`
/// (Requirement 27.1).
#[test]
fn the_notes_fixture_selects_notes_cards() {
    let mut driver = driver();

    open_and_wait(&mut driver, "home/notes", "notes.cards");

    assert_eq!(
        offered(&driver).first(),
        Some(&("notes.cards".to_owned(), 60.0)),
        "notes.cards scores 60 on an all-markdown sample"
    );
}

/// The Mixed_Fixture selects `default-explorer.details` (Requirement 27.2).
#[test]
fn the_mixed_fixture_selects_details() {
    let mut driver = driver();

    open_and_wait(&mut driver, "home/mixed", "default-explorer.details");

    assert_eq!(
        offered(&driver).first(),
        Some(&("default-explorer.details".to_owned(), 1.0)),
        "each default view scores 1, so the address tie-break decides"
    );

    let template = driver
        .state()
        .template
        .as_ref()
        .expect("the details template is active");
    assert_eq!(
        template.display().entry_ids.len(),
        7,
        "the Mixed_Fixture has seven entries"
    );
    let names: Vec<String> = template
        .display()
        .entry_ids
        .iter()
        .filter_map(|id| driver.state().store.get(id).map(|entry| entry.name.clone()))
        .collect();
    assert_eq!(
        names.first().map(String::as_str),
        Some("sub"),
        "folders_first puts the subdirectory first"
    );
}

/// A half-Markdown folder selects the notes view: `matches` scores 60 at
/// exactly half, and the default view scores 1 (Requirement 20.4, 27.1).
#[test]
fn a_half_markdown_folder_selects_notes_cards() {
    let mut driver = driver();
    open_and_wait(&mut driver, "home/half", "notes.cards");
    assert_eq!(
        offered(&driver).first(),
        Some(&("notes.cards".to_owned(), 60.0)),
        "half Markdown scores 60 and wins over the default view's 1"
    );
}

/// The switcher lists `notes.cards` first and then the default views in
/// address order (Requirement 27.3).
#[test]
fn the_switcher_lists_cards_then_details_icons_tree_for_the_notes_fixture() {
    let mut driver = driver();
    open_and_wait(&mut driver, "home/notes", "notes.cards");

    assert_eq!(
        switcher(&driver),
        vec![
            ("notes.cards".to_owned(), "Notes".to_owned(), true),
            (
                "default-explorer.details".to_owned(),
                "Details".to_owned(),
                false
            ),
            (
                "default-explorer.icons".to_owned(),
                "Icons".to_owned(),
                false
            ),
            ("default-explorer.tree".to_owned(), "Tree".to_owned(), false),
        ],
        "score descending, then ViewAddress ascending"
    );
}

/// A chosen view is shown at once and returns after leaving and reopening the
/// Location (Requirements 27.4, 27.5).
#[test]
fn a_chosen_view_is_remembered_after_leaving_and_returning() {
    let mut driver = driver();
    open_and_wait(&mut driver, "home/notes", "notes.cards");

    choose(&mut driver, "default-explorer.icons");
    assert_eq!(active(&driver).as_deref(), Some("default-explorer.icons"));

    open_and_wait(&mut driver, "home/mixed", "default-explorer.details");
    open_and_wait(&mut driver, "home/notes", "default-explorer.icons");
    assert_eq!(
        active(&driver).as_deref(),
        Some("default-explorer.icons"),
        "the remembered view returns on reopen"
    );
}

/// A choice in one Location leaves every other Location's choice unchanged
/// (Requirement 27.6).
#[test]
fn a_choice_in_one_location_leaves_other_locations_unchanged() {
    let mut driver = driver();

    open_and_wait(&mut driver, "home/notes", "notes.cards");
    choose(&mut driver, "default-explorer.tree");

    open_and_wait(&mut driver, "home/mixed", "default-explorer.details");
    assert_eq!(
        active(&driver).as_deref(),
        Some("default-explorer.details"),
        "the notes choice did not change the mixed folder"
    );

    choose(&mut driver, "default-explorer.icons");

    open_and_wait(&mut driver, "home/notes", "default-explorer.tree");
    open_and_wait(&mut driver, "home/mixed", "default-explorer.icons");
}

/// The selection tests run on the shipped plugins, and no stand-in
/// (Requirement 27.7).
#[test]
fn selection_runs_on_the_shipped_plugins() {
    let driver = driver();

    let mut ids: Vec<String> = driver
        .state()
        .plugin
        .as_ref()
        .expect("the plugin runtime")
        .plugins()
        .into_iter()
        .map(|plugin| plugin.id.as_str().to_owned())
        .collect();
    ids.sort();

    assert_eq!(
        ids,
        vec!["default-explorer".to_owned(), "notes".to_owned()],
        "the loaded ids are exactly the two shipped plugins"
    );
}
