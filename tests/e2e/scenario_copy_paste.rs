//! Scenario: copy and paste into the source folder, asserting the Keep_Both
//! name `report (1).pdf` (task 22.5, Requirement 26.6).

use crate::support::scenario::{Scenario, Tree, ctrl, tree_plugin};

fn tree() -> Tree {
    Tree::new()
        .dir("home")
        .file("home/report.pdf", b"%PDF-1.4")
        .dir("home/docs")
}

#[test]
fn copy_and_paste_into_the_source_folder_keeps_both() {
    Scenario::run(tree(), tree_plugin(), |scenario| {
        scenario.wait_for_template();
        scenario.select(&["report.pdf"]);
        ctrl(scenario, 'c');
        ctrl(scenario, 'v');
        scenario.driver_mut().wait_for_operation();
        scenario.wait_for_name("report (1).pdf");

        assert_eq!(
            scenario.names(),
            ["docs", "report (1).pdf", "report.pdf"],
            "{}: the Keep_Both copy sits beside the original",
            scenario.provider()
        );
        assert_eq!(
            scenario.driver().state().clipboard.mode,
            Some(view_host::ClipboardMode::Copy),
            "{}: a copy paste keeps the Clipboard",
            scenario.provider()
        );
        if scenario.is_real() {
            assert!(
                scenario.exists("report.pdf") && scenario.exists("report (1).pdf"),
                "{}: both files are on disk",
                scenario.provider()
            );
        }

        scenario.assert_vfs_idle();
    });
}
