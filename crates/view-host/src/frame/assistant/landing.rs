//! The Plugin_Landing: the hub Plugin mode shows when no project is open.
//!
//! `New plugin`, Open and `Make my copy` are Shell actions and need no
//! Connection. There is no composer on this screen; a chat starts once a
//! plugin is open.

use iced::widget::{button, column, container, row, scrollable, text};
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
use crate::frame::ui::{BOLD, col, icon_element, px, space};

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
    let notice = landing
        .error
        .as_deref()
        .map(|error| error_notice(state, palette, error));

    match &landing.dialog {
        Some(LandingDialog::NewPlugin { name, starter }) => {
            if let Some(notice) = notice {
                body.push(notice);
            }
            body.push(new_dialog(state, palette, name, *starter));
        }
        Some(LandingDialog::Fork { source, new_id }) => {
            if let Some(notice) = notice {
                body.push(notice);
            }
            body.push(fork_dialog(state, palette, source, new_id));
        }
        Some(LandingDialog::Delete { id, name }) => {
            if let Some(notice) = notice {
                body.push(notice);
            }
            body.push(delete_dialog(state, palette, id, name));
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
            // The notice sits with the list it describes, not above the header.
            if let Some(notice) = notice {
                body.push(notice);
            }
            body.push(plugin_list(state, assets, palette));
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

/// A full-width notice beside the list, so a refusal reads as part of the hub
/// instead of floating above its header.
fn error_notice<'a>(
    state: &'a FrameState,
    palette: Palette,
    message: &'a str,
) -> Element<'a, FrameMessage> {
    container(
        text(message)
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::Danger))
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
    )
    .width(Length::Fill)
    .padding(Padding::from([
        space(SpaceToken::Xs),
        space(SpaceToken::Sm),
    ]))
    .style(kit::wash_style(palette, ColorToken::Danger))
    .into()
}

/// The plugins in two sections: `Built-in plugins` (Bundled) first, then
/// `My plugins` (Yours and Generated, from the user plugin directory). Each section is one bordered group with a hairline
/// between rows. The header above stays put and this list scrolls, so a long
/// list never pushes `New plugin` out of view.
fn plugin_list<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let (installed, own): (Vec<&PluginRow>, Vec<&PluginRow>) = state
        .assistant
        .landing
        .rows
        .iter()
        .partition(|plugin| plugin.origin == PluginOrigin::Bundled);

    let mut sections: Vec<Element<'a, FrameMessage>> = Vec::new();
    if !installed.is_empty() {
        sections.push(section(
            state,
            assets,
            palette,
            "Built-in plugins",
            "",
            &installed,
        ));
    }
    sections.push(section(
        state,
        assets,
        palette,
        "My plugins",
        "No plugins of your own yet",
        &own,
    ));
    scrollable(
        column(sections)
            .spacing(space(SpaceToken::Lg))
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
    assets: &'a Assets,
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
        count_pill(state, palette, plugins.len()),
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
    for plugin in plugins {
        rows.push(plugin_row(state, assets, palette, plugin));
    }
    column![
        heading,
        column(rows)
            .spacing(space(SpaceToken::Sm))
            .width(Length::Fill)
    ]
    .spacing(space(SpaceToken::Md))
    .into()
}

/// A quiet rounded count beside a section heading: no outline, just a subtle
/// surface so it reads as metadata rather than a control.
fn count_pill<'a>(
    state: &'a FrameState,
    palette: Palette,
    count: usize,
) -> Element<'a, FrameMessage> {
    container(
        text(count.to_string())
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::TextMuted)),
    )
    .padding(Padding::from([1.0, 7.0]))
    .style(move |_| container::Style {
        background: Some(Background::Color(col(palette, ColorToken::SurfaceAlt))),
        border: Border {
            radius: 999.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

/// The width of the delete control, reserved on cards that have none.
const DELETE_SLOT: f32 = 26.0;

/// The most view titles a row shows before summarising the rest with `+N`.
const VIEW_OVERVIEW: usize = 3;

/// One plugin as a card: an icon tile, its name with a `Draft` or `Failed`
/// mark when it needs attention, what it does, its views as chips, and the
/// action (`Open`, or `Fork to edit` for a built-in one).
fn plugin_row<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    plugin: &'a PluginRow,
) -> Element<'a, FrameMessage> {
    // The name fills its line and clips, so a long name cannot push the
    // status marks out of the card.
    let name = container(
        text(&plugin.name)
            .size(px(state, TextSize::Md))
            .font(BOLD)
            .color(col(palette, ColorToken::Text))
            .wrapping(iced::widget::text::Wrapping::None),
    )
    .width(Length::Fill)
    .clip(true);
    let mut top: Vec<Element<'a, FrameMessage>> = vec![name.into()];
    if plugin.unsaved {
        top.push(badge(state, palette, "Unsaved", ColorToken::Warning));
    } else if plugin.has_draft {
        top.push(badge(state, palette, "Draft", ColorToken::Warning));
    }
    if plugin.load == PluginLoad::Failed {
        top.push(badge(state, palette, "Failed", ColorToken::Danger));
    }

    let detail = match plugin
        .description
        .as_deref()
        .filter(|d| !d.trim().is_empty())
    {
        Some(description) => description.to_owned(),
        None if plugin.view_titles.is_empty() => "No views".to_owned(),
        None => String::new(),
    };
    // The action and the delete control share the name's line. Built-in
    // plugins get an empty slot the size of the delete control, so every
    // card's action button lands in the same column.
    let (action_label, message) = row_action(plugin);
    top.push(
        button(
            text(action_label)
                .size(px(state, TextSize::Xs))
                .wrapping(iced::widget::text::Wrapping::None),
        )
        .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
        .style(kit::button_style(palette, Kind::Secondary, false))
        .on_press(FrameMessage::Assistant(project(message)))
        .into(),
    );
    top.push(
        if matches!(plugin.origin, PluginOrigin::Yours | PluginOrigin::Generated) {
            delete_button(assets, palette, plugin)
        } else {
            iced::widget::Space::new()
                .width(Length::Fixed(DELETE_SLOT))
                .into()
        },
    );
    let mut text_column: Vec<Element<'a, FrameMessage>> = vec![
        row(top)
            .spacing(space(SpaceToken::Sm))
            .align_y(Alignment::Center)
            .into(),
    ];
    if !detail.is_empty() {
        text_column.push(
            text(detail)
                .size(px(state, TextSize::Xs))
                .color(col(palette, ColorToken::TextMuted))
                .wrapping(iced::widget::text::Wrapping::Word)
                .into(),
        );
    }
    if !plugin.view_titles.is_empty() {
        text_column.push(view_chips(state, palette, &plugin.view_titles));
    }

    // The plugin's own mark: a small rounded tile, so a card has a left edge
    // to read from.
    let tile = container(icon_element(
        assets,
        IconName::Views,
        18.0,
        col(palette, ColorToken::Accent),
    ))
    .width(Length::Fixed(32.0))
    .height(Length::Fixed(32.0))
    .center_x(Length::Fixed(32.0))
    .center_y(Length::Fixed(32.0))
    .style(move |_| container::Style {
        background: Some(Background::Color(col(palette, ColorToken::SurfaceAlt))),
        border: Border {
            radius: 8.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    });

    let body = row![
        tile,
        column(text_column)
            .spacing(space(SpaceToken::Xs))
            .width(Length::Fill),
    ]
    .spacing(space(SpaceToken::Md))
    .align_y(Alignment::Start)
    .width(Length::Fill);

    let mut lines: Vec<Element<'a, FrameMessage>> = vec![body.into()];
    // A granted permission needs no line: the list stays about the plugin.
    // A pending one keeps its Grant button, since the plugin cannot work
    // without it.
    for permission in plugin
        .permissions
        .iter()
        .filter(|permission| permission.state != PermissionState::Granted)
    {
        lines.push(permission_line(state, palette, &plugin.id, permission));
    }
    container(
        column(lines)
            .spacing(space(SpaceToken::Sm))
            .width(Length::Fill),
    )
    .padding(Padding::from(space(SpaceToken::Md)))
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(col(palette, ColorToken::Surface))),
        border: Border {
            color: col(palette, ColorToken::Border),
            width: 1.0,
            radius: 10.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

/// The trash control on a plugin the user owns; pressing it asks first.
fn delete_button<'a>(
    assets: &'a Assets,
    palette: Palette,
    plugin: &'a PluginRow,
) -> Element<'a, FrameMessage> {
    button(icon_element(
        assets,
        IconName::Trash,
        14.0,
        col(palette, ColorToken::Danger),
    ))
    .padding(Padding::from([6.0, 6.0]))
    .style(kit::button_style(palette, Kind::Ghost, false))
    .on_press(FrameMessage::Assistant(project(ProjectMessage::Delete(
        plugin.id.clone(),
    ))))
    .into()
}

/// A plugin's views at a glance: the first few titles as small chips, and
/// `+N` when there are more. Not interactive.
fn view_chips<'a>(
    state: &'a FrameState,
    palette: Palette,
    titles: &'a [String],
) -> Element<'a, FrameMessage> {
    let chip = |label: String| -> Element<'a, FrameMessage> {
        container(
            text(label)
                .size(px(state, TextSize::Xs))
                .color(col(palette, ColorToken::TextMuted))
                .wrapping(iced::widget::text::Wrapping::None),
        )
        .padding(Padding::from([1.0, 8.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(col(palette, ColorToken::SurfaceAlt))),
            border: Border {
                radius: 999.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
    };
    let mut chips: Vec<Element<'a, FrameMessage>> = titles
        .iter()
        .take(VIEW_OVERVIEW)
        .map(|title| chip(title.clone()))
        .collect();
    let extra = titles.len().saturating_sub(VIEW_OVERVIEW);
    if extra > 0 {
        chips.push(chip(format!("+{extra}")));
    }
    row(chips).spacing(space(SpaceToken::Xs)).into()
}

fn badge<'a>(
    state: &'a FrameState,
    palette: Palette,
    label: impl Into<String>,
    token: ColorToken,
) -> Element<'a, FrameMessage> {
    let label: String = label.into();
    let dot = container(iced::widget::Space::new())
        .width(Length::Fixed(6.0))
        .height(Length::Fixed(6.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(col(palette, token))),
            border: Border {
                radius: 3.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });
    row![
        dot,
        text(label)
            .size(px(state, TextSize::Xs))
            .color(col(palette, token)),
    ]
    .spacing(5.0)
    .align_y(Alignment::Center)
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
    // No outline: the raised surface is enough to lift the dialog off the hub.
    container(column(body).spacing(space(SpaceToken::Md)))
        .width(Length::Fill)
        .padding(space(SpaceToken::Lg))
        .style(kit::card_style(palette, ColorToken::SurfaceAlt, None))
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
            text("Give it a name and pick a starting layout.")
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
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
                row(choices)
                    .spacing(space(SpaceToken::Xs))
                    .width(Length::Fill)
                    .into(),
            ),
            row![
                iced::widget::Space::new().width(Length::Fill),
                text_button(
                    state,
                    palette,
                    "Cancel",
                    Some(project(ProjectMessage::CancelDialog)),
                    Kind::Ghost
                ),
                text_button(state, palette, "Create", create, Kind::Primary),
            ]
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center)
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
            text(format!(
                "Copy {source} as a new plugin; the installed one stays available."
            ))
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
                iced::widget::Space::new().width(Length::Fill),
                text_button(
                    state,
                    palette,
                    "Cancel",
                    Some(project(ProjectMessage::CancelDialog)),
                    Kind::Ghost
                ),
                text_button(state, palette, "Fork", confirm, Kind::Primary),
            ]
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center)
            .into(),
        ],
    )
}

fn delete_dialog<'a>(
    state: &'a FrameState,
    palette: Palette,
    id: &'a str,
    name: &'a str,
) -> Element<'a, FrameMessage> {
    let label = if name.trim().is_empty() { id } else { name };
    dialog_frame(
        palette,
        vec![
            ui::heading(state, palette, "Delete plugin"),
            text(format!(
                "Delete {label}? The plugin's files move to the Trash, so this can be undone."
            ))
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::TextMuted))
            .into(),
            row![
                iced::widget::Space::new().width(Length::Fill),
                text_button(
                    state,
                    palette,
                    "Cancel",
                    Some(project(ProjectMessage::CancelDialog)),
                    Kind::Ghost
                ),
                text_button(
                    state,
                    palette,
                    "Delete",
                    Some(project(ProjectMessage::ConfirmDelete)),
                    Kind::Danger
                ),
            ]
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center)
            .into(),
        ],
    )
}
