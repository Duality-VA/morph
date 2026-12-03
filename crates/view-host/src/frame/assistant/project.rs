//! Plugin-project rows in the Chat timeline (Requirement 16) and the project
//! header above it (Requirement 15).
//!
//! A Project_Event is one short line outside the Step_Summary. An event that
//! carries a diff opens it as a read-only monospace block when pressed.

use iced::widget::{button, column, container, row, scrollable, text};
use iced::{Alignment, Background, Border, Element, Font, Length, Padding};
use view_model::palette::Palette;
use view_model::project::ProjectHeader;
use view_model::project::{ProjectEvent, ProjectEventKind};
use view_model::tokens::{ColorToken, Space as SpaceToken, TextSize};

use crate::assets::Assets;
use crate::frame::assistant::kit::{self, Kind};
use crate::frame::assistant::message::{PanelMessage, ProjectMessage};
use crate::frame::assistant::project_reduce::ProjectControls;
use crate::frame::assistant::screens;
use crate::frame::assistant::state::ChatState;
use crate::frame::assistant::state::ProjectConfirm;
use crate::frame::message::FrameMessage;
use crate::frame::state::FrameState;
use crate::frame::ui::{BOLD, col, px, space};
use view_model::icon::IconName;

/// The longest a diff block grows before it scrolls.
const DIFF_MAX_HEIGHT: f32 = 240.0;

/// The colour a unified-diff line takes: added, removed, or plain.
pub(crate) fn diff_line_tone(line: &str) -> ColorToken {
    if line.starts_with("+++") || line.starts_with("---") || line.starts_with("@@") {
        ColorToken::TextMuted
    } else if line.starts_with('+') {
        ColorToken::Success
    } else if line.starts_with('-') {
        ColorToken::Danger
    } else {
        ColorToken::Text
    }
}

/// The tone of the event's text: failures and reverts stand out, the rest is muted.
fn event_tone(kind: ProjectEventKind) -> ColorToken {
    match kind {
        ProjectEventKind::Saved => ColorToken::Success,
        ProjectEventKind::Removed | ProjectEventKind::Reverted => ColorToken::Warning,
        _ => ColorToken::TextMuted,
    }
}

/// One Project_Event at timeline `position`.
pub(crate) fn event_row<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    position: usize,
    event: &'a ProjectEvent,
    chat: &'a ChatState,
) -> Element<'a, FrameMessage> {
    let label = text(&event.text)
        .size(px(state, TextSize::Sm))
        .color(col(palette, event_tone(event.kind)))
        .width(Length::Fill);

    let Some(diff) = event.diff.as_deref() else {
        return container(label)
            .width(Length::Fill)
            .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
            .into();
    };

    let expanded = chat.expanded_events.contains(&position);
    let chevron = crate::frame::ui::icon_element(
        assets,
        if expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        },
        12.0,
        col(palette, ColorToken::TextMuted),
    );
    let header = button(
        row![chevron, label]
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
    .style(kit::button_style(palette, Kind::Ghost, false))
    .on_press(FrameMessage::Assistant(PanelMessage::Project(
        ProjectMessage::EventPressed(position),
    )));

    let mut group: Vec<Element<'a, FrameMessage>> = vec![header.into()];
    if expanded {
        group.push(diff_block(state, palette, diff));
    }
    column(group).spacing(2.0).into()
}

/// The read-only diff, one coloured monospace line per diff line.
fn diff_block<'a>(
    state: &'a FrameState,
    palette: Palette,
    diff: &'a str,
) -> Element<'a, FrameMessage> {
    let lines = diff.lines().map(|line| {
        text(line)
            .font(Font::MONOSPACE)
            .size(px(state, TextSize::Xs))
            .color(col(palette, diff_line_tone(line)))
            .into()
    });
    container(scrollable(
        column(lines.collect::<Vec<Element<'a, FrameMessage>>>()).width(Length::Fill),
    ))
    .max_height(DIFF_MAX_HEIGHT)
    .width(Length::Fill)
    .padding(Padding {
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
        left: space(SpaceToken::Md),
    })
    .into()
}

/// The project header: `<name> · <status>`, the error count, and the buttons
/// (Requirement 15.2).
pub(crate) fn header<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    project: &'a ProjectHeader,
) -> Element<'a, FrameMessage> {
    let panel = &state.assistant;
    let controls = ProjectControls::of(project, panel.chat.running);
    let send =
        |message: ProjectMessage, enabled: bool| enabled.then_some(PanelMessage::Project(message));
    let mut header: Vec<Element<'a, FrameMessage>> = vec![
        container(
            text(&project.name)
                .size(px(state, TextSize::Md))
                .font(BOLD)
                .wrapping(iced::widget::text::Wrapping::None)
                .color(col(palette, ColorToken::Text)),
        )
        .width(Length::Fill)
        .clip(true)
        .into(),
        kit::icon_button_colored(
            state,
            assets,
            palette,
            IconName::Save,
            "Save",
            send(ProjectMessage::Save, controls.save),
            Kind::Secondary,
            action_color(palette, ColorToken::Success),
        ),
        kit::icon_button_colored(
            state,
            assets,
            palette,
            IconName::Refresh,
            "Revert to the saved version",
            send(ProjectMessage::Revert, controls.revert),
            Kind::Ghost,
            action_color(palette, ColorToken::Accent),
        ),
        kit::icon_button_colored(
            state,
            assets,
            palette,
            IconName::Close,
            "Close project",
            send(ProjectMessage::Close, controls.close),
            Kind::Ghost,
            action_color(palette, ColorToken::Danger),
        ),
    ];
    if !project.ever_saved {
        header.push(kit::icon_button_colored(
            state,
            assets,
            palette,
            IconName::Trash,
            "Discard draft",
            send(ProjectMessage::Discard, controls.discard),
            Kind::Danger,
            action_color(palette, ColorToken::Danger),
        ));
    }

    let mut lines: Vec<Element<'a, FrameMessage>> = vec![
        row(header)
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center)
            .into(),
    ];
    match panel.project_confirm {
        Some(ProjectConfirm::Revert) => lines.push(screens::confirm(
            state,
            palette,
            "Replace the draft with the saved version?".to_owned(),
            "Revert",
            PanelMessage::Project(ProjectMessage::ConfirmRevert),
            PanelMessage::Project(ProjectMessage::CancelDialog),
        )),
        Some(ProjectConfirm::Discard) => lines.push(screens::confirm(
            state,
            palette,
            "Delete this draft? It was never saved.".to_owned(),
            "Discard",
            PanelMessage::Project(ProjectMessage::ConfirmDiscard),
            PanelMessage::Project(ProjectMessage::CancelDialog),
        )),
        None => {}
    }
    if let Some(error) = &panel.landing.error {
        lines.push(
            text(error)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Danger))
                .into(),
        );
    }
    if panel.diagnostics_open {
        lines.push(diagnostics_list(state, palette, &panel.project_diagnostics));
    }

    let tone = match project.status {
        view_model::project::ProjectStatus::Saved => ColorToken::Success,
        view_model::project::ProjectStatus::Draft => ColorToken::TextMuted,
        view_model::project::ProjectStatus::UnsavedChanges => ColorToken::Warning,
    };
    let card = container(column(lines).spacing(space(SpaceToken::Xs)))
        .width(Length::Fill)
        .padding(Padding::from([
            space(SpaceToken::Sm),
            space(SpaceToken::Sm),
        ]))
        // Just an outline: the fieldset sits on the panel, not on its own fill.
        .style(move |_| container::Style {
            background: None,
            border: Border {
                color: col(palette, ColorToken::Border),
                width: 1.0,
                radius: kit::RADIUS.into(),
            },
            ..container::Style::default()
        });
    let legend = container(
        text(project.status.label())
            .size(px(state, TextSize::Xs))
            .color(col(palette, tone)),
    )
    .padding(Padding::from([0.0, 6.0]))
    .style(move |_| container::Style {
        // The panel's own colour, so the border is interrupted invisibly.
        background: Some(Background::Color(col(palette, ColorToken::Surface))),
        ..container::Style::default()
    });
    // Half the legend's height: the card's top border then runs through the
    // middle of the label, like a fieldset legend.
    let shifted = container(card).width(Length::Fill).padding(Padding {
        top: 7.0,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
    });
    iced::widget::stack(vec![
        shifted.into(),
        container(legend)
            .width(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Start)
            .into(),
    ])
    .width(Length::Fill)
    .into()
}

/// A soft action colour: the token blended a quarter towards muted text so it
/// has hue without becoming a bright accent.
fn action_color(palette: Palette, token: ColorToken) -> iced::Color {
    kit::mix(
        col(palette, token),
        col(palette, ColorToken::TextMuted),
        0.25,
    )
}

/// The Draft's Structured_Diagnostics, one monospace line each (Requirement 15.7).
fn diagnostics_list<'a>(
    state: &'a FrameState,
    palette: Palette,
    lines: &'a [String],
) -> Element<'a, FrameMessage> {
    if lines.is_empty() {
        return text("No errors.")
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::TextMuted))
            .into();
    }
    let rows = lines.iter().map(|line| {
        text(line.as_str())
            .font(Font::MONOSPACE)
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::Danger))
            .into()
    });
    container(scrollable(
        column(rows.collect::<Vec<Element<'a, FrameMessage>>>()).width(Length::Fill),
    ))
    .max_height(DIFF_MAX_HEIGHT)
    .width(Length::Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_lines_take_their_tone_from_the_first_character() {
        assert_eq!(diff_line_tone("+added"), ColorToken::Success);
        assert_eq!(diff_line_tone("-gone"), ColorToken::Danger);
        assert_eq!(diff_line_tone("+++ b/init.lua"), ColorToken::TextMuted);
        assert_eq!(diff_line_tone("@@ -1,2 +1,3 @@"), ColorToken::TextMuted);
        assert_eq!(diff_line_tone(" context"), ColorToken::Text);
    }
}
