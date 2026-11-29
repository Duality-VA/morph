//! Property 7: Select-all covers exactly the visible entries (task 14.5).
//!
//! Optional: the required example test of task 14.4 and the scenario of task
//! 22.4 cover Requirements 15.7 and 15.8 too.
//!
//! **Validates: Requirements 15.7, 15.8**

use std::collections::BTreeSet;

use engine_core::RootKind;
use engine_fs_local::testing::FakePlatform;
use morph::message::Msg;
use proptest::prelude::*;
use view_host::FrameMessage;
use view_host::frame::keymap::{KeyChord, KeyName, Mods};
use view_host::frame::toolbar::ToolbarControl;
use view_model::action::SessionId as StoreSessionId;

use crate::support::driver::HeadlessDriver;
use crate::support::fixtures;

/// A Home folder with visible files, a hidden file and a folder.
fn platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("home")
        .file("home/alpha.txt", b"alpha")
        .file("home/beta.doc", b"beta")
        .file("home/.hidden.md", b"hidden")
        .hidden("home/.hidden.md")
        .dir("home/docs")
        .add_root("home", None, RootKind::Home)
        .build()
}

fn ctrl_a() -> Msg {
    Msg::Frame(FrameMessage::TextFocusResolved {
        chord: KeyChord {
            key: KeyName::Char('a'),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        },
        focused: false,
    })
}

fn driver() -> HeadlessDriver {
    let mut driver =
        HeadlessDriver::over_platform(platform(), vec![fixtures::tree_root()]).expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.template.is_some());
    driver
}

#[derive(Debug, Clone)]
enum Op {
    ToggleHidden,
    Filter(String),
    Refresh,
}

fn operation() -> impl Strategy<Value = Op> {
    prop_oneof![
        Just(Op::ToggleHidden),
        prop::sample::select(vec!["", "a", "doc", "hidden", "zzz"])
            .prop_map(|text| Op::Filter(text.to_owned())),
        Just(Op::Refresh),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    // Feature: app-shell, Property 7: Select-all covers exactly the visible entries
    #[test]
    fn select_all_covers_the_display_order_or_the_visible_entries(
        with_template in any::<bool>(),
        operations in prop::collection::vec(operation(), 0..8),
    ) {
        let mut driver = driver();
        if !with_template
            && let Some(template) = driver.state_mut().template.take()
        {
            template.discard();
        }

        for operation in operations {
            match operation {
                Op::ToggleHidden => {
                    driver.send(Msg::Frame(FrameMessage::Toolbar(
                        ToolbarControl::ShowHidden,
                    )));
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

            let expected: BTreeSet<StoreSessionId> = if with_template {
                driver
                    .state()
                    .template
                    .as_ref()
                    .expect("the template")
                    .display()
                    .entry_ids
                    .iter()
                    .cloned()
                    .collect()
            } else {
                driver
                    .state()
                    .store
                    .entries()
                    .iter()
                    .map(|entry| entry.id.clone())
                    .collect()
            };

            driver.send(ctrl_a());

            let actual: BTreeSet<StoreSessionId> =
                driver.state().selection.ids().iter().cloned().collect();
            prop_assert_eq!(actual, expected);
        }
    }
}
