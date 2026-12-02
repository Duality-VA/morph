//! The view area: listing phase, active view, Definition analysis, drafts and
//! id memory, plus the Iced session object that joins them.

pub mod analysis;
pub mod drafts;
pub mod memory;
pub mod model;
pub use render::action_tip_text;
pub mod overflow;
pub mod render;
pub mod ui;

use std::time::{Duration, Instant};

use iced::{Element, Subscription};
use view_model::action::{Action, ActionValue};
use view_model::node::ViewNode;

use crate::assets::Assets;
use crate::frame::message::{FrameMessage, HostRequest};
use crate::frame::state::{FrameState, PluginRef};
use crate::view_area::analysis::{Analysis, RenderNote, RenderNoteKind};
use crate::view_area::drafts::{DraftValue, Drafts};
use crate::view_area::memory::{IdMemory, RestoreOp};
use crate::view_area::model::{
    ActiveView, LOADING_DELAY, ListingPhase, ViewAreaState, ViewFailure, ViewSource, resolve,
};
use crate::wording;

/// A callback the application supplies to draw a Template_Node.
pub type TemplateSlot<'a, M> = dyn Fn(&'a ViewNode) -> Element<'a, M> + 'a;

/// A message from the view-area widgets.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewAreaMessage {
    /// A button was pressed.
    Pressed {
        /// The Definition generation the widget was built from.
        generation: u64,
        /// The node's pre-order index.
        node: u32,
    },
    /// An input, toggle or select changed.
    Edited {
        /// The Definition generation the widget was built from.
        generation: u64,
        /// The node's pre-order index.
        node: u32,
        /// The new value.
        value: DraftValue,
    },
    /// An input was submitted.
    Submitted {
        /// The Definition generation the widget was built from.
        generation: u64,
        /// The node's pre-order index.
        node: u32,
    },
    /// A scrollable reported an offset.
    Scrolled {
        /// The Definition generation the widget was built from.
        generation: u64,
        /// The node's pre-order index.
        node: u32,
        /// The horizontal offset.
        x: f32,
        /// The vertical offset.
        y: f32,
    },
    /// The overflow guard observed a change.
    Overflowed {
        /// The Definition generation the widget was built from.
        generation: u64,
        /// Whether the content now overflows.
        overflowed: bool,
    },
    /// The Clear filter button was pressed.
    ClearFilter,
    /// Retry the failed view.
    Retry,
    /// Use the default explorer instead of the failed view.
    UseDefaultExplorer,
    /// Open the diagnostics panel.
    Details,
    /// Open the plugin directory.
    OpenPluginDirectory,
    /// A timer tick.
    Tick(Instant),
}

/// What the view area asks the application to do after a message.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewAreaOutput {
    /// Nothing to do.
    Nothing,
    /// Route this action with `Action::route`.
    Action(Action),
    /// Apply this frame message.
    Frame(FrameMessage),
    /// Ask the application to answer this request.
    Request(HostRequest),
    /// File this note in the active plugin's diagnostics.
    Note(RenderNote),
}

/// What accepting a new Definition changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    /// Notes the application files in the plugin's diagnostics.
    pub notes: Vec<RenderNote>,
    /// Widget operations the application runs after the update.
    pub restore: Vec<RestoreOp>,
}

/// One view instance: listing, active view, Definition, drafts and memory.
#[derive(Debug, Clone)]
pub struct ViewArea {
    listing: ListingPhase,
    view: ActiveView,
    definition: Option<ViewNode>,
    analysis: Option<Analysis>,
    too_large: Option<ViewFailure>,
    drafts: Drafts,
    memory: IdMemory,
    generation: u64,
    overflow_reported: bool,
    now: Instant,
}

impl ViewArea {
    /// Starts a pending view area.
    pub fn new(now: Instant) -> Self {
        Self {
            listing: ListingPhase::Pending { since: now },
            view: ActiveView::Ready,
            definition: None,
            analysis: None,
            too_large: None,
            drafts: Drafts::default(),
            memory: IdMemory::default(),
            generation: 0,
            overflow_reported: false,
            now,
        }
    }

    /// Clears the Definition, drafts and memory for a new location or view.
    pub fn reset(&mut self, now: Instant) {
        self.now = now;
        self.generation = self.generation.wrapping_add(1);
        self.definition = None;
        self.analysis = None;
        self.too_large = None;
        self.drafts.clear();
        self.memory.clear();
        self.overflow_reported = false;
    }

    /// Replaces the listing phase.
    pub fn set_listing(&mut self, phase: ListingPhase) {
        self.listing = phase;
    }

    /// Replaces the active view.
    pub fn set_view(&mut self, view: ActiveView) {
        self.view = view;
    }

    /// The generation of the current Definition.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Drops the remembered focused input.
    ///
    /// The application calls this when the frame blurs every field — a dialog
    /// opening or the focus region changing — so a re-render cannot steal the
    /// focus back for a plugin input (design, Id memory).
    pub fn blurred(&mut self) {
        self.memory.blurred();
    }

    /// The Definition the view area is drawing, when one is ready.
    pub fn definition(&self) -> Option<&ViewNode> {
        self.definition.as_ref()
    }

    /// Accepts a new Definition and analyses it exactly once.
    ///
    /// `source` names the plugin and view the Definition came from; it is used
    /// only when the Definition breaches a limit, so the too-large failure
    /// card can name the plugin and Retry can reload it.
    pub fn set_definition(&mut self, definition: ViewNode, source: ViewSource) -> Applied {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;

        match analysis::analyze(&definition, generation) {
            Err(breach) => {
                self.definition = None;
                self.analysis = None;
                self.overflow_reported = false;
                self.too_large = Some(ViewFailure {
                    plugin: source.plugin,
                    plugin_name: source.plugin_name,
                    view_title: source.view_title,
                    reason: "The view is too large to draw".to_owned(),
                });
                Applied {
                    notes: vec![RenderNote {
                        kind: RenderNoteKind::Limit,
                        message: breach.message(),
                    }],
                    restore: Vec::new(),
                }
            }
            Ok(analysis) => {
                let values = analysis::definition_values(&definition);
                self.drafts.retain(|id| {
                    analysis.ids.get(id).is_some_and(|entry| {
                        matches!(
                            entry.kind,
                            analysis::IdKind::Input
                                | analysis::IdKind::Toggle
                                | analysis::IdKind::Select
                        )
                    })
                });
                for (id, entry) in &analysis.ids {
                    if matches!(
                        entry.kind,
                        analysis::IdKind::Input
                            | analysis::IdKind::Toggle
                            | analysis::IdKind::Select
                    ) {
                        let value = values.get(entry.node as usize).cloned().flatten();
                        self.drafts.reconcile(id, value);
                    }
                }

                let restore = self.memory.next_definition(&analysis);
                self.too_large = None;
                self.overflow_reported = false;
                let notes = analysis.notes.clone();
                self.analysis = Some(analysis);
                self.definition = Some(definition);

                Applied { notes, restore }
            }
        }
    }

    /// The resolved state for the current model and instant.
    pub fn state<'a>(&'a self, frame: &'a FrameState) -> ViewAreaState<'a> {
        match &self.listing {
            ListingPhase::Failed(error) => {
                return ViewAreaState::CannotOpen {
                    message: wording::cannot_open(error),
                };
            }
            ListingPhase::Pending { since } => {
                return if self.now.saturating_duration_since(*since) < LOADING_DELAY {
                    ViewAreaState::Blank
                } else {
                    ViewAreaState::Loading
                };
            }
            ListingPhase::Partial | ListingPhase::Complete => {}
        }

        if let Some(failure) = &self.too_large {
            return ViewAreaState::ViewFailed(failure);
        }

        resolve(
            &self.listing,
            &self.view,
            frame.pane.listing.item_count,
            &frame.pane.filter,
            self.now,
        )
    }

    /// Applies one message and returns what the application should do.
    pub fn update(&mut self, message: ViewAreaMessage, captures_input: bool) -> ViewAreaOutput {
        let passive = matches!(
            message,
            ViewAreaMessage::Tick(_)
                | ViewAreaMessage::Overflowed { .. }
                | ViewAreaMessage::Scrolled { .. }
        );
        if captures_input && !passive {
            return ViewAreaOutput::Nothing;
        }

        match message {
            ViewAreaMessage::Tick(now) => {
                self.now = now;
                ViewAreaOutput::Nothing
            }
            ViewAreaMessage::Overflowed {
                generation,
                overflowed,
            } => {
                if generation != self.generation {
                    return ViewAreaOutput::Nothing;
                }
                if overflowed && !self.overflow_reported {
                    self.overflow_reported = true;
                    let root_scrolls = self
                        .analysis
                        .as_ref()
                        .is_some_and(|analysis| analysis.root_scrolls);
                    if !root_scrolls {
                        return ViewAreaOutput::Note(ui::overflow_note());
                    }
                }
                ViewAreaOutput::Nothing
            }
            ViewAreaMessage::Scrolled {
                generation,
                node,
                x,
                y,
            } => {
                if generation != self.generation {
                    return ViewAreaOutput::Nothing;
                }
                let id = self
                    .analysis
                    .as_ref()
                    .and_then(|analysis| analysis.nodes.get(node as usize))
                    .and_then(|info| info.id.clone());
                if let Some(id) = id {
                    self.memory.scrolled(&id, x, y);
                }
                ViewAreaOutput::Nothing
            }
            ViewAreaMessage::Pressed { generation, node } => {
                if generation != self.generation {
                    return ViewAreaOutput::Nothing;
                }
                let Some(definition) = self.definition.as_ref() else {
                    return ViewAreaOutput::Nothing;
                };
                let Some(ViewNode::Button {
                    on_press: Some(action),
                    ..
                }) = find_node(definition, node)
                else {
                    return ViewAreaOutput::Nothing;
                };
                ViewAreaOutput::Action(action.clone())
            }
            ViewAreaMessage::Edited {
                generation,
                node,
                value,
            } => {
                if generation != self.generation {
                    return ViewAreaOutput::Nothing;
                }
                self.apply_edit(node, value)
            }
            ViewAreaMessage::Submitted { generation, node } => {
                if generation != self.generation {
                    return ViewAreaOutput::Nothing;
                }
                self.apply_submit(node)
            }
            ViewAreaMessage::ClearFilter => ViewAreaOutput::Frame(FrameMessage::ClearFilter),
            ViewAreaMessage::Retry => {
                ViewAreaOutput::Request(HostRequest::RetryPlugin(self.failed_plugin()))
            }
            ViewAreaMessage::UseDefaultExplorer => {
                ViewAreaOutput::Request(HostRequest::UseDefaultExplorer)
            }
            ViewAreaMessage::Details => ViewAreaOutput::Frame(FrameMessage::OpenDiagnostics),
            ViewAreaMessage::OpenPluginDirectory => {
                ViewAreaOutput::Request(HostRequest::OpenPluginDirectory)
            }
        }
    }

    fn failed_plugin(&self) -> PluginRef {
        if let Some(failure) = &self.too_large {
            return failure.plugin.clone();
        }
        match &self.view {
            ActiveView::Failed(failure) => failure.plugin.clone(),
            _ => PluginRef::new(""),
        }
    }

    fn owner(&self, node: u32) -> (bool, Option<view_model::field::ElementId>) {
        let info = self
            .analysis
            .as_ref()
            .and_then(|analysis| analysis.nodes.get(node as usize));
        (
            info.is_some_and(|info| info.draft),
            info.and_then(|info| info.id.clone()),
        )
    }

    fn apply_edit(&mut self, node: u32, value: DraftValue) -> ViewAreaOutput {
        let Some(definition) = self.definition.as_ref() else {
            return ViewAreaOutput::Nothing;
        };
        let (draft_owner, owner) = self.owner(node);

        match (find_node(definition, node), value) {
            (
                Some(ViewNode::Input {
                    id,
                    value,
                    on_change,
                    ..
                }),
                DraftValue::Text(text),
            ) => {
                if draft_owner {
                    self.drafts.edit(
                        id,
                        DraftValue::Text(text.clone()),
                        Some(DraftValue::Text(value.clone())),
                    );
                    self.memory.edited(id);
                }
                match on_change {
                    Some(action) => {
                        ViewAreaOutput::Action(action.with_value(ActionValue::String(text)))
                    }
                    None => ViewAreaOutput::Nothing,
                }
            }
            (
                Some(ViewNode::Toggle {
                    id,
                    value,
                    on_toggle,
                    ..
                }),
                DraftValue::Bool(toggled),
            ) => {
                if draft_owner {
                    self.drafts.edit(
                        id,
                        DraftValue::Bool(toggled),
                        Some(DraftValue::Bool(*value)),
                    );
                }
                match on_toggle {
                    Some(action) => {
                        ViewAreaOutput::Action(action.with_value(ActionValue::Bool(toggled)))
                    }
                    None => ViewAreaOutput::Nothing,
                }
            }
            (
                Some(ViewNode::Select {
                    id,
                    value,
                    on_select,
                    ..
                }),
                DraftValue::Choice(choice),
            ) => {
                // Without `on_select` the choice would be shown as committed
                // while the plugin is never told, so nothing is recorded.
                match on_select {
                    Some(action) => {
                        if draft_owner {
                            self.drafts.edit(
                                id,
                                DraftValue::Choice(choice.clone()),
                                value.clone().map(DraftValue::Choice),
                            );
                        }
                        ViewAreaOutput::Action(action.with_value(ActionValue::String(choice)))
                    }
                    None => ViewAreaOutput::Nothing,
                }
            }
            _ => {
                let _ = owner;
                ViewAreaOutput::Nothing
            }
        }
    }

    fn apply_submit(&mut self, node: u32) -> ViewAreaOutput {
        let Some(definition) = self.definition.as_ref() else {
            return ViewAreaOutput::Nothing;
        };
        let (draft_owner, _) = self.owner(node);

        let Some(ViewNode::Input {
            id,
            value,
            on_submit,
            ..
        }) = find_node(definition, node)
        else {
            return ViewAreaOutput::Nothing;
        };

        let shown = match self.drafts.shown(id) {
            Some(DraftValue::Text(text)) => text.clone(),
            _ => value.clone(),
        };

        if draft_owner {
            self.memory.edited(id);
        }

        match on_submit {
            Some(action) => ViewAreaOutput::Action(action.with_value(ActionValue::String(shown))),
            None => ViewAreaOutput::Nothing,
        }
    }

    /// Builds the view-area element for the current state.
    pub fn view<'a, M: Clone + 'a>(
        &'a self,
        frame: &'a FrameState,
        assets: &'a Assets,
        map: &'a dyn Fn(ViewAreaMessage) -> M,
        templates: Option<&TemplateSlot<'a, M>>,
    ) -> Element<'a, M> {
        self.view_with_thumbs(frame, assets, map, templates, &crate::template::NO_THUMBS)
    }

    /// Builds the view-area element with the thumbnails the Shell decoded, so a
    /// `ui.image` draws its picture (Requirement 36).
    pub fn view_with_thumbs<'a, M: Clone + 'a>(
        &'a self,
        frame: &'a FrameState,
        assets: &'a Assets,
        map: &'a dyn Fn(ViewAreaMessage) -> M,
        templates: Option<&TemplateSlot<'a, M>>,
        thumbs: &'a dyn crate::template::ThumbLookup,
    ) -> Element<'a, M> {
        self.view_with_lookups(
            frame,
            assets,
            map,
            templates,
            thumbs,
            &crate::template::NoRoles,
        )
    }

    /// Builds the view-area element with the thumbnails and the application
    /// labels the Shell holds, so an Open_With button's tooltip names the
    /// application (Requirement 49.4).
    pub fn view_with_lookups<'a, M: Clone + 'a>(
        &'a self,
        frame: &'a FrameState,
        assets: &'a Assets,
        map: &'a dyn Fn(ViewAreaMessage) -> M,
        templates: Option<&TemplateSlot<'a, M>>,
        thumbs: &'a dyn crate::template::ThumbLookup,
        roles: &'a dyn crate::template::RoleLookup,
    ) -> Element<'a, M> {
        use view_model::palette::ThemeMode;

        let palette = match frame.settings.theme.resolve(frame.system_mode) {
            ThemeMode::Light => assets.light,
            ThemeMode::Dark => assets.dark,
        };
        let cx = render::Cx {
            palette,
            scale: frame.settings.font_scale,
            density: frame.settings.density,
            assets,
            analysis: self.analysis.as_ref(),
            drafts: &self.drafts,
            map,
            templates,
            thumbs,
            roles,
        };
        let state = self.state(frame);
        ui::render(state, &cx, self.definition.as_ref())
    }

    /// The view area's timer subscription.
    pub fn subscription(&self) -> Subscription<ViewAreaMessage> {
        if let ListingPhase::Pending { since } = self.listing
            && self.now.saturating_duration_since(since) < LOADING_DELAY
        {
            return iced::time::every(Duration::from_millis(50)).map(ViewAreaMessage::Tick);
        }

        Subscription::none()
    }
}

/// Finds a node by its pre-order index without recursion.
fn find_node(root: &ViewNode, target: u32) -> Option<&ViewNode> {
    let mut stack = vec![root];
    let mut index = 0u32;

    while let Some(node) = stack.pop() {
        if index == target {
            return Some(node);
        }
        index = index.wrapping_add(1);
        for child in analysis::children(node).iter().rev() {
            stack.push(child);
        }
    }

    None
}

/// A task that runs every restore operation.
pub use ui::restore_task;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    use view_model::action::{ActionKey, ActionValue};
    use view_model::field::ElementId;
    use view_model::node::{Align, ButtonStyle, Layout, ScrollDirection, SelectOption};
    use view_model::tokens::{TextSize, Tone, Weight};

    use crate::frame::state::DisplaySettings;

    fn action(name: &str) -> Action {
        Action::new(BTreeMap::from([(
            ActionKey::Name("type".to_owned()),
            ActionValue::String(name.to_owned()),
        )]))
        .expect("valid action")
    }

    fn id(name: &str) -> ElementId {
        ElementId::new(name).expect("valid id")
    }

    fn source() -> ViewSource {
        ViewSource {
            plugin: PluginRef::new("demo"),
            plugin_name: "Demo plugin".to_owned(),
            view_title: "Demo view".to_owned(),
        }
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

    fn primitives() -> ViewNode {
        column(vec![
            ViewNode::Button {
                label: Some("Go".to_owned()),
                icon: None,
                style: ButtonStyle::Primary,
                on_press: Some(action("pressed")),
                size: Default::default(),
            },
            ViewNode::Input {
                id: id("search"),
                value: String::new(),
                placeholder: None,
                on_change: Some(action("changed")),
                on_submit: Some(action("submitted")),
            },
            ViewNode::Toggle {
                id: id("flag"),
                label: "Flag".to_owned(),
                value: false,
                on_toggle: Some(action("toggled")),
            },
            ViewNode::Select {
                id: id("choice"),
                options: vec![
                    SelectOption {
                        value: "a".to_owned(),
                        label: "A".to_owned(),
                    },
                    SelectOption {
                        value: "b".to_owned(),
                        label: "B".to_owned(),
                    },
                ],
                value: Some("a".to_owned()),
                on_select: Some(action("selected")),
            },
        ])
    }

    fn content_frame() -> FrameState {
        let mut frame = FrameState::new(DisplaySettings::default());
        frame.pane.listing.item_count = 4;
        frame
    }

    fn area_with_primitives() -> ViewArea {
        let now = Instant::now();
        let mut area = ViewArea::new(now);
        area.set_listing(ListingPhase::Complete);
        area.set_definition(primitives(), source());
        area
    }

    fn value(output: ViewAreaOutput) -> ActionValue {
        match output {
            ViewAreaOutput::Action(action) => action
                .fields()
                .get(&ActionKey::Name("value".to_owned()))
                .cloned()
                .expect("action value"),
            other => panic!("expected an action, got {other:?}"),
        }
    }

    #[test]
    fn stale_generations_are_dropped() {
        let mut area = area_with_primitives();
        let generation = area.generation();
        assert_eq!(
            area.update(
                ViewAreaMessage::Pressed {
                    generation: generation - 1,
                    node: 1
                },
                false
            ),
            ViewAreaOutput::Nothing
        );
    }

    #[test]
    fn primitive_messages_are_dropped_while_capturing() {
        let mut area = area_with_primitives();
        let generation = area.generation();
        assert_eq!(
            area.update(
                ViewAreaMessage::Edited {
                    generation,
                    node: 2,
                    value: DraftValue::Text("x".to_owned()),
                },
                true
            ),
            ViewAreaOutput::Nothing
        );
        // Passive messages still apply.
        assert_eq!(
            area.update(
                ViewAreaMessage::Overflowed {
                    generation,
                    overflowed: true
                },
                true
            ),
            ViewAreaOutput::Note(ui::overflow_note())
        );
    }

    #[test]
    fn payloads_match_the_action_kind() {
        let mut area = area_with_primitives();
        let generation = area.generation();

        assert!(matches!(
            area.update(
                ViewAreaMessage::Pressed {
                    generation,
                    node: 1
                },
                false
            ),
            ViewAreaOutput::Action(action) if action.action_type() == "pressed"
        ));

        assert_eq!(
            value(area.update(
                ViewAreaMessage::Edited {
                    generation,
                    node: 2,
                    value: DraftValue::Text("ab".to_owned()),
                },
                false
            )),
            ActionValue::String("ab".to_owned())
        );

        assert_eq!(
            value(area.update(
                ViewAreaMessage::Submitted {
                    generation,
                    node: 2
                },
                false
            )),
            ActionValue::String("ab".to_owned())
        );

        assert_eq!(
            value(area.update(
                ViewAreaMessage::Edited {
                    generation,
                    node: 3,
                    value: DraftValue::Bool(true),
                },
                false
            )),
            ActionValue::Bool(true)
        );

        assert_eq!(
            value(area.update(
                ViewAreaMessage::Edited {
                    generation,
                    node: 4,
                    value: DraftValue::Choice("b".to_owned()),
                },
                false
            )),
            ActionValue::String("b".to_owned())
        );
    }

    #[test]
    fn a_too_large_definition_resolves_view_failed_with_a_limit_note() {
        let now = Instant::now();
        let mut area = ViewArea::new(now);
        area.set_listing(ListingPhase::Complete);
        let definition = column(vec![text("x"); analysis::MAX_NODES]);
        let applied = area.set_definition(definition, source());

        assert_eq!(applied.notes.len(), 1);
        assert_eq!(applied.notes[0].kind, RenderNoteKind::Limit);
        let frame = content_frame();
        let state = area.state(&frame);
        assert!(matches!(state, ViewAreaState::ViewFailed(failure)
                if failure.reason == "The view is too large to draw"
                    && failure.plugin == source().plugin
                    && failure.plugin_name == "Demo plugin"));

        // The card's Retry reloads the plugin the Definition came from.
        assert_eq!(
            area.update(ViewAreaMessage::Retry, false),
            ViewAreaOutput::Request(HostRequest::RetryPlugin(source().plugin))
        );
    }

    #[test]
    fn a_select_without_on_select_records_no_draft() {
        let definition = column(vec![ViewNode::Select {
            id: id("choice"),
            options: vec![SelectOption {
                value: "a".to_owned(),
                label: "A".to_owned(),
            }],
            value: Some("a".to_owned()),
            on_select: None,
        }]);
        let mut area = ViewArea::new(Instant::now());
        area.set_listing(ListingPhase::Complete);
        area.set_definition(definition, source());

        let generation = area.generation();
        assert_eq!(
            area.update(
                ViewAreaMessage::Edited {
                    generation,
                    node: 1,
                    value: DraftValue::Choice("a".to_owned()),
                },
                false
            ),
            ViewAreaOutput::Nothing
        );
        assert!(area.drafts.shown(&id("choice")).is_none());
    }

    #[test]
    fn a_moved_scrollable_receives_a_scroll_to_restore() {
        let scroller = |position: usize| {
            let scrollable = ViewNode::Scrollable {
                id: Some(id("list")),
                direction: ScrollDirection::Vertical,
                child: Box::new(text("row")),
                size: Default::default(),
            };
            let filler = text("filler");
            let children = if position == 0 {
                vec![scrollable, filler]
            } else {
                vec![filler, scrollable]
            };
            column(children)
        };

        let mut area = ViewArea::new(Instant::now());
        area.set_listing(ListingPhase::Complete);
        area.set_definition(scroller(0), source());
        let generation = area.generation();

        // The user scrolls the list down.
        assert_eq!(
            area.update(
                ViewAreaMessage::Scrolled {
                    generation,
                    node: 1,
                    x: 0.0,
                    y: 42.0,
                },
                false
            ),
            ViewAreaOutput::Nothing
        );

        // The list reappears elsewhere in the next Definition.
        let applied = area.set_definition(scroller(1), source());
        assert_eq!(
            applied.restore,
            vec![RestoreOp::ScrollTo {
                id: id("list"),
                x: 0.0,
                y: 42.0
            }]
        );
    }

    #[test]
    fn blur_stops_a_moved_input_from_stealing_focus_back() {
        let input = |position: usize| {
            let filler = text("filler");
            let field = ViewNode::Input {
                id: id("search"),
                value: String::new(),
                placeholder: None,
                on_change: Some(action("changed")),
                on_submit: None,
            };
            column(if position == 0 {
                vec![field, filler]
            } else {
                vec![filler, field]
            })
        };

        let mut area = ViewArea::new(Instant::now());
        area.set_listing(ListingPhase::Complete);
        area.set_definition(input(0), source());
        let generation = area.generation();

        area.update(
            ViewAreaMessage::Edited {
                generation,
                node: 1,
                value: DraftValue::Text("typed".to_owned()),
            },
            false,
        );

        // The frame blurs every field; the memory must drop the focus.
        area.blurred();
        let applied = area.set_definition(input(1), source());
        assert!(applied.restore.is_empty());

        // Without the blur, the moved input would be focused again.
        area.update(
            ViewAreaMessage::Edited {
                generation: area.generation(),
                node: 2,
                value: DraftValue::Text("more".to_owned()),
            },
            false,
        );
        let applied = area.set_definition(input(0), source());
        assert_eq!(applied.restore, vec![RestoreOp::Focus { id: id("search") }]);
    }

    #[test]
    fn reset_clears_drafts_and_memory() {
        let mut area = area_with_primitives();
        let generation = area.generation();
        area.update(
            ViewAreaMessage::Edited {
                generation,
                node: 2,
                value: DraftValue::Text("typed".to_owned()),
            },
            false,
        );
        assert!(area.drafts.shown(&id("search")).is_some());
        assert_eq!(area.memory.focused(), Some(&id("search")));

        area.reset(Instant::now());
        assert!(area.drafts.shown(&id("search")).is_none());
        assert_eq!(area.memory.focused(), None);
    }

    #[test]
    fn the_overflow_note_appears_once_per_generation() {
        let mut area = area_with_primitives();
        let generation = area.generation();

        assert!(matches!(
            area.update(
                ViewAreaMessage::Overflowed {
                    generation,
                    overflowed: true
                },
                false
            ),
            ViewAreaOutput::Note(note) if note.kind == RenderNoteKind::Overflow
        ));
        assert_eq!(
            area.update(
                ViewAreaMessage::Overflowed {
                    generation,
                    overflowed: true
                },
                false
            ),
            ViewAreaOutput::Nothing
        );

        area.set_definition(primitives(), source());
        let generation = area.generation();
        assert!(matches!(
            area.update(
                ViewAreaMessage::Overflowed {
                    generation,
                    overflowed: true
                },
                false
            ),
            ViewAreaOutput::Note(_)
        ));
    }

    #[test]
    fn a_scrollable_root_never_produces_the_overflow_note() {
        let now = Instant::now();
        let mut area = ViewArea::new(now);
        area.set_listing(ListingPhase::Complete);
        area.set_definition(
            ViewNode::Scrollable {
                id: None,
                direction: ScrollDirection::Vertical,
                child: Box::new(text("x")),
                size: Default::default(),
            },
            source(),
        );
        let generation = area.generation();
        assert_eq!(
            area.update(
                ViewAreaMessage::Overflowed {
                    generation,
                    overflowed: true
                },
                false
            ),
            ViewAreaOutput::Nothing
        );
    }

    #[test]
    fn frame_requests_map_to_the_expected_outputs() {
        let mut area = area_with_primitives();
        assert_eq!(
            area.update(ViewAreaMessage::ClearFilter, false),
            ViewAreaOutput::Frame(FrameMessage::ClearFilter)
        );
        assert_eq!(
            area.update(ViewAreaMessage::Details, false),
            ViewAreaOutput::Frame(FrameMessage::OpenDiagnostics)
        );
        assert_eq!(
            area.update(ViewAreaMessage::UseDefaultExplorer, false),
            ViewAreaOutput::Request(HostRequest::UseDefaultExplorer)
        );
        assert_eq!(
            area.update(ViewAreaMessage::OpenPluginDirectory, false),
            ViewAreaOutput::Request(HostRequest::OpenPluginDirectory)
        );
    }
}
