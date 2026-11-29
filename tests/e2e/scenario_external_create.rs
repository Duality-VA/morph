//! Scenario: a file created outside Morph appears without a user action
//! (task 22.9, Requirements 26.10, 8.13).

use std::path::PathBuf;

use engine_fs_local::testing::FixtureChange;

use crate::support::scenario::{Scenario, Tree};

fn tree() -> Tree {
    Tree::new()
        .dir("home")
        .file("home/notes.txt", b"notes")
        .dir("home/docs")
}

#[test]
fn a_file_created_outside_appears_without_a_user_action() {
    Scenario::run(tree(), Vec::new(), |scenario| {
        scenario.apply(&FixtureChange::CreateFile {
            path: PathBuf::from("home/outside.txt"),
            bytes: b"created elsewhere".to_vec(),
            hidden: false,
        });

        // No Refresh, no navigation: the Watch alone delivers the change.
        scenario.driver_mut().wait_for_watch_events(1);
        scenario.wait_for_name("outside.txt");

        let mut names = scenario.names();
        names.sort();
        assert_eq!(
            names,
            ["docs", "notes.txt", "outside.txt"],
            "{}: the new file is in the view",
            scenario.provider()
        );

        scenario.assert_vfs_idle();
    });
}
