//! The Primitive_Renderer: turns a Definition into Iced elements.

use std::fmt;

use iced::widget::scrollable::Direction;
use iced::widget::svg::Style as SvgStyle;
use iced::widget::text::Wrapping;
use iced::widget::{
    Space, button, column, container, mouse_area, pick_list, progress_bar, row, rule, scrollable,
    svg, text, text_input, toggler,
};
use iced::{Alignment, Color, Element, Length, Padding};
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
    let axis = info.map_or(Axis::Free, |info| info.axis);
    let node_index = *index;
    *index += 1;

    match definition {
        ViewNode::Column(layout) => {
            let children = layout_children(cx, layout, index);
            column(children)
                .spacing(layout.gap.map_or(0.0, gap))
                .padding(padding_of(layout.padding))
                .align_x(alignment(layout.align))
                .into()
        }
        ViewNode::Row(layout) => {
            let children = layout_children(cx, layout, index);
            row(children)
                .spacing(layout.gap.map_or(0.0, gap))
                .padding(padding_of(layout.padding))
                .align_y(alignment(layout.align))
                .into()
        }
        ViewNode::Container {
            padding,
            tone,
            border,
            child,
            ..
        } => container(node(cx, child, index))
            .padding(padding_of(*padding))
            .style(theme::container_tone(cx.palette, *tone, *border))
            .into(),
        ViewNode::Scrollable {
            id: _,
            direction,
            child,
            ..
        } => {
            let scroll_direction = match direction {
                ScrollDirection::Vertical => Direction::Vertical(scrollable::Scrollbar::default()),
                ScrollDirection::Horizontal => {
                    Direction::Horizontal(scrollable::Scrollbar::default())
                }
            };
            let mut widget = scrollable(node(cx, child, index))
                .direction(scroll_direction)
                .width(Length::Fill)
                .height(Length::Fill);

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
                    Axis::Row => (Length::Fill, Length::Fixed(0.0)),
                    Axis::Column => (Length::Fixed(0.0), Length::Fill),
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
            ..
        } => {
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
            widget.into()
        }
        ViewNode::Icon { name, tone, size } => {
            icon_element(cx, *name, px(cx, *size), col(cx, tone.color()))
        }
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
            ..
        } => {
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
            let content = row(vec![icon_slot, label_slot])
                .spacing(if spaced { gap(SpaceToken::Xs) } else { 0.0 })
                .align_y(Alignment::Center);

            let mut widget = button(content)
                .padding(Padding::from([gap(SpaceToken::Xs), gap(SpaceToken::Sm)]))
                .style(theme::primitive_button(cx.palette, *style));

            if on_press.is_some() {
                let map = cx.map;
                let generation = cx.generation();
                widget = widget.on_press(map(ViewAreaMessage::Pressed {
                    generation,
                    node: node_index,
                }));
            }

            widget.into()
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
        _ => container(
            text("Unsupported primitive")
                .size(px(cx, TextSize::Sm))
                .color(col(cx, Tone::Muted.color())),
        )
        .padding(Padding::from(gap(SpaceToken::Sm)))
        .into(),
    }
}
