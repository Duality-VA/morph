//! The Settings window: a floating, draggable card like a Windows
//! Properties dialog.
//!
//! The card has a title bar the user drags it by, a list of pages on the
//! left and the page's settings on the right. It is not modal: the rest of
//! the window keeps working while it is open, and only the card itself
//! takes presses.

use iced::event::{self, Event};
use iced::mouse;
use iced::widget::container::Style as ContainerStyle;
use iced::widget::slider;
use iced::widget::{
    Responsive, Space, button, column, container, mouse_area, row, rule, scrollable, text, toggler,
};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use view_model::icon::IconName;
use view_model::palette::{Palette, ThemeChoice};
use view_model::tokens::{ColorToken, Density, Radius, Space as SpaceToken, TextSize, radius_px};

use crate::assets::Assets;
use crate::frame::keymap::{FrameCommand, KEYMAP};
use crate::frame::message::FrameMessage;
use crate::frame::state::{FrameState, SettingsSection};
use crate::frame::toolbar::ToolbarControl;
use crate::frame::ui::{BOLD, col, icon_element, px, segment, space};
use crate::theme;

/// The card's size at full size; a smaller window shrinks it to fit.
const WIDTH: f32 = 620.0;
const HEIGHT: f32 = 420.0;
/// The title bar's height.
const TITLE_HEIGHT: f32 = 40.0;
/// The page list's width.
const NAV_WIDTH: f32 = 180.0;
/// How much of the card must stay inside the window, so it can always be
/// dragged back.
const KEEP_VISIBLE: f32 = 120.0;

/// Pointer moves and releases while the window is open, for dragging.
pub(crate) fn pointer_event(
    event: Event,
    _status: event::Status,
    _window: iced::window::Id,
) -> Option<FrameMessage> {
    match event {
        Event::Mouse(mouse::Event::CursorMoved { position }) => {
            Some(FrameMessage::SettingsPointer {
                x: position.x.round() as i32,
                y: position.y.round() as i32,
            })
        }
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            Some(FrameMessage::SettingsDragEnded)
        }
        _ => None,
    }
}

/// The window over the whole frame, placed where it was dragged to or
/// centred, and kept reachable when the window shrinks.
pub(crate) fn layer<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let Some(window) = state.settings_window else {
        return Space::new().into();
    };
    Responsive::new(move |size| {
        let width = WIDTH.min(size.width - 16.0).max(320.0);
        let height = HEIGHT.min(size.height - 16.0).max(240.0);
        let (x, y) = window.origin.map_or(
            ((size.width - width) / 2.0, (size.height - height) / 2.0),
            |(x, y)| (x as f32, y as f32),
        );
        // Part of the card always stays on screen, and the title bar never
        // goes above the window, so it can be dragged back.
        let left = x.clamp(KEEP_VISIBLE - width, (size.width - KEEP_VISIBLE).max(0.0));
        let top = y.clamp(0.0, (size.height - TITLE_HEIGHT).max(0.0));
        let card = card(
            state,
            assets,
            palette,
            window.section,
            (left, top),
            window.grab.is_some(),
        );
        let card = container(card)
            .width(Length::Fixed(width))
            .height(Length::Fixed(height));
        container(card)
            .padding(Padding::default().left(left.max(0.0)).top(top))
            .into()
    })
    .into()
}

fn card<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    section: SettingsSection,
    corner: (f32, f32),
    dragging: bool,
) -> Element<'a, FrameMessage> {
    let body = row![
        nav(state, assets, palette, section),
        rule::vertical(1.0).style(theme::separator(palette)),
        scrollable(
            container(page(state, assets, palette, section))
                .padding(Padding::from(space(SpaceToken::Lg)))
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill),
    ]
    .height(Length::Fill);
    let card = container(
        column![
            title_bar(state, assets, palette, corner, dragging),
            rule::horizontal(1.0).style(theme::separator(palette)),
            body,
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    // The 1 px inset keeps the title bar, the separators and the page list
    // inside the card's border, so the outline is unbroken all the way round
    // and its rounded corners are never covered.
    .padding(Padding::from(1.0))
    .style(theme::popover(palette));
    // Presses on the card stop here, so they never reach the frame below.
    mouse_area(card)
        .on_press(FrameMessage::ConsumePress)
        .on_right_press(FrameMessage::ConsumePress)
        .into()
}

/// The draggable title bar with the window's name and its close button.
fn title_bar<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    (left, top): (f32, f32),
    dragging: bool,
) -> Element<'a, FrameMessage> {
    let close = button(
        container(icon_element(
            assets,
            IconName::Close,
            14.0,
            col(palette, ColorToken::TextMuted),
        ))
        .center(Length::Fill),
    )
    .width(Length::Fixed(28.0))
    .height(Length::Fixed(28.0))
    .padding(Padding::from(0))
    .style(theme::toolbar_button(palette, false))
    .on_press(FrameMessage::SettingsClosed);
    // The title is centred on the whole bar, not on the space the close
    // button leaves, so it sits over the middle of the card.
    let title = container(
        // Styled exactly like the window title ("Morph"): the same bold face,
        // size and colour, so the two title bars read as one family.
        text("Settings")
            .font(BOLD)
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::Text)),
    )
    .center(Length::Fill);
    let controls =
        container(row![Space::new().width(Length::Fill), close].align_y(Alignment::Center))
            .padding(Padding::from([0.0, space(SpaceToken::Sm)]))
            .center_y(Length::Fill);
    let bar = container(iced::widget::stack![title, controls])
        .height(Length::Fixed(TITLE_HEIGHT))
        .width(Length::Fill);
    // The close button takes its own press, so only the rest of the bar
    // starts a drag.
    mouse_area(bar)
        .on_press(FrameMessage::SettingsDragStarted {
            x: left.round() as i32,
            y: top.round() as i32,
        })
        .interaction(if dragging {
            mouse::Interaction::Grabbing
        } else {
            mouse::Interaction::Grab
        })
        .into()
}

/// The page list down the left side.
fn nav<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    current: SettingsSection,
) -> Element<'a, FrameMessage> {
    let rows = SettingsSection::ALL.into_iter().map(|section| {
        let selected = section == current;
        let ink = if selected {
            col(palette, ColorToken::OnSelection)
        } else {
            col(palette, ColorToken::Text)
        };
        let icon = match section {
            SettingsSection::Appearance => IconName::Views,
            SettingsSection::Files => IconName::Folder,
            SettingsSection::Shortcuts => IconName::Note,
            SettingsSection::About => IconName::Document,
        };
        Element::from(
            button(
                container(
                    row![
                        icon_element(assets, icon, 16.0, ink),
                        text(section.label())
                            .size(px(state, TextSize::Sm))
                            .color(ink)
                            .wrapping(iced::widget::text::Wrapping::None),
                    ]
                    .spacing(space(SpaceToken::Sm))
                    .align_y(Alignment::Center),
                )
                .center_y(Length::Fill),
            )
            .width(Length::Fill)
            .height(Length::Fixed(32.0))
            .padding(Padding::from([0.0, space(SpaceToken::Sm)]))
            .style(theme::toolbar_button(palette, selected))
            .on_press(FrameMessage::SettingsSection(section)),
        )
    });
    container(column(rows).spacing(2.0).width(Length::Fill))
        .width(Length::Fixed(NAV_WIDTH))
        .height(Length::Fill)
        .padding(Padding::from(space(SpaceToken::Sm)))
        .into()
}

/// The settings of one page.
fn page<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    section: SettingsSection,
) -> Element<'a, FrameMessage> {
    let heading = text(section.label())
        .size(px(state, TextSize::Lg))
        .font(BOLD)
        .color(col(palette, ColorToken::Text));
    let content: Vec<Element<'a, FrameMessage>> = match section {
        SettingsSection::Appearance => appearance(state, palette),
        SettingsSection::Files => files(state, palette),
        SettingsSection::Shortcuts => shortcuts(state, palette),
        SettingsSection::About => about(state, assets, palette),
    };
    let mut items = vec![heading.into()];
    items.extend(content);
    column(items)
        .spacing(space(SpaceToken::Md))
        .width(Length::Fill)
        .into()
}

/// One setting: its name and a short explanation on the left, the control
/// on the right, on a softly filled row.
fn setting_row<'a>(
    state: &'a FrameState,
    palette: Palette,
    title: &'a str,
    detail: &'a str,
    control: Element<'a, FrameMessage>,
) -> Element<'a, FrameMessage> {
    let fill = col(palette, ColorToken::SurfaceAlt);
    container(
        row![
            column![
                text(title)
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::Text)),
                text(detail)
                    .size(px(state, TextSize::Xs))
                    .color(col(palette, ColorToken::TextMuted)),
            ]
            .spacing(2.0)
            .width(Length::Fill),
            control,
        ]
        .spacing(space(SpaceToken::Md))
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([
        space(SpaceToken::Sm),
        space(SpaceToken::Md),
    ]))
    .width(Length::Fill)
    .style(move |_| ContainerStyle {
        background: Some(Background::Color(fill)),
        border: Border {
            radius: crate::theme::corner(f32::from(radius_px(Radius::Md))).into(),
            ..Border::default()
        },
        ..ContainerStyle::default()
    })
    .into()
}

fn appearance<'a>(state: &'a FrameState, palette: Palette) -> Vec<Element<'a, FrameMessage>> {
    let settings = state.settings;
    let theme_choices = row![
        segment(
            state,
            palette,
            "System",
            settings.theme == ThemeChoice::System,
            FrameMessage::SetTheme(ThemeChoice::System),
        ),
        segment(
            state,
            palette,
            "Light",
            settings.theme == ThemeChoice::Light,
            FrameMessage::SetTheme(ThemeChoice::Light),
        ),
        segment(
            state,
            palette,
            "Dark",
            settings.theme == ThemeChoice::Dark,
            FrameMessage::SetTheme(ThemeChoice::Dark),
        ),
    ]
    .spacing(2.0);
    // The slider moves between the scale's fixed steps (90 to 130 %), so
    // every position is a size the app supports.
    let steps = view_model::tokens::FontScale::STEPS;
    let index = steps
        .iter()
        .position(|percent| *percent == settings.font_scale.percent())
        .unwrap_or(1) as u8;
    let last = (steps.len() - 1) as u8;
    let text_size = row![
        text("A")
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::TextMuted)),
        slider(0..=last, index, move |at| {
            let percent = steps[usize::from(at).min(steps.len() - 1)];
            FrameMessage::SetFontScale(
                view_model::tokens::FontScale::new(percent).unwrap_or(settings.font_scale),
            )
        })
        .step(1u8)
        .width(Length::Fixed(140.0))
        .style(theme::slider(palette)),
        text("A")
            .size(px(state, TextSize::Lg))
            .color(col(palette, ColorToken::TextMuted)),
        container(
            text(format!("{} %", settings.font_scale.percent()))
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Text)),
        )
        .width(Length::Fixed(44.0))
        .align_right(Length::Fixed(44.0)),
    ]
    .spacing(space(SpaceToken::Sm))
    .align_y(Alignment::Center);
    let density = row![
        segment(
            state,
            palette,
            "Compact",
            settings.density == Density::Compact,
            FrameMessage::SetDensity(Density::Compact),
        ),
        segment(
            state,
            palette,
            "Comfortable",
            settings.density == Density::Comfortable,
            FrameMessage::SetDensity(Density::Comfortable),
        ),
    ]
    .spacing(2.0);
    vec![
        setting_row(
            state,
            palette,
            "Theme",
            "Follow Windows, or always light or dark.",
            theme_choices.into(),
        ),
        setting_row(
            state,
            palette,
            "Text size",
            "Scales the text and the rows with it.",
            text_size.into(),
        ),
        setting_row(
            state,
            palette,
            "Density",
            "How tall the rows in the file list are.",
            density.into(),
        ),
        setting_row(
            state,
            palette,
            "Corners",
            "Rounded or square corners on cards, rows and buttons. The window's own corners follow on the next start.",
            row![
                segment(
                    state,
                    palette,
                    "Rounded",
                    !settings.square_corners,
                    FrameMessage::SetSquareCorners(false),
                ),
                segment(
                    state,
                    palette,
                    "Square",
                    settings.square_corners,
                    FrameMessage::SetSquareCorners(true),
                ),
            ]
            .spacing(2.0)
            .into(),
        ),
    ]
}

fn files<'a>(state: &'a FrameState, palette: Palette) -> Vec<Element<'a, FrameMessage>> {
    let shown = state.settings.show_hidden;
    vec![
        setting_row(
            state,
            palette,
            "Show hidden files",
            "Lists files and folders the system marks as hidden. Ctrl+H toggles it anywhere.",
            toggler(shown)
                .on_toggle(|_| FrameMessage::Toolbar(ToolbarControl::ShowHidden))
                .into(),
        ),
        setting_row(
            state,
            palette,
            "Reopen tabs on start",
            "Opens the tabs you had when Morph closed. Off starts with one tab on Home.",
            toggler(state.settings.reopen_tabs)
                .on_toggle(FrameMessage::SetReopenTabs)
                .into(),
        ),
    ]
}

/// What a command does, in the words the shortcuts page shows.
fn command_label(command: FrameCommand) -> &'static str {
    match command {
        FrameCommand::Back => "Go back",
        FrameCommand::Forward => "Go forward",
        FrameCommand::Up => "Go to the parent folder",
        FrameCommand::Refresh => "Refresh",
        FrameCommand::EditPath => "Edit the address",
        FrameCommand::FocusFilter => "Search this folder",
        FrameCommand::ToggleHidden => "Show or hide hidden files",
        FrameCommand::SelectAll => "Select all",
        FrameCommand::Copy => "Copy",
        FrameCommand::Cut => "Cut",
        FrameCommand::Paste => "Paste",
        FrameCommand::Rename => "Rename",
        FrameCommand::Trash => "Move to the Recycle Bin",
        FrameCommand::DeletePermanently => "Delete permanently",
        FrameCommand::NewFolder => "New folder",
        FrameCommand::Escape => "Close, cancel or clear",
        FrameCommand::FocusNext => "Next area",
        FrameCommand::FocusPrevious => "Previous area",
        FrameCommand::NewTab => "New tab",
        FrameCommand::CloseTab => "Close tab",
        FrameCommand::NextTab => "Next tab",
        FrameCommand::PreviousTab => "Previous tab",
    }
}

fn shortcuts<'a>(state: &'a FrameState, palette: Palette) -> Vec<Element<'a, FrameMessage>> {
    let keycap = col(palette, ColorToken::SurfaceAlt);
    let border = col(palette, ColorToken::Border);
    let mut rows: Vec<Element<'a, FrameMessage>> = KEYMAP
        .iter()
        .map(|binding| {
            Element::from(
                row![
                    text(command_label(binding.command))
                        .size(px(state, TextSize::Sm))
                        .color(col(palette, ColorToken::Text))
                        .width(Length::Fill),
                    container(
                        text(binding.label)
                            .size(px(state, TextSize::Xs))
                            .color(col(palette, ColorToken::TextMuted)),
                    )
                    .padding(Padding::from([2.0, space(SpaceToken::Sm)]))
                    .style(move |_| ContainerStyle {
                        background: Some(Background::Color(keycap)),
                        border: Border {
                            color: border,
                            width: 1.0,
                            radius: crate::theme::corner(f32::from(radius_px(Radius::Sm))).into(),
                        },
                        ..ContainerStyle::default()
                    }),
                ]
                .align_y(Alignment::Center)
                .height(Length::Fixed(28.0)),
            )
        })
        .collect();
    rows.push(
        text(format!(
            "Assistant: {}",
            crate::frame::keymap::ASSISTANT_TOGGLE_LABEL
        ))
        .size(px(state, TextSize::Xs))
        .color(col(palette, ColorToken::TextMuted))
        .into(),
    );
    vec![column(rows).spacing(2.0).width(Length::Fill).into()]
}

fn about<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Vec<Element<'a, FrameMessage>> {
    vec![
        row![
            icon_element(
                assets,
                IconName::Folder,
                32.0,
                col(palette, ColorToken::Accent)
            ),
            column![
                text("Morph")
                    .size(px(state, TextSize::Lg))
                    .font(BOLD)
                    .color(col(palette, ColorToken::Text)),
                text(format!("Version {}", env!("CARGO_PKG_VERSION")))
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::TextMuted)),
            ]
            .spacing(2.0),
        ]
        .spacing(space(SpaceToken::Md))
        .align_y(Alignment::Center)
        .into(),
        text(
            "A file explorer in which every view is a plugin, the default explorer \
             included. Views are written in Lua and show a folder however suits \
             its contents.",
        )
        .size(px(state, TextSize::Sm))
        .color(col(palette, ColorToken::TextMuted))
        .into(),
    ]
}
