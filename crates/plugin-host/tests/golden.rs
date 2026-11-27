//! Golden ViewNode JSON for a fixture plugin (Requirement 26.7).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, ProviderId, Timestamp, VfsPath};
use plugin_host::{LocationEvent, Responses, Runtime, RuntimeConfig, ViewNode};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golden")
}

fn golden_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/view.json")
}

fn path(name: &str) -> VfsPath {
    VfsPath::new(
        ProviderId::new("fake"),
        std::env::temp_dir().join("morph-golden").join(name),
    )
    .expect("absolute")
}

fn entry(name: &str, size: u64, modified: i64) -> Entry {
    Entry {
        id: EntryId::new(name),
        path: path(name),
        display_name: name.to_owned(),
        kind: EntryKind::File,
        size: Some(size),
        modified_at: Some(Timestamp::from_millis(modified)),
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden: false,
        symlink_target: None,
    }
}

#[test]
fn the_fixture_view_matches_the_committed_json() {
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![root()],
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    });
    let location = path("root");
    runtime.open_location(location.clone());
    runtime
        .add_page(DirectoryPage {
            path: location,
            entries: vec![
                entry("alpha.txt", 10, 1_700_000_000_000),
                entry("beta.md", 2_048, 1_700_000_100_000),
            ],
            next_cursor: None,
        })
        .expect("page");

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut node: Option<ViewNode> = None;
    while Instant::now() < deadline && node.is_none() {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(view) = event {
                    node = Some(view.node);
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let node = node.expect("a rendered view");
    let actual = plugin_host::print::canonical_json(&node);
    let expected = std::fs::read_to_string(golden_path()).unwrap_or_default();
    // Git may check the committed file out with CRLF on Windows; the printer's
    // own bytes are still compared after normalising only that checkout detail.
    let expected = expected.replace("\r\n", "\n");
    if actual != expected {
        let _: &Responses = &responses;
        panic!("golden JSON differs\nexpected:\n{expected}\nactual:\n{actual}");
    }
}
