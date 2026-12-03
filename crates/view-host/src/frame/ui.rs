//! The Iced rendering layer for the fixed frame.

use std::fmt;

use iced::event::{self, Event};
use iced::font::Weight;
use iced::keyboard::{self, Modifiers, key::Named};
use iced::mouse;
use iced::widget::container::Style as ContainerStyle;
use iced::widget::svg::{Handle, Style as SvgStyle};
use iced::widget::{
    self, Responsive, Space, button, column, container, mouse_area, pick_list, progress_bar, row,
    rule, scrollable, stack, svg, text, text_input, tooltip,
};
use iced::{
    Alignment, Background, Border, Color, Element, Font, Length, Padding, Subscription, Task, Theme,
};
use view_model::icon::IconName;
use view_model::palette::{Palette, SystemMode, ThemeMode};
use view_model::tokens::{
    ColorToken, Radius, Space as SpaceToken, TextSize, radius_px, row_height_px, space_px, text_px,
};

use crate::assets::{Assets, CaptionIcon};
use crate::frame::breadcrumbs::{
    Crumb, CrumbKind, CrumbMetrics, breadcrumbs, collapse, estimate_crumb_width,
};
use crate::frame::keymap::{KeyChord, KeyName, Mods};
use crate::frame::message::{Effect, FieldSlot, FrameMessage, WindowAction};
use crate::frame::metrics;
use crate::frame::places::{current_place, sections};
use crate::frame::state::{
    FocusRegion, FrameState, OperationStatus, PlaceKind, Popover, ViewChoice, WatchState,
};
use crate::frame::status;
use crate::frame::toolbar::{self, LabelMode, ToolbarControl, ToolbarGroup};
use crate::theme;

pub(crate) const FILTER_ID: &str = "morph.filter";
pub(crate) const PATH_EDITOR_ID: &str = "morph.path-editor";
pub(crate) const NO_FOCUS_ID: &str = "morph.no-focus";
pub(crate) const CANCEL_OPERATION_ID: &str = "morph.cancel-operation";
pub(crate) const BOLD: Font = Font {
    weight: Weight::Bold,
    ..Font::DEFAULT
};

/// The radius the frame draws for its own corners: none. The window is
/// opaque and Windows rounds its corners (see the app's window settings), so
/// the bars stay rectangular and the system clips them.
fn window_corner(_state: &FrameState) -> f32 {
    0.0
}
/// Builds the whole window.
///
/// The window is transparent and rounded: the title bar and the status bar
/// carry the corner radius, since a container clips to a rectangle.
pub fn view<'a, M: Clone + 'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    view_area: Element<'a, M>,
    map: impl Fn(FrameMessage) -> M + Clone + 'a,
) -> Element<'a, M> {
    view_with_secret(state, assets, view_area, map, None)
}

/// Builds the whole window, with the Shell's secret draft available only to
/// the revealed Setup key field. The value is borrowed for this render and is
/// never copied into [`FrameState`].
pub fn view_with_secret<'a, M: Clone + 'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    view_area: Element<'a, M>,
    map: impl Fn(FrameMessage) -> M + Clone + 'a,
    secret: Option<&'a str>,
) -> Element<'a, M> {
    theme::set_square_corners(state.settings.square_corners);
    let palette = palette(state, assets);
    let corner = window_corner(state);
    // The window is transparent, so any widget that paints no background
    // (the divider's hit area, gaps between rows) would show the desktop.
    // One rounded fill behind everything closes every gap and keeps the
    // corners outside the radius clear.
    container(frame_content(state, assets, view_area, map, secret))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| ContainerStyle {
            background: Some(Background::Color(col(palette, ColorToken::Surface))),
            border: Border {
                radius: corner.into(),
                ..Border::default()
            },
            ..ContainerStyle::default()
        })
        .into()
}

fn frame_content<'a, M: Clone + 'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    view_area: Element<'a, M>,
    map: impl Fn(FrameMessage) -> M + Clone + 'a,
    secret: Option<&'a str>,
) -> Element<'a, M> {
    let palette = palette(state, assets);

    let toolbar_map = map.clone();
    let toolbar: Element<'a, M> = Responsive::new(move |size| {
        toolbar_view(state, assets, palette, size.width).map(toolbar_map.clone())
    })
    .width(Length::Fill)
    .height(Length::Fixed(f32::from(metrics::TOOLBAR_HEIGHT)))
    .into();

    let sidebar = sidebar_view(state, assets, palette).map(map.clone());
    let divider = divider_view(state.sidebar_dragging, palette).map(map.clone());
    let status_bar = status_view(state, assets, palette).map(map.clone());

    let area: Element<'a, M> = if state.diagnostics.open {
        let drawer =
            crate::frame::overlay_ui::drawer_layer(state, palette, assets).map(map.clone());
        stack(vec![view_area, drawer])
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        view_area
    };

    // The view area is a rounded card on the frame's surface. Iced clips only
    // to rectangles, so content that paints into a corner (the list header)
    // would square it off; a mask on top covers the corners instead. The
    // mask is a border in the surface colour whose inner edge is the card's
    // rounded outline, and it takes no input.
    let inset = f32::from(metrics::VIEW_INSET);
    let bottom = f32::from(metrics::VIEW_INSET_BOTTOM);
    // The card's gap to the bars and sidebar: the same on three sides, and
    // smaller at the bottom so the card reaches down towards the status bar.
    let card_inset = Padding {
        top: inset,
        right: inset,
        bottom,
        left: inset,
    };
    let radius = crate::theme::corner(f32::from(metrics::VIEW_RADIUS));
    let surface = col(palette, ColorToken::Surface);
    // The list sits a few pixels inside the card, so a row's rounded
    // selection and hover never meet the outline or its curved corners.
    let content = container(
        mouse_area(area).on_press(map(FrameMessage::RegionPressed(FocusRegion::ViewArea))),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(Padding::from(f32::from(metrics::VIEW_CONTENT_INSET)))
    .style(move |_| ContainerStyle {
        background: Some(Background::Color(col(palette, ColorToken::Background))),
        border: Border {
            radius: radius.into(),
            ..Border::default()
        },
        ..ContainerStyle::default()
    });
    // A border is one width all round, so the mask is as wide as the
    // smallest gap and set in from the other three sides by the difference;
    // its inner edge then lies exactly on the card's rounded outline.
    let mask = bottom.min(inset);
    let corners = container(
        container(Space::new().width(Length::Fill).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| ContainerStyle {
                background: None,
                border: Border {
                    color: surface,
                    width: mask,
                    radius: (radius + mask).into(),
                },
                ..ContainerStyle::default()
            }),
    )
    .padding(Padding {
        top: inset - mask,
        right: inset - mask,
        bottom: bottom - mask,
        left: inset - mask,
    })
    .width(Length::Fill)
    .height(Length::Fill);
    // A 1 px outline over the content's edge, following the same rounded
    // shape. It is the one line that separates the view from the bars and the
    // sidebar, and drawing it on top keeps it crisp over any content.
    let edge = col(palette, ColorToken::Border);
    let outline = container(
        container(Space::new().width(Length::Fill).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| ContainerStyle {
                background: None,
                border: Border {
                    color: edge,
                    width: 1.0,
                    radius: radius.into(),
                },
                ..ContainerStyle::default()
            }),
    )
    .padding(card_inset)
    .width(Length::Fill)
    .height(Length::Fill);
    let view_region = container(stack![
        container(content)
            .padding(card_inset)
            .width(Length::Fill)
            .height(Length::Fill),
        corners,
        outline,
    ])
    .width(Length::Fill)
    .height(Length::Fill)
    .style(panel(palette, ColorToken::Surface));

    let notifications: Option<Element<'a, M>> = if state.notifications.is_empty() {
        None
    } else {
        Some(crate::frame::overlay_ui::notification_layer(state, palette, assets).map(map.clone()))
    };
    // The one body-slot hook: the assistant module composes the view region,
    // the notifications inset and the panel from the responsive width.
    let body = crate::frame::assistant::ui::body(
        state,
        assets,
        view_region.into(),
        notifications,
        palette,
        map.clone(),
        secret,
    );
    // The drag handle is laid over the view card's left outline, centred on
    // it, so the line the user sees is the line they grab. In the row it sat
    // to the left of the card's inset and missed the visible edge.
    let edge_x = f32::from(state.sidebar_px()) + f32::from(metrics::VIEW_INSET)
        - f32::from(metrics::DIVIDER_HIT) / 2.0;
    let handle = container(divider)
        .padding(Padding::default().left(edge_x.max(0.0)))
        .height(Length::Fill);
    let body: Element<'a, M> = stack![
        row![sidebar, body].width(Length::Fill).height(Length::Fill),
        handle,
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into();

    let title_bar = title_bar_view(state, assets, palette).map(map.clone());

    let base: Element<'a, M> = column![title_bar, toolbar, body, status_bar]
        .width(Length::Fill)
        .height(Length::Fill)
        .into();

    if state.dialog.is_some() {
        let dialog = crate::frame::overlay_ui::dialog_layer(state, palette, assets)
            .map(|layer| layer.map(map.clone()));
        if let Some(dialog) = dialog {
            return stack(vec![base, dialog])
                .width(Length::Fill)
                .height(Length::Fill)
                .into();
        }
    }

    // Toolbar menus are drawn by their controls (see `frame::dropdown`);
    // the right-click menu opens wherever the pointer was.
    // The Settings window floats over the frame, and the context menu over
    // both; neither blocks the rest of the window.
    let mut layers = vec![base];
    if state.settings_window.is_some() {
        layers.push(crate::frame::settings_ui::layer(state, assets, palette).map(map.clone()));
    }
    if state.popover == Some(Popover::ViewSwitcher) {
        layers.push(view_switcher_modal(state, assets, palette).map(map.clone()));
    }
    if state.context_menu.is_some() {
        layers.push(context_menu_layer(state, assets, palette).map(map));
    }
    if layers.len() == 1 {
        return layers.remove(0);
    }
    stack(layers)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Height of one context-menu row.
const MENU_ROW: f32 = 28.0;
/// Height of one context-menu separator, its margins included.
const MENU_SEPARATOR: f32 = 9.0;
/// Height of the context menu's row of icon buttons.
const MENU_BAR: f32 = 52.0;

/// One line of the context menu.
enum MenuLine {
    Item {
        item: crate::frame::state::ContextItem,
        icon: IconName,
        label: &'static str,
        shortcut: Option<&'static str>,
        enabled: bool,
    },
    /// A row that opens a submenu; drawn with a chevron instead of a shortcut.
    Submenu {
        item: crate::frame::state::ContextItem,
        icon: IconName,
        label: &'static str,
        enabled: bool,
    },
    Separator,
    /// The quick-action buttons across the top, icon over label, as in the
    /// Windows 11 menu.
    Bar(Vec<MenuLine>),
}

impl MenuLine {
    fn height(&self) -> f32 {
        match self {
            Self::Item { .. } | Self::Submenu { .. } => MENU_ROW,
            Self::Separator => MENU_SEPARATOR,
            Self::Bar(_) => MENU_BAR,
        }
    }
}

/// The lines of the menu for an entry or for empty space.
fn context_lines(state: &FrameState, on_entry: bool) -> Vec<MenuLine> {
    use crate::frame::state::ContextItem;
    let control = |item: ContextItem,
                   control: ToolbarControl,
                   icon: IconName,
                   label: &'static str| MenuLine::Item {
        item,
        icon,
        label,
        shortcut: toolbar::shortcut(control),
        enabled: toolbar::is_enabled(control, state),
    };
    if on_entry {
        vec![
            MenuLine::Bar(vec![
                control(ContextItem::Cut, ToolbarControl::Cut, IconName::Cut, "Cut"),
                control(
                    ContextItem::Copy,
                    ToolbarControl::Copy,
                    IconName::Copy,
                    "Copy",
                ),
                control(
                    ContextItem::Paste,
                    ToolbarControl::Paste,
                    IconName::Paste,
                    "Paste",
                ),
                control(
                    ContextItem::Rename,
                    ToolbarControl::Rename,
                    IconName::Rename,
                    "Rename",
                ),
                control(
                    ContextItem::Delete,
                    ToolbarControl::Delete,
                    IconName::Trash,
                    "Delete",
                ),
            ]),
            MenuLine::Separator,
            MenuLine::Item {
                item: ContextItem::Open,
                icon: IconName::FolderOpen,
                label: "Open",
                shortcut: Some("Enter"),
                enabled: state.pane.selection.count >= 1,
            },
            MenuLine::Item {
                item: ContextItem::OpenInNewTab,
                icon: IconName::Folder,
                label: "Open in new tab",
                shortcut: None,
                enabled: state.pane.selection.count == 1 && state.pane.selection.folders == 1,
            },
        ]
    } else {
        let hidden_label = if state.settings.show_hidden {
            "Hide hidden files"
        } else {
            "Show hidden files"
        };
        let select_all = crate::frame::keymap::KEYMAP
            .iter()
            .find(|binding| binding.command == crate::frame::keymap::FrameCommand::SelectAll)
            .map(|binding| binding.label);
        vec![
            MenuLine::Submenu {
                item: ContextItem::New,
                icon: IconName::File,
                label: "New",
                enabled: toolbar::is_enabled(ToolbarControl::NewFolder, state),
            },
            control(
                ContextItem::Paste,
                ToolbarControl::Paste,
                IconName::Paste,
                "Paste",
            ),
            MenuLine::Separator,
            control(
                ContextItem::Refresh,
                ToolbarControl::Refresh,
                IconName::Refresh,
                "Refresh",
            ),
            MenuLine::Item {
                item: ContextItem::ToggleHidden,
                icon: if state.settings.show_hidden {
                    IconName::EyeOff
                } else {
                    IconName::Eye
                },
                label: hidden_label,
                shortcut: toolbar::shortcut(ToolbarControl::ShowHidden),
                enabled: true,
            },
            MenuLine::Item {
                item: ContextItem::SelectAll,
                icon: IconName::Check,
                label: "Select all",
                shortcut: select_all,
                enabled: state.pane.listing.item_count > 0,
            },
        ]
    }
}

/// The lines of the "New" submenu: a folder, then each kind of empty file.
fn new_lines(state: &FrameState) -> Vec<MenuLine> {
    use crate::frame::state::{ContextItem, NewFileKind};
    let enabled = toolbar::is_enabled(ToolbarControl::NewFolder, state);
    let mut lines = vec![
        MenuLine::Item {
            item: ContextItem::NewFolder,
            icon: IconName::NewFolder,
            label: "Folder",
            shortcut: toolbar::shortcut(ToolbarControl::NewFolder),
            enabled,
        },
        MenuLine::Separator,
    ];
    lines.extend(NewFileKind::ALL.into_iter().map(|kind| MenuLine::Item {
        item: ContextItem::NewFile(kind),
        icon: match kind {
            NewFileKind::Blank => IconName::File,
            NewFileKind::Text => IconName::Text,
            NewFileKind::Markdown => IconName::Document,
        },
        label: kind.label(),
        shortcut: None,
        enabled,
    }));
    lines
}

/// Draws menu lines into a card `width` wide.
///
/// `is_submenu` is true for the "New" submenu's own card: hovering its rows
/// must keep it open, while hovering the main card's other rows closes it.
fn menu_card<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    lines: Vec<MenuLine>,
    width: f32,
    submenu_open: bool,
    is_submenu: bool,
) -> Element<'a, FrameMessage> {
    let pad = space(SpaceToken::Xs);
    let ink_for = |enabled: bool| {
        if enabled {
            col(palette, ColorToken::Text)
        } else {
            theme::disabled(col(palette, ColorToken::TextMuted))
        }
    };
    let list_row = move |icon: IconName,
                         label: &'static str,
                         trailing: Option<Element<'a, FrameMessage>>,
                         enabled: bool,
                         active: bool,
                         message: FrameMessage| {
        let ink = ink_for(enabled);
        let muted = if enabled {
            col(palette, ColorToken::TextMuted)
        } else {
            ink
        };
        let mut parts: Vec<Element<'a, FrameMessage>> = vec![
            icon_element(assets, icon, f32::from(metrics::POPOVER_ICON), muted),
            text(label)
                .size(px(state, TextSize::Sm))
                .color(ink)
                .width(Length::Fill)
                .into(),
        ];
        parts.extend(trailing);
        button(
            container(
                row(parts)
                    .spacing(space(SpaceToken::Sm))
                    .align_y(Alignment::Center),
            )
            .center_y(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fixed(MENU_ROW))
        .padding(Padding::from([0.0, space(SpaceToken::Sm)]))
        .style(theme::toolbar_button(palette, active))
        .on_press_maybe(enabled.then_some(message))
    };
    let rows = lines.into_iter().map(|line| -> Element<'a, FrameMessage> {
        match line {
            MenuLine::Bar(items) => {
                let buttons = items.into_iter().filter_map(|line| match line {
                    MenuLine::Item {
                        item,
                        icon,
                        label,
                        enabled,
                        ..
                    } => {
                        let ink = ink_for(enabled);
                        let face = column![
                            icon_element(assets, icon, f32::from(metrics::TOOLBAR_ICON), ink),
                            text(label).size(px(state, TextSize::Xs)).color(ink),
                        ]
                        .spacing(space(SpaceToken::Xs))
                        .align_x(Alignment::Center);
                        Some(Element::from(
                            button(container(face).center(Length::Fill))
                                .width(Length::Fill)
                                .height(Length::Fixed(MENU_BAR))
                                .padding(Padding::from(0))
                                .style(theme::toolbar_button(palette, false))
                                .on_press_maybe(
                                    enabled.then_some(FrameMessage::ContextChosen(item)),
                                ),
                        ))
                    }
                    _ => None,
                });
                row(buttons).spacing(2.0).width(Length::Fill).into()
            }
            MenuLine::Separator => {
                container(rule::horizontal(1.0).style(theme::separator(palette)))
                    .padding(Padding::from([4.0, 0.0]))
                    .into()
            }
            // Hovering another row of the main card closes the submenu;
            // hovering a row of the submenu itself keeps it open.
            MenuLine::Item {
                item,
                icon,
                label,
                shortcut,
                enabled,
            } => {
                let trailing = shortcut.map(|shortcut| {
                    Element::from(
                        text(shortcut)
                            .size(px(state, TextSize::Xs))
                            .color(col(palette, ColorToken::TextMuted)),
                    )
                });
                mouse_area(list_row(
                    icon,
                    label,
                    trailing,
                    enabled,
                    false,
                    FrameMessage::ContextChosen(item),
                ))
                .on_enter(FrameMessage::ContextSubmenu(is_submenu))
                .into()
            }
            // Hovering or pressing it opens the submenu, as in Windows.
            MenuLine::Submenu {
                item,
                icon,
                label,
                enabled,
            } => {
                // The chevron takes the accent while its submenu is open, so
                // the two cards read as one.
                let chevron = icon_element(
                    assets,
                    IconName::ChevronRight,
                    f32::from(metrics::CRUMB_SEPARATOR_ICON),
                    col(
                        palette,
                        if submenu_open {
                            ColorToken::Accent
                        } else {
                            ColorToken::TextMuted
                        },
                    ),
                );
                let row = list_row(
                    icon,
                    label,
                    Some(chevron),
                    enabled,
                    submenu_open,
                    FrameMessage::ContextChosen(item),
                );
                if enabled {
                    mouse_area(row)
                        .on_enter(FrameMessage::ContextSubmenu(true))
                        .into()
                } else {
                    row.into()
                }
            }
        }
    });
    let card = container(column(rows).width(Length::Fill))
        .width(Length::Fixed(width))
        .padding(pad)
        .style(theme::popover(palette));
    // Presses on the card must not reach the dismiss layer beneath it. The
    // submenu card also stays open while the pointer is anywhere on it, its
    // padding and separators included.
    let card = mouse_area(card)
        .on_press(FrameMessage::ConsumePress)
        .on_right_press(FrameMessage::ConsumePress);
    if is_submenu {
        card.on_enter(FrameMessage::ContextSubmenu(true)).into()
    } else {
        card.into()
    }
}

/// Space between the context menu and its submenu.
const SUBMENU_GAP: f32 = 4.0;

/// The right-click menu over the whole window: a click anywhere outside the
/// cards closes it, and the card opens at the pointer, flipped up or left
/// when it would run off the window. The "New" submenu opens beside its row,
/// on the left instead when there is no room on the right.
/// The card width the menu's contents need: the widest row, plus padding, so
/// labels never collide; the layer clamps it to the window.
fn menu_width(state: &FrameState, lines: &[MenuLine]) -> f32 {
    let pad = space(SpaceToken::Xs);
    let icon = f32::from(metrics::POPOVER_ICON);
    let gap = space(SpaceToken::Sm);
    let label_px = px(state, TextSize::Sm);
    let small_px = px(state, TextSize::Xs);
    let row_width = |label: &str, shortcut: Option<&str>| {
        icon + gap
            + text_width(label, label_px)
            + shortcut.map_or(0.0, |shortcut| gap + text_width(shortcut, small_px))
    };
    let mut widest: f32 = 0.0;
    for line in lines {
        let width = match line {
            MenuLine::Item {
                label, shortcut, ..
            } => row_width(label, *shortcut),
            MenuLine::Submenu { label, .. } => row_width(label, None) + gap + icon,
            MenuLine::Separator => 0.0,
            MenuLine::Bar(items) => {
                let count = items
                    .iter()
                    .filter(|item| matches!(item, MenuLine::Item { .. }))
                    .count()
                    .max(1) as f32;
                let per = items
                    .iter()
                    .filter_map(|item| match item {
                        MenuLine::Item { label, .. } => {
                            Some(text_width(label, small_px).max(icon))
                        }
                        _ => None,
                    })
                    .fold(0.0_f32, f32::max);
                per * count + 2.0 * (count - 1.0) + 2.0 * gap
            }
        };
        widest = widest.max(width);
    }
    // Each row has its own `Sm` side padding inside the card's `Xs` padding.
    (widest + 2.0 * pad + 2.0 * gap + 2.0).max(180.0)
}

/// `text`'s approximate width at `size` px, sharing the breadcrumbs' average
/// glyph ratio.
fn text_width(text: &str, size: f32) -> f32 {
    text.chars().count() as f32 * 0.58 * size
}

fn context_menu_layer<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let Some(menu) = state.context_menu else {
        return Space::new().into();
    };
    Responsive::new(move |size| {
        let lines = context_lines(state, menu.on_entry);
        let pad = space(SpaceToken::Xs);
        let card_height =
            |lines: &[MenuLine]| lines.iter().map(MenuLine::height).sum::<f32>() + 2.0 * pad + 2.0;
        let height = card_height(&lines);
        // Where the "New" row sits inside the card, for the submenu.
        let new_row_top = pad
            + lines
                .iter()
                .take_while(|line| !matches!(line, MenuLine::Submenu { .. }))
                .map(MenuLine::height)
                .sum::<f32>();
        let width = menu_width(state, &lines)
            .min((size.width - 16.0).max(160.0))
            .max(160.0);
        let (x, y) = (f32::from(menu.x), f32::from(menu.y));
        let left = if x + width > size.width {
            (x - width).max(0.0)
        } else {
            x
        };
        let top = if y + height > size.height {
            (y - height).max(0.0)
        } else {
            y
        };

        let card = menu_card(state, assets, palette, lines, width, menu.new_open, false);
        let mut layers: Vec<Element<'a, FrameMessage>> = vec![
            mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
                .on_press(FrameMessage::ClosePopover)
                .on_right_press(FrameMessage::ClosePopover)
                .into(),
            container(card)
                .padding(Padding::default().left(left).top(top))
                .into(),
        ];
        if menu.new_open && !menu.on_entry {
            let sub_lines = new_lines(state);
            let sub_height = card_height(&sub_lines);
            let sub_width = menu_width(state, &sub_lines)
                .min((size.width - 16.0).max(160.0))
                .max(160.0);
            // A small gap keeps the two cards' borders and shadows apart,
            // and the submenu's first row sits level with "New".
            let sub_left = if left + width + SUBMENU_GAP + sub_width > size.width {
                (left - SUBMENU_GAP - sub_width).max(0.0)
            } else {
                left + width + SUBMENU_GAP
            };
            let sub_top = (top + new_row_top - pad)
                .min(size.height - sub_height)
                .max(0.0);
            layers.push(
                container(menu_card(
                    state,
                    assets,
                    palette,
                    sub_lines,
                    sub_width,
                    false,
                    true,
                ))
                .padding(Padding::default().left(sub_left).top(sub_top))
                .into(),
            );
        }
        stack(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    })
    .into()
}
fn palette(state: &FrameState, assets: &Assets) -> Palette {
    match state.settings.theme.resolve(state.system_mode) {
        ThemeMode::Light => assets.light,
        ThemeMode::Dark => assets.dark,
    }
}

pub(crate) fn col(palette: Palette, token: ColorToken) -> Color {
    theme::color(palette.get(token))
}

pub(crate) fn px(state: &FrameState, size: TextSize) -> f32 {
    f32::from(text_px(size, state.settings.font_scale))
}

pub(crate) fn space(space: SpaceToken) -> f32 {
    f32::from(space_px(space))
}

pub(crate) fn panel(palette: Palette, token: ColorToken) -> impl Fn(&Theme) -> ContainerStyle {
    move |_| ContainerStyle {
        background: Some(Background::Color(col(palette, token))),
        ..ContainerStyle::default()
    }
}

pub(crate) fn icon_element<'a>(
    assets: &'a Assets,
    name: IconName,
    size: f32,
    color: Color,
) -> Element<'a, FrameMessage> {
    svg(Handle::from_memory(assets.icon(name)))
        .width(size)
        .height(size)
        .style(move |_, _| SvgStyle { color: Some(color) })
        .into()
}

/// A view's icon: a host icon, or the SVG the plugin ships in `assets/`.
pub(crate) fn view_icon_element<'a>(
    assets: &'a Assets,
    icon: view_model::icon::ViewIcon,
    size: f32,
    color: Color,
) -> Element<'a, FrameMessage> {
    match icon {
        view_model::icon::ViewIcon::Host(name) => icon_element(assets, name, size, color),
        view_model::icon::ViewIcon::Asset { bytes, .. } => {
            svg(Handle::from_memory(bytes.to_vec()))
                .width(size)
                .height(size)
                .style(move |_, _| SvgStyle { color: Some(color) })
                .into()
        }
    }
}

/// The custom title bar that replaces the operating system's.
///
/// It shares the toolbar's surface so the two read as one header. The tabs
/// start at the left, the new-tab button follows them, and the rest of the
/// bar drags the window; a double-click there toggles maximise, as a native
/// bar does.
fn title_bar_view<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let drag_area: Element<'a, FrameMessage> =
        Responsive::new(move |size| tab_strip(state, assets, palette, size.width))
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    let (maximize_icon, maximize_tip) = if state.window_maximized {
        (CaptionIcon::Restore, "Restore")
    } else {
        (CaptionIcon::Maximize, "Maximize")
    };
    let corner = window_corner(state);

    container(
        row![
            drag_area,
            caption_button(
                assets,
                palette,
                state,
                CaptionIcon::Minimize,
                "Minimize",
                WindowAction::Minimize,
                false,
            ),
            caption_button(
                assets,
                palette,
                state,
                maximize_icon,
                maximize_tip,
                WindowAction::ToggleMaximize,
                false,
            ),
            caption_button(
                assets,
                palette,
                state,
                CaptionIcon::Close,
                "Close",
                WindowAction::Close,
                true,
            ),
        ]
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(f32::from(metrics::TITLE_BAR_HEIGHT)))
    .style(move |_| ContainerStyle {
        background: Some(Background::Color(col(palette, ColorToken::Surface))),
        // Follow the rounded window; see `status_bar` in the theme.
        border: Border {
            radius: iced::border::Radius::default()
                .top_left(corner)
                .top_right(corner),
            ..Border::default()
        },
        ..ContainerStyle::default()
    })
    .into()
}

/// Height of a tab, centred in the title bar like the caption buttons.
const TAB_HEIGHT: f32 = 28.0;
/// The gap above a tab in the title bar, which the first tab also keeps
/// from the window's left edge.
fn tab_gap() -> f32 {
    (f32::from(metrics::TITLE_BAR_HEIGHT) - TAB_HEIGHT) / 2.0
}
/// The widest a tab grows, and the narrowest it shrinks to when crowded.
const TAB_MAX: f32 = 200.0;
const TAB_MIN: f32 = 96.0;

/// The tabs, the new-tab button, and the window-drag stretch after them.
///
/// Tabs share the space equally up to `TAB_MAX` and shrink together when
/// many are open, as in Explorer. A press shows a tab and arms a drag:
/// moving onto another tab moves it there. A middle-click closes it.
fn tab_strip<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    available: f32,
) -> Element<'a, FrameMessage> {
    let count = state.tabs.len().max(1);
    let new_tab = f32::from(metrics::TOOLBAR_BUTTON);
    // Keep at least a caption button's width of bar free for dragging.
    let room =
        available - new_tab - f32::from(metrics::CAPTION_BUTTON_WIDTH) - space(SpaceToken::Sm);
    let width = (room / count as f32).clamp(TAB_MIN, TAB_MAX);
    let closable = state.tabs.len() > 1;
    let mut items: Vec<Element<'a, FrameMessage>> = state
        .tabs
        .iter()
        .enumerate()
        .map(|(index, title)| {
            tab(
                state,
                assets,
                palette,
                index,
                title,
                width,
                index == state.active_tab,
                closable,
            )
        })
        .collect();
    let plus = svg(assets.caption_handle(CaptionIcon::NewTab))
        .width(Length::Fixed(f32::from(metrics::POPOVER_ICON)))
        .height(Length::Fixed(f32::from(metrics::POPOVER_ICON)))
        .style(move |_, _| SvgStyle {
            color: Some(col(palette, ColorToken::TextMuted)),
        });
    items.push(
        tooltip(
            button(container(plus).center(Length::Fill))
                .width(Length::Fixed(new_tab))
                .height(Length::Fixed(TAB_HEIGHT))
                .padding(Padding::from(0))
                .style(theme::toolbar_button(palette, false))
                .on_press(FrameMessage::NewTab),
            text("New tab (Ctrl+T)").size(px(state, TextSize::Sm)),
            tooltip::Position::Bottom,
        )
        .gap(space(SpaceToken::Xs))
        .padding(space(SpaceToken::Xs))
        .style(theme::tooltip(palette))
        .delay(crate::frame::metrics::TOOLTIP_DELAY)
        .into(),
    );
    let drag = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
        .on_press(FrameMessage::Window(WindowAction::Drag))
        .on_double_click(FrameMessage::Window(WindowAction::ToggleMaximize));
    items.push(drag.into());
    container(
        row(items)
            .spacing(2.0)
            .align_y(Alignment::Center)
            .height(Length::Fill),
    )
    // The first tab sits as far from the window's left edge as from its top,
    // so the gap is the same on both sides of the corner.
    .padding(Padding::default().left(tab_gap()))
    .height(Length::Fill)
    .into()
}

/// One tab: the folder icon, the folder's name, and a close button.
#[allow(clippy::too_many_arguments)]
fn tab<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    index: usize,
    title: &'a str,
    width: f32,
    active: bool,
    closable: bool,
) -> Element<'a, FrameMessage> {
    let mut parts: Vec<Element<'a, FrameMessage>> = vec![
        icon_element(
            assets,
            IconName::Folder,
            f32::from(metrics::STATUS_ICON),
            col(palette, ColorToken::Accent),
        ),
        // No colour of its own: the label follows the tab style, full text on
        // the open tab and muted on the others.
        text(title.to_owned())
            .size(px(state, TextSize::Sm))
            .wrapping(iced::widget::text::Wrapping::None)
            .width(Length::Fill)
            .into(),
    ];
    if closable {
        parts.push(
            button(
                container(icon_element(
                    assets,
                    IconName::Close,
                    12.0,
                    col(palette, ColorToken::TextMuted),
                ))
                .center(Length::Fill),
            )
            .width(Length::Fixed(18.0))
            .height(Length::Fixed(18.0))
            .padding(Padding::from(0))
            .style(theme::toolbar_button(palette, false))
            .on_press(FrameMessage::TabClosed(index))
            .into(),
        );
    }
    let face = button(
        container(
            row(parts)
                .spacing(space(SpaceToken::Sm))
                .align_y(Alignment::Center),
        )
        .center_y(Length::Fill)
        .clip(true),
    )
    .width(Length::Fixed(width))
    .height(Length::Fixed(TAB_HEIGHT))
    .padding(Padding::from([0.0, space(SpaceToken::Sm)]).right(space(SpaceToken::Xs)))
    .style(theme::tab(palette, active))
    .on_press(FrameMessage::TabPressed(index));
    mouse_area(face)
        .on_middle_press(FrameMessage::TabClosed(index))
        .on_enter(FrameMessage::TabEntered(index))
        .into()
}

/// One caption button.
///
/// The icon asset is a whole 46x36 cell with the glyph centred in it, and the
/// widget fills the button, so the glyph is centred and its hover state covers
/// the whole cell. Hover recolours the glyph; the button draws no fill.
fn caption_button<'a>(
    assets: &'a Assets,
    palette: Palette,
    state: &'a FrameState,
    icon: CaptionIcon,
    tip: &'static str,
    action: WindowAction,
    close: bool,
) -> Element<'a, FrameMessage> {
    let rest = col(palette, ColorToken::Text);
    let hover = col(
        palette,
        if close {
            ColorToken::Danger
        } else {
            ColorToken::Accent
        },
    );
    let glyph = svg(assets.caption_handle(icon))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_, status| SvgStyle {
            color: Some(if status == svg::Status::Hovered {
                hover
            } else {
                rest
            }),
        });
    tooltip(
        button(glyph)
            .width(Length::Fixed(f32::from(metrics::CAPTION_BUTTON_WIDTH)))
            .height(Length::Fill)
            .padding(Padding::from(0))
            .style(theme::caption_button(palette))
            .on_press(FrameMessage::Window(action)),
        text(tip).size(px(state, TextSize::Sm)),
        tooltip::Position::Bottom,
    )
    .gap(space(SpaceToken::Xs))
    .style(theme::tooltip(palette))
    .delay(crate::frame::metrics::TOOLTIP_DELAY)
    .into()
}

fn toolbar_view<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    available_width: f32,
) -> Element<'a, FrameMessage> {
    // One row: navigation, the breadcrumbs (or the address or search field)
    // filling the middle, then the view controls. Creating, clipboard and
    // organising commands live in the context menu and their shortcuts.
    let mode = toolbar::label_mode(available_width, state.settings.font_scale);
    let mut children: Vec<Element<'a, FrameMessage>> =
        Vec::with_capacity(ToolbarControl::SHOWN.len() + 2);
    for control in ToolbarControl::SHOWN {
        if control.group() == ToolbarGroup::Navigation {
            children.push(toolbar_control(state, assets, palette, mode, control));
        }
    }
    children.push(
        container(
            Responsive::new(move |size| path_field(state, assets, palette, size.width))
                .width(Length::Fill)
                .height(Length::Fixed(f32::from(metrics::FIELD_HEIGHT))),
        )
        .padding(Padding::from([0.0, space(SpaceToken::Sm)]))
        .width(Length::Fill)
        .into(),
    );
    for control in ToolbarControl::SHOWN {
        if control.group() == ToolbarGroup::View {
            children.push(toolbar_control(state, assets, palette, mode, control));
        }
    }
    container(
        row(children)
            .width(Length::Fill)
            .spacing(space(SpaceToken::Xs))
            .padding(Padding::from([
                space(SpaceToken::Xs),
                space(SpaceToken::Sm),
            ]))
            .height(Length::Fixed(f32::from(metrics::TOOLBAR_HEIGHT)))
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .style(panel(palette, ColorToken::Surface))
    .into()
}

/// One toolbar button, shared by every control including the Assistant toggle.
///
/// Every button is the same height and centres its content on both axes. An
/// Iced button places its content at the top-left of its padding box, so
/// without the centring container an icon sits high in a fixed-size button.
pub(crate) fn toolbar_button<'a>(
    content: Vec<Element<'a, FrameMessage>>,
    labelled: bool,
    palette: Palette,
    active: bool,
    on_press: Option<FrameMessage>,
) -> Element<'a, FrameMessage> {
    let inner = container(
        row(content)
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center),
    )
    .center_y(Length::Fill);
    let inner = if labelled {
        inner.padding(Padding::from([0.0, space(SpaceToken::Sm)]))
    } else {
        inner.center_x(Length::Fill)
    };
    let button = button(inner)
        .height(Length::Fixed(f32::from(metrics::TOOLBAR_LABEL_HEIGHT)))
        .padding(Padding::from(0))
        .style(theme::toolbar_button(palette, active))
        .on_press_maybe(on_press);
    if labelled {
        button.into()
    } else {
        button
            .width(Length::Fixed(f32::from(metrics::TOOLBAR_BUTTON)))
            .into()
    }
}

fn toolbar_control<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    mode: LabelMode,
    control: ToolbarControl,
) -> Element<'a, FrameMessage> {
    let enabled = toolbar::is_enabled(control, state);
    let active = toolbar::is_active(control, state);
    let color = if !enabled {
        theme::disabled(col(palette, ColorToken::TextMuted))
    } else if active {
        col(palette, ColorToken::OnSelection)
    } else {
        col(palette, ColorToken::Text)
    };

    // The eye shows the current state: open while hidden files are shown,
    // crossed out while they are hidden.
    let icon = match control {
        ToolbarControl::ShowHidden if !state.settings.show_hidden => IconName::EyeOff,
        _ => control.icon(),
    };
    let mut content = vec![icon_element(
        assets,
        icon,
        f32::from(metrics::TOOLBAR_ICON),
        color,
    )];

    if mode == LabelMode::IconAndLabel
        && let Some(label) = control.label()
    {
        content.push(
            text(label)
                .size(px(state, TextSize::Md))
                .color(color)
                .into(),
        );
        if control == ToolbarControl::ViewSwitcher {
            // Muted so the chevron reads as a hint, not as a second label.
            let chevron = if active {
                color
            } else {
                col(palette, ColorToken::TextMuted)
            };
            content.push(icon_element(
                assets,
                IconName::ChevronDown,
                f32::from(metrics::CRUMB_SEPARATOR_ICON),
                chevron,
            ));
        }
    }

    let labelled = mode == LabelMode::IconAndLabel && control.label().is_some();
    let button = toolbar_button(
        content,
        labelled,
        palette,
        active,
        enabled.then_some(FrameMessage::Toolbar(control)),
    );

    let tip = match control {
        ToolbarControl::ShowHidden if state.settings.show_hidden => {
            toolbar::tooltip(control).replacen("Show hidden", "Hide hidden files", 1)
        }
        _ => toolbar::tooltip(control),
    };
    let control_element: Element<'a, FrameMessage> = tooltip(
        button,
        text(tip).size(px(state, TextSize::Sm)),
        tooltip::Position::Bottom,
    )
    .gap(space(SpaceToken::Xs))
    .padding(space(SpaceToken::Xs))
    .style(theme::tooltip(palette))
    .delay(crate::frame::metrics::TOOLTIP_DELAY)
    .into();
    // The view switcher is a centred modal now, so the control is the anchor.
    control_element
}

/// The breadcrumbs, or the address editor or search field in their place,
/// sized to the space the toolbar leaves them.
fn path_field<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    available_width: f32,
) -> Element<'a, FrameMessage> {
    let text_size = px(state, TextSize::Sm);
    // A text input sizes itself from its text and padding, so the vertical
    // padding is what brings both fields to FIELD_HEIGHT, matching the crumbs.
    // The 2 px is the field's 1 px border on each side.
    let field_padding = Padding::from([
        ((f32::from(metrics::FIELD_HEIGHT) - text_size * 1.3 - 2.0) / 2.0).max(0.0),
        space(SpaceToken::Sm),
    ]);
    let path_content: Element<'a, FrameMessage> = if let Some(edit) = &state.pane.path_edit {
        let input = text_input("", &edit.text)
            .id(widget::Id::new(PATH_EDITOR_ID))
            .on_input(FrameMessage::PathEditChanged)
            .on_submit(FrameMessage::PathEditSubmitted)
            .padding(field_padding)
            .style(theme::text_field(palette, edit.error.is_some()))
            .width(Length::Fill)
            .size(text_size);

        let mut children: Vec<Element<'a, FrameMessage>> = vec![input.into()];
        if let Some(error) = &edit.error {
            children.push(
                text(error)
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::Danger))
                    .into(),
            );
        }
        row(children)
            .width(Length::Fill)
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center)
            .into()
    } else if let Some(search) = &state.pane.search {
        // Ctrl+F: the same bar becomes the search field. FILTER_ID keeps the
        // keyboard rules that treat it as a text field.
        text_input("Search this folder, or type a path", search)
            .id(widget::Id::new(FILTER_ID))
            .on_input(FrameMessage::FilterChanged)
            .on_submit(FrameMessage::SearchSubmitted)
            .padding(field_padding)
            .style(theme::text_field(palette, false))
            .width(Length::Fill)
            .size(text_size)
            .into()
    } else {
        crumb_row(state, assets, palette, text_size, available_width)
    };

    // A field takes the bar's whole width. Behind the breadcrumbs a spacer
    // fills the rest, so a press beside them opens the address editor.
    let editing = state.pane.path_edit.is_some() || state.pane.search.is_some();
    let path_row = if editing {
        row![path_content]
    } else {
        row![path_content, Space::new().width(Length::Fill)]
    };
    mouse_area(
        path_row
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .on_press(FrameMessage::PathBarBlankPressed)
    .into()
}

fn crumb_row<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    text_size: f32,
    available_width: f32,
) -> Element<'a, FrameMessage> {
    let Some(location) = state.pane.location.as_ref() else {
        return Space::new().width(Length::Fill).into();
    };

    let crumbs = breadcrumbs(&location.path, state.home.as_ref());
    let widths = crumbs
        .iter()
        .map(|crumb| estimate_crumb_width(crumb, text_size as u16))
        .collect::<Vec<_>>();
    let available = available_width.max(160.0);
    let collapsed = collapse(
        &widths,
        available,
        CrumbMetrics {
            separator: f32::from(metrics::CRUMB_SEPARATOR_ICON) + space(SpaceToken::Xs),
            ellipsis: 28.0,
        },
    );
    let hidden = crumbs
        .iter()
        .enumerate()
        .filter(|(index, _)| collapsed.hidden.contains(index))
        .map(|(index, crumb)| HiddenCrumb {
            label: crumb.label.clone(),
            parent: index
                .checked_sub(1)
                .and_then(|parent| crumbs.get(parent))
                .map(|parent| parent.label.clone()),
            depth: crumb.depth,
        })
        .collect::<Vec<_>>();

    let mut children: Vec<Element<'a, FrameMessage>> = Vec::new();
    let mut separator_needed = false;

    for (index, crumb) in crumbs.iter().enumerate() {
        if collapsed.hidden.contains(&index) {
            if index == collapsed.hidden.start && !hidden.is_empty() {
                if separator_needed {
                    children.push(crumb_separator(assets, palette));
                }
                children.push(ellipsis_menu(&hidden, palette, text_size));
                separator_needed = true;
            }
            continue;
        }

        if separator_needed {
            children.push(crumb_separator(assets, palette));
        }
        separator_needed = true;
        children.push(crumb_button(
            assets,
            palette,
            crumb,
            text_size,
            index + 1 == crumbs.len(),
        ));
    }
    // Crumbs carry their own padding, so a small gap keeps the chevrons tight.
    const CRUMB_GAP: f32 = 2.0;

    row(children)
        .spacing(CRUMB_GAP)
        .align_y(Alignment::Center)
        .into()
}

fn crumb_button<'a>(
    assets: &'a Assets,
    palette: Palette,
    crumb: &Crumb,
    text_size: f32,
    last: bool,
) -> Element<'a, FrameMessage> {
    let icon_size = f32::from(metrics::CRUMB_ICON);
    let mut content = Vec::new();
    if let Some(icon) = crumb_icon(crumb.kind) {
        // The icon takes the label's tone, so a current Home or drive crumb
        // is not dimmer than its own name.
        let tone = if last {
            ColorToken::Text
        } else {
            ColorToken::TextMuted
        };
        content.push(
            container(icon_element(assets, icon, icon_size, col(palette, tone)))
                .center(Length::Fixed(icon_size))
                .into(),
        );
    }
    // No explicit colour: the label inherits the crumb style's text colour,
    // which is muted for ancestors and brightens on hover.
    //
    // Line height 1.0 in a box exactly the icon's height: the default 1.3
    // line box adds space under the glyphs, so a label centred as a box sits
    // visibly lower than the icon beside it.
    let mut label = text(crumb.label.clone())
        .size(text_size)
        .line_height(iced::widget::text::LineHeight::Relative(1.0));
    if last {
        label = label.font(BOLD);
    }
    content.push(container(label).center_y(Length::Fixed(icon_size)).into());
    button(
        container(
            row(content)
                .spacing(f32::from(metrics::CRUMB_ICON_GAP))
                .align_y(Alignment::Center),
        )
        .center_y(Length::Fill),
    )
    .height(Length::Fixed(f32::from(metrics::CRUMB_HEIGHT)))
    .padding(Padding::from([0.0, f32::from(metrics::CRUMB_PADDING)]))
    .style(theme::crumb(palette, last))
    .on_press(FrameMessage::CrumbPressed { depth: crumb.depth })
    .into()
}

fn crumb_separator<'a>(assets: &'a Assets, palette: Palette) -> Element<'a, FrameMessage> {
    // Dimmer than the muted labels so the path reads as words, not arrows.
    let mut ink = col(palette, ColorToken::TextMuted);
    ink.a *= 0.6;
    icon_element(
        assets,
        IconName::ChevronRight,
        f32::from(metrics::CRUMB_SEPARATOR_ICON),
        ink,
    )
}

/// A hidden breadcrumb in the `…` menu.
///
/// The depth travels with the label so two folders that share a name stay
/// distinguishable: resolving the choice by label alone would send the first
/// match and navigate to the wrong folder. The parent name is shown so the menu
/// never presents two identical rows.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HiddenCrumb {
    label: String,
    parent: Option<String>,
    depth: usize,
}

impl fmt::Display for HiddenCrumb {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.parent {
            Some(parent) => write!(formatter, "{} — in {parent}", self.label),
            None => formatter.write_str(&self.label),
        }
    }
}

impl HiddenCrumb {
    fn message(&self) -> FrameMessage {
        FrameMessage::CrumbPressed { depth: self.depth }
    }
}

fn ellipsis_menu<'a>(
    hidden: &[HiddenCrumb],
    palette: Palette,
    text_size: f32,
) -> Element<'a, FrameMessage> {
    // Vertical padding brings the pick list to the crumb height, so the `…`
    // lines up with its neighbours.
    let vertical = ((f32::from(metrics::CRUMB_HEIGHT) - text_size * 1.3) / 2.0).max(0.0);
    pick_list(hidden.to_vec(), None::<HiddenCrumb>, |crumb| {
        crumb.message()
    })
    .placeholder("…")
    .handle(pick_list::Handle::None)
    .padding(Padding::from([vertical, f32::from(metrics::CRUMB_PADDING)]))
    .text_size(text_size)
    .style(theme::crumb_menu(palette))
    .menu_style(move |_| iced::overlay::menu::Style {
        background: Background::Color(col(palette, ColorToken::Surface)),
        border: Border {
            color: col(palette, ColorToken::Border),
            width: 1.0,
            radius: crate::theme::corner(f32::from(radius_px(Radius::Md))).into(),
        },
        text_color: col(palette, ColorToken::Text),
        selected_text_color: col(palette, ColorToken::Text),
        selected_background: Background::Color(col(palette, ColorToken::SurfaceAlt)),
        shadow: iced::Shadow::default(),
    })
    .into()
}

fn crumb_icon(kind: CrumbKind) -> Option<IconName> {
    match kind {
        CrumbKind::Home => Some(IconName::Home),
        CrumbKind::Root => Some(IconName::Drive),
        CrumbKind::Folder => None,
    }
}

fn sidebar_view<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let current = state
        .pane
        .location
        .as_ref()
        .and_then(|location| current_place(&location.path, &state.places));
    let (homes, devices) = sections(&state.places);
    let collapsed = state.sidebar_collapsed;
    let mut children: Vec<Element<'a, FrameMessage>> = Vec::new();
    if collapsed {
        // The rail drops the section titles; a hairline keeps the groups apart.
        for index in &homes {
            children.push(rail_row(
                state,
                assets,
                palette,
                *index,
                current == Some(*index),
            ));
        }
        if !homes.is_empty() && !devices.is_empty() {
            // A short rounded dash centred on the rail, not a line run edge to
            // edge: it reads as a deliberate break between the groups and
            // lines up with the icons above and below it.
            let mark = col(palette, ColorToken::Border);
            children.push(
                container(
                    container(Space::new())
                        .width(Length::Fixed(20.0))
                        .height(Length::Fixed(2.0))
                        .style(move |_| ContainerStyle {
                            background: Some(Background::Color(mark)),
                            border: Border {
                                radius: 1.0.into(),
                                ..Border::default()
                            },
                            ..ContainerStyle::default()
                        }),
                )
                .center_x(Length::Fill)
                .padding(Padding::from([space(SpaceToken::Sm), 0.0]))
                .into(),
            );
        }
        for index in &devices {
            children.push(rail_row(
                state,
                assets,
                palette,
                *index,
                current == Some(*index),
            ));
        }
    } else {
        children.push(section_header(state, "Places", palette, false));
        if homes.is_empty() {
            children.push(empty_label(state, "No places", palette));
        } else {
            for index in homes {
                children.push(place_row(
                    state,
                    assets,
                    palette,
                    index,
                    current == Some(index),
                ));
            }
        }
        if !devices.is_empty() {
            children.push(section_header(state, "Drives", palette, true));
            for index in devices {
                children.push(place_row(
                    state,
                    assets,
                    palette,
                    index,
                    current == Some(index),
                ));
            }
        }
    }
    let list = scrollable(
        column(children)
            .spacing(f32::from(metrics::SIDEBAR_ROW_GAP))
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill);
    // The inset keeps the rounded row highlights off the window edge and the
    // divider, so each row reads as a pill inside the sidebar.
    container(mouse_area(list).on_press(FrameMessage::RegionPressed(FocusRegion::Sidebar)))
        .width(Length::Fixed(f32::from(state.sidebar_px())))
        .height(Length::Fill)
        .padding(Padding::from(space(SpaceToken::Sm)))
        .style(panel(palette, ColorToken::Surface))
        .into()
}

/// One place on the collapsed rail: its icon and, for a drive, the drive id
/// (`C:`). The full name is in the tooltip.
fn rail_row<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    index: usize,
    current: bool,
) -> Element<'a, FrameMessage> {
    let place = &state.places[index];
    let (ink, icon_tone) = if current {
        (
            col(palette, ColorToken::OnSelection),
            col(palette, ColorToken::OnSelection),
        )
    } else {
        (
            col(palette, ColorToken::Text),
            col(palette, ColorToken::TextMuted),
        )
    };
    let icon_size = f32::from(metrics::SIDEBAR_ICON);
    let mut content: Vec<Element<'a, FrameMessage>> = vec![
        container(icon_element(
            assets,
            place_icon(place.kind),
            icon_size,
            icon_tone,
        ))
        .center(Length::Fixed(icon_size))
        .into(),
    ];
    if let Some(id) = &place.secondary {
        content.push(
            text(id.clone())
                .size(px(state, TextSize::Xs))
                .color(ink)
                .wrapping(iced::widget::text::Wrapping::None)
                .into(),
        );
    }
    let button = button(
        container(
            row(content)
                .spacing(space(SpaceToken::Xs))
                .align_y(Alignment::Center),
        )
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(f32::from(row_height_px(
        state.settings.density,
    ))))
    .padding(Padding::from(0))
    .style(theme::sidebar_row(palette, current))
    .on_press(FrameMessage::PlacePressed { index });
    let name = match &place.secondary {
        Some(id) => format!("{} ({id})", place.primary),
        None => place.primary.clone(),
    };
    tooltip(
        button,
        text(name).size(px(state, TextSize::Sm)),
        tooltip::Position::Right,
    )
    .gap(space(SpaceToken::Xs))
    .padding(space(SpaceToken::Xs))
    .style(theme::tooltip(palette))
    .delay(crate::frame::metrics::TOOLTIP_DELAY)
    .into()
}

/// A section title. Its text starts where the row icons start, so the
/// header and its rows share one left edge.
fn section_header<'a>(
    state: &'a FrameState,
    label: &'a str,
    palette: Palette,
    gap_above: bool,
) -> Element<'a, FrameMessage> {
    let top = if gap_above {
        space(SpaceToken::Md)
    } else {
        0.0
    };
    container(
        text(label)
            .size(px(state, TextSize::Xs))
            .font(BOLD)
            .color(col(palette, ColorToken::TextMuted)),
    )
    .padding(Padding::from([0.0, f32::from(metrics::SIDEBAR_ROW_PADDING)]).top(top))
    .height(Length::Fixed(
        f32::from(metrics::SECTION_HEADER_HEIGHT) + top,
    ))
    .align_y(Alignment::End)
    .into()
}

fn empty_label<'a>(
    state: &'a FrameState,
    label: &'a str,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    container(
        text(label)
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::TextMuted)),
    )
    .padding(Padding::from([
        0.0,
        f32::from(metrics::SIDEBAR_ROW_PADDING),
    ]))
    .height(Length::Fixed(f32::from(row_height_px(
        state.settings.density,
    ))))
    .align_y(Alignment::Center)
    .into()
}

/// One place: icon, name, and an optional muted detail pushed to the right.
///
/// The content is centred in a fixed-height row (an Iced button would place
/// it at the top), names never wrap, and the current place is marked by its
/// fill alone; a bold name would change width and jog the row.
fn place_row<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    index: usize,
    current: bool,
) -> Element<'a, FrameMessage> {
    let place = &state.places[index];
    let (primary, secondary, icon_tone) = if current {
        (
            col(palette, ColorToken::OnSelection),
            col(palette, ColorToken::OnSelection),
            col(palette, ColorToken::OnSelection),
        )
    } else {
        (
            col(palette, ColorToken::Text),
            col(palette, ColorToken::TextMuted),
            col(palette, ColorToken::TextMuted),
        )
    };
    let icon_size = f32::from(metrics::SIDEBAR_ICON);
    let mut content: Vec<Element<'a, FrameMessage>> = vec![
        container(icon_element(
            assets,
            place_icon(place.kind),
            icon_size,
            icon_tone,
        ))
        .center(Length::Fixed(icon_size))
        .into(),
        text(place.primary.clone())
            .size(px(state, TextSize::Sm))
            .color(primary)
            .wrapping(iced::widget::text::Wrapping::None)
            .width(Length::Fill)
            .into(),
    ];
    if let Some(secondary_label) = &place.secondary {
        content.push(
            text(secondary_label.clone())
                .size(px(state, TextSize::Xs))
                .color(secondary)
                .wrapping(iced::widget::text::Wrapping::None)
                .into(),
        );
    }
    button(
        container(
            row(content)
                .spacing(space(SpaceToken::Sm))
                .align_y(Alignment::Center),
        )
        .center_y(Length::Fill)
        .clip(true),
    )
    .width(Length::Fill)
    .height(Length::Fixed(f32::from(row_height_px(
        state.settings.density,
    ))))
    .padding(Padding::from([
        0.0,
        f32::from(metrics::SIDEBAR_ROW_PADDING),
    ]))
    .style(theme::sidebar_row(palette, current))
    .on_press(FrameMessage::PlacePressed { index })
    .into()
}
fn place_icon(kind: PlaceKind) -> IconName {
    match kind {
        PlaceKind::Home => IconName::Home,
        PlaceKind::Filesystem | PlaceKind::Drive => IconName::Drive,
        PlaceKind::Removable => IconName::Removable,
        PlaceKind::Network => IconName::Network,
        PlaceKind::QuickAccess(quick) => match quick {
            crate::frame::state::QuickAccess::Desktop => IconName::Desktop,
            crate::frame::state::QuickAccess::Documents => IconName::Document,
            crate::frame::state::QuickAccess::Downloads => IconName::Download,
            crate::frame::state::QuickAccess::Music => IconName::Audio,
            crate::frame::state::QuickAccess::Pictures => IconName::Image,
            crate::frame::state::QuickAccess::Videos => IconName::Video,
            crate::frame::state::QuickAccess::Public
            | crate::frame::state::QuickAccess::Templates => IconName::Folder,
        },
        PlaceKind::Trash => IconName::Trash,
    }
}

/// The sidebar's edge. Dragging it resizes the sidebar, and dragging it far
/// enough left collapses it to the icon rail (see `sidebar_snap_point`).
fn divider_view<'a>(dragging: bool, palette: Palette) -> Element<'a, FrameMessage> {
    // No drawn line: the whole handle is a soft blend from the sidebar's
    // colour into the view's (see `theme::divider`).
    mouse_area(
        container(Space::new())
            .width(Length::Fixed(f32::from(metrics::DIVIDER_HIT)))
            .height(Length::Fill)
            .style(theme::divider(palette, dragging)),
    )
    .on_press(FrameMessage::DividerPressed)
    .interaction(mouse::Interaction::ResizingHorizontally)
    .into()
}
/// Line height for status-bar text. The default 1.3 adds space below the
/// letters, so a centred text box puts them lower than the centred icon
/// buttons beside them; 1.0 centres the letters themselves.
const STATUS_LINE: iced::widget::text::LineHeight = iced::widget::text::LineHeight::Relative(1.0);

/// The status bar: muted text only, no icons, chips or dividers.
///
/// Left: how many items the folder shows and, when something is selected, how
/// many and how large. Right: only what needs attention while it is
/// happening: a running operation, plugin issues, or a folder that is not
/// updating. The height is fixed, so a changing selection never moves the bar.
fn status_view<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let size = px(state, TextSize::Sm);
    let muted = col(palette, ColorToken::TextMuted);
    let warning = col(palette, ColorToken::Warning);

    // Settings in the bottom-left corner, before the item count.
    let mut bar: Vec<Element<'a, FrameMessage>> = vec![status_icon_button(
        state,
        assets,
        palette,
        view_model::icon::ViewIcon::Host(IconName::Settings),
        toolbar::tooltip(ToolbarControl::Settings),
        state.settings_window.is_some(),
        FrameMessage::Toolbar(ToolbarControl::Settings),
    )];
    if state.pane.location.is_some() {
        bar.push(
            text(status::listing_text(
                &state.pane.listing,
                !state.pane.filter.is_empty(),
            ))
            .size(size)
            .line_height(STATUS_LINE)
            .color(muted)
            .into(),
        );
    }
    if let Some(selection) =
        status::selection_text(&state.pane.selection, state.pane.folder_size.as_ref())
    {
        bar.push(
            text(selection)
                .size(size)
                .line_height(STATUS_LINE)
                .color(muted)
                .into(),
        );
    }
    if let Some(note) = &state.status_note {
        bar.push(
            text(note.text.clone())
                .size(size)
                .line_height(STATUS_LINE)
                .color(col(palette, ColorToken::Text))
                .into(),
        );
    }
    bar.push(Space::new().width(Length::Fill).into());

    if let Some(operation) = &state.operation {
        bar.push(
            text(status::operation_text(operation, state.queued_operations))
                .size(size)
                .line_height(STATUS_LINE)
                .color(muted)
                .into(),
        );
        bar.push(
            progress_bar(0.0..=100.0, operation_progress(operation))
                .length(Length::Fixed(80.0))
                .girth(Length::Fixed(4.0))
                .style(theme::progress(palette))
                .into(),
        );
        bar.push(
            container(
                button(
                    text("Cancel")
                        .size(size)
                        .line_height(STATUS_LINE)
                        .color(muted),
                )
                .padding(Padding::from([2.0, space(SpaceToken::Xs)]))
                .style(theme::toolbar_button(palette, false))
                .on_press(FrameMessage::CancelOperation),
            )
            .id(widget::Id::new(CANCEL_OPERATION_ID))
            .into(),
        );
    }
    if let Some(issues) = status::issues_text(state.plugin_issues) {
        bar.push(
            button(
                text(issues)
                    .size(size)
                    .line_height(STATUS_LINE)
                    .color(warning),
            )
            .padding(Padding::from([2.0, space(SpaceToken::Xs)]))
            .style(theme::issues_badge(palette))
            .on_press(FrameMessage::OpenDiagnostics)
            .into(),
        );
    }
    // "Live" is the normal case and says nothing; only the failure shows.
    if let Some((label, reason)) = status::watch_indicator(&state.pane.watch)
        && !matches!(state.pane.watch, WatchState::Live)
    {
        let item = text(label)
            .size(size)
            .line_height(STATUS_LINE)
            .color(warning);
        bar.push(match reason {
            Some(reason) => tooltip(
                item,
                text(reason).size(size).line_height(STATUS_LINE),
                tooltip::Position::Top,
            )
            .gap(space(SpaceToken::Xs))
            .padding(space(SpaceToken::Xs))
            .style(theme::tooltip(palette))
            .delay(crate::frame::metrics::TOOLTIP_DELAY)
            .into(),
            None => item.into(),
        });
    }

    // The right corner holds the view switcher and the assistant toggle as
    // one tight cluster: they sit the corner gap apart, like they sit from
    // the edges, rather than the wide gap between status items.
    let mut corner: Vec<Element<'a, FrameMessage>> = Vec::new();
    // The view switcher, wearing the icon of the view on screen.
    if !state.pane.views.is_empty() {
        let current = state
            .pane
            .views
            .iter()
            .find(|view| view.active)
            .map_or_else(Default::default, |view| view.icon.clone());
        corner.push(status_menu_button(
            state,
            assets,
            palette,
            current,
            ToolbarControl::ViewSwitcher,
            Popover::ViewSwitcher,
        ));
    }
    // The assistant toggle in the bottom-right corner, drawn like its
    // neighbours and filled while the panel is open.
    corner.push(status_icon_button(
        state,
        assets,
        palette,
        view_model::icon::ViewIcon::Host(IconName::Assistant),
        toolbar::assistant_tooltip(),
        toolbar::assistant_active(state),
        FrameMessage::Assistant(crate::frame::assistant::message::PanelMessage::Toggle),
    ));
    bar.push(
        row(corner)
            .spacing(metrics::status_corner_gap())
            .align_y(Alignment::Center)
            .into(),
    );

    container(
        row(bar)
            .spacing(space(SpaceToken::Md))
            // The side inset equals the gap above and below the corner
            // buttons, so each sits the same distance from both edges and is
            // symmetric about the corner's diagonal.
            .padding(Padding::from([0.0, metrics::status_corner_gap()]))
            .height(Length::Fixed(f32::from(metrics::STATUS_BAR_HEIGHT)))
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .style(theme::status_bar(palette, window_corner(state)))
    .into()
}
/// One square icon button of the status bar: the muted icon on a clear
/// face, a rounded fill on hover, and the selection fill while `active`.
/// Every status-bar button is drawn by this, so they match in both themes.
fn status_icon_button<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    icon: view_model::icon::ViewIcon,
    tip: String,
    active: bool,
    on_press: FrameMessage,
) -> Element<'a, FrameMessage> {
    let tint = if active {
        col(palette, ColorToken::OnSelection)
    } else {
        col(palette, ColorToken::TextMuted)
    };
    let face = button(
        container(view_icon_element(
            assets,
            icon,
            f32::from(metrics::STATUS_BUTTON_ICON),
            tint,
        ))
        .center(Length::Fill),
    )
    .width(Length::Fixed(f32::from(metrics::STATUS_BUTTON)))
    .height(Length::Fixed(f32::from(metrics::STATUS_BUTTON)))
    .padding(Padding::from(0))
    .style(theme::toolbar_button(palette, active))
    .on_press(on_press);
    tooltip(
        face,
        text(tip).size(px(state, TextSize::Sm)),
        tooltip::Position::Top,
    )
    .gap(space(SpaceToken::Xs))
    .padding(space(SpaceToken::Xs))
    .style(theme::tooltip(palette))
    .delay(crate::frame::metrics::TOOLTIP_DELAY)
    .into()
}

/// A square icon button in the status bar that opens a menu above itself.
///
/// The same toolbar command and popover open it as before; only the
/// placement differs. The menu opens upward because the bar is at the
/// bottom of the window, and the dropdown keeps it inside the window at
/// either corner.
fn status_menu_button<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    icon: view_model::icon::ViewIcon,
    control: ToolbarControl,
    popover: Popover,
) -> Element<'a, FrameMessage> {
    let active = state.popover == Some(popover);
    // The ViewSwitcher now opens a centred modal (see `view_switcher_modal`),
    // so its status-bar button is only an anchor.
    status_icon_button(
        state,
        assets,
        palette,
        icon,
        toolbar::tooltip(control),
        active,
        FrameMessage::Toolbar(control),
    )
}

fn operation_progress(operation: &OperationStatus) -> f32 {
    status::operation_percentage(operation).map_or(0.0, |percentage| percentage as f32)
}

/// One plugin's views in the switcher modal.
struct ViewGroup<'a> {
    id: String,
    name: String,
    description: Option<String>,
    views: Vec<&'a ViewChoice>,
    active: bool,
}

/// Every offered view, grouped by the plugin that owns it.
fn view_groups<'a>(state: &'a FrameState) -> Vec<ViewGroup<'a>> {
    let mut groups: Vec<ViewGroup<'a>> = Vec::new();
    for view in &state.pane.views {
        if let Some(group) = groups.iter_mut().find(|group| group.id == view.plugin) {
            group.views.push(view);
            group.active |= view.active;
        } else {
            groups.push(ViewGroup {
                id: view.plugin.clone(),
                name: view.plugin_name.clone(),
                description: view.plugin_description.clone(),
                views: vec![view],
                active: view.active,
            });
        }
    }
    groups
}

/// The view switcher: a centred modal in two columns, like the Settings
/// window. The left column identifies the plugin (name, description, id, so
/// two forks that share a name are still distinguishable); the right column
/// lists that plugin's views.
fn view_switcher_modal<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let groups = view_groups(state);
    let selected = state
        .view_modal_plugin
        .as_deref()
        .filter(|id| groups.iter().any(|group| group.id == *id))
        .or_else(|| groups.iter().find(|group| group.active).map(|group| group.id.as_str()))
        .or_else(|| groups.first().map(|group| group.id.as_str()))
        .map(str::to_owned);
    let views: Vec<&'a ViewChoice> = selected
        .as_deref()
        .and_then(|id| groups.iter().find(|group| group.id == id))
        .map(|group| group.views.clone())
        .unwrap_or_default();
    // Two forks can share a name, so the id is shown only when it disambiguates.
    let duplicate_names = groups.iter().enumerate().any(|(index, group)| {
        groups
            .iter()
            .skip(index + 1)
            .any(|other| other.name == group.name)
    });
    // Enough for the content, up to the window's cap; the panes scroll past it.
    let natural = (44.0
        + (groups.len() as f32 * 72.0).max(views.len() as f32 * MENU_ROW + 12.0)
        + 20.0)
        .max(200.0);

    Responsive::new(move |size| {
        let width = 560.0_f32.min(size.width - 32.0).max(300.0);
        let max_height = 420.0_f32.min(size.height - 48.0).max(200.0);
        let height = natural.min(max_height).max(180.0);

        let title = text("Views")
            .size(px(state, TextSize::Sm))
            .font(BOLD)
            .color(col(palette, ColorToken::Text))
            .width(Length::Fill);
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
        .on_press(FrameMessage::ClosePopover);
        let header = container(
            row![title, close]
                .spacing(space(SpaceToken::Sm))
                .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding(Padding::from([
            space(SpaceToken::Sm),
            space(SpaceToken::Md),
        ]));

        let left = container(
            scrollable(
                column(groups.iter().map(|group| {
                    plugin_choice(
                        state,
                        palette,
                        group,
                        selected.as_deref() == Some(group.id.as_str()),
                        duplicate_names,
                    )
                }))
                .spacing(2.0)
                .width(Length::Fill),
            )
            .height(Length::Fill),
        )
        .width(Length::Fixed(240.0))
        .height(Length::Fill)
        .padding(Padding::from(space(SpaceToken::Sm)));

        let mut right_rows: Vec<Element<'a, FrameMessage>> = Vec::new();
        if views.is_empty() {
            right_rows.push(
                container(
                    text("No views available")
                        .size(px(state, TextSize::Sm))
                        .color(col(palette, ColorToken::TextMuted)),
                )
                .padding(space(SpaceToken::Sm))
                .into(),
            );
        } else {
            for view in &views {
                right_rows.push(view_modal_row(state, assets, palette, view));
            }
        }
        let right = container(
            scrollable(column(right_rows).spacing(2.0).width(Length::Fill))
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::from(space(SpaceToken::Sm)));

        let body = row![
            left,
            rule::vertical(1.0).style(theme::separator(palette)),
            right,
        ]
        .height(Length::Fill);

        let card = container(column![
            header,
            rule::horizontal(1.0).style(theme::separator(palette)),
            body,
        ])
        .width(Length::Fixed(width))
        .height(Length::Fixed(height))
        .padding(Padding::from(1.0))
        .style(theme::popover(palette));
        // Presses on the card stop here, so they never reach the backdrop.
        let card = mouse_area(card)
            .on_press(FrameMessage::ConsumePress)
            .on_right_press(FrameMessage::ConsumePress);

        let backdrop = mouse_area(
            container(Space::new().width(Length::Fill).height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(theme::backdrop(palette)),
        )
        .on_press(FrameMessage::ClosePopover);

        stack(vec![
            iced::widget::opaque(backdrop),
            container(card)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into(),
        ])
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    })
    .into()
}

/// One plugin card in the modal's left column.
fn plugin_choice<'a>(
    state: &'a FrameState,
    palette: Palette,
    group: &ViewGroup<'_>,
    selected: bool,
    show_id: bool,
) -> Element<'a, FrameMessage> {
    let name_ink = if selected {
        col(palette, ColorToken::OnSelection)
    } else {
        col(palette, ColorToken::Text)
    };
    let sub_ink = if selected {
        let mut ink = col(palette, ColorToken::OnSelection);
        ink.a = 0.75;
        ink
    } else {
        col(palette, ColorToken::TextMuted)
    };
    let mut lines: Vec<Element<'a, FrameMessage>> = vec![
        text(group.name.clone())
            .size(px(state, TextSize::Sm))
            .font(BOLD)
            .color(name_ink)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
            .into(),
    ];
    if let Some(description) = group.description.as_deref() {
        lines.push(
            text(description.to_owned())
                .size(px(state, TextSize::Xs))
                .color(sub_ink)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                .into(),
        );
    }
    if show_id {
        lines.push(
            container(
                text(group.id.clone())
                    .size(px(state, TextSize::Xs))
                    .color(sub_ink)
                    .wrapping(iced::widget::text::Wrapping::None),
            )
            .width(Length::Fill)
            .clip(true)
            .into(),
        );
    }
    button(column(lines).spacing(2.0).width(Length::Fill))
        .width(Length::Fill)
        .padding(Padding::from([
            space(SpaceToken::Sm),
            space(SpaceToken::Sm),
        ]))
        .style(theme::toolbar_button(palette, selected))
        .on_press(FrameMessage::ViewModalPluginChosen(group.id.clone()))
        .into()
}

/// One view row in the modal's right column.
fn view_modal_row<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    view: &'a ViewChoice,
) -> Element<'a, FrameMessage> {
    let icon = f32::from(metrics::POPOVER_ICON);
    // The check column is always reserved, so titles line up.
    let check: Element<'a, FrameMessage> = if view.active {
        icon_element(
            assets,
            IconName::Check,
            icon,
            col(palette, ColorToken::Accent),
        )
    } else {
        Space::new().width(Length::Fixed(icon)).into()
    };
    let draft: Element<'a, FrameMessage> = if view.draft {
        text("Draft")
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::Warning))
            .wrapping(iced::widget::text::Wrapping::None)
            .into()
    } else {
        Space::new().into()
    };
    button(
        container(
            row![
                view_icon_element(
                    assets,
                    view.icon.clone(),
                    icon,
                    col(palette, ColorToken::TextMuted)
                ),
                text(view.title.clone())
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::Text))
                    .wrapping(iced::widget::text::Wrapping::None)
                    .width(Length::Fill),
                draft,
                check,
            ]
            .spacing(space(SpaceToken::Sm))
            .align_y(Alignment::Center),
        )
        .center_y(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(MENU_ROW))
    .padding(Padding::from([0.0, space(SpaceToken::Sm)]))
    .style(theme::toolbar_button(palette, view.active))
    .on_press(FrameMessage::ViewChosen(view.id.clone()))
    .into()
}
pub(crate) fn segment<'a>(
    state: &'a FrameState,
    palette: Palette,
    label: &'a str,
    selected: bool,
    message: FrameMessage,
) -> Element<'a, FrameMessage> {
    button(
        text(label)
            .size(px(state, TextSize::Sm))
            .color(if selected {
                col(palette, ColorToken::OnSelection)
            } else {
                col(palette, ColorToken::Text)
            }),
    )
    .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
    .style(theme::toolbar_button(palette, selected))
    .on_press(message)
    .into()
}

/// The frame subscription: keys always, pointer events while dragging, and
/// platform theme changes.
pub fn subscription(state: &FrameState) -> Subscription<FrameMessage> {
    let keys = event::listen_with(key_event);
    let mouse = if state.sidebar_dragging {
        event::listen_with(mouse_event)
    } else {
        Subscription::none()
    };
    // Only while editing, so ordinary clicks cost nothing.
    let presses = if state.pane.path_edit.is_some() || state.pane.search.is_some() {
        event::listen_with(press_event)
    } else {
        Subscription::none()
    };
    let theme = iced::system::theme_changes()
        .map(|mode| FrameMessage::SystemModeChanged(system_mode(mode)));
    // The running indicator's dots need a frame while a Turn runs; nothing
    // else advances `chat.anim`, so without this the line is static.
    let animation = if state.assistant.chat.running {
        iced::time::every(std::time::Duration::from_millis(120)).map(FrameMessage::Tick)
    } else {
        Subscription::none()
    };
    let notifications = if state.notifications.has_timed() {
        iced::time::every(std::time::Duration::from_millis(250)).map(FrameMessage::Tick)
    } else {
        Subscription::none()
    };
    // Only while a submenu change is waiting out its delay.
    let submenu = if state
        .context_menu
        .is_some_and(|menu| menu.pending.is_some())
    {
        iced::time::every(std::time::Duration::from_millis(30)).map(FrameMessage::Tick)
    } else {
        Subscription::none()
    };

    let tab_drag = if state.tab_drag.is_some() {
        event::listen_with(tab_release_event)
    } else {
        Subscription::none()
    };
    let settings = if state.settings_window.is_some() {
        event::listen_with(crate::frame::settings_ui::pointer_event)
    } else {
        Subscription::none()
    };
    Subscription::batch([
        keys,
        mouse,
        presses,
        theme,
        animation,
        notifications,
        submenu,
        settings,
        tab_drag,
    ])
}

fn tab_release_event(
    event: Event,
    _status: event::Status,
    _window: iced::window::Id,
) -> Option<FrameMessage> {
    matches!(
        event,
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
    )
    .then_some(FrameMessage::TabDragEnded)
}

fn press_event(
    event: Event,
    _status: event::Status,
    _window: iced::window::Id,
) -> Option<FrameMessage> {
    match event {
        Event::Mouse(mouse::Event::ButtonPressed(_)) => Some(FrameMessage::PointerPressed),
        Event::Mouse(mouse::Event::CursorMoved { position }) => Some(FrameMessage::PointerMoved {
            y: position.y.clamp(0.0, f32::from(u16::MAX)) as u16,
        }),
        _ => None,
    }
}

/// The initial platform-theme query. An application runs this at boot and maps
/// the answer into its own message type.
pub fn system_theme() -> Task<FrameMessage> {
    iced::system::theme().map(|mode| FrameMessage::SystemModeChanged(system_mode(mode)))
}

/// Maps an Iced theme mode to the frame's system-mode value.
pub fn system_mode(mode: iced::theme::Mode) -> SystemMode {
    match mode {
        iced::theme::Mode::Light => SystemMode::Light,
        iced::theme::Mode::Dark => SystemMode::Dark,
        iced::theme::Mode::None => SystemMode::Unknown,
    }
}

fn key_event(
    event: Event,
    status: event::Status,
    _window: iced::window::Id,
) -> Option<FrameMessage> {
    let Event::Keyboard(keyboard::Event::KeyPressed {
        key,
        modifiers,
        repeat,
        ..
    }) = event
    else {
        return None;
    };

    let chord = chord_from_iced(&key, modifiers)?;
    Some(FrameMessage::Key {
        chord,
        repeat,
        captured: status == event::Status::Captured,
    })
}

fn mouse_event(
    event: Event,
    _status: event::Status,
    _window: iced::window::Id,
) -> Option<FrameMessage> {
    match event {
        // The handle is the card's outline, VIEW_INSET to the right of the
        // sidebar's end, so the sidebar width is the pointer's x minus that.
        Event::Mouse(mouse::Event::CursorMoved { position }) => Some(FrameMessage::CursorMoved {
            x: position.x - f32::from(metrics::VIEW_INSET),
        }),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
        | Event::Mouse(mouse::Event::CursorLeft) => Some(FrameMessage::DragEnded),
        _ => None,
    }
}

/// Converts an Iced key event into the frame's logical chord.
pub fn chord_from_iced(key: &keyboard::Key, modifiers: Modifiers) -> Option<KeyChord> {
    let key = match key {
        keyboard::Key::Named(named) => match named {
            Named::ArrowLeft => KeyName::ArrowLeft,
            Named::ArrowRight => KeyName::ArrowRight,
            Named::ArrowUp => KeyName::ArrowUp,
            Named::ArrowDown => KeyName::ArrowDown,
            Named::Home => KeyName::Home,
            Named::End => KeyName::End,
            Named::PageUp => KeyName::PageUp,
            Named::PageDown => KeyName::PageDown,
            Named::Backspace => KeyName::Backspace,
            Named::Delete => KeyName::Delete,
            Named::Escape => KeyName::Escape,
            Named::Tab => KeyName::Tab,
            Named::Enter => KeyName::Enter,
            Named::F2 => KeyName::F2,
            Named::F5 => KeyName::F5,
            Named::Space => KeyName::Char(' '),
            _ => return None,
        },
        keyboard::Key::Character(text) => {
            let character = text.chars().next()?;
            if !character.is_ascii() {
                return None;
            }
            KeyName::Char(character.to_ascii_lowercase())
        }
        keyboard::Key::Unidentified => return None,
    };

    Some(KeyChord {
        key,
        mods: Mods {
            ctrl: modifiers.contains(Modifiers::CTRL),
            alt: modifiers.contains(Modifiers::ALT),
            shift: modifiers.contains(Modifiers::SHIFT),
            logo: modifiers.contains(Modifiers::LOGO),
        },
    })
}

/// Turns effects into Iced tasks.
pub fn run_effects(effects: Vec<Effect>) -> Task<FrameMessage> {
    let tasks = effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Request(_) => None,
            Effect::FocusField(slot) => Some(iced::widget::operation::focus::<FrameMessage>(
                field_id(slot),
            )),
            Effect::SelectAllInField(slot) => Some(iced::widget::operation::select_all::<
                FrameMessage,
            >(field_id(slot))),
            Effect::SelectRangeInField { slot, start, end } => Some(
                iced::widget::operation::select_range::<FrameMessage>(field_id(slot), start, end),
            ),
            // `focus` unfocuses every focusable whose id differs from its
            // target, so an id no widget uses clears every text field.
            Effect::BlurFields => Some(iced::widget::operation::focus::<FrameMessage>(
                widget::Id::new(NO_FOCUS_ID),
            )),
            Effect::SnapTranscript => Some(iced::widget::operation::snap_to_end::<FrameMessage>(
                widget::Id::new(crate::frame::assistant::ui::TRANSCRIPT_ID),
            )),
            // Only one of the two fields exists at a time, so either answers.
            Effect::QueryPathEditorFocus => Some(
                iced::widget::operation::is_focused(widget::Id::new(PATH_EDITOR_ID)).then(|path| {
                    iced::widget::operation::is_focused(widget::Id::new(FILTER_ID))
                        .map(move |search| FrameMessage::PathEditorFocus(path || search))
                }),
            ),
            Effect::QueryTextFocus { chord, path_editor } => {
                let filter = iced::widget::operation::is_focused(widget::Id::new(FILTER_ID));
                Some(filter.then(move |filter_focused| {
                    let composer = iced::widget::operation::is_focused(widget::Id::new(
                        crate::frame::assistant::ui::COMPOSER_ID,
                    ));
                    composer.then(move |composer_focused| {
                        if path_editor {
                            let path = iced::widget::operation::is_focused(widget::Id::new(
                                PATH_EDITOR_ID,
                            ));
                            path.then(move |path_focused| {
                                Task::done(FrameMessage::TextFocusResolved {
                                    chord,
                                    focused: filter_focused || composer_focused || path_focused,
                                })
                            })
                        } else {
                            Task::done(FrameMessage::TextFocusResolved {
                                chord,
                                focused: filter_focused || composer_focused,
                            })
                        }
                    })
                }))
            }
        })
        .collect::<Vec<_>>();

    Task::batch(tasks)
}

fn field_id(slot: FieldSlot) -> widget::Id {
    widget::Id::new(match slot {
        FieldSlot::PathEditor => PATH_EDITOR_ID,
        FieldSlot::Filter => FILTER_ID,
        FieldSlot::DialogName => crate::frame::overlay_ui::DIALOG_NAME_ID,
        FieldSlot::PanelComposer => crate::frame::assistant::ui::COMPOSER_ID,
        FieldSlot::ModelSearch => crate::frame::assistant::ui::MODEL_SEARCH_ID,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_crumbs_with_equal_labels_keep_their_own_depth() {
        let shallow = HiddenCrumb {
            label: "x".to_owned(),
            parent: Some("docs".to_owned()),
            depth: 2,
        };
        let deep = HiddenCrumb {
            label: "x".to_owned(),
            parent: Some("archive".to_owned()),
            depth: 3,
        };

        assert_eq!(shallow.to_string(), "x — in docs");
        assert_eq!(deep.to_string(), "x — in archive");
        assert_ne!(shallow, deep);
        assert_eq!(shallow.message(), FrameMessage::CrumbPressed { depth: 2 });
        assert_eq!(deep.message(), FrameMessage::CrumbPressed { depth: 3 });
    }

    #[test]
    fn a_hidden_first_crumb_shows_no_parent() {
        let crumb = HiddenCrumb {
            label: "Home".to_owned(),
            parent: None,
            depth: 0,
        };

        assert_eq!(crumb.to_string(), "Home");
    }
}
