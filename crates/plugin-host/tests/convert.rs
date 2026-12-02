//! Conversion through the real Lua path (R26.1–R26.3).

use std::path::{Path, PathBuf};

use plugin_host::{Runtime, RuntimeConfig, TestConversion, ViewNode};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/convert")
}

fn start() -> (Runtime, plugin_host::PluginId) {
    let (runtime, _responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![fixture()],
        test_hooks: true,
        // Building 5,000 nodes fills ~33 ms of the 50 ms `render` budget in a
        // debug build, so a loaded machine trips the wall clock before the
        // definition budget can reject. Ten times the contract bound, the way
        // the watch tests relax theirs (engine-watch R17.8).
        test_wall_clock_scale: Some(10),
        ..RuntimeConfig::default()
    });
    let plugin = runtime.plugins()[0].id.clone();
    (runtime, plugin)
}

fn convert(runtime: &Runtime, plugin: &plugin_host::PluginId, function: &str) -> ViewNode {
    match success(runtime, plugin, function) {
        TestConversion::Node(node) => node,
        TestConversion::Rejected { message } => panic!("{function} was rejected: {message}"),
    }
}

fn rejected(runtime: &Runtime, plugin: &plugin_host::PluginId, function: &str) -> String {
    match success(runtime, plugin, function) {
        TestConversion::Node(node) => panic!("{function} converted: {node:?}"),
        TestConversion::Rejected { message } => message,
    }
}

/// The conversion, panicking with the fixture's name when the call itself fails.
fn success(runtime: &Runtime, plugin: &plugin_host::PluginId, function: &str) -> TestConversion {
    runtime
        .test_convert(plugin, function)
        .unwrap_or_else(|error| panic!("{function}: {error:?}"))
}

#[test]
fn every_constructor_converts_with_required_and_full_properties() {
    let (runtime, plugin) = start();
    let names = [
        "column",
        "row",
        "container",
        "scrollable",
        "spacer",
        "divider",
        "text",
        "icon",
        "badge",
        "progress",
        "button",
        "input",
        "toggle",
        "select",
        "table",
        "tree",
        "grid",
    ];
    for name in names {
        let minimal = convert(&runtime, &plugin, &format!("min_{name}"));
        let full = convert(&runtime, &plugin, &format!("full_{name}"));
        if name != "divider" {
            assert_ne!(
                minimal, full,
                "{name} full should differ from required-only"
            );
        }
        match name {
            "column" => assert!(matches!(full, ViewNode::Column(_))),
            "row" => assert!(matches!(full, ViewNode::Row(_))),
            "container" => assert!(matches!(full, ViewNode::Container { border: true, .. })),
            "scrollable" => assert!(matches!(
                full,
                ViewNode::Scrollable {
                    direction: view_model::node::ScrollDirection::Horizontal,
                    ..
                }
            )),
            "spacer" => assert!(matches!(full, ViewNode::Spacer { grow: true })),
            "divider" => assert_eq!(full, ViewNode::Divider),
            "text" => assert!(
                matches!(full, ViewNode::Text { ref value, wrap: false, .. } if value == "hi")
            ),
            "icon" => assert!(matches!(
                full,
                ViewNode::Icon {
                    name: view_model::icon::IconName::FolderOpen,
                    ..
                }
            )),
            "badge" => assert!(matches!(
                full,
                ViewNode::Badge {
                    tone: view_model::tokens::Tone::Warning,
                    ..
                }
            )),
            "progress" => assert!(matches!(
                full,
                ViewNode::Progress {
                    tone: view_model::tokens::Tone::Muted,
                    ..
                }
            )),
            "button" => assert!(matches!(
                full,
                ViewNode::Button {
                    on_press: Some(_),
                    style: view_model::node::ButtonStyle::Primary,
                    ..
                }
            )),
            "input" => assert!(matches!(
                full,
                ViewNode::Input {
                    on_change: Some(_),
                    on_submit: Some(_),
                    ..
                }
            )),
            "toggle" => assert!(matches!(
                full,
                ViewNode::Toggle {
                    value: true,
                    on_toggle: Some(_),
                    ..
                }
            )),
            "select" => assert!(
                matches!(full, ViewNode::Select { ref value, on_select: Some(_), .. } if value.as_deref() == Some("b"))
            ),
            "table" => assert!(matches!(full, ViewNode::Table(_))),
            "tree" => assert!(matches!(full, ViewNode::Tree(_))),
            "grid" => assert!(matches!(full, ViewNode::Grid(_))),
            _ => unreachable!(),
        }
    }
}

#[test]
fn an_unknown_type_and_property_are_reported_through_lua() {
    let (runtime, plugin) = start();
    let message = rejected(&runtime, &plugin, "unknown_type");
    assert!(message.contains("unknown Element type"), "{message}");
    assert!(message.contains("Column"), "{message}");

    let node = convert(&runtime, &plugin, "unknown_property");
    assert!(matches!(node, ViewNode::Text { .. }));
}

/// The PR-13 review findings in the Converter: nested-entry messages carry
/// the entry's position and key, the inserted `name` column has width 3,
/// an integral float outside the range is reported as written, and an
/// oversized `type` never reaches a path or a message.
#[test]
fn nested_faults_name_their_entry_and_the_type_limit_holds() {
    let (runtime, plugin) = start();

    // The inserted `name` column is the default one: width 3 (R12.4).
    let node = convert(&runtime, &plugin, "name_column_inserted");
    let ViewNode::Table(spec) = &node else {
        panic!("not a table: {node:?}");
    };
    let name = &spec.columns[0];
    assert!(matches!(name.field, view_model::field::FieldRef::Name));
    assert_eq!(name.width.get(), 3, "the inserted column is width 3");
    assert!(name.label.is_none());
    assert!(matches!(
        name.align,
        view_model::template::ColumnAlign::Start
    ));

    for (function, needles) in [
        (
            "width_float_huge",
            &["columns[1].width", "outside 1 to 65,535"][..],
        ),
        (
            "width_string",
            &["`columns[1].width` must be an integer, found string"],
        ),
        (
            "width_nonintegral",
            &["`columns[1].width` must be an integer, found the number 1.5"],
        ),
        (
            "option_value_wrong_type",
            &["property `options[2].value` must be a string, found integer"],
        ),
        (
            "column_label_wrong_type",
            &["property `columns[1].label` must be a string, found integer"],
        ),
        (
            "group_title_wrong_type",
            &["property `groups[1].title` must be a string, found integer"],
        ),
        (
            "sort_by_wrong_type",
            &["property `sort.by` must be a string, found integer"],
        ),
    ] {
        let message = rejected(&runtime, &plugin, function);
        for needle in needles {
            assert!(message.contains(needle), "{function}: {message}");
        }
    }

    // An integral float such as 1e300 is reported as written, never as the
    // saturated integer it would cast to.
    let message = rejected(&runtime, &plugin, "width_float_huge");
    assert!(
        !message.contains("9223372036854775807"),
        "the saturated value was reported instead of the found one: {message}"
    );

    // An oversized `type` is rejected before it can reach a path or a
    // message, so the rejection stays short.
    for function in ["huge_type", "huge_child_type"] {
        let message = rejected(&runtime, &plugin, function);
        assert!(
            message.contains("property `type` is longer than 4096 bytes"),
            "{function}: {message}"
        );
        assert!(
            message.len() < 300,
            "{function}: the oversized type leaked into the message"
        );
    }
}

#[test]
fn the_definition_budgets_are_rejected_through_lua() {
    let (runtime, plugin) = start();
    for (function, needle) in [
        ("two_templates", "at most one template"),
        ("duplicate_id", "duplicate element id"),
        ("nodes_5001", "5000"),
        ("depth_33", "level 32"),
        ("cyclic", "level 32"),
        ("text_4097", "4096"),
    ] {
        let message = rejected(&runtime, &plugin, function);
        assert!(message.contains(needle), "{function}: {message}");
    }
    for function in ["nodes_5000", "depth_32", "text_4096"] {
        let _ = convert(&runtime, &plugin, function);
    }
}

#[test]
fn a_conversion_warning_is_recorded_once_per_instance() {
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant};

    use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
    use plugin_host::{Action, ActionKey, ActionValue, LocationEvent};

    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/render/warn"),
        ],
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    });
    let plugin = runtime.plugins()[0].id.clone();
    let location = VfsPath::new(
        ProviderId::new("fake"),
        std::env::temp_dir().join("morph-convert/warn"),
    )
    .expect("absolute");
    runtime.open_location(location.clone());
    runtime
        .add_page(DirectoryPage {
            path: location,
            entries: vec![Entry {
                id: EntryId::new("a"),
                path: VfsPath::new(
                    ProviderId::new("fake"),
                    std::env::temp_dir().join("morph-convert/warn/a"),
                )
                .expect("absolute"),
                display_name: "a".to_owned(),
                kind: EntryKind::File,
                size: Some(1),
                modified_at: None,
                created_at: None,
                accessed_at: None,
                readonly: false,
                hidden: false,
                symlink_target: None,
                details: Default::default(),
            }],
            next_cursor: None,
        })
        .expect("page");

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut instance = None;
    let mut render_id = None;
    while Instant::now() < deadline && render_id.is_none() {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(view) = event {
                    instance = Some(view.instance);
                    render_id = Some(view.render_id);
                }
            }
        }
    }
    let warnings = runtime
        .diagnostics(&plugin)
        .expect("diagnostics")
        .into_iter()
        .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Warning)
        .count();
    assert_eq!(warnings, 1);

    let mut fields = BTreeMap::new();
    fields.insert(
        ActionKey::Name("type".to_owned()),
        ActionValue::String("notes.open".to_owned()),
    );
    runtime
        .deliver_action(
            instance.expect("instance"),
            render_id.expect("render id"),
            Action::new(fields).expect("action"),
        )
        .expect("delivery");

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut second = false;
    while Instant::now() < deadline && !second {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::Rendered(view) = event
                    && Some(view.render_id) > render_id
                {
                    second = true;
                }
            }
        }
    }
    assert!(second, "no second render");
    let warnings = runtime
        .diagnostics(&plugin)
        .expect("diagnostics")
        .into_iter()
        .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Warning)
        .count();
    assert_eq!(warnings, 1, "the same warning was recorded twice");
}
