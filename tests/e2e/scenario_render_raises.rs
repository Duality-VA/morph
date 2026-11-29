//! Scenario: a Fixture_Plugin whose `render` raises shows the failure state
//! while the Frame keeps responding (task 22.11, Requirement 26.12).

use std::time::Instant;

use morph::message::Msg;
use view_host::FrameMessage;
use view_host::view_area::model::ViewAreaState;

use crate::support::fixtures;
use crate::support::scenario::{Scenario, Tree};

fn tree() -> Tree {
    Tree::new()
        .dir("home")
        .file("home/notes.txt", b"notes")
        .dir("home/docs")
}

fn failed(scenario: &Scenario) -> bool {
    let state = scenario.driver().state();
    matches!(
        state.view_area.state(&state.frame),
        ViewAreaState::ViewFailed(_)
    )
}

#[test]
fn a_raising_render_shows_the_failure_card_and_keeps_the_frame_responsive() {
    Scenario::run(tree(), vec![fixtures::raising_render_root()], |scenario| {
        scenario.driver_mut().wait_until(|state| {
            matches!(
                state.view_area.state(&state.frame),
                ViewAreaState::ViewFailed(_)
            )
        });

        // The Frame is still alive: a filter change goes through the
        // Location_API and a Tick updates the clock.
        scenario
            .driver_mut()
            .send(Msg::Frame(FrameMessage::FilterChanged("note".to_owned())));
        assert_eq!(
            scenario.driver().state().filters.name,
            "note",
            "{}: the reducer still answers",
            scenario.provider()
        );

        let now = Instant::now();
        scenario
            .driver_mut()
            .send(Msg::Lifecycle(morph::message::Lifecycle::Tick(now)));
        assert_eq!(
            scenario.driver().state().now,
            now,
            "{}: the Tick reached the state",
            scenario.provider()
        );

        assert!(
            failed(scenario),
            "{}: the failure card stays up",
            scenario.provider()
        );
        scenario.assert_vfs_idle();
    });
}
