//! Scenario: an expanded tree folder renamed from outside stays expanded with
//! its children listed from the new path (task 22.12, Requirement 26.16).

use std::path::PathBuf;

use engine_fs_local::testing::FixtureChange;
use morph::message::Msg;
use plugin_host::SessionId as HostSessionId;
use view_host::template::TemplateMessage;
use view_model::action::SessionId as StoreSessionId;

use crate::support::fixtures;
use crate::support::scenario::{Scenario, Tree};
use crate::support::{host_id, store_id};

fn tree() -> Tree {
    Tree::new()
        .dir("home")
        .file("home/tree/child.txt", b"child")
        .dir("home/tree/nested")
        .file("home/tree/nested/deep.txt", b"deep")
}

/// The stored children of `folder` as display names, sorted.
fn stored(scenario: &Scenario, folder: &HostSessionId) -> Option<Vec<String>> {
    scenario
        .driver()
        .state()
        .store
        .children(&StoreSessionId::from(folder.clone()))
        .map(|children| {
            let mut names: Vec<String> = children.iter().map(|entry| entry.name.clone()).collect();
            names.sort();
            names
        })
}

#[test]
fn an_expanded_folder_renamed_from_outside_stays_expanded() {
    Scenario::run(tree(), vec![fixtures::tree_root()], |scenario| {
        scenario
            .driver_mut()
            .wait_until(|state| state.template.is_some());

        let tree_id = store_id(scenario.driver(), "tree").expect("tree is listed");
        scenario
            .driver_mut()
            .send(Msg::Template(TemplateMessage::ChevronToggled(tree_id)));
        let old = host_id(scenario.driver(), "tree").expect("tree is listed");
        assert_eq!(
            stored(scenario, &old),
            Some(vec!["child.txt".to_owned(), "nested".to_owned()]),
            "{}: the folder is expanded",
            scenario.provider()
        );

        // Another program renames the folder.
        scenario.apply(&FixtureChange::Rename {
            from: PathBuf::from("home/tree"),
            to: PathBuf::from("home/moved"),
        });
        scenario.driver_mut().wait_for_watch_events(1);
        scenario.driver_mut().wait_until(|state| {
            state
                .entries
                .location
                .iter()
                .any(|(_, entry)| entry.display_name == "moved")
        });

        let moved = host_id(scenario.driver(), "moved").expect("moved is listed");
        assert_ne!(
            moved,
            old,
            "{}: the host issued a new id",
            scenario.provider()
        );
        assert_eq!(
            stored(scenario, &moved),
            Some(vec!["child.txt".to_owned(), "nested".to_owned()]),
            "{}: the children are listed from the new path",
            scenario.provider()
        );
        assert_eq!(
            stored(scenario, &old),
            None,
            "{}: the old id lost its children",
            scenario.provider()
        );
        assert!(
            scenario.driver().state().expanded.contains(&moved),
            "{}: the Shell keeps the folder expanded",
            scenario.provider()
        );
        let template = scenario
            .driver()
            .state()
            .template
            .as_ref()
            .expect("the template");
        assert!(
            template.expanded().contains(&StoreSessionId::from(moved)),
            "{}: the template stays expanded under the new id",
            scenario.provider()
        );

        if scenario.is_real() {
            assert!(
                scenario.exists("moved") && !scenario.exists("tree"),
                "{}: the rename reached the disk",
                scenario.provider()
            );
        }
        scenario.assert_vfs_idle();
    });
}
