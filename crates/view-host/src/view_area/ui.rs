//! The state renderer and the widget-operation task for restore operations.

use iced::widget::scrollable::AbsoluteOffset;
use iced::widget::{Space, button, column, container, text};
use iced::{Alignment, Background, Color, Element, Length, Padding, Task, widget};
use view_model::node::ButtonStyle;
use view_model::tokens::SurfaceTone;

use crate::frame::ui::BOLD;
use crate::theme;
use crate::view_area::ViewAreaMessage;
use crate::view_area::analysis::RenderNote;
use crate::view_area::memory::RestoreOp;
use crate::view_area::model::{ViewAreaState, first_line_capped};
use crate::view_area::overflow::OverflowGuard;
use crate::view_area::render::{self, Cx};

/// A colour helper.
fn col<M>(cx: &Cx<'_, '_, M>, token: view_model::tokens::ColorToken) -> Color {
    theme::color(cx.palette.get(token))
}

/// A scaled text size.
fn px<M>(cx: &Cx<'_, '_, M>, size: view_model::tokens::TextSize) -> f32 {
    f32::from(view_model::tokens::text_px(size, cx.scale))
}

/// A spacing token in pixels.
fn space(token: view_model::tokens::Space) -> f32 {
    f32::from(view_model::tokens::space_px(token))
}

fn centred<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

fn background<'a, M: Clone + 'a>(cx: &Cx<'a, '_, M>) -> Element<'a, M> {
    let fill = col(cx, view_model::tokens::ColorToken::Background);
    container(Space::new().width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| iced::widget::container::Style {
            background: Some(Background::Color(fill)),
            ..iced::widget::container::Style::default()
        })
        .into()
}

fn action_button<'a, M: Clone + 'a>(
    cx: &Cx<'a, '_, M>,
    label: &'a str,
    style: ButtonStyle,
    message: ViewAreaMessage,
) -> Element<'a, M> {
    let map = cx.map;
    button(text(label).size(px(cx, view_model::tokens::TextSize::Md)))
        .padding(Padding::from([
            space(view_model::tokens::Space::Xs),
            space(view_model::tokens::Space::Sm),
        ]))
        .style(theme::primitive_button(cx.palette, style))
        .on_press(map(message))
        .into()
}

/// Renders one resolved View_Area_State.
pub(crate) fn render<'a, M: Clone + 'a>(
    state: ViewAreaState<'a>,
    cx: &Cx<'a, '_, M>,
    definition: Option<&'a view_model::node::ViewNode>,
) -> Element<'a, M> {
    let content: Element<'a, M> = match state {
        ViewAreaState::Blank => background(cx),
        ViewAreaState::Loading => {
            let refresh = render::icon_element(
                cx,
                view_model::icon::IconName::Refresh,
                px(cx, view_model::tokens::TextSize::Lg),
                col(cx, view_model::tokens::ColorToken::TextMuted),
            );
            centred(
                column![
                    refresh,
                    text("Loading…")
                        .size(px(cx, view_model::tokens::TextSize::Md))
                        .color(col(cx, view_model::tokens::ColorToken::TextMuted)),
                ]
                .spacing(space(view_model::tokens::Space::Sm))
                .align_x(Alignment::Center),
            )
        }
        ViewAreaState::Empty => centred(
            text("This folder is empty")
                .size(px(cx, view_model::tokens::TextSize::Md))
                .color(col(cx, view_model::tokens::ColorToken::TextMuted)),
        ),
        ViewAreaState::NoMatches { filter } => {
            let clear = action_button(
                cx,
                "Clear filter",
                ButtonStyle::Secondary,
                ViewAreaMessage::ClearFilter,
            );
            centred(
                column![
                    text(format!("No items match \"{filter}\""))
                        .size(px(cx, view_model::tokens::TextSize::Md))
                        .color(col(cx, view_model::tokens::ColorToken::TextMuted)),
                    clear,
                ]
                .spacing(space(view_model::tokens::Space::Sm))
                .align_x(Alignment::Center),
            )
        }
        ViewAreaState::CannotOpen { message } => {
            let warning = render::icon_element(
                cx,
                view_model::icon::IconName::Warning,
                px(cx, view_model::tokens::TextSize::Xl),
                col(cx, view_model::tokens::ColorToken::Warning),
            );
            centred(
                column![
                    warning,
                    text(message)
                        .size(px(cx, view_model::tokens::TextSize::Md))
                        .color(col(cx, view_model::tokens::ColorToken::Text)),
                ]
                .spacing(space(view_model::tokens::Space::Sm))
                .align_x(Alignment::Center),
            )
        }
        ViewAreaState::ViewFailed(failure) => {
            let mut title = text(failure.plugin_name.as_str())
                .size(px(cx, view_model::tokens::TextSize::Lg))
                .font(BOLD)
                .color(col(cx, view_model::tokens::ColorToken::Text));
            if failure.plugin_name.is_empty() {
                title = text("View failed")
                    .size(px(cx, view_model::tokens::TextSize::Lg))
                    .font(BOLD)
                    .color(col(cx, view_model::tokens::ColorToken::Text));
            }
            let reason = first_line_capped(&failure.reason, 200);
            let buttons = iced::widget::row![
                action_button(cx, "Retry", ButtonStyle::Primary, ViewAreaMessage::Retry),
                action_button(
                    cx,
                    "Use default explorer",
                    ButtonStyle::Secondary,
                    ViewAreaMessage::UseDefaultExplorer
                ),
                action_button(cx, "Details", ButtonStyle::Ghost, ViewAreaMessage::Details),
            ]
            .spacing(space(view_model::tokens::Space::Sm))
            .align_y(Alignment::Center);

            let card = container(
                column![
                    title,
                    text(failure.view_title.as_str())
                        .size(px(cx, view_model::tokens::TextSize::Sm))
                        .color(col(cx, view_model::tokens::ColorToken::TextMuted)),
                    text(reason)
                        .size(px(cx, view_model::tokens::TextSize::Md))
                        .color(col(cx, view_model::tokens::ColorToken::Text)),
                    buttons,
                ]
                .spacing(space(view_model::tokens::Space::Sm)),
            )
            .width(Length::Fill)
            .max_width(420.0)
            .padding(Padding::from(space(view_model::tokens::Space::Lg)))
            .style(theme::container_tone(
                cx.palette,
                SurfaceTone::Surface,
                true,
            ));

            centred(card)
        }
        ViewAreaState::NoViews { plugin_dir } => {
            let mut children: Vec<Element<'a, M>> = vec![
                text("No views available for this folder")
                    .size(px(cx, view_model::tokens::TextSize::Md))
                    .color(col(cx, view_model::tokens::ColorToken::TextMuted))
                    .into(),
            ];

            if let Some(dir) = plugin_dir {
                children.push(
                    text(dir)
                        .size(px(cx, view_model::tokens::TextSize::Sm))
                        .color(col(cx, view_model::tokens::ColorToken::TextMuted))
                        .into(),
                );
                children.push(action_button(
                    cx,
                    "Open plugin folder",
                    ButtonStyle::Ghost,
                    ViewAreaMessage::OpenPluginDirectory,
                ));
            }

            centred(
                column(children)
                    .spacing(space(view_model::tokens::Space::Sm))
                    .align_x(Alignment::Center),
            )
        }
        ViewAreaState::Content { more_pages } => {
            let mut children: Vec<Element<'a, M>> = Vec::new();
            if more_pages {
                let accent = col(cx, view_model::tokens::ColorToken::Accent);
                children.push(
                    container(Space::new().width(Length::Fill).height(Length::Fixed(2.0)))
                        .width(Length::Fill)
                        .style(move |_| iced::widget::container::Style {
                            background: Some(Background::Color(accent)),
                            ..iced::widget::container::Style::default()
                        })
                        .into(),
                );
            }

            let content: Element<'a, M> = match definition {
                Some(definition) => {
                    let mut index = 0;
                    let rendered = render::node(cx, definition, &mut index);
                    Element::new(OverflowGuard::new(rendered, cx.generation(), cx.map))
                }
                None => background(cx),
            };
            children.push(content);

            column(children)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        }
    };

    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .into()
}

/// Maps restore operations to Iced widget operations.
pub fn restore_task<M: Send + 'static>(ops: Vec<RestoreOp>) -> Task<M> {
    let tasks = ops
        .into_iter()
        .map(|op| match op {
            RestoreOp::Focus { id } => {
                let widget_id = widget::Id::from(format!("morph.view.{}", id.as_str()));
                Task::batch([
                    iced::widget::operation::focus::<M>(widget_id.clone()),
                    iced::widget::operation::move_cursor_to_end::<M>(widget_id),
                ])
            }
            RestoreOp::ScrollTo { id, x, y } => {
                let widget_id = widget::Id::from(format!("morph.view.{}", id.as_str()));
                iced::widget::operation::scroll_to::<M>(widget_id, AbsoluteOffset { x, y })
            }
        })
        .collect::<Vec<_>>();

    Task::batch(tasks)
}

/// The text of an overflow note.
pub(crate) fn overflow_note() -> RenderNote {
    RenderNote {
        kind: crate::view_area::analysis::RenderNoteKind::Overflow,
        message: "The view's content is larger than the view area and is clipped; make the root a scrollable or a template".to_owned(),
    }
}
