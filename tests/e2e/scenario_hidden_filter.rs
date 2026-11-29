//! Scenario: toggle hidden entries, then filter by name (task 22.3,
//! Requirement 26.4).
//!
//! Asserts the Visible_Entries and the item count after every step, on the
//! Fake_Provider and on a real temporary directory.

use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::toolbar::ToolbarControl;

use crate::support::scenario::{Scenario, Tree};

fn tree() -> Tree {
    Tree::new()
        .dir("home")
        .file("home/notes.txt", b"notes")
        .hidden("home/.secret", b"hidden")
        .dir("home/docs")
        .file("home/docs/report.pdf", b"%PDF-1.4")
}

fn toggle_hidden(scenario: &mut Scenario) {
    scenario.driver_mut().send(Msg::Frame(FrameMessage::Toolbar(
        ToolbarControl::ShowHidden,
    )));
}

/// The item count follows the Visible entries (Requirement 9.5).
fn assert_count(scenario: &Scenario) {
    let state = scenario.driver().state();
    assert_eq!(
        state.frame.pane.listing.item_count,
        state.store.entries().len() as u64,
        "{}: the status bar count",
        scenario.provider()
    );
}

#[test]
fn toggling_hidden_then_filtering_by_name() {
    Scenario::run(tree(), Vec::new(), |scenario| {
        // Hidden entries are listed but not visible while show-hidden is off.
        assert_eq!(
            scenario.names(),
            ["docs", "notes.txt"],
            "{}: the visible entries",
            scenario.provider()
        );
        assert!(
            scenario.listed_names().contains(&".secret".to_owned()),
            "{}: the hidden entry is in the Shell_Entry_List",
            scenario.provider()
        );
        assert_count(scenario);

        // Toggling hidden is a Shell-side rebuild: no filesystem call.
        let calls = scenario.driver().vfs_log().calls().len();
        toggle_hidden(scenario);
        assert!(
            scenario.driver().state().filters.show_hidden,
            "{}: show-hidden",
            scenario.provider()
        );
        assert_eq!(
            scenario.driver().vfs_log().calls().len(),
            calls,
            "{}: toggling hidden made an engine call",
            scenario.provider()
        );
        assert_eq!(
            scenario.names(),
            [".secret", "docs", "notes.txt"],
            "{}: the hidden entry is visible",
            scenario.provider()
        );
        assert_count(scenario);

        // The name filter is case-insensitive and keeps hidden names too.
        scenario
            .driver_mut()
            .send(Msg::Frame(FrameMessage::FilterChanged("SEC".to_owned())));
        assert_eq!(
            scenario.names(),
            [".secret"],
            "{}: the filtered entries",
            scenario.provider()
        );
        assert_count(scenario);

        // A filter that matches nothing leaves an empty, counted view.
        scenario
            .driver_mut()
            .send(Msg::Frame(FrameMessage::FilterChanged("zzz".to_owned())));
        assert!(scenario.names().is_empty(), "{}", scenario.provider());
        assert_count(scenario);

        scenario.assert_vfs_idle();
    });
}
