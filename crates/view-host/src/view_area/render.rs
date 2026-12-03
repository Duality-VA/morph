//! The Primitive_Renderer: turns a Definition into Iced elements.

use std::fmt;

use iced::widget::scrollable::Direction;
use iced::widget::svg::Style as SvgStyle;
use iced::widget::text::Wrapping;
use iced::widget::{
    Space, button, column, container, mouse_area, pick_list, progress_bar, row, rule, scrollable,
    svg, text, text_input, toggler, tooltip,
};
use iced::{Alignment, Color, Element, Length, Padding};
use view_model::layout::{Length as SizeLength, MaxWidth, Sizing};
use view_model::node::{Align, ButtonStyle, Layout, ScrollDirection, SelectOption, ViewNode};
use view_model::palette::Palette;
use view_model::tokens::{
    ColorToken, Density, FontScale, Space as SpaceToken, SurfaceTone, TextSize, Tone, Weight,
    row_height_px, space_px, text_px,
};

use crate::assets::Assets;
use crate::frame::ui::BOLD;
use crate::theme;
use crate::view_area::analysis::{Analysis, Axis, Substitution};
use crate::view_area::drafts::{DraftValue, Drafts};
use crate::view_area::{TemplateSlot, ViewAreaMessage};

/// The render context shared by every node of one Definition.
pub(crate) struct Cx<'a, 'b, M> {
    /// The resolved palette.
    pub palette: Palette,
    /// The current font scale.
    pub scale: FontScale,
    /// The frame density, for a template's fixed size inside a scrollable.
    pub density: Density,
    /// The embedded assets and cached icon handles.
    pub assets: &'a Assets,
    /// The Definition's stored analysis, when one exists.
    pub analysis: Option<&'a Analysis>,
    /// The current drafts.
    pub drafts: &'a Drafts,
    /// Maps a view-area message into the application's message type.
    pub map: &'a dyn Fn(ViewAreaMessage) -> M,
    /// The optional template renderer supplied by the application.
    pub templates: Option<&'b TemplateSlot<'a, M>>,
    /// The thumbnails the Shell decoded, for `ui.image`.
    pub thumbs: &'a dyn crate::template::ThumbLookup,
    /// The application label of each Role, for Open_With tooltips.
    pub roles: &'a dyn crate::template::RoleLookup,
}

impl<M> Cx<'_, '_, M> {
    /// The current Definition generation, or zero when there is none.
    pub(crate) fn generation(&self) -> u64 {
        self.analysis.map_or(0, |analysis| analysis.generation)
    }
}

/// One select option borrowed from the Definition, with a label for `pick_list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice<'a> {
    /// The definition option.
    pub option: &'a SelectOption,
}

impl fmt::Display for Choice<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.option.label)
    }
}

fn px<M>(cx: &Cx<'_, '_, M>, size: TextSize) -> f32 {
    f32::from(text_px(size, cx.scale))
}

fn gap(space: SpaceToken) -> f32 {
    f32::from(space_px(space))
}

fn col<M>(cx: &Cx<'_, '_, M>, token: ColorToken) -> Color {
    theme::color(cx.palette.get(token))
}

fn alignment(align: Align) -> Alignment {
    match align {
        Align::Start => Alignment::Start,
        Align::Center => Alignment::Center,
        Align::End => Alignment::End,
    }
}

pub(crate) fn icon_element<'a, M: Clone + 'a>(
    cx: &Cx<'a, '_, M>,
    name: view_model::icon::IconName,
    size: f32,
    color: Color,
) -> Element<'a, M> {
    svg(cx.assets.icon_handle(name))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_, _| SvgStyle { color: Some(color) })
        .into()
}

fn view_icon_element<'a, M: Clone + 'a>(
    cx: &Cx<'a, '_, M>,
    icon: &view_model::icon::ViewIcon,
    size: f32,
    color: Color,
) -> Element<'a, M> {
    match icon {
        view_model::icon::ViewIcon::Host(name) => icon_element(cx, *name, size, color),
        view_model::icon::ViewIcon::Asset { bytes, .. } => {
            let widget = svg(iced::widget::svg::Handle::from_memory(bytes.to_vec()))
                .width(Length::Fixed(size))
                .height(Length::Fixed(size));
            // A colourful plugin icon keeps its own colours; a monochrome
            // one takes the tone like a host icon.
            if icon.tinted() {
                widget
                    .style(move |_, _| SvgStyle { color: Some(color) })
                    .into()
            } else {
                widget.into()
            }
        }
    }
}

fn empty_slot<'a, M: Clone + 'a>() -> Element<'a, M> {
    Space::new()
        .width(Length::Fixed(0.0))
        .height(Length::Fixed(0.0))
        .into()
}

/// The MOR-24 placeholder a Template_Node that is not drawn uses.
fn template_box<'a, M: Clone + 'a>(cx: &Cx<'a, '_, M>, definition: &ViewNode) -> Element<'a, M> {
    let kind = match definition {
        ViewNode::Table(_) => "Table",
        ViewNode::Tree(_) => "Tree",
        _ => "Grid",
    };
    container(
        text(format!("{kind} template"))
            .size(px(cx, TextSize::Sm))
            .color(col(cx, Tone::Muted.color())),
    )
    .padding(Padding::from(gap(SpaceToken::Sm)))
    .style(theme::container_tone(
        cx.palette,
        SurfaceTone::Surface,
        true,
    ))
    .into()
}

/// The Iced length a layout token maps to (Requirement 26.1): `fill`,
/// `shrink`, or `FillPortion(1..=12)`.
#[must_use]
pub fn iced_length(length: SizeLength) -> Length {
    match length {
        SizeLength::Fill => Length::Fill,
        SizeLength::Shrink => Length::Shrink,
        SizeLength::Portion(share) => Length::FillPortion(u16::from(share.get())),
    }
}

/// The width and height a node is drawn with once the substitutions of
/// `fixes` are applied (Requirement 26.6).
///
/// A `fill` or portion inside a scrollable on that axis becomes `shrink`, and
/// a portion whose parent does not share the axis becomes `fill`.
#[must_use]
pub fn resolved_lengths(size: Sizing, fixes: &[Substitution]) -> (Length, Length) {
    let width = if fixes.contains(&Substitution::FillInHorizontalScroll) {
        Length::Shrink
    } else if fixes.contains(&Substitution::PortionOffAxis(Axis::Row)) {
        Length::Fill
    } else {
        iced_length(size.width)
    };
    let height = if fixes.contains(&Substitution::FillInVerticalScroll) {
        Length::Shrink
    } else if fixes.contains(&Substitution::PortionOffAxis(Axis::Column)) {
        Length::Fill
    } else {
        iced_length(size.height)
    };
    (width, height)
}

/// The largest width a `max_width` token allows, in logical pixels. It does
/// not scale with the font-scale setting.
#[must_use]
pub fn max_width_px(token: MaxWidth) -> f32 {
    token.px() as f32
}

/// The widget's own width and height, or `None` where the Definition set
/// nothing and the widget keeps the size it has today.
fn lengths_if_set(size: Sizing, fixes: &[Substitution]) -> (Option<Length>, Option<Length>) {
    let (width, height) = resolved_lengths(size, fixes);
    let set = |requested: SizeLength, resolved: Length| {
        (requested != SizeLength::Shrink || resolved != Length::Shrink).then_some(resolved)
    };
    (set(size.width, width), set(size.height, height))
}

fn spread(align: Option<Align>) -> bool {
    matches!(align, Some(Align::Center | Align::End))
}

/// The tooltip text of a button whose action opens a link or an entry with an
/// application, or `None` for any other button (Requirements 37.4 and 49.4).
///
/// A link shows its full URI. An Open_With button names the application the
/// Role resolves to, or says that none is configured.
#[must_use]
pub fn action_tip_text(
    action: &view_model::action::Action,
    roles: &dyn crate::template::RoleLookup,
) -> Option<String> {
    use view_model::action::{ActionRoute, HostAction};
    match action.route() {
        ActionRoute::Host(HostAction::OpenUri { uri }) => Some(uri),
        ActionRoute::Host(HostAction::OpenWith { role, .. }) => Some(match roles.label(role) {
            Some(display) => format!("Open in {display}"),
            None => format!("No {} configured", role.as_str()),
        }),
        _ => None,
    }
}

fn action_tip<'a, M: Clone + 'a>(
    cx: &Cx<'a, '_, M>,
    action: Option<&view_model::action::Action>,
) -> Option<Element<'a, M>> {
    let text_value = action_tip_text(action?, cx.roles)?;
    Some(
        container(
            text(text_value)
                .size(px(cx, TextSize::Sm))
                .wrapping(Wrapping::WordOrGlyph),
        )
        .max_width(360.0)
        .into(),
    )
}

/// The part of the template render context an image slot reads.
fn template_ctx<'a, M>(cx: &Cx<'a, '_, M>) -> crate::template::RenderCtx<'a> {
    crate::template::RenderCtx {
        assets: cx.assets,
        palette: cx.palette,
        density: cx.density,
        scale: cx.scale,
        zone: view_model::format::FixedOffset::UTC,
        focus: crate::frame::state::FocusRegion::ViewArea,
        captures_input: false,
        now_ms: 0,
        scraping: false,
        thumbs: cx.thumbs,
        roles: &crate::template::NoRoles,
    }
}

fn padding_of(value: Option<SpaceToken>) -> Padding {
    Padding::from(value.map_or(0.0, gap))
}

fn layout_children<'a, M: Clone + 'a>(
    cx: &Cx<'a, '_, M>,
    layout: &'a Layout,
    index: &mut u32,
) -> Vec<Element<'a, M>> {
    layout
        .children
        .iter()
        .map(|child| node(cx, child, index))
        .collect()
}

/// Renders one Definition node, advancing the pre-order index.
///
/// The widget structure depends only on the variant and the number of
/// children: each variant always emits the same wrapper set, so a property
/// change keeps every Iced widget state in place.
pub(crate) fn node<'a, M: Clone + 'a>(
    cx: &Cx<'a, '_, M>,
    definition: &'a ViewNode,
    index: &mut u32,
) -> Element<'a, M> {
    let info = cx
        .analysis
        .and_then(|analysis| analysis.nodes.get(*index as usize));
    let widget_id = info.and_then(|info| info.widget_id.clone());
    let draft = info.is_some_and(|info| info.draft);
    let substitution = info.and_then(|info| info.substitution);
    let fixes: &[Substitution] = info.map_or(&[], |info| info.layout.as_slice());
    let axis = info.map_or(Axis::Free, |info| info.axis);
    let node_index = *index;
    *index += 1;

    match definition {
        ViewNode::Column(layout) => {
            let children = layout_children(cx, layout, index);
            let (width, height) = lengths_if_set(layout.size, fixes);
            let main_aligned =
                spread(layout.align_y) && !fixes.contains(&Substitution::AlignYInShrinkingColumn);
            let mut widget = column(children)
                .spacing(layout.gap.map_or(0.0, gap))
                .padding(padding_of(layout.padding))
                .align_x(alignment(layout.align_x.unwrap_or(layout.align)));
            // An unset size keeps the one the children give the column.
            if let Some(width) = width {
                widget = widget.width(width);
            }
            if main_aligned {
                widget = widget.height(Length::Shrink);
            } else if let Some(height) = height {
                widget = widget.height(height);
            }
            if let Some(token) = layout.max_width
                && !fixes.contains(&Substitution::MaxWidthInHorizontalScroll)
            {
                widget = widget.max_width(max_width_px(token));
            }
            if main_aligned {
                // The column keeps its own size; the wrapper takes the space
                // the Definition asked for and places the column in it.
                container(widget)
                    .height(height.unwrap_or(Length::Fill))
                    .align_y(iced::alignment::Vertical::from(alignment(
                        layout.align_y.unwrap_or(Align::Start),
                    )))
                    .into()
            } else {
                widget.into()
            }
        }
        ViewNode::Row(layout) => {
            let children = layout_children(cx, layout, index);
            let (width, height) = lengths_if_set(layout.size, fixes);
            let main_aligned =
                spread(layout.align_x) && !fixes.contains(&Substitution::AlignXInShrinkingRow);
            let max_width = layout
                .max_width
                .filter(|_| !fixes.contains(&Substitution::MaxWidthInHorizontalScroll));
            let wrapped = main_aligned || max_width.is_some();
            let mut widget = row(children)
                .spacing(layout.gap.map_or(0.0, gap))
                .padding(padding_of(layout.padding))
                .align_y(alignment(layout.align_y.unwrap_or(layout.align)));
            if wrapped {
                widget = widget.width(Length::Shrink);
            } else if let Some(width) = width {
                widget = widget.width(width);
            }
            if let Some(height) = height {
                widget = widget.height(height);
            }
            if wrapped {
                // A row has no maximum width or main-axis alignment of its
                // own, so a container around it supplies both.
                let mut wrapper = container(widget).width(width.unwrap_or(Length::Fill));
                if let Some(token) = max_width {
                    wrapper = wrapper.max_width(max_width_px(token));
                }
                if main_aligned {
                    wrapper = wrapper.align_x(iced::alignment::Horizontal::from(alignment(
                        layout.align_x.unwrap_or(Align::Start),
                    )));
                }
                wrapper.into()
            } else {
                widget.into()
            }
        }
        ViewNode::Container {
            padding,
            tone,
            border,
            child,
            size,
            align_x,
            align_y,
            max_width,
            radius,
        } => {
            let (width, height) = lengths_if_set(*size, fixes);
            let mut widget = container(node(cx, child, index))
                .padding(padding_of(*padding))
                .style(theme::container_tone_rounded(
                    cx.palette, *tone, *border, *radius,
                ));
            if let Some(width) = width {
                widget = widget.width(width);
            }
            if let Some(height) = height {
                widget = widget.height(height);
            }
            if let Some(token) = max_width {
                widget = widget.max_width(max_width_px(*token));
            }
            if let Some(align) = align_x {
                widget = widget.align_x(iced::alignment::Horizontal::from(alignment(*align)));
            }
            if let Some(align) = align_y {
                widget = widget.align_y(iced::alignment::Vertical::from(alignment(*align)));
            }
            widget.into()
        }
        ViewNode::Scrollable {
            id: _,
            direction,
            child,
            size,
        } => {
            let scroll_direction = match direction {
                ScrollDirection::Vertical => Direction::Vertical(scrollable::Scrollbar::default()),
                ScrollDirection::Horizontal => {
                    Direction::Horizontal(scrollable::Scrollbar::default())
                }
            };
            // A scrollable fills its parent unless the Definition sizes it.
            let (width, height) = lengths_if_set(*size, fixes);
            let mut widget = scrollable(node(cx, child, index))
                .direction(scroll_direction)
                // Embed the scrollbar so it does not cover the last column of
                // a list or the status letter at the end of a row.
                .spacing(4.0)
                .width(width.unwrap_or(Length::Fill))
                .height(height.unwrap_or(Length::Fill));

            if let Some(id) = widget_id {
                widget = widget.id(id);

                let map = cx.map;
                let generation = cx.generation();
                widget = widget.on_scroll(move |viewport| {
                    let offset = viewport.absolute_offset();
                    map(ViewAreaMessage::Scrolled {
                        generation,
                        node: node_index,
                        x: offset.x,
                        y: offset.y,
                    })
                });
            }

            widget.into()
        }
        ViewNode::Spacer { grow } => {
            // A growing spacer on a scroll axis is zeroed on that axis only;
            // the other axis keeps its normal behaviour (Requirement 2.4).
            let zeroed = substitution.and_then(|substitution| match substitution {
                Substitution::SpacerOnScrollAxis(zeroed) => Some(zeroed),
                _ => None,
            });
            let (mut width, mut height) = if *grow {
                match axis {
                    Axis::Row => (Length::Fill, Length::Shrink),
                    Axis::Column => (Length::Shrink, Length::Fill),
                    Axis::Free => (Length::Fill, Length::Fill),
                }
            } else {
                let md = gap(SpaceToken::Md);
                match axis {
                    Axis::Row => (Length::Fixed(md), Length::Fixed(0.0)),
                    Axis::Column => (Length::Fixed(0.0), Length::Fixed(md)),
                    Axis::Free => (Length::Fixed(md), Length::Fixed(md)),
                }
            };

            if let Some(zeroed) = zeroed {
                match zeroed {
                    Axis::Row => width = Length::Fixed(0.0),
                    _ => height = Length::Fixed(0.0),
                }
            }

            Space::new().width(width).height(height).into()
        }
        ViewNode::Divider => {
            let separator: Element<'a, M> = if axis == Axis::Row {
                rule::vertical(1.0)
                    .style(theme::separator(cx.palette))
                    .into()
            } else {
                rule::horizontal(1.0)
                    .style(theme::separator(cx.palette))
                    .into()
            };
            separator
        }
        ViewNode::Text {
            value,
            size,
            tone,
            weight,
            wrap,
            sizing,
        } => {
            let (width, height) = lengths_if_set(*sizing, fixes);
            let mut widget = text(value.as_str())
                .size(px(cx, *size))
                .color(col(cx, tone.color()))
                .wrapping(
                    if *wrap && substitution != Some(Substitution::WrapInHorizontalScroll) {
                        Wrapping::Word
                    } else {
                        Wrapping::None
                    },
                );
            if *weight == Weight::Bold {
                widget = widget.font(BOLD);
            }
            if let Some(width) = width {
                widget = widget.width(width);
            }
            if let Some(height) = height {
                widget = widget.height(height);
            }
            widget.into()
        }
        ViewNode::Icon {
            name,
            asset,
            tone,
            size,
        } => match asset {
            Some(asset) => view_icon_element(cx, asset, px(cx, *size), col(cx, tone.color())),
            None => icon_element(cx, *name, px(cx, *size), col(cx, tone.color())),
        },
        ViewNode::Badge { label, tone } => container(
            text(label.as_str())
                .size(px(cx, TextSize::Xs))
                .color(col(cx, tone.color())),
        )
        .padding(Padding::from([1.0, gap(SpaceToken::Xs)]))
        .style(theme::badge(cx.palette, *tone))
        .into(),
        ViewNode::Progress { value, tone } => progress_bar(0.0..=1.0, value.as_f64() as f32)
            .length(Length::Fill)
            .style(theme::tone_progress(cx.palette, *tone))
            .into(),
        ViewNode::Button {
            label,
            icon: icon_name,
            style,
            on_press,
            size,
        } => {
            let (width, height) = lengths_if_set(*size, fixes);
            let icon_slot: Element<'a, M> = match icon_name {
                Some(name) => {
                    let color = if *style == ButtonStyle::Primary {
                        col(cx, ColorToken::OnAccent)
                    } else {
                        col(cx, ColorToken::Text)
                    };
                    icon_element(cx, *name, px(cx, TextSize::Md), color)
                }
                None => empty_slot(),
            };
            let label_text = label.as_deref().unwrap_or("");
            let label_slot: Element<'a, M> = text(label_text).size(px(cx, TextSize::Md)).into();

            // The empty slot keeps the row's structure stable across property
            // changes (Requirement 2.7); the spacing applies only when both
            // slots have content, so a missing icon or label never shifts the
            // other.
            let spaced = icon_name.is_some() && !label_text.is_empty();
            // A button that starts an application names it after the label,
            // so the person sees what will open before pressing, not only in
            // the tooltip. The slot is always present to keep the row stable.
            let app_slot: Element<'a, M> =
                match on_press.as_ref().and_then(|action| match action.route() {
                    view_model::action::ActionRoute::Host(
                        view_model::action::HostAction::OpenWith { role, .. },
                    ) => cx.roles.label(role),
                    _ => None,
                }) {
                    Some(display) => {
                        let ink = if *style == ButtonStyle::Primary {
                            col(cx, ColorToken::OnAccent)
                        } else {
                            col(cx, ColorToken::TextMuted)
                        };
                        text(format!("\u{b7} {display}"))
                            .size(px(cx, TextSize::Md))
                            .color(Color { a: 0.75, ..ink })
                            .into()
                    }
                    None => empty_slot(),
                };
            let content = row(vec![icon_slot, label_slot, app_slot])
                .spacing(if spaced { gap(SpaceToken::Xs) } else { 0.0 })
                .align_y(Alignment::Center);

            let mut widget = button(content)
                .padding(Padding::from([gap(SpaceToken::Xs), gap(SpaceToken::Sm)]))
                .style(theme::primitive_button(cx.palette, *style));
            if let Some(width) = width {
                widget = widget.width(width);
            }
            if let Some(height) = height {
                widget = widget.height(height);
            }

            if on_press.is_some() {
                let map = cx.map;
                let generation = cx.generation();
                widget = widget.on_press(map(ViewAreaMessage::Pressed {
                    generation,
                    node: node_index,
                }));
            }

            match action_tip(cx, on_press.as_ref()) {
                Some(tip) => tooltip(widget, tip, tooltip::Position::Bottom)
                    .gap(gap(SpaceToken::Xs))
                    .padding(gap(SpaceToken::Xs))
                    .style(theme::tooltip(cx.palette))
                    .into(),
                None => widget.into(),
            }
        }
        ViewNode::Input {
            id,
            value,
            placeholder,
            on_change,
            on_submit,
        } => {
            let shown = if draft {
                match cx.drafts.shown(id) {
                    Some(DraftValue::Text(text)) => text.as_str(),
                    _ => value.as_str(),
                }
            } else {
                value.as_str()
            };

            let mut widget = text_input(placeholder.as_deref().unwrap_or(""), shown)
                .padding(Padding::from([4.0, gap(SpaceToken::Sm)]))
                .size(px(cx, TextSize::Md))
                .width(Length::Fill)
                .style(theme::text_field(cx.palette, false));

            if let Some(widget_id) = widget_id {
                widget = widget.id(widget_id);
            }

            // A submit-only input is still editable: `on_input` is attached
            // whenever either action exists, so Iced draws the field disabled
            // only when neither does (Requirement 4.5).
            if on_change.is_some() || on_submit.is_some() {
                let map = cx.map;
                let generation = cx.generation();
                let node = node_index;
                widget = widget.on_input(move |value| {
                    map(ViewAreaMessage::Edited {
                        generation,
                        node,
                        value: DraftValue::Text(value),
                    })
                });
            }

            if on_submit.is_some() {
                let map = cx.map;
                let generation = cx.generation();
                widget = widget.on_submit(map(ViewAreaMessage::Submitted {
                    generation,
                    node: node_index,
                }));
            }

            widget.into()
        }
        ViewNode::Toggle {
            id,
            label,
            value,
            on_toggle,
        } => {
            let shown = if draft {
                match cx.drafts.shown(id) {
                    Some(DraftValue::Bool(value)) => *value,
                    _ => *value,
                }
            } else {
                *value
            };

            let map = cx.map;
            let generation = cx.generation();
            let node = node_index;
            let mut widget = toggler(shown)
                .size(px(cx, TextSize::Lg))
                .text_size(px(cx, TextSize::Md))
                .spacing(gap(SpaceToken::Sm));

            if on_toggle.is_some() {
                widget = widget.on_toggle(move |value| {
                    map(ViewAreaMessage::Edited {
                        generation,
                        node,
                        value: DraftValue::Bool(value),
                    })
                });
            }

            let label_element: Element<'a, M> = text(label.as_str())
                .size(px(cx, TextSize::Md))
                .color(col(cx, Tone::Default.color()))
                .into();
            let label_element: Element<'a, M> = if on_toggle.is_some() {
                mouse_area(label_element)
                    .on_press((cx.map)(ViewAreaMessage::Edited {
                        generation: cx.generation(),
                        node: node_index,
                        value: DraftValue::Bool(!shown),
                    }))
                    .into()
            } else {
                label_element
            };

            row![widget, label_element]
                .spacing(gap(SpaceToken::Xs))
                .align_y(Alignment::Center)
                .into()
        }
        ViewNode::Select {
            id,
            options,
            value,
            on_select: _,
        } => {
            let chosen = if draft {
                match cx.drafts.shown(id) {
                    Some(DraftValue::Choice(choice)) => Some(choice.as_str()),
                    _ => value.as_deref(),
                }
            } else {
                value.as_deref()
            };

            let choices: Vec<Choice<'a>> = options.iter().map(|option| Choice { option }).collect();
            let selected_index =
                chosen.and_then(|chosen| options.iter().position(|option| option.value == chosen));
            let selected = selected_index.and_then(|index| choices.get(index).cloned());

            let map = cx.map;
            let generation = cx.generation();
            let pick = pick_list(choices, selected, move |choice: Choice<'a>| {
                map(ViewAreaMessage::Edited {
                    generation,
                    node: node_index,
                    value: DraftValue::Choice(choice.option.value.clone()),
                })
            })
            .padding(Padding::from([4.0, gap(SpaceToken::Sm)]))
            .text_size(px(cx, TextSize::Md))
            .width(Length::Fill);

            match widget_id {
                Some(widget_id) => container(pick).id(widget_id).into(),
                None => pick.into(),
            }
        }
        ViewNode::Table(_) | ViewNode::Tree(_) | ViewNode::Grid(_) | ViewNode::Cards(_) => {
            let first = cx
                .analysis
                .is_none_or(|analysis| analysis.template == Some(node_index));

            if !first {
                return template_box(cx, definition);
            }

            match cx.templates {
                Some(templates) => {
                    let element = templates(definition);
                    match substitution {
                        Some(Substitution::TemplateInVerticalScroll) => container(element)
                            .width(Length::Fill)
                            .height(Length::Fixed(24.0 * f32::from(row_height_px(cx.density))))
                            .into(),
                        Some(Substitution::TemplateInHorizontalScroll) => container(element)
                            .width(Length::Fixed(640.0))
                            .height(Length::Fill)
                            .into(),
                        _ => element,
                    }
                }
                None => template_box(cx, definition),
            }
        }
        ViewNode::Image(image) => {
            let side = image.size.px();
            let known = image.entry.as_ref().filter(|id| cx.thumbs.known(id));
            let slot: Element<'a, M> = match known {
                // A known entry shows its thumbnail, or the image icon in the
                // same square until it is decoded.
                Some(id) => crate::template::thumbs::image_slot(
                    Some(id),
                    view_model::icon::IconName::Image,
                    side,
                    &template_ctx(cx),
                    col(cx, Tone::Muted.color()),
                ),
                // An id the session does not know draws an empty box of the
                // same size (Requirement 36.3).
                None => container("")
                    .width(Length::Fixed(f32::from(side)))
                    .height(Length::Fixed(f32::from(side)))
                    .style(theme::container_tone_rounded(
                        cx.palette,
                        SurfaceTone::None,
                        true,
                        None,
                    ))
                    .into(),
            };
            let (width, height) = lengths_if_set(image.sizing, fixes);
            if width.is_none() && height.is_none() {
                slot
            } else {
                let mut wrapper = container(slot);
                if let Some(width) = width {
                    wrapper = wrapper.width(width);
                }
                if let Some(height) = height {
                    wrapper = wrapper.height(height);
                }
                wrapper.into()
            }
        }
        _ => container(
            text("Unsupported primitive")
                .size(px(cx, TextSize::Sm))
                .color(col(cx, Tone::Muted.color())),
        )
        .padding(Padding::from(gap(SpaceToken::Sm)))
        .into(),
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU8;

    use proptest::prelude::*;

    use super::*;

    fn length() -> impl Strategy<Value = SizeLength> {
        prop_oneof![
            Just(SizeLength::Fill),
            Just(SizeLength::Shrink),
            (1_u8..=12).prop_map(|share| SizeLength::Portion(
                NonZeroU8::new(share).expect("a share of 1 to 12")
            )),
        ]
    }

    fn fixes() -> impl Strategy<Value = Vec<Substitution>> {
        proptest::collection::vec(
            prop_oneof![
                Just(Substitution::FillInHorizontalScroll),
                Just(Substitution::FillInVerticalScroll),
                Just(Substitution::PortionOffAxis(Axis::Row)),
                Just(Substitution::PortionOffAxis(Axis::Column)),
                Just(Substitution::AlignYInShrinkingColumn),
                Just(Substitution::MaxWidthInHorizontalScroll),
            ],
            0..6,
        )
    }

    // Feature: plugin-mode, Property 19: Layout props never panic and map within bounds
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        /// Portions map to `FillPortion(1..=12)` and nothing else, and every
        /// substitution lands on a length the axis can take.
        #[test]
        fn lengths_map_within_bounds(width in length(), height in length(), fixes in fixes()) {
            for requested in [width, height] {
                match iced_length(requested) {
                    Length::FillPortion(share) => prop_assert!((1..=12).contains(&share)),
                    Length::Fill | Length::Shrink => {}
                    other => prop_assert!(false, "{other:?} is not a layout token"),
                }
            }
            let (resolved_width, resolved_height) =
                resolved_lengths(Sizing { width, height }, &fixes);
            for resolved in [resolved_width, resolved_height] {
                prop_assert!(matches!(
                    resolved,
                    Length::Fill | Length::Shrink | Length::FillPortion(1..=12)
                ));
            }
            if fixes.contains(&Substitution::FillInHorizontalScroll) {
                prop_assert_eq!(resolved_width, Length::Shrink);
            }
            if fixes.contains(&Substitution::FillInVerticalScroll) {
                prop_assert_eq!(resolved_height, Length::Shrink);
            }
            if !fixes.contains(&Substitution::FillInHorizontalScroll)
                && fixes.contains(&Substitution::PortionOffAxis(Axis::Row))
            {
                prop_assert_eq!(resolved_width, Length::Fill);
            }
            if fixes.is_empty() {
                prop_assert_eq!(resolved_width, iced_length(width));
                prop_assert_eq!(resolved_height, iced_length(height));
            }
        }
    }

    #[test]
    fn max_width_tokens_are_exactly_the_four_pixel_widths() {
        let widths: Vec<f32> = [MaxWidth::Sm, MaxWidth::Md, MaxWidth::Lg, MaxWidth::Xl]
            .into_iter()
            .map(max_width_px)
            .collect();
        assert_eq!(widths, [320.0, 480.0, 640.0, 960.0]);
    }

    #[test]
    fn an_unset_size_changes_nothing_and_an_explicit_one_applies() {
        assert_eq!(lengths_if_set(Sizing::default(), &[]), (None, None));
        let sized = Sizing {
            width: SizeLength::Fill,
            height: SizeLength::Portion(NonZeroU8::new(2).expect("two")),
        };
        assert_eq!(
            lengths_if_set(sized, &[]),
            (Some(Length::Fill), Some(Length::FillPortion(2)))
        );
        // A fill the host has to shrink is still applied, as `shrink`.
        assert_eq!(
            lengths_if_set(sized, &[Substitution::FillInHorizontalScroll]).0,
            Some(Length::Shrink)
        );
    }
}
