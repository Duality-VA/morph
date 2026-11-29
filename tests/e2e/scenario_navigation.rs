//! Scenario: navigation through Places, breadcrumbs, Back, Forward and Up
//! (task 22.2, Requirement 26.3).
//!
//! Every step asserts the Location and the History, on the Fake_Provider and on
//! a real temporary directory.

use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::toolbar::ToolbarControl;

use crate::support::open_path;
use crate::support::scenario::{Scenario, Tree};

fn tree() -> Tree {
    Tree::new()
        .dir("home")
        .file("home/notes.txt", b"notes")
        .dir("home/docs")
        .file("home/docs/report.pdf", b"%PDF-1.4")
        .dir("home/other")
}

/// Asserts the Shell and the Frame agree on the Location and the History
/// (Requirements 4.7, 4.9).
fn assert_here(scenario: &Scenario, expected: &engine_core::VfsPath, back: bool, forward: bool) {
    let state = scenario.driver().state();
    let provider = scenario.provider();
    assert_eq!(
        state.location.as_ref(),
        Some(expected),
        "{provider}: the Location"
    );
    assert_eq!(
        state
            .frame
            .pane
            .location
            .as_ref()
            .map(|location| location.path.display_string()),
        Some(expected.display()),
        "{provider}: the Frame's Location"
    );
    assert_eq!(state.history.can_go_back(), back, "{provider}: back");
    assert_eq!(
        state.history.can_go_forward(),
        forward,
        "{provider}: forward"
    );
    assert_eq!(
        state.frame.pane.history.can_go_back(),
        back,
        "{provider}: the Frame's Back control"
    );
    assert_eq!(
        state.frame.pane.history.can_go_forward(),
        forward,
        "{provider}: the Frame's Forward control"
    );
}

#[test]
fn navigation_through_places_crumbs_back_forward_and_up() {
    Scenario::run(tree(), Vec::new(), |scenario| {
        let home = scenario.root().clone();
        let docs = scenario.path("docs");
        // The breadcrumb depth of the scenario root: 1 on the Fake_Provider and
        // deeper under a real temporary directory.
        let crumb =
            view_host::LocationPath::from_vfs(&home, view_host::LocationPath::host_style()).depth();

        assert_here(scenario, &home, false, false);

        // A Place press returns to Home; the Location did not change, so this
        // is a Refresh and the History stays empty (Requirement 4.6).
        scenario
            .driver_mut()
            .send(Msg::Frame(FrameMessage::PlacePressed { index: 0 }));
        assert_here(scenario, &home, false, false);

        // A typed path opens the child folder.
        open_path(scenario.driver_mut(), &docs);
        assert_here(scenario, &docs, true, false);

        // Up returns to the parent as a new History entry.
        scenario
            .driver_mut()
            .send(Msg::Frame(FrameMessage::Toolbar(ToolbarControl::Up)));
        assert_here(scenario, &home, true, false);

        // Down again, then a breadcrumb back to Home.
        open_path(scenario.driver_mut(), &docs);
        scenario
            .driver_mut()
            .send(Msg::Frame(FrameMessage::CrumbPressed { depth: crumb }));
        assert_here(scenario, &home, true, false);

        // Back pops the Home visit and offers the forward target.
        scenario
            .driver_mut()
            .send(Msg::Frame(FrameMessage::Toolbar(ToolbarControl::Back)));
        assert_here(scenario, &docs, true, true);

        // Forward returns; nothing is left to go forward to.
        scenario
            .driver_mut()
            .send(Msg::Frame(FrameMessage::Toolbar(ToolbarControl::Forward)));
        assert_here(scenario, &home, true, false);

        scenario.assert_vfs_idle();
    });
}
