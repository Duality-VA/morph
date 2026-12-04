//! Table, tree and grid templates: pure rules, cached state and the Iced renderer.

use std::time::Instant;

use view_model::action::{Action, SessionId};
use view_model::field::FieldRef;
use view_model::format::FixedOffset;
use view_model::node::ViewNode;
use view_model::palette::Palette;
use view_model::selection::Selection;
use view_model::template::{
    CardsSpec, ColumnSpec, FolderCell, GridSpec, Group, GroupBy, SortSpec, SummaryItem,
    ThumbBucket, TileSize,
};
use view_model::tokens::{Density, FontScale, row_height_px};

use crate::assets::Assets;
use crate::frame::keymap::{KeyChord, Mods};
use crate::frame::message::FrameMessage;
use crate::frame::state::FocusRegion;
use crate::view_area::analysis::RenderNote;

pub mod band;
pub mod cards;
pub mod display;
pub mod geometry;
pub mod group_by;
pub mod icons;
pub mod kind;
pub mod preview;
pub mod rules;
pub mod sort;
pub mod state;
pub mod store;
pub mod summary;
pub mod thumbs;
pub mod typeahead;
pub mod widget;

pub use state::TemplateState;
pub use store::{EntryStore, FixtureStore, StoreEntry};
pub use widget::render;

/// The widget id of a template's internal scrollable.
///
/// It is outside the `morph.view.` namespace plugin ids map into, so no plugin can
/// name or scroll it (Requirement 18.7).
pub const TEMPLATE_SCROLL_ID: &str = "morph.template-body";

/// The kind of a template node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TemplateKind {
    /// A table.
    Table,
    /// A tree.
    Tree,
    /// A grid.
    Grid,
    /// A cards template.
    Cards,
}

impl TemplateKind {
    /// Whether the kind draws tiles in a grid.
    pub fn is_tiles(self) -> bool {
        matches!(self, Self::Grid | Self::Cards)
    }
}

/// The configuration borrowed from one Template_Node for a render or a state update.
#[derive(Debug, Clone, Copy)]
pub struct TemplateConfig<'a> {
    /// The template kind.
    pub kind: TemplateKind,
    /// The table or tree columns.
    pub columns: &'a [ColumnSpec],
    /// The grid specification.
    pub grid: Option<&'a GridSpec>,
    /// The cards specification.
    pub cards: Option<&'a CardsSpec>,
    /// The initial sort.
    pub sort: Option<&'a SortSpec>,
    /// The optional groups.
    pub groups: Option<&'a [Group]>,
    /// The host-built grouping.
    pub group_by: Option<&'a GroupBy>,
    /// The summary items.
    pub summary: &'a [SummaryItem],
    /// Whether folders sort first.
    pub folders_first: bool,
    /// The render time in epoch milliseconds.
    pub now_ms: i64,
    /// Whether a scrape is still filling fields.
    pub scraping: bool,
}

impl Default for TemplateConfig<'_> {
    fn default() -> Self {
        Self {
            kind: TemplateKind::Table,
            columns: &[],
            grid: None,
            cards: None,
            sort: None,
            groups: None,
            group_by: None,
            summary: &[],
            folders_first: false,
            now_ms: 0,
            scraping: false,
        }
    }
}

impl TemplateConfig<'_> {
    /// The grid's or cards' tile size, or `None` for a table or tree.
    pub fn tile_size(&self) -> Option<TileSize> {
        match (self.grid, self.cards) {
            (Some(grid), _) => Some(grid.tile),
            (_, Some(cards)) => Some(cards.tile),
            _ => None,
        }
    }
}

/// An owned copy of a Template_Node's configuration, cached in [`TemplateState`].
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateSpec {
    /// The template kind.
    pub kind: TemplateKind,
    /// The table or tree columns.
    pub columns: Vec<ColumnSpec>,
    /// The grid specification.
    pub grid: Option<GridSpec>,
    /// The cards specification.
    pub cards: Option<CardsSpec>,
    /// The node's declared sort, for the 6.9 rule.
    pub sort: Option<SortSpec>,
    /// The optional groups.
    pub groups: Option<Vec<Group>>,
    /// The host-built grouping.
    pub group_by: Option<GroupBy>,
    /// The summary items.
    pub summary: Vec<SummaryItem>,
    /// Whether folders sort first.
    pub folders_first: bool,
    /// The render time in epoch milliseconds.
    pub now_ms: i64,
    /// Whether a scrape is still filling fields.
    pub scraping: bool,
}

impl TemplateSpec {
    /// Clones a borrowed configuration.
    pub fn from_config(config: &TemplateConfig<'_>) -> Self {
        Self {
            kind: config.kind,
            columns: config.columns.to_vec(),
            grid: config.grid.cloned(),
            cards: config.cards.cloned(),
            sort: config.sort.cloned(),
            groups: config.groups.map(|groups| groups.to_vec()),
            group_by: config.group_by.cloned(),
            summary: config.summary.to_vec(),
            folders_first: config.folders_first,
            now_ms: config.now_ms,
            scraping: config.scraping,
        }
    }

    /// Records the render time and scrape state a rebuild uses.
    pub fn set_now(&mut self, now_ms: i64, scraping: bool) {
        self.now_ms = now_ms;
        self.scraping = scraping;
    }

    /// Whether any visible column resolves `field`.
    pub fn field_is_visible(&self, field: &FieldRef) -> bool {
        if self.kind.is_tiles() {
            return true;
        }
        self.columns
            .iter()
            .any(|column| column.visible && &column.field == field)
    }

    /// Whether the template shows a folder's recursive size.
    pub fn reads_folder_size(&self) -> bool {
        self.columns.iter().any(|column| {
            column.visible
                && matches!(column.field, FieldRef::Size)
                && column.folders == FolderCell::Size
        })
    }

    /// Whether the template reads `child_count` anywhere.
    pub fn reads_child_count(&self) -> bool {
        fn is_count(field: &FieldRef) -> bool {
            matches!(field, FieldRef::ChildCount)
        }
        let rules = |rules: &[view_model::rules::CellRule]| {
            rules
                .iter()
                .any(|rule| rule.test.field.as_ref().is_some_and(is_count))
        };
        let columns = self.columns.iter().any(|column| {
            is_count(&column.field)
                || column.folders == FolderCell::Count
                || rules(&column.rules)
                || column
                    .computed
                    .as_ref()
                    .is_some_and(|computed| is_count(&computed.from))
        });
        let sort = self.sort.as_ref().is_some_and(|sort| is_count(&sort.by));
        let grid = self.grid.as_ref().is_some_and(|grid| {
            is_count(&grid.title)
                || grid.subtitle.as_ref().is_some_and(is_count)
                || grid.badges.as_ref().is_some_and(is_count)
                || grid.group_by.as_ref().is_some_and(|by| is_count(&by.field))
        });
        let cards = self.cards.as_ref().is_some_and(|cards| {
            is_count(&cards.title)
                || cards.subtitle.as_ref().is_some_and(is_count)
                || cards.fields.iter().any(|field| is_count(&field.field))
                || cards
                    .badge
                    .as_ref()
                    .is_some_and(|badge| is_count(&badge.field))
                || cards
                    .group_by
                    .as_ref()
                    .is_some_and(|by| is_count(&by.field))
        });
        columns || sort || grid || cards
    }

    /// The grid's or cards' tile size, or `None` for a table or tree.
    pub fn tile_size(&self) -> Option<TileSize> {
        match (&self.grid, &self.cards) {
            (Some(grid), _) => Some(grid.tile),
            (_, Some(cards)) => Some(cards.tile),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use view_model::template::ColumnAlign;

    fn column(field: FieldRef) -> ColumnSpec {
        ColumnSpec {
            field,
            label: None,
            width: std::num::NonZeroU16::new(2).expect("two"),
            align: ColumnAlign::Start,
            ..ColumnSpec::default()
        }
    }

    #[test]
    fn template_spec_from_config_copies_every_field() {
        let columns = vec![column(FieldRef::Name)];
        let grid = GridSpec {
            title: FieldRef::Name,
            subtitle: Some(FieldRef::Size),
            badges: None,
            tile: TileSize::Lg,
            sort: None,
            groups: None,
            folders_first: false,
            ..GridSpec::default()
        };
        let sort = SortSpec {
            by: FieldRef::Name,
            dir: view_model::template::SortDir::Desc,
        };
        let groups = vec![Group {
            id: "g".to_owned(),
            title: "Pinned".to_owned(),
            ids: vec![SessionId::new("a")],
        }];
        let config = TemplateConfig {
            kind: TemplateKind::Grid,
            columns: &columns,
            grid: Some(&grid),
            cards: None,
            sort: Some(&sort),
            groups: Some(&groups),
            folders_first: false,
            group_by: None,
            summary: &[],
            now_ms: 0,
            scraping: false,
        };

        let spec = TemplateSpec::from_config(&config);
        assert_eq!(spec.kind, TemplateKind::Grid);
        assert_eq!(spec.columns, columns);
        assert_eq!(spec.grid.as_ref(), Some(&grid));
        assert_eq!(spec.sort.as_ref(), Some(&sort));
        assert_eq!(spec.groups.as_deref(), Some(groups.as_slice()));
        assert!(!spec.folders_first);
        assert_eq!(spec.tile_size(), Some(TileSize::Lg));

        let table = TemplateSpec {
            kind: TemplateKind::Table,
            columns: columns.clone(),
            grid: None,
            cards: None,
            sort: None,
            groups: None,
            group_by: None,
            summary: Vec::new(),
            folders_first: true,
            now_ms: 0,
            scraping: false,
        };
        assert_eq!(table.tile_size(), None);
    }

    #[test]
    fn template_metrics_use_the_row_height_and_the_tile_size() {
        for (density, row_height) in [(Density::Compact, 24), (Density::Comfortable, 32)] {
            let plain = TemplateMetrics::new(density, None);
            assert_eq!(plain.density, density);
            assert_eq!(plain.row_height, row_height);
            assert_eq!(plain.tile_size, None);
            assert_eq!(plain.tile_px, None);

            for tile in [TileSize::Sm, TileSize::Md, TileSize::Lg, TileSize::Xl] {
                let metrics = TemplateMetrics::new(density, Some(tile));
                assert_eq!(metrics.tile_size, Some(tile));
                assert_eq!(metrics.tile_px, Some(band::tile_px(tile, density)));
            }
        }
    }

    #[test]
    fn the_template_scroll_id_is_outside_the_plugin_namespace_and_the_frame_ids() {
        assert!(!TEMPLATE_SCROLL_ID.starts_with("morph.view."));
        for frame_id in [
            crate::frame::ui::FILTER_ID,
            crate::frame::ui::PATH_EDITOR_ID,
            crate::frame::ui::NO_FOCUS_ID,
            crate::frame::ui::CANCEL_OPERATION_ID,
            crate::frame::overlay_ui::DIALOG_NAME_ID,
        ] {
            assert_ne!(TEMPLATE_SCROLL_ID, frame_id);
        }
    }
}

/// The frame-derived measurements a Band rebuild needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplateMetrics {
    /// The row density.
    pub density: Density,
    /// The grid's tile size, or `None` for a table or tree.
    pub tile_size: Option<TileSize>,
    /// The row height in logical pixels.
    pub row_height: u32,
    /// The tile width and height, when this is a grid.
    pub tile_px: Option<(u32, u32)>,
    /// The interface's font scale as a percentage, for text measurement.
    pub font_scale: u16,
}

impl TemplateMetrics {
    /// Builds the metrics a configuration needs: grid tiles from the tile
    /// table, and cards from the card size of their content.
    pub fn for_config(density: Density, config: &TemplateConfig<'_>) -> Self {
        let mut metrics = Self::new(density, config.tile_size());
        if let Some(size) = cards::size_of(config, density) {
            metrics.tile_px = Some(size);
        }
        metrics
    }

    /// Builds the metrics for a density and an optional tile size.
    pub fn new(density: Density, tile_size: Option<TileSize>) -> Self {
        Self {
            density,
            tile_size,
            row_height: u32::from(row_height_px(density)),
            tile_px: tile_size.map(|size| band::tile_px(size, density)),
            font_scale: 100,
        }
    }
}

/// What a pointer press inside a template hit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowHit {
    /// An Entry_Row or a grid tile.
    Entry(SessionId),
    /// A Group_Header; the Selection stays unchanged.
    GroupHeader,
    /// Empty space; the Selection is cleared.
    Void,
}

/// A scroll-offset report from the scrollable.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewportReport {
    /// The epoch the widget was built with.
    pub epoch: u64,
    /// The absolute vertical offset.
    pub y: f32,
    /// The body width.
    pub width: f32,
    /// The viewport height.
    pub height: f32,
}

/// A message from the template widgets.
#[derive(Debug, Clone, PartialEq)]
pub enum TemplateMessage {
    /// Any pointer press inside the template, the scrollbar included.
    PointerDown,
    /// A press on a row, a tile, a Group_Header or empty space.
    Press {
        /// What the press hit.
        row: RowHit,
        /// The modifiers at the press.
        mods: Mods,
        /// Whether this was the second click of a double-click.
        double: bool,
    },
    /// A drag rectangle now touches these entries, in Display_Order.
    Marquee {
        /// The entries inside the rectangle.
        ids: Vec<SessionId>,
        /// Whether Ctrl was held when the drag began, so the rectangle adds
        /// to the old selection instead of replacing it.
        additive: bool,
    },
    /// The drag rectangle was released.
    MarqueeEnded,
    /// A right-click landed at this window position. A `ContextPress`
    /// follows when it hit the body.
    ContextAt {
        /// Window x.
        x: f32,
        /// Window y.
        y: f32,
    },
    /// What a right-click in the body hit.
    ContextPress(RowHit),
    /// What a middle-click in the body hit.
    MiddlePress(RowHit),
    /// A column header was clicked.
    HeaderClicked(FieldRef),
    /// A column divider was pressed; the index is the column before it.
    ColumnResizeStarted(usize),
    /// The pointer moved to this x while a divider was dragged.
    ColumnResizeMoved(f32),
    /// The divider drag ended, so the widths can be stored.
    ColumnResizeEnded,
    /// A tree chevron was toggled.
    ChevronToggled(SessionId),
    /// A key was pressed.
    Key {
        /// The logical chord.
        chord: KeyChord,
        /// Whether this is an auto-repeat.
        repeat: bool,
        /// The press instant, for type-ahead.
        now: Instant,
    },
    /// A printable character was typed for type-ahead.
    Char {
        /// The character.
        c: char,
        /// The press instant.
        now: Instant,
    },
    /// The scrollable reported its offset and size.
    Viewport(ViewportReport),
    /// A Row_Button_Column button was pressed.
    ///
    /// The message names the column and the row only; the Shell builds the
    /// action from the Definition, never from this message (Requirement 49.11).
    RowButton {
        /// The column's index in the Definition's `columns`.
        column: usize,
        /// The pressed row's entry.
        entry: SessionId,
    },
}

/// What a template asks the Application to do.
#[derive(Debug, Clone, PartialEq)]
pub enum TemplateOutput {
    /// Apply this complete Selection.
    Selection(Selection),
    /// Route this action.
    Action(Action),
    /// Ask the Application to list the folder.
    Expand(SessionId),
    /// Tell the Application the folder collapsed.
    Collapse(SessionId),
    /// Apply a frame message.
    Frame(FrameMessage),
    /// File a diagnostic note.
    Note(RenderNote),
}

/// The decoded thumbnails the Shell holds for the open Location.
///
/// `view-host` makes no filesystem call and decodes nothing (Requirement 34.3):
/// it only draws a handle the Shell built.
pub trait ThumbLookup {
    /// The decoded thumbnail, or `None` while it is queued, failed or refused.
    fn get(&self, id: &SessionId, bucket: ThumbBucket) -> Option<&iced::widget::image::Handle>;

    /// The loaded SVG, when the entry is one.
    fn get_svg(&self, _id: &SessionId, _bucket: ThumbBucket) -> Option<&iced::widget::svg::Handle> {
        None
    }

    /// Whether `id` resolves in the open session; `false` draws an empty box.
    fn known(&self, id: &SessionId) -> bool;
}

/// An empty lookup for tests and code paths that draw no thumbnails.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoThumbs;

impl ThumbLookup for NoThumbs {
    fn get(&self, _id: &SessionId, _bucket: ThumbBucket) -> Option<&iced::widget::image::Handle> {
        None
    }

    fn known(&self, _id: &SessionId) -> bool {
        false
    }
}

/// The shared empty lookup, usable as a `&'static` context field.
pub const NO_THUMBS: NoThumbs = NoThumbs;

/// The render context shared by a template and its widgets.
#[derive(Clone, Copy)]
pub struct RenderCtx<'a> {
    /// The embedded assets.
    pub assets: &'a Assets,
    /// The resolved palette.
    pub palette: Palette,
    /// The frame density.
    pub density: Density,
    /// The frame font scale.
    pub scale: FontScale,
    /// The zone used for date cells.
    pub zone: FixedOffset,
    /// The focused frame region.
    pub focus: FocusRegion,
    /// Whether a dialog captures input.
    pub captures_input: bool,
    /// The render time in epoch milliseconds.
    pub now_ms: i64,
    /// Whether a scrape is still filling fields.
    pub scraping: bool,
    /// The decoded thumbnails the Shell holds.
    pub thumbs: &'a dyn ThumbLookup,
    /// The application label of each Role, for Open_With tooltips
    /// (Requirement 49.4).
    pub roles: &'a dyn RoleLookup,
}

/// The label of each resolved Role.
pub trait RoleLookup {
    /// The application's display name, or `None` when the Role has none.
    fn label(&self, role: view_model::action::Role) -> Option<&str>;
}

/// An empty [`RoleLookup`] for tests and non-app callers.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoRoles;

impl RoleLookup for NoRoles {
    fn label(&self, _role: view_model::action::Role) -> Option<&str> {
        None
    }
}

/// The per-entry icons a Definition carries.
pub fn template_icons(node: &ViewNode) -> &[(SessionId, view_model::icon::ViewIcon)] {
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        match node {
            ViewNode::Table(spec) | ViewNode::Tree(spec) => return &spec.icons,
            ViewNode::Column(layout) | ViewNode::Row(layout) => {
                for child in layout.children.iter().rev() {
                    stack.push(child);
                }
            }
            ViewNode::Container { child, .. } | ViewNode::Scrollable { child, .. } => {
                stack.push(child);
            }
            _ => {}
        }
    }
    &[]
}

/// Borrows the configuration of a Template_Node.
pub fn config_from(node: &ViewNode) -> Option<TemplateConfig<'_>> {
    match node {
        ViewNode::Table(spec) => Some(TemplateConfig {
            kind: TemplateKind::Table,
            columns: &spec.columns,
            grid: None,
            cards: None,
            sort: spec.sort.as_ref(),
            groups: spec.groups.as_deref(),
            group_by: spec.group_by.as_ref(),
            summary: &spec.summary,
            folders_first: spec.folders_first,
            now_ms: 0,
            scraping: false,
        }),
        ViewNode::Tree(spec) => Some(TemplateConfig {
            kind: TemplateKind::Tree,
            columns: &spec.columns,
            grid: None,
            cards: None,
            sort: spec.sort.as_ref(),
            groups: spec.groups.as_deref(),
            group_by: spec.group_by.as_ref(),
            summary: &spec.summary,
            folders_first: spec.folders_first,
            now_ms: 0,
            scraping: false,
        }),
        ViewNode::Grid(spec) => Some(TemplateConfig {
            kind: TemplateKind::Grid,
            columns: &[],
            grid: Some(spec),
            cards: None,
            sort: spec.sort.as_ref(),
            groups: spec.groups.as_deref(),
            group_by: spec.group_by.as_ref(),
            summary: &spec.summary,
            folders_first: spec.folders_first,
            now_ms: 0,
            scraping: false,
        }),
        ViewNode::Cards(spec) => Some(TemplateConfig {
            kind: TemplateKind::Cards,
            columns: &[],
            grid: None,
            cards: Some(spec),
            sort: spec.sort.as_ref(),
            groups: spec.groups.as_deref(),
            group_by: spec.group_by.as_ref(),
            summary: &spec.summary,
            folders_first: spec.folders_first,
            now_ms: 0,
            scraping: false,
        }),
        _ => None,
    }
}

/// Finds the first Template_Node in depth-first order.
pub fn first_template(definition: &ViewNode) -> Option<TemplateConfig<'_>> {
    let mut stack = vec![definition];
    while let Some(node) = stack.pop() {
        if let Some(config) = config_from(node) {
            return Some(config);
        }

        match node {
            ViewNode::Column(layout) | ViewNode::Row(layout) => {
                for child in layout.children.iter().rev() {
                    stack.push(child);
                }
            }
            ViewNode::Container { child, .. } | ViewNode::Scrollable { child, .. } => {
                stack.push(child);
            }
            _ => {}
        }
    }
    None
}
