//! Scenario: cut and paste moves entries and clears the Clipboard
//! (task 22.6, Requirement 26.7).

use crate::support::open_path;
use crate::support::scenario::{Scenario, Tree, ctrl, tree_plugin};

fn tree() -> Tree {
    Tree::new()
        .dir("home")
        .file("home/alpha.txt", b"alpha")
        .dir("home/docs")
}

#[test]
fn cut_and_paste_moves_entries_and_clears_the_clipboard() {
    Scenario::run(tree(), tree_plugin(), |scenario| {
        scenario.wait_for_template();
        scenario.select(&["alpha.txt"]);
        ctrl(scenario, 'x');
        assert_eq!(
            scenario.driver().state().clipboard.mode,
            Some(view_host::ClipboardMode::Cut),
            "{}: the Cut",
            scenario.provider()
        );

        let docs = scenario.path("docs");
        open_path(scenario.driver_mut(), &docs);

        ctrl(scenario, 'v');
        scenario.driver_mut().wait_for_operation();
        scenario.wait_for_name("alpha.txt");
        scenario
            .driver_mut()
            .wait_until(|state| state.clipboard.is_empty());

        assert_eq!(
            scenario.names(),
            ["alpha.txt"],
            "{}: the moved entry is in the destination",
            scenario.provider()
        );
        assert_eq!(
            scenario.driver().state().clipboard.mode,
            None,
            "{}: a clean cut paste clears the Clipboard",
            scenario.provider()
        );
        if scenario.is_real() {
            assert!(
                !scenario.exists("alpha.txt"),
                "{}: the source left the source folder",
                scenario.provider()
            );
            assert!(
                scenario.exists("docs/alpha.txt"),
                "{}: the destination holds the file",
                scenario.provider()
            );
        }

        scenario.assert_vfs_idle();
    });
}
