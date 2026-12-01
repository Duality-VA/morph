//! Plugin-project rows in the Chat timeline (Requirement 16).
//!
//! A Project_Event is one short line outside the Step_Summary. An event that
//! carries a diff opens it as a read-only monospace block when pressed.

use iced::widget::{button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Font, Length, Padding};
use view_model::palette::Palette;
use view_model::project::{ProjectEvent, ProjectEventKind};
use view_model::tokens::{ColorToken, Space as SpaceToken, TextSize};

use crate::assets::Assets;
use crate::frame::assistant::kit::{self, Kind};
use crate::frame::assistant::message::{PanelMessage, ProjectMessage};
use crate::frame::assistant::state::ChatState;
use crate::frame::message::FrameMessage;
use crate::frame::state::FrameState;
use crate::frame::ui::{col, px, space};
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
