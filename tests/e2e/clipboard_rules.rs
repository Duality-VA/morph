//! Clipboard examples (task 15.2).
//!
//! Requirements 16.1, 16.2, 16.3, 16.4, 16.7, 16.8.

use engine_core::RootKind;
use engine_fs_local::testing::FakePlatform;
use morph::message::Msg;
use view_host::frame::keymap::{KeyChord, KeyName, Mods};
use view_host::frame::state::ClipboardState;
use view_host::frame::toolbar::ToolbarControl;
use view_host::{ClipboardMode, FrameMessage};
use view_model::action::SessionId as StoreSessionId;

use crate::support::driver::HeadlessDriver;
use crate::support::fixtures;

fn platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("home")
        .file("home/alpha.txt", b"alpha")
        .file("home/beta.txt", b"beta")
        .dir("home/docs")
        .add_root("home", None, RootKind::Home)
        .build()
}

fn driver() -> HeadlessDriver {
    let mut driver =
        HeadlessDriver::over_platform(platform(), vec![fixtures::tree_root()]).expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.template.is_some());
    driver
}

/// Sends a Ctrl chord through the focus query, which is the path a TextWins
/// binding takes (Ctrl+A, Ctrl+C, Ctrl+X, Ctrl+V).
fn ctrl(driver: &mut HeadlessDriver, key: char) {
    driver.send(Msg::Frame(FrameMessage::TextFocusResolved {
        chord: KeyChord {
            key: KeyName::Char(key),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        },
        focused: false,
    }));
}

fn select_all(driver: &mut HeadlessDriver) {
    ctrl(driver, 'a');
}

fn store_ids(driver: &HeadlessDriver) -> Vec<StoreSessionId> {
    driver
        .state()
        .store
        .entries()
        .iter()
        .map(|entry| entry.id.clone())
        .collect()
}

/// Copy sets the mode, the resolved paths and the frame's clipboard state
/// (Requirements 16.1, 16.3).
#[test]
fn copy_sets_the_mode_and_the_paths() {
    let mut driver = driver();
    select_all(&mut driver);

    ctrl(&mut driver, 'c');

    let clipboard = &driver.state().clipboard;
    assert_eq!(clipboard.mode, Some(ClipboardMode::Copy));
    let mut expected: Vec<String> = driver
        .state()
        .entries
        .location
        .iter()
        .map(|(_, entry)| entry.path.display())
        .collect();
    expected.sort();
    let mut actual: Vec<String> = clipboard
        .paths
        .iter()
        .map(engine_core::VfsPath::display)
        .collect();
    actual.sort();
    assert_eq!(actual, expected);
    assert_eq!(
        driver.state().frame.clipboard,
        ClipboardState::Holds {
            count: expected.len() as u64,
            mode: ClipboardMode::Copy
        }
    );
}

/// Cut dims its entries and keeps them dimmed across a rebuild
/// (Requirements 16.2, 16.4).
#[test]
fn cut_dims_the_entries_and_survives_a_rebuild() {
    let mut driver = driver();
    select_all(&mut driver);

    ctrl(&mut driver, 'x');

    assert_eq!(driver.state().clipboard.mode, Some(ClipboardMode::Cut));
    for id in store_ids(&driver) {
        assert!(driver.state().store.is_cut(&id), "every entry is dimmed");
    }

    // A rebuild from the Shell_Entry_List keeps the dimming (Requirement 16.4).
    driver.send(Msg::Frame(FrameMessage::Toolbar(ToolbarControl::Refresh)));
    for id in store_ids(&driver) {
        assert!(
            driver.state().store.is_cut(&id),
            "the dimming survived the rebuild"
        );
    }
}

/// An empty Selection changes nothing (Requirements 16.1, 16.2).
#[test]
fn an_empty_selection_changes_nothing() {
    let mut driver = driver();
    select_all(&mut driver);
    ctrl(&mut driver, 'c');
    let before = driver.state().clipboard.clone();

    driver.send(Msg::Frame(FrameMessage::TextFocusResolved {
        chord: KeyChord {
            key: KeyName::Escape,
            mods: Mods::default(),
        },
        focused: false,
    }));
    ctrl(&mut driver, 'x');

    assert_eq!(driver.state().clipboard, before);
}

/// Replacing a Cut Clipboard with a Copy clears the dimming
/// (Requirement 16.7).
#[test]
fn replacing_the_clipboard_clears_the_dimming() {
    let mut driver = driver();
    select_all(&mut driver);
    ctrl(&mut driver, 'x');
    assert!(driver.state().store.is_cut(&store_ids(&driver)[0]));

    ctrl(&mut driver, 'c');

    assert_eq!(driver.state().clipboard.mode, Some(ClipboardMode::Copy));
    for id in store_ids(&driver) {
        assert!(
            !driver.state().store.is_cut(&id),
            "a Copy Clipboard dims nothing"
        );
    }
}

/// The Shell names no system-clipboard crate (Requirement 16.8).
#[test]
fn no_system_clipboard_code_is_linked() {
    let manifest = include_str!("../../crates/app/Cargo.toml");
    for forbidden in ["arboard", "clipboard-win", "x11-clipboard", "copypasta"] {
        assert!(
            !manifest.contains(forbidden),
            "the shell must not depend on {forbidden}"
        );
    }

    let source = include_str!("../../crates/app/src/update/clipboard.rs");
    for forbidden in ["arboard", "clipboard_win", "std::process::Command"] {
        assert!(
            !source.contains(forbidden),
            "the clipboard module must not touch {forbidden}"
        );
    }
}
