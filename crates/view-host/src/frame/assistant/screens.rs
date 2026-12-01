//! The History and Settings screens of the assistant panel.

use iced::widget::{button, column, container, row, scrollable, text, text_input, tooltip};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use view_model::assistant::{Capability, Mode};
use view_model::icon::IconName;
use view_model::palette::Palette;
use view_model::tokens::{ColorToken, Space as SpaceToken, TextSize};

use crate::assets::Assets;
use crate::frame::assistant::kit::{self, Kind, icon_button, icon_text_button, text_button};
use crate::frame::assistant::message::PanelMessage;
use crate::frame::assistant::state::{GrantRow, HistoryRow, PrivacyRow};
use crate::frame::message::FrameMessage;
use crate::frame::state::FrameState;
use crate::frame::ui::{BOLD, col, icon_element, px, space};
use crate::theme;

/// How many Privacy records show before `Show all`.
const PRIVACY_PREVIEW: usize = 5;

/// A muted line of text.
fn muted<'a>(
    state: &'a FrameState,
    palette: Palette,
    value: String,
    size: TextSize,
) -> Element<'a, FrameMessage> {
    text(value)
        .size(px(state, size))
        .color(col(palette, ColorToken::TextMuted))
        .into()
}

/// Single-line text cut at its box instead of wrapping.
fn clipped<'a>(
    state: &'a FrameState,
    palette: Palette,
    value: String,
    size: TextSize,
    token: ColorToken,
    bold: bool,
) -> Element<'a, FrameMessage> {
    let mut line = text(value)
        .size(px(state, size))
        .color(col(palette, token))
        .wrapping(iced::widget::text::Wrapping::None);
    if bold {
        line = line.font(BOLD);
    }
    container(line).width(Length::Fill).clip(true).into()
}

/// A round badge holding an icon, tinted with `token`.
fn icon_tile<'a>(
    assets: &'a Assets,
    palette: Palette,
    icon: IconName,
    token: ColorToken,
) -> Element<'a, FrameMessage> {
    let color = col(palette, token);
    container(icon_element(assets, icon, 14.0, color))
        .width(Length::Fixed(30.0))
        .height(Length::Fixed(30.0))
        .center_x(Length::Fixed(30.0))
        .center_y(Length::Fixed(30.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(kit::tint(color, 0.14))),
            border: Border {
                radius: 15.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// A small group label above a run of rows.
fn group_label<'a>(
    state: &'a FrameState,
    palette: Palette,
    value: &'static str,
) -> Element<'a, FrameMessage> {
    container(
        text(value)
            .size(px(state, TextSize::Xs))
            .font(BOLD)
            .color(col(palette, ColorToken::TextMuted)),
    )
    .padding(Padding {
        top: space(SpaceToken::Xs),
        right: 0.0,
        bottom: 0.0,
        left: 2.0,
    })
    .into()
}

/// A quiet card with an icon and a sentence, for a section with nothing in it.
fn note_card<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    icon: IconName,
    value: &'static str,
) -> Element<'a, FrameMessage> {
    container(
        row![
            icon_element(assets, icon, 16.0, col(palette, ColorToken::TextMuted)),
            text(value)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .width(Length::Fill),
        ]
        .spacing(space(SpaceToken::Sm))
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(space(SpaceToken::Md))
    .style(kit::card_style(
        palette,
        ColorToken::SurfaceAlt,
        Some(ColorToken::Border),
    ))
    .into()
}

/// A centred icon, title and hint for a list with nothing in it.
fn empty<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    icon: IconName,
    title: &'static str,
    hint: &'static str,
) -> Element<'a, FrameMessage> {
    container(
        column![
            icon_element(assets, icon, 28.0, col(palette, ColorToken::TextMuted)),
            text(title)
                .size(px(state, TextSize::Md))
                .font(BOLD)
                .color(col(palette, ColorToken::Text)),
            text(hint)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .align_x(iced::alignment::Horizontal::Center),
        ]
        .spacing(space(SpaceToken::Sm))
        .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([
        space(SpaceToken::Xl) * 2.0,
        space(SpaceToken::Md),
    ]))
    .center_x(Length::Fill)
    .into()
}

/// A confirmation line with a destructive action and a way out.
pub(crate) fn confirm<'a>(
    state: &'a FrameState,
    palette: Palette,
    question: String,
    action: &'static str,
    yes: PanelMessage,
    no: PanelMessage,
) -> Element<'a, FrameMessage> {
    container(
        row![
            text(question)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Text))
                .width(Length::Fill),
            text_button(state, palette, action, Some(yes), Kind::Danger),
            text_button(state, palette, "Cancel", Some(no), Kind::Ghost),
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
    .style(kit::wash_style(palette, ColorToken::Danger))
    .into()
}

/// The History screen: saved Conversations, newest first. A row opens its
/// chat; the icons rename or delete it.
pub(crate) fn history_screen<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let history = &state.assistant.history;
    if history.rows.is_empty() {
        return empty(
            state,
            assets,
            palette,
            IconName::History,
            "No saved chats yet",
            "Your conversations appear here after you send a message.",
        );
    }

    let now = kit::now_ms();
    let mut rows: Vec<Element<'a, FrameMessage>> = Vec::new();
    let mut group = "";
    for entry in &history.rows {
        let label = age_group(entry.changed_at_ms, now);
        if label != group {
            group = label;
            rows.push(group_label(state, palette, label));
        }
        rows.push(
            container(history_row(state, assets, palette, entry, now))
                .width(Length::Fill)
                .padding(Padding::from([
                    space(SpaceToken::Xs),
                    space(SpaceToken::Xs),
                ]))
                .style(kit::card_style(
                    palette,
                    ColorToken::SurfaceAlt,
                    Some(ColorToken::Border),
                ))
                .into(),
        );
    }

    let footer: Element<'a, FrameMessage> = if history.confirming_clear {
        confirm(
            state,
            palette,
            "Delete every saved chat?".to_owned(),
            "Delete all",
            PanelMessage::HistoryClearAll,
            PanelMessage::HistoryClearCancel,
        )
    } else {
        icon_text_button(
            state,
            assets,
            palette,
            IconName::Trash,
            "Clear history",
            Some(PanelMessage::HistoryClearAll),
            Kind::Danger,
        )
    };
    rows.push(
        container(footer)
            .padding(Padding::from([space(SpaceToken::Md), 0.0]))
            .into(),
    );

    scrollable(
        column(rows)
            .spacing(space(SpaceToken::Sm))
            .width(Length::Fill)
            .padding(Padding {
                top: space(SpaceToken::Sm),
                right: space(SpaceToken::Sm),
                bottom: space(SpaceToken::Md),
                left: 0.0,
            }),
    )
    .height(Length::Fill)
    .into()
}

/// The heading a chat last changed `then_ms` falls under, relative to `now`.
fn age_group(then_ms: i64, now: i64) -> &'static str {
    const DAY: i64 = 86_400_000;
    if then_ms <= 0 || now - then_ms >= 7 * DAY {
        "Older"
    } else if now - then_ms >= DAY {
        "Last 7 days"
    } else {
        "Today"
    }
}

fn history_row<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    entry: &'a HistoryRow,
    now: i64,
) -> Element<'a, FrameMessage> {
    let history = &state.assistant.history;
    let Some(id) = entry.id.filter(|_| !entry.damaged) else {
        // A file that could not be read has nothing to open or rename.
        return row![
            icon_tile(assets, palette, IconName::Warning, ColorToken::Warning),
            column![
                clipped(
                    state,
                    palette,
                    "Damaged chat".to_owned(),
                    TextSize::Md,
                    ColorToken::Text,
                    false
                ),
                clipped(
                    state,
                    palette,
                    entry.title.clone(),
                    TextSize::Xs,
                    ColorToken::TextMuted,
                    false
                ),
            ]
            .spacing(2.0)
            .width(Length::Fill),
        ]
        .spacing(space(SpaceToken::Sm))
        .align_y(Alignment::Center)
        .padding(Padding::from([6.0, space(SpaceToken::Sm)]))
        .into();
    };

    if history.confirming == Some(id) {
        return confirm(
            state,
            palette,
            format!("Delete \u{201c}{}\u{201d}?", entry.title),
            "Delete",
            PanelMessage::HistoryDelete(id),
            PanelMessage::HistoryDeleteCancel,
        );
    }

    if let Some((draft_id, draft)) = &history.rename_draft
        && *draft_id == id
    {
        let field = text_input("Chat title", draft)
            .on_input(move |title| {
                FrameMessage::Assistant(PanelMessage::HistoryRenameDraft { id, title })
            })
            .on_submit(FrameMessage::Assistant(PanelMessage::HistoryRename {
                id,
                title: draft.clone(),
            }))
            .size(px(state, TextSize::Sm))
            .padding(Padding::from([6.0, space(SpaceToken::Sm)]))
            .style(theme::text_field(palette, false));
        return row![
            field,
            icon_button(
                state,
                assets,
                palette,
                IconName::Check,
                "Save name",
                Some(PanelMessage::HistoryRename {
                    id,
                    title: draft.clone(),
                }),
                Kind::Ghost,
                false,
            ),
            icon_button(
                state,
                assets,
                palette,
                IconName::Close,
                "Cancel",
                Some(PanelMessage::HistoryRenameCancel),
                Kind::Ghost,
                false,
            ),
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center)
        .padding(Padding::from([2.0, space(SpaceToken::Xs)]))
        .into();
    }

    let mode_icon = match entry.mode {
        Mode::Assist => IconName::Assistant,
        Mode::Plugin => IconName::Code,
    };
    let mut meta = entry.mode.label().to_owned();
    if let Some(plugin) = &entry.project {
        meta.push_str(" \u{b7} ");
        meta.push_str(plugin);
    }
    let when = kit::relative_time(entry.changed_at_ms, now);
    if !when.is_empty() {
        meta.push_str(" \u{b7} ");
        meta.push_str(&when);
    }
    let open = button(
        row![
            icon_tile(assets, palette, mode_icon, ColorToken::Accent),
            column![
                clipped(
                    state,
                    palette,
                    entry.title.clone(),
                    TextSize::Md,
                    ColorToken::Text,
                    false
                ),
                muted(state, palette, meta, TextSize::Xs),
            ]
            .spacing(2.0)
            .width(Length::Fill),
        ]
        .spacing(space(SpaceToken::Sm))
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([6.0, space(SpaceToken::Sm)]))
    .style(kit::button_style(palette, Kind::Ghost, false))
    .on_press(FrameMessage::Assistant(PanelMessage::HistoryOpen(id)));

    row![
        open,
        icon_button(
            state,
            assets,
            palette,
            IconName::Rename,
            "Rename",
            Some(PanelMessage::HistoryRenameDraft {
                id,
                title: entry.title.clone(),
            }),
            Kind::Ghost,
            false,
        ),
        icon_button(
            state,
            assets,
            palette,
            IconName::Trash,
            "Delete",
            Some(PanelMessage::HistoryDelete(id)),
            Kind::Ghost,
            false,
        ),
    ]
    .spacing(2.0)
    .align_y(Alignment::Center)
    .into()
}

/// The Settings screen: Connections, Permissions and Privacy.
pub(crate) fn settings_screen<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let settings = &state.assistant.settings;
    let mut body: Vec<Element<'a, FrameMessage>> = Vec::new();

    if let Some(error) = &settings.error {
        body.push(
            container(
                text(error.clone())
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::Danger)),
            )
            .width(Length::Fill)
            .padding(space(SpaceToken::Sm))
            .style(kit::wash_style(palette, ColorToken::Danger))
            .into(),
        );
    }

    body.push(section(
        state,
        assets,
        palette,
        IconName::Assistant,
        "Connections",
        "The models the assistant talks to.",
    ));
    body.push(connections(state, assets, palette));
    body.push(divider(palette));
    body.push(section(
        state,
        assets,
        palette,
        IconName::Eye,
        "Permissions",
        "Folders where the assistant may act without asking.",
    ));
    body.push(permissions(state, assets, palette));
    body.push(divider(palette));
    body.push(section(
        state,
        assets,
        palette,
        IconName::Search,
        "Privacy",
        "What has left this computer this session.",
    ));
    body.push(privacy(state, assets, palette));

    scrollable(
        column(body)
            .spacing(space(SpaceToken::Md))
            .width(Length::Fill)
            .padding(Padding {
                top: space(SpaceToken::Sm),
                right: space(SpaceToken::Sm),
                bottom: space(SpaceToken::Lg),
                left: 0.0,
            }),
    )
    .height(Length::Fill)
    .into()
}

/// A thin line between two sections.
fn divider<'a>(palette: Palette) -> Element<'a, FrameMessage> {
    container(iced::widget::rule::horizontal(1).style(theme::separator(palette))).into()
}

/// A section's title with its icon and a line saying what it is for.
fn section<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    icon: IconName,
    title: &'static str,
    hint: &'static str,
) -> Element<'a, FrameMessage> {
    column![
        row![
            icon_element(assets, icon, 14.0, col(palette, ColorToken::Accent)),
            text(title)
                .size(px(state, TextSize::Md))
                .font(BOLD)
                .color(col(palette, ColorToken::Text)),
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center),
        text(hint)
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::TextMuted)),
    ]
    .spacing(2.0)
    .padding(Padding::from([0.0, 2.0]))
    .into()
}

fn connections<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let chat = &state.assistant.chat;
    let settings = &state.assistant.settings;
    let mut cards: Vec<Element<'a, FrameMessage>> = Vec::new();

    for connection in &chat.connections {
        let id = connection.id;
        let active = chat.active == Some(id);
        let inner: Element<'a, FrameMessage> = if settings.confirming_remove == Some(id) {
            confirm(
                state,
                palette,
                format!("Remove {}?", connection.label),
                "Remove",
                PanelMessage::ConnectionRemove(id),
                PanelMessage::ConnectionRemoveCancel,
            )
        } else {
            let status: Element<'a, FrameMessage> = if active {
                container(
                    text("Active")
                        .size(px(state, TextSize::Xs))
                        .font(BOLD)
                        .color(col(palette, ColorToken::Accent)),
                )
                .padding(Padding::from([2.0, space(SpaceToken::Sm)]))
                .style(move |_| iced::widget::container::Style {
                    background: Some(iced::Background::Color(kit::tint(
                        col(palette, ColorToken::Accent),
                        0.16,
                    ))),
                    border: iced::Border {
                        radius: 10.0.into(),
                        ..iced::Border::default()
                    },
                    ..iced::widget::container::Style::default()
                })
                .into()
            } else {
                icon_button(
                    state,
                    assets,
                    palette,
                    IconName::Check,
                    "Use this connection",
                    Some(PanelMessage::ConnectionSetActive(id)),
                    Kind::Ghost,
                    false,
                )
            };
            row![
                kit::logo_tile(assets, palette, connection.provider, 36.0),
                column![clipped(
                    state,
                    palette,
                    connection.label.clone(),
                    TextSize::Sm,
                    ColorToken::Text,
                    true
                )]
                .width(Length::Fill),
                status,
                icon_button(
                    state,
                    assets,
                    palette,
                    IconName::Rename,
                    "Edit",
                    Some(PanelMessage::ConnectionEdit(id)),
                    Kind::Ghost,
                    false,
                ),
                icon_button(
                    state,
                    assets,
                    palette,
                    IconName::Trash,
                    "Remove",
                    Some(PanelMessage::ConnectionRemove(id)),
                    Kind::Ghost,
                    false,
                ),
            ]
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center)
            .into()
        };
        cards.push(
            container(inner)
                .width(Length::Fill)
                .padding(Padding::from([
                    space(SpaceToken::Xs),
                    space(SpaceToken::Sm),
                ]))
                .style(kit::card_style(
                    palette,
                    ColorToken::SurfaceAlt,
                    Some(if active {
                        ColorToken::Accent
                    } else {
                        ColorToken::Border
                    }),
                ))
                .into(),
        );
    }
    cards.push(icon_text_button(
        state,
        assets,
        palette,
        IconName::Plus,
        "Add connection",
        Some(PanelMessage::Connect),
        Kind::Secondary,
    ));
    column(cards).spacing(space(SpaceToken::Xs)).into()
}

/// What a Capability lets the assistant do, in words.
fn capability_label(capability: Capability) -> &'static str {
    match capability {
        Capability::ReadListing => "List folders",
        Capability::ReadContents => "Read files",
        Capability::ModifyFiles => "Change files",
        Capability::WritePlugin => "Write plugins",
        Capability::EditDraft => "Edit drafts",
    }
}

/// The last component of a folder path, or the path itself.
fn base_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
}

fn permissions<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let grants = &state.assistant.settings.grants;
    if grants.is_empty() {
        return note_card(
            state,
            assets,
            palette,
            IconName::Folder,
            "No folder is allowed yet. Choose \u{201c}Always for this folder\u{201d} on an approval and it shows up here.",
        );
    }
    let rows: Vec<Element<'a, FrameMessage>> = grants
        .iter()
        .map(|grant| grant_row(state, assets, palette, grant))
        .collect();
    column(rows).spacing(space(SpaceToken::Xs)).into()
}

fn grant_row<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    grant: &'a GrantRow,
) -> Element<'a, FrameMessage> {
    let scope = if grant.persisted {
        "Always"
    } else {
        "This session"
    };
    let line = row![
        icon_tile(assets, palette, IconName::Folder, ColorToken::Accent),
        column![
            clipped(
                state,
                palette,
                base_name(&grant.folder).to_owned(),
                TextSize::Sm,
                ColorToken::Text,
                true,
            ),
            muted(
                state,
                palette,
                format!("{} \u{b7} {scope}", capability_label(grant.capability)),
                TextSize::Xs,
            ),
        ]
        .spacing(2.0)
        .width(Length::Fill),
        icon_button(
            state,
            assets,
            palette,
            IconName::Close,
            "Revoke",
            Some(PanelMessage::RevokeGrant {
                capability: grant.capability,
                folder: grant.folder.clone(),
            }),
            Kind::Ghost,
            false,
        ),
    ]
    .spacing(space(SpaceToken::Sm))
    .align_y(Alignment::Center);

    tooltip(
        container(line)
            .width(Length::Fill)
            .padding(Padding::from([
                space(SpaceToken::Xs),
                space(SpaceToken::Sm),
            ]))
            .style(kit::card_style(
                palette,
                ColorToken::SurfaceAlt,
                Some(ColorToken::Border),
            )),
        text(&grant.folder).size(px(state, TextSize::Sm)),
        tooltip::Position::Top,
    )
    .gap(space(SpaceToken::Xs))
    .padding(space(SpaceToken::Xs))
    .style(theme::tooltip(palette))
    .into()
}

fn privacy<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let settings = &state.assistant.settings;
    if settings.privacy.is_empty() {
        return note_card(
            state,
            assets,
            palette,
            IconName::EyeOff,
            "Nothing has been sent to a model this session. File contents leave this computer only when you ask about them.",
        );
    }

    let mut children: Vec<Element<'a, FrameMessage>> = vec![
        row![
            text(kit::human_bytes(settings.privacy_total))
                .size(px(state, TextSize::Md))
                .font(BOLD)
                .color(col(palette, ColorToken::Text)),
            muted(
                state,
                palette,
                "of file content sent to a model".to_owned(),
                TextSize::Xs,
            ),
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center)
        .padding(Padding::from([
            space(SpaceToken::Xs),
            space(SpaceToken::Sm),
        ]))
        .into(),
    ];

    let shown = if settings.privacy_expanded {
        settings.privacy.len()
    } else {
        PRIVACY_PREVIEW.min(settings.privacy.len())
    };
    for record in settings.privacy.iter().take(shown) {
        children.push(privacy_row(state, assets, palette, record));
    }
    if settings.privacy.len() > PRIVACY_PREVIEW {
        children.push(text_button(
            state,
            palette,
            if settings.privacy_expanded {
                "Show less".to_owned()
            } else {
                format!("Show all {}", settings.privacy.len())
            },
            Some(PanelMessage::PrivacyToggled),
            Kind::Ghost,
        ));
    }
    container(column(children).spacing(space(SpaceToken::Xs)))
        .width(Length::Fill)
        .padding(space(SpaceToken::Xs))
        .style(kit::card_style(
            palette,
            ColorToken::SurfaceAlt,
            Some(ColorToken::Border),
        ))
        .into()
}

fn privacy_row<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    record: &'a PrivacyRow,
) -> Element<'a, FrameMessage> {
    let name = record
        .path
        .as_deref()
        .map_or("Unnamed content", base_name)
        .to_owned();
    let line = row![
        icon_element(
            assets,
            IconName::Document,
            14.0,
            col(palette, ColorToken::TextMuted)
        ),
        column![
            clipped(state, palette, name, TextSize::Sm, ColorToken::Text, false),
            clipped(
                state,
                palette,
                format!("to {}", record.connection),
                TextSize::Xs,
                ColorToken::TextMuted,
                false,
            ),
        ]
        .spacing(2.0)
        .width(Length::Fill),
        muted(state, palette, kit::human_bytes(record.bytes), TextSize::Xs),
    ]
    .spacing(space(SpaceToken::Sm))
    .align_y(Alignment::Center);

    let tip = record.path.clone().unwrap_or_else(|| record.line.clone());
    tooltip(
        container(line)
            .width(Length::Fill)
            .padding(Padding::from([4.0, space(SpaceToken::Sm)])),
        text(tip).size(px(state, TextSize::Sm)),
        tooltip::Position::Top,
    )
    .gap(space(SpaceToken::Xs))
    .padding(space(SpaceToken::Xs))
    .style(theme::tooltip(palette))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_named_by_its_last_component_on_either_platform() {
        assert_eq!(base_name("/home/cryon/Projects/morph"), "morph");
        assert_eq!(base_name("/home/cryon/Projects/morph/"), "morph");
        assert_eq!(base_name("D:\\Projects\\morph"), "morph");
        assert_eq!(base_name("/"), "/");
    }

    #[test]
    fn age_group_uses_the_day_and_week_boundaries() {
        const DAY: i64 = 86_400_000;
        let now = 30 * DAY;

        assert_eq!(age_group(0, now), "Older");
        assert_eq!(age_group(-1, now), "Older");
        assert_eq!(age_group(-DAY, now), "Older");
        assert_eq!(age_group(now - 7 * DAY, now), "Older");
        assert_eq!(age_group(now - 7 * DAY + 1, now), "Last 7 days");
        assert_eq!(age_group(now - DAY, now), "Last 7 days");
        assert_eq!(age_group(now - DAY + 1, now), "Today");
        assert_eq!(age_group(now, now), "Today");
        assert_eq!(age_group(now + DAY, now), "Today");
    }
}
