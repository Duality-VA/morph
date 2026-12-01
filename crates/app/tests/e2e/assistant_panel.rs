//! Filled by task 6.12: the Panel e2e scenario.
//!
//! Requirements 3.4, 3.5, 3.9, 3.12, 4.3 and 6.3: open and close, retain the
//! panel's work, persist and restore its width and open state, move focus, and
//! prove the panel causes no `Vfs` or network activity.

use std::path::Path;

use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::assistant::{PanelFocus, PanelMessage, PanelScreen};
use view_host::frame::keymap::{KeyChord, KeyName, Mods};

use crate::support::driver::HeadlessDriver;

fn toggle() -> Msg {
    Msg::Frame(FrameMessage::Assistant(PanelMessage::Toggle))
}

fn tab() -> Msg {
    Msg::Frame(FrameMessage::Key {
        chord: KeyChord {
            key: KeyName::Tab,
            mods: Mods::default(),
        },
        repeat: false,
        captured: false,
    })
}

fn settings_path(driver: &HeadlessDriver) -> std::path::PathBuf {
    driver.config_root().join("settings.toml")
}

fn write_settings(path: &Path, text: &str) {
    std::fs::write(path, text).expect("the test writes its own settings file");
}

fn stored(driver: &HeadlessDriver) -> morph::settings::Settings {
    let text = std::fs::read_to_string(settings_path(driver)).expect("the settings file");
    morph::settings::parse(&text).expect("the settings file parses")
}

#[test]
fn the_panel_opens_closes_retains_its_work_and_persists() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.boot();
    let vfs_before = driver.vfs_log().calls().len();

    assert!(!driver.state().frame.assistant.open);
    assert_eq!(driver.state().frame.assistant.focus, PanelFocus::Outside);

    driver.send(toggle());
    assert!(driver.state().frame.assistant.open);
    assert!(
        driver.state().frame.assistant.focus.is_inside(),
        "opening moves focus into the panel"
    );
    assert_eq!(driver.state().frame.assistant.focus, PanelFocus::Header);
    assert!(stored(&driver).assistant.open, "the open state is stored");

    // Give the panel some work to retain.
    driver.state_mut().frame.assistant.screen = PanelScreen::Chat;
    driver.state_mut().frame.assistant.composer = "summarise this folder".to_owned();
    driver.state_mut().frame.assistant.transcript_scroll.anchor = 12;
    driver.state_mut().frame.assistant.setup = Some(Default::default());

    driver.send(Msg::Frame(FrameMessage::Assistant(PanelMessage::Close)));
    assert!(!driver.state().frame.assistant.open);
    assert_eq!(driver.state().frame.assistant.focus, PanelFocus::Outside);
    assert_eq!(driver.state().frame.assistant.screen, PanelScreen::Chat);
    assert!(!stored(&driver).assistant.open);

    driver.send(toggle());
    assert!(driver.state().frame.assistant.open);
    assert_eq!(driver.state().frame.assistant.screen, PanelScreen::Chat);
    assert_eq!(
        driver.state().frame.assistant.composer,
        "summarise this folder"
    );
    assert_eq!(driver.state().frame.assistant.transcript_scroll.anchor, 12);
    assert!(driver.state().frame.assistant.setup.is_some());
    assert_eq!(
        driver.state().frame.assistant.focus,
        PanelFocus::Composer,
        "opening Chat focuses the composer"
    );

    assert_eq!(
        driver.vfs_log().calls().len(),
        vfs_before,
        "the panel must cause no Vfs call"
    );
    assert!(
        driver.vfs_calls_on_driving_thread().is_empty(),
        "the panel must not touch the engine on the update thread"
    );
}

#[test]
fn a_drag_clamps_the_width_and_stores_it_on_release() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.boot();
    let vfs_before = driver.vfs_log().calls().len();

    driver.send(toggle());
    driver.send(Msg::Frame(FrameMessage::Assistant(
        PanelMessage::DividerPressed,
    )));
    driver.send(Msg::Frame(FrameMessage::Assistant(
        PanelMessage::DividerMoved { width: 4_000 },
    )));
    assert_eq!(
        driver.state().frame.assistant.stored_width,
        view_host::frame::assistant::PANEL_MAX_WIDTH
    );
    driver.send(Msg::Frame(FrameMessage::Assistant(
        PanelMessage::DividerMoved { width: 1 },
    )));
    assert_eq!(
        driver.state().frame.assistant.stored_width,
        view_host::frame::assistant::PANEL_MIN_WIDTH
    );
    driver.send(Msg::Frame(FrameMessage::Assistant(
        PanelMessage::DividerMoved { width: 420 },
    )));
    driver.send(Msg::Frame(FrameMessage::Assistant(PanelMessage::DragEnded)));

    assert_eq!(driver.state().frame.assistant.stored_width, 420);
    assert_eq!(stored(&driver).assistant.width, 420);
    assert_eq!(
        driver.vfs_log().calls().len(),
        vfs_before,
        "a width drag is settings-only"
    );
}

#[test]
fn start_restores_the_open_state_and_clamps_the_stored_width() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    write_settings(
        &settings_path(&driver),
        "[assistant]\nopen = true\nwidth = 9999\n",
    );

    driver.boot();

    assert!(driver.state().frame.assistant.open);
    assert_eq!(
        driver.state().frame.assistant.stored_width,
        view_host::frame::assistant::PANEL_MAX_WIDTH
    );
    assert_eq!(
        driver.state().settings.assistant.width,
        view_host::frame::assistant::PANEL_MAX_WIDTH
    );
    assert!(
        driver.vfs_calls_on_driving_thread().is_empty(),
        "restoring the panel performs no engine work"
    );
}

#[test]
fn tab_cycles_all_four_regions_while_the_panel_is_open() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.boot();
    driver.send(toggle());

    // Open on Empty focuses the header; Tab then leaves the panel for Sidebar.
    assert_eq!(driver.state().frame.assistant.focus, PanelFocus::Header);
    assert!(driver.state().frame.assistant.open);

    driver.send(tab());
    assert_eq!(
        driver.state().frame.assistant.focus,
        PanelFocus::Outside,
        "Tab leaves the panel"
    );
    assert_eq!(
        driver.state().frame.focus,
        view_host::frame::state::FocusRegion::Sidebar
    );

    driver.send(tab());
    assert_eq!(
        driver.state().frame.focus,
        view_host::frame::state::FocusRegion::PathBar
    );
    driver.send(tab());
    assert_eq!(
        driver.state().frame.focus,
        view_host::frame::state::FocusRegion::ViewArea
    );
    driver.send(tab());
    assert!(
        driver.state().frame.assistant.focus.is_inside(),
        "the fourth Tab enters the panel"
    );
    assert!(driver.state().frame.assistant.open, "focus never closes it");
}
