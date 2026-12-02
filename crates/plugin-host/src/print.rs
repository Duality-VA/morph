//! Test-only printers: a [`ViewNode`] back to a Definition, and canonical JSON.
//!
//! Both exist behind `test-hooks` (Requirement 26.6). The Definition printer is
//! the inverse of the Converter, so the round-trip property can hold; the JSON
//! printer is deterministic on every platform.

use std::collections::BTreeMap;

use view_model::action::{Action, ActionKey, ActionValue};
use view_model::field::FieldRef;
use view_model::node::{SelectOption, ViewNode};
use view_model::template::{ColumnSpec, GridSpec, Group, SortSpec, TableSpec};
use view_model::tokens::Space;

use crate::convert::source::{KeyShape, OwnedSource, Source};

/// Prints a ViewNode as a Definition the Converter accepts unchanged.
pub fn definition(node: &ViewNode) -> OwnedSource {
    node_source(node)
}

fn node_source(node: &ViewNode) -> OwnedSource {
    match node {
        ViewNode::Column(layout) => layout_source("column", layout, None),
        ViewNode::Row(layout) => layout_source("row", layout, None),
        ViewNode::Container {
            padding,
            tone,
            border,
            child,
            ..
        } => {
            let table = OwnedSource::table()
                .with("type", OwnedSource::string("container"))
                .with("tone", OwnedSource::string(tone.as_str()))
                .with("border", OwnedSource::boolean(*border));
            let table = optional_space(table, "padding", *padding);
            table.with_index(1, node_source(child))
        }
        ViewNode::Scrollable {
            id,
            direction,
            child,
            ..
        } => {
            let table = OwnedSource::table()
                .with("type", OwnedSource::string("scrollable"))
                .with("direction", OwnedSource::string(direction.as_str()));
            let table = match id {
                Some(id) => table.with("id", OwnedSource::string(id.as_str())),
                None => table,
            };
            table.with_index(1, node_source(child))
        }
        ViewNode::Spacer { grow } => OwnedSource::table()
            .with("type", OwnedSource::string("spacer"))
            .with("grow", OwnedSource::boolean(*grow)),
        ViewNode::Divider => OwnedSource::table().with("type", OwnedSource::string("divider")),
        ViewNode::Text {
            value,
            size,
            tone,
            weight,
            wrap,
            ..
        } => OwnedSource::table()
            .with("type", OwnedSource::string("text"))
            .with("value", OwnedSource::string(value))
            .with("size", OwnedSource::string(size.as_str()))
            .with("tone", OwnedSource::string(tone.as_str()))
            .with("weight", OwnedSource::string(weight.as_str()))
            .with("wrap", OwnedSource::boolean(*wrap)),
        ViewNode::Icon { name, tone, size } => OwnedSource::table()
            .with("type", OwnedSource::string("icon"))
            .with("name", OwnedSource::string(name.as_str()))
            .with("tone", OwnedSource::string(tone.as_str()))
            .with("size", OwnedSource::string(size.as_str())),
        ViewNode::Badge { label, tone } => OwnedSource::table()
            .with("type", OwnedSource::string("badge"))
            .with("label", OwnedSource::string(label))
            .with("tone", OwnedSource::string(tone.as_str())),
        ViewNode::Progress { value, tone } => OwnedSource::table()
            .with("type", OwnedSource::string("progress"))
            .with("value", OwnedSource::number(value.as_f64()))
            .with("tone", OwnedSource::string(tone.as_str())),
        ViewNode::Button {
            label,
            icon,
            style,
            on_press,
            ..
        } => {
            let table = OwnedSource::table()
                .with("type", OwnedSource::string("button"))
                .with("style", OwnedSource::string(style.as_str()));
            let table = match label {
                Some(label) => table.with("label", OwnedSource::string(label)),
                None => table,
            };
            let table = match icon {
                Some(icon) => table.with("icon", OwnedSource::string(icon.as_str())),
                None => table,
            };
            match on_press {
                Some(action) => table.with("on_press", action_source(action)),
                None => table,
            }
        }
        ViewNode::Input {
            id,
            value,
            placeholder,
            on_change,
            on_submit,
        } => {
            let table = OwnedSource::table()
                .with("type", OwnedSource::string("input"))
                .with("id", OwnedSource::string(id.as_str()))
                .with("value", OwnedSource::string(value));
            let table = match placeholder {
                Some(placeholder) => table.with("placeholder", OwnedSource::string(placeholder)),
                None => table,
            };
            let table = match on_change {
                Some(action) => table.with("on_change", action_source(action)),
                None => table,
            };
            match on_submit {
                Some(action) => table.with("on_submit", action_source(action)),
                None => table,
            }
        }
        ViewNode::Toggle {
            id,
            label,
            value,
            on_toggle,
        } => {
            let table = OwnedSource::table()
                .with("type", OwnedSource::string("toggle"))
                .with("id", OwnedSource::string(id.as_str()))
                .with("label", OwnedSource::string(label))
                .with("value", OwnedSource::boolean(*value));
            match on_toggle {
                Some(action) => table.with("on_toggle", action_source(action)),
                None => table,
            }
        }
        ViewNode::Select {
            id,
            options,
            value,
            on_select,
        } => {
            let table = OwnedSource::table()
                .with("type", OwnedSource::string("select"))
                .with("id", OwnedSource::string(id.as_str()))
                .with("options", options_source(options));
            let table = match value {
                Some(value) => table.with("value", OwnedSource::string(value)),
                None => table,
            };
            match on_select {
                Some(action) => table.with("on_select", action_source(action)),
                None => table,
            }
        }
        ViewNode::Table(spec) => table_spec_source("table", spec),
        ViewNode::Tree(spec) => table_spec_source("tree", spec),
        ViewNode::Grid(spec) => grid_spec_source(spec),
        _ => OwnedSource::table().with("type", OwnedSource::string("divider")),
    }
}

fn layout_source(
    element_type: &str,
    layout: &view_model::node::Layout,
    child: Option<&ViewNode>,
) -> OwnedSource {
    let table = OwnedSource::table()
        .with("type", OwnedSource::string(element_type))
        .with("align", OwnedSource::string(layout.align.as_str()));
    let table = optional_space(table, "gap", layout.gap);
    let table = optional_space(table, "padding", layout.padding);
    if let Some(child) = child {
        return table.with_index(1, node_source(child));
    }
    let mut next = table;
    for (index, node) in layout.children.iter().enumerate() {
        next = next.with_index(index as i64 + 1, node_source(node));
    }
    next
}

fn optional_space(table: OwnedSource, key: &str, value: Option<Space>) -> OwnedSource {
    match value {
        Some(value) => table.with(key, OwnedSource::string(value.as_str())),
        None => table,
    }
}

fn options_source(options: &[SelectOption]) -> OwnedSource {
    let mut table = OwnedSource::table();
    for (index, option) in options.iter().enumerate() {
        let option_table = OwnedSource::table()
            .with("value", OwnedSource::string(&option.value))
            .with("label", OwnedSource::string(&option.label));
        table = table.with_index(index as i64 + 1, option_table);
    }
    table
}

fn table_spec_source(element_type: &str, spec: &TableSpec) -> OwnedSource {
    let table = OwnedSource::table()
        .with("type", OwnedSource::string(element_type))
        .with("columns", columns_source(&spec.columns))
        .with("folders_first", OwnedSource::boolean(spec.folders_first));
    let table = match &spec.sort {
        Some(sort) => table.with("sort", sort_source(sort)),
        None => table,
    };
    match &spec.groups {
        Some(groups) => table.with("groups", groups_source(groups)),
        None => table,
    }
}

fn grid_spec_source(spec: &GridSpec) -> OwnedSource {
    let table = OwnedSource::table()
        .with("type", OwnedSource::string("grid"))
        .with("title", OwnedSource::string(&field_text(&spec.title)))
        .with("tile", OwnedSource::string(spec.tile.as_str()))
        .with("folders_first", OwnedSource::boolean(spec.folders_first));
    let table = match &spec.subtitle {
        Some(field) => table.with("subtitle", OwnedSource::string(&field_text(field))),
        None => table,
    };
    let table = match &spec.badges {
        Some(field) => table.with("badges", OwnedSource::string(&field_text(field))),
        None => table,
    };
    let table = match &spec.sort {
        Some(sort) => table.with("sort", sort_source(sort)),
        None => table,
    };
    match &spec.groups {
        Some(groups) => table.with("groups", groups_source(groups)),
        None => table,
    }
}

fn columns_source(columns: &[ColumnSpec]) -> OwnedSource {
    let mut table = OwnedSource::table();
    for (index, column) in columns.iter().enumerate() {
        let mut column_table = OwnedSource::table()
            .with("field", OwnedSource::string(&field_text(&column.field)))
            .with("width", OwnedSource::integer(i64::from(column.width.get())))
            .with("align", OwnedSource::string(column.align.as_str()));
        if let Some(label) = &column.label {
            column_table = column_table.with("label", OwnedSource::string(label));
        }
        table = table.with_index(index as i64 + 1, column_table);
    }
    table
}

fn sort_source(sort: &SortSpec) -> OwnedSource {
    OwnedSource::table()
        .with("by", OwnedSource::string(&field_text(&sort.by)))
        .with("dir", OwnedSource::string(sort.dir.as_str()))
}

fn groups_source(groups: &[Group]) -> OwnedSource {
    let mut table = OwnedSource::table();
    for (index, group) in groups.iter().enumerate() {
        let mut ids = OwnedSource::table();
        for (position, id) in group.ids.iter().enumerate() {
            ids = ids.with_index(position as i64 + 1, OwnedSource::string(id.as_str()));
        }
        let group_table = OwnedSource::table()
            .with("id", OwnedSource::string(&group.id))
            .with("title", OwnedSource::string(&group.title))
            .with("ids", ids);
        table = table.with_index(index as i64 + 1, group_table);
    }
    table
}

fn field_text(field: &FieldRef) -> String {
    match field {
        FieldRef::Scraped(name) => format!("fields.{}", name.as_str()),
        other => other.to_string(),
    }
}

fn action_source(action: &Action) -> OwnedSource {
    fields_source(action.fields())
}

fn fields_source(fields: &BTreeMap<ActionKey, ActionValue>) -> OwnedSource {
    let mut table = OwnedSource::table();
    for (key, value) in fields {
        match key {
            ActionKey::Name(name) => {
                table = table.with(name, action_value_source(value));
            }
            ActionKey::Index(index) => {
                table = table.with_index(*index, action_value_source(value));
            }
        }
    }
    table
}

fn action_value_source(value: &ActionValue) -> OwnedSource {
    match value {
        ActionValue::Bool(value) => OwnedSource::boolean(*value),
        ActionValue::Integer(value) => OwnedSource::integer(*value),
        ActionValue::Number(value) => OwnedSource::number(*value),
        ActionValue::String(text) => OwnedSource::string(text),
        ActionValue::Table(fields) => fields_source(fields),
    }
}

/// Prints one Action as a Definition table. Test-only, used by the action property.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn action_definition(action: &Action) -> OwnedSource {
    action_source(action)
}

/// Prints a ViewNode as canonical JSON: sorted keys, two spaces per level, `\n` line ends.
pub fn canonical_json(node: &ViewNode) -> String {
    let mut text = String::new();
    json_source(&definition(node), 0, &mut text);
    text.push('\n');
    text
}

fn json_source(source: &OwnedSource, indent: usize, out: &mut String) {
    match source.shape() {
        crate::convert::source::Shape::Nil => out.push_str("null"),
        crate::convert::source::Shape::Bool(value) => {
            out.push_str(if value { "true" } else { "false" });
        }
        crate::convert::source::Shape::Integer(value) => out.push_str(&value.to_string()),
        crate::convert::source::Shape::Number(value) => out.push_str(&lua_number(value)),
        crate::convert::source::Shape::Str(bytes) => {
            out.push('"');
            for character in String::from_utf8_lossy(&bytes).chars() {
                match character {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    character if character.is_control() => {
                        out.push_str(&format!("\\u{:04x}", character as u32));
                    }
                    character => out.push(character),
                }
            }
            out.push('"');
        }
        crate::convert::source::Shape::Other(name) => out.push_str(&format!("\"<{name}>\"")),
        crate::convert::source::Shape::Table(table) => {
            let keys = table.keys().unwrap_or_default();
            let integers: Vec<i64> = keys
                .iter()
                .filter_map(|key| match key {
                    KeyShape::Integer(value) => Some(*value),
                    _ => None,
                })
                .collect();
            let sequence = integers.len() == keys.len()
                && !integers.is_empty()
                && (1..=integers.len() as i64).all(|index| integers.contains(&index));
            let pad = "  ".repeat(indent + 1);
            let close = "  ".repeat(indent);
            if keys.is_empty() {
                out.push_str("{}");
                return;
            }
            if sequence {
                out.push_str("[\n");
                for index in 1..=integers.len() as i64 {
                    out.push_str(&pad);
                    let value = table.index(index).unwrap_or_else(|_| OwnedSource::nil());
                    json_source(&value, indent + 1, out);
                    if index < integers.len() as i64 {
                        out.push(',');
                    }
                    out.push('\n');
                }
                out.push_str(&close);
                out.push(']');
                return;
            }
            let mut named: Vec<(String, KeyShape)> = keys
                .into_iter()
                .map(|key| {
                    let name = match &key {
                        KeyShape::Str(bytes) => String::from_utf8_lossy(bytes).into_owned(),
                        KeyShape::Integer(value) => value.to_string(),
                        KeyShape::Other(name) => format!("<{name}>"),
                    };
                    (name, key)
                })
                .collect();
            named.sort_by(|left, right| left.0.cmp(&right.0));
            out.push_str("{\n");
            for (position, (name, key)) in named.iter().enumerate() {
                out.push_str(&pad);
                out.push('"');
                out.push_str(name);
                out.push_str("\": ");
                let value = match key {
                    KeyShape::Str(_) => table.get(name).unwrap_or_else(|_| OwnedSource::nil()),
                    KeyShape::Integer(index) => {
                        table.index(*index).unwrap_or_else(|_| OwnedSource::nil())
                    }
                    KeyShape::Other(_) => OwnedSource::nil(),
                };
                json_source(&value, indent + 1, out);
                if position + 1 < named.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&close);
            out.push('}');
        }
    }
}

fn lua_number(value: f64) -> String {
    format!("{value}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use view_model::node::{Align, ButtonStyle, ScrollDirection};
    use view_model::template::{SortDir, TileSize};
    use view_model::tokens::{SurfaceTone, TextSize, Tone, Weight};

    #[test]
    fn canonical_json_is_stable_and_ends_with_a_newline() {
        let node = ViewNode::Text {
            value: "hello".to_owned(),
            size: TextSize::Md,
            tone: Tone::Default,
            weight: Weight::Regular,
            wrap: true,
            sizing: Default::default(),
        };
        let first = canonical_json(&node);
        let second = canonical_json(&node);
        assert_eq!(first, second);
        assert!(first.ends_with('\n'));
        assert!(first.contains("\"type\": \"text\""));
        assert!(first.contains("\"value\": \"hello\""));
    }

    #[test]
    fn the_definition_printer_covers_every_variant() {
        use view_model::field::{ElementId, Fraction};
        use view_model::icon::IconName;
        use view_model::node::Layout;

        let action = Action::open(view_model::action::SessionId::new("e1"));
        let nodes = vec![
            ViewNode::Column(Layout {
                gap: Some(Space::Sm),
                align: Align::Center,
                padding: None,
                children: vec![ViewNode::Divider],
                ..Layout::default()
            }),
            ViewNode::Row(Layout {
                gap: None,
                align: Align::Start,
                padding: Some(Space::Xs),
                children: Vec::new(),
                ..Layout::default()
            }),
            ViewNode::Container {
                padding: Some(Space::Xs),
                tone: SurfaceTone::Raised,
                border: true,
                child: Box::new(ViewNode::Spacer { grow: true }),
                size: Default::default(),
                align_x: None,
                align_y: None,
                max_width: None,
                radius: Default::default(),
            },
            ViewNode::Scrollable {
                id: Some(ElementId::new("scroll").expect("id")),
                direction: ScrollDirection::Horizontal,
                child: Box::new(ViewNode::Divider),
                size: Default::default(),
            },
            ViewNode::Text {
                value: "x".to_owned(),
                size: TextSize::Lg,
                tone: Tone::Muted,
                weight: Weight::Bold,
                wrap: false,
                sizing: Default::default(),
            },
            ViewNode::Icon {
                name: IconName::Folder,
                tone: Tone::Accent,
                size: TextSize::Sm,
            },
            ViewNode::Badge {
                label: "b".to_owned(),
                tone: Tone::Warning,
            },
            ViewNode::Progress {
                value: Fraction::from_f64(0.4).expect("value"),
                tone: Tone::Success,
            },
            ViewNode::Button {
                label: Some("b".to_owned()),
                icon: Some(IconName::Folder),
                style: ButtonStyle::Primary,
                on_press: Some(action.clone()),
                size: Default::default(),
            },
            ViewNode::Input {
                id: ElementId::new("input").expect("id"),
                value: "v".to_owned(),
                placeholder: Some("p".to_owned()),
                on_change: Some(action.clone()),
                on_submit: None,
            },
            ViewNode::Toggle {
                id: ElementId::new("toggle").expect("id"),
                label: "t".to_owned(),
                value: true,
                on_toggle: Some(action.clone()),
            },
            ViewNode::Select {
                id: ElementId::new("select").expect("id"),
                options: vec![SelectOption {
                    value: "a".to_owned(),
                    label: "A".to_owned(),
                }],
                value: Some("a".to_owned()),
                on_select: Some(action.clone()),
            },
            ViewNode::Table(TableSpec {
                columns: TableSpec::default_columns(),
                sort: Some(SortSpec {
                    by: FieldRef::Name,
                    dir: SortDir::Desc,
                }),
                groups: Some(vec![Group {
                    id: "g".to_owned(),
                    title: "G".to_owned(),
                    ids: vec![view_model::action::SessionId::new("e1")],
                }]),
                folders_first: false,
                ..TableSpec::default()
            }),
            ViewNode::Tree(TableSpec {
                columns: TableSpec::default_columns(),
                sort: None,
                groups: Some(Vec::new()),
                folders_first: true,
                ..TableSpec::default()
            }),
            ViewNode::Grid(GridSpec {
                title: FieldRef::Name,
                subtitle: Some(FieldRef::Size),
                badges: None,
                tile: TileSize::Lg,
                sort: None,
                groups: None,
                group_by: None,
                summary: Vec::new(),
                folders_first: true,
            }),
        ];

        for node in nodes {
            let converted = crate::convert::convert(&definition(&node)).expect("round trip");
            assert_eq!(converted.node, node);
            assert!(converted.warnings.is_empty(), "{node:?}");
        }
    }
}
