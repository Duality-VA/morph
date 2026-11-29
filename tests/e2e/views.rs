//! Views, render and the template lifecycle (task 10.4).
//!
//! Requirements 10.5, 11.1, 11.2, 11.4, 11.6, 11.7, 11.9.

use morph::message::Msg;
use view_host::template::TemplateMessage;
use view_host::{FrameMessage, ViewChoiceId};
use view_model::field::FieldRef;

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, fixtures, open_path, store_names};

/// A Shell that loaded the two-views Fixture_Plugin and rendered its first
/// Definition.
fn driver() -> HeadlessDriver {
    let mut driver =
        HeadlessDriver::with_plugins(vec![fixtures::two_views_root()]).expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.template.is_some());
    driver
}

fn active(driver: &HeadlessDriver) -> Option<String> {
    driver
        .state()
        .active_view
        .as_ref()
        .map(|address| address.as_str().to_owned())
}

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

/// The template's Display_Order as display names.
fn display_names(driver: &HeadlessDriver) -> Vec<String> {
    let state = driver.state();
    let Some(template) = state.template.as_ref() else {
        return Vec::new();
    };
    template
        .display()
        .entry_ids
        .iter()
        .filter_map(|id| state.store.get(id).map(|entry| entry.name.clone()))
        .collect()
}

/// The switcher keeps the offered order and titles and marks the active view
/// (Requirements 10.5, 11.1).
#[test]
fn the_switcher_keeps_the_offered_order_and_the_active_view() {
    let driver = driver();

    assert_eq!(
        switcher(&driver),
        vec![
            ("two-views.alpha".to_owned(), "Alpha".to_owned(), true),
            ("two-views.beta".to_owned(), "Beta".to_owned(), false),
            ("two-views.fragile".to_owned(), "Fragile".to_owned(), false),
            ("two-views.broken".to_owned(), "Broken".to_owned(), false),
        ]
    );
    assert_eq!(active(&driver).as_deref(), Some("two-views.alpha"));
}

/// An unknown `SwitchView` id changes nothing (Requirement 11.2).
#[test]
fn an_unknown_switch_view_id_changes_nothing() {
    let mut driver = driver();
    let before_views = switcher(&driver);
    let before_active = active(&driver);

    driver.send(Msg::Frame(FrameMessage::ViewChosen(ViewChoiceId::new(
        "two-views.nope",
    ))));

    assert_eq!(switcher(&driver), before_views);
    assert_eq!(active(&driver), before_active);
}

/// A switch activates the chosen view and the switcher follows it
/// (Requirement 11.2).
#[test]
fn a_switch_marks_the_new_view_active() {
    let mut driver = driver();

    driver.send(Msg::Frame(FrameMessage::ViewChosen(ViewChoiceId::new(
        "two-views.beta",
    ))));
    driver.wait_until(|state| {
        state.template.is_some()
            && state
                .active_view
                .as_ref()
                .is_some_and(|address| address.as_str() == "two-views.beta")
            && state
                .frame
                .pane
                .views
                .iter()
                .any(|view| view.active && view.id.as_str() == "two-views.beta")
    });

    let views = switcher(&driver);
    assert!(!views[0].2, "alpha is no longer active");
    assert!(views[1].2, "beta is active");
    assert_eq!(active(&driver).as_deref(), Some("two-views.beta"));
}

/// The remembered view returns when the Location is opened again
/// (Requirement 11.4).
#[test]
fn a_remembered_view_returns_on_reopen() {
    let mut driver = driver();
    driver.send(Msg::Frame(FrameMessage::ViewChosen(ViewChoiceId::new(
        "two-views.beta",
    ))));
    driver.wait_until(|state| {
        state
            .active_view
            .as_ref()
            .is_some_and(|address| address.as_str() == "two-views.beta")
            && state.template.is_some()
    });

    open_path(&mut driver, &fake_path("home/docs"));
    driver.wait_until(|state| state.template.is_some());
    assert_eq!(
        active(&driver).as_deref(),
        Some("two-views.alpha"),
        "another folder starts with its highest-scoring view"
    );

    open_path(&mut driver, &fake_path("home"));
    driver.wait_until(|state| {
        state
            .active_view
            .as_ref()
            .is_some_and(|address| address.as_str() == "two-views.beta")
            && state.template.is_some()
    });
    assert_eq!(active(&driver).as_deref(), Some("two-views.beta"));
}

/// A later definition of the same instance is passed to `keep`, so the user's
/// sort survives (Requirement 11.7).
#[test]
fn a_later_definition_keeps_the_template_state() {
    let mut driver = driver();
    assert!(driver.state().template.is_some(), "create ran first");

    let ascending = display_names(&driver);
    driver.send(Msg::Template(TemplateMessage::HeaderClicked(
        FieldRef::Name,
    )));
    let descending = display_names(&driver);
    assert_ne!(descending, ascending, "the header click reverses the sort");

    let target = driver.responses().len() + 1;
    driver.send(Msg::Frame(FrameMessage::FilterChanged(String::new())));
    driver.wait_for_responses(target);

    assert!(driver.state().template.is_some(), "keep kept the state");
    assert_eq!(
        display_names(&driver),
        descending,
        "keep preserved the user's sort"
    );
}

/// A view change discards the Template_State (Requirement 11.9).
#[test]
fn a_view_change_discards_the_template_state() {
    let mut driver = driver();
    assert!(driver.state().template.is_some());

    let commands = morph::update::update(
        driver.state_mut(),
        Msg::Frame(FrameMessage::ViewChosen(ViewChoiceId::new(
            "two-views.beta",
        ))),
    );
    assert!(
        driver.state().template.is_none(),
        "the switch ends the old instance's template"
    );

    driver.run_commands(commands);
    driver.wait_until(|state| state.template.is_some());
    assert_eq!(active(&driver).as_deref(), Some("two-views.beta"));
}

/// Leaving the Location discards the template and its children
/// (Requirements 11.9, 13.7).
#[test]
fn leaving_the_location_discards_the_template() {
    let mut driver = driver();
    assert!(driver.state().template.is_some());

    open_path(&mut driver, &fake_path("home/docs"));
    assert_eq!(
        driver.state().location.as_ref().map(|path| path.display()),
        Some(fake_path("home/docs").display())
    );
    assert!(driver.state().expanded.is_empty());

    driver.wait_until(|state| state.template.is_some());
    assert!(
        !store_names(&driver).is_empty(),
        "the new Definition built its own template"
    );
}
