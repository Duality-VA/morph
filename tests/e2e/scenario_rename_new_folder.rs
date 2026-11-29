//! Scenario: rename an entry, then create a new folder (task 22.7,
//! Requirement 26.8).

use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::dialog::DialogMessage;
use view_host::frame::keymap::{KeyName, Mods};
use view_host::frame::toolbar::ToolbarControl;

use crate::support::scenario::{Scenario, Tree, key_chord, text_chord, tree_plugin};
fn tree() -> Tree {
    Tree::new()
        .dir("home")
        .file("home/notes.txt", b"notes")
        .dir("home/docs")
}

#[test]
fn the_new_folder_dialog_creates_the_typed_name() {
    Scenario::run(tree(), tree_plugin(), |scenario| {
        scenario.wait_for_template();

        // Open the dialog the way the toolbar button does, then type a name
        // and press Create exactly as the GUI forwards those two messages.
        scenario
            .driver_mut()
            .send(Msg::Frame(FrameMessage::Toolbar(ToolbarControl::NewFolder)));
        match scenario.driver().state().frame.dialog {
            Some(view_host::frame::dialog::Dialog::NewFolder(ref dialog)) => {
                assert_eq!(
                    dialog.text,
                    "New folder",
                    "{}: the New-folder prefill",
                    scenario.provider()
                );
            }
            ref other => {
                panic!(
                    "{}: the New-folder dialog did not open: {other:?}",
                    scenario.provider()
                );
            }
        }

        scenario.driver_mut().send(Msg::Frame(FrameMessage::Dialog(
            DialogMessage::NameChanged("holiday-photos".to_owned()),
        )));
        scenario
            .driver_mut()
            .send(Msg::Frame(FrameMessage::Dialog(DialogMessage::Submit)));
        scenario.wait_for_name("holiday-photos");

        assert_eq!(
            scenario.names(),
            ["docs", "holiday-photos", "notes.txt"],
            "{}: the typed folder is in the view",
            scenario.provider()
        );
        assert!(
            scenario.driver().state().frame.dialog.is_none(),
            "{}: the dialog closed after the create",
            scenario.provider()
        );
        if scenario.is_real() {
            assert!(
                scenario.exists("holiday-photos"),
                "{}: the typed folder is on disk",
                scenario.provider()
            );
        }

        scenario.assert_vfs_idle();
    });
}

#[test]
fn rename_an_entry_then_create_a_new_folder() {
    Scenario::run(tree(), tree_plugin(), |scenario| {
        scenario.wait_for_template();
        scenario.select(&["notes.txt"]);
        text_chord(scenario, KeyName::F2, Mods::default());

        match scenario.driver().state().frame.dialog {
            Some(view_host::frame::dialog::Dialog::Rename(ref dialog)) => {
                assert_eq!(
                    dialog.text,
                    "notes.txt",
                    "{}: the dialog prefills the current name",
                    scenario.provider()
                );
            }
            ref other => {
                panic!(
                    "{}: the Rename dialog did not open: {other:?}",
                    scenario.provider()
                );
            }
        }

        scenario.driver_mut().send(Msg::Frame(FrameMessage::Dialog(
            DialogMessage::NameChanged("renamed.txt".to_owned()),
        )));
        scenario
            .driver_mut()
            .send(Msg::Frame(FrameMessage::Dialog(DialogMessage::Submit)));
        scenario.wait_for_name("renamed.txt");

        assert!(
            scenario.driver().state().frame.dialog.is_none(),
            "{}: the dialog closed after the rename",
            scenario.provider()
        );
        assert!(
            !scenario.listed_names().contains(&"notes.txt".to_owned()),
            "{}: the old name left the listing",
            scenario.provider()
        );
        if scenario.is_real() {
            assert!(
                scenario.exists("renamed.txt") && !scenario.exists("notes.txt"),
                "{}: the rename reached the disk",
                scenario.provider()
            );
        }

        // The New-folder dialog prefills the first free name.
        key_chord(
            scenario,
            KeyName::Char('n'),
            Mods {
                ctrl: true,
                shift: true,
                ..Mods::default()
            },
        );
        match scenario.driver().state().frame.dialog {
            Some(view_host::frame::dialog::Dialog::NewFolder(ref dialog)) => {
                assert_eq!(
                    dialog.text,
                    "New folder",
                    "{}: the New-folder prefill",
                    scenario.provider()
                );
            }
            ref other => {
                panic!(
                    "{}: the New-folder dialog did not open: {other:?}",
                    scenario.provider()
                );
            }
        }
        scenario
            .driver_mut()
            .send(Msg::Frame(FrameMessage::Dialog(DialogMessage::Submit)));
        scenario.wait_for_name("New folder");

        assert_eq!(
            scenario.names(),
            ["New folder", "docs", "renamed.txt"],
            "{}: both changes are visible",
            scenario.provider()
        );
        if scenario.is_real() {
            assert!(
                scenario.exists("New folder"),
                "{}: the folder is on disk",
                scenario.provider()
            );
        }

        scenario.assert_vfs_idle();
    });
}
