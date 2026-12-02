//! The Plugin_Landing: where Plugin mode starts when no project is open
//! (Requirements 13 and 14).
//!
//! From top to bottom: the `New plugin` button, the Starter_Prompts, and the
//! plugin list. New, Open and Fork are Shell actions and need no Connection;
//! only a Starter_Prompt sends a Message.

use iced::widget::{button, column, container, row, scrollable, text};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use view_model::icon::IconName;
use view_model::palette::Palette;
use view_model::project::{
    PermissionRow, PermissionState, PluginLoad, PluginOrigin, PluginRow, STARTER_PROMPTS, Starter,
};
use view_model::tokens::{ColorToken, Space as SpaceToken, TextSize};

use crate::assets::Assets;
use crate::frame::assistant::kit::{self, Kind, icon_text_button, text_button};
use crate::frame::assistant::message::{PanelMessage, ProjectMessage};
use crate::frame::assistant::state::LandingDialog;
use crate::frame::assistant::ui;
use crate::frame::message::FrameMessage;
use crate::frame::state::FrameState;
use crate::frame::ui::{BOLD, col, px, space};

/// The Starters the New dialog offers, in display order.
const STARTERS: [Starter; 5] = [
    Starter::Table,
    Starter::Tree,
    Starter::Grid,
    Starter::Cards,
    Starter::Blank,
];

fn project(message: ProjectMessage) -> PanelMessage {
    PanelMessage::Project(message)
}

fn new_name(value: String) -> PanelMessage {
    project(ProjectMessage::NewNameEdited(value))
}

fn fork_id(value: String) -> PanelMessage {
    project(ProjectMessage::ForkIdEdited(value))
}

/// The label of a Starter button.
#[must_use]
pub fn starter_label(starter: Starter) -> &'static str {
    match starter {
        Starter::Table => "Table",
        Starter::Tree => "Tree",
        Starter::Grid => "Grid",
        Starter::Cards => "Cards",
        Starter::Blank => "Blank",
        Starter::Projects => "Projects",
    }
}

/// The row action: `Open` for plugins the user can edit, `Fork to edit` for
/// Bundled ones (Requirement 13.3). A `Failed` plugin keeps `Open` so it can
/// be repaired (Requirement 13.7).
#[must_use]
pub fn row_action(row: &PluginRow) -> (&'static str, ProjectMessage) {
    match row.origin {
        PluginOrigin::Bundled => ("Fork to edit", ProjectMessage::Fork(row.id.clone())),
        PluginOrigin::Yours | PluginOrigin::Generated => {
            ("Open", ProjectMessage::Open(row.id.clone()))
        }
    }
}

/// The landing screen.
pub(crate) fn landing_screen<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let landing = &state.assistant.landing;
    let mut children: Vec<Element<'a, FrameMessage>> = vec![
        container(ui::mode_switch(state, palette)).into(),
        row![
            ui::heading(state, palette, "Plugins"),
            iced::widget::Space::new().width(Length::Fill),
            icon_text_button(
                state,
                assets,
                palette,
                IconName::Plus,
                "New plugin",
                Some(project(ProjectMessage::NewPlugin)),
                Kind::Primary,
            ),
        ]
        .align_y(Alignment::Center)
        .into(),
    ];

    if let Some(error) = &landing.error {
        children.push(
            text(error)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Danger))
                .into(),
        );
    }
    match &landing.dialog {
        Some(LandingDialog::NewPlugin { name, starter }) => {
            children.push(new_dialog(state, palette, name, *starter));
        }
        Some(LandingDialog::Fork { source, new_id }) => {
            children.push(fork_dialog(state, palette, source, new_id));
        }
        None => {}
    }

    children.push(section_label(state, palette, "Try asking"));
    for (index, prompt) in STARTER_PROMPTS.iter().enumerate() {
        children.push(prompt_button(state, palette, index, prompt));
    }

    children.push(section_label(state, palette, "Your plugins"));
    if landing.rows.is_empty() {
        children.push(
            text("No plugins are loaded.")
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
        );
    }
    for plugin in &landing.rows {
        children.push(plugin_row(state, palette, plugin));
    }

    scrollable(
        column(children)
            .spacing(space(SpaceToken::Sm))
            .width(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: space(SpaceToken::Sm),
                bottom: space(SpaceToken::Md),
                left: 0.0,
            }),
    )
    .height(Length::Fill)
    .into()
}

fn section_label<'a>(
    state: &'a FrameState,
    palette: Palette,
    label: &'static str,
) -> Element<'a, FrameMessage> {
    text(label)
        .size(px(state, TextSize::Xs))
        .font(BOLD)
        .color(col(palette, ColorToken::TextMuted))
        .into()
}

fn prompt_button<'a>(
    state: &'a FrameState,
    palette: Palette,
    index: usize,
    prompt: &'static str,
) -> Element<'a, FrameMessage> {
    button(
        text(prompt)
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::Text)),
    )
    .width(Length::Fill)
    .padding(Padding::from([6.0, space(SpaceToken::Md)]))
    .style(kit::button_style(palette, Kind::Secondary, false))
    .on_press(FrameMessage::Assistant(project(
        ProjectMessage::StarterPrompt(index),
    )))
    .into()
}

fn badge<'a>(
    state: &'a FrameState,
    palette: Palette,
    label: &'static str,
    token: ColorToken,
) -> Element<'a, FrameMessage> {
    container(
        text(label)
            .size(px(state, TextSize::Xs))
            .color(col(palette, token)),
    )
    .padding(Padding::from([1.0, 6.0]))
    .style(move |_| container::Style {
        background: Some(Background::Color(kit::tint(col(palette, token), 0.12))),
        border: Border {
            color: kit::tint(col(palette, token), 0.5),
            width: 1.0,
            radius: 4.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn plugin_row<'a>(
    state: &'a FrameState,
    palette: Palette,
    plugin: &'a PluginRow,
) -> Element<'a, FrameMessage> {
    let mut marks: Vec<Element<'a, FrameMessage>> = vec![badge(
        state,
        palette,
        plugin.origin.label(),
        ColorToken::Accent,
    )];
    if plugin.has_draft {
        marks.push(badge(state, palette, "Draft", ColorToken::Warning));
    }
    if plugin.load == PluginLoad::Failed {
        marks.push(badge(state, palette, "Failed", ColorToken::Danger));
    }
    let (label, message) = row_action(plugin);
    let views = if plugin.view_titles.is_empty() {
        "No views".to_owned()
    } else {
        plugin.view_titles.join(", ")
    };
    let mut lines: Vec<Element<'a, FrameMessage>> = vec![
        row![
            text(&plugin.name)
                .size(px(state, TextSize::Md))
                .font(BOLD)
                .color(col(palette, ColorToken::Text)),
            text(&plugin.id)
                .size(px(state, TextSize::Xs))
                .color(col(palette, ColorToken::TextMuted)),
        ]
        .spacing(space(SpaceToken::Sm))
        .align_y(Alignment::Center)
        .into(),
        row(marks).spacing(space(SpaceToken::Xs)).into(),
        text(views)
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::TextMuted))
            .into(),
    ];
    for permission in &plugin.permissions {
        lines.push(permission_line(state, palette, &plugin.id, permission));
    }
    let details = column(lines).spacing(2.0).width(Length::Fill);

    container(
        row![
            details,
            text_button(
                state,
                palette,
                label,
                Some(project(message)),
                Kind::Secondary
            ),
        ]
        .spacing(space(SpaceToken::Sm))
        .align_y(Alignment::Center),
    )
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

/// One Permission of a row: `Asks to: <description>` with `Grant`, or the
/// description with `Revoke` once it is granted (Requirements 47.6 and 47.7).
fn permission_line<'a>(
    state: &'a FrameState,
    palette: Palette,
    plugin: &str,
    permission: &'a PermissionRow,
) -> Element<'a, FrameMessage> {
    let (label, tone, control) = match permission.state {
        PermissionState::Granted => (
            format!("Allowed: {}", permission.description),
            ColorToken::TextMuted,
            ("Revoke", Kind::Ghost, true),
        ),
        PermissionState::Pending => (
            format!("Asks to: {}", permission.description),
            ColorToken::Warning,
            ("Grant", Kind::Secondary, false),
        ),
        PermissionState::Denied => (
            format!("Denied in the project: {}", permission.description),
            ColorToken::TextMuted,
            ("Grant", Kind::Secondary, false),
        ),
    };
    let message = if control.2 {
        ProjectMessage::Revoke {
            plugin: plugin.to_owned(),
            permission: permission.permission.clone(),
        }
    } else {
        ProjectMessage::Grant {
            plugin: plugin.to_owned(),
            permission: permission.permission.clone(),
        }
    };
    row![
        text(label)
            .size(px(state, TextSize::Xs))
            .color(col(palette, tone))
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
            .width(Length::Fill),
        text_button(state, palette, control.0, Some(project(message)), control.1),
    ]
    .spacing(space(SpaceToken::Sm))
    .align_y(Alignment::Center)
    .into()
}

fn dialog_frame<'a>(
    palette: Palette,
    body: Vec<Element<'a, FrameMessage>>,
) -> Element<'a, FrameMessage> {
    container(column(body).spacing(space(SpaceToken::Sm)))
        .width(Length::Fill)
        .padding(space(SpaceToken::Md))
        .style(kit::card_style(
            palette,
            ColorToken::SurfaceAlt,
            Some(ColorToken::Accent),
        ))
        .into()
}

fn new_dialog<'a>(
    state: &'a FrameState,
    palette: Palette,
    name: &'a str,
    starter: Starter,
) -> Element<'a, FrameMessage> {
    let choices = STARTERS.map(|choice| -> Element<'a, FrameMessage> {
        let active = choice == starter;
        button(text(starter_label(choice)).size(px(state, TextSize::Sm)))
            .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
            .style(kit::button_style(palette, Kind::Ghost, active))
            .on_press(FrameMessage::Assistant(project(
                ProjectMessage::StarterChosen(choice),
            )))
            .into()
    });
    let create = (!name.trim().is_empty()).then_some(project(ProjectMessage::ConfirmNew));
    dialog_frame(
        palette,
        vec![
            ui::heading(state, palette, "New plugin"),
            ui::labelled(
                state,
                palette,
                "Name",
                ui::field(state, palette, "Name", name, false, new_name),
            ),
            ui::labelled(
                state,
                palette,
                "Starter",
                row(choices).spacing(space(SpaceToken::Xs)).into(),
            ),
            row![
                text_button(state, palette, "Create", create, Kind::Primary),
                text_button(
                    state,
                    palette,
                    "Cancel",
                    Some(project(ProjectMessage::CancelDialog)),
                    Kind::Ghost
                ),
            ]
            .spacing(space(SpaceToken::Xs))
            .into(),
        ],
    )
}

fn fork_dialog<'a>(
    state: &'a FrameState,
    palette: Palette,
    source: &'a str,
    new_id: &'a str,
) -> Element<'a, FrameMessage> {
    let confirm = (!new_id.trim().is_empty()).then_some(project(ProjectMessage::ConfirmFork));
    dialog_frame(
        palette,
        vec![
            ui::heading(state, palette, "Fork to edit"),
            text(format!("Copy {source} so you can change it."))
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
            ui::labelled(
                state,
                palette,
                "Id of the copy",
                ui::field(state, palette, "Id", new_id, false, fork_id),
            ),
            row![
                text_button(state, palette, "Fork", confirm, Kind::Primary),
                text_button(
                    state,
                    palette,
                    "Cancel",
                    Some(project(ProjectMessage::CancelDialog)),
                    Kind::Ghost
                ),
            ]
            .spacing(space(SpaceToken::Xs))
            .into(),
        ],
    )
}
