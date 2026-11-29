//! Property 4: the Shell_Entry_List equals a fresh listing under any
//! interleaving (task 5.5).
//!
//! Required because Requirement 8.14 is a "FOR ALL" criterion.
//!
//! **Validates: Requirements 8.4, 8.5, 8.14**

use std::collections::BTreeSet;
use std::path::PathBuf;

use engine_core::{ProviderId, VfsPath};
use engine_fs_local::testing::{FakePlatform, FixtureChange};
use morph::message::{Msg, Reply};
use proptest::prelude::*;
use view_host::FrameMessage;

use crate::support::driver::HeadlessDriver;

/// The folder the property works in: empty, and watched first like any other.
fn generated() -> VfsPath {
    VfsPath::new(
        ProviderId::new(morph::engine::PROVIDER_ID),
        FakePlatform::path("home/generated"),
    )
    .expect("an absolute path")
}

/// A file name inside the generated folder.
fn relative(name: &str) -> PathBuf {
    PathBuf::from("home").join("generated").join(name)
}

/// Opens `path` through the frame's editable path bar, which is the public
/// route to a typed navigation.
fn open(driver: &mut HeadlessDriver, path: &VfsPath) {
    driver.send(Msg::Frame(FrameMessage::PathBarBlankPressed));
    driver.send(Msg::Frame(FrameMessage::PathEditChanged(path.display())));
    driver.send(Msg::Frame(FrameMessage::PathEditSubmitted));
    assert_eq!(
        driver.state().location.as_ref(),
        Some(path),
        "the typed navigation did not open the folder"
    );
}

/// The engine `EntryId`s of the Shell_Entry_List, for comparison with a fresh
/// listing (Requirement 8.14 compares by `EntryId`).
fn entry_ids(driver: &HeadlessDriver) -> BTreeSet<String> {
    driver
        .state()
        .entries
        .location
        .iter()
        .map(|(_, entry)| entry.id.as_str().to_owned())
        .collect()
}

/// The Session_Ids of the Shell_Entry_List, for comparison with the store.
fn host_ids(driver: &HeadlessDriver) -> BTreeSet<String> {
    driver
        .state()
        .entries
        .location
        .iter()
        .map(|(id, _)| id.as_str().to_owned())
        .collect()
}

fn store_ids(driver: &HeadlessDriver) -> BTreeSet<String> {
    driver
        .state()
        .store
        .entries()
        .iter()
        .map(|entry| entry.id.as_str().to_owned())
        .collect()
}

fn fresh_ids(driver: &HeadlessDriver, path: &VfsPath) -> BTreeSet<String> {
    driver
        .fresh_listing(path)
        .into_iter()
        .map(|entry| entry.id.as_str().to_owned())
        .collect()
}

/// The two invariants of Requirement 8.5 and 8.14, checked after every step.
fn check(driver: &HeadlessDriver, path: &VfsPath) {
    let listed = entry_ids(driver);
    assert_eq!(
        listed,
        fresh_ids(driver, path),
        "the Shell_Entry_List diverged from a fresh listing"
    );
    assert_eq!(
        store_ids(driver),
        host_ids(driver),
        "the store must hold exactly the visible entries"
    );
    assert_eq!(
        driver.state().frame.pane.listing.item_count,
        listed.len() as u64,
        "the status bar count follows the visible entries"
    );
}

#[derive(Debug, Clone, Copy)]
enum Op {
    Create(u8),
    Remove(u8),
    Rename(u8),
    Replay(u8),
}

fn operation() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0u8..4).prop_map(Op::Create),
        (0u8..4).prop_map(Op::Remove),
        (0u8..4).prop_map(Op::Rename),
        (0u8..4).prop_map(Op::Replay),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    // Feature: app-shell, Property 4: Shell_Entry_List equivalence under interleaving
    #[test]
    fn the_entry_list_equals_a_fresh_listing_under_any_interleaving(
        operations in prop::collection::vec(operation(), 0..6),
    ) {
        let path = generated();
        let mut driver = HeadlessDriver::with_plugins(Vec::new()).expect("a driver");
        driver.boot();
        open(&mut driver, &path);
        check(&driver, &path);

        let mut present: BTreeSet<String> = (0..4).map(|index| format!("f{index}.txt")).collect();
        for name in &present {
            let change = FixtureChange::CreateFile {
                path: relative(name),
                bytes: b"seed".to_vec(),
                hidden: false,
            };
            driver.apply(&change);
        }
        driver.wait_for_watch_events(4);
        check(&driver, &path);

        // The last entry seen under each slot, so `Replay` can send a page that
        // a removal or a rename has since killed.
        let mut captured: Vec<Option<engine_core::Entry>> = vec![None; 4];
        let mut events = 4;
        let mut created = 0u8;

        for op in operations {
            match op {
                Op::Create(_) => {
                    let name = format!("new{created}.txt");
                    created = created.wrapping_add(1);
                    if present.insert(name.clone()) {
                        let change = FixtureChange::CreateFile {
                            path: relative(&name),
                            bytes: b"fresh".to_vec(),
                            hidden: false,
                        };
                        driver.apply(&change);
                        events += 1;
                        driver.wait_for_watch_events(events);
                    }
                }
                Op::Remove(slot) => {
                    let name = format!("f{slot}.txt");
                    if present.remove(&name) {
                        driver.apply(&FixtureChange::Remove { path: relative(&name) });
                        events += 1;
                        driver.wait_for_watch_events(events);
                    }
                }
                Op::Rename(slot) => {
                    let from = format!("f{slot}.txt");
                    let to = format!("g{slot}.txt");
                    if present.remove(&from) {
                        driver.apply(&FixtureChange::Rename {
                            from: relative(&from),
                            to: relative(&to),
                        });
                        present.insert(to);
                        events += 1;
                        driver.wait_for_watch_events(events);
                    }
                }
                Op::Replay(slot) => {
                    if let Some(entry) = captured[usize::from(slot)].clone() {
                        let page = engine_core::DirectoryPage {
                            path: path.clone(),
                            entries: vec![entry],
                            next_cursor: None,
                        };
                        let generation = driver.state().load_generation;
                        let epoch = driver.state().listing_epoch;
                        driver.send(Msg::Reply(Reply::Listed {
                            generation,
                            epoch,
                            path: path.clone(),
                            result: Ok(page),
                        }));
                    }
                }
            }

            // Capture what the Shell now holds for each slot name, including
            // nothing after a removal.
            for (slot, captured_slot) in captured.iter_mut().enumerate() {
                let name = format!("f{slot}.txt");
                let found = driver
                    .state()
                    .entries
                    .location
                    .iter()
                    .find(|(_, entry)| entry.display_name == name)
                    .map(|(_, entry)| entry.clone());
                if found.is_some() {
                    *captured_slot = found;
                }
            }

            check(&driver, &path);
        }

        // Finally, a stale page for every captured slot must stay dead.
        for entry in captured.into_iter().flatten() {
            let page = engine_core::DirectoryPage {
                path: path.clone(),
                entries: vec![entry],
                next_cursor: None,
            };
            let generation = driver.state().load_generation;
            let epoch = driver.state().listing_epoch;
            driver.send(Msg::Reply(Reply::Listed {
                generation,
                epoch,
                path: path.clone(),
                result: Ok(page),
            }));
        }
        check(&driver, &path);
    }
}
