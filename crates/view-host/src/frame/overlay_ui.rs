//! The frame's overlay layers: dialogs, notifications and the diagnostics drawer.

use iced::widget::text::Wrapping;
use iced::widget::{Space, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length, Padding};
use view_model::format::date;
use view_model::palette::Palette;
use view_model::tokens::{ColorToken, Space as SpaceToken, TextSize, Tone};

use crate::assets::Assets;
use crate::frame::diagnostics::{self, DiagnosticsPanel};
use crate::frame::dialog::{
    self, ConfirmDialog, Dialog, GrantDialog, NameDialog, OpenUriDialog, OpenWithDialog,
};
use crate::frame::message::{FrameMessage, NotificationMessage};
use crate::frame::state::FrameState;
use crate::frame::ui::{BOLD, col, icon_element, px, space};
use crate::theme;

/// The widget id of the open dialog's name field.
pub(crate) const DIALOG_NAME_ID: &str = "morph.dialog-name";

/// The dialog card for the open dialog.
pub(crate) fn dialog_card<'a>(
    state: &'a FrameState,
    palette: Palette,
    _assets: &'a Assets,
    dialog: &'a Dialog,
) -> Element<'a, FrameMessage> {
    let title = text(dialog.title())
        .size(px(state, TextSize::Lg))
        .font(BOLD)
        .color(col(palette, ColorToken::Text));

    let mut body: Vec<Element<'a, FrameMessage>> = Vec::new();
    match dialog {
        Dialog::NewFolder(name) | Dialog::NewFile(name) | Dialog::Rename(name) => {
            body.extend(name_body(state, palette, name));
        }
        Dialog::DeletePermanently(confirm) | Dialog::NoTrash(confirm) => {
            body.extend(delete_body(state, palette, dialog, confirm));
        }
        Dialog::OpenUri(open) => {
            body.extend(open_uri_body(state, palette, open));
        }
        Dialog::OpenWith(open) => {
            body.extend(open_with_body(state, palette, open));
        }
        Dialog::GrantPermission(grant) => {
            body.extend(grant_body(state, palette, grant));
        }
    }

    let cancel = button(text("Cancel").size(px(state, TextSize::Md)))
        .padding(Padding::from([
            space(SpaceToken::Xs),
            space(SpaceToken::Sm),
        ]))
        .style(theme::primitive_button(
            palette,
            view_model::node::ButtonStyle::Secondary,
        ))
        .on_press(FrameMessage::Dialog(dialog::DialogMessage::Cancel));

    let enabled = dialog::confirm_enabled(dialog);
    // The label takes its colour from the button style, so a disabled confirm
    // is drawn muted instead of forcing the enabled accent colour.
    let confirm = button(text(dialog.confirm_label()).size(px(state, TextSize::Md)))
        .padding(Padding::from([
            space(SpaceToken::Xs),
            space(SpaceToken::Sm),
        ]))
        .style({
            type StyleFn = dyn Fn(&iced::Theme, button::Status) -> button::Style;
            let style: Box<StyleFn> = if dialog.is_delete() {
                Box::new(theme::danger_button(palette))
            } else {
                Box::new(theme::primitive_button(
                    palette,
                    view_model::node::ButtonStyle::Primary,
                ))
            };
            style
        })
        .on_press_maybe(enabled.then_some(FrameMessage::Dialog(dialog::DialogMessage::Submit)));

    let buttons = row![Space::new().width(Length::Fill), cancel, confirm]
        .spacing(space(SpaceToken::Sm))
        .align_y(Alignment::Center);

    let mut children: Vec<Element<'a, FrameMessage>> = vec![title.into()];
    children.extend(body);
    children.push(buttons.into());

    container(column(children).spacing(space(SpaceToken::Sm)))
        .width(Length::Fixed(400.0))
        .padding(Padding::from(space(SpaceToken::Lg)))
        .style(theme::dialog_card(palette))
        .into()
}

fn name_body<'a>(
    state: &'a FrameState,
    palette: Palette,
    name: &'a NameDialog,
) -> Vec<Element<'a, FrameMessage>> {
    let input = text_input("", &name.text)
        .id(iced::widget::Id::new(DIALOG_NAME_ID))
        .on_input(|text| FrameMessage::Dialog(dialog::DialogMessage::NameChanged(text)))
        .on_submit(FrameMessage::Dialog(dialog::DialogMessage::Submit))
        .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
        .style(theme::text_field(palette, name.error.is_some()))
        .width(Length::Fill)
        .size(px(state, TextSize::Md));

    let error = text(name.error.as_deref().unwrap_or(""))
        .size(px(state, TextSize::Sm))
        .color(col(palette, ColorToken::Danger));

    vec![input.into(), error.into()]
}

/// The body of the dialog that asks before a link is opened: the plugin's
/// name and the full URI in wrapping text, so the user can read all of it
/// (Requirement 37.5).
fn open_uri_body<'a>(
    state: &'a FrameState,
    palette: Palette,
    open: &'a OpenUriDialog,
) -> Vec<Element<'a, FrameMessage>> {
    let mut children: Vec<Element<'a, FrameMessage>> = vec![
        text(format!("{} wants to open:", open.plugin_name))
            .size(px(state, TextSize::Md))
            .color(col(palette, ColorToken::Text))
            .wrapping(Wrapping::Word)
            .into(),
        container(scrollable(
            text(open.uri.clone())
                .size(px(state, TextSize::Sm))
                .font(iced::Font::MONOSPACE)
                .color(col(palette, ColorToken::Text))
                .wrapping(Wrapping::WordOrGlyph)
                .width(Length::Fill),
        ))
        .max_height(160.0)
        .width(Length::Fill)
        .into(),
    ];
    if let Some(error) = &open.error {
        children.push(
            text(error.clone())
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Danger))
                .into(),
        );
    }
    children
}

/// The body of the dialog that asks before an entry is opened with an
/// application (Requirement 49.5).
fn open_with_body<'a>(
    state: &'a FrameState,
    palette: Palette,
    open: &'a OpenWithDialog,
) -> Vec<Element<'a, FrameMessage>> {
    let mut children: Vec<Element<'a, FrameMessage>> = vec![
        text(format!(
            "{} wants to open {} with {} ({})",
            open.plugin_name, open.entry_name, open.display, open.program
        ))
        .size(px(state, TextSize::Md))
        .color(col(palette, ColorToken::Text))
        .wrapping(Wrapping::WordOrGlyph)
        .into(),
    ];
    if let Some(error) = &open.error {
        children.push(
            text(error.clone())
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Danger))
                .into(),
        );
    }
    children
}

fn grant_body<'a>(
    state: &'a FrameState,
    palette: Palette,
    grant: &'a GrantDialog,
) -> Vec<Element<'a, FrameMessage>> {
    let mut children: Vec<Element<'a, FrameMessage>> = vec![
        text(format!("{} asks to:", grant.plugin))
            .size(px(state, TextSize::Md))
            .color(col(palette, ColorToken::Text))
            .into(),
        text(grant.description.clone())
            .size(px(state, TextSize::Md))
            .font(BOLD)
            .color(col(palette, ColorToken::Text))
            .wrapping(Wrapping::WordOrGlyph)
            .into(),
        text("You can revoke this later from the Plugin list.")
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::TextMuted))
            .into(),
    ];
    if let Some(error) = &grant.error {
        children.push(
            text(error.clone())
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Danger))
                .into(),
        );
    }
    children
}

fn delete_body<'a>(
    state: &'a FrameState,
    palette: Palette,
    dialog: &'a Dialog,
    confirm: &'a ConfirmDialog,
) -> Vec<Element<'a, FrameMessage>> {
    let mut children: Vec<Element<'a, FrameMessage>> = Vec::new();

    if let Dialog::NoTrash(_) = dialog {
        children.push(
            text(dialog::no_trash_question(confirm.count, &confirm.names))
                .size(px(state, TextSize::Md))
                .color(col(palette, ColorToken::Text))
                .into(),
        );
    }

    for name in dialog::listed_names(confirm.count, &confirm.names) {
        children.push(
            text(name)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Text))
                .into(),
        );
    }

    children.push(
        text("This can't be undone.")
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::TextMuted))
            .into(),
    );
    children.push(
        text(confirm.error.as_deref().unwrap_or(""))
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::Danger))
            .into(),
    );

    children
}

/// The translucent backdrop that swallows every press and scroll.
pub(crate) fn dialog_backdrop<'a>(palette: Palette) -> Element<'a, FrameMessage> {
    use iced::widget::mouse_area;

    let backdrop = mouse_area(
        container(Space::new().width(Length::Fill).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::backdrop(palette)),
    )
    .on_press(FrameMessage::ConsumePress);

    iced::widget::opaque(backdrop)
}

/// The centred dialog layer.
pub(crate) fn dialog_layer<'a>(
    state: &'a FrameState,
    palette: Palette,
    assets: &'a Assets,
) -> Option<Element<'a, FrameMessage>> {
    let dialog = state.dialog.as_ref()?;
    let card = dialog_card(state, palette, assets, dialog);
    let centred = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);

    Some(
        iced::widget::stack(vec![dialog_backdrop(palette), centred.into()])
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
    )
}

/// The notification column, bottom right over the body.
pub(crate) fn notification_layer<'a>(
    state: &'a FrameState,
    palette: Palette,
    assets: &'a Assets,
) -> Element<'a, FrameMessage> {
    let mut cards: Vec<Element<'a, FrameMessage>> = Vec::new();
    for notification in state.notifications.iter() {
        cards.push(notification_card(state, palette, assets, notification));
    }

    container(
        column(cards)
            .spacing(space(SpaceToken::Sm))
            .width(Length::Fixed(360.0))
            .align_x(Alignment::End),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::End)
    .align_y(Alignment::End)
    .padding(Padding {
        top: 0.0,
        right: space(SpaceToken::Md),
        bottom: space(SpaceToken::Md),
        left: 0.0,
    })
    .into()
}

fn notification_card<'a>(
    state: &'a FrameState,
    palette: Palette,
    assets: &'a Assets,
    notification: &'a crate::frame::notify::Notification,
) -> Element<'a, FrameMessage> {
    let tone = notification.spec.tone;
    let icon_name = match tone {
        Tone::Success => view_model::icon::IconName::Check,
        _ => view_model::icon::IconName::Warning,
    };

    let mut header: Vec<Element<'a, FrameMessage>> = vec![
        icon_element(
            assets,
            icon_name,
            px(state, TextSize::Md),
            col(palette, tone.color()),
        ),
        text(notification.spec.text.as_str())
            .size(px(state, TextSize::Sm))
            .color(col(palette, tone.color()))
            .into(),
    ];

    if !notification.spec.details.is_empty() {
        header.push(
            button(
                text("Details")
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::Text)),
            )
            .padding(Padding::from([1.0, space(SpaceToken::Xs)]))
            .style(theme::primitive_button(
                palette,
                view_model::node::ButtonStyle::Ghost,
            ))
            .on_press(FrameMessage::Notification(
                NotificationMessage::ToggleDetails(notification.id),
            ))
            .into(),
        );
    }

    if let Some(action) = &notification.action {
        header.push(
            button(
                text(action.label.clone())
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::Text)),
            )
            .padding(Padding::from([1.0, space(SpaceToken::Xs)]))
            .style(theme::primitive_button(
                palette,
                view_model::node::ButtonStyle::Secondary,
            ))
            .on_press(FrameMessage::Notification(NotificationMessage::Act(
                notification.id,
            )))
            .into(),
        );
    }

    header.push(Space::new().width(Length::Fill).into());
    header.push(
        button(icon_element(
            assets,
            view_model::icon::IconName::Close,
            px(state, TextSize::Sm),
            col(palette, ColorToken::TextMuted),
        ))
        .padding(Padding::from(1.0))
        .style(theme::toolbar_button(palette, false))
        .on_press(FrameMessage::Notification(NotificationMessage::Dismiss(
            notification.id,
        )))
        .into(),
    );

    let mut children = vec![
        row(header)
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center)
            .into(),
    ];

    if notification.expanded && !notification.spec.details.is_empty() {
        let lines = notification
            .spec
            .details
            .iter()
            .map(|line| {
                text(format!("{} — {}", line.path, line.reason))
                    .size(px(state, TextSize::Xs))
                    .color(col(palette, ColorToken::TextMuted))
                    .wrapping(Wrapping::Word)
                    .into()
            })
            .collect::<Vec<Element<'a, FrameMessage>>>();

        children.push(
            container(scrollable(column(lines).spacing(space(SpaceToken::Xs))))
                .max_height(240.0)
                .into(),
        );
    }

    container(column(children).spacing(space(SpaceToken::Xs)))
        .width(Length::Fixed(360.0))
        .padding(Padding::from(space(SpaceToken::Sm)))
        .style(theme::notification(palette, tone))
        .into()
}

/// The diagnostics drawer over the bottom 40 % of the view area.
pub(crate) fn drawer_layer<'a>(
    state: &'a FrameState,
    palette: Palette,
    assets: &'a Assets,
) -> Element<'a, FrameMessage> {
    let panel = &state.diagnostics;
    let header = row![
        text("Diagnostics")
            .size(px(state, TextSize::Md))
            .font(BOLD)
            .color(col(palette, ColorToken::Text)),
        Space::new().width(Length::Fill),
        button(
            text("Clear")
                .size(px(state, TextSize::Xs))
                .color(col(palette, ColorToken::Text)),
        )
        .padding(Padding::from([1.0, space(SpaceToken::Xs)]))
        .style(theme::toolbar_button(palette, false))
        .on_press(FrameMessage::ClearDiagnostics),
        button(icon_element(
            assets,
            view_model::icon::IconName::Close,
            px(state, TextSize::Sm),
            col(palette, ColorToken::TextMuted),
        ))
        .padding(Padding::from(1.0))
        .style(theme::toolbar_button(palette, false))
        .on_press(FrameMessage::CloseDiagnostics),
    ]
    .spacing(space(SpaceToken::Sm))
    .align_y(Alignment::Center);

    let mut children: Vec<Element<'a, FrameMessage>> = vec![header.into()];

    let targets = panel.retry_targets();
    if !targets.is_empty() {
        let mut retry_rows: Vec<Element<'a, FrameMessage>> = Vec::new();
        for chunk in targets.chunks(4) {
            let buttons = chunk.iter().map(|(plugin, label)| {
                button(
                    text(format!("Retry {label}"))
                        .size(px(state, TextSize::Xs))
                        .color(col(palette, ColorToken::Text)),
                )
                .padding(Padding::from([1.0, space(SpaceToken::Xs)]))
                .style(theme::primitive_button(
                    palette,
                    view_model::node::ButtonStyle::Secondary,
                ))
                .on_press(FrameMessage::RetryPlugin((*plugin).clone()))
                .into()
            });
            retry_rows.push(
                row(buttons.collect::<Vec<_>>())
                    .spacing(space(SpaceToken::Xs))
                    .into(),
            );
        }
        children.push(column(retry_rows).spacing(space(SpaceToken::Xs)).into());
    }

    if panel.rows().is_empty() {
        children.push(
            text("No diagnostics")
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
        );
    } else {
        let lines = panel
            .shown_rows()
            .iter()
            .map(|row| drawer_row(state, palette, assets, panel, row))
            .collect::<Vec<Element<'a, FrameMessage>>>();
        children.push(
            scrollable(column(lines).spacing(space(SpaceToken::Xs)))
                .height(Length::Fill)
                .into(),
        );

        let hidden = panel.hidden_count();
        if hidden > 0 {
            children.push(
                text(diagnostics::older_text(hidden))
                    .size(px(state, TextSize::Xs))
                    .color(col(palette, ColorToken::TextMuted))
                    .into(),
            );
        }
    }

    let drawer = container(column(children).spacing(space(SpaceToken::Sm)))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::from(space(SpaceToken::Md)))
        .style(theme::drawer(palette));

    column![
        Space::new().height(Length::FillPortion(3)),
        container(drawer).height(Length::FillPortion(2)),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn drawer_row<'a>(
    state: &'a FrameState,
    palette: Palette,
    _assets: &'a Assets,
    panel: &'a DiagnosticsPanel,
    row: &'a crate::frame::diagnostics::DiagnosticRow,
) -> Element<'a, FrameMessage> {
    let muted = col(palette, ColorToken::TextMuted);
    let cell = |value: String, width: f32| -> Element<'a, FrameMessage> {
        container(text(value).size(px(state, TextSize::Xs)).color(muted))
            .width(Length::Fixed(width))
            .into()
    };

    row![
        cell(date(row.time_ms, &panel.zone), 126.0),
        cell(row.plugin_label.clone(), 100.0),
        cell(row.view.clone().unwrap_or_default(), 100.0),
        cell(row.phase.clone().unwrap_or_default(), 80.0),
        text(diagnostics::display_message(&row.message).into_owned())
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::Text))
            .wrapping(Wrapping::Word),
    ]
    .spacing(space(SpaceToken::Xs))
    .into()
}
