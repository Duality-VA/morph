//! Hidden entries and the name filter (task 9.3).
//!
//! Requirements 9.1, 9.2, 9.3, 9.4, 9.5, 9.9.

use engine_core::RootKind;
use engine_fs_local::testing::FakePlatform;
use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::toolbar::ToolbarControl;

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, open_path, store_entry, store_names};

/// A Home folder with one plain file, one hidden file and one folder.
fn platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("home")
        .file("home/notes.txt", b"notes")
        .file("home/.secret", b"hidden")
        .hidden("home/.secret")
        .dir("home/docs")
        .file("home/docs/report.pdf", b"%PDF-1.4")
        .add_root("home", None, RootKind::Home)
        .build()
}

fn driver() -> HeadlessDriver {
    let mut driver = HeadlessDriver::over_platform(platform(), Vec::new()).expect("a driver");
    driver.boot();
    driver
}

fn toggle_hidden(driver: &mut HeadlessDriver) {
    driver.send(Msg::Frame(FrameMessage::Toolbar(
        ToolbarControl::ShowHidden,
    )));
}

/// The stored display names, sorted, so the assertion does not depend on the
/// provider's enumeration order (Requirement 26.13).
fn sorted_names(driver: &HeadlessDriver) -> Vec<String> {
    let mut names = store_names(driver);
    names.sort();
    names
}

/// The listing count follows the Visible location entries (Requirement 9.5).
fn assert_count(driver: &HeadlessDriver) {
    assert_eq!(
        driver.state().frame.pane.listing.item_count,
        driver.state().store.entries().len() as u64,
        "the status bar count must equal the visible entries"
    );
}

/// Hidden entries stay in the Shell_Entry_List and out of the store while
/// show-hidden is off (Requirements 9.2, 9.6).
#[test]
fn hidden_entries_are_listed_but_not_stored_while_show_hidden_is_off() {
    let driver = driver();

    assert!(
        driver
            .state()
            .entries
            .location
            .iter()
            .any(|(_, entry)| entry.display_name == ".secret"),
        "the Shell_Entry_List keeps the hidden entry"
    );
    assert_eq!(sorted_names(&driver), ["docs", "notes.txt"]);
    assert_eq!(driver.state().frame.pane.listing.item_count, 2);
    assert_count(&driver);
}

/// Toggling show-hidden adds the hidden entry with no filesystem call
/// (Requirements 9.1, 9.2).
#[test]
fn show_hidden_adds_the_hidden_entry_without_a_filesystem_call() {
    let mut driver = driver();
    let calls = driver.vfs_log().calls().len();

    toggle_hidden(&mut driver);

    assert_eq!(
        driver.vfs_log().calls().len(),
        calls,
        "toggling hidden must not call the engine"
    );
    assert!(driver.state().filters.show_hidden);
    assert_eq!(sorted_names(&driver), [".secret", "docs", "notes.txt"]);
    assert_eq!(driver.state().frame.pane.listing.item_count, 3);
    assert_count(&driver);
}

/// The name filter keeps only matching display names (Requirement 9.3).
#[test]
fn the_name_filter_keeps_only_matching_entries() {
    let mut driver = driver();

    driver.send(Msg::Frame(FrameMessage::FilterChanged("NOTE".to_owned())));

    assert_eq!(driver.state().filters.name, "NOTE");
    assert_eq!(sorted_names(&driver), ["notes.txt"]);
    assert_count(&driver);
}

/// The hidden rule and the name filter combine (Requirement 9.4).
#[test]
fn the_hidden_rule_and_the_name_filter_combine() {
    let mut driver = driver();

    toggle_hidden(&mut driver);
    driver.send(Msg::Frame(FrameMessage::FilterChanged("sec".to_owned())));
    assert_eq!(sorted_names(&driver), [".secret"]);

    toggle_hidden(&mut driver);
    assert!(
        store_names(&driver).is_empty(),
        "the hidden entry is filtered twice"
    );
    assert_eq!(driver.state().frame.pane.listing.item_count, 0);
    assert_count(&driver);
}

/// A navigation clears the name filter and keeps show-hidden
/// (Requirement 9.9).
#[test]
fn a_navigation_clears_the_filter_and_keeps_show_hidden() {
    let mut driver = driver();

    toggle_hidden(&mut driver);
    driver.send(Msg::Frame(FrameMessage::FilterChanged("notes".to_owned())));
    assert_eq!(sorted_names(&driver), ["notes.txt"]);

    let docs = fake_path("home/docs");
    open_path(&mut driver, &docs);

    assert_eq!(driver.state().location.as_ref(), Some(&docs));
    assert!(driver.state().filters.show_hidden, "show-hidden is kept");
    assert_eq!(driver.state().filters.name, "", "the filter is cleared");
    assert!(
        driver.state().frame.pane.filter.is_empty(),
        "the Frame clears its filter text on Navigated"
    );
    assert_eq!(sorted_names(&driver), ["report.pdf"]);
}

/// The store holds only Visible entries; hidden ones are in the entry list
/// alone until show-hidden is on (Requirement 9.6).
#[test]
fn the_store_is_a_strict_subset_of_the_entry_list() {
    let mut driver = driver();
    toggle_hidden(&mut driver);

    let listed: Vec<String> = driver
        .state()
        .entries
        .location
        .iter()
        .map(|(_, entry)| entry.display_name.clone())
        .collect();
    let stored = store_names(&driver);

    assert!(
        stored.iter().all(|name| listed.contains(name)),
        "every stored entry is listed"
    );
    assert!(store_entry(&driver, ".secret").is_some());
}
