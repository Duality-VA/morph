//! The games Folder_Scraper over the committed games fixture.
//!
//! It reads `poster.png` and `info.json` with `fs.find` and `doc.read`, and
//! returns a `file` field the cards view can draw.

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, Timestamp};
use engine_fs_local::testing::FakePlatform;
use plugin_host::{LocationEvent, Responses, Runtime, RuntimeConfig, SessionId};
use view_model::field::FieldName;
use view_model::value::FieldValue;

use support::Harness;

fn field_name(name: &str) -> FieldName {
    FieldName::new(name).expect("a valid field name")
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/demo/games")
        .canonicalize()
        .expect("the games fixture")
}

/// A fake tree holding the committed games fixture unchanged.
fn games_platform() -> FakePlatform {
    let root = fixtures();
    let mut builder = FakePlatform::builder().dir("root");
    for game in std::fs::read_dir(&root).expect("the games folder") {
        let game = game.expect("an entry").path();
        let name = game
            .file_name()
            .expect("a name")
            .to_string_lossy()
            .into_owned();
        builder = builder.dir(format!("root/{name}"));
        for file in std::fs::read_dir(&game).expect("a game folder") {
            let file = file.expect("an entry").path();
            let file_name = file
                .file_name()
                .expect("a name")
                .to_string_lossy()
                .into_owned();
            let bytes = std::fs::read(&file).expect("a fixture file");
            builder = builder.file(format!("root/{name}/{file_name}"), bytes);
        }
    }
    builder.build()
}

fn folder(name: &str, harness: &Harness) -> Entry {
    Entry {
        id: EntryId::new(name),
        path: harness.path(format!("root/{name}")),
        display_name: name.to_owned(),
        kind: EntryKind::Directory,
        size: None,
        modified_at: Some(Timestamp::from_millis(1)),
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden: false,
        symlink_target: None,
        details: Default::default(),
    }
}

fn start(harness: &Harness) -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scrape/games"),
        ],
        fs: Some(harness.access.clone()),
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    })
}

#[test]
fn the_games_folder_scraper_fills_poster_file_fields() {
    let harness = Harness::fake(games_platform());
    let (mut runtime, mut responses) = start(&harness);
    let root = harness.path("root");
    runtime.open_location(root.clone());
    let mut entries: Vec<Entry> = std::fs::read_dir(fixtures())
        .expect("the games folder")
        .map(|game| {
            let name = game
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned();
            folder(&name, &harness)
        })
        .collect();
    entries.sort_by(|left, right| left.display_name.cmp(&right.display_name));
    runtime
        .add_page(DirectoryPage {
            path: root,
            entries,
            next_cursor: None,
        })
        .expect("page");

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut settled: BTreeMap<String, view_model::value::FieldSet> = BTreeMap::new();
    let mut progress_done = 0;
    while Instant::now() < deadline {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                match event {
                    LocationEvent::ScrapeProgress { progress, .. } => {
                        progress_done = progress.done;
                    }
                    LocationEvent::Fields { entries, .. } => {
                        for (id, fields) in entries {
                            settled.insert(id.as_str().to_owned(), fields);
                        }
                    }
                    _ => {}
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
        if progress_done >= 7 && !settled.is_empty() {
            break;
        }
    }

    let games = std::fs::read_dir(fixtures())
        .expect("the games folder")
        .count();
    assert!(games >= 6, "the fixture has at least six games");
    assert_eq!(settled.len(), games, "{settled:?}");

    for (id, fields) in &settled {
        let Some(FieldValue::File(poster)) = fields.get(&field_name("poster")) else {
            panic!("{id} has no file poster: {fields:?}");
        };
        let resolved = runtime
            .resolve_id(&SessionId::from(poster.clone()))
            .unwrap_or_else(|| panic!("{id}'s poster id resolves"));
        assert_eq!(resolved.name, "poster.png");
        assert!(
            fields.contains_key(&field_name("creator")),
            "{id}: {fields:?}"
        );
    }
}
