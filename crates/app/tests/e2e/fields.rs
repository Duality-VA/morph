//! Scraped field values.
//!
//! Property 13: scraped values survive every rebuild. Required because
//! Requirement 21.6 is a "FOR ALL" criterion, plus the examples of
//! Requirements 21.3, 21.4 and 21.5.
//!
//! **Validates: Requirements 21.1, 21.4, 21.6**

use std::collections::{BTreeMap, BTreeSet};

use engine_core::RootKind;
use engine_fs_local::testing::{FakePlatform, FixtureChange};
use morph::message::Msg;
use plugin_host::{LocationEvent, RuntimeConfig, SessionId as HostSessionId, ViewInstanceId};
use proptest::prelude::*;
use view_host::FrameMessage;
use view_model::field::FieldName;
use view_model::value::{FieldSet, FieldValue};

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, fixtures, open_path};

const FILES: usize = 6;

/// A Home folder with `FILES` plain files.
fn platform() -> FakePlatform {
    let mut builder = FakePlatform::builder().dir("home");
    for index in 0..FILES {
        builder = builder.file(format!("home/f{index}.txt"), b"x");
    }
    builder.add_root("home", None, RootKind::Home).build()
}

fn driver() -> HeadlessDriver {
    let mut driver = HeadlessDriver::over_platform(platform(), Vec::new()).expect("a driver");
    driver.boot();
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

fn field_set(text: &str) -> FieldSet {
    let mut fields = FieldSet::new();
    fields.insert(
        FieldName::new("title").expect("a valid field name"),
        FieldValue::Text(text.to_owned()),
    );
    fields
}

/// Requirement 21.6 and 21.4 after every step.
fn check(driver: &HeadlessDriver, expected: &BTreeMap<HostSessionId, FieldSet>) {
    let live = live_ids(driver);
    assert!(
        driver.state().fields.keys().all(|id| live.contains(id)),
        "a field value survived for an id that left entries(): {:?}",
        driver.state().fields.keys().collect::<Vec<_>>()
    );
    for entry in driver.state().store.entries() {
        let id = HostSessionId::from(entry.id.clone());
        let want = expected.get(&id).cloned().unwrap_or_default();
        assert_eq!(
            entry.fields, want,
            "the rebuild lost or changed the values of {}",
            entry.name
        );
    }
}

#[derive(Debug, Clone)]
enum Op {
    Batch(Vec<(u8, String)>),
    Rebuild,
    Remove(u8),
}

fn operation() -> impl Strategy<Value = Op> {
    prop_oneof![
        prop::collection::vec((0u8..FILES as u8, "[a-z]{1,4}"), 0..3).prop_map(Op::Batch),
        Just(Op::Rebuild),
        (0u8..FILES as u8).prop_map(Op::Remove),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    // Feature: app-shell, Property 13: Scraped values survive every rebuild
    #[test]
    fn scraped_values_survive_every_rebuild(
        operations in prop::collection::vec(operation(), 0..10),
    ) {
        let (mut source, _responses) = plugin_host::Runtime::start(RuntimeConfig::default());
        let session = source.open_location(fake_path("home"));
        let instance = ViewInstanceId::default();

        let mut driver = driver();
        let mut expected: BTreeMap<HostSessionId, FieldSet> = BTreeMap::new();
        check(&driver, &expected);

        for operation in operations {
            match operation {
                Op::Batch(pairs) => {
                    let ids: Vec<HostSessionId> = live_ids(&driver).into_iter().collect();
                    let entries: Vec<(HostSessionId, FieldSet)> = pairs
                        .iter()
                        .filter_map(|(index, text)| {
                            ids.get(*index as usize)
                                .map(|id| (id.clone(), field_set(text)))
                        })
                        .collect();
                    for (id, fields) in &entries {
                        expected.insert(id.clone(), fields.clone());
                    }
                    let commands = morph::update::handle_location_events(
                        driver.state_mut(),
                        vec![LocationEvent::Fields {
                            session,
                            instance,
                            entries,
                        }],
                    );
                    driver.run_commands(commands);
                }
                Op::Rebuild => {
                    driver.send(Msg::Frame(FrameMessage::FilterChanged(String::new())));
                }
                Op::Remove(index) => {
                    let ids: Vec<HostSessionId> = live_ids(&driver).into_iter().collect();
                    let removed = ids.get(index as usize).cloned();
                    if let Some(removed) = removed {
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
                            expected.remove(&removed);
                            driver.wait_until(|state| {
                                state
                                    .entries
                                    .location
                                    .iter()
                                    .all(|(id, _)| id != &removed)
                            });
                        }
                    }
                }
            }
            check(&driver, &expected);
        }
    }
}

/// A folder of successful scrapes, one of deliberate failures and one empty
/// folder, so a scrape can be seen in progress and then stopped
/// (Requirement 21.3).
fn scraping_platform() -> FakePlatform {
    let mut builder = FakePlatform::builder().dir("home");
    for index in 0..25 {
        builder = builder.file(format!("home/mixed/a-{index:02}.txt"), b"x");
    }
    for index in 0..20 {
        builder = builder.file(format!("home/mixed/fail-{index:02}.txt"), b"x");
    }
    builder = builder
        .file("home/scrape/a.txt", b"a")
        .file("home/scrape/b.txt", b"b")
        .dir("home/empty")
        .add_root("home", None, RootKind::Home);
    builder.build()
}

fn scraping_driver() -> HeadlessDriver {
    let mut driver =
        HeadlessDriver::over_platform(scraping_platform(), vec![fixtures::scraper_root()])
            .expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.template.is_some());
    driver
}

/// The plugin id of the scraper fixture.
fn scraper_id(driver: &HeadlessDriver) -> plugin_host::PluginId {
    driver
        .state()
        .plugin
        .as_ref()
        .expect("the runtime")
        .plugins()
        .first()
        .expect("the scraper loaded")
        .id
        .clone()
}

/// `Scrape` carries the view title while values arrive
/// (Requirement 21.3).
#[test]
fn the_scrape_status_carries_the_view_title() {
    let mut driver = scraping_driver();
    open_path(&mut driver, &fake_path("home/scrape"));

    driver.wait_until(|state| {
        state
            .store
            .entries()
            .iter()
            .any(|entry| !entry.fields.is_empty())
    });

    let status = driver
        .state()
        .frame
        .scrape
        .as_ref()
        .expect("scraping is in progress");
    assert_eq!(status.view_title, "Charts");
    assert!(status.total >= 2, "both files are counted: {status:?}");
}

/// The status clears once the host stopped scraping (Requirement 21.3).
#[test]
fn the_scrape_status_clears_after_the_stop() {
    let mut driver = scraping_driver();
    let id = scraper_id(&driver);
    open_path(&mut driver, &fake_path("home/mixed"));

    // The first batch of successes leaves a status behind.
    driver.wait_until(|state| state.frame.scrape.is_some());
    assert_eq!(
        driver
            .state()
            .frame
            .scrape
            .as_ref()
            .map(|status| status.view_title.as_str()),
        Some("Charts")
    );

    // The batch of failures stops the job, so the status is cleared.
    driver.wait_until(|state| state.frame.scrape.is_none() && !state.fields.is_empty());
    driver.wait_until(|state| {
        state
            .plugin
            .as_ref()
            .and_then(|plugin| plugin.diagnostics(&id).ok())
            .is_some_and(|diagnostics| !diagnostics.is_empty())
    });
    assert!(
        driver.state().frame.scrape.is_none(),
        "the stop clears the status bar"
    );
}

/// Leaving the Location discards every value (Requirement 21.5).
#[test]
fn leaving_the_location_discards_every_value() {
    let mut driver = scraping_driver();
    open_path(&mut driver, &fake_path("home/scrape"));
    driver.wait_until(|state| {
        state
            .store
            .entries()
            .iter()
            .any(|entry| !entry.fields.is_empty())
    });
    assert!(!driver.state().fields.is_empty());

    open_path(&mut driver, &fake_path("home/empty"));

    assert!(
        driver.state().fields.is_empty(),
        "no value outlives its Location"
    );
    assert!(
        driver
            .state()
            .store
            .entries()
            .iter()
            .all(|entry| entry.fields.is_empty())
    );
}

/// Navigating away clears the indicator the old Location owned: the host ends
/// that session's scrape, so its stopped progress is not guaranteed to arrive
/// (Requirement 21.3).
#[test]
fn the_scrape_status_does_not_survive_navigation() {
    let mut driver = scraping_driver();
    open_path(&mut driver, &fake_path("home/scrape"));
    driver.wait_until(|state| state.frame.scrape.is_some());

    open_path(&mut driver, &fake_path("home/empty"));

    assert!(
        driver.state().frame.scrape.is_none(),
        "the indicator followed the Location that was left"
    );
}
