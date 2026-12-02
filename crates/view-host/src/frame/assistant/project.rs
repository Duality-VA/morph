//! Plugin-project rows in the Chat timeline (Requirement 16) and the project
//! header above it (Requirement 15).
//!
//! A Project_Event is one short line outside the Step_Summary. An event that
//! carries a diff opens it as a read-only monospace block when pressed.

use iced::widget::{button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Font, Length, Padding};
use view_model::palette::Palette;
use view_model::project::ProjectHeader;
use view_model::project::{ProjectEvent, ProjectEventKind};
use view_model::tokens::{ColorToken, Space as SpaceToken, TextSize};

use crate::assets::Assets;
use crate::frame::assistant::kit::{self, Kind, text_button};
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
    palette: Palette,
    project: &'a ProjectHeader,
) -> Element<'a, FrameMessage> {
    let panel = &state.assistant;
    let controls = ProjectControls::of(project, panel.chat.running);
    let send =
        |message: ProjectMessage, enabled: bool| enabled.then_some(PanelMessage::Project(message));
    let status_tone = match project.status {
        view_model::project::ProjectStatus::Saved => ColorToken::Success,
        view_model::project::ProjectStatus::Draft => ColorToken::TextMuted,
        view_model::project::ProjectStatus::UnsavedChanges => ColorToken::Warning,
    };
    let errors = if project.errors == 0 {
        "0 errors".to_owned()
    } else {
        format!("{} errors", project.errors)
    };
    let chevron = if panel.diagnostics_open {
        "\u{25be}"
    } else {
        "\u{25b8}"
    };

    let title = row![
        text(&project.name)
            .size(px(state, TextSize::Md))
            .font(BOLD)
            .color(col(palette, ColorToken::Text)),
        text(format!("\u{b7} {}", project.status.label()))
            .size(px(state, TextSize::Sm))
            .color(col(palette, status_tone)),
        iced::widget::Space::new().width(Length::Fill),
        text_button(
            state,
            palette,
            format!("{errors} {chevron}"),
            Some(PanelMessage::Project(ProjectMessage::ShowDiagnostics)),
            if project.errors == 0 {
                Kind::Ghost
            } else {
                Kind::Danger
            },
        ),
    ]
    .spacing(space(SpaceToken::Xs))
    .align_y(Alignment::Center);

    let mut buttons: Vec<Element<'a, FrameMessage>> = vec![
        text_button(
            state,
            palette,
            "Save",
            send(ProjectMessage::Save, controls.save),
            Kind::Primary,
        ),
        text_button(
            state,
            palette,
            "Revert",
            send(ProjectMessage::Revert, controls.revert),
            Kind::Secondary,
        ),
        text_button(
            state,
            palette,
            "Close project",
            send(ProjectMessage::Close, controls.close),
            Kind::Secondary,
        ),
    ];
    if !project.ever_saved {
        buttons.push(text_button(
            state,
            palette,
            "Discard draft",
            send(ProjectMessage::Discard, controls.discard),
            Kind::Danger,
        ));
    }

    let warning = match project.status {
        view_model::project::ProjectStatus::Saved => None,
        view_model::project::ProjectStatus::Draft => Some("This plugin has not been saved yet."),
        view_model::project::ProjectStatus::UnsavedChanges => {
            Some("This plugin has changes that are not saved.")
        }
    };

    let mut lines: Vec<Element<'a, FrameMessage>> = vec![
        title.into(),
        row(buttons).spacing(space(SpaceToken::Xs)).into(),
    ];
    if let Some(warning) = warning {
        lines.push(
            text(warning)
                .size(px(state, TextSize::Xs))
                .color(col(palette, ColorToken::Warning))
                .into(),
        );
    }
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

    container(column(lines).spacing(space(SpaceToken::Xs)))
        .width(Length::Fill)
        .padding(Padding::from([
            space(SpaceToken::Sm),
            space(SpaceToken::Sm),
        ]))
        .style(kit::card_style(
            palette,
            ColorToken::SurfaceAlt,
            Some(ColorToken::Border),
        ))
        .into()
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
