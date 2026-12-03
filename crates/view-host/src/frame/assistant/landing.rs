//! The Plugin_Landing: the hub Plugin mode shows when no project is open.
//!
//! `New plugin`, Open and `Make my copy` are Shell actions and need no
//! Connection. There is no composer on this screen; a chat starts once a
//! plugin is open.

use iced::widget::{button, column, container, row, rule, scrollable, text};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use view_model::icon::IconName;
use view_model::palette::Palette;
use view_model::project::{
    PermissionRow, PermissionState, PluginLoad, PluginOrigin, PluginRow, Starter,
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
use crate::theme;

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

/// The Plugin_Landing: the hub Plugin mode shows while no project is open.
///
/// A centred column holds the title, the `New plugin` action and the list of
/// plugins; choosing one brings it into scope. A New or Make-my-copy dialog
/// replaces the column while it is open. There is no composer here: a chat
/// starts once a plugin is open.
pub(crate) fn landing_screen<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let landing = &state.assistant.landing;
    let mut body: Vec<Element<'a, FrameMessage>> = Vec::new();

    if let Some(error) = &landing.error {
        body.push(
            text(error)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Danger))
                .into(),
        );
    }
    match &landing.dialog {
        Some(LandingDialog::NewPlugin { name, starter }) => {
            body.push(new_dialog(state, palette, name, *starter));
        }
        Some(LandingDialog::Fork { source, new_id }) => {
            body.push(fork_dialog(state, palette, source, new_id));
        }
        None => {
            body.push(hub_header(state, assets, palette));
            body.push(
                container(icon_text_button(
                    state,
                    assets,
                    palette,
                    IconName::Plus,
                    "New plugin",
                    Some(project(ProjectMessage::NewPlugin)),
                    Kind::Primary,
                ))
                .center_x(Length::Fill)
                .into(),
            );
            body.push(starter_prompts(state, palette));
            body.push(plugin_list(state, palette));
        }
    }

    container(
        container(
            column(body)
                .spacing(space(SpaceToken::Md))
                .width(Length::Fill),
        )
        .max_width(HUB_WIDTH)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .padding(Padding::from([
        space(SpaceToken::Sm),
        space(SpaceToken::Md),
    ]))
    .into()
}

/// The widest the hub's column grows on a wide panel.
const HUB_WIDTH: f32 = 400.0;

/// The icon, the title and one short line.
fn hub_header<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    column![
        ui::hero_icon(assets, palette, 40.0),
        text("Build a view for any folder")
            .size(px(state, TextSize::Md))
            .font(BOLD)
            .color(col(palette, ColorToken::Text)),
        text("Create a plugin, or start from an existing one.")
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::TextMuted)),
    ]
    .spacing(space(SpaceToken::Xs))
    .align_x(Alignment::Center)
    .width(Length::Fill)
    .into()
}

/// The plugins in two sections: `Your plugins` (Yours and Generated) and
/// `Installed` (Bundled). Each section is one bordered group with a hairline
/// between rows. The header above stays put and this list scrolls, so a long
/// list never pushes `New plugin` out of view.
fn plugin_list<'a>(state: &'a FrameState, palette: Palette) -> Element<'a, FrameMessage> {
    let (installed, own): (Vec<&PluginRow>, Vec<&PluginRow>) = state
        .assistant
        .landing
        .rows
        .iter()
        .partition(|plugin| plugin.origin == PluginOrigin::Bundled);

    let mut sections: Vec<Element<'a, FrameMessage>> = vec![section(
        state,
        palette,
        "Your plugins",
        "No plugins of your own yet",
        &own,
    )];
    if !installed.is_empty() {
        sections.push(section(state, palette, "Installed", "", &installed));
    }
    scrollable(
        column(sections)
            .spacing(space(SpaceToken::Md))
            .width(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: space(SpaceToken::Sm),
                bottom: 0.0,
                left: 0.0,
            }),
    )
    .height(Length::Shrink)
    .into()
}

/// One section: a heading with the plugin count, then a bordered group.
fn section<'a>(
    state: &'a FrameState,
    palette: Palette,
    title: &'static str,
    empty: &'static str,
    plugins: &[&'a PluginRow],
) -> Element<'a, FrameMessage> {
    let heading = row![
        text(title)
            .size(px(state, TextSize::Sm))
            .font(BOLD)
            .color(col(palette, ColorToken::Text)),
        text(plugins.len().to_string())
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::TextMuted)),
    ]
    .spacing(space(SpaceToken::Xs))
    .align_y(Alignment::Center);

    let mut rows: Vec<Element<'a, FrameMessage>> = Vec::new();
    if plugins.is_empty() {
        rows.push(
            container(
                text(empty)
                    .size(px(state, TextSize::Xs))
                    .color(col(palette, ColorToken::TextMuted)),
            )
            .padding(Padding::from([
                space(SpaceToken::Sm),
                space(SpaceToken::Sm),
            ]))
            .into(),
        );
    }
    for (index, plugin) in plugins.iter().enumerate() {
        if index > 0 {
            rows.push(rule::horizontal(1).style(theme::separator(palette)).into());
        }
        rows.push(plugin_row(state, palette, plugin));
    }
    column![
        heading,
        container(column(rows).width(Length::Fill))
            .width(Length::Fill)
            .padding(2.0)
            .style(kit::card_style(
                palette,
                ColorToken::Surface,
                Some(ColorToken::Border),
            )),
    ]
    .spacing(space(SpaceToken::Xs))
    .into()
}

/// The Starter_Prompts, each a one-press way to start a Plugin-mode chat.
fn starter_prompts<'a>(state: &'a FrameState, palette: Palette) -> Element<'a, FrameMessage> {
    let mut list: Vec<Element<'a, FrameMessage>> = Vec::new();
    for (index, prompt) in view_model::project::STARTER_PROMPTS.iter().enumerate() {
        list.push(
            button(
                text(*prompt)
                    .size(px(state, TextSize::Xs))
                    .color(col(palette, ColorToken::TextMuted)),
            )
            .width(Length::Fill)
            .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
            .style(kit::button_style(palette, Kind::Ghost, false))
            .on_press(FrameMessage::Assistant(project(
                ProjectMessage::StarterPrompt(index),
            )))
            .into(),
        );
    }
    column(list).spacing(2.0).width(Length::Fill).into()
}

/// One plugin: its name, with a `Draft` or `Failed` mark when it needs
/// attention, and one line on what it does. A click opens it, or asks to copy
/// it when it is installed with Morph.
/// The longest description a row shows, in characters.
const DETAIL_CHARS: usize = 56;

/// `text` cut to `limit` characters with an ellipsis, or unchanged when short.
fn shorten(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let cut: String = text.chars().take(limit.saturating_sub(1)).collect();
    format!("{}\u{2026}", cut.trim_end())
}

fn plugin_row<'a>(
    state: &'a FrameState,
    palette: Palette,
    plugin: &'a PluginRow,
) -> Element<'a, FrameMessage> {
    let mut top: Vec<Element<'a, FrameMessage>> = vec![
        text(&plugin.name)
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::Text))
            .into(),
        text(plugin.id.clone())
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::TextMuted))
            .into(),
        badge(state, palette, plugin.origin.label(), ColorToken::TextMuted),
    ];
    if plugin.unsaved {
        top.push(badge(state, palette, "Unsaved", ColorToken::Warning));
    } else if plugin.has_draft {
        top.push(badge(state, palette, "Draft", ColorToken::Warning));
    }
    if plugin.load == PluginLoad::Failed {
        top.push(badge(state, palette, "Failed", ColorToken::Danger));
    }
    let (action_label, message) = row_action(plugin);

    let detail = match plugin
        .description
        .as_deref()
        .filter(|d| !d.trim().is_empty())
    {
        Some(description) => description.to_owned(),
        None if plugin.view_titles.is_empty() => "No views".to_owned(),
        None => plugin.view_titles.join(" \u{b7} "),
    };
    // One line, so every row has the same height: long text ends in an ellipsis.
    let bottom = row![
        container(
            text(shorten(&detail, DETAIL_CHARS))
                .size(px(state, TextSize::Xs))
                .color(col(palette, ColorToken::TextMuted))
                .wrapping(iced::widget::text::Wrapping::None),
        )
        .width(Length::Fill)
        .clip(true),
        text(action_label)
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::Accent))
            .wrapping(iced::widget::text::Wrapping::None),
    ]
    .spacing(space(SpaceToken::Xs))
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let line = button(
        column![
            row(top)
                .spacing(space(SpaceToken::Sm))
                .align_y(Alignment::Center),
            bottom,
        ]
        .spacing(2.0)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Padding::from([
        space(SpaceToken::Sm),
        space(SpaceToken::Sm),
    ]))
    .style(kit::button_style(palette, Kind::Ghost, false))
    .on_press(FrameMessage::Assistant(project(message)));

    let mut lines: Vec<Element<'a, FrameMessage>> = vec![line.into()];
    for permission in &plugin.permissions {
        lines.push(permission_line(state, palette, &plugin.id, permission));
    }
    column(lines).width(Length::Fill).into()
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
            ui::heading(state, palette, "Make my copy"),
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
