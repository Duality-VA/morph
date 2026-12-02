//! The pure Definition_Analysis: ids, paths, substitutions and limits.

use std::collections::{HashMap, HashSet};

use iced::widget::Id as WidgetId;
use view_model::field::ElementId;
use view_model::layout::{Length, Sizing};
use view_model::node::{Align, ScrollDirection, ViewNode};

/// The most nodes a Definition may have.
pub const MAX_NODES: usize = 5_000;

/// The deepest a Definition may be, counting the root as level 1.
pub const MAX_DEPTH: usize = 32;

/// The result of analysing one Definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Analysis {
    /// The Definition's generation.
    pub generation: u64,
    /// One entry per node, indexed by depth-first pre-order index.
    pub nodes: Vec<NodeInfo>,
    /// The id owners only.
    pub ids: HashMap<ElementId, IdEntry>,
    /// Notes about substitutions and duplicated ids.
    pub notes: Vec<RenderNote>,
    /// Whether the root is a scrollable or a template node.
    pub root_scrolls: bool,
    /// The pre-order index of the first Template_Node, when one exists.
    pub template: Option<u32>,
}

/// What the renderer needs to know about one node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeInfo {
    /// `morph.view.<id>` for an id owner, `None` otherwise.
    pub widget_id: Option<WidgetId>,
    /// Whether this node owns an input, toggle or select id.
    pub draft: bool,
    /// The substitution the renderer must apply, if any.
    pub substitution: Option<Substitution>,
    /// The layout props the renderer must draw differently than requested.
    pub layout: Vec<Substitution>,
    /// The parent's main axis.
    pub axis: Axis,
    /// The owner id, when this node owns one.
    pub id: Option<ElementId>,
}

/// One id owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdEntry {
    /// The child indices from the root to the node.
    pub path: Box<[u16]>,
    /// The kind of widget that owns the id.
    pub kind: IdKind,
    /// The node's pre-order index.
    pub node: u32,
}

/// The kind of widget that owns an id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IdKind {
    /// A text input.
    Input,
    /// A toggle.
    Toggle,
    /// A select.
    Select,
    /// A scrollable.
    Scrollable,
}

/// The main axis a node is laid out along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Axis {
    /// A row's main axis.
    Row,
    /// A column's main axis.
    Column,
    /// Neither a row nor a column.
    Free,
}

/// A property combination the host could not draw exactly as requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Substitution {
    /// A button with neither a label nor an icon is drawn with an empty label.
    EmptyButton,
    /// A select whose value matches no option is drawn with nothing chosen.
    UnknownSelectValue,
    /// A growing spacer on a scrollable's scroll axis is drawn at zero size on
    /// that axis; the payload is the scroll axis.
    SpacerOnScrollAxis(Axis),
    /// Wrapped text inside a horizontal scrollable is drawn on one line.
    WrapInHorizontalScroll,
    /// A template inside a vertical scrollable is drawn at a fixed height.
    TemplateInVerticalScroll,
    /// A template inside a horizontal scrollable is drawn at a fixed width.
    TemplateInHorizontalScroll,
    /// A second or later Template_Node is drawn as a placeholder.
    LaterTemplate,
    /// `align_y` on a column whose height has no spare space is drawn as start.
    AlignYInShrinkingColumn,
    /// `align_x` on a row whose width has no spare space is drawn as start.
    AlignXInShrinkingRow,
    /// A `fill` or portion width inside a horizontal scrollable is drawn as
    /// `shrink`.
    FillInHorizontalScroll,
    /// A `fill` or portion height inside a vertical scrollable is drawn as
    /// `shrink`.
    FillInVerticalScroll,
    /// A portion whose parent does not share that axis is drawn as `fill`; the
    /// payload is the axis of the portion (`Row` for a width, `Column` for a
    /// height).
    PortionOffAxis(Axis),
    /// `max_width` on a row or column inside a horizontal scrollable is ignored.
    MaxWidthInHorizontalScroll,
}

/// One note about a Definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderNote {
    /// What kind of note this is.
    pub kind: RenderNoteKind,
    /// The sentence the application files in the plugin's diagnostics.
    pub message: String,
}

/// The kind of a render note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RenderNoteKind {
    /// A property combination was drawn differently.
    Substitution,
    /// An id appears more than once.
    DuplicateId,
    /// The content was clipped.
    Overflow,
    /// The Definition exceeds a limit.
    Limit,
    /// A node this host version cannot draw.
    Unsupported,
}

/// A limit a Definition breached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LimitBreach {
    /// More nodes than [`MAX_NODES`]; the value is the count that passed the limit.
    Nodes(usize),
    /// Deeper than [`MAX_DEPTH`]; the value is the depth that passed the limit.
    Depth(usize),
}

impl LimitBreach {
    /// The diagnostic sentence for the breach.
    ///
    /// The sentence names the limit but not the tree's size: the walk stops at
    /// the first node past the limit, so the full size is unknown.
    pub fn message(self) -> String {
        match self {
            Self::Nodes(_) => format!(
                "The view has more than {MAX_NODES} nodes and was not drawn; split it or use a template"
            ),
            Self::Depth(_) => {
                format!("The view is deeper than {MAX_DEPTH} levels and was not drawn; flatten it")
            }
        }
    }
}

/// The children of a node, in Definition order.
pub(crate) fn children(node: &ViewNode) -> &[ViewNode] {
    match node {
        ViewNode::Column(layout) | ViewNode::Row(layout) => &layout.children,
        ViewNode::Container { child, .. } | ViewNode::Scrollable { child, .. } => {
            std::slice::from_ref(child)
        }
        _ => &[],
    }
}

/// The main axis a node's children are laid out along.
fn child_axis(node: &ViewNode) -> Axis {
    match node {
        ViewNode::Row(_) => Axis::Row,
        ViewNode::Column(_) => Axis::Column,
        _ => Axis::Free,
    }
}

/// Whether `axis` is the scroll axis of `direction`.
fn matches_scroll_axis(axis: Axis, direction: ScrollDirection) -> bool {
    matches!(
        (axis, direction),
        (Axis::Row, ScrollDirection::Horizontal)
            | (Axis::Column, ScrollDirection::Vertical)
            | (Axis::Free, _)
    )
}

fn id_of(node: &ViewNode) -> Option<(&ElementId, IdKind)> {
    match node {
        ViewNode::Input { id, .. } => Some((id, IdKind::Input)),
        ViewNode::Toggle { id, .. } => Some((id, IdKind::Toggle)),
        ViewNode::Select { id, .. } => Some((id, IdKind::Select)),
        ViewNode::Scrollable { id, .. } => id.as_ref().map(|id| (id, IdKind::Scrollable)),
        _ => None,
    }
}

fn is_template(node: &ViewNode) -> bool {
    matches!(
        node,
        ViewNode::Table(_) | ViewNode::Tree(_) | ViewNode::Grid(_) | ViewNode::Cards(_)
    )
}

/// The length axis a scroll direction scrolls along.
fn scroll_axis(direction: ScrollDirection) -> Axis {
    match direction {
        ScrollDirection::Horizontal => Axis::Row,
        ScrollDirection::Vertical => Axis::Column,
    }
}

/// Whether this host version knows how to draw the node.
///
/// `ViewNode` is non-exhaustive: a variant added by a later `view-model` is
/// drawn as the renderer's fallback box, and the analysis files one note per
/// such node.
fn is_supported(node: &ViewNode) -> bool {
    matches!(
        node,
        ViewNode::Column(_)
            | ViewNode::Row(_)
            | ViewNode::Container { .. }
            | ViewNode::Scrollable { .. }
            | ViewNode::Spacer { .. }
            | ViewNode::Divider
            | ViewNode::Text { .. }
            | ViewNode::Icon { .. }
            | ViewNode::Badge { .. }
            | ViewNode::Progress { .. }
            | ViewNode::Button { .. }
            | ViewNode::Input { .. }
            | ViewNode::Toggle { .. }
            | ViewNode::Select { .. }
            | ViewNode::Table(_)
            | ViewNode::Tree(_)
            | ViewNode::Grid(_)
            | ViewNode::Cards(_)
            | ViewNode::Image(_)
    )
}

fn substitution_of(
    node: &ViewNode,
    axis: Axis,
    scroll_directions: &[ScrollDirection],
) -> Option<Substitution> {
    match node {
        ViewNode::Button {
            label: None,
            icon: None,
            ..
        } => Some(Substitution::EmptyButton),
        ViewNode::Select {
            value: Some(value),
            options,
            ..
        } if !options.iter().any(|option| &option.value == value) => {
            Some(Substitution::UnknownSelectValue)
        }
        ViewNode::Spacer { grow: true }
            if scroll_directions
                .iter()
                .any(|direction| matches_scroll_axis(axis, *direction)) =>
        {
            let zeroed = scroll_directions
                .iter()
                .copied()
                .find(|direction| matches_scroll_axis(axis, *direction))
                .map_or(Axis::Column, scroll_axis);
            Some(Substitution::SpacerOnScrollAxis(zeroed))
        }
        ViewNode::Text { wrap: true, .. }
            if scroll_directions.contains(&ScrollDirection::Horizontal) =>
        {
            Some(Substitution::WrapInHorizontalScroll)
        }
        _ => None,
    }
}

fn substitution_message(path: &str, substitution: Substitution) -> String {
    match substitution {
        Substitution::EmptyButton => format!(
            "{path}: a button with neither a label nor an icon is drawn with an empty label"
        ),
        Substitution::UnknownSelectValue => {
            format!("{path}: the select value matches no option, so nothing is chosen")
        }
        Substitution::SpacerOnScrollAxis(_) => {
            format!(
                "{path}: a growing spacer on a scrollable's scroll axis is drawn at zero size on that axis"
            )
        }
        Substitution::WrapInHorizontalScroll => {
            format!("{path}: wrapped text inside a horizontal scrollable is drawn on one line")
        }
        Substitution::TemplateInVerticalScroll => {
            format!("{path}: a template inside a vertical scrollable is drawn at a fixed height")
        }
        Substitution::TemplateInHorizontalScroll => {
            format!("{path}: a template inside a horizontal scrollable is drawn at a fixed width")
        }
        Substitution::LaterTemplate => {
            format!("{path}: only the first template is drawn; later templates show a placeholder")
        }
        Substitution::AlignYInShrinkingColumn => format!(
            "{path}: align_y needs spare height, and this column's height is not fill, so it is drawn at the start"
        ),
        Substitution::AlignXInShrinkingRow => format!(
            "{path}: align_x needs spare width, and this row's width is not fill, so it is drawn at the start"
        ),
        Substitution::FillInHorizontalScroll => format!(
            "{path}: a fill or portion width inside a horizontal scrollable is drawn as shrink"
        ),
        Substitution::FillInVerticalScroll => format!(
            "{path}: a fill or portion height inside a vertical scrollable is drawn as shrink"
        ),
        Substitution::PortionOffAxis(Axis::Row) => format!(
            "{path}: a portion width only shares space inside a row, so it is drawn as fill"
        ),
        Substitution::PortionOffAxis(_) => format!(
            "{path}: a portion height only shares space inside a column, so it is drawn as fill"
        ),
        Substitution::MaxWidthInHorizontalScroll => format!(
            "{path}: max_width inside a horizontal scrollable has no width to refer to and is ignored"
        ),
    }
}

/// The layout props a node carries, when it has any.
struct LayoutProps {
    size: Sizing,
    align_x: Option<Align>,
    align_y: Option<Align>,
    max_width: Option<view_model::layout::MaxWidth>,
    is_column: bool,
    is_row: bool,
}

fn layout_props(node: &ViewNode) -> Option<LayoutProps> {
    let of = |layout: &view_model::node::Layout, is_column, is_row| LayoutProps {
        size: layout.size,
        align_x: layout.align_x,
        align_y: layout.align_y,
        max_width: layout.max_width,
        is_column,
        is_row,
    };
    match node {
        ViewNode::Column(layout) => Some(of(layout, true, false)),
        ViewNode::Row(layout) => Some(of(layout, false, true)),
        ViewNode::Container {
            size,
            align_x,
            align_y,
            max_width,
            ..
        } => Some(LayoutProps {
            size: *size,
            align_x: *align_x,
            align_y: *align_y,
            max_width: *max_width,
            is_column: false,
            is_row: false,
        }),
        ViewNode::Scrollable { size, .. } | ViewNode::Button { size, .. } => Some(LayoutProps {
            size: *size,
            align_x: None,
            align_y: None,
            max_width: None,
            is_column: false,
            is_row: false,
        }),
        ViewNode::Image(image) => Some(LayoutProps {
            size: image.sizing,
            align_x: None,
            align_y: None,
            max_width: None,
            is_column: false,
            is_row: false,
        }),
        ViewNode::Text { sizing, .. } => Some(LayoutProps {
            size: *sizing,
            align_x: None,
            align_y: None,
            max_width: None,
            is_column: false,
            is_row: false,
        }),
        _ => None,
    }
}

/// Whether a length takes spare space.
fn takes_space(length: Length) -> bool {
    matches!(length, Length::Fill | Length::Portion(_))
}

/// The layout props of one node the host cannot draw as requested
/// (Requirement 26.6). Each entry is filed once per Definition.
pub(crate) fn layout_substitutions(
    node: &ViewNode,
    parent: Axis,
    scroll_directions: &[ScrollDirection],
) -> Vec<Substitution> {
    let Some(props) = layout_props(node) else {
        return Vec::new();
    };
    let horizontal = scroll_directions.contains(&ScrollDirection::Horizontal);
    let vertical = scroll_directions.contains(&ScrollDirection::Vertical);
    let spread = |align: Option<Align>| matches!(align, Some(Align::Center | Align::End));
    let mut found = Vec::new();

    if props.is_column && spread(props.align_y) && !takes_space(props.size.height) {
        found.push(Substitution::AlignYInShrinkingColumn);
    }
    if props.is_row && spread(props.align_x) && !takes_space(props.size.width) {
        found.push(Substitution::AlignXInShrinkingRow);
    }

    let width_shrunk = takes_space(props.size.width) && horizontal;
    let height_shrunk = takes_space(props.size.height) && vertical;
    if width_shrunk {
        found.push(Substitution::FillInHorizontalScroll);
    }
    if height_shrunk {
        found.push(Substitution::FillInVerticalScroll);
    }
    if matches!(props.size.width, Length::Portion(_)) && !width_shrunk && parent != Axis::Row {
        found.push(Substitution::PortionOffAxis(Axis::Row));
    }
    if matches!(props.size.height, Length::Portion(_)) && !height_shrunk && parent != Axis::Column {
        found.push(Substitution::PortionOffAxis(Axis::Column));
    }
    if (props.is_column || props.is_row) && props.max_width.is_some() && horizontal {
        found.push(Substitution::MaxWidthInHorizontalScroll);
    }
    found
}

fn format_path(path: &[u16]) -> String {
    let mut text = String::from("root");
    for index in path {
        text.push('/');
        text.push_str(&index.to_string());
    }
    text
}

/// Analyses a Definition in one pre-order walk without recursion.
///
/// The first occurrence of an Element_Id owns it; later occurrences are drawn
/// without an id and without a draft, and produce one note each. The walk stops
/// as soon as the node or depth limit is passed, so an arbitrarily deep tree
/// cannot overflow the stack.
pub fn analyze(definition: &ViewNode, generation: u64) -> Result<Analysis, LimitBreach> {
    struct Frame<'a> {
        node: &'a ViewNode,
        depth: usize,
        path: Vec<u16>,
        axis: Axis,
        scroll: Vec<ScrollDirection>,
    }

    let mut nodes = Vec::new();
    let mut ids = HashMap::new();
    let mut duplicates = HashSet::new();
    let mut substitutions = Vec::new();
    let mut unsupported = Vec::new();
    let mut first_template = None;
    let mut stack = vec![Frame {
        node: definition,
        depth: 1,
        path: Vec::new(),
        axis: Axis::Free,
        scroll: Vec::new(),
    }];

    while let Some(frame) = stack.pop() {
        let index = nodes.len();
        if index >= MAX_NODES {
            return Err(LimitBreach::Nodes(index + 1));
        }
        if frame.depth > MAX_DEPTH {
            return Err(LimitBreach::Depth(frame.depth));
        }

        let substitution = if is_template(frame.node) {
            if first_template.is_none() {
                first_template = Some(index as u32);
                match frame.scroll.last() {
                    Some(ScrollDirection::Vertical) => Some(Substitution::TemplateInVerticalScroll),
                    Some(ScrollDirection::Horizontal) => {
                        Some(Substitution::TemplateInHorizontalScroll)
                    }
                    None => None,
                }
            } else {
                Some(Substitution::LaterTemplate)
            }
        } else {
            substitution_of(frame.node, frame.axis, &frame.scroll)
        };
        if let Some(substitution) = substitution {
            substitutions.push((format_path(&frame.path), substitution));
        }
        let layout = layout_substitutions(frame.node, frame.axis, &frame.scroll);
        for fix in &layout {
            substitutions.push((format_path(&frame.path), *fix));
        }

        if !is_supported(frame.node) {
            unsupported.push(format_path(&frame.path));
        }

        let mut widget_id = None;
        let mut draft = false;
        let mut owner = None;
        if let Some((id, kind)) = id_of(frame.node) {
            if let std::collections::hash_map::Entry::Vacant(entry) = ids.entry(id.clone()) {
                widget_id = Some(WidgetId::from(format!("morph.view.{}", id.as_str())));
                draft = !matches!(kind, IdKind::Scrollable);
                owner = Some(id.clone());
                entry.insert(IdEntry {
                    path: frame.path.clone().into_boxed_slice(),
                    kind,
                    node: index as u32,
                });
            } else {
                duplicates.insert(id.clone());
            }
        }

        nodes.push(NodeInfo {
            widget_id,
            draft,
            substitution,
            layout,
            axis: frame.axis,
            id: owner,
        });

        let children = children(frame.node);
        let axis = child_axis(frame.node);
        let scroll = match frame.node {
            ViewNode::Scrollable { direction, .. } => {
                let mut directions = frame.scroll.clone();
                directions.push(*direction);
                directions
            }
            _ => frame.scroll.clone(),
        };

        for (position, child) in children.iter().enumerate().rev() {
            let mut path = frame.path.clone();
            path.push(position as u16);
            stack.push(Frame {
                node: child,
                depth: frame.depth + 1,
                path,
                axis,
                scroll: scroll.clone(),
            });
        }
    }

    let mut notes: Vec<RenderNote> = substitutions
        .into_iter()
        .map(|(path, substitution)| RenderNote {
            kind: RenderNoteKind::Substitution,
            message: substitution_message(&path, substitution),
        })
        .collect();

    for path in unsupported {
        notes.push(RenderNote {
            kind: RenderNoteKind::Unsupported,
            message: format!(
                "{path}: this primitive is not supported by this host version and is drawn as a box"
            ),
        });
    }

    let mut duplicated: Vec<_> = duplicates.into_iter().collect();
    duplicated.sort();
    for id in duplicated {
        notes.push(RenderNote {
            kind: RenderNoteKind::DuplicateId,
            message: format!(
                "the id \"{}\" appears more than once; only its first occurrence gets a widget id, and a draft when it is an input, toggle or select",
                id.as_str()
            ),
        });
    }

    Ok(Analysis {
        generation,
        nodes,
        ids,
        notes,
        root_scrolls: matches!(definition, ViewNode::Scrollable { .. }) || is_template(definition),
        template: first_template,
    })
}

/// The value of every id-owning node, indexed by pre-order index.
///
/// Only input, toggle and select nodes have a value for the drafts.
pub(crate) fn definition_values(
    definition: &ViewNode,
) -> Vec<Option<crate::view_area::drafts::DraftValue>> {
    use crate::view_area::drafts::DraftValue;

    let mut values = Vec::new();
    let mut stack = vec![definition];
    while let Some(node) = stack.pop() {
        let value = match node {
            ViewNode::Input { value, .. } => Some(DraftValue::Text(value.clone())),
            ViewNode::Toggle { value, .. } => Some(DraftValue::Bool(*value)),
            ViewNode::Select { value, .. } => value.clone().map(DraftValue::Choice),
            _ => None,
        };
        values.push(value);
        for child in children(node).iter().rev() {
            stack.push(child);
        }
    }

    values
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use view_model::action::{Action, ActionKey, ActionValue};
    use view_model::field::ElementId;
    use view_model::layout::{Length, Sizing};
    use view_model::node::{Align, Layout};
    use view_model::tokens::{TextSize, Tone, Weight};

    fn id(name: &str) -> ElementId {
        ElementId::new(name).expect("valid id")
    }

    fn text(value: &str) -> ViewNode {
        ViewNode::Text {
            value: value.to_owned(),
            size: TextSize::Md,
            tone: Tone::Default,
            weight: Weight::Regular,
            wrap: false,
            sizing: Default::default(),
        }
    }

    fn column(children: Vec<ViewNode>) -> ViewNode {
        ViewNode::Column(Layout {
            gap: None,
            align: Align::Start,
            padding: None,
            children,
            ..Layout::default()
        })
    }

    fn button() -> ViewNode {
        ViewNode::Button {
            label: Some("Go".to_owned()),
            icon: None,
            style: view_model::node::ButtonStyle::Primary,
            on_press: Some(
                Action::new(BTreeMap::from([(
                    ActionKey::Name("type".to_owned()),
                    ActionValue::String("go".to_owned()),
                )]))
                .expect("valid action"),
            ),
            size: Default::default(),
        }
    }

    fn input(name: &str) -> ViewNode {
        ViewNode::Input {
            id: id(name),
            value: String::new(),
            placeholder: None,
            on_change: None,
            on_submit: None,
        }
    }

    #[test]
    fn substitutions_are_recorded_in_pre_order() {
        let select = ViewNode::Select {
            id: id("s"),
            options: vec![view_model::node::SelectOption {
                value: "a".to_owned(),
                label: "A".to_owned(),
            }],
            value: Some("b".to_owned()),
            on_select: None,
        };
        let empty = ViewNode::Button {
            label: None,
            icon: None,
            style: view_model::node::ButtonStyle::Ghost,
            on_press: None,
            size: Default::default(),
        };
        let analysed = analyze(&column(vec![empty, select, text("x")]), 1).expect("within limits");

        assert_eq!(analysed.nodes.len(), 4);
        assert_eq!(
            analysed.nodes[1].substitution,
            Some(Substitution::EmptyButton)
        );
        assert_eq!(
            analysed.nodes[2].substitution,
            Some(Substitution::UnknownSelectValue)
        );
        assert_eq!(analysed.notes.len(), 2);
        assert_eq!(analysed.notes[0].kind, RenderNoteKind::Substitution);
        assert!(analysed.notes[0].message.contains("root/0"));
        assert!(analysed.notes[1].message.contains("root/1"));
    }

    #[test]
    fn spacer_and_wrap_substitutions_follow_scroll_directions() {
        let vertical = ViewNode::Scrollable {
            id: None,
            direction: ScrollDirection::Vertical,
            child: Box::new(column(vec![ViewNode::Spacer { grow: true }])),
            size: Default::default(),
        };
        let analysed = analyze(&vertical, 1).expect("within limits");
        assert_eq!(
            analysed.nodes[2].substitution,
            Some(Substitution::SpacerOnScrollAxis(Axis::Column))
        );

        // A spacer whose parent is neither a row nor a column zeroes only the
        // scroll axis; the other axis still grows.
        let horizontal = ViewNode::Scrollable {
            id: None,
            direction: ScrollDirection::Horizontal,
            child: Box::new(ViewNode::Spacer { grow: true }),
            size: Default::default(),
        };
        let analysed = analyze(&horizontal, 1).expect("within limits");
        assert_eq!(
            analysed.nodes[1].substitution,
            Some(Substitution::SpacerOnScrollAxis(Axis::Row))
        );

        let wrap = ViewNode::Scrollable {
            id: None,
            direction: ScrollDirection::Horizontal,
            child: Box::new(column(vec![ViewNode::Text {
                value: "x".to_owned(),
                size: TextSize::Md,
                tone: Tone::Default,
                weight: Weight::Regular,
                wrap: true,
                sizing: Default::default(),
            }])),
            size: Default::default(),
        };
        let analysed = analyze(&wrap, 1).expect("within limits");
        assert_eq!(
            analysed.nodes[2].substitution,
            Some(Substitution::WrapInHorizontalScroll)
        );
        assert_eq!(analysed.nodes[1].substitution, None);
    }

    #[test]
    fn duplicate_ids_have_one_owner_and_one_note() {
        let tree = column(vec![input("search"), input("search"), input("other")]);
        let analysed = analyze(&tree, 1).expect("within limits");

        assert_eq!(analysed.ids.len(), 2);
        assert!(analysed.ids.contains_key(&id("search")));
        assert!(analysed.ids.contains_key(&id("other")));

        assert!(analysed.nodes[1].widget_id.is_some());
        assert!(analysed.nodes[1].draft);
        assert!(analysed.nodes[2].widget_id.is_none());
        assert!(!analysed.nodes[2].draft);

        let duplicates: Vec<_> = analysed
            .notes
            .iter()
            .filter(|note| note.kind == RenderNoteKind::DuplicateId)
            .collect();
        assert_eq!(duplicates.len(), 1);
        assert!(duplicates[0].message.contains("search"));
    }

    #[test]
    fn the_first_template_is_recorded_and_later_ones_get_a_note() {
        let table = || {
            ViewNode::Table(view_model::template::TableSpec {
                columns: Vec::new(),
                sort: None,
                groups: None,
                folders_first: false,
                ..view_model::template::TableSpec::default()
            })
        };
        let definition = column(vec![table(), table()]);
        let analysed = analyze(&definition, 1).expect("within limits");

        assert_eq!(analysed.template, Some(1));
        assert_eq!(analysed.nodes[1].substitution, None);
        assert_eq!(
            analysed.nodes[2].substitution,
            Some(Substitution::LaterTemplate)
        );

        let notes: Vec<_> = analysed
            .notes
            .iter()
            .filter(|note| note.kind == RenderNoteKind::Substitution)
            .collect();
        assert_eq!(notes.len(), 1);
        assert!(
            notes[0]
                .message
                .contains("only the first template is drawn; later templates show a placeholder")
        );
    }

    #[test]
    fn a_template_inside_a_scrollable_is_recorded_as_a_substitution() {
        let table = || {
            ViewNode::Table(view_model::template::TableSpec {
                columns: Vec::new(),
                sort: None,
                groups: None,
                folders_first: false,
                ..view_model::template::TableSpec::default()
            })
        };

        let vertical = ViewNode::Scrollable {
            id: None,
            direction: ScrollDirection::Vertical,
            child: Box::new(table()),
            size: Default::default(),
        };
        let analysed = analyze(&vertical, 1).expect("within limits");
        assert_eq!(analysed.template, Some(1));
        assert_eq!(
            analysed.nodes[1].substitution,
            Some(Substitution::TemplateInVerticalScroll)
        );
        assert!(
            analysed
                .notes
                .iter()
                .any(|note| note.message.contains("drawn at a fixed height"))
        );

        let horizontal = ViewNode::Scrollable {
            id: None,
            direction: ScrollDirection::Horizontal,
            child: Box::new(table()),
            size: Default::default(),
        };
        let analysed = analyze(&horizontal, 1).expect("within limits");
        assert_eq!(
            analysed.nodes[1].substitution,
            Some(Substitution::TemplateInHorizontalScroll)
        );
        assert!(
            analysed
                .notes
                .iter()
                .any(|note| note.message.contains("drawn at a fixed width"))
        );
    }

    #[test]
    fn root_scrolls_for_a_scrollable_or_template() {
        let scroll = ViewNode::Scrollable {
            id: None,
            direction: ScrollDirection::Vertical,
            child: Box::new(text("x")),
            size: Default::default(),
        };
        assert!(analyze(&scroll, 1).expect("ok").root_scrolls);

        let table = ViewNode::Table(view_model::template::TableSpec {
            columns: Vec::new(),
            sort: None,
            groups: None,
            folders_first: false,
            ..view_model::template::TableSpec::default()
        });
        assert!(analyze(&table, 1).expect("ok").root_scrolls);

        assert!(!analyze(&button(), 1).expect("ok").root_scrolls);
    }

    #[test]
    fn node_and_depth_limits() {
        let wide = column(vec![text("x"); MAX_NODES - 1]);
        assert!(analyze(&wide, 1).is_ok());
        let too_wide = column(vec![text("x"); MAX_NODES]);
        assert_eq!(
            analyze(&too_wide, 1),
            Err(LimitBreach::Nodes(MAX_NODES + 1))
        );

        let mut thirty_two = text("x");
        for _ in 1..MAX_DEPTH {
            thirty_two = column(vec![thirty_two]);
        }
        assert!(analyze(&thirty_two, 1).is_ok());

        let thirty_three = column(vec![thirty_two]);
        assert_eq!(analyze(&thirty_three, 1), Err(LimitBreach::Depth(33)));
    }

    #[test]
    fn limit_messages_name_the_limit_not_the_tree_size() {
        let nodes = LimitBreach::Nodes(5_001).message();
        assert_eq!(
            nodes,
            "The view has more than 5000 nodes and was not drawn; split it or use a template"
        );
        let depth = LimitBreach::Depth(33).message();
        assert_eq!(
            depth,
            "The view is deeper than 32 levels and was not drawn; flatten it"
        );
    }

    #[test]
    fn a_very_deep_chain_returns_depth_without_overflowing() {
        let mut chain = text("x");
        for _ in 0..100_000 {
            chain = column(vec![chain]);
        }
        let result = analyze(&chain, 1);
        // Dropping a 100,000-deep boxed tree would recurse; the test only needs
        // the analysis result.
        std::mem::forget(chain);
        assert_eq!(result, Err(LimitBreach::Depth(MAX_DEPTH + 1)));
    }

    #[test]
    fn paths_are_the_child_indices_from_the_root() {
        let nested = column(vec![text("a"), column(vec![text("b"), input("deep")])]);
        let analysed = analyze(&nested, 1).expect("within limits");
        let entry = analysed.ids.get(&id("deep")).expect("owner");
        assert_eq!(&*entry.path, &[1, 1]);
        assert_eq!(entry.kind, IdKind::Input);
        assert_eq!(entry.node, 4);
    }

    // Feature: view-primitives, Property 5: Analysis is deterministic and assigns ids once
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        #[test]
        fn analysis_is_deterministic_and_assigns_ids_once(
            names in proptest::collection::vec(0usize..4, 0..12),
            extras in proptest::collection::vec(0usize..3, 0..12),
            nesting in proptest::collection::vec(0usize..4, 0..8),
        ) {
            let expected_nodes = 1
                + names.len()
                + extras.len()
                + nesting.iter().map(|depth| 1 + depth).sum::<usize>();
            let mut children = Vec::new();
            for name in &names {
                children.push(input(&format!("id{name}")));
            }
            for extra in &extras {
                children.push(if *extra == 0 { text("x") } else { button() });
            }
            // Extra nodes sit at random depths, so the walk also covers
            // nesting, not one flat column.
            for depth in &nesting {
                let mut node = text("nested");
                for _ in 0..*depth {
                    node = column(vec![node]);
                }
                children.push(node);
            }
            let tree = column(children);
            let first = analyze(&tree, 7).expect("within limits");
            let second = analyze(&tree, 7).expect("within limits");
            proptest::prop_assert_eq!(&first, &second);
            proptest::prop_assert_eq!(first.nodes.len(), expected_nodes);
            // Every id has exactly one owning node.
            for (id, entry) in &first.ids {
                let owners = first
                    .nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, info)| info.id.as_ref() == Some(id))
                    .count();
                proptest::prop_assert_eq!(owners, 1);
                proptest::prop_assert!(first.nodes[entry.node as usize].widget_id.is_some());
            }
        }
    }

    // Feature: view-primitives, Property 6: Limits are enforced without recursion
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        #[test]
        fn limits_are_enforced_without_recursion(nodes in 0usize..40, depth in 0usize..40) {
            let mut tree = text("x");
            for _ in 0..depth {
                tree = column(vec![tree]);
            }
            tree = column(vec![tree; nodes.max(1)]);
            match analyze(&tree, 1) {
                Ok(analysis) => {
                    proptest::prop_assert!(analysis.nodes.len() <= MAX_NODES);
                }
                Err(LimitBreach::Depth(d)) => proptest::prop_assert!(d > MAX_DEPTH),
                Err(LimitBreach::Nodes(n)) => proptest::prop_assert!(n > MAX_NODES),
            }
        }
    }

    // ---- Layout substitutions (Requirement 26.6) ----

    fn sized(width: Length, height: Length) -> Sizing {
        Sizing { width, height }
    }

    fn portion(share: u8) -> Length {
        Length::Portion(std::num::NonZeroU8::new(share).expect("a share"))
    }

    fn layout_node(layout: Layout, row: bool) -> ViewNode {
        if row {
            ViewNode::Row(layout)
        } else {
            ViewNode::Column(layout)
        }
    }

    fn notes_of(definition: &ViewNode) -> Vec<String> {
        analyze(definition, 1)
            .expect("analyzed")
            .notes
            .into_iter()
            .map(|note| note.message)
            .collect()
    }

    fn layout_fixes_of(definition: &ViewNode, node: usize) -> Vec<Substitution> {
        analyze(definition, 1).expect("analyzed").nodes[node]
            .layout
            .clone()
    }

    fn scrolled(direction: ScrollDirection, child: ViewNode) -> ViewNode {
        ViewNode::Scrollable {
            id: None,
            direction,
            child: Box::new(child),
            size: Sizing::default(),
        }
    }

    #[test]
    fn main_axis_alignment_needs_spare_space() {
        let shrinking = Layout {
            align_y: Some(Align::Center),
            ..Layout::default()
        };
        assert_eq!(
            layout_fixes_of(&layout_node(shrinking.clone(), false), 0),
            vec![Substitution::AlignYInShrinkingColumn]
        );
        let filling = Layout {
            size: sized(Length::Shrink, Length::Fill),
            ..shrinking
        };
        assert!(layout_fixes_of(&layout_node(filling, false), 0).is_empty());

        let row = Layout {
            align_x: Some(Align::End),
            ..Layout::default()
        };
        assert_eq!(
            layout_fixes_of(&layout_node(row.clone(), true), 0),
            vec![Substitution::AlignXInShrinkingRow]
        );
        let wide = Layout {
            size: sized(Length::Fill, Length::Shrink),
            ..row
        };
        assert!(layout_fixes_of(&layout_node(wide, true), 0).is_empty());

        // `start` is the default and never needs space.
        let start = Layout {
            align_y: Some(Align::Start),
            ..Layout::default()
        };
        assert!(layout_fixes_of(&layout_node(start, false), 0).is_empty());
    }

    #[test]
    fn fill_inside_a_scrollable_on_its_axis_is_shrunk() {
        let wide = ViewNode::Text {
            value: "x".to_owned(),
            size: TextSize::Md,
            tone: Tone::Default,
            weight: Weight::Regular,
            wrap: false,
            sizing: sized(Length::Fill, Length::Shrink),
        };
        let horizontal = scrolled(ScrollDirection::Horizontal, wide.clone());
        assert_eq!(
            layout_fixes_of(&horizontal, 1),
            vec![Substitution::FillInHorizontalScroll]
        );
        // A width `fill` inside a vertical scrollable is fine.
        let vertical = scrolled(ScrollDirection::Vertical, wide);
        assert!(layout_fixes_of(&vertical, 1).is_empty());

        let tall = ViewNode::Button {
            label: Some("Go".to_owned()),
            icon: None,
            style: view_model::node::ButtonStyle::Primary,
            on_press: None,
            size: sized(Length::Shrink, portion(3)),
        };
        let vertical = scrolled(ScrollDirection::Vertical, tall);
        let fixes = layout_fixes_of(&vertical, 1);
        assert_eq!(fixes, vec![Substitution::FillInVerticalScroll]);
        assert!(
            notes_of(&vertical)
                .iter()
                .any(|note| note.contains("shrink"))
        );
    }

    #[test]
    fn a_portion_needs_a_parent_that_shares_that_axis() {
        let in_column = column(vec![ViewNode::Row(Layout {
            size: sized(portion(2), portion(1)),
            ..Layout::default()
        })]);
        // The row's width portion has no row parent; its height portion has a
        // column parent.
        assert_eq!(
            layout_fixes_of(&in_column, 1),
            vec![Substitution::PortionOffAxis(Axis::Row)]
        );

        let in_row = ViewNode::Row(Layout {
            children: vec![ViewNode::Column(Layout {
                size: sized(portion(2), portion(1)),
                ..Layout::default()
            })],
            ..Layout::default()
        });
        assert_eq!(
            layout_fixes_of(&in_row, 1),
            vec![Substitution::PortionOffAxis(Axis::Column)]
        );

        let in_row_width = ViewNode::Row(Layout {
            children: vec![ViewNode::Column(Layout {
                size: sized(portion(2), Length::Shrink),
                ..Layout::default()
            })],
            ..Layout::default()
        });
        assert!(layout_fixes_of(&in_row_width, 1).is_empty());
    }

    #[test]
    fn max_width_has_no_reference_inside_a_horizontal_scrollable() {
        let capped = ViewNode::Row(Layout {
            max_width: Some(view_model::layout::MaxWidth::Md),
            ..Layout::default()
        });
        let horizontal = scrolled(ScrollDirection::Horizontal, capped.clone());
        assert_eq!(
            layout_fixes_of(&horizontal, 1),
            vec![Substitution::MaxWidthInHorizontalScroll]
        );
        let vertical = scrolled(ScrollDirection::Vertical, capped);
        assert!(layout_fixes_of(&vertical, 1).is_empty());
    }

    #[test]
    fn each_layout_substitution_is_filed_once_per_node() {
        let both = ViewNode::Column(Layout {
            align_y: Some(Align::End),
            max_width: Some(view_model::layout::MaxWidth::Sm),
            size: sized(Length::Fill, Length::Shrink),
            ..Layout::default()
        });
        let definition = scrolled(ScrollDirection::Horizontal, both);
        let notes = notes_of(&definition);
        assert_eq!(
            notes.len(),
            3,
            "align_y, the fill width and the max width: {notes:?}"
        );
        assert!(notes.iter().all(|note| note.starts_with("root/0")));
    }

    #[test]
    fn a_definition_without_layout_props_gets_no_layout_notes() {
        let plain = column(vec![text("a"), text("b"), button()]);
        let analysis = analyze(&plain, 1).expect("analyzed");
        assert!(analysis.nodes.iter().all(|node| node.layout.is_empty()));
        assert!(analysis.notes.is_empty());
    }

    // Feature: plugin-mode, Property 19: Layout props never panic and map within bounds
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(256))]

        /// A substitution is filed exactly for the combinations of the
        /// design's table, checked against a plain restatement of it.
        #[test]
        fn substitutions_match_the_table(
            width in 0_u8..14,
            height in 0_u8..14,
            align_y in 0_u8..4,
            max_width in proptest::prelude::any::<bool>(),
            is_row in proptest::prelude::any::<bool>(),
            parent in 0_u8..3,
            horizontal in proptest::prelude::any::<bool>(),
            vertical in proptest::prelude::any::<bool>(),
        ) {
            let length = |value: u8| match value {
                0 => Length::Shrink,
                1 => Length::Fill,
                share => portion(share - 1),
            };
            let align = |value: u8| match value {
                1 => Some(Align::Start),
                2 => Some(Align::Center),
                3 => Some(Align::End),
                _ => None,
            };
            let layout = Layout {
                size: sized(length(width), length(height)),
                align_x: align(align_y),
                align_y: align(align_y),
                max_width: max_width.then_some(view_model::layout::MaxWidth::Lg),
                ..Layout::default()
            };
            let parent_axis = match parent {
                0 => Axis::Row,
                1 => Axis::Column,
                _ => Axis::Free,
            };
            let mut directions = Vec::new();
            if horizontal {
                directions.push(ScrollDirection::Horizontal);
            }
            if vertical {
                directions.push(ScrollDirection::Vertical);
            }
            let found = layout_substitutions(&layout_node(layout.clone(), is_row), parent_axis, &directions);

            let fills = |value: u8| value >= 1;
            let spread = matches!(align(align_y), Some(Align::Center | Align::End));
            let mut expected = Vec::new();
            if !is_row && spread && !fills(height) {
                expected.push(Substitution::AlignYInShrinkingColumn);
            }
            if is_row && spread && !fills(width) {
                expected.push(Substitution::AlignXInShrinkingRow);
            }
            let width_shrunk = fills(width) && horizontal;
            let height_shrunk = fills(height) && vertical;
            if width_shrunk {
                expected.push(Substitution::FillInHorizontalScroll);
            }
            if height_shrunk {
                expected.push(Substitution::FillInVerticalScroll);
            }
            if width >= 2 && !width_shrunk && parent_axis != Axis::Row {
                expected.push(Substitution::PortionOffAxis(Axis::Row));
            }
            if height >= 2 && !height_shrunk && parent_axis != Axis::Column {
                expected.push(Substitution::PortionOffAxis(Axis::Column));
            }
            if max_width && horizontal {
                expected.push(Substitution::MaxWidthInHorizontalScroll);
            }
            proptest::prop_assert_eq!(found, expected);
        }
    }
}
