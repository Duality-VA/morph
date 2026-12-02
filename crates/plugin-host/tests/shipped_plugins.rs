//! Checks the shipped default-explorer plugin (Requirement 18).

use std::path::{Path, PathBuf};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::{LocationEvent, Responses, Runtime, RuntimeConfig, ViewAddress, ViewChoice};
use view_model::field::FieldRef;
use view_model::node::ViewNode;

/// The repository `plugins/` directory, from this crate's manifest directory.
fn repo_plugins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins")
}

fn start() -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![repo_plugins()],
        ..RuntimeConfig::default()
    })
}

fn base() -> PathBuf {
    std::env::temp_dir().join("morph-default-explorer")
}

fn location() -> VfsPath {
    VfsPath::new(ProviderId::new("test"), base()).expect("an absolute location")
}

fn page() -> DirectoryPage {
    DirectoryPage {
        path: location(),
        entries: vec![Entry {
            id: EntryId::new("a.txt"),
            path: VfsPath::new(ProviderId::new("test"), base().join("a.txt"))
                .expect("an absolute entry path"),
            display_name: "a.txt".to_owned(),
            kind: EntryKind::File,
            size: Some(3),
            modified_at: Some(engine_core::Timestamp(1_700_000_000_000)),
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        }],
        next_cursor: None,
    }
}

fn next_response(responses: &mut Responses) -> plugin_host::Response {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        if let Ok(response) = responses.try_recv() {
            return response;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no response before the deadline"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// Opens the location, feeds one page, and returns the choice and the first
/// rendered node without dropping either event.
fn boot(runtime: &mut Runtime, responses: &mut Responses) -> (ViewChoice, ViewNode) {
    runtime.open_location(location());
    let _ = runtime.add_page(page()).expect("page");
    let mut choice = None;
    let mut rendered = None;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while choice.is_none() || rendered.is_none() {
        let response = next_response(responses);
        for event in runtime.observe(&response) {
            match event {
                LocationEvent::ViewChosen(chosen) => choice = Some(chosen),
                LocationEvent::Rendered(view) => rendered = Some(view.node),
                _ => {}
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the first choice and render timed out"
        );
    }
    (
        choice.expect("the host chose a view"),
        rendered.expect("the view rendered"),
    )
}

fn next_rendered(runtime: &mut Runtime, responses: &mut Responses) -> ViewNode {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let response = next_response(responses);
        for event in runtime.observe(&response) {
            if let LocationEvent::Rendered(view) = event {
                return view.node;
            }
        }
        assert!(std::time::Instant::now() < deadline, "the render timed out");
    }
}

/// Chooses a view and returns its next render, whether the choice handler
/// already produced it or it arrives on a later response.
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
fn default_explorer_manifest_passes_discovery_with_no_diagnostics() {
    let discovery = plugin_host::discover(&[repo_plugins()]);
    let plugin = discovery
        .plugins
        .iter()
        .find(|plugin| plugin.manifest.id().as_str() == "default-explorer")
        .expect("the default explorer is discovered");
    assert_eq!(plugin.manifest.id().as_str(), "default-explorer");
    assert!(
        plugin.warnings.is_empty(),
        "the manifest has no unknown keys"
    );
    assert!(
        discovery.diagnostics.iter().all(|diagnostic| diagnostic
            .plugin
            .as_ref()
            .is_none_or(|id| id.as_str() != "default-explorer")),
        "no discovery diagnostic names the default explorer"
    );

    let (runtime, _responses) = start();
    assert!(
        runtime
            .runtime_diagnostics()
            .iter()
            .all(|diagnostic| diagnostic
                .plugin
                .as_ref()
                .is_none_or(|id| id.as_str() != "default-explorer")),
        "no runtime diagnostic names the default explorer"
    );
}

#[test]
fn default_explorer_declares_the_three_views() {
    let (runtime, _responses) = start();
    let mut mine: Vec<(String, String)> = runtime
        .views()
        .into_iter()
        .filter(|view| view.address.as_str().starts_with("default-explorer."))
        .map(|view| (view.address.as_str().to_owned(), view.title))
        .collect();
    mine.sort();
    assert_eq!(
        mine,
        vec![
            ("default-explorer.details".to_owned(), "Details".to_owned()),
            ("default-explorer.icons".to_owned(), "Icons".to_owned()),
            ("default-explorer.tree".to_owned(), "Tree".to_owned()),
        ]
    );
}

#[test]
fn default_explorer_matches_scores_one_for_every_view() {
    let (mut runtime, mut responses) = start();
    let (choice, _node) = boot(&mut runtime, &mut responses);
    for text in [
        "default-explorer.details",
        "default-explorer.icons",
        "default-explorer.tree",
    ] {
        let offered = choice
            .offered
            .iter()
            .find(|offered| offered.address.as_str() == text)
            .unwrap_or_else(|| panic!("{text} is offered"));
        assert_eq!(offered.score, 1.0, "{text}");
    }
}

#[test]
fn details_view_declares_the_four_columns() {
    let (mut runtime, mut responses) = start();
    let (_, node) = boot(&mut runtime, &mut responses);
    let ViewNode::Table(table) = node else {
        panic!("details renders a table, found {node:?}");
    };
    let columns: Vec<(FieldRef, Option<String>)> = table
        .columns
        .iter()
        .map(|column| (column.field.clone(), column.label.clone()))
        .collect();
    assert_eq!(columns.len(), 4);
    assert_eq!(columns[0].0, FieldRef::Name);
    assert_eq!(columns[1].0, FieldRef::Size);
    assert_eq!(columns[2].0, FieldRef::Kind);
    assert_eq!(columns[2].1.as_deref(), Some("Type"));
    assert_eq!(columns[3].0, FieldRef::Modified);
}

#[test]
fn details_view_makes_no_fmt_call() {
    let source = std::fs::read_to_string(repo_plugins().join("default-explorer/views/details.lua"))
        .expect("details.lua is readable");
    assert!(
        !source.contains("fmt."),
        "the table formats cells by field type; details.lua must not call fmt.*"
    );
}

#[test]
fn tree_and_icons_render_their_templates() {
    let (mut runtime, mut responses) = start();
    let _ = boot(&mut runtime, &mut responses);

    let tree = address(&runtime, "default-explorer.tree");
    let node = choose(&mut runtime, &mut responses, &tree);
    assert!(
        matches!(node, ViewNode::Tree(_)),
        "tree renders a tree, found {node:?}"
    );

    let icons = address(&runtime, "default-explorer.icons");
    let node = choose(&mut runtime, &mut responses, &icons);
    assert!(
        matches!(node, ViewNode::Grid(_)),
        "icons renders a grid, found {node:?}"
    );
}

#[test]
fn default_explorer_readme_states_public_api_only() {
    let readme = std::fs::read_to_string(repo_plugins().join("default-explorer/README.md"))
        .expect("README.md is readable");
    assert!(
        readme.contains("Public_API"),
        "the README names the Public_API"
    );
    for view in ["Details", "Tree", "Icons"] {
        assert!(readme.contains(view), "the README describes {view}");
    }
}

#[test]
fn notes_readme_describes_the_view_the_front_matter_and_the_read_limit() {
    let readme = std::fs::read_to_string(repo_plugins().join("notes/README.md"))
        .expect("README.md is readable");
    for text in ["cards", "Notes", "title", "tags"] {
        assert!(readme.contains(text), "the README describes {text:?}");
    }
    assert!(
        readme.contains("8 KiB") || readme.contains("8,192") || readme.contains("8192"),
        "the README states the 8 KiB read limit"
    );
}
