//! Example tests for the shipped notes plugin (Requirements 20, 21, 22).

mod notes_support;

use std::collections::BTreeMap;

use engine_core::EntryKind;
use plugin_host::{Action, ViewNode};
use view_model::node::ButtonStyle;
use view_model::template::GridSpec;

use notes_support::{list_of, offered, open_and_score, start};

// --- Requirement 20: the package and its `matches` -----------------------

#[test]
fn notes_manifest_passes_discovery_with_no_diagnostics() {
    let discovery = plugin_host::discover(&[notes_support::repo_plugins()]);
    let plugin = discovery
        .plugins
        .iter()
        .find(|plugin| plugin.manifest.id().as_str() == "notes")
        .expect("the notes plugin is discovered");
    assert!(
        plugin.warnings.is_empty(),
        "the manifest has no unknown keys"
    );
    assert!(
        discovery.diagnostics.iter().all(|diagnostic| diagnostic
            .plugin
            .as_ref()
            .is_none_or(|id| id.as_str() != "notes")),
        "no discovery diagnostic names notes"
    );
    let (runtime, _responses) = start();
    assert!(
        runtime
            .runtime_diagnostics()
            .iter()
            .all(|diagnostic| diagnostic
                .plugin
                .as_ref()
                .is_none_or(|id| id.as_str() != "notes")),
        "no runtime diagnostic names notes"
    );
}

#[test]
fn notes_declares_one_view_cards_titled_notes() {
    let (runtime, _responses) = start();
    let views: Vec<_> = runtime
        .views()
        .into_iter()
        .filter(|view| view.address.as_str().starts_with("notes."))
        .collect();
    assert_eq!(views.len(), 1, "{views:?}");
    assert_eq!(views[0].address.as_str(), "notes.cards");
    assert_eq!(views[0].title, "Notes");
}

#[test]
fn matches_scores_60_at_exactly_half_markdown() {
    let (mut runtime, mut responses) = start();
    let choice = open_and_score(&mut runtime, &mut responses, &["a.md", "b.txt"]);
    assert_eq!(offered(&choice, "notes.cards"), Some(60.0));
}

#[test]
fn matches_scores_0_below_half_markdown() {
    let (mut runtime, mut responses) = start();
    let choice = open_and_score(&mut runtime, &mut responses, &["a.md", "b.txt", "c.txt"]);
    assert_eq!(offered(&choice, "notes.cards"), None);
    assert_matches_quiet(&runtime);
}

#[test]
fn matches_scores_0_for_an_empty_sample() {
    let (mut runtime, mut responses) = start();
    let choice = open_and_score(&mut runtime, &mut responses, &[]);
    assert_eq!(offered(&choice, "notes.cards"), None);
    assert_matches_quiet(&runtime);
}

fn assert_matches_quiet(runtime: &plugin_host::Runtime) {
    let plugin = runtime
        .plugins()
        .into_iter()
        .find(|plugin| plugin.id.as_str() == "notes")
        .expect("the notes plugin is loaded")
        .id;
    let errors: Vec<_> = runtime
        .diagnostics(&plugin)
        .expect("the notes diagnostics")
        .into_iter()
        .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "`matches` raised: {errors:?}");
}

// --- Requirement 21: the scraper -----------------------------------------

fn file(name: &str) -> (&str, EntryKind) {
    (name, EntryKind::File)
}

/// The title, tags, and excerpt of one scraped entry, as text.
fn fields_of(
    page: &notes_support::Page,
    name: &str,
) -> (Option<String>, Vec<String>, Option<String>) {
    let fields = page.fields_of(name);
    let title = fields.get("title").and_then(notes_support::string_of);
    let tags = fields.get("tags").map(list_of).unwrap_or_default();
    let excerpt = fields.get("excerpt").and_then(notes_support::string_of);
    (title, tags, excerpt)
}

#[test]
fn scraper_declares_title_tags_excerpt_and_a_version() {
    let bytes = b"---\ntitle: Declared\ntags: [one, two]\n---\nAn excerpt.\n";
    let files: [(&str, &[u8]); 1] = [("declared.md", bytes.as_slice())];
    let entries = [file("declared.md")];
    let mut page = notes_support::open(&files, &entries);
    page.settle();

    let (title, tags, excerpt) = fields_of(&page, "declared.md");
    assert_eq!(title.as_deref(), Some("Declared"));
    assert_eq!(tags, ["one".to_owned(), "two".to_owned()]);
    assert_eq!(excerpt.as_deref(), Some("An excerpt."));
    assert!(
        page.diagnostics().is_empty(),
        "a valid declaration runs without a diagnostic: {:?}",
        page.diagnostics()
    );
    assert_eq!(
        page.runtime
            .test_worker_stats(&page.plugin)
            .expect("stats")
            .run,
        1,
        "the scraper ran once"
    );
}

#[test]
fn wants_accepts_only_markdown_files_and_makes_no_fs_call() {
    let wanted = b"# heading\n";
    let second = b"## other\n";
    let files: [(&str, &[u8]); 2] = [
        ("wanted.md", wanted.as_slice()),
        ("second.md", second.as_slice()),
    ];
    let entries = [
        file("wanted.md"),
        file("second.md"),
        file("ignored.txt"),
        ("pretend.md", EntryKind::Directory),
    ];
    let mut page = notes_support::open(&files, &entries);
    page.settle();

    let stats = page.runtime.test_worker_stats(&page.plugin).expect("stats");
    assert_eq!(stats.wants, 4, "one wants per entry");
    assert_eq!(stats.run, 2, "only the Markdown files were wanted");
    assert_eq!(
        page.harness.calls(),
        2,
        "`wants` made no fs call; only the two runs read"
    );
    assert_eq!(fields_of(&page, "wanted.md").2.as_deref(), Some("heading"));
    assert_eq!(fields_of(&page, "ignored.txt").0, None);
    assert_eq!(fields_of(&page, "pretend.md").0, None);
}

#[test]
fn run_reads_at_most_8_kib() {
    let mut bytes = vec![b'\n'; 8_192];
    bytes.extend_from_slice(b"sentinel");
    let files: [(&str, &[u8]); 1] = [("big.md", bytes.as_slice())];
    let mut page = notes_support::scrape(&files);
    page.settle();

    let (title, tags, excerpt) = fields_of(&page, "big.md");
    assert_eq!(title, None);
    assert!(tags.is_empty());
    assert_eq!(
        excerpt, None,
        "the sentinel after byte 8,192 was never read"
    );
}

#[test]
fn front_matter_title_and_tags_in_three_spellings() {
    let inline = b"---\ntitle: A Note\ntags: [rust, ui]\n---\nbody\n";
    let block = b"---\ntitle: A Note\ntags:\n  - rust\n  - ui\n---\nbody\n";
    let scalar = b"---\ntitle: A Note\ntags: rust\n---\nbody\n";
    let files: [(&str, &[u8]); 3] = [
        ("inline.md", inline.as_slice()),
        ("block.md", block.as_slice()),
        ("scalar.md", scalar.as_slice()),
    ];
    let entries = [file("inline.md"), file("block.md"), file("scalar.md")];
    let mut page = notes_support::open(&files, &entries);
    page.settle();

    let (inline_title, inline_tags, inline_excerpt) = fields_of(&page, "inline.md");
    let (block_title, block_tags, block_excerpt) = fields_of(&page, "block.md");
    let (scalar_title, scalar_tags, scalar_excerpt) = fields_of(&page, "scalar.md");
    assert_eq!(inline_title.as_deref(), Some("A Note"));
    assert_eq!(block_title, inline_title);
    assert_eq!(scalar_title, inline_title);
    assert_eq!(inline_tags, ["rust".to_owned(), "ui".to_owned()]);
    assert_eq!(block_tags, inline_tags);
    assert_eq!(scalar_tags, ["rust".to_owned()]);
    assert_eq!(inline_excerpt.as_deref(), Some("body"));
    assert_eq!(block_excerpt, inline_excerpt);
    assert_eq!(scalar_excerpt, inline_excerpt);
}

#[test]
fn crlf_and_bom_are_tolerated() {
    let bytes = b"\xEF\xBB\xBF---\r\ntitle: Crlf\r\ntags: [a, b]\r\n---\r\nHello\r\nThere\r\n";
    let files: [(&str, &[u8]); 1] = [("crlf.md", bytes.as_slice())];
    let mut page = notes_support::scrape(&files);
    page.settle();

    let (title, tags, excerpt) = fields_of(&page, "crlf.md");
    assert_eq!(title.as_deref(), Some("Crlf"));
    assert_eq!(tags, ["a".to_owned(), "b".to_owned()]);
    assert_eq!(excerpt.as_deref(), Some("Hello\nThere"));
}

#[test]
fn empty_title_omits_the_field() {
    let empty = b"---\ntitle:\ntags: [x]\n---\nbody\n";
    let quoted = b"---\ntitle: \"\"\ntags: [x]\n---\nbody\n";
    let spaces = b"---\ntitle: \"   \"\ntags: [x]\n---\nbody\n";
    let files: [(&str, &[u8]); 3] = [
        ("empty.md", empty.as_slice()),
        ("quoted.md", quoted.as_slice()),
        ("spaces.md", spaces.as_slice()),
    ];
    let entries = [file("empty.md"), file("quoted.md"), file("spaces.md")];
    let mut page = notes_support::open(&files, &entries);
    page.settle();

    for name in ["empty.md", "quoted.md", "spaces.md"] {
        let (title, tags, excerpt) = fields_of(&page, name);
        assert_eq!(title, None, "{name}");
        assert_eq!(tags, ["x".to_owned()], "{name}");
        assert_eq!(excerpt.as_deref(), Some("body"), "{name}");
    }
}

#[test]
fn excerpt_is_the_first_paragraph_without_heading_markers() {
    let front = b"---\ntitle: Headed\n---\n# Heading\nfirst line\n\nSecond paragraph\n";
    let plain = b"## First\n\n# Second\n";
    let files: [(&str, &[u8]); 2] = [
        ("headed.md", front.as_slice()),
        ("plain.md", plain.as_slice()),
    ];
    let entries = [file("headed.md"), file("plain.md")];
    let mut page = notes_support::open(&files, &entries);
    page.settle();

    assert_eq!(
        fields_of(&page, "headed.md").2.as_deref(),
        Some("Heading\nfirst line")
    );
    assert_eq!(fields_of(&page, "plain.md").2.as_deref(), Some("First"));
}

#[test]
fn unclosed_front_matter_is_treated_as_body() {
    let bytes = b"---\ntitle: Lost\n\nbody text\n";
    let files: [(&str, &[u8]); 1] = [("open.md", bytes.as_slice())];
    let mut page = notes_support::scrape(&files);
    page.settle();

    let (title, tags, excerpt) = fields_of(&page, "open.md");
    assert_eq!(title, None, "no title without a closing ---");
    assert!(tags.is_empty(), "no tags without a closing ---");
    assert_eq!(excerpt.as_deref(), Some("title: Lost"));
}

#[test]
fn incomplete_utf8_tail_is_dropped() {
    let bytes = b"---\ntitle: Ok\n---\nbody caf\xC3";
    let files: [(&str, &[u8]); 1] = [("tail.md", bytes.as_slice())];
    let mut page = notes_support::scrape(&files);
    page.settle();

    let (title, tags, excerpt) = fields_of(&page, "tail.md");
    assert_eq!(title.as_deref(), Some("Ok"));
    assert!(tags.is_empty());
    assert_eq!(excerpt.as_deref(), Some("body caf"));
    assert!(
        !excerpt.unwrap_or_default().contains('\u{FFFD}'),
        "the partial sequence is dropped, not replaced"
    );
}

#[test]
fn malformed_or_empty_input_returns_partial_or_nil() {
    let empty = b"";
    let junk = b"---\ntitle: \"T\"\n]not: [yaml\n---\nbody\n";
    let files: [(&str, &[u8]); 2] = [("empty.md", empty.as_slice()), ("junk.md", junk.as_slice())];
    let entries = [file("empty.md"), file("junk.md")];
    let mut page = notes_support::open(&files, &entries);
    page.settle();

    assert!(fields_of(&page, "empty.md").0.is_none());
    assert!(fields_of(&page, "empty.md").1.is_empty());
    assert!(fields_of(&page, "empty.md").2.is_none());
    let (title, _tags, excerpt) = fields_of(&page, "junk.md");
    assert_eq!(title.as_deref(), Some("T"));
    assert_eq!(excerpt.as_deref(), Some("body"));
    assert!(
        !page
            .warnings()
            .iter()
            .any(|message| message.contains("`run` failed")),
        "malformed input is not a raised error: {:?}",
        page.warnings()
    );
}

#[test]
fn a_read_error_returns_nil_without_raising() {
    let entries = [file("missing.md")];
    let mut page = notes_support::open(&[], &entries);
    page.settle();

    let (title, tags, excerpt) = fields_of(&page, "missing.md");
    assert_eq!(title, None);
    assert!(tags.is_empty());
    assert_eq!(excerpt, None);
    assert_eq!(
        page.runtime
            .test_worker_stats(&page.plugin)
            .expect("stats")
            .run,
        1,
        "the run was called once for the wanted entry"
    );
    assert!(
        !page
            .warnings()
            .iter()
            .any(|message| message.contains("`run` failed")),
        "a read error is nil, not a raised error: {:?}",
        page.warnings()
    );
}

#[test]
fn oversize_tags_are_dropped_and_the_first_32_kept() {
    let mut lines = vec!["---".to_owned(), "tags:".to_owned(), "  - ".to_owned()];
    lines.push(format!("  - {}", "x".repeat(1_025)));
    let expected: Vec<String> = (0..38).map(|index| format!("t{index}")).collect();
    for tag in &expected {
        lines.push(format!("  - {tag}"));
    }
    lines.push("---".to_owned());
    lines.push("body".to_owned());
    let document = lines.join("\n");
    let files: [(&str, &[u8]); 1] = [("tags.md", document.as_bytes())];
    let mut page = notes_support::scrape(&files);
    page.settle();

    let (_, tags, _) = fields_of(&page, "tags.md");
    assert_eq!(tags.len(), 32, "the cap keeps 32 tags");
    assert_eq!(tags, expected[..32].to_vec());
    assert!(tags.iter().all(|tag| !tag.is_empty() && tag.len() <= 1_024));
}

// --- Requirement 22: the cards view --------------------------------------

/// Splits the cards column into its button row and its grid.
fn parts(node: &ViewNode) -> (&ViewNode, &GridSpec) {
    let ViewNode::Column(column) = node else {
        panic!("the cards view returns a column, found {node:?}");
    };
    assert_eq!(column.children.len(), 2, "{node:?}");
    let grid = match &column.children[1] {
        ViewNode::Grid(grid) => grid,
        other => panic!("the second child is a grid, found {other:?}"),
    };
    (&column.children[0], grid)
}

/// The label, style, and action of every button in the row.
fn buttons(row: &ViewNode) -> Vec<(String, ButtonStyle, Action)> {
    let ViewNode::Row(row) = row else {
        panic!("the buttons sit in a row, found {row:?}");
    };
    row.children
        .iter()
        .map(|child| match child {
            ViewNode::Button {
                label,
                style,
                on_press,
                ..
            } => (
                label.clone().unwrap_or_default(),
                *style,
                on_press.clone().expect("a button action"),
            ),
            other => panic!("a button, found {other:?}"),
        })
        .collect()
}

fn action_of(row: &ViewNode, label: &str) -> Action {
    buttons(row)
        .into_iter()
        .find(|(text, _, _)| text == label)
        .unwrap_or_else(|| panic!("a {label:?} button"))
        .2
}

fn styles(row: &ViewNode) -> (ButtonStyle, ButtonStyle) {
    let buttons = buttons(row);
    assert_eq!(buttons.len(), 2, "{buttons:?}");
    (buttons[0].1, buttons[1].1)
}

fn group_ids(grid: &GridSpec) -> Vec<String> {
    grid.groups
        .as_ref()
        .map(|groups| groups.iter().map(|group| group.id.clone()).collect())
        .unwrap_or_default()
}

fn group_members(grid: &GridSpec) -> BTreeMap<String, Vec<String>> {
    grid.groups
        .as_ref()
        .map(|groups| {
            groups
                .iter()
                .map(|group| {
                    (
                        group.id.clone(),
                        group.ids.iter().map(|id| id.as_str().to_owned()).collect(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn cards_open_grouped_by_tag_with_the_by_tag_button_primary() {
    let a = b"---\ntags: [rust, zeta]\n---\na\n";
    let b = b"---\ntags: [alpha]\n---\nb\n";
    let c = b"c\n";
    let files: [(&str, &[u8]); 3] = [
        ("a.md", a.as_slice()),
        ("b.md", b.as_slice()),
        ("c.md", c.as_slice()),
    ];
    let entries = [file("a.md"), file("b.md"), file("c.md")];
    let mut page = notes_support::open(&files, &entries);

    let (row, grid) = parts(&page.rendered.node);
    assert_eq!(styles(row), (ButtonStyle::Primary, ButtonStyle::Secondary));
    assert_eq!(grid.title.to_string(), "fields.title");
    assert_eq!(
        grid.subtitle.as_ref().map(ToString::to_string),
        Some("fields.excerpt".to_owned())
    );
    assert_eq!(
        grid.badges.as_ref().map(ToString::to_string),
        Some("fields.tags".to_owned())
    );
    assert_eq!(
        grid.groups,
        Some(Vec::new()),
        "the by-tag state always passes a groups list, empty before scraping"
    );
    for (label, by) in [("by tag", "tag"), ("no grouping", "none")] {
        let action = action_of(row, label);
        assert_eq!(action.action_type(), "group", "{label}");
        assert_eq!(
            action
                .fields()
                .get(&plugin_host::ActionKey::Name("by".to_owned())),
            Some(&plugin_host::ActionValue::String(by.to_owned())),
            "{label}"
        );
    }

    let settled = page.settle();
    let (row, grid) = parts(&settled.node);
    assert_eq!(styles(row), (ButtonStyle::Primary, ButtonStyle::Secondary));
    assert_eq!(
        group_ids(grid),
        ["alpha", "rust"],
        "an entry joins only the group of its first tag in byte order"
    );
    let ids = page.entry_ids();
    let members = group_members(grid);
    assert_eq!(
        members.get("alpha"),
        Some(&vec![ids["b.md"].as_str().to_owned()])
    );
    assert_eq!(
        members.get("rust"),
        Some(&vec![ids["a.md"].as_str().to_owned()])
    );
    assert!(
        !members.contains_key("zeta"),
        "`zeta` is not a first tag, so it forms no group"
    );
    let c = ids["c.md"].as_str().to_owned();
    assert!(
        members.values().all(|members| !members.contains(&c)),
        "the untagged entry is in no group: {members:?}"
    );
}

#[test]
fn pressing_no_grouping_rerenders_without_a_groups_property() {
    let a = b"---\ntags: [rust]\n---\na\n";
    let files: [(&str, &[u8]); 1] = [("a.md", a.as_slice())];
    let mut page = notes_support::scrape(&files);
    let last = page.settle();
    let (row, grid) = parts(&last.node);
    assert_eq!(group_ids(grid), ["rust"]);

    let action = action_of(row, "no grouping");
    let instance = page.rendered.instance;
    let delivery = page
        .runtime
        .deliver_action(instance, last.render_id, action)
        .expect("delivery");
    assert_eq!(
        delivery.outcome,
        plugin_host::ActionOutcome::QueuedForUpdate,
        "a plain action is routed to update"
    );

    let next = page.next_render(last.render_id);
    let (row, grid) = parts(&next.node);
    assert!(
        grid.groups.is_none(),
        "the no-grouping state passes no groups property, found {:?}",
        grid.groups
    );
    assert_eq!(styles(row), (ButtonStyle::Secondary, ButtonStyle::Primary));
    assert_eq!(
        page.runtime
            .test_worker_stats(&page.plugin)
            .expect("stats")
            .update,
        1
    );
}

#[test]
fn pressing_by_tag_returns_to_grouped_cards() {
    let a = b"---\ntags: [rust]\n---\na\n";
    let files: [(&str, &[u8]); 1] = [("a.md", a.as_slice())];
    let mut page = notes_support::scrape(&files);
    let last = page.settle();

    let instance = page.rendered.instance;
    let action = action_of(parts(&last.node).0, "no grouping");
    page.runtime
        .deliver_action(instance, last.render_id, action)
        .expect("delivery");
    let ungrouped = page.next_render(last.render_id);
    assert!(parts(&ungrouped.node).1.groups.is_none());

    let action = action_of(parts(&ungrouped.node).0, "by tag");
    page.runtime
        .deliver_action(instance, ungrouped.render_id, action)
        .expect("delivery");
    let grouped = page.next_render(ungrouped.render_id);
    let (row, grid) = parts(&grouped.node);
    assert_eq!(group_ids(grid), ["rust"]);
    assert_eq!(styles(row), (ButtonStyle::Primary, ButtonStyle::Secondary));
}

#[test]
fn the_grouping_choice_survives_scrape_batches() {
    let a = b"---\ntags: [rust]\n---\na\n";
    let files: [(&str, &[u8]); 1] = [("a.md", a.as_slice())];
    let mut page = notes_support::scrape(&files);
    let (row, grid) = parts(&page.rendered.node);
    assert_eq!(
        grid.groups,
        Some(Vec::new()),
        "the first frame is grouped by tag"
    );

    // Deliver the button before the fields are observed, so the choice has to
    // survive the scrape batches that follow.
    let action = action_of(row, "no grouping");
    let instance = page.rendered.instance;
    page.runtime
        .deliver_action(instance, page.rendered.render_id, action)
        .expect("delivery");

    let settled = page.settle();
    let (row, grid) = parts(&settled.node);
    assert!(
        grid.groups.is_none(),
        "a scrape batch kept the no-grouping choice, found {:?}",
        grid.groups
    );
    assert_eq!(styles(row), (ButtonStyle::Secondary, ButtonStyle::Primary));
}

#[test]
fn cards_without_fields_show_in_other_until_scraped() {
    let a = b"---\ntags: [rust]\n---\na\n";
    let b = b"b\n";
    let files: [(&str, &[u8]); 2] = [("a.md", a.as_slice()), ("b.md", b.as_slice())];
    let entries = [file("a.md"), file("b.md")];
    let mut page = notes_support::open(&files, &entries);

    let ids = page.entry_ids();
    let displayed: Vec<view_model::action::SessionId> = ["a.md", "b.md"]
        .iter()
        .map(|name| ids[*name].clone().into())
        .collect();
    let (_, grid) = parts(&page.rendered.node);
    assert_eq!(grid.groups, Some(Vec::new()));
    let (resolved, duplicates) =
        view_model::group::resolve(&displayed, grid.groups.as_deref().unwrap());
    assert!(duplicates.is_empty());
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].title, "Other");
    assert_eq!(resolved[0].ids, displayed, "every card is in Other");

    let settled = page.settle();
    let (_, grid) = parts(&settled.node);
    let (resolved, duplicates) =
        view_model::group::resolve(&displayed, grid.groups.as_deref().unwrap());
    assert!(duplicates.is_empty());
    let rust = resolved
        .iter()
        .find(|group| group.title == "rust")
        .expect("the rust group");
    assert_eq!(rust.ids, vec![ids["a.md"].clone().into()]);
    let other = resolved
        .iter()
        .find(|group| group.title == "Other")
        .expect("the trailing Other group");
    assert_eq!(other.ids, vec![ids["b.md"].clone().into()]);
}

#[test]
fn rust_and_rust_form_two_groups() {
    let upper = b"---\ntags: [Rust]\n---\na\n";
    let lower = b"---\ntags: [rust]\n---\nb\n";
    let files: [(&str, &[u8]); 2] = [
        ("upper.md", upper.as_slice()),
        ("lower.md", lower.as_slice()),
    ];
    let entries = [file("upper.md"), file("lower.md")];
    let mut page = notes_support::open(&files, &entries);
    let settled = page.settle();

    let (_, grid) = parts(&settled.node);
    assert_eq!(group_ids(grid), ["Rust", "rust"]);
    let members = group_members(grid);
    assert_eq!(members["Rust"].len(), 1);
    assert_eq!(members["rust"].len(), 1);
    for group in grid.groups.as_deref().unwrap_or_default() {
        assert_eq!(group.title, group.id, "the tag text is the title");
    }
}

#[test]
fn a_tag_spelled_other_is_an_ordinary_group() {
    let tagged = b"---\ntags: [Other]\n---\na\n";
    let plain = b"b\n";
    let files: [(&str, &[u8]); 2] = [
        ("tagged.md", tagged.as_slice()),
        ("plain.md", plain.as_slice()),
    ];
    let entries = [file("tagged.md"), file("plain.md")];
    let mut page = notes_support::open(&files, &entries);
    let settled = page.settle();

    let (_, grid) = parts(&settled.node);
    assert_eq!(group_ids(grid), ["Other"], "the plugin renames nothing");
    let ids = page.entry_ids();
    let displayed: Vec<view_model::action::SessionId> = ["tagged.md", "plain.md"]
        .iter()
        .map(|name| ids[*name].clone().into())
        .collect();
    let (resolved, _) = view_model::group::resolve(&displayed, grid.groups.as_deref().unwrap());
    assert_eq!(resolved.len(), 2, "{resolved:?}");
    assert!(resolved.iter().all(|group| group.title == "Other"));
    assert_eq!(resolved[0].ids, vec![ids["tagged.md"].clone().into()]);
    assert_eq!(resolved[1].ids, vec![ids["plain.md"].clone().into()]);
}

#[test]
fn cards_use_no_host_action_but_open_and_select() {
    let source =
        std::fs::read_to_string(notes_support::repo_plugins().join("notes/views/cards.lua"))
            .expect("cards.lua is readable");
    for (index, _) in source.match_indices("action.") {
        let tail = &source[index + "action.".len()..];
        let name: String = tail
            .chars()
            .take_while(|character| character.is_alphanumeric() || *character == '_')
            .collect();
        // `action.by` reads a field of the delivered action, not a host call.
        if !tail[name.len()..].starts_with('(') {
            continue;
        }
        assert!(
            name == "open" || name == "select",
            "cards.lua calls action.{name}"
        );
    }
    assert!(
        !source.contains("host."),
        "the cards view makes no host call"
    );
}

#[test]
fn cards_name_no_literal_colour_or_pixel_size() {
    let source =
        std::fs::read_to_string(notes_support::repo_plugins().join("notes/views/cards.lua"))
            .expect("cards.lua is readable");
    for (index, _) in source.match_indices('#') {
        let digits = source[index + 1..]
            .chars()
            .take_while(char::is_ascii_hexdigit)
            .count();
        assert!(
            digits < 3,
            "a literal colour sits at byte {index}: {:?}",
            &source[index..]
        );
    }
    let lower = source.to_ascii_lowercase();
    for token in ["px", "rgb", "rgba", "hsl"] {
        assert!(
            !lower.contains(token),
            "cards.lua names a literal style token {token:?}"
        );
    }
}

#[test]
fn long_title_is_clipped_to_the_text_limit() {
    let mut document = String::from("---\ntitle: ");
    document.push_str(&"a".repeat(1_025));
    document.push_str("\ntags: [x]\n---\nbody\n");
    let bytes = document.into_bytes();
    let files: [(&str, &[u8]); 1] = [("long.md", bytes.as_slice())];
    let mut page = notes_support::scrape(&files);
    page.settle();

    let (title, tags, _) = fields_of(&page, "long.md");
    let title = title.expect("the title is kept, clipped to the limit");
    assert_eq!(title.len(), 1_024, "the title is clipped to 1 KiB");
    assert_eq!(tags, ["x".to_owned()]);
    assert!(
        page.diagnostics().is_empty(),
        "a long title must not be dropped by the host: {:?}",
        page.diagnostics()
    );
}

#[test]
fn heading_markers_are_removed_only_for_atx_headings() {
    let atx = b"# Heading\nfirst line\n";
    let indented = b"   # Indented\n";
    let not_a_heading = b"#notaheading\n";
    let seven = b"####### seven\n";
    let files: [(&str, &[u8]); 4] = [
        ("atx.md", atx.as_slice()),
        ("indented.md", indented.as_slice()),
        ("not.md", not_a_heading.as_slice()),
        ("seven.md", seven.as_slice()),
    ];
    let mut page = notes_support::scrape(&files);
    page.settle();

    assert_eq!(
        fields_of(&page, "atx.md").2.as_deref(),
        Some("Heading\nfirst line")
    );
    assert_eq!(
        fields_of(&page, "indented.md").2.as_deref(),
        Some("Indented")
    );
    assert_eq!(
        fields_of(&page, "not.md").2.as_deref(),
        Some("#notaheading")
    );
    assert_eq!(
        fields_of(&page, "seven.md").2.as_deref(),
        Some("####### seven")
    );
}
