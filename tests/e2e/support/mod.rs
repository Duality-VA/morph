//! Support modules of the end-to-end suite: the headless driver, the
//! recording `Vfs` wrapper, and the Fixture_Plugin locations.

use engine_core::{ProviderId, VfsPath};
use engine_fs_local::testing::FakePlatform;
use view_host::FrameMessage;

use driver::HeadlessDriver;

pub mod driver;
pub mod fixtures;
pub mod opener;
pub mod recording_vfs;
pub mod scenario;

/// An engine path inside the Fake_Provider's tree.
#[must_use]
pub fn fake_path(relative: &str) -> VfsPath {
    VfsPath::new(
        ProviderId::new(morph::engine::PROVIDER_ID),
        FakePlatform::path(relative),
    )
    .expect("an absolute Fake_Provider path")
}

/// Navigates through the frame's editable path bar, which is the public route
/// to a typed path.
///
/// # Panics
///
/// Panics when the Shell did not end up in `path`, which fails the test at the
/// navigation that refused.
pub fn open_path(driver: &mut HeadlessDriver, path: &VfsPath) {
    driver.send(morph::message::Msg::Frame(
        FrameMessage::PathBarBlankPressed,
    ));
    driver.send(morph::message::Msg::Frame(FrameMessage::PathEditChanged(
        path.display(),
    )));
    driver.send(morph::message::Msg::Frame(FrameMessage::PathEditSubmitted));
    assert_eq!(
        driver.state().location.as_ref(),
        Some(path),
        "the typed navigation did not open {}",
        path.display()
    );
}

/// The store entry with this display name, if the template can see it.
#[must_use]
pub fn store_entry(driver: &HeadlessDriver, name: &str) -> Option<view_host::template::StoreEntry> {
    driver
        .state()
        .store
        .entries()
        .iter()
        .find(|entry| entry.name == name)
        .cloned()
}

/// The Shell_Entry_List Session_Id of the entry with this display name.
#[must_use]
pub fn host_id(driver: &HeadlessDriver, name: &str) -> Option<plugin_host::SessionId> {
    driver
        .state()
        .entries
        .location
        .iter()
        .find(|(_, entry)| entry.display_name == name)
        .map(|(id, _)| id.clone())
}

/// The store Session_Id of the entry with this display name.
#[must_use]
pub fn store_id(driver: &HeadlessDriver, name: &str) -> Option<view_model::action::SessionId> {
    store_entry(driver, name).map(|entry| entry.id)
}

/// The store's row order as display names.
#[must_use]
pub fn store_names(driver: &HeadlessDriver) -> Vec<String> {
    driver
        .state()
        .store
        .entries()
        .iter()
        .map(|entry| entry.name.clone())
        .collect()
}

/// One field of a `TestValue` table, by string key.
#[must_use]
pub fn test_field<'a>(
    value: &'a plugin_host::TestValue,
    name: &str,
) -> Option<&'a plugin_host::TestValue> {
    let plugin_host::TestValue::Table(pairs) = value else {
        return None;
    };
    pairs.iter().find_map(|(key, value)| match key {
        plugin_host::TestValue::String(key) if key == name.as_bytes() => Some(value),
        _ => None,
    })
}

/// A `TestValue` string as text.
#[must_use]
pub fn test_text(value: &plugin_host::TestValue) -> Option<String> {
    match value {
        plugin_host::TestValue::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

/// The keys of a `TestValue` table, for the id set of `data.selection`.
#[must_use]
pub fn test_keys(value: &plugin_host::TestValue) -> Vec<String> {
    let plugin_host::TestValue::Table(pairs) = value else {
        return Vec::new();
    };
    pairs.iter().filter_map(|(key, _)| test_text(key)).collect()
}

/// The entries of a `data.entries`-shaped `TestValue` as `(id, table)` pairs.
#[must_use]
pub fn test_entries(value: &plugin_host::TestValue) -> Vec<(String, plugin_host::TestValue)> {
    let plugin_host::TestValue::Table(pairs) = value else {
        return Vec::new();
    };
    pairs
        .iter()
        .map(|(_, entry)| {
            let id = test_field(entry, "id")
                .and_then(test_text)
                .unwrap_or_default();
            (id, entry.clone())
        })
        .collect()
}

/// The keys of a `TestValue` table whose values are tables, for
/// `data.children` keyed by folder id.
#[must_use]
pub fn test_tables(
    value: &plugin_host::TestValue,
) -> Vec<(String, Vec<(String, plugin_host::TestValue)>)> {
    let plugin_host::TestValue::Table(pairs) = value else {
        return Vec::new();
    };
    pairs
        .iter()
        .filter_map(|(key, children)| {
            let key = test_text(key)?;
            Some((key, test_entries(children)))
        })
        .collect()
}
