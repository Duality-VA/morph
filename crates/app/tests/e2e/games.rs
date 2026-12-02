//! The games Folder_Scraper through the Shell (Requirement 32.6, 35.1).
//!
//! The scraper fills `poster` `file` fields on the game folders, and scrolling
//! the cards makes no engine call on the Update_Function's thread.

use std::path::Path;
use std::time::Duration;

use engine_core::{ProviderId, VfsPath};
use morph::message::Msg;
use view_host::view_area::ViewAreaMessage;
use view_model::field::FieldName;
use view_model::value::FieldValue;

use crate::support::driver::HeadlessDriver;
use crate::support::{fixtures, open_path};

/// Scraping shares the machine with the whole suite.
const WAIT: Duration = Duration::from_secs(60);

/// Copies the committed games fixture into a real temporary folder.
fn copy_games(target: &Path) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/demo/games");
    fn copy(source: &Path, target: &Path) {
        std::fs::create_dir_all(target).expect("a folder");
        for entry in std::fs::read_dir(source).expect("the games fixture") {
            let entry = entry.expect("an entry");
            let to = target.join(entry.file_name());
            if entry.file_type().expect("a kind").is_dir() {
                copy(&entry.path(), &to);
            } else {
                std::fs::copy(entry.path(), to).expect("a game file");
            }
        }
    }
    copy(&source, target);
}

#[test]
fn the_games_scraper_fills_poster_file_fields_and_scrolling_makes_no_engine_call() {
    let data = tempfile::tempdir().expect("a data folder");
    copy_games(data.path());
    let mut driver =
        HeadlessDriver::over_vfs(morph::engine::local_vfs(), vec![fixtures::games_root()])
            .expect("a driver");
    driver.boot();
    let games = VfsPath::new(ProviderId::new(morph::engine::PROVIDER_ID), data.path())
        .expect("an absolute folder");
    open_path(&mut driver, &games);

    let poster = FieldName::new("poster").expect("a field name");
    let creator = FieldName::new("creator").expect("a field name");
    assert!(
        driver.wait_until_within(WAIT, |state| {
            let posters = state
                .fields
                .values()
                .filter(|fields| matches!(fields.get(&poster), Some(FieldValue::File(_))))
                .count();
            posters >= 7
                && state.fields.values().any(|fields| {
                    matches!(fields.get(&creator), Some(FieldValue::Text(text)) if !text.is_empty())
                })
        }),
        "the games scraper never filled its fields"
    );

    // A card grid of seven posters scrolls without a filesystem call on the
    // driving thread; the thumbnails decode on the Async_Runtime.
    let generation = driver.state().view_area.generation();
    for offset in [120.0, 240.0, 360.0, 480.0] {
        driver.send(Msg::ViewArea(ViewAreaMessage::Scrolled {
            generation,
            node: 0,
            x: 0.0,
            y: offset,
        }));
        assert!(
            driver.vfs_calls_on_driving_thread().is_empty(),
            "scrolling made an engine call: {:?}",
            driver.vfs_calls_on_driving_thread()
        );
    }

    for fields in driver.state().fields.values() {
        if let Some(FieldValue::File(id)) = fields.get(&poster) {
            assert!(
                driver
                    .state()
                    .plugin
                    .as_ref()
                    .expect("the runtime")
                    .resolve_id(&plugin_host::SessionId::new(id.as_str()))
                    .is_some(),
                "a poster file id does not resolve"
            );
        }
    }
}
