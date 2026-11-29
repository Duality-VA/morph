//! Scenario: multi-select and the status-bar counts (task 22.4,
//! Requirement 26.5).

use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::keymap::{KeyChord, KeyName, Mods};

use crate::support::scenario::{Scenario, Tree, tree_plugin};

fn tree() -> Tree {
    Tree::new()
        .dir("home")
        .file("home/alpha.txt", b"1234")
        .file("home/beta.txt", b"12345678")
        .dir("home/docs")
        .file("home/docs/report.pdf", b"%PDF-1.4")
}

fn select_all(scenario: &mut Scenario) {
    scenario
        .driver_mut()
        .send(Msg::Frame(FrameMessage::TextFocusResolved {
            chord: KeyChord {
                key: KeyName::Char('a'),
                mods: Mods {
                    ctrl: true,
                    ..Mods::default()
                },
            },
            focused: false,
        }));
}

#[test]
fn multi_select_updates_the_status_bar_counts() {
    Scenario::run(tree(), tree_plugin(), |scenario| {
        scenario.wait_for_template();
        select_all(scenario);

        let summary = scenario.driver().state().frame.pane.selection;
        assert_eq!(
            summary.count,
            3,
            "{}: every visible entry",
            scenario.provider()
        );
        assert_eq!(summary.files, 2, "{}: two files", scenario.provider());
        assert_eq!(summary.folders, 1, "{}: one folder", scenario.provider());
        assert_eq!(
            summary.file_bytes,
            12,
            "{}: both files contribute their bytes",
            scenario.provider()
        );
        assert_eq!(
            scenario.driver().state().selection.len(),
            3,
            "{}: the Selection",
            scenario.provider()
        );

        // Clear, then select one file and one folder: the counts follow.
        scenario
            .driver_mut()
            .send(Msg::Frame(FrameMessage::TextFocusResolved {
                chord: KeyChord {
                    key: KeyName::Escape,
                    mods: Mods::default(),
                },
                focused: false,
            }));
        assert_eq!(
            scenario.driver().state().frame.pane.selection.count,
            0,
            "{}: cleared",
            scenario.provider()
        );

        scenario.select(&["alpha.txt", "docs"]);
        let summary = scenario.driver().state().frame.pane.selection;
        assert_eq!(summary.count, 2, "{}: two selected", scenario.provider());
        assert_eq!(summary.files, 1, "{}: one file", scenario.provider());
        assert_eq!(summary.folders, 1, "{}: one folder", scenario.provider());
        assert_eq!(
            summary.file_bytes,
            4,
            "{}: only the selected file's bytes",
            scenario.provider()
        );

        scenario.assert_vfs_idle();
    });
}
