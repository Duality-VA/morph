//! Property 6: the Selection is always a subset of live ids (task 14.3).
//!
//! Required because Requirement 15.12 is a "FOR ALL" criterion.
//!
//! **Validates: Requirements 15.2, 15.4, 15.5, 15.6, 15.12**

use std::collections::BTreeSet;

use engine_core::RootKind;
use engine_fs_local::testing::{FakePlatform, FixtureChange};
use morph::message::Msg;
use plugin_host::SessionId as HostSessionId;
use proptest::prelude::*;
use view_host::FrameMessage;
use view_model::action::SessionId as StoreSessionId;

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, fixtures, open_path};

const FILES: usize = 6;

fn platform() -> FakePlatform {
    let mut builder = FakePlatform::builder().dir("home");
    for index in 0..FILES {
        builder = builder.file(format!("home/f{index}.txt"), b"x");
    }
    builder = builder
        .dir("home/docs")
        .add_root("home", None, RootKind::Home);
    builder.build()
}

fn driver() -> HeadlessDriver {
    let mut driver =
        HeadlessDriver::over_platform(platform(), vec![fixtures::tree_root()]).expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.template.is_some());
    driver
}

/// Every live Session_Id of the Shell_Entry_List.
fn live_ids(driver: &HeadlessDriver) -> BTreeSet<HostSessionId> {
    let mut live: BTreeSet<HostSessionId> = driver
        .state()
        .entries
        .location
        .iter()
        .map(|(id, _)| id.clone())
        .collect();
    for (_, children) in &driver.state().entries.children {
        live.extend(children.iter().map(|(id, _)| id.clone()));
    }
    live
}

fn selected(driver: &HeadlessDriver) -> BTreeSet<HostSessionId> {
    driver
        .state()
        .selection
        .ids()
        .iter()
        .map(|id| HostSessionId::from(id.clone()))
        .collect()
}

/// Requirement 15.12 after every step.
fn check(driver: &HeadlessDriver) {
    let live = live_ids(driver);
    let selection = selected(driver);
    assert!(
        selection.is_subset(&live),
        "the selection holds ids that are not live: {:?}",
        selection.difference(&live).collect::<Vec<_>>()
    );
    let stored: BTreeSet<StoreSessionId> = driver.state().selection.ids().iter().cloned().collect();
    assert_eq!(
        stored.len(),
        selection.len(),
        "the two id types stayed in step"
    );
}

#[derive(Debug, Clone)]
enum Op {
    Propose(Vec<u8>),
    Remove(u8),
    Refresh,
}

fn operation() -> impl Strategy<Value = Op> {
    prop_oneof![
        prop::collection::vec(0u8..(FILES as u8 + 1), 0..4).prop_map(Op::Propose),
        (0u8..(FILES as u8 + 1)).prop_map(Op::Remove),
        Just(Op::Refresh),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    // Feature: app-shell, Property 6: Selection is always a subset of live ids
    #[test]
    fn the_selection_stays_within_the_live_ids(
        operations in prop::collection::vec(operation(), 0..10),
    ) {
        let mut driver = driver();
        check(&driver);

        for operation in operations {
            match operation {
                Op::Propose(indices) => {
                    let ids: Vec<StoreSessionId> = live_ids(&driver)
                        .into_iter()
                        .map(StoreSessionId::from)
                        .collect();
                    let proposed: Vec<StoreSessionId> = indices
                        .iter()
                        .filter_map(|index| ids.get(*index as usize).cloned())
                        .collect();
                    let commands = morph::update::deliver_action(
                        driver.state_mut(),
                        view_model::action::Action::select(proposed),
                    );
                    driver.run_commands(commands);
                }
                Op::Remove(index) => {
                    let files: Vec<HostSessionId> = driver
                        .state()
                        .entries
                        .location
                        .iter()
                        .filter(|(_, entry)| entry.display_name.starts_with('f'))
                        .map(|(id, _)| id.clone())
                        .collect();
                    let Some(removed) = files.get(index as usize % files.len().max(1)).cloned()
                    else {
                        continue;
                    };
                    let name = driver
                        .state()
                        .entries
                        .location
                        .iter()
                        .find(|(id, _)| id == &removed)
                        .map(|(_, entry)| entry.display_name.clone());
                    if let Some(name) = name {
                        driver.apply(&FixtureChange::Remove {
                            path: format!("home/{name}").into(),
                        });
                        driver.wait_until(|state| {
                            state.entries.location.iter().all(|(id, _)| id != &removed)
                        });
                    }
                }
                Op::Refresh => {
                    driver.send(Msg::Frame(FrameMessage::Toolbar(
                        view_host::frame::toolbar::ToolbarControl::Refresh,
                    )));
                }
            }
            check(&driver);
        }

        // Navigating to a new Location empties the Selection
        // (Requirement 15.6).
        open_path(&mut driver, &fake_path("home/docs"));
        prop_assert!(driver.state().selection.is_empty());
        check(&driver);
    }
}
