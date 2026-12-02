//! The Grant_Store and the landing Permission rows (Requirement 47).
//!
//! Task 5.18: a bundled plugin's declared Permission is granted on discovery,
//! the landing row shows the state, a revoke discards the cached hidden
//! results and rescrapes, and a grant brings them back. The UI controls that
//! call the entry points arrive with task 5.27, so these tests drive the Shell
//! entry points and run the Commands they return through the Update_Function.

use engine_core::RootKind;
use engine_fs_local::testing::FakePlatform;
use morph::message::Msg;
use plugin_host::Permission;
use view_host::FrameMessage;
use view_model::field::FieldName;
use view_model::project::{PermissionState, PluginRow};
use view_model::value::FieldValue;

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, fixtures, open_path};

const PLUGIN: &str = "permissions";

/// A Home folder with one visible and one hidden child folder. Each child has
/// a hidden file of its own.
fn platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("home")
        .dir("home/work")
        .file("home/work/plan.txt", b"plan")
        .file("home/work/.cache", b"cache")
        .hidden("home/work/.cache")
        .dir("home/plain")
        .file("home/plain/notes.txt", b"notes")
        .add_root("home", None, RootKind::Home)
        .build()
}

fn driver() -> HeadlessDriver {
    let mut driver = HeadlessDriver::over_platform(platform(), vec![fixtures::permissions_root()])
        .expect("a driver");
    driver.boot();
    driver
}

fn row(driver: &HeadlessDriver) -> PluginRow {
    morph::assistant::project::landing_rows(driver.state())
        .into_iter()
        .find(|row| row.id == PLUGIN)
        .expect("the permissions plugin is on the landing")
}

fn hidden_counts(driver: &HeadlessDriver) -> Vec<String> {
    let name = FieldName::new("hidden_count").expect("a field name");
    let mut counts: Vec<String> = driver
        .state()
        .fields
        .values()
        .filter_map(|fields| fields.get(&name))
        .filter_map(|value| match value {
            FieldValue::Text(text) => Some(text.clone()),
            _ => None,
        })
        .collect();
    counts.sort();
    counts
}

/// The bundled plugin's own declaration is granted at startup and written.
#[test]
fn a_bundled_declaration_is_granted_on_discovery() {
    let driver = driver();
    let id = plugin_host::manifest::PluginId::parse(PLUGIN).expect("an id");

    assert!(
        driver
            .state()
            .grants
            .get(&id, Permission::HiddenEntries)
            .is_some(),
        "the bundled plugin was not granted its declared permission"
    );
    assert_eq!(
        row(&driver)
            .permissions
            .iter()
            .map(|permission| (permission.permission.as_str(), permission.state))
            .collect::<Vec<_>>(),
        [("hidden_entries", PermissionState::Granted)]
    );
    assert!(
        driver.state().config_dir.plugin_grants().exists(),
        "the bundled grant was not written to the Grant_Store"
    );
}

/// With the grant the scraper counts hidden children; a revoke discards the
/// cached values and rescrapes without the grant, so the field goes missing.
#[test]
fn a_revoke_rescrapes_without_hidden_entries_and_a_grant_brings_them_back() {
    let mut driver = driver();
    open_path(&mut driver, &fake_path("home"));
    driver.wait_until(|state| {
        state.fields.values().any(|fields| {
            fields
                .get(&FieldName::new("hidden_count").expect("name"))
                .is_some()
        })
    });

    assert_eq!(hidden_counts(&driver), ["0", "1"]);

    let commands =
        morph::grants::revoke_from_panel(driver.state_mut(), PLUGIN, Permission::HiddenEntries);
    driver.run_commands(commands);

    assert_eq!(row(&driver).permissions[0].state, PermissionState::Pending);
    // The rescrape answers NotGranted without a filesystem call. Poll for a
    // while so a response that would re-add the field has time to arrive; the
    // Response count itself differs between platforms and hosts.
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        driver.send(Msg::Frame(FrameMessage::Tick(std::time::Instant::now())));
        if !hidden_counts(&driver).is_empty() {
            break;
        }
    }
    assert_eq!(hidden_counts(&driver), Vec::<String>::new());

    let commands =
        morph::grants::grant_from_panel(driver.state_mut(), PLUGIN, Permission::HiddenEntries);
    driver.run_commands(commands);

    assert_eq!(row(&driver).permissions[0].state, PermissionState::Granted);
    driver.wait_until(|state| {
        state.fields.values().any(|fields| {
            fields
                .get(&FieldName::new("hidden_count").expect("name"))
                .is_some()
        })
    });
    assert_eq!(hidden_counts(&driver), ["0", "1"]);
}

/// A revoke removes the grant from the store as well as the runtime.
#[test]
fn a_revoke_writes_the_store_without_the_grant() {
    let mut driver = driver();
    let commands =
        morph::grants::revoke_from_panel(driver.state_mut(), PLUGIN, Permission::HiddenEntries);
    driver.run_commands(commands);

    let id = plugin_host::manifest::PluginId::parse(PLUGIN).expect("an id");
    assert!(
        driver
            .state()
            .grants
            .get(&id, Permission::HiddenEntries)
            .is_none()
    );
    let read = morph::grants::load(&driver.state().config_dir.plugin_grants());
    let morph::grants::GrantsLoad::Loaded(stored) = read else {
        panic!("the store did not read back: {read:?}");
    };
    assert!(stored.get(&id, Permission::HiddenEntries).is_none());
}
