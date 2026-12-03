//! Per-View_Instance template state and the gesture dispatcher.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use view_model::action::{Action, SessionId};
use view_model::field::FieldRef;
use view_model::icon::ViewIcon;
use view_model::selection::{self, Gesture, SelectMode, Selection};
use view_model::template::{ColumnSpec, SortDir, SortSpec, TileSize};

use crate::frame::keymap::{KeyChord, KeyName, Mods};
use crate::frame::message::FrameMessage;
use crate::frame::state::FocusRegion;
use crate::template::band::{BandLayout, scroll_into_view};
use crate::template::display::{self, Chevron, DisplayOrder, MAX_DEPTH, Row};
use crate::template::geometry::{Move, grid_columns, move_target, page_count, parent_of};
use crate::template::store::EntryStore;
use crate::template::typeahead::{self, TypeAhead};
use crate::template::{
    TemplateConfig, TemplateKind, TemplateMessage, TemplateMetrics, TemplateOutput, TemplateSpec,
};
use crate::view_area::analysis::{RenderNote, RenderNoteKind};

/// The identity of a Render_Note for the once-per-Definition rule.
pub(crate) type NoteKey = (RenderNoteKind, String);

/// The next template-instance token.
fn next_token() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The state kept per View_Instance.
#[derive(Debug, Clone)]
pub struct TemplateState {
    pub(crate) config: TemplateSpec,
    metrics: TemplateMetrics,
    pub(crate) sort: SortSpec,
    plugin_sort: Option<SortSpec>,
    offset: f32,
    viewport: f32,
    width: f32,
    columns: usize,
    scroll_epoch: u64,
    pub(crate) expanded: BTreeSet<SessionId>,
    type_ahead: TypeAhead,
    display: DisplayOrder,
    bands: BandLayout,
    built_from: u64,
    emitted_notes: HashSet<NoteKey>,
    /// The ids a drag selection adds to, from its first move until release:
    /// the old selection when Ctrl is held, otherwise nothing.
    marquee_base: Option<BTreeSet<SessionId>>,
    /// Where the last right-click landed, in window coordinates.
    context_at: (u16, u16),
    /// The widest content of each column, in pixels.
    natural: Vec<f32>,
    /// Column widths the person dragged, keyed by field.
    overrides: BTreeMap<String, u16>,
    /// The column whose divider is being dragged, by display index.
    resizing: Option<usize>,
    /// Identifies this template instance, so the widget knows to re-report
    /// its viewport when the state is recreated.
    token: u64,
    /// Plugin-provided icons, by entry.
    icons: Vec<(SessionId, ViewIcon)>,
}

impl TemplateState {
    /// The plugin-provided icons for the current Definition.
    pub fn icons(&self) -> &[(SessionId, ViewIcon)] {
        &self.icons
    }

    /// Replaces the plugin-provided icons.
    pub fn set_icons(&mut self, icons: Vec<(SessionId, ViewIcon)>) {
        self.icons = icons;
    }

    /// The frame message that opens the right-click menu where it landed.
    fn context_menu(&self, on_entry: bool) -> TemplateOutput {
        TemplateOutput::Frame(FrameMessage::OpenContextMenu(
            crate::frame::state::ContextMenu {
                x: self.context_at.0,
                y: self.context_at.1,
                on_entry,
                new_open: false,
                pending: None,
            },
        ))
    }
}
impl TemplateState {
    /// Creates the state for a View_Instance's first Template_Node.
    pub fn create(
        node: &TemplateConfig<'_>,
        store: &EntryStore,
        metrics: TemplateMetrics,
    ) -> (Self, Vec<RenderNote>) {
        let config = TemplateSpec::from_config(node);
        let sort = node.sort.cloned().unwrap_or(SortSpec {
            by: FieldRef::Name,
            dir: SortDir::Asc,
        });
        let mut state = Self {
            config,
            metrics,
            sort,
            plugin_sort: node.sort.cloned(),
            offset: 0.0,
            viewport: 0.0,
            width: 0.0,
            columns: 1,
            scroll_epoch: 0,
            expanded: BTreeSet::new(),
            type_ahead: TypeAhead::default(),
            display: DisplayOrder::default(),
            bands: BandLayout::default(),
            built_from: 0,
            emitted_notes: HashSet::new(),
            marquee_base: None,
            context_at: (0, 0),
            natural: Vec::new(),
            overrides: BTreeMap::new(),
            resizing: None,
            token: next_token(),
            icons: Vec::new(),
        };
        state.rebuild(store);
        state.built_from = store.revision();
        let notes = state.display.notes.clone();
        for note in &notes {
            state
                .emitted_notes
                .insert((note.kind, note.message.clone()));
        }
        (state, notes)
    }

    /// Carries the state into a new Definition of the same View_Instance.
    pub fn keep(
        &mut self,
        node: &TemplateConfig<'_>,
        store: &EntryStore,
        selection: &Selection,
        metrics: TemplateMetrics,
    ) -> Vec<TemplateOutput> {
        if self.config.kind != node.kind {
            let epoch = self.scroll_epoch + 1;
            let (mut fresh, notes) = Self::create(node, store, metrics);
            fresh.scroll_epoch = epoch;
            let mut outputs: Vec<TemplateOutput> =
                notes.into_iter().map(TemplateOutput::Note).collect();
            push_pruned_selection(&mut outputs, selection, &fresh.display.entry_ids);
            *self = fresh;
            return outputs;
        }

        let new_sort = node.sort.cloned();
        if new_sort != self.plugin_sort {
            self.sort = new_sort.clone().unwrap_or(SortSpec {
                by: FieldRef::Name,
                dir: SortDir::Asc,
            });
        }
        self.plugin_sort = new_sort;
        self.config = TemplateSpec::from_config(node);
        if !self.config.field_is_visible(&self.sort.by) {
            self.sort = self.plugin_sort.clone().unwrap_or(SortSpec {
                by: FieldRef::Name,
                dir: SortDir::Asc,
            });
        }
        self.metrics = metrics;
        self.emitted_notes.clear();
        self.rebuild(store);
        self.built_from = store.revision();
        self.cleanup_expanded(store);
        self.clamp_offset();
        self.scroll_epoch = self.scroll_epoch.wrapping_add(1);

        let mut outputs = self.new_notes();
        push_pruned_selection(&mut outputs, selection, &self.display.entry_ids);
        outputs
    }

    /// Ends a View_Instance's state.
    pub fn discard(self) {}

    /// Records the render time and scrape state the next rebuild uses.
    pub fn set_now(&mut self, now_ms: i64, scraping: bool) {
        self.config.set_now(now_ms, scraping);
    }

    /// Whether the active template reads `child_count`.
    pub fn reads_child_count(&self) -> bool {
        self.config.reads_child_count()
    }

    /// Whether the active template shows a folder's recursive size.
    pub fn reads_folder_size(&self) -> bool {
        self.config.reads_folder_size()
    }

    /// The entries of the visible bands, in Display_Order (Requirement 23.3).
    pub fn visible_entry_ids(&self) -> Vec<SessionId> {
        use crate::template::band::Band;

        let range = crate::template::band::visible_range(self.offset, self.viewport, &self.bands);
        let mut ids = Vec::new();
        for index in range {
            match self.bands.band(index) {
                Some(Band::Row { row }) => {
                    if let Some(Row::Entry { id, .. }) = self.display.rows.get(row) {
                        ids.push(id.clone());
                    }
                }
                Some(Band::Tiles { first, len }) => {
                    let end = (first + len).min(self.display.entry_ids.len());
                    if first < end {
                        ids.extend(self.display.entry_ids[first..end].iter().cloned());
                    }
                }
                _ => {}
            }
        }
        ids
    }

    /// Rebuilds the Band layout after a density change.
    pub fn set_metrics(
        &mut self,
        metrics: TemplateMetrics,
        _selection: &Selection,
    ) -> Vec<TemplateOutput> {
        self.metrics = metrics;
        self.rebuild_bands();
        if self.clamp_offset() {
            self.scroll_epoch = self.scroll_epoch.wrapping_add(1);
        }
        Vec::new()
    }

    /// Rebuilds after an Entry_Store change.
    pub fn refresh(&mut self, store: &EntryStore, selection: &Selection) -> Vec<TemplateOutput> {
        if store.revision() == self.built_from {
            return Vec::new();
        }

        self.rebuild(store);
        self.built_from = store.revision();
        self.cleanup_expanded(store);
        let clamp_moved = self.clamp_offset();
        if clamp_moved {
            self.scroll_epoch = self.scroll_epoch.wrapping_add(1);
        }

        let mut outputs = self.new_notes();
        push_pruned_selection(&mut outputs, selection, &self.display.entry_ids);
        outputs
    }

    /// Applies one message from the template widgets.
    pub fn update(
        &mut self,
        message: TemplateMessage,
        store: &EntryStore,
        selection: &Selection,
        captures_input: bool,
    ) -> Vec<TemplateOutput> {
        if let TemplateMessage::Viewport(report) = message {
            let old_columns = self.columns;
            self.width = report.width;
            self.viewport = report.height;
            if report.epoch == self.scroll_epoch {
                self.offset = report.y;
            }
            if self.config.kind.is_tiles() {
                if let Some((tile_width, _)) = self.metrics.tile_px {
                    self.columns = grid_columns(self.width, tile_width);
                }
                if self.columns != old_columns {
                    self.rebuild_bands();
                }
            }
            return Vec::new();
        }

        if captures_input {
            return Vec::new();
        }

        let mut outputs = Vec::new();
        match message {
            TemplateMessage::Viewport(_) => {}
            // The Shell answers a row button press, from the Definition.
            TemplateMessage::RowButton { .. } => {}
            TemplateMessage::Marquee { ids, additive } => {
                let base = self.marquee_base.get_or_insert_with(|| {
                    if additive {
                        selection.ids().clone()
                    } else {
                        BTreeSet::new()
                    }
                });
                let mut chosen = base.clone();
                chosen.extend(
                    ids.iter()
                        .filter(|id| self.display.entry_ids.contains(id))
                        .cloned(),
                );
                // The first entry the rectangle touches anchors a later
                // Shift+click; the last is where the keyboard continues.
                let next = Selection::from_parts(chosen, ids.first().cloned(), ids.last().cloned());
                if next != *selection {
                    outputs.push(TemplateOutput::Selection(next));
                }
            }
            TemplateMessage::MarqueeEnded => self.marquee_base = None,
            // Any right-click opens the empty-space menu; one that hit an
            // entry is upgraded by the `ContextPress` that follows.
            TemplateMessage::ContextAt { x, y } => {
                let clamp = |value: f32| value.clamp(0.0, f32::from(u16::MAX)) as u16;
                self.context_at = (clamp(x), clamp(y));
                outputs.push(TemplateOutput::Frame(FrameMessage::RegionPressed(
                    FocusRegion::ViewArea,
                )));
                outputs.push(self.context_menu(false));
            }
            // A right-click on any row opens the item menu (open, cut, copy,
            // paste, rename, delete) for that row, selecting it first when it
            // is not already selected. Only below the rows does the folder
            // menu that `ContextAt` opened (new folder, refresh) stay.
            TemplateMessage::ContextPress(row) => {
                if let crate::template::RowHit::Entry(id) = row
                    && self.display.entry_ids.contains(&id)
                {
                    if !selection.contains(&id) {
                        push_if_changed(
                            &mut outputs,
                            selection,
                            &self.display.entry_ids,
                            Gesture::Select {
                                id,
                                mode: SelectMode::Replace,
                            },
                        );
                    }
                    outputs.push(self.context_menu(true));
                }
            }
            // A middle-click on an entry opens it in a background tab; the
            // application keeps only folders.
            TemplateMessage::MiddlePress(row) => {
                if let crate::template::RowHit::Entry(id) = row
                    && self.display.entry_ids.contains(&id)
                {
                    outputs.push(TemplateOutput::Frame(FrameMessage::OpenEntryInNewTab(id)));
                }
            }
            TemplateMessage::PointerDown => {
                self.type_ahead.clear();
                outputs.push(TemplateOutput::Frame(FrameMessage::RegionPressed(
                    FocusRegion::ViewArea,
                )));
            }
            TemplateMessage::Press { row, mods, double } => match row {
                crate::template::RowHit::Entry(id) if self.display.entry_ids.contains(&id) => {
                    let gesture = if double {
                        Gesture::Select {
                            id: id.clone(),
                            mode: SelectMode::Replace,
                        }
                    } else {
                        Gesture::Select {
                            id: id.clone(),
                            mode: pointer_mode(mods),
                        }
                    };
                    push_if_changed(&mut outputs, selection, &self.display.entry_ids, gesture);
                    if double {
                        outputs.push(TemplateOutput::Action(Action::open(id)));
                    }
                }
                crate::template::RowHit::Void => {
                    push_if_changed(
                        &mut outputs,
                        selection,
                        &self.display.entry_ids,
                        Gesture::Clear,
                    );
                }
                _ => {}
            },
            TemplateMessage::HeaderClicked(field) => {
                self.set_or_reverse_sort(field);
                self.rebuild(store);
                outputs.extend(self.new_notes());
            }
            TemplateMessage::ColumnResizeStarted(index) => {
                self.resizing = Some(index);
            }
            TemplateMessage::ColumnResizeMoved(x) => {
                if let Some(index) = self.resizing
                    && let Some(key) = self
                        .display
                        .columns
                        .get(index)
                        .map(|column| column.field.to_string())
                {
                    let before: f32 = self
                        .column_widths(self.width)
                        .iter()
                        .take(index)
                        .sum();
                    let width = (x - before).clamp(60.0, 2_000.0) as u16;
                    self.overrides.insert(key, width);
                }
            }
            TemplateMessage::ColumnResizeEnded => {
                self.resizing = None;
            }
            TemplateMessage::ChevronToggled(id) => {
                if self.expanded.contains(&id) {
                    self.collapse(&id, selection, store, &mut outputs);
                } else if self.expandable(&id) {
                    self.expanded.insert(id.clone());
                    self.rebuild(store);
                    outputs.push(TemplateOutput::Expand(id));
                }
            }
            TemplateMessage::Key {
                chord,
                repeat,
                now: _,
            } => {
                let tree_arrow = self.config.kind == TemplateKind::Tree
                    && matches!(chord.key, KeyName::ArrowLeft | KeyName::ArrowRight);
                if is_movement(chord, self.config.kind) || tree_arrow {
                    self.type_ahead.clear();
                }
                if is_movement(chord, self.config.kind) {
                    if let Some(movement) = movement_from_key(chord) {
                        self.move_focus(movement, chord.mods, selection, &mut outputs);
                    }
                } else {
                    self.dispatch_other_key(chord, repeat, store, selection, &mut outputs);
                }
            }
            TemplateMessage::Char { c, now } => {
                if c == ' ' && !self.type_ahead.is_active(now) {
                    return outputs;
                }
                let buffer = self.type_ahead.push(c, now).to_owned();
                if let Some(id) =
                    typeahead::search(store, &self.display.entry_ids, selection.focus(), &buffer)
                {
                    let gesture = Gesture::Select {
                        id: id.clone(),
                        mode: SelectMode::Replace,
                    };
                    push_if_changed(&mut outputs, selection, &self.display.entry_ids, gesture);
                    self.scroll_to_entry(&id);
                }
            }
        }
        outputs
    }

    /// The Expanded_Set.
    pub fn expanded(&self) -> &BTreeSet<SessionId> {
        &self.expanded
    }

    /// The cached Display_Order.
    pub fn display(&self) -> &DisplayOrder {
        &self.display
    }

    /// The cached Band layout.
    pub fn bands(&self) -> &BandLayout {
        &self.bands
    }

    /// The scroll epoch and offset for the widget.
    pub fn scroll_request(&self) -> (u64, f32) {
        (self.scroll_epoch, self.offset)
    }

    /// The last reported viewport height.
    pub fn viewport(&self) -> f32 {
        self.viewport
    }

    /// This template instance's token.
    pub fn token(&self) -> u64 {
        self.token
    }

    /// The last reported body width.
    pub fn width(&self) -> f32 {
        self.width
    }

    /// The tile width and height in logical pixels, for a grid or cards.
    pub fn tile_px(&self) -> Option<(u32, u32)> {
        self.metrics.tile_px
    }

    /// The grid's or cards' tile size, or `None` for a table or tree.
    pub fn tile_size(&self) -> Option<TileSize> {
        self.config.tile_size()
    }

    /// The template's configuration, for the Shell's host-side work.
    pub fn spec(&self) -> &TemplateSpec {
        &self.config
    }

    /// Test-only construction with an already-owned configuration.
    #[cfg(test)]
    pub(crate) fn for_test(config: TemplateSpec, metrics: TemplateMetrics) -> Self {
        Self {
            config,
            metrics,
            sort: SortSpec {
                by: FieldRef::Name,
                dir: SortDir::Asc,
            },
            plugin_sort: None,
            offset: 0.0,
            viewport: 0.0,
            width: 0.0,
            columns: 1,
            scroll_epoch: 0,
            expanded: BTreeSet::new(),
            type_ahead: TypeAhead::default(),
            display: DisplayOrder::default(),
            bands: BandLayout::default(),
            built_from: 0,
            emitted_notes: HashSet::new(),
            marquee_base: None,
            context_at: (0, 0),
            natural: Vec::new(),
            overrides: BTreeMap::new(),
            resizing: None,
            token: next_token(),
            icons: Vec::new(),
        }
    }

    /// Replaces the dragged column widths, from the stored settings.
    pub fn set_column_widths(&mut self, widths: BTreeMap<String, u16>) {
        self.overrides = widths;
    }

    /// The dragged column widths, to store.
    pub fn column_widths_override(&self) -> &BTreeMap<String, u16> {
        &self.overrides
    }

    fn rebuild(&mut self, store: &EntryStore) {
        self.display = display::build(store, self);
        self.natural = natural_widths(
            store,
            &self.display.columns,
            &self.display.rows,
            self.metrics.font_scale,
        );
        self.rebuild_bands();
    }

    /// The pixel widths of the table's columns: content-sized, honouring any
    /// width the person dragged, and shrunk together only when they would not
    /// fit.
    pub(crate) fn column_widths(&self, available: f32) -> Vec<f32> {
        let mut widths: Vec<f32> = self
            .display
            .columns
            .iter()
            .enumerate()
            .map(|(index, column)| {
                self.overrides
                    .get(&column.field.to_string())
                    .map_or_else(
                        || self.natural.get(index).copied().unwrap_or(120.0),
                        |width| f32::from(*width),
                    )
            })
            .collect();
        let total: f32 = widths.iter().sum();
        if available.is_finite() && available > 0.0 && total > available {
            let scale = available / total;
            for width in &mut widths {
                *width = (*width * scale).floor();
            }
        }
        widths
    }

    fn rebuild_bands(&mut self) {
        match self.config.kind {
            TemplateKind::Table | TemplateKind::Tree => {
                self.bands = BandLayout::rows(&self.display, self.metrics.row_height);
            }
            TemplateKind::Grid | TemplateKind::Cards => {
                let (tile_width, tile_height) =
                    self.metrics.tile_px.unwrap_or((1, self.metrics.row_height));
                self.columns = grid_columns(self.width, tile_width);
                self.bands = BandLayout::grid(
                    &self.display,
                    self.columns,
                    self.metrics.row_height,
                    tile_height,
                );
            }
        }
    }

    fn cleanup_expanded(&mut self, store: &EntryStore) {
        self.expanded.retain(|id| store.contains(id));
    }

    fn clamp_offset(&mut self) -> bool {
        let max = (self.bands.content_height() as f32 - self.viewport).max(0.0);
        let clamped = self.offset.clamp(0.0, max);
        let moved = (clamped - self.offset).abs() > f32::EPSILON;
        self.offset = clamped;
        moved
    }

    fn new_notes(&mut self) -> Vec<TemplateOutput> {
        let mut outputs = Vec::new();
        for note in &self.display.notes {
            let key = (note.kind, note.message.clone());
            if self.emitted_notes.insert(key) {
                outputs.push(TemplateOutput::Note(note.clone()));
            }
        }
        outputs
    }

    fn set_or_reverse_sort(&mut self, field: FieldRef) {
        if self.sort.by == field {
            self.sort.dir = match self.sort.dir {
                SortDir::Asc => SortDir::Desc,
                SortDir::Desc => SortDir::Asc,
            };
        } else {
            self.sort = SortSpec {
                by: field,
                dir: SortDir::Asc,
            };
        }
    }

    fn move_focus(
        &mut self,
        movement: Move,
        mods: Mods,
        selection: &Selection,
        outputs: &mut Vec<TemplateOutput>,
    ) {
        let entry_count = self.display.entry_ids.len();
        let focus = selection
            .focus()
            .and_then(|focus| self.display.entry_ids.iter().position(|id| id == focus));
        let page = page_count(
            self.viewport,
            self.metrics
                .tile_px
                .map_or(self.metrics.row_height, |(_, height)| height),
        );
        let Some(target) = move_target(
            &self.bands,
            self.config.kind,
            entry_count,
            focus,
            movement,
            page,
        ) else {
            return;
        };
        let Some(id) = self.display.entry_ids.get(target).cloned() else {
            return;
        };
        let mode = keyboard_mode(mods);
        let gesture = Gesture::Select {
            id: id.clone(),
            mode,
        };
        push_if_changed(outputs, selection, &self.display.entry_ids, gesture);
        self.scroll_to_entry(&id);
    }

    fn scroll_to_entry(&mut self, id: &SessionId) {
        let Some(index) = self
            .display
            .entry_ids
            .iter()
            .position(|candidate| candidate == id)
        else {
            return;
        };
        let Some(band) = self.bands.band_of_entry(index) else {
            return;
        };
        if let Some(offset) = scroll_into_view(&self.bands, band, self.offset, self.viewport) {
            self.offset = offset;
            self.scroll_epoch = self.scroll_epoch.wrapping_add(1);
        }
    }

    fn dispatch_other_key(
        &mut self,
        chord: KeyChord,
        repeat: bool,
        store: &EntryStore,
        selection: &Selection,
        outputs: &mut Vec<TemplateOutput>,
    ) {
        match chord.key {
            KeyName::Enter if !repeat => {
                if let Some(focus) = selection.focus() {
                    outputs.push(TemplateOutput::Action(Action::open(focus.clone())));
                }
            }
            KeyName::Char(' ') if chord.mods.ctrl && !repeat => {
                push_if_changed(
                    outputs,
                    selection,
                    &self.display.entry_ids,
                    Gesture::ToggleFocus,
                );
            }
            KeyName::ArrowRight if self.config.kind == TemplateKind::Tree => {
                let Some(focus) = selection.focus() else {
                    return;
                };
                let Some(row) = self.row_of(focus) else {
                    return;
                };
                if self.expanded.contains(focus) {
                    self.move_to_first_child(focus, selection, outputs);
                } else if self.row_is_dir(row) && self.row_depth(row) < MAX_DEPTH {
                    self.expanded.insert(focus.clone());
                    self.rebuild(store);
                    outputs.push(TemplateOutput::Expand(focus.clone()));
                }
            }
            KeyName::ArrowLeft if self.config.kind == TemplateKind::Tree => {
                let Some(focus) = selection.focus() else {
                    return;
                };
                if self.expanded.contains(focus) {
                    self.collapse(focus, selection, store, outputs);
                } else if let Some(parent) = self
                    .display
                    .entry_ids
                    .iter()
                    .position(|id| id == focus)
                    .and_then(|index| parent_of(&self.display, index))
                    .and_then(|index| self.display.entry_ids.get(index).cloned())
                {
                    let gesture = Gesture::Select {
                        id: parent.clone(),
                        mode: SelectMode::Replace,
                    };
                    push_if_changed(outputs, selection, &self.display.entry_ids, gesture);
                    self.scroll_to_entry(&parent);
                }
            }
            _ => {}
        }
    }

    fn row_of(&self, id: &SessionId) -> Option<&Row> {
        self.display
            .rows
            .iter()
            .find(|row| matches!(row, Row::Entry { id: row_id, .. } if row_id == id))
    }

    fn row_is_dir(&self, row: &Row) -> bool {
        matches!(row, Row::Entry { chevron, .. } if !matches!(chevron, Chevron::None))
    }

    fn row_depth(&self, row: &Row) -> usize {
        match row {
            Row::Entry { depth, .. } => *depth as usize,
            Row::Group { .. } => 0,
        }
    }

    fn move_to_first_child(
        &mut self,
        parent: &SessionId,
        selection: &Selection,
        outputs: &mut Vec<TemplateOutput>,
    ) {
        let Some(parent_row) = self
            .display
            .rows
            .iter()
            .position(|row| matches!(row, Row::Entry { id, .. } if id == parent))
        else {
            return;
        };
        let Some(Row::Entry {
            depth: parent_depth,
            ..
        }) = self.display.rows.get(parent_row)
        else {
            return;
        };
        let Some(Row::Entry { id, depth, .. }) = self.display.rows.get(parent_row + 1) else {
            return;
        };
        if depth <= parent_depth {
            return;
        }
        let id = id.clone();
        push_if_changed(
            outputs,
            selection,
            &self.display.entry_ids,
            Gesture::Select {
                id: id.clone(),
                mode: SelectMode::Replace,
            },
        );
        self.scroll_to_entry(&id);
    }

    fn expandable(&self, id: &SessionId) -> bool {
        self.row_of(id)
            .is_some_and(|row| self.row_is_dir(row) && self.row_depth(row) < MAX_DEPTH)
    }

    fn collapse(
        &mut self,
        id: &SessionId,
        selection: &Selection,
        store: &EntryStore,
        outputs: &mut Vec<TemplateOutput>,
    ) {
        let hidden = self.hidden_descendants(id);
        self.expanded.remove(id);
        for hidden in &hidden {
            self.expanded.remove(hidden);
        }
        self.rebuild(store);

        let hidden_ids: HashSet<SessionId> = hidden.into_iter().collect();
        let ids = selection
            .ids()
            .iter()
            .filter(|id| !hidden_ids.contains(*id))
            .cloned()
            .collect::<Vec<_>>();
        let anchor = match selection.anchor() {
            Some(anchor) if hidden_ids.contains(anchor) => Some(id.clone()),
            Some(anchor) => Some(anchor.clone()),
            None => None,
        };
        let focus = match selection.focus() {
            Some(focus) if hidden_ids.contains(focus) => Some(id.clone()),
            Some(focus) => Some(focus.clone()),
            None => None,
        };
        let next = Selection::from_parts(ids, anchor, focus);
        let pruned = selection::prune(&next, &self.display.entry_ids);
        if pruned != *selection {
            outputs.push(TemplateOutput::Selection(pruned));
        }
        outputs.push(TemplateOutput::Collapse(id.clone()));
    }

    fn hidden_descendants(&self, id: &SessionId) -> Vec<SessionId> {
        let Some(start) = self
            .display
            .rows
            .iter()
            .position(|row| matches!(row, Row::Entry { id: row_id, .. } if row_id == id))
        else {
            return Vec::new();
        };
        let depth = self
            .display
            .rows
            .get(start)
            .map_or(0, |row| self.row_depth(row));
        let mut hidden = Vec::new();
        for row in self.display.rows.iter().skip(start + 1) {
            let Row::Entry { id, .. } = row else {
                continue;
            };
            if self.row_depth(row) <= depth {
                break;
            }
            hidden.push(id.clone());
        }
        hidden
    }
}

fn pointer_mode(mods: Mods) -> SelectMode {
    match (mods.shift, mods.ctrl) {
        (true, true) => SelectMode::AddRange,
        (true, false) => SelectMode::Range,
        (false, true) => SelectMode::Toggle,
        (false, false) => SelectMode::Replace,
    }
}

fn keyboard_mode(mods: Mods) -> SelectMode {
    if mods.shift {
        SelectMode::KeyRange
    } else if mods.ctrl {
        SelectMode::FocusOnly
    } else {
        SelectMode::Replace
    }
}

fn is_movement(chord: KeyChord, kind: TemplateKind) -> bool {
    match chord.key {
        KeyName::ArrowUp
        | KeyName::ArrowDown
        | KeyName::Home
        | KeyName::End
        | KeyName::PageUp
        | KeyName::PageDown => true,
        KeyName::ArrowLeft | KeyName::ArrowRight => kind.is_tiles(),
        _ => false,
    }
}

fn movement_from_key(chord: KeyChord) -> Option<Move> {
    match chord.key {
        KeyName::ArrowUp => Some(Move::Up),
        KeyName::ArrowDown => Some(Move::Down),
        KeyName::ArrowLeft => Some(Move::Left),
        KeyName::ArrowRight => Some(Move::Right),
        KeyName::Home => Some(Move::Home),
        KeyName::End => Some(Move::End),
        KeyName::PageUp => Some(Move::PageUp),
        KeyName::PageDown => Some(Move::PageDown),
        _ => None,
    }
}

fn push_if_changed(
    outputs: &mut Vec<TemplateOutput>,
    selection: &Selection,
    order: &[SessionId],
    gesture: Gesture,
) {
    let next = selection::apply(selection, order, gesture);
    if next != *selection {
        outputs.push(TemplateOutput::Selection(next));
    }
}

fn push_pruned_selection(
    outputs: &mut Vec<TemplateOutput>,
    selection: &Selection,
    order: &[SessionId],
) {
    let next = selection::prune(selection, order);
    if next != *selection {
        outputs.push(TemplateOutput::Selection(next));
    }
}

/// The widest content of each column, header included, in pixels.
fn natural_widths(
    store: &EntryStore,
    columns: &[ColumnSpec],
    rows: &[Row],
    font_scale: u16,
) -> Vec<f32> {
    let text_px = 12.0 * f32::from(font_scale) / 100.0;
    const CELL_PAD: f32 = 10.0;
    const COLUMN_GAP: f32 = 8.0;
    /// One unit of the plugin's `width` weight, in pixels.
    const COLUMN_UNIT_PX: f32 = 120.0;
    const MAX_SAMPLED_ROWS: usize = 500;
    let zone = view_model::format::FixedOffset::UTC;
    columns
        .iter()
        .map(|column| {
            let header = column
                .label
                .clone()
                .unwrap_or_else(|| crate::template::widget::field_label(&column.field));
            let mut widest = text_width(&header, text_px) + 16.0;
            if column.field == FieldRef::Name {
                widest += 24.0;
            }
            for row in rows.iter().take(MAX_SAMPLED_ROWS) {
                let Row::Entry { id, .. } = row else {
                    continue;
                };
                let Some(entry) = store.get(id) else {
                    continue;
                };
                let cell = crate::template::kind::cell(
                    entry,
                    column,
                    view_model::format::FormatTime {
                        zone: &zone,
                        now_ms: 0,
                    },
                );
                let width = match cell.content {
                    crate::template::kind::CellContent::Text(text) => text_width(&text, text_px),
                    crate::template::kind::CellContent::Badges(items) => {
                        text_width(&items.join(", "), text_px)
                    }
                    crate::template::kind::CellContent::Check => 14.0,
                    crate::template::kind::CellContent::Empty => 0.0,
                };
                widest = widest.max(width);
            }
            // The plugin's `width` is a proportional minimum, so Name (weight
            // 3 by default) stays wider than the detail columns; content may
            // still make a column wider than its weight asks for.
            let weighted = f32::from(column.width.get()) * COLUMN_UNIT_PX;
            (widest + 2.0 * CELL_PAD + COLUMN_GAP)
                .max(weighted)
                .max(60.0)
        })
        .collect()
}

/// `text`'s approximate width at `size` px, using the same average glyph ratio
/// the breadcrumbs use.
fn text_width(text: &str, size: f32) -> f32 {
    text.chars().count() as f32 * 0.58 * size
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU16;
    use std::time::Instant;

    use view_model::template::{ColumnSpec, GridSpec, Group, TableSpec, TileSize};
    use view_model::tokens::Density;

    use crate::template::ViewportReport;
    use crate::template::store::FixtureStore;

    fn metrics() -> TemplateMetrics {
        TemplateMetrics::new(Density::Comfortable, None)
    }

    fn table_config<'a>(
        columns: &'a [ColumnSpec],
        sort: Option<&'a SortSpec>,
        groups: Option<&'a [Group]>,
    ) -> TemplateConfig<'a> {
        TemplateConfig {
            kind: TemplateKind::Table,
            columns,
            grid: None,
            cards: None,
            sort,
            groups,
            folders_first: true,
            group_by: None,
            summary: &[],
            now_ms: 0,
            scraping: false,
        }
    }

    fn tree_config<'a>(columns: &'a [ColumnSpec]) -> TemplateConfig<'a> {
        TemplateConfig {
            kind: TemplateKind::Tree,
            columns,
            grid: None,
            cards: None,
            sort: None,
            groups: None,
            folders_first: true,
            group_by: None,
            summary: &[],
            now_ms: 0,
            scraping: false,
        }
    }

    fn id(name: &str) -> SessionId {
        SessionId::new(name)
    }

    fn selected(ids: &[&str]) -> Selection {
        let first = ids.first().map(|id| id.to_string());
        Selection::from_parts(
            ids.iter().map(|id| SessionId::new(*id)),
            first.clone().map(SessionId::new),
            first.map(SessionId::new),
        )
    }

    #[test]
    fn create_sorts_by_name_and_builds_bands() {
        let columns = TableSpec::default_columns();
        let config = table_config(&columns, None, None);
        let store = FixtureStore::store(vec![
            FixtureStore::file("b", "beta"),
            FixtureStore::file("a", "alpha"),
        ]);
        let (state, notes) = TemplateState::create(&config, &store, metrics());

        assert!(notes.is_empty());
        assert_eq!(
            state.display().entry_ids,
            vec![SessionId::new("a"), SessionId::new("b")]
        );
        assert_eq!(state.bands().content_height(), 64);
        assert_eq!(state.scroll_request(), (0, 0.0));
    }

    #[test]
    fn header_click_sets_and_reverses_sort() {
        let columns = TableSpec::default_columns();
        let config = table_config(&columns, None, None);
        let store = FixtureStore::store(vec![
            FixtureStore::file("a", "a"),
            FixtureStore::file("b", "b"),
        ]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();

        assert!(
            state
                .update(
                    TemplateMessage::HeaderClicked(FieldRef::Name),
                    &store,
                    &selection,
                    false,
                )
                .is_empty()
        );
        assert_eq!(state.sort.dir, SortDir::Desc);
        assert!(
            state
                .update(
                    TemplateMessage::HeaderClicked(FieldRef::Name),
                    &store,
                    &selection,
                    false,
                )
                .is_empty()
        );
        assert_eq!(state.sort.dir, SortDir::Asc);
    }

    #[test]
    fn keep_preserves_the_user_sort_and_updates_plugin_sort() {
        let columns = TableSpec::default_columns();
        let name_sort = SortSpec {
            by: FieldRef::Name,
            dir: SortDir::Asc,
        };
        let size_sort = SortSpec {
            by: FieldRef::Size,
            dir: SortDir::Asc,
        };
        let config = table_config(&columns, Some(&name_sort), None);
        let store = FixtureStore::store(vec![
            FixtureStore::file("a", "a"),
            FixtureStore::file("b", "b"),
        ]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();

        state.update(
            TemplateMessage::HeaderClicked(FieldRef::Size),
            &store,
            &selection,
            false,
        );
        assert_eq!(state.sort.by, FieldRef::Size);

        state.keep(&config, &store, &selection, metrics());
        assert_eq!(state.sort.by, FieldRef::Size);

        let config = table_config(&columns, Some(&size_sort), None);
        state.keep(&config, &store, &selection, metrics());
        assert_eq!(state.sort.by, FieldRef::Size);
        assert_eq!(state.sort.dir, SortDir::Asc);
    }

    #[test]
    fn refresh_is_a_no_op_for_an_unchanged_revision() {
        let columns = TableSpec::default_columns();
        let config = table_config(&columns, None, None);
        let mut store = FixtureStore::store(vec![FixtureStore::file("a", "a")]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();

        assert!(state.refresh(&store, &selection).is_empty());
        store.set_cut(HashSet::from([SessionId::new("a")]));
        state.refresh(&store, &selection);
        assert!(state.refresh(&store, &selection).is_empty());
    }

    #[test]
    fn notes_are_filed_once_per_definition() {
        let columns = vec![ColumnSpec {
            field: FieldRef::Size,
            label: None,
            width: NonZeroU16::new(1).expect("one"),
            align: view_model::template::ColumnAlign::End,
            ..ColumnSpec::default()
        }];
        let config = table_config(&columns, None, None);
        let mut store = FixtureStore::store(vec![FixtureStore::file("a", "a")]);
        let (mut state, notes) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();
        assert_eq!(notes.len(), 1);

        store.set_entries(vec![FixtureStore::file("a", "a")]);
        assert!(state.refresh(&store, &selection).is_empty());

        let outputs = state.keep(&config, &store, &selection, metrics());
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, TemplateOutput::Note(_)))
        );
    }

    #[test]
    fn group_header_press_leaves_selection_and_void_clears_it() {
        let columns = TableSpec::default_columns();
        let groups = vec![Group {
            id: "g".to_owned(),
            title: "g".to_owned(),
            ids: vec![id("a")],
        }];
        let config = table_config(&columns, None, Some(&groups));
        let store = FixtureStore::store(vec![
            FixtureStore::file("a", "a"),
            FixtureStore::file("b", "b"),
        ]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = selected(&["b"]);

        assert!(
            state
                .update(
                    TemplateMessage::Press {
                        row: crate::template::RowHit::GroupHeader,
                        mods: Mods::default(),
                        double: false,
                    },
                    &store,
                    &selection,
                    false,
                )
                .is_empty()
        );

        let outputs = state.update(
            TemplateMessage::Press {
                row: crate::template::RowHit::Void,
                mods: Mods::default(),
                double: false,
            },
            &store,
            &selection,
            false,
        );
        assert!(matches!(
            outputs.as_slice(),
            [TemplateOutput::Selection(selection)] if selection.is_empty()
        ));
    }

    #[test]
    fn keyboard_down_moves_and_selects() {
        let columns = TableSpec::default_columns();
        let config = table_config(&columns, None, None);
        let store = FixtureStore::store(vec![
            FixtureStore::file("a", "a"),
            FixtureStore::file("b", "b"),
        ]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();
        let key = |key| KeyChord {
            key,
            mods: Mods::default(),
        };

        let outputs = state.update(
            TemplateMessage::Key {
                chord: key(KeyName::ArrowDown),
                repeat: false,
                now: Instant::now(),
            },
            &store,
            &selection,
            false,
        );
        assert!(matches!(
            outputs.as_slice(),
            [TemplateOutput::Selection(selection)]
                if selection.focus() == Some(&SessionId::new("a"))
        ));
    }

    #[test]
    fn tree_arrows_expand_and_collapse() {
        let columns = TableSpec::default_columns();
        let config = tree_config(&columns);
        let mut store = FixtureStore::store(vec![
            FixtureStore::file("a", "a"),
            FixtureStore::dir("d", "d"),
        ]);
        store.set_children(SessionId::new("d"), vec![FixtureStore::file("c", "c")]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = selected(&["d"]);
        let key = |key| KeyChord {
            key,
            mods: Mods::default(),
        };

        let outputs = state.update(
            TemplateMessage::Key {
                chord: key(KeyName::ArrowRight),
                repeat: false,
                now: Instant::now(),
            },
            &store,
            &selection,
            false,
        );
        assert!(state.expanded().contains(&SessionId::new("d")));
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, TemplateOutput::Expand(id) if id.as_str() == "d"))
        );
        assert!(state.display().entry_ids.contains(&SessionId::new("c")));

        let outputs = state.update(
            TemplateMessage::Key {
                chord: key(KeyName::ArrowLeft),
                repeat: false,
                now: Instant::now(),
            },
            &store,
            &selection,
            false,
        );
        assert!(!state.expanded().contains(&SessionId::new("d")));
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, TemplateOutput::Collapse(id) if id.as_str() == "d"))
        );
    }

    #[test]
    fn type_ahead_selects_the_match() {
        let columns = TableSpec::default_columns();
        let config = table_config(&columns, None, None);
        let store = FixtureStore::store(vec![
            FixtureStore::file("a", "alpha"),
            FixtureStore::file("b", "beta"),
        ]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();

        let outputs = state.update(
            TemplateMessage::Char {
                c: 'b',
                now: Instant::now(),
            },
            &store,
            &selection,
            false,
        );
        assert!(matches!(
            outputs.as_slice(),
            [TemplateOutput::Selection(selection)]
                if selection.focus() == Some(&SessionId::new("b"))
        ));
    }

    #[test]
    fn captured_input_drops_template_messages() {
        let columns = TableSpec::default_columns();
        let config = table_config(&columns, None, None);
        let store = FixtureStore::store(vec![FixtureStore::file("a", "a")]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());

        assert!(
            state
                .update(
                    TemplateMessage::PointerDown,
                    &store,
                    &Selection::default(),
                    true,
                )
                .is_empty()
        );
    }

    #[test]
    fn a_captured_input_still_accepts_the_viewport_report() {
        let columns = TableSpec::default_columns();
        let config = table_config(&columns, None, None);
        let store = FixtureStore::store(vec![FixtureStore::file("a", "a")]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());

        let outputs = state.update(
            TemplateMessage::Viewport(ViewportReport {
                epoch: 0,
                y: 120.0,
                width: 900.0,
                height: 500.0,
            }),
            &store,
            &Selection::default(),
            true,
        );

        assert!(outputs.is_empty());
        assert_eq!(state.scroll_request().1, 120.0);
    }

    fn grid_config<'a>(grid: &'a GridSpec) -> TemplateConfig<'a> {
        TemplateConfig {
            kind: TemplateKind::Grid,
            columns: &[],
            grid: Some(grid),
            cards: None,
            sort: None,
            groups: None,
            folders_first: true,
            group_by: None,
            summary: &[],
            now_ms: 0,
            scraping: false,
        }
    }

    fn grid(tile: TileSize) -> GridSpec {
        GridSpec {
            title: FieldRef::Name,
            subtitle: None,
            badges: None,
            tile,
            sort: None,
            groups: None,
            folders_first: true,
            ..GridSpec::default()
        }
    }

    fn many_files(count: usize) -> EntryStore {
        FixtureStore::store(
            (0..count)
                .map(|index| FixtureStore::file(&format!("f{index}"), &format!("file{index}")))
                .collect(),
        )
    }

    fn report(epoch: u64, y: f32, height: f32) -> TemplateMessage {
        TemplateMessage::Viewport(ViewportReport {
            epoch,
            y,
            width: 900.0,
            height,
        })
    }

    #[test]
    fn tree_right_on_an_expanded_folder_without_children_does_nothing() {
        let columns = TableSpec::default_columns();
        let config = tree_config(&columns);
        let store = FixtureStore::store(vec![
            FixtureStore::dir("d", "docs"),
            FixtureStore::file("e", "elsewhere"),
        ]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = selected(&["d"]);
        let key = |key| KeyChord {
            key,
            mods: Mods::default(),
        };

        state.update(
            TemplateMessage::ChevronToggled(SessionId::new("d")),
            &store,
            &selection,
            false,
        );
        let outputs = state.update(
            TemplateMessage::Key {
                chord: key(KeyName::ArrowRight),
                repeat: false,
                now: Instant::now(),
            },
            &store,
            &selection,
            false,
        );

        assert!(
            !outputs
                .iter()
                .any(|output| matches!(output, TemplateOutput::Selection(_))),
            "the sibling must not be taken for a child: {outputs:?}"
        );
    }

    #[test]
    fn tree_right_on_an_expanded_folder_moves_to_the_first_child() {
        let columns = TableSpec::default_columns();
        let config = tree_config(&columns);
        let mut store = FixtureStore::store(vec![
            FixtureStore::dir("d", "docs"),
            FixtureStore::file("e", "elsewhere"),
        ]);
        store.set_children(SessionId::new("d"), vec![FixtureStore::file("c", "child")]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = selected(&["d"]);
        let key = |key| KeyChord {
            key,
            mods: Mods::default(),
        };

        state.update(
            TemplateMessage::ChevronToggled(SessionId::new("d")),
            &store,
            &selection,
            false,
        );
        let outputs = state.update(
            TemplateMessage::Key {
                chord: key(KeyName::ArrowRight),
                repeat: false,
                now: Instant::now(),
            },
            &store,
            &selection,
            false,
        );

        assert!(matches!(
            outputs.as_slice(),
            [TemplateOutput::Selection(next)] if next.focus() == Some(&SessionId::new("c"))
        ));
    }

    #[test]
    fn tree_type_ahead_accumulates_characters() {
        let columns = TableSpec::default_columns();
        let config = tree_config(&columns);
        let store = FixtureStore::store(vec![
            FixtureStore::file("a", "apple"),
            FixtureStore::file("b", "banana"),
            FixtureStore::file("c", "berry"),
        ]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let mut selection = Selection::default();

        // The widget publishes Key first and Char second for every character.
        for c in ['b', 'e'] {
            let _ = state.update(
                TemplateMessage::Key {
                    chord: KeyChord {
                        key: KeyName::Char(c),
                        mods: Mods::default(),
                    },
                    repeat: false,
                    now: Instant::now(),
                },
                &store,
                &selection,
                false,
            );
            for output in state.update(
                TemplateMessage::Char {
                    c,
                    now: Instant::now(),
                },
                &store,
                &selection,
                false,
            ) {
                if let TemplateOutput::Selection(next) = output {
                    selection = next;
                }
            }
        }

        assert_eq!(selection.focus(), Some(&SessionId::new("c")));
    }

    #[test]
    fn enter_opens_the_focused_entry() {
        let columns = TableSpec::default_columns();
        let config = table_config(&columns, None, None);
        let store = FixtureStore::store(vec![FixtureStore::file("a", "alpha")]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = selected(&["a"]);

        let outputs = state.update(
            TemplateMessage::Key {
                chord: KeyChord {
                    key: KeyName::Enter,
                    mods: Mods::default(),
                },
                repeat: false,
                now: Instant::now(),
            },
            &store,
            &selection,
            false,
        );

        assert!(outputs.iter().any(|output| matches!(
            output,
            TemplateOutput::Action(action) if *action == Action::open(SessionId::new("a"))
        )));
    }

    #[test]
    fn set_metrics_rebuilds_the_bands_and_keeps_the_display() {
        let columns = TableSpec::default_columns();
        let config = table_config(&columns, None, None);
        let store = many_files(100);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();
        let before = state.display().entry_ids.clone();

        state.update(report(0, 3_000.0, 200.0), &store, &selection, false);
        assert_eq!(state.bands().content_height(), 3_200);
        let (epoch, _) = state.scroll_request();

        let outputs = state.set_metrics(TemplateMetrics::new(Density::Compact, None), &selection);

        assert!(outputs.is_empty());
        assert_eq!(state.display().entry_ids, before);
        assert_eq!(state.bands().content_height(), 2_400);
        assert_eq!(state.scroll_request().1, 2_200.0);
        assert_eq!(state.scroll_request().0, epoch + 1);
    }

    #[test]
    fn set_metrics_rebuilds_a_tree_at_the_new_row_height() {
        let columns = TableSpec::default_columns();
        let config = tree_config(&columns);
        let store = many_files(100);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();
        let before = state.display().entry_ids.clone();

        state.update(report(0, 0.0, 400.0), &store, &selection, false);
        assert_eq!(state.bands().content_height(), 3_200);

        let outputs = state.set_metrics(TemplateMetrics::new(Density::Compact, None), &selection);

        assert!(outputs.is_empty());
        assert_eq!(state.display().entry_ids, before);
        assert_eq!(state.bands().content_height(), 2_400);
    }

    #[test]
    fn set_metrics_rebuilds_a_grid_at_the_new_tile_height() {
        let store = many_files(10);
        let small = grid(TileSize::Sm);
        let config = grid_config(&small);
        let (mut state, _) = TemplateState::create(
            &config,
            &store,
            TemplateMetrics::new(Density::Comfortable, Some(TileSize::Sm)),
        );
        let selection = Selection::default();
        let before = state.display().entry_ids.clone();

        state.update(report(0, 0.0, 400.0), &store, &selection, false);
        assert_eq!(state.bands().content_height(), 208);

        let outputs = state.set_metrics(
            TemplateMetrics::new(Density::Compact, Some(TileSize::Sm)),
            &selection,
        );

        assert!(outputs.is_empty());
        assert_eq!(state.display().entry_ids, before);
        assert_eq!(state.bands().content_height(), 176);
    }

    #[test]
    fn tree_right_on_a_depth_sixteen_folder_does_nothing() {
        let columns = TableSpec::default_columns();
        let config = tree_config(&columns);
        let mut store = FixtureStore::store(vec![FixtureStore::dir("d1", "d1")]);
        for depth in 1..16 {
            store.set_children(
                SessionId::new(format!("d{depth}")),
                vec![FixtureStore::dir(
                    &format!("d{}", depth + 1),
                    &format!("d{}", depth + 1),
                )],
            );
        }
        let (mut state, _) = TemplateState::create(&config, &store, metrics());

        for depth in 1..16 {
            let name = format!("d{depth}");
            let _ = state.update(
                TemplateMessage::ChevronToggled(SessionId::new(&name)),
                &store,
                &selected(&[name.as_str()]),
                false,
            );
        }

        let last = SessionId::new("d16");
        assert!(matches!(
            state
                .display()
                .rows
                .iter()
                .find(|row| matches!(row, Row::Entry { id, .. } if id == &last)),
            Some(Row::Entry {
                depth,
                chevron: Chevron::None,
                ..
            }) if *depth == MAX_DEPTH as u8
        ));

        let outputs = state.update(
            TemplateMessage::Key {
                chord: KeyChord {
                    key: KeyName::ArrowRight,
                    mods: Mods::default(),
                },
                repeat: false,
                now: Instant::now(),
            },
            &store,
            &selected(&["d16"]),
            false,
        );

        assert!(outputs.is_empty(), "depth 16 must not expand: {outputs:?}");
        assert!(!state.expanded().contains(&last));
    }

    #[test]
    fn keep_with_the_same_kind_keeps_the_offset_and_expanded_set() {
        let columns = TableSpec::default_columns();
        let config = tree_config(&columns);
        let mut entries: Vec<_> = (0..100)
            .map(|index| FixtureStore::file(&format!("f{index}"), &format!("file{index}")))
            .collect();
        entries.push(FixtureStore::dir("d", "docs"));
        let store = FixtureStore::store(entries);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = selected(&["d"]);
        state.update(
            TemplateMessage::ChevronToggled(SessionId::new("d")),
            &store,
            &selection,
            false,
        );
        state.update(report(0, 40.0, 400.0), &store, &selection, false);
        let (epoch, offset) = state.scroll_request();
        assert!(state.expanded().contains(&SessionId::new("d")));

        let outputs = state.keep(&config, &store, &selection, metrics());

        assert!(outputs.is_empty());
        assert_eq!(state.scroll_request().1, offset);
        assert_eq!(state.scroll_request().0, epoch + 1);
        assert!(state.expanded().contains(&SessionId::new("d")));
    }

    #[test]
    fn keep_with_a_new_kind_starts_a_fresh_state() {
        let columns = TableSpec::default_columns();
        let table = table_config(&columns, None, None);
        let store = many_files(10);
        let (mut state, _) = TemplateState::create(&table, &store, metrics());
        let selection = Selection::default();
        state.update(report(0, 100.0, 200.0), &store, &selection, false);
        let old_epoch = state.scroll_request().0;

        let tree = tree_config(&columns);
        let _ = state.keep(&tree, &store, &selection, metrics());

        assert_eq!(state.scroll_request().0, old_epoch + 1);
        assert_eq!(state.scroll_request().1, 0.0);
        assert!(state.expanded().is_empty());
    }

    #[test]
    fn a_tile_size_change_through_keep_rebuilds_the_bands() {
        let store = many_files(10);
        let small = grid(TileSize::Sm);
        let config = grid_config(&small);
        let (mut state, _) = TemplateState::create(
            &config,
            &store,
            TemplateMetrics::new(Density::Comfortable, Some(TileSize::Sm)),
        );
        let selection = Selection::default();
        state.update(report(0, 0.0, 400.0), &store, &selection, false);
        let before = state.display().entry_ids.clone();
        let small_height = state.bands().content_height();

        let large = grid(TileSize::Lg);
        let outputs = state.keep(
            &grid_config(&large),
            &store,
            &selection,
            TemplateMetrics::new(Density::Comfortable, Some(TileSize::Lg)),
        );

        assert!(
            !outputs
                .iter()
                .any(|output| matches!(output, TemplateOutput::Selection(_)))
        );
        assert_eq!(state.display().entry_ids, before);
        assert!(state.bands().content_height() > small_height);
        assert_eq!(state.tile_size(), Some(TileSize::Lg));
    }

    #[test]
    fn refresh_rebuilds_with_the_cached_groups() {
        let columns = TableSpec::default_columns();
        let groups = vec![Group {
            id: "g".to_owned(),
            title: "Pinned".to_owned(),
            ids: vec![SessionId::new("a")],
        }];
        let config = table_config(&columns, None, Some(&groups));
        let mut store = many_files(1);
        store.set_entries(vec![FixtureStore::file("a", "alpha")]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();

        store.set_entries(vec![
            FixtureStore::file("a", "alpha"),
            FixtureStore::file("b", "beta"),
        ]);
        let _ = state.refresh(&store, &selection);

        assert!(matches!(
            state.display().rows.first(),
            Some(crate::template::display::Row::Group { title, .. }) if title == "Pinned"
        ));
        assert!(state.display().entry_ids.contains(&SessionId::new("b")));
    }

    #[test]
    fn refresh_cleans_up_the_expanded_set() {
        let columns = TableSpec::default_columns();
        let config = tree_config(&columns);
        let mut store = FixtureStore::store(vec![FixtureStore::dir("d", "docs")]);
        store.set_children(SessionId::new("d"), vec![FixtureStore::file("c", "child")]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let selection = selected(&["d"]);
        state.update(
            TemplateMessage::ChevronToggled(SessionId::new("d")),
            &store,
            &selection,
            false,
        );
        assert!(state.expanded().contains(&SessionId::new("d")));

        store.set_entries(vec![FixtureStore::file("a", "alpha")]);
        let _ = state.refresh(&store, &selection);

        assert!(!state.expanded().contains(&SessionId::new("d")));
    }

    #[test]
    fn a_store_change_reveals_a_duplicate_group_id_note_once() {
        let columns = TableSpec::default_columns();
        let groups = vec![
            Group {
                id: "g1".to_owned(),
                title: "One".to_owned(),
                ids: vec![SessionId::new("a")],
            },
            Group {
                id: "g2".to_owned(),
                title: "Two".to_owned(),
                ids: vec![SessionId::new("a")],
            },
        ];
        let config = table_config(&columns, None, Some(&groups));
        let mut store = FixtureStore::store(Vec::new());
        let (mut state, notes) = TemplateState::create(&config, &store, metrics());
        assert!(notes.is_empty());
        let selection = Selection::default();

        store.set_entries(vec![FixtureStore::file("a", "alpha")]);
        let outputs = state.refresh(&store, &selection);
        let revealed: Vec<_> = outputs
            .iter()
            .filter(|output| matches!(output, TemplateOutput::Note(_)))
            .collect();
        assert_eq!(revealed.len(), 1);

        assert!(state.refresh(&store, &selection).is_empty());
    }
}
