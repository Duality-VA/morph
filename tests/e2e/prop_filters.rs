//! Property 9.8: the Entry_Store equals the plugin's `data.entries` under any
//! Shell_Entry_List and Filters (task 9.2).
//!
//! Required because Requirement 9.8 is a "FOR ALL" criterion.
//!
//! **Validates: Requirements 9.6, 9.8**

use std::collections::BTreeSet;

use engine_core::RootKind;
use engine_fs_local::testing::FakePlatform;
use morph::message::Msg;
use proptest::prelude::*;
use view_host::FrameMessage;
use view_host::frame::toolbar::ToolbarControl;
use view_host::template::TemplateMessage;
use view_model::action::SessionId as StoreSessionId;

use crate::support::driver::HeadlessDriver;
use crate::support::{fixtures, store_id, test_entries, test_field, test_tables};

/// A Home folder with visible and hidden files and a subfolder.
fn platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("home")
        .file("home/alpha.txt", b"alpha")
        .file("home/beta.doc", b"beta")
        .file("home/.hidden.md", b"hidden")
        .hidden("home/.hidden.md")
        .dir("home/docs")
        .file("home/docs/report.pdf", b"%PDF-1.4")
        .file("home/docs/.hidden.txt", b"hidden")
        .hidden("home/docs/.hidden.txt")
        .add_root("home", None, RootKind::Home)
        .build()
}

fn driver() -> HeadlessDriver {
    let mut driver = HeadlessDriver::over_platform(platform(), vec![fixtures::data_probe_root()])
        .expect("a driver");
    driver.boot();
    // The first Data snapshot is sent when the view instance activates, which
    // happens after the plugin's Score and Init answers.
    driver.wait_until(|state| {
        state.plugin.as_ref().is_some_and(|plugin| {
            plugin.plugins().first().is_some_and(|info| {
                plugin
                    .test_data(&info.id)
                    .ok()
                    .is_some_and(|data| test_field(&data, "entries").is_some())
            })
        })
    });
    driver.wait_until(|state| state.template.is_some());
    // One expanded folder, so the `data.children` half of Requirement 9.8 is
    // checked too.
    if let Some(docs) = store_id(&driver, "docs") {
        driver.send(Msg::Template(TemplateMessage::ChevronToggled(docs)));
    }
    driver
}

/// The plugin's own view of the same entries, read with `test_data`.
fn plugin_data(driver: &HeadlessDriver) -> plugin_host::TestValue {
    let plugin = driver
        .state()
        .plugin
        .as_ref()
        .expect("the runtime reached the state");
    let id = plugin
        .plugins()
        .first()
        .expect("the data-probe plugin loaded")
        .id
        .clone();
    plugin.test_data(&id).expect("the plugin answered")
}

fn sorted_ids(ids: impl IntoIterator<Item = String>) -> BTreeSet<String> {
    ids.into_iter().collect()
}

/// The two halves of Requirement 9.8, checked after every step.
fn check(driver: &HeadlessDriver) {
    let data = plugin_data(driver);

    let entries = test_field(&data, "entries").expect("data.entries");
    let expected = sorted_ids(test_entries(entries).into_iter().map(|(id, _)| id));
    let actual = sorted_ids(
        driver
            .state()
            .store
            .entries()
            .iter()
            .map(|entry| entry.id.as_str().to_owned()),
    );
    assert_eq!(
        actual, expected,
        "the Entry_Store diverged from the plugin's data.entries"
    );

    let empty = plugin_host::TestValue::Table(Vec::new());
    let data_children = test_tables(test_field(&data, "children").unwrap_or(&empty));
    for (folder, _) in &driver.state().entries.children {
        let stored = sorted_ids(
            driver
                .state()
                .store
                .children(&StoreSessionId::from(folder.clone()))
                .unwrap_or_default()
                .iter()
                .map(|entry| entry.id.as_str().to_owned()),
        );
        let expected = sorted_ids(
            data_children
                .iter()
                .find(|(name, _)| name == folder.as_str())
                .map(|(_, children)| {
                    children
                        .iter()
                        .map(|(id, _)| id.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default(),
        );
        assert_eq!(
            stored, expected,
            "a folder's stored children diverged from its data.children"
        );
    }
}

#[derive(Debug, Clone)]
enum Op {
    ShowHidden(bool),
    Filter(String),
    Refresh,
}

fn operation() -> impl Strategy<Value = Op> {
    prop_oneof![
        any::<bool>().prop_map(Op::ShowHidden),
        prop::sample::select(vec!["", "a", "doc", ".", "report", "zzz", "ALPHA",])
            .prop_map(|text| Op::Filter(text.to_owned())),
        Just(Op::Refresh),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    // Feature: app-shell, Property 9.8: store ids equal data.entries ids
    #[test]
    fn the_store_equals_the_plugins_data_under_any_filters(
        operations in prop::collection::vec(operation(), 0..10),
    ) {
        let mut driver = driver();
        check(&driver);

        for operation in operations {
            match operation {
                Op::ShowHidden(show_hidden) => {
                    let current = driver.state().filters.show_hidden;
                    if current != show_hidden {
                        driver.send(Msg::Frame(FrameMessage::Toolbar(
                            ToolbarControl::ShowHidden,
                        )));
                    }
                }
                Op::Filter(text) => {
                    driver.send(Msg::Frame(FrameMessage::FilterChanged(text)));
                }
                Op::Refresh => {
                    driver.send(Msg::Frame(FrameMessage::Toolbar(
                        ToolbarControl::Refresh,
                    )));
                }
            }
            check(&driver);
        }
    }
}
