//! Unit and property tests for the Converter.

use std::num::NonZeroU16;

use proptest::prelude::*;
use view_model::action::{Action, ActionKey, ActionValue};
use view_model::field::{ElementId, FieldRef, Fraction};
use view_model::icon::IconName;
use view_model::node::{
    Align, ButtonStyle, ImageNode, ImageSize, Layout, ScrollDirection, SelectOption, ViewNode,
};
use view_model::template::{
    ColumnAlign, ColumnSpec, GridSpec, Group, SortDir, SortSpec, TableSpec, TileSize,
};
use view_model::tokens::{Space, SurfaceTone, TextSize, Tone, Weight};

use super::convert;
use super::elements::{ELEMENT_LIMIT, STRING_LIMIT};
use super::source::OwnedSource;

fn table(element_type: &str) -> OwnedSource {
    OwnedSource::table().with("type", OwnedSource::string(element_type))
}

fn string(value: &str) -> OwnedSource {
    OwnedSource::string(value)
}

fn id(value: &str) -> ElementId {
    ElementId::new(value).expect("valid element id")
}

fn action() -> Action {
    let mut fields = std::collections::BTreeMap::new();
    fields.insert(
        ActionKey::Name("type".to_owned()),
        ActionValue::String("notes.open".to_owned()),
    );
    fields.insert(
        ActionKey::Name("id".to_owned()),
        ActionValue::String("e1".to_owned()),
    );
    Action::new(fields).expect("valid action")
}

// --- Task 6.4: one case per Table 11.1 row ---------------------------------

#[test]
fn column_required_and_full() {
    let minimal = convert(&table("column")).expect("column").node;
    assert_eq!(
        minimal,
        ViewNode::Column(Layout {
            gap: None,
            align: Align::Start,
            padding: None,
            children: Vec::new(),
            ..Layout::default()
        })
    );

    let full = table("column")
        .with("gap", string("sm"))
        .with("padding", string("xs"))
        .with("align", string("center"))
        .with_index(1, table("divider"))
        .with_index(2, table("spacer"));
    let node = convert(&full).expect("column full").node;
    assert_eq!(
        node,
        ViewNode::Column(Layout {
            gap: Some(Space::Sm),
            align: Align::Center,
            padding: Some(Space::Xs),
            children: vec![ViewNode::Divider, ViewNode::Spacer { grow: false }],
            ..Layout::default()
        })
    );
}

#[test]
fn children_written_as_a_named_table_are_accepted() {
    let named = table("column").with(
        "children",
        OwnedSource::table().with_index(1, table("divider")),
    );
    let node = convert(&named).expect("named children").node;
    assert_eq!(
        node,
        ViewNode::Column(Layout {
            children: vec![ViewNode::Divider],
            ..Layout::default()
        })
    );

    let mixed = table("column").with_index(1, table("spacer")).with(
        "children",
        OwnedSource::table().with_index(1, table("divider")),
    );
    let node = convert(&mixed).expect("mixed children").node;
    assert_eq!(
        node,
        ViewNode::Column(Layout {
            children: vec![ViewNode::Spacer { grow: false }, ViewNode::Divider],
            ..Layout::default()
        })
    );
}

#[test]
fn row_required_and_full() {
    assert_eq!(
        convert(&table("row")).expect("row").node,
        ViewNode::Row(Layout {
            gap: None,
            align: Align::Start,
            padding: None,
            children: Vec::new(),
            ..Layout::default()
        })
    );
    let full = table("row")
        .with("gap", string("md"))
        .with("padding", string("lg"))
        .with("align", string("end"))
        .with_index(1, table("divider"));
    assert_eq!(
        convert(&full).expect("row full").node,
        ViewNode::Row(Layout {
            gap: Some(Space::Md),
            align: Align::End,
            padding: Some(Space::Lg),
            children: vec![ViewNode::Divider],
            ..Layout::default()
        })
    );
}

#[test]
fn container_required_and_full() {
    let minimal = table("container").with_index(1, table("divider"));
    assert_eq!(
        convert(&minimal).expect("container").node,
        ViewNode::Container {
            padding: None,
            tone: SurfaceTone::None,
            border: false,
            child: Box::new(ViewNode::Divider),
            size: Default::default(),
            align_x: None,
            align_y: None,
            max_width: None,
            radius: Default::default(),
        }
    );
    let full = table("container")
        .with("padding", string("xl"))
        .with("tone", string("raised"))
        .with("border", OwnedSource::boolean(true))
        .with_index(1, table("spacer").with("grow", OwnedSource::boolean(true)));
    assert_eq!(
        convert(&full).expect("container full").node,
        ViewNode::Container {
            padding: Some(Space::Xl),
            tone: SurfaceTone::Raised,
            border: true,
            child: Box::new(ViewNode::Spacer { grow: true }),
            size: Default::default(),
            align_x: None,
            align_y: None,
            max_width: None,
            radius: Default::default(),
        }
    );
}

#[test]
fn scrollable_required_and_full() {
    let minimal = table("scrollable").with_index(1, table("divider"));
    assert_eq!(
        convert(&minimal).expect("scrollable").node,
        ViewNode::Scrollable {
            id: None,
            direction: ScrollDirection::Vertical,
            child: Box::new(ViewNode::Divider),
            size: Default::default(),
        }
    );
    let full = table("scrollable")
        .with("id", string("scroll"))
        .with("direction", string("horizontal"))
        .with_index(1, table("divider"));
    assert_eq!(
        convert(&full).expect("scrollable full").node,
        ViewNode::Scrollable {
            id: Some(id("scroll")),
            direction: ScrollDirection::Horizontal,
            child: Box::new(ViewNode::Divider),
            size: Default::default(),
        }
    );
}

#[test]
fn spacer_and_divider() {
    assert_eq!(
        convert(&table("spacer")).expect("spacer").node,
        ViewNode::Spacer { grow: false }
    );
    assert_eq!(
        convert(&table("spacer").with("grow", OwnedSource::boolean(true)))
            .expect("spacer full")
            .node,
        ViewNode::Spacer { grow: true }
    );
    assert_eq!(
        convert(&table("divider")).expect("divider").node,
        ViewNode::Divider
    );
}

#[test]
fn text_required_and_full() {
    assert_eq!(
        convert(&table("text").with("value", string("hi")))
            .expect("text")
            .node,
        ViewNode::Text {
            value: "hi".to_owned(),
            size: TextSize::Md,
            tone: Tone::Default,
            weight: Weight::Regular,
            wrap: true,
            sizing: Default::default(),
        }
    );
    let full = table("text")
        .with("value", string("hi"))
        .with("size", string("xl"))
        .with("tone", string("success"))
        .with("weight", string("bold"))
        .with("wrap", OwnedSource::boolean(false));
    assert_eq!(
        convert(&full).expect("text full").node,
        ViewNode::Text {
            value: "hi".to_owned(),
            size: TextSize::Xl,
            tone: Tone::Success,
            weight: Weight::Bold,
            wrap: false,
            sizing: Default::default(),
        }
    );
}

#[test]
fn icon_required_and_full() {
    assert_eq!(
        convert(&table("icon").with("name", string("folder")))
            .expect("icon")
            .node,
        ViewNode::Icon {
            asset: None,
            name: IconName::Folder,
            tone: Tone::Default,
            size: TextSize::Md,
        }
    );
    let full = table("icon")
        .with("name", string("folder-open"))
        .with("tone", string("danger"))
        .with("size", string("xs"));
    assert_eq!(
        convert(&full).expect("icon full").node,
        ViewNode::Icon {
            asset: None,
            name: IconName::FolderOpen,
            tone: Tone::Danger,
            size: TextSize::Xs,
        }
    );
}

#[test]
fn badge_required_and_full() {
    assert_eq!(
        convert(&table("badge").with("label", string("3")))
            .expect("badge")
            .node,
        ViewNode::Badge {
            label: "3".to_owned(),
            tone: Tone::Default,
        }
    );
    assert_eq!(
        convert(
            &table("badge")
                .with("label", string("3"))
                .with("tone", string("warning"))
        )
        .expect("badge full")
        .node,
        ViewNode::Badge {
            label: "3".to_owned(),
            tone: Tone::Warning,
        }
    );
}

#[test]
fn progress_required_and_full() {
    assert_eq!(
        convert(&table("progress").with("value", OwnedSource::number(0.5)))
            .expect("progress")
            .node,
        ViewNode::Progress {
            value: Fraction::from_f64(0.5).expect("fraction"),
            tone: Tone::Accent,
        }
    );
    let full = table("progress")
        .with("value", OwnedSource::integer(2))
        .with("tone", string("muted"));
    assert_eq!(
        convert(&full).expect("progress full").node,
        ViewNode::Progress {
            value: Fraction::from_f64(1.0).expect("fraction"),
            tone: Tone::Muted,
        }
    );
    assert!(convert(&table("progress").with("value", OwnedSource::number(f64::NAN))).is_err());
}

#[test]
fn button_required_and_full() {
    assert_eq!(
        convert(&table("button").with("label", string("Go")))
            .expect("button")
            .node,
        ViewNode::Button {
            label: Some("Go".to_owned()),
            icon: None,
            style: ButtonStyle::Secondary,
            on_press: None,
            size: Default::default(),
        }
    );
    let full = table("button")
        .with("label", string("Go"))
        .with("icon", string("folder"))
        .with("style", string("primary"))
        .with(
            "on_press",
            OwnedSource::table()
                .with("type", string("notes.open"))
                .with("id", string("e1")),
        );
    assert_eq!(
        convert(&full).expect("button full").node,
        ViewNode::Button {
            label: Some("Go".to_owned()),
            icon: Some(IconName::Folder),
            style: ButtonStyle::Primary,
            on_press: Some(action()),
            size: Default::default(),
        }
    );
    assert!(
        convert(&table("button")).is_err(),
        "label or icon is required"
    );
}

#[test]
fn input_required_and_full() {
    assert_eq!(
        convert(&table("input").with("id", string("search")))
            .expect("input")
            .node,
        ViewNode::Input {
            id: id("search"),
            value: String::new(),
            placeholder: None,
            on_change: None,
            on_submit: None,
        }
    );
    let full = table("input")
        .with("id", string("search"))
        .with("value", string("q"))
        .with("placeholder", string("type here"))
        .with(
            "on_change",
            OwnedSource::table().with("type", string("notes.open")),
        )
        .with(
            "on_submit",
            OwnedSource::table().with("type", string("notes.open")),
        );
    let node = convert(&full).expect("input full").node;
    assert!(matches!(
        node,
        ViewNode::Input {
            ref id,
            ref value,
            ref placeholder,
            on_change: Some(_),
            on_submit: Some(_),
        } if id.as_str() == "search" && value == "q" && placeholder.as_deref() == Some("type here")
    ));
}

#[test]
fn toggle_required_and_full() {
    assert_eq!(
        convert(
            &table("toggle")
                .with("id", string("t"))
                .with("label", string("Show hidden"))
        )
        .expect("toggle")
        .node,
        ViewNode::Toggle {
            id: id("t"),
            label: "Show hidden".to_owned(),
            value: false,
            on_toggle: None,
        }
    );
    let full = table("toggle")
        .with("id", string("t"))
        .with("label", string("Show hidden"))
        .with("value", OwnedSource::boolean(true))
        .with(
            "on_toggle",
            OwnedSource::table().with("type", string("notes.open")),
        );
    assert!(matches!(
        convert(&full).expect("toggle full").node,
        ViewNode::Toggle {
            value: true,
            on_toggle: Some(_),
            ..
        }
    ));
}

#[test]
fn select_required_and_full() {
    let empty = table("select")
        .with("id", string("s"))
        .with("options", OwnedSource::table());
    assert_eq!(
        convert(&empty).expect("select").node,
        ViewNode::Select {
            id: id("s"),
            options: Vec::new(),
            value: None,
            on_select: None,
        }
    );

    let options = OwnedSource::table()
        .with_index(
            1,
            OwnedSource::table()
                .with("value", string("a"))
                .with("label", string("Alpha")),
        )
        .with_index(2, OwnedSource::table().with("value", string("b")));
    let full = table("select")
        .with("id", string("s"))
        .with("options", options)
        .with("value", string("b"))
        .with(
            "on_select",
            OwnedSource::table().with("type", string("notes.open")),
        );
    assert_eq!(
        convert(&full).expect("select full").node,
        ViewNode::Select {
            id: id("s"),
            options: vec![
                SelectOption {
                    value: "a".to_owned(),
                    label: "Alpha".to_owned(),
                },
                SelectOption {
                    value: "b".to_owned(),
                    label: "b".to_owned(),
                },
            ],
            value: Some("b".to_owned()),
            on_select: Some(
                Action::new({
                    let mut fields = std::collections::BTreeMap::new();
                    fields.insert(
                        ActionKey::Name("type".to_owned()),
                        ActionValue::String("notes.open".to_owned()),
                    );
                    fields
                })
                .expect("action")
            ),
        }
    );
}

#[test]
fn select_value_matching_no_option_is_cleared_with_a_warning() {
    let options =
        OwnedSource::table().with_index(1, OwnedSource::table().with("value", string("a")));
    let definition = table("select")
        .with("id", string("s"))
        .with("options", options)
        .with("value", string("z"));
    let converted = convert(&definition).expect("select");
    assert!(matches!(
        converted.node,
        ViewNode::Select { value: None, .. }
    ));
    assert!(
        converted
            .warnings
            .iter()
            .any(|warning| warning.key == "value")
    );
}

#[test]
fn table_required_and_full() {
    let minimal = convert(&table("table")).expect("table").node;
    assert_eq!(minimal, ViewNode::Table(table_spec(Vec::new())));

    let columns = OwnedSource::table().with_index(
        1,
        OwnedSource::table()
            .with("field", string("name"))
            .with("label", string("Name"))
            .with("width", OwnedSource::integer(2))
            .with("align", string("end")),
    );
    let groups = OwnedSource::table().with_index(
        1,
        OwnedSource::table()
            .with("id", string("g"))
            .with("title", string("Group"))
            .with("ids", OwnedSource::table().with_index(1, string("e1"))),
    );
    let full = table("table")
        .with("columns", columns)
        .with(
            "sort",
            OwnedSource::table()
                .with("by", string("size"))
                .with("dir", string("desc")),
        )
        .with("groups", groups)
        .with("folders_first", OwnedSource::boolean(false));
    let expected = TableSpec {
        columns: vec![ColumnSpec {
            field: FieldRef::Name,
            label: Some("Name".to_owned()),
            width: NonZeroU16::new(2).expect("width"),
            align: ColumnAlign::End,
            ..ColumnSpec::default()
        }],
        sort: Some(SortSpec {
            by: FieldRef::Size,
            dir: SortDir::Desc,
        }),
        groups: Some(vec![Group {
            id: "g".to_owned(),
            title: "Group".to_owned(),
            ids: vec![view_model::action::SessionId::new("e1")],
        }]),
        folders_first: false,
        ..TableSpec::default()
    };
    assert_eq!(
        convert(&full).expect("table full").node,
        ViewNode::Table(expected)
    );
}

#[test]
fn tree_required_and_full() {
    assert_eq!(
        convert(&table("tree")).expect("tree").node,
        ViewNode::Tree(table_spec(Vec::new()))
    );
    let columns =
        OwnedSource::table().with_index(1, OwnedSource::table().with("field", string("name")));
    let full = table("tree").with("columns", columns);
    assert!(matches!(
        convert(&full).expect("tree full").node,
        ViewNode::Tree(TableSpec { groups: None, .. })
    ));
}

#[test]
fn grid_required_and_full() {
    assert_eq!(
        convert(&table("grid")).expect("grid").node,
        ViewNode::Grid(GridSpec {
            title: FieldRef::Name,
            subtitle: None,
            badges: None,
            tile: TileSize::Md,
            sort: None,
            groups: None,
            group_by: None,
            summary: Vec::new(),
            folders_first: true,
        })
    );
    let full = table("grid")
        .with("title", string("fields.title"))
        .with("subtitle", string("size"))
        .with("badges", string("fields.badge"))
        .with("tile", string("lg"))
        .with("sort", OwnedSource::table().with("by", string("name")))
        .with("groups", OwnedSource::table())
        .with("folders_first", OwnedSource::boolean(false));
    let spec = GridSpec {
        title: FieldRef::Scraped(view_model::field::FieldName::new("title").expect("field")),
        subtitle: Some(FieldRef::Size),
        badges: Some(FieldRef::Scraped(
            view_model::field::FieldName::new("badge").expect("field"),
        )),
        tile: TileSize::Lg,
        sort: Some(SortSpec {
            by: FieldRef::Name,
            dir: SortDir::Asc,
        }),
        groups: Some(Vec::new()),
        group_by: None,
        summary: Vec::new(),
        folders_first: false,
    };
    assert_eq!(
        convert(&full).expect("grid full").node,
        ViewNode::Grid(spec)
    );
}

fn table_spec(columns: Vec<ColumnSpec>) -> TableSpec {
    TableSpec {
        columns: if columns.is_empty() {
            TableSpec::default_columns()
        } else {
            columns
        },
        sort: None,
        groups: None,
        folders_first: true,
        ..TableSpec::default()
    }
}

// --- Task 3.8: column formats, rules, computed columns -------------------

fn column_table(fields: &[(&str, OwnedSource)]) -> OwnedSource {
    let mut column = OwnedSource::table();
    for (key, value) in fields {
        column = column.with(key, value.clone());
    }
    column
}

fn table_with(column: OwnedSource) -> OwnedSource {
    table("table").with(
        "columns",
        OwnedSource::table()
            .with_index(1, OwnedSource::table().with("field", string("name")))
            .with_index(2, column.with("field", OwnedSource::string("size"))),
    )
}

#[test]
fn column_formats_read_their_own_keys_only() {
    let money = convert(&table_with(column_table(&[
        ("format", string("money")),
        ("currency", string("EUR")),
    ])))
    .expect("money");
    let ViewNode::Table(spec) = money.node else {
        panic!("a table");
    };
    assert_eq!(
        spec.columns[1].format,
        Some(view_model::template::ColumnFormat::Money {
            currency: view_model::template::Currency::new("EUR"),
        })
    );
    assert!(money.warnings.is_empty(), "{:?}", money.warnings);

    let number = convert(&table_with(column_table(&[
        ("format", string("number")),
        ("decimals", OwnedSource::integer(1)),
    ])))
    .expect("number");
    let ViewNode::Table(spec) = number.node else {
        panic!("a table");
    };
    assert_eq!(
        spec.columns[1].format,
        Some(view_model::template::ColumnFormat::Number { decimals: 1 })
    );

    let bad = convert(&table_with(column_table(&[
        ("format", string("nope")),
        ("decimals", OwnedSource::integer(9)),
    ])))
    .expect("bad token");
    let ViewNode::Table(spec) = bad.node else {
        panic!("a table");
    };
    assert_eq!(spec.columns[1].format, None);
    assert!(
        bad.warnings
            .iter()
            .any(|warning| warning.reason == super::elements::WarningReason::InvalidToken)
    );

    let ignored = convert(&table_with(column_table(&[
        ("format", string("text")),
        ("currency", string("EUR")),
    ])))
    .expect("ignored");
    let ViewNode::Table(spec) = ignored.node else {
        panic!("a table");
    };
    assert_eq!(
        spec.columns[1].format,
        Some(view_model::template::ColumnFormat::Text)
    );
    assert!(
        ignored
            .warnings
            .iter()
            .any(|warning| warning.reason == super::elements::WarningReason::Ignored)
    );
}

#[test]
fn cell_rules_keep_the_first_well_formed_eight() {
    let rule = OwnedSource::table()
        .with("lt", OwnedSource::integer(0))
        .with("tone", string("danger"));
    let bad = OwnedSource::table()
        .with("lt", OwnedSource::integer(0))
        .with("gt", OwnedSource::integer(1))
        .with("tone", string("danger"));
    let empty = OwnedSource::table().with("lt", OwnedSource::integer(0));
    let mut rules = OwnedSource::table().with_index(1, rule.clone());
    rules = rules.with_index(2, bad);
    rules = rules.with_index(3, empty);
    for index in 4..=10 {
        rules = rules.with_index(index, rule.clone());
    }
    let converted = convert(&table_with(column_table(&[("rules", rules)]))).expect("rules");
    let ViewNode::Table(spec) = converted.node else {
        panic!("a table");
    };
    assert_eq!(spec.columns[1].rules.len(), 6);
    assert!(
        spec.columns[1]
            .rules
            .iter()
            .all(|rule| rule.effect.tone == Some(view_model::tokens::Tone::Danger))
    );
    assert!(
        converted
            .warnings
            .iter()
            .any(|warning| warning.reason == super::elements::WarningReason::RuleDropped)
    );
    assert!(
        converted
            .warnings
            .iter()
            .any(|warning| warning.reason == super::elements::WarningReason::TooMany)
    );
}

#[test]
fn a_computed_column_takes_a_key_and_a_default() {
    let rules = OwnedSource::table().with_index(
        1,
        OwnedSource::table()
            .with("lt", OwnedSource::integer(0))
            .with("text", string("Negative")),
    );
    let column = OwnedSource::table()
        .with("type", OwnedSource::string("table"))
        .with("key", string("status"))
        .with("from", string("fields.amount"))
        .with("rules", rules)
        .with("default", OwnedSource::table().with("text", string("Open")));
    let converted = convert(
        &table("table").with(
            "columns",
            OwnedSource::table()
                .with_index(1, column.clone().with("field", OwnedSource::string("name"))),
        ),
    )
    .expect("computed");
    let ViewNode::Table(spec) = converted.node else {
        panic!("a table");
    };
    assert_eq!(
        spec.columns[1].field,
        FieldRef::Computed(view_model::field::FieldName::new("status").expect("key"))
    );
    let computed = spec.columns[1].computed.as_ref().expect("computed");
    assert_eq!(
        computed.from,
        FieldRef::Scraped(view_model::field::FieldName::new("amount").expect("field"))
    );
    assert_eq!(computed.default.text.as_deref(), Some("Open"));
    assert_eq!(spec.columns[1].rules.len(), 1);

    // A duplicate key is replaced with the positional fallback.
    let second = OwnedSource::table()
        .with("type", OwnedSource::string("table"))
        .with("key", string("status"))
        .with("from", string("fields.due"));
    let converted = convert(
        &table("table").with(
            "columns",
            OwnedSource::table()
                .with_index(1, column.clone())
                .with_index(2, second.with("field", OwnedSource::string("name"))),
        ),
    )
    .expect("duplicate");
    let ViewNode::Table(spec) = converted.node else {
        panic!("a table");
    };
    assert_eq!(
        spec.columns[2].field,
        FieldRef::Computed(view_model::field::FieldName::new("c2").expect("key"))
    );

    // A `from` that names another computed column drops the column.
    let bad = own_table()
        .with("key", string("bad"))
        .with("from", string("computed.status"));
    let converted =
        convert(&table("table").with("columns", OwnedSource::table().with_index(1, bad)))
            .expect("unknown computed");
    assert!(
        converted
            .warnings
            .iter()
            .any(|warning| warning.reason == super::elements::WarningReason::UnknownComputed)
    );
}

fn own_table() -> OwnedSource {
    OwnedSource::table().with("type", OwnedSource::string("table"))
}

#[test]
fn visible_and_folders_follow_their_rules() {
    let hidden_name = convert(
        &table("table").with(
            "columns",
            OwnedSource::table().with_index(
                1,
                OwnedSource::table()
                    .with("field", string("name"))
                    .with("visible", OwnedSource::boolean(false)),
            ),
        ),
    )
    .expect("name");
    let ViewNode::Table(spec) = hidden_name.node else {
        panic!("a table");
    };
    assert!(spec.columns[0].visible);
    assert!(
        hidden_name
            .warnings
            .iter()
            .any(|warning| warning.reason == super::elements::WarningReason::Ignored)
    );

    let counted =
        convert(&table_with(column_table(&[("folders", string("count"))]))).expect("count");
    let ViewNode::Table(spec) = counted.node else {
        panic!("a table");
    };
    assert_eq!(
        spec.columns[1].folders,
        view_model::template::FolderCell::Count
    );

    let sized = convert(&table_with(column_table(&[("folders", string("size"))]))).expect("size");
    let ViewNode::Table(spec) = sized.node else {
        panic!("a table");
    };
    assert_eq!(
        spec.columns[1].folders,
        view_model::template::FolderCell::Size
    );

    let wrong = convert(
        &table("table").with(
            "columns",
            OwnedSource::table().with_index(
                1,
                OwnedSource::table()
                    .with("field", string("modified"))
                    .with("folders", string("count")),
            ),
        ),
    )
    .expect("wrong field");
    let ViewNode::Table(spec) = wrong.node else {
        panic!("a table");
    };
    assert_eq!(
        spec.columns[1].folders,
        view_model::template::FolderCell::Default
    );
    assert!(
        wrong
            .warnings
            .iter()
            .any(|warning| warning.reason == super::elements::WarningReason::Ignored)
    );
}

#[test]
fn a_sort_by_an_unknown_computed_key_is_unset() {
    let converted = convert(
        &table_with(column_table(&[])).with(
            "sort",
            OwnedSource::table()
                .with("by", string("computed.missing"))
                .with("dir", string("asc")),
        ),
    )
    .expect("sort");
    let ViewNode::Table(spec) = converted.node else {
        panic!("a table");
    };
    assert_eq!(spec.sort, None);
    assert!(
        converted
            .warnings
            .iter()
            .any(|warning| warning.reason == super::elements::WarningReason::UnknownComputed)
    );
}

// --- Task 3.9: group_by, summary and ui.cards ----------------------------

fn summary_item(label: &str, aggregate: &str) -> OwnedSource {
    OwnedSource::table()
        .with("label", OwnedSource::string(label))
        .with("aggregate", OwnedSource::string(aggregate))
}

#[test]
fn group_by_reads_a_string_or_a_bucket_table() {
    let converted = convert(&table("table").with("group_by", OwnedSource::string("fields.vendor")))
        .expect("string form");
    let ViewNode::Table(spec) = converted.node else {
        panic!("a table");
    };
    assert_eq!(
        spec.group_by,
        Some(view_model::template::GroupBy {
            field: FieldRef::Scraped(view_model::field::FieldName::new("vendor").expect("field")),
            bucket: None,
        })
    );

    let converted = convert(
        &table("table").with(
            "group_by",
            OwnedSource::table()
                .with("field", OwnedSource::string("modified"))
                .with("bucket", OwnedSource::string("month")),
        ),
    )
    .expect("table form");
    let ViewNode::Table(spec) = converted.node else {
        panic!("a table");
    };
    let group_by = spec.group_by.expect("group_by");
    assert_eq!(group_by.field, FieldRef::Modified);
    assert_eq!(group_by.bucket, Some(view_model::template::Bucket::Month));

    let converted =
        convert(&table("table").with("group_by", OwnedSource::integer(3))).expect("bad group_by");
    let ViewNode::Table(spec) = converted.node else {
        panic!("a table");
    };
    assert_eq!(spec.group_by, None);
    assert!(
        converted
            .warnings
            .iter()
            .any(|warning| warning.reason == super::elements::WarningReason::InvalidToken)
    );
}

#[test]
fn groups_and_group_by_keep_groups() {
    let groups = OwnedSource::table().with_index(
        1,
        OwnedSource::table()
            .with("id", OwnedSource::string("g"))
            .with("title", OwnedSource::string("G"))
            .with(
                "ids",
                OwnedSource::table().with_index(1, OwnedSource::string("e1")),
            ),
    );
    let converted = convert(
        &table("table")
            .with("groups", groups)
            .with("group_by", OwnedSource::string("name")),
    )
    .expect("both");
    let ViewNode::Table(spec) = converted.node else {
        panic!("a table");
    };
    assert!(spec.groups.is_some());
    assert_eq!(spec.group_by, None);
    assert!(
        converted
            .warnings
            .iter()
            .any(|warning| warning.reason == super::elements::WarningReason::GroupsWin)
    );
}

#[test]
fn a_tree_rejects_group_by_as_unknown() {
    let converted = convert(&table("tree").with("group_by", OwnedSource::string("fields.vendor")))
        .expect("tree");
    let ViewNode::Tree(spec) = converted.node else {
        panic!("a tree");
    };
    assert_eq!(spec.group_by, None);
    assert!(converted.warnings.iter().any(|warning| warning.reason
        == super::elements::WarningReason::UnknownKey
        && warning.key == "group_by"));
}

#[test]
fn summary_items_read_their_aggregate_and_where() {
    let summary = OwnedSource::table()
        .with_index(1, summary_item("Bills", "count"))
        .with_index(
            2,
            summary_item("Overdue", "count").with(
                "where",
                OwnedSource::table()
                    .with("field", OwnedSource::string("fields.due"))
                    .with("before_now", OwnedSource::boolean(true)),
            ),
        )
        .with_index(
            3,
            summary_item("Total", "sum")
                .with("field", OwnedSource::string("fields.amount"))
                .with("format", OwnedSource::string("money")),
        );
    let converted = convert(&table("table").with("summary", summary)).expect("summary");
    let ViewNode::Table(spec) = converted.node else {
        panic!("a table");
    };
    assert_eq!(spec.summary.len(), 3);
    assert_eq!(
        spec.summary[0].aggregate,
        view_model::template::Aggregate::Count
    );
    assert_eq!(
        spec.summary[1]
            .filter
            .as_ref()
            .map(|filter| filter.field.clone()),
        Some(Some(FieldRef::Scraped(
            view_model::field::FieldName::new("due").expect("field")
        )))
    );
    assert_eq!(
        spec.summary[2].format,
        Some(view_model::template::ColumnFormat::Money { currency: None })
    );
}

#[test]
fn more_than_six_summary_items_warn_and_are_ignored() {
    let mut summary = OwnedSource::table();
    for index in 1..=7 {
        summary = summary.with_index(index, summary_item(&format!("Item {index}"), "count"));
    }
    let converted = convert(&table("table").with("summary", summary)).expect("summary");
    let ViewNode::Table(spec) = converted.node else {
        panic!("a table");
    };
    assert_eq!(spec.summary.len(), 6);
    assert!(
        converted
            .warnings
            .iter()
            .any(|warning| warning.reason == super::elements::WarningReason::TooMany)
    );
}

#[test]
fn cards_read_their_fields_badge_and_image() {
    let fields = OwnedSource::table()
        .with_index(
            1,
            OwnedSource::table()
                .with("field", OwnedSource::string("fields.amount"))
                .with("label", OwnedSource::string("Amount"))
                .with("format", OwnedSource::string("money")),
        )
        // A computed reference is a table and tree feature.
        .with_index(
            2,
            OwnedSource::table().with("field", OwnedSource::string("computed.status")),
        );
    let badge = OwnedSource::table()
        .with("field", OwnedSource::string("fields.paid"))
        .with(
            "rules",
            OwnedSource::table().with_index(
                1,
                OwnedSource::table()
                    .with("equals", OwnedSource::boolean(true))
                    .with("text", OwnedSource::string("Paid")),
            ),
        );
    let cards = table("cards")
        .with("title", OwnedSource::string("fields.vendor"))
        .with("subtitle", OwnedSource::string("fields.invoice"))
        .with("fields", fields)
        .with("badge", badge)
        .with("image", OwnedSource::string("entry"))
        .with("tile", OwnedSource::string("lg"));
    let converted = convert(&cards).expect("cards");
    let ViewNode::Cards(spec) = converted.node else {
        panic!("cards");
    };
    assert_eq!(
        spec.title,
        FieldRef::Scraped(view_model::field::FieldName::new("vendor").expect("field"))
    );
    assert_eq!(spec.fields.len(), 1);
    assert_eq!(spec.fields[0].label.as_deref(), Some("Amount"));
    assert_eq!(spec.image, Some(view_model::template::CardImage::Entry));
    assert_eq!(spec.tile, view_model::template::TileSize::Lg);
    let badge = spec.badge.expect("badge");
    assert_eq!(badge.rules.len(), 1);
    assert!(
        converted
            .warnings
            .iter()
            .any(|warning| warning.reason == super::elements::WarningReason::UnknownComputed)
    );
}

#[test]
fn cards_read_title_alignment_surface_and_extra_large_tile() {
    let cards = table("cards")
        .with("title_align", OwnedSource::string("center"))
        .with("surface", OwnedSource::string("plain"))
        .with("tile", OwnedSource::string("xl"));
    let converted = convert(&cards).expect("cards");
    let ViewNode::Cards(spec) = converted.node else {
        panic!("cards");
    };
    assert_eq!(spec.title_align, view_model::template::TitleAlign::Center);
    assert_eq!(spec.surface, view_model::template::CardSurface::Plain);
    assert_eq!(spec.tile, view_model::template::TileSize::Xl);
}

#[test]
fn cards_reject_an_unknown_title_alignment_and_surface() {
    let cards = table("cards")
        .with("title_align", OwnedSource::string("middle"))
        .with("surface", OwnedSource::string("ghost"));
    let converted = convert(&cards).expect("cards");
    let ViewNode::Cards(spec) = converted.node else {
        panic!("cards");
    };
    assert_eq!(spec.title_align, view_model::template::TitleAlign::Start);
    assert_eq!(spec.surface, view_model::template::CardSurface::Card);
    assert!(converted.warnings.iter().any(|warning| warning.reason
        == super::elements::WarningReason::InvalidToken));
}

#[test]
fn image_reads_entry_size_and_layout_props() {
    let definition = table("image")
        .with("entry", string("e1"))
        .with("size", string("lg"))
        .with("width", string("fill"))
        .with("height", string("shrink"));
    let converted = convert(&definition).expect("image");
    assert_eq!(
        converted.node,
        ViewNode::Image(ImageNode {
            entry: Some(view_model::action::SessionId::new("e1")),
            size: ImageSize::Lg,
            sizing: view_model::layout::Sizing {
                width: view_model::layout::Length::Fill,
                height: view_model::layout::Length::Shrink,
            },
        })
    );
    assert!(converted.warnings.is_empty(), "{:?}", converted.warnings);

    let min = convert(&table("image")).expect("image");
    assert_eq!(
        min.node,
        ViewNode::Image(ImageNode {
            entry: None,
            size: ImageSize::Md,
            sizing: view_model::layout::Sizing::default(),
        })
    );
}

#[test]
fn image_warns_for_a_non_string_entry_and_for_path_url_or_bytes() {
    let definition = table("image")
        .with("entry", OwnedSource::integer(3))
        .with("path", string("/tmp/x.png"))
        .with("url", string("https://example.org/x.png"))
        .with("bytes", OwnedSource::bytes(vec![1, 2, 3]));
    let converted = convert(&definition).expect("image");
    let ViewNode::Image(node) = converted.node else {
        panic!("image");
    };
    assert_eq!(node.entry, None);
    let keys: Vec<&str> = converted
        .warnings
        .iter()
        .map(|warning| warning.key.as_str())
        .collect();
    assert!(keys.contains(&"entry"), "{keys:?}");
    assert!(keys.contains(&"path"), "{keys:?}");
    assert!(keys.contains(&"url"), "{keys:?}");
    assert!(keys.contains(&"bytes"), "{keys:?}");
    assert!(
        converted
            .warnings
            .iter()
            .any(|warning| warning.key == "entry"
                && warning.reason == super::elements::WarningReason::InvalidToken)
    );
}

#[test]
fn an_image_counts_as_one_node() {
    let definition = table("column").with_index(1, table("image"));
    let converted = convert(&definition).expect("image in a column");
    assert_eq!(converted.warnings.len(), 0);
}

#[test]
fn a_badge_string_uses_the_field_and_no_rules() {
    let cards = table("cards").with("badge", OwnedSource::string("fields.status"));
    let converted = convert(&cards).expect("cards");
    let ViewNode::Cards(spec) = converted.node else {
        panic!("cards");
    };
    let badge = spec.badge.expect("badge");
    assert_eq!(
        badge.field,
        FieldRef::Scraped(view_model::field::FieldName::new("status").expect("field"))
    );
    assert!(badge.rules.is_empty());
}

// --- Task 3.10: layout props ---------------------------------------------

#[test]
fn layout_props_read_every_token() {
    let column = table("column")
        .with("width", OwnedSource::string("fill"))
        .with(
            "height",
            OwnedSource::table().with("portion", OwnedSource::integer(2)),
        )
        .with("align_x", OwnedSource::string("center"))
        .with("align_y", OwnedSource::string("end"))
        .with("max_width", OwnedSource::string("lg"))
        .with("align", OwnedSource::string("start"));
    let converted = convert(&column).expect("column");
    let ViewNode::Column(layout) = converted.node else {
        panic!("a column");
    };
    assert_eq!(layout.size.width, view_model::layout::Length::Fill);
    assert_eq!(
        layout.size.height,
        view_model::layout::Length::Portion(std::num::NonZeroU8::new(2).expect("nonzero"))
    );
    assert_eq!(layout.align_x, Some(Align::Center));
    assert_eq!(layout.align_y, Some(Align::End));
    assert_eq!(layout.max_width, Some(view_model::layout::MaxWidth::Lg));
    assert!(
        converted
            .warnings
            .iter()
            .any(|warning| warning.key == "align"
                && warning.reason == super::elements::WarningReason::Ignored)
    );

    let container = table("container")
        .with_index(1, table("divider"))
        .with("radius", OwnedSource::string("md"))
        .with("max_width", OwnedSource::string("sm"))
        .with("height", OwnedSource::string("fill"));
    let converted = convert(&container).expect("container");
    let ViewNode::Container {
        radius,
        max_width,
        size,
        ..
    } = converted.node
    else {
        panic!("a container");
    };
    assert_eq!(radius, Some(view_model::layout::CornerRadius::Md));
    assert_eq!(max_width, Some(view_model::layout::MaxWidth::Sm));
    assert_eq!(size.height, view_model::layout::Length::Fill);

    let text = table("text").with("value", OwnedSource::string("x")).with(
        "width",
        OwnedSource::table().with("portion", OwnedSource::integer(3)),
    );
    let converted = convert(&text).expect("text");
    let ViewNode::Text { sizing, .. } = converted.node else {
        panic!("text");
    };
    assert_eq!(
        sizing.width,
        view_model::layout::Length::Portion(std::num::NonZeroU8::new(3).expect("nonzero"))
    );
}

#[test]
fn bad_layout_props_warn_and_keep_the_default() {
    let column = table("column")
        .with("width", OwnedSource::string("wide"))
        .with(
            "height",
            OwnedSource::table().with("portion", OwnedSource::integer(0)),
        )
        .with("align_y", OwnedSource::string("middle"))
        .with("max_width", OwnedSource::string("huge"))
        .with_index(1, table("divider"));
    let converted = convert(&column).expect("column");
    let ViewNode::Column(layout) = converted.node else {
        panic!("a column");
    };
    assert_eq!(layout.size.width, view_model::layout::Length::Shrink);
    assert_eq!(layout.size.height, view_model::layout::Length::Shrink);
    assert_eq!(layout.align_y, None);
    assert_eq!(layout.max_width, None);
    assert_eq!(
        converted
            .warnings
            .iter()
            .filter(|warning| warning.reason == super::elements::WarningReason::InvalidToken)
            .count(),
        4
    );
}

// Feature: plugin-mode, Property 19: Layout props never panic and map within bounds
proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The converter accepts exactly the token values of Requirement 26 and
    /// warns about, then ignores, every other one.
    #[test]
    fn layout_tokens_are_accepted_exactly_and_the_rest_warn(
        word in prop_oneof![
            Just("fill".to_owned()), Just("shrink".to_owned()), Just("sm".to_owned()),
            Just("md".to_owned()), Just("lg".to_owned()), Just("xl".to_owned()),
            Just("none".to_owned()), Just("start".to_owned()), Just("center".to_owned()),
            Just("end".to_owned()), "[a-z]{0,8}",
        ],
        portion in -3_i64..20,
    ) {
        use view_model::layout::{CornerRadius, Length, MaxWidth};
        let invalid_count = |warnings: &[super::elements::Warning]| {
            warnings
                .iter()
                .filter(|warning| warning.reason == super::elements::WarningReason::InvalidToken)
                .count()
        };

        // width: `fill`, `shrink`, or a portion of 1 to 12.
        let expected = match word.as_str() {
            "fill" => Some(Length::Fill),
            "shrink" => Some(Length::Shrink),
            _ => None,
        };
        let converted = convert(&table("column").with("width", string(&word))).expect("column");
        let ViewNode::Column(layout) = converted.node else { panic!("a column") };
        prop_assert_eq!(layout.size.width, expected.unwrap_or(Length::Shrink));
        prop_assert_eq!(invalid_count(&converted.warnings), usize::from(expected.is_none()));

        let by_portion = table("column").with(
            "height",
            OwnedSource::table().with("portion", OwnedSource::integer(portion)),
        );
        let converted = convert(&by_portion).expect("column");
        let ViewNode::Column(layout) = converted.node else { panic!("a column") };
        if (1..=12).contains(&portion) {
            prop_assert_eq!(
                layout.size.height,
                Length::Portion(std::num::NonZeroU8::new(portion as u8).expect("nonzero"))
            );
            prop_assert_eq!(invalid_count(&converted.warnings), 0);
        } else {
            prop_assert_eq!(layout.size.height, Length::Shrink);
            prop_assert_eq!(invalid_count(&converted.warnings), 1);
        }

        // max_width: sm, md, lg, xl.
        let width = MaxWidth::from_name(&word);
        let converted = convert(&table("column").with("max_width", string(&word))).expect("column");
        let ViewNode::Column(layout) = converted.node else { panic!("a column") };
        prop_assert_eq!(layout.max_width, width);
        prop_assert_eq!(invalid_count(&converted.warnings), usize::from(width.is_none()));

        // radius: none, sm, md.
        let radius = match word.as_str() {
            "none" => Some(CornerRadius::None),
            "sm" => Some(CornerRadius::Sm),
            "md" => Some(CornerRadius::Md),
            _ => None,
        };
        let container = table("container")
            .with_index(1, table("divider"))
            .with("radius", string(&word));
        let converted = convert(&container).expect("container");
        let ViewNode::Container { radius: got, .. } = converted.node else { panic!("a container") };
        prop_assert_eq!(got, radius);
        prop_assert_eq!(invalid_count(&converted.warnings), usize::from(radius.is_none()));

        // align_x: start, center, end.
        let align = match word.as_str() {
            "start" => Some(Align::Start),
            "center" => Some(Align::Center),
            "end" => Some(Align::End),
            _ => None,
        };
        let converted = convert(&table("column").with("align_x", string(&word))).expect("column");
        let ViewNode::Column(layout) = converted.node else { panic!("a column") };
        prop_assert_eq!(layout.align_x, align);
        prop_assert_eq!(invalid_count(&converted.warnings), usize::from(align.is_none()));
    }
}

// --- Rejections -----------------------------------------------------------

#[test]
fn a_non_table_or_unknown_type_is_rejected_with_the_path() {
    let rejection = convert(&OwnedSource::string("x")).expect_err("not a table");
    assert!(rejection.message.contains("render must return an element"));

    let rejection = convert(&table("Column")).expect_err("bad case");
    assert!(
        rejection.message.contains("Column"),
        "{}",
        rejection.message
    );

    let nested = table("column").with_index(1, table("nope"));
    let rejection = convert(&nested).expect_err("unknown child");
    assert!(
        rejection.message.contains("column/1:nope"),
        "{}",
        rejection.message
    );
}

#[test]
fn missing_and_wrong_properties_are_rejected_with_the_path() {
    let rejection = convert(&table("text")).expect_err("value is required");
    assert!(
        rejection
            .message
            .contains("missing required property `value`")
    );

    let rejection = convert(
        &table("text")
            .with("value", string("x"))
            .with("wrap", string("yes")),
    )
    .expect_err("wrap must be boolean");
    assert!(rejection.message.contains("property `wrap`"));

    let rejection =
        convert(&table("icon").with("name", string("Md"))).expect_err("wrong token case");
    assert!(rejection.message.contains("name"));

    let rejection = convert(
        &table("text")
            .with("value", string("x"))
            .with("size", string("huge")),
    )
    .expect_err("unknown token");
    assert!(rejection.message.contains("size"));
}

#[test]
fn unknown_properties_only_warn_and_are_not_read() {
    let definition = table("text")
        .with("value", string("x"))
        .with("future", OwnedSource::other("function"));
    let converted = convert(&definition).expect("text");
    assert_eq!(converted.warnings.len(), 1);
    assert_eq!(converted.warnings[0].key, "future");
}

#[test]
fn non_sequence_keys_warn_without_being_read() {
    let definition = table("column").with_index(2, OwnedSource::other("function"));
    let converted = convert(&definition).expect("column");
    assert_eq!(converted.warnings.len(), 1);
    assert!(converted.warnings[0].key.contains('2'));
}

#[test]
fn two_templates_are_rejected_at_the_second() {
    let definition = table("column")
        .with_index(1, table("table"))
        .with_index(2, table("grid"));
    let rejection = convert(&definition).expect_err("two templates");
    assert!(
        rejection.message.contains("column/2:grid"),
        "{}",
        rejection.message
    );
}

#[test]
fn duplicate_element_ids_are_rejected_with_both_paths() {
    let definition = table("column")
        .with_index(1, table("input").with("id", string("same")))
        .with_index(2, table("input").with("id", string("same")));
    let rejection = convert(&definition).expect_err("duplicate id");
    assert!(rejection.message.contains("same"), "{}", rejection.message);
    assert!(
        rejection.message.contains("column/1:input"),
        "{}",
        rejection.message
    );
    assert!(
        rejection.message.contains("column/2:input"),
        "{}",
        rejection.message
    );
}

#[test]
fn the_element_limit_is_exact() {
    let mut definition = table("column");
    for index in 1..ELEMENT_LIMIT as i64 {
        definition = definition.with_index(index, table("divider"));
    }
    assert!(convert(&definition).is_ok(), "5,000 Elements pass");
    let too_many = definition.with_index(ELEMENT_LIMIT as i64, table("divider"));
    let rejection = convert(&too_many).expect_err("5,001 Elements fail");
    assert!(rejection.message.contains("5000"), "{}", rejection.message);
}

#[test]
fn the_depth_limit_is_exact() {
    let mut depth_32 = table("column");
    for _ in 1..32 {
        depth_32 = table("column").with_index(1, depth_32);
    }
    assert!(convert(&depth_32).is_ok(), "level 32 passes");

    let mut depth_33 = table("column");
    for _ in 1..33 {
        depth_33 = table("column").with_index(1, depth_33);
    }
    let rejection = convert(&depth_33).expect_err("level 33 fails");
    assert!(
        rejection.message.contains("level 32"),
        "{}",
        rejection.message
    );
}

#[test]
fn cyclic_definitions_reach_the_depth_limit() {
    let cyclic = table("column");
    cyclic.set_index(1, cyclic.clone());
    let rejection = convert(&cyclic).expect_err("cycle");
    assert!(
        rejection.message.contains("level 32"),
        "{}",
        rejection.message
    );
}

#[test]
fn the_string_limit_is_exact_before_replacement() {
    let exact = "a".repeat(STRING_LIMIT);
    assert!(
        convert(&table("text").with("value", string(&exact))).is_ok(),
        "4,096 bytes pass"
    );
    let over = "a".repeat(STRING_LIMIT + 1);
    let rejection =
        convert(&table("text").with("value", string(&over))).expect_err("4,097 bytes fail");
    assert!(rejection.message.contains("4096"), "{}", rejection.message);
}

#[test]
fn invalid_utf8_is_replaced_with_a_warning() {
    let definition = table("text").with("value", OwnedSource::bytes(vec![b'a', 0xFF, b'b']));
    let converted = convert(&definition).expect("text");
    assert!(matches!(
        converted.node,
        ViewNode::Text { ref value, .. } if value == "a\u{FFFD}b"
    ));
    assert_eq!(converted.warnings.len(), 1);
    assert_eq!(converted.warnings[0].key, "value");
}

#[test]
fn a_non_sequence_child_position_is_rejected() {
    let definition = table("column").with_index(1, OwnedSource::string("x"));
    let rejection = convert(&definition).expect_err("child must be a table");
    assert!(
        rejection.message.contains("column/1:?"),
        "{}",
        rejection.message
    );
}

#[test]
fn container_and_scrollable_need_exactly_one_child() {
    for element in ["container", "scrollable"] {
        let zero = convert(&table(element)).expect_err("zero children");
        assert!(zero.message.contains("exactly one"), "{}", zero.message);
        let two = table(element)
            .with_index(1, table("divider"))
            .with_index(2, table("divider"));
        assert!(convert(&two).is_err(), "{element} with two children");
    }
}

#[test]
fn a_sequence_on_another_element_warns() {
    let converted = convert(
        &table("text")
            .with("value", string("x"))
            .with_index(1, table("divider")),
    )
    .expect("text");
    assert!(
        converted
            .warnings
            .iter()
            .any(|warning| warning.key == "sequence")
    );
}

#[test]
fn column_widths_and_alignments_take_their_defaults() {
    let columns = OwnedSource::table()
        .with_index(1, OwnedSource::table().with("field", string("size")))
        .with_index(2, OwnedSource::table().with("field", string("name")));
    let node = convert(&table("table").with("columns", columns))
        .expect("table")
        .node;
    let ViewNode::Table(spec) = node else {
        panic!("not a table");
    };
    // The name column moves first; the size column keeps width 1 and End.
    assert_eq!(spec.columns[0].field, FieldRef::Name);
    assert_eq!(spec.columns[0].width.get(), 3);
    assert_eq!(spec.columns[1].field, FieldRef::Size);
    assert_eq!(spec.columns[1].width.get(), 1);
    assert_eq!(spec.columns[1].align, ColumnAlign::End);
}

#[test]
fn an_empty_columns_sequence_is_rejected() {
    let definition = table("table").with("columns", OwnedSource::table());
    let rejection = convert(&definition).expect_err("empty columns");
    assert!(rejection.message.contains("must not be empty"));
}

#[test]
fn invalid_field_references_name_the_property_and_text() {
    let columns = OwnedSource::table()
        .with_index(1, OwnedSource::table().with("field", string("fields.Bad")));
    let rejection = convert(&table("table").with("columns", columns)).expect_err("bad field");
    assert!(
        rejection.message.contains("fields.Bad"),
        "{}",
        rejection.message
    );
}

#[test]
fn a_dropped_action_property_warns_and_keeps_the_element() {
    let big = "x".repeat(4_100);
    let definition = table("button").with("label", string("Go")).with(
        "on_press",
        OwnedSource::table()
            .with("type", string("notes.open"))
            .with("pad", string(&big)),
    );
    let converted = convert(&definition).expect("button");
    assert!(matches!(
        converted.node,
        ViewNode::Button { on_press: None, .. }
    ));
    assert!(
        converted
            .warnings
            .iter()
            .any(|warning| warning.key == "on_press")
    );
}

#[test]
fn exactly_4096_action_bytes_are_kept() {
    // type (4 + 3) + key "pad" (3) + the string; keep the total at 4,096.
    let padding = 4_096 - (4 + 1) - 3;
    let definition = table("button").with("label", string("Go")).with(
        "on_press",
        OwnedSource::table()
            .with("type", string("x"))
            .with("pad", string(&"x".repeat(padding))),
    );
    let converted = convert(&definition).expect("button");
    assert!(matches!(
        converted.node,
        ViewNode::Button {
            on_press: Some(_),
            ..
        }
    ));
}

// --- Property 1: The Converter is total --------------------------------

fn key_strategy() -> impl Strategy<Value = crate::convert::source::KeyShape> {
    prop_oneof![
        any::<i64>().prop_map(crate::convert::source::KeyShape::Integer),
        proptest::collection::vec(any::<u8>(), 0..6)
            .prop_map(crate::convert::source::KeyShape::Str),
        prop::sample::select(vec!["boolean", "number", "table"])
            .prop_map(crate::convert::source::KeyShape::Other),
    ]
}

fn leaf_strategy() -> impl Strategy<Value = OwnedSource> {
    prop_oneof![
        Just(OwnedSource::nil()),
        any::<bool>().prop_map(OwnedSource::boolean),
        any::<i64>().prop_map(OwnedSource::integer),
        any::<f64>().prop_map(OwnedSource::number),
        proptest::collection::vec(any::<u8>(), 0..8).prop_map(OwnedSource::bytes),
        Just(OwnedSource::bytes(vec![b'a'; STRING_LIMIT])),
        Just(OwnedSource::bytes(vec![b'a'; STRING_LIMIT + 1])),
        prop::sample::select(vec!["function", "userdata", "thread"]).prop_map(OwnedSource::other),
    ]
}

fn arbitrary_acyclic_source() -> impl Strategy<Value = OwnedSource> {
    let leaf = leaf_strategy();
    leaf.prop_recursive(4, 64, 8, |inner| {
        proptest::collection::vec((key_strategy(), inner), 0..6).prop_map(|entries| {
            let table = OwnedSource::table();
            for (key, value) in entries {
                table.set_key(key, value);
            }
            table
        })
    })
}

fn arbitrary_source() -> impl Strategy<Value = OwnedSource> {
    let leaf = leaf_strategy();
    leaf.prop_recursive(4, 64, 8, |inner| {
        (
            any::<bool>(),
            proptest::collection::vec((key_strategy(), inner), 0..6),
        )
            .prop_map(|(cycle, entries)| {
                let table = OwnedSource::table();
                if cycle {
                    table.set_index(1, table.clone());
                }
                for (key, value) in entries {
                    table.set_key(key, value);
                }
                table
            })
    })
}

// Feature: plugin-mode, Property 20: The converter is total and old Definitions convert unchanged
fn f3_value() -> impl Strategy<Value = OwnedSource> {
    prop_oneof![
        Just(OwnedSource::nil()),
        any::<bool>().prop_map(OwnedSource::boolean),
        (0_i64..20).prop_map(OwnedSource::integer),
        prop::sample::select(vec![
            "text", "size", "count", "date", "relative", "number", "money", "percent", "nope",
            "fill", "shrink", "wide", "center", "start", "end", "sm", "md", "lg", "xl", "none",
        ])
        .prop_map(string),
        "[a-z.]{0,12}".prop_map(|text| string(&text)),
    ]
}

fn f3_rule() -> impl Strategy<Value = OwnedSource> {
    (
        prop::sample::select(vec![
            "equals",
            "one_of",
            "lt",
            "lte",
            "gt",
            "gte",
            "before_now",
            "after_now",
            "empty",
            "contains",
        ]),
        f3_value(),
        prop::option::of(prop::sample::select(vec![
            "danger", "success", "muted", "nope",
        ])),
        any::<bool>(),
    )
        .prop_map(|(condition, value, tone, badge)| {
            let mut rule = OwnedSource::table().with(condition, value);
            if let Some(tone) = tone {
                rule = rule.with("tone", string(tone));
            }
            if badge {
                rule = rule.with("badge", OwnedSource::boolean(true));
            }
            rule
        })
}

fn f3_template() -> impl Strategy<Value = OwnedSource> {
    (
        prop::sample::select(vec!["table", "tree", "grid", "cards"]),
        prop::collection::vec(f3_rule(), 0..10),
        f3_value(),
        f3_value(),
        f3_value(),
        f3_value(),
        f3_value(),
        f3_value(),
        f3_value(),
        prop::collection::vec(f3_value(), 0..3),
    )
        .prop_map(
            |(
                kind,
                rules,
                format,
                decimals,
                currency,
                visible,
                folders,
                group_by,
                summary,
                extra,
            )| {
                let mut rules_table = OwnedSource::table();
                for (index, rule) in rules.into_iter().enumerate() {
                    rules_table = rules_table.with_index(index as i64 + 1, rule);
                }
                let column = OwnedSource::table()
                    .with("field", string("size"))
                    .with("format", format)
                    .with("decimals", decimals)
                    .with("currency", currency)
                    .with("rules", rules_table)
                    .with("visible", visible)
                    .with("folders", folders);
                let mut template =
                    table(kind).with("columns", OwnedSource::table().with_index(1, column));
                for (index, value) in extra.into_iter().enumerate() {
                    template = template.with(&format!("extra{index}"), value);
                }
                template
                    .with("group_by", group_by)
                    .with("summary", summary)
                    .with("width", string("fill"))
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn f3_properties_never_panic(template in f3_template(), cards in f3_template()) {
        let _ = convert(&template);
        let _ = convert(&cards.with("type", OwnedSource::string("cards")));
    }

    // Feature: plugin-mode, Property 20: The converter is total and old Definitions convert unchanged
    #[test]
    fn f3_nodes_count_against_the_definition_budget(columns in prop_oneof![Just(624_usize), Just(625)]) {
        let rule = OwnedSource::table()
            .with("lt", OwnedSource::integer(0))
            .with("tone", OwnedSource::string("danger"));
        let mut rules = OwnedSource::table();
        for index in 1..=8 {
            rules = rules.with_index(index, rule.clone());
        }
        let column = OwnedSource::table()
            .with("field", string("size"))
            .with("rules", rules);
        let mut columns_table = OwnedSource::table();
        for index in 1..=columns {
            columns_table = columns_table.with_index(index as i64, column.clone());
        }
        let result = convert(&table("table").with("columns", columns_table));
        prop_assert_eq!(result.is_ok(), columns < 625);
    }

    #[test]
    fn the_converter_never_panics(source in arbitrary_source()) {
        // Feature: plugin-render-actions-scrapers, Property 1: The Converter is total
        let _ = convert(&source);
    }

    // Feature: plugin-render-actions-scrapers, Property 3: Definition limits are exact
    #[test]
    fn element_and_depth_limits_are_exact(
        count in prop_oneof![Just(0_usize), Just(4_999), Just(5_000), Just(5_001)],
    ) {
        let mut definition = table("column");
        for index in 1..count as i64 {
            definition = definition.with_index(index, table("divider"));
        }
        let result = convert(&definition);
        prop_assert_eq!(result.is_ok(), count <= 5_000);
    }

    #[test]
    fn depth_limit_is_exact(depth in prop_oneof![Just(31_usize), Just(32), Just(33), Just(34)]) {
        let mut definition = table("column");
        for _ in 1..depth {
            definition = table("column").with_index(1, definition);
        }
        prop_assert_eq!(convert(&definition).is_ok(), depth <= 32);
    }

    #[test]
    fn string_limit_is_exact(length in prop_oneof![Just(4_095_usize), Just(4_096), Just(4_097)]) {
        let value = "a".repeat(length);
        let result = convert(&table("text").with("value", string(&value)));
        prop_assert_eq!(result.is_ok(), length <= STRING_LIMIT);
    }

    #[test]
    fn the_template_limit_is_exact(templates in 0_usize..4) {
        let mut definition = table("column");
        for index in 1..=templates {
            let child = if index % 2 == 0 { table("grid") } else { table("table") };
            definition = definition.with_index(index as i64, child);
        }
        prop_assert_eq!(convert(&definition).is_ok(), templates <= 1);
    }

    #[test]
    fn duplicate_element_ids_are_exact(repeats in 0_usize..4) {
        let mut definition = table("column");
        for index in 1..=repeats {
            definition = definition.with_index(
                index as i64,
                table("input").with("id", string("same")),
            );
        }
        prop_assert_eq!(convert(&definition).is_ok(), repeats <= 1);
    }
}

// Feature: plugin-render-actions-scrapers, Property 2: Valid ViewNodes round-trip
proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn valid_view_nodes_round_trip(node in view_node_strategy()) {
        let printed = crate::print::definition(&node);
        let converted = convert(&printed).expect("printed definition converts");
        prop_assert_eq!(converted.node, node);
        prop_assert!(converted.warnings.is_empty(), "{:?}", converted.warnings);
    }
}

fn view_node_strategy() -> impl Strategy<Value = ViewNode> {
    let text = "\\PC{0,40}".prop_map(|value| ViewNode::Text {
        value,
        size: TextSize::Md,
        tone: Tone::Default,
        weight: Weight::Regular,
        wrap: true,
        sizing: Default::default(),
    });
    let spacer = any::<bool>().prop_map(|grow| ViewNode::Spacer { grow });
    let icon = prop::sample::select(IconName::ALL.to_vec()).prop_map(|name| ViewNode::Icon {
        asset: None,
        name,
        tone: Tone::Default,
        size: TextSize::Md,
    });
    let badge = "\\PC{0,20}".prop_map(|label| ViewNode::Badge {
        label,
        tone: Tone::Default,
    });
    let progress = (0_u16..=1000).prop_map(|value| ViewNode::Progress {
        value: Fraction::from_f64(value as f64 / 1000.0).expect("fraction"),
        tone: Tone::Accent,
    });
    let leaf = prop_oneof![text, spacer, icon, badge, progress, Just(ViewNode::Divider)];
    leaf.prop_recursive(3, 32, 4, |inner| {
        proptest::collection::vec(inner, 0..4).prop_map(|children| {
            ViewNode::Column(Layout {
                gap: None,
                align: Align::Start,
                padding: None,
                children,
                ..Layout::default()
            })
        })
    })
}

// Feature: plugin-render-actions-scrapers, Property 4: Actions round-trip
proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn arbitrary_actions_round_trip(
        extra in proptest::collection::vec(
            ("[a-z]{1,4}", any::<i64>(), any::<bool>()),
            0..4,
        ),
        wrappers in 0_usize..8,
    ) {
        let mut fields = std::collections::BTreeMap::new();
        fields.insert(
            ActionKey::Name("type".to_owned()),
            ActionValue::String("test.action".to_owned()),
        );
        for (index, (name, number, flag)) in extra.iter().enumerate() {
            fields.insert(ActionKey::Name(name.clone()), ActionValue::Integer(*number));
            fields.insert(ActionKey::Index(index as i64 + 1), ActionValue::Bool(*flag));
        }
        let mut nested = ActionValue::Number(0.5);
        for _ in 0..wrappers {
            let mut table = std::collections::BTreeMap::new();
            table.insert(ActionKey::Index(1), nested);
            nested = ActionValue::Table(table);
        }
        fields.insert(ActionKey::Name("nested".to_owned()), nested);
        let action = Action::new(fields).expect("valid action");
        let definition = table("button")
            .with("label", string("Go"))
            .with("on_press", crate::print::action_definition(&action));
        let converted = convert(&definition).expect("button");
        let ViewNode::Button { on_press: Some(round_trip), .. } = converted.node else {
            panic!("no action");
        };
        prop_assert_eq!(round_trip, action);
    }
}

#[cfg(test)]
mod lua_backed {
    use mlua::{Lua, Table, Value};

    use super::*;
    use crate::convert::source::{MluaSource, Source};

    fn to_lua(lua: &Lua, source: &OwnedSource) -> mlua::Result<Value> {
        use crate::convert::source::Shape;
        Ok(match source.shape() {
            Shape::Nil => Value::Nil,
            Shape::Bool(value) => Value::Boolean(value),
            Shape::Integer(value) => Value::Integer(value),
            Shape::Number(value) => Value::Number(value),
            Shape::Str(bytes) => Value::String(lua.create_string(&bytes)?),
            Shape::Other(_) => lua.create_function(|_, ()| Ok(())).map(Value::Function)?,
            Shape::Table(table) => {
                let created: Table = lua.create_table()?;
                for key in table.keys().expect("keys") {
                    let (key, value) = match key {
                        crate::convert::source::KeyShape::Integer(index) => {
                            (Value::Integer(index), table.index(index).expect("index"))
                        }
                        crate::convert::source::KeyShape::Str(bytes) => (
                            Value::String(lua.create_string(&bytes)?),
                            table
                                .get(std::str::from_utf8(&bytes).unwrap_or(""))
                                .expect("get"),
                        ),
                        crate::convert::source::KeyShape::Other(_) => continue,
                    };
                    created.raw_set(key, to_lua(lua, &value)?)?;
                }
                Value::Table(created)
            }
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        // Feature: plugin-render-actions-scrapers, Property 1: The Converter is total
        #[test]
        fn the_mlua_adapter_agrees_with_the_owned_adapter(source in arbitrary_acyclic_source()) {
            let lua = Lua::new();
            let value = to_lua(&lua, &source).expect("lua value");
            let owned = convert(&source);
            let mlua_result = convert(&MluaSource::new(value));
            prop_assert_eq!(owned.is_ok(), mlua_result.is_ok());
            if let (Ok(owned), Ok(mlua)) = (owned, mlua_result) {
                prop_assert_eq!(owned.node, mlua.node);
            }
        }

        #[test]
        fn a_real_lua_cycle_is_rejected_not_looped(depth in 1usize..40) {
            let lua = Lua::new();
            let root = lua.create_table().expect("table");
            root.raw_set("type", "column").expect("type");
            let mut current = root.clone();
            for _ in 1..depth {
                let next = lua.create_table().expect("table");
                next.raw_set("type", "column").expect("type");
                current.raw_set(1, next.clone()).expect("child");
                current = next;
            }
            current.raw_set(1, root.clone()).expect("cycle");
            let result = convert(&MluaSource::new(Value::Table(root)));
            prop_assert!(result.is_err(), "a cycle always reaches the depth limit");
        }
    }

    #[test]
    fn metatables_are_never_read_during_conversion() {
        let lua = Lua::new();
        let table = lua.create_table().expect("table");
        let index_calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let counter = std::rc::Rc::clone(&index_calls);
        let index = lua
            .create_function(move |_, _: Value| -> mlua::Result<Value> {
                counter.set(counter.get() + 1);
                Ok(Value::Nil)
            })
            .expect("function");
        let metatable = lua.create_table().expect("metatable");
        metatable.set("__index", index).expect("index");
        table.set_metatable(Some(metatable)).expect("metatable");
        table.raw_set("type", "text").expect("type");
        table.raw_set("value", "x").expect("value");

        assert!(convert(&MluaSource::new(Value::Table(table))).is_ok());
        assert_eq!(index_calls.get(), 0);
    }
}
