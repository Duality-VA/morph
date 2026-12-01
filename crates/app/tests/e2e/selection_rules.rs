//! Selection examples.
//!
//! Requirements 15.3, 15.7, 15.8, 15.11, 15.13.

use std::collections::BTreeSet;

use engine_core::RootKind;
use engine_fs_local::testing::{FakePlatform, FixtureChange};
use morph::message::Msg;
use morph::state::AppState;
use plugin_host::SessionId as HostSessionId;
use view_host::FrameMessage;
use view_host::frame::assistant::PanelMessage;
use view_host::frame::keymap::{KeyChord, KeyName, Mods};
use view_model::action::SessionId as StoreSessionId;

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, fixtures, host_id, open_path, store_id, test_field, test_keys};

/// A Home folder with one folder and two files of known sizes.
fn platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("home")
        .file("home/alpha.txt", b"1234")
        .file("home/beta.txt", b"12345678")
        .dir("home/docs")
        .file("home/docs/report.pdf", b"%PDF-1.4")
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

fn driver(plugins: Vec<std::path::PathBuf>) -> HeadlessDriver {
    let mut driver = HeadlessDriver::over_platform(platform(), plugins).expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.plugin.is_some());
    driver
}

fn view_ids(driver: &HeadlessDriver) -> BTreeSet<StoreSessionId> {
    driver.state().selection.ids().clone()
}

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

/// `SelectAll` with no Template_State selects every visible location entry
/// (Requirement 15.8).
#[test]
fn select_all_without_a_template_selects_every_visible_entry() {
    let mut driver = driver(vec![fixtures::tree_root()]);
    driver.wait_until(|state| state.template.is_some());
    if let Some(template) = driver.state_mut().template.take() {
        template.discard();
    }
    let expected: BTreeSet<StoreSessionId> = driver
        .state()
        .store
        .entries()
        .iter()
        .map(|entry| entry.id.clone())
        .collect();
    assert_eq!(expected.len(), 3, "two files and one folder are visible");

    driver.send(ctrl_a());

    assert_eq!(view_ids(&driver), expected);
}

/// `SelectAll` with a Template_State selects exactly its Display_Order
/// (Requirement 15.7).
#[test]
fn select_all_with_a_template_selects_the_display_order() {
    let mut driver = driver(vec![fixtures::tree_root()]);
    driver.wait_until(|state| state.template.is_some());
    let expected: BTreeSet<StoreSessionId> = driver
        .state()
        .template
        .as_ref()
        .expect("the template")
        .display()
        .entry_ids
        .iter()
        .cloned()
        .collect();

    driver.send(ctrl_a());

    assert_eq!(view_ids(&driver), expected);
    assert_eq!(
        driver.state().frame.pane.selection.count,
        expected.len() as u64
    );
}

/// The summary counts files, folders and the bytes of the selected files
/// (Requirement 15.11).
#[test]
fn the_summary_counts_files_folders_and_bytes() {
    let mut driver = driver(vec![fixtures::tree_root()]);
    driver.wait_until(|state| state.template.is_some());

    driver.send(ctrl_a());

    let summary = driver.state().frame.pane.selection;
    assert_eq!(summary.count, 3);
    assert_eq!(summary.folders, 1);
    assert_eq!(summary.files, 2);
    assert_eq!(summary.files + summary.folders, summary.count);
    assert!(
        summary.file_bytes >= 12,
        "both files contribute their bytes: {summary:?}"
    );
}

/// `ClearSelection` empties the selection and the status bar
/// (Requirement 15.9).
#[test]
fn clear_selection_empties_it() {
    let mut driver = driver(vec![fixtures::tree_root()]);
    driver.wait_until(|state| state.template.is_some());
    driver.send(ctrl_a());
    assert!(!view_ids(&driver).is_empty());

    driver.send(Msg::Frame(FrameMessage::TextFocusResolved {
        chord: KeyChord {
            key: KeyName::Escape,
            mods: Mods::default(),
        },
        focused: false,
    }));

    assert!(view_ids(&driver).is_empty());
    assert_eq!(driver.state().frame.pane.selection.count, 0);
}

/// A renamed selected id is replaced by the new one (Requirement 15.5).
#[test]
fn a_renamed_selected_id_is_replaced() {
    let mut driver = driver(vec![fixtures::tree_root()]);
    driver.wait_until(|state| state.template.is_some());
    let alpha = store_id(&driver, "alpha.txt").expect("alpha is listed");
    let old = HostSessionId::from(alpha.clone());
    let commands = morph::update::deliver_action(
        driver.state_mut(),
        view_model::action::Action::select([alpha.clone()]),
    );
    driver.run_commands(commands);
    assert_eq!(view_ids(&driver), BTreeSet::from([alpha.clone()]));

    driver.apply(&FixtureChange::Rename {
        from: "home/alpha.txt".into(),
        to: "home/renamed.txt".into(),
    });
    driver.wait_until(|state| {
        state
            .entries
            .location
            .iter()
            .any(|(_, entry)| entry.display_name == "renamed.txt")
    });

    let renamed = store_id(&driver, "renamed.txt").expect("renamed is listed");
    assert_eq!(view_ids(&driver), BTreeSet::from([renamed]));
    assert!(
        !view_ids(&driver).contains(&alpha),
        "the old Session_Id left the selection"
    );
    assert!(
        !live_ids(&driver).contains(&old),
        "the old id is gone from the model"
    );
}

/// The plugin's `data.selection` equals the Shell's Selection
/// (Requirement 15.3).
#[test]
fn the_plugins_data_selection_equals_the_shells_selection() {
    let mut driver = driver(vec![fixtures::data_probe_root()]);
    driver.wait_until(|state| {
        state.plugin.as_ref().is_some_and(|plugin| {
            plugin.plugins().first().is_some_and(|info| {
                plugin
                    .test_data(&info.id)
                    .ok()
                    .is_some_and(|data| test_field(&data, "selection").is_some())
            })
        })
    });
    driver.wait_until(|state| state.template.is_some());

    driver.send(ctrl_a());

    let data = driver
        .state()
        .plugin
        .as_ref()
        .expect("the runtime")
        .plugins()
        .first()
        .and_then(|info| {
            driver
                .state()
                .plugin
                .as_ref()
                .expect("the runtime")
                .test_data(&info.id)
                .ok()
        })
        .expect("the plugin answered");
    let plugin_ids: BTreeSet<String> =
        test_keys(test_field(&data, "selection").expect("selection"))
            .into_iter()
            .collect();
    let shell_ids: BTreeSet<String> = view_ids(&driver)
        .iter()
        .map(|id| id.as_str().to_owned())
        .collect();

    assert_eq!(plugin_ids, shell_ids);
}

/// The ids the probe plugin currently sees in `data.selection`.
fn plugin_selection_ids(state: &AppState) -> BTreeSet<String> {
    let plugin = state.plugin.as_ref().expect("the runtime");
    let info = plugin.plugins().first().expect("the probe plugin").clone();
    let data = plugin.test_data(&info.id).expect("the plugin answered");
    test_keys(test_field(&data, "selection").expect("selection"))
        .into_iter()
        .collect()
}

/// Removing a context item goes through `selection::deselect`, which must
/// push the smaller Selection to the host as well as drop it in the Shell
/// (Requirement 15.3).
#[test]
fn removing_a_context_item_deselects_it_in_the_host_too() {
    let mut driver = driver(vec![fixtures::data_probe_root()]);
    driver.wait_until(|state| {
        state.plugin.as_ref().is_some_and(|plugin| {
            plugin.plugins().first().is_some_and(|info| {
                plugin
                    .test_data(&info.id)
                    .ok()
                    .is_some_and(|data| test_field(&data, "selection").is_some())
            })
        })
    });
    driver.wait_until(|state| state.template.is_some());
    let alpha = store_id(&driver, "alpha.txt").expect("alpha is listed");
    let beta = store_id(&driver, "beta.txt").expect("beta is listed");
    let commands = morph::update::deliver_action(
        driver.state_mut(),
        view_model::action::Action::select([alpha.clone(), beta.clone()]),
    );
    driver.run_commands(commands);
    assert_eq!(
        view_ids(&driver),
        BTreeSet::from([alpha.clone(), beta.clone()])
    );

    let alpha_host = host_id(&driver, "alpha.txt").expect("alpha has a host id");
    driver.send(Msg::Frame(FrameMessage::Assistant(
        PanelMessage::ContextItemRemoved(alpha_host.as_str().to_owned()),
    )));

    driver.wait_until(|state| state.selection.len() == 1 && !state.selection.contains(&alpha));
    let beta_host = host_id(&driver, "beta.txt").expect("beta has a host id");
    let expected = BTreeSet::from([beta_host.as_str().to_owned()]);
    driver.wait_until(|state| plugin_selection_ids(state) == expected);
    assert_eq!(view_ids(&driver), BTreeSet::from([beta]));
}

/// The panel's context list follows the open Location, not the previous one
/// (Requirement 9.4).
#[test]
fn context_items_follow_the_open_location() {
    let mut driver = driver(vec![fixtures::tree_root()]);
    driver.wait_until(|state| state.template.is_some());
    let alpha = store_id(&driver, "alpha.txt").expect("alpha is listed");
    let commands = morph::update::deliver_action(
        driver.state_mut(),
        view_model::action::Action::select([alpha]),
    );
    driver.run_commands(commands);
    assert_eq!(
        driver
            .state()
            .frame
            .assistant
            .context_items
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        ["alpha.txt"]
    );

    open_path(&mut driver, &fake_path("home/docs"));
    driver.wait_until(|state| {
        state.template.is_some()
            && state
                .entries
                .location
                .iter()
                .any(|(_, entry)| entry.display_name == "report.pdf")
            && state
                .frame
                .assistant
                .context_items
                .iter()
                .all(|item| item.name != "alpha.txt")
    });
    assert!(
        driver.state().frame.assistant.context_items.is_empty(),
        "leaving the Location clears its selected context"
    );

    let report = store_id(&driver, "report.pdf").expect("report is listed");
    let commands = morph::update::deliver_action(
        driver.state_mut(),
        view_model::action::Action::select([report]),
    );
    driver.run_commands(commands);
    assert_eq!(
        driver
            .state()
            .frame
            .assistant
            .context_items
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        ["report.pdf"]
    );
}
