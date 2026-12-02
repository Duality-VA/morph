//! Golden ViewNode JSON for a fixture plugin (Requirement 26.7) and for the
//! shipped plugins (Requirement 24).

mod golden_support;
mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, ProviderId, Timestamp, VfsPath};
use engine_fs_local::testing::FakePlatform;
use plugin_host::{
    Action, ActionKey, ActionValue, LocationEvent, Responses, Runtime, RuntimeConfig, Seq,
    ViewAddress, ViewInstanceId, ViewNode,
};

use golden_support::{PageDescription, Record};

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
        details: Default::default(),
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

const MIXED_PAGE: PageDescription = PageDescription {
    folder: "mixed",
    records: &[
        Record {
            name: "bundle.zip",
            kind: EntryKind::File,
            size: Some(22),
            modified: 1_700_000_000_000,
        },
        Record {
            name: "logo.png",
            kind: EntryKind::File,
            size: Some(67),
            modified: 1_700_000_001_000,
        },
        Record {
            name: "main.rs",
            kind: EntryKind::File,
            size: Some(42),
            modified: 1_700_000_002_000,
        },
        Record {
            name: "readme.txt",
            kind: EntryKind::File,
            size: Some(96),
            modified: 1_700_000_003_000,
        },
        Record {
            name: "report.pdf",
            kind: EntryKind::File,
            size: Some(142),
            modified: 1_700_000_004_000,
        },
        Record {
            name: "sub",
            kind: EntryKind::Directory,
            size: None,
            modified: 1_700_000_005_000,
        },
        Record {
            name: "todo.md",
            kind: EntryKind::File,
            size: Some(49),
            modified: 1_700_000_006_000,
        },
    ],
};

const NOTES_PAGE: PageDescription = PageDescription {
    folder: "notes",
    records: &[
        Record {
            name: "block.md",
            kind: EntryKind::File,
            size: Some(83),
            modified: 1_700_000_000_000,
        },
        Record {
            name: "empty-title.md",
            kind: EntryKind::File,
            size: Some(92),
            modified: 1_700_000_001_000,
        },
        Record {
            name: "inline.md",
            kind: EntryKind::File,
            size: Some(88),
            modified: 1_700_000_002_000,
        },
        Record {
            name: "plain.md",
            kind: EntryKind::File,
            size: Some(71),
            modified: 1_700_000_003_000,
        },
        Record {
            name: "scalar.md",
            kind: EntryKind::File,
            size: Some(57),
            modified: 1_700_000_004_000,
        },
        Record {
            name: "second-paragraph.md",
            kind: EntryKind::File,
            size: Some(114),
            modified: 1_700_000_005_000,
        },
    ],
};

fn start(folder: &str) -> (support::Harness, Runtime, Responses) {
    let harness = support::Harness::fake(golden_support::fixture_platform(folder));
    let (runtime, responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![golden_support::repo_plugins()],
        fs: Some(harness.access.clone()),
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    });
    (harness, runtime, responses)
}

fn next_response(responses: &mut Responses, deadline: Instant) -> plugin_host::Response {
    loop {
        if let Ok(response) = responses.try_recv() {
            return response;
        }
        assert!(Instant::now() < deadline, "no response before the deadline");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn next_rendered(runtime: &mut Runtime, responses: &mut Responses) -> ViewNode {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let response = next_response(responses, deadline);
        for event in runtime.observe(&response) {
            if let LocationEvent::Rendered(view) = event {
                return view.node;
            }
        }
    }
}

fn open(runtime: &mut Runtime, responses: &mut Responses, page: &PageDescription) -> ViewNode {
    let page = page.page(&FakePlatform::root());
    runtime.open_location(page.path.clone());
    runtime.add_page(page).expect("page");
    next_rendered(runtime, responses)
}

fn choose(runtime: &mut Runtime, responses: &mut Responses, view: &ViewAddress) -> ViewNode {
    for event in runtime.choose_view(view).expect("the view is offered") {
        if let LocationEvent::Rendered(rendered) = event {
            return rendered.node;
        }
    }
    next_rendered(runtime, responses)
}

fn address(runtime: &Runtime, text: &str) -> ViewAddress {
    runtime
        .views()
        .into_iter()
        .find(|view| view.address.as_str() == text)
        .unwrap_or_else(|| panic!("view {text} is registered"))
        .address
}

#[test]
fn mixed_page_description_names_match_the_fixture_folder() {
    MIXED_PAGE.assert_names_match_folder();
}

#[test]
fn notes_page_description_names_match_the_fixture_folder() {
    NOTES_PAGE.assert_names_match_folder();
}

#[test]
fn shipped_default_explorer_details_matches_golden() {
    let (_harness, mut runtime, mut responses) = start("mixed");
    let node = open(&mut runtime, &mut responses, &MIXED_PAGE);
    golden_support::check_golden("default-explorer-details", &node);
}

#[test]
fn shipped_default_explorer_tree_matches_golden() {
    let (_harness, mut runtime, mut responses) = start("mixed");
    let _ = open(&mut runtime, &mut responses, &MIXED_PAGE);
    let tree = address(&runtime, "default-explorer.tree");
    let node = choose(&mut runtime, &mut responses, &tree);
    golden_support::check_golden("default-explorer-tree", &node);
}

#[test]
fn shipped_default_explorer_icons_matches_golden() {
    let (_harness, mut runtime, mut responses) = start("mixed");
    let _ = open(&mut runtime, &mut responses, &MIXED_PAGE);
    let icons = address(&runtime, "default-explorer.icons");
    let node = choose(&mut runtime, &mut responses, &icons);
    golden_support::check_golden("default-explorer-icons", &node);
}

/// Renders the notes view after the scraper has run every entry, returning the
/// instance, render id, and node of the final render.
fn notes_render(
    runtime: &mut Runtime,
    responses: &mut Responses,
    page: &PageDescription,
) -> (ViewInstanceId, Seq, ViewNode) {
    let page = page.page(&FakePlatform::root());
    runtime.open_location(page.path.clone());
    runtime.add_page(page).expect("page");
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut scraped = false;
    loop {
        let response = next_response(responses, deadline);
        for event in runtime.observe(&response) {
            match event {
                // The scrape counter increments before the scraped fields are
                // applied, so a render can be observed while `run` already
                // reads complete. Wait for the progress report that says every
                // entry is done, the way `notes_support::Page::settle` does.
                LocationEvent::ScrapeProgress { progress, .. }
                    if progress.total > 0 && progress.done == progress.total =>
                {
                    scraped = true;
                }
                LocationEvent::Rendered(view) if scraped => {
                    return (view.instance, view.render_id, view.node);
                }
                _ => {}
            }
        }
    }
}

#[test]
fn shipped_notes_cards_by_tag_matches_golden() {
    let (_harness, mut runtime, mut responses) = start("notes");
    let (_instance, _render_id, node) = notes_render(&mut runtime, &mut responses, &NOTES_PAGE);
    golden_support::check_golden("notes-cards-by-tag", &node);
}

#[test]
fn shipped_notes_cards_no_grouping_matches_golden() {
    let (_harness, mut runtime, mut responses) = start("notes");
    let (instance, render_id, _node) = notes_render(&mut runtime, &mut responses, &NOTES_PAGE);
    let action = Action::new(BTreeMap::from([
        (
            ActionKey::Name("type".to_owned()),
            ActionValue::String("group".to_owned()),
        ),
        (
            ActionKey::Name("by".to_owned()),
            ActionValue::String("none".to_owned()),
        ),
    ]))
    .expect("the no-grouping action");
    runtime
        .deliver_action(instance, render_id, action)
        .expect("the no-grouping action is delivered");
    let node = next_rendered(&mut runtime, &mut responses);
    golden_support::check_golden("notes-cards-no-grouping", &node);
}

#[test]
fn shipped_golden_directory_holds_exactly_the_five_files() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/shipped");
    let mut names: Vec<String> = std::fs::read_dir(&directory)
        .expect("the golden directory")
        .map(|entry| {
            entry
                .expect("a golden entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            "default-explorer-details.json",
            "default-explorer-icons.json",
            "default-explorer-tree.json",
            "notes-cards-by-tag.json",
            "notes-cards-no-grouping.json",
        ]
    );
}

#[test]
fn shipped_goldens_contain_no_native_path_or_machine_time() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/shipped");
    for name in [
        "default-explorer-details.json",
        "default-explorer-icons.json",
        "default-explorer-tree.json",
        "notes-cards-by-tag.json",
        "notes-cards-no-grouping.json",
    ] {
        let text = std::fs::read_to_string(directory.join(name))
            .unwrap_or_else(|error| panic!("cannot read {name}: {error}"));
        for needle in ["/home/", "/Users/", "C:\\", "D:\\"] {
            assert!(!text.contains(needle), "{name} contains {needle}");
        }
        for token in text.split(|character: char| !character.is_ascii_digit()) {
            assert!(
                token.len() != 13,
                "{name} contains a 13-digit epoch value: {token}"
            );
        }
    }
}
