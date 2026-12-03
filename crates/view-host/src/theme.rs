//! Palette-to-Iced theme and component style functions.

use iced::border::{self, Border};
use iced::theme::Palette as IcedPalette;
use iced::widget::rule::{self, FillMode};
use iced::widget::{button, container, pick_list, progress_bar, text_input};
use iced::{Background, Color, Shadow, Theme, Vector};
use view_model::node::ButtonStyle;
use view_model::palette::{Palette, ThemeMode};
use view_model::tokens::{ColorToken, Radius, Rgb, SurfaceTone, Tone, radius_px};

/// Converts a view-model colour to an Iced colour.
pub fn color(rgb: Rgb) -> Color {
    Color::from_rgb8(rgb.r, rgb.g, rgb.b)
}

/// A colour at half opacity, for disabled content.
pub fn disabled(color: Color) -> Color {
    Color {
        a: color.a * 0.5,
        ..color
    }
}

/// Builds the base Iced theme from a palette.
pub fn iced_theme(palette: &Palette, mode: ThemeMode) -> Theme {
    Theme::custom(
        format!("Morph {}", mode.as_str()),
        IcedPalette {
            background: color(palette.get(ColorToken::Background)),
            text: color(palette.get(ColorToken::Text)),
            primary: color(palette.get(ColorToken::Accent)),
            success: color(palette.get(ColorToken::Success)),
            warning: color(palette.get(ColorToken::Warning)),
            danger: color(palette.get(ColorToken::Danger)),
        },
    )
}

fn background(color: Color) -> Background {
    Background::Color(color)
}

/// Whether the interface draws square corners instead of rounded ones.
///
/// Every style function reads it through [`corner`], so one setting changes
/// every card, row, button and menu. The frame sets it at the start of each
/// view, before anything is drawn; there is one window, so one flag serves.
static SQUARE_CORNERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Chooses square corners (`true`) or rounded ones for everything drawn next.
pub fn set_square_corners(square: bool) {
    SQUARE_CORNERS.store(square, std::sync::atomic::Ordering::Relaxed);
}

/// A corner radius, or none when square corners are chosen. Shapes that are
/// round by nature (a circular handle, a dot) do not go through this.
pub fn corner(radius: f32) -> f32 {
    if SQUARE_CORNERS.load(std::sync::atomic::Ordering::Relaxed) {
        0.0
    } else {
        radius
    }
}

fn rounded(color: Color, width: f32, radius: Radius) -> Border {
    Border {
        color,
        width,
        radius: corner(f32::from(radius_px(radius))).into(),
    }
}

/// The style of a toolbar button.
pub fn toolbar_button(
    palette: Palette,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (fill, text) = match status {
            button::Status::Active if active => (
                Some(palette.get(ColorToken::Selection)),
                palette.get(ColorToken::OnSelection),
            ),
            button::Status::Active => (None, palette.get(ColorToken::Text)),
            button::Status::Hovered => (
                Some(palette.get(ColorToken::SurfaceAlt)),
                palette.get(ColorToken::Text),
            ),
            button::Status::Pressed => (
                Some(palette.get(ColorToken::Border)),
                palette.get(ColorToken::Text),
            ),
            button::Status::Disabled => (None, palette.get(ColorToken::TextMuted)),
        };

        let text = if matches!(status, button::Status::Disabled) {
            disabled(color(text))
        } else {
            color(text)
        };

        button::Style {
            background: fill.map(|rgb| background(color(rgb))),
            text_color: text,
            // Rounded so hover and pressed fills read as soft pills, not tiles.
            border: rounded(Color::TRANSPARENT, 0.0, Radius::Md),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// The style of a tab in the title bar.
///
/// The open tab is a rounded card in the view's own background colour with
/// the same hairline outline, so it reads as the top of the view it shows.
/// The other tabs are clear with muted labels and take the usual soft hover.
pub fn tab(palette: Palette, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (fill, text, edge) = if active {
            (
                Some(ColorToken::Background),
                ColorToken::Text,
                Some(ColorToken::Border),
            )
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => {
                    (Some(ColorToken::SurfaceAlt), ColorToken::Text, None)
                }
                _ => (None, ColorToken::TextMuted, None),
            }
        };
        button::Style {
            background: fill.map(|token| background(color(palette.get(token)))),
            text_color: color(palette.get(text)),
            border: rounded(
                edge.map_or(Color::TRANSPARENT, |token| color(palette.get(token))),
                if edge.is_some() { 1.0 } else { 0.0 },
                Radius::Md,
            ),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// The style of a title-bar caption button: no fill in any state.
///
/// Hover is shown by the icon changing colour, so the button adds nothing.
pub fn caption_button(_palette: Palette) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, _status| button::Style {
        background: None,
        text_color: Color::TRANSPARENT,
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}
/// The style of a sidebar row.
pub fn sidebar_row(
    palette: Palette,
    current: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (fill, text) = match status {
            button::Status::Active if current => (
                Some(palette.get(ColorToken::Selection)),
                palette.get(ColorToken::OnSelection),
            ),
            button::Status::Active => (None, palette.get(ColorToken::Text)),
            button::Status::Hovered => (
                Some(palette.get(ColorToken::SurfaceAlt)),
                palette.get(ColorToken::Text),
            ),
            button::Status::Pressed => (
                Some(palette.get(ColorToken::Border)),
                palette.get(ColorToken::Text),
            ),
            button::Status::Disabled => (None, palette.get(ColorToken::TextMuted)),
        };

        button::Style {
            background: fill.map(|rgb| background(color(rgb))),
            text_color: color(text),
            // Rounded pills, matching the toolbar buttons.
            border: rounded(Color::TRANSPARENT, 0.0, Radius::Md),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// The style of a breadcrumb button.
///
/// Ancestors are muted and brighten on hover; the current folder is always
/// full-strength text. The label takes its colour from this style, so hover
/// recolours it without the caller tracking state.
pub fn crumb(palette: Palette, current: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (fill, text) = match status {
            button::Status::Active if current => (None, ColorToken::Text),
            button::Status::Active => (None, ColorToken::TextMuted),
            button::Status::Hovered => (Some(ColorToken::SurfaceAlt), ColorToken::Text),
            button::Status::Pressed => (Some(ColorToken::Border), ColorToken::Text),
            button::Status::Disabled => (None, ColorToken::TextMuted),
        };
        button::Style {
            background: fill.map(|token| background(color(palette.get(token)))),
            text_color: color(palette.get(text)),
            border: rounded(Color::TRANSPARENT, 0.0, Radius::Sm),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// The style of the collapsed-breadcrumb `…` menu: drawn like a crumb, with
/// no box or arrow, so it reads as one more step in the path.
pub fn crumb_menu(palette: Palette) -> impl Fn(&Theme, pick_list::Status) -> pick_list::Style {
    move |_theme, status| {
        let fill = match status {
            pick_list::Status::Active => None,
            pick_list::Status::Hovered | pick_list::Status::Opened { .. } => {
                Some(ColorToken::SurfaceAlt)
            }
        };
        let text = color(palette.get(if fill.is_some() {
            ColorToken::Text
        } else {
            ColorToken::TextMuted
        }));
        pick_list::Style {
            text_color: text,
            placeholder_color: text,
            handle_color: text,
            background: fill.map_or(Background::Color(Color::TRANSPARENT), |token| {
                background(color(palette.get(token)))
            }),
            border: rounded(Color::TRANSPARENT, 0.0, Radius::Sm),
        }
    }
}

/// The style of a text field.
pub fn text_field(
    palette: Palette,
    error: bool,
) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_theme, status| {
        let focused = matches!(status, text_input::Status::Focused { .. });
        let border_color = if error {
            palette.get(ColorToken::Danger)
        } else if focused {
            // Quiet focus: a neutral tone, no accent colour.
            palette.get(ColorToken::TextMuted)
        } else {
            palette.get(ColorToken::Border)
        };

        text_input::Style {
            background: background(color(palette.get(ColorToken::Background))),
            border: rounded(
                color(border_color),
                // One width in every state, so focusing never shifts the text.
                1.0,
                Radius::Sm,
            ),
            icon: color(palette.get(ColorToken::TextMuted)),
            placeholder: color(palette.get(ColorToken::TextMuted)),
            value: color(palette.get(ColorToken::Text)),
            selection: color(palette.get(ColorToken::Selection)),
        }
    }
}

/// The style of a popover card.
pub fn popover(palette: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        text_color: Some(color(palette.get(ColorToken::Text))),
        background: Some(background(color(palette.get(ColorToken::Surface)))),
        border: rounded(color(palette.get(ColorToken::Border)), 1.0, Radius::Md),
        shadow: Shadow {
            color: Color::from_rgba8(0, 0, 0, 0.18),
            offset: Vector::new(0.0, 2.0),
            blur_radius: 8.0,
        },
        snap: true,
    }
}

/// The style of a tooltip.
pub fn tooltip(palette: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        text_color: Some(color(palette.get(ColorToken::Background))),
        background: Some(background(color(palette.get(ColorToken::Text)))),
        border: rounded(color(palette.get(ColorToken::Text)), 0.0, Radius::Sm),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// The style of the status bar.
pub fn status_bar(palette: Palette, corner: f32) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        text_color: Some(color(palette.get(ColorToken::TextMuted))),
        background: Some(background(color(palette.get(ColorToken::Surface)))),
        // The window is rounded, so the bar's bottom corners must follow it;
        // a container clips to a rectangle, not to the rounded frame.
        border: Border {
            radius: border::Radius::default()
                .bottom_left(corner)
                .bottom_right(corner),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// The style of the plugin-issue badge.
pub fn issues_badge(palette: Palette) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let fill = match status {
            button::Status::Hovered | button::Status::Pressed => ColorToken::Border,
            _ => ColorToken::SurfaceAlt,
        };

        button::Style {
            background: Some(background(color(palette.get(fill)))),
            text_color: color(palette.get(ColorToken::Warning)),
            border: Border {
                radius: crate::theme::corner(f32::from(radius_px(Radius::Md))).into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// The style of the operation progress bar.
pub fn progress(palette: Palette) -> impl Fn(&Theme) -> progress_bar::Style {
    move |_theme| progress_bar::Style {
        background: background(color(palette.get(ColorToken::SurfaceAlt))),
        bar: background(color(palette.get(ColorToken::Accent))),
        border: Border {
            radius: crate::theme::corner(f32::from(radius_px(Radius::Sm))).into(),
            ..Border::default()
        },
    }
}

/// The style of a 1-pixel divider rule.
pub fn separator(palette: Palette) -> impl Fn(&Theme) -> rule::Style {
    move |_theme| rule::Style {
        color: color(palette.get(ColorToken::Border)),
        radius: 0.0.into(),
        fill_mode: FillMode::Full,
        snap: true,
    }
}

/// The style of a plugin primitive button.
pub fn primitive_button(
    palette: Palette,
    style: ButtonStyle,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (fill, text) = match (style, status) {
            (ButtonStyle::Primary, button::Status::Active) => {
                (Some(ColorToken::Accent), ColorToken::OnAccent)
            }
            (ButtonStyle::Primary, button::Status::Hovered)
            | (ButtonStyle::Primary, button::Status::Pressed) => {
                (Some(ColorToken::Accent), ColorToken::OnAccent)
            }
            // A disabled primary must not look enabled, and its label must
            // stay readable: muted text on the alternative surface, like the
            // other disabled styles.
            (ButtonStyle::Primary, button::Status::Disabled) => {
                (Some(ColorToken::SurfaceAlt), ColorToken::TextMuted)
            }
            (ButtonStyle::Secondary, button::Status::Active) => {
                (Some(ColorToken::SurfaceAlt), ColorToken::Text)
            }
            (ButtonStyle::Secondary, button::Status::Hovered) => {
                (Some(ColorToken::Border), ColorToken::Text)
            }
            (ButtonStyle::Secondary, button::Status::Pressed) => {
                (Some(ColorToken::Border), ColorToken::Text)
            }
            (ButtonStyle::Secondary, button::Status::Disabled) => {
                (Some(ColorToken::SurfaceAlt), ColorToken::TextMuted)
            }
            (ButtonStyle::Ghost, button::Status::Active) => (None, ColorToken::Text),
            (ButtonStyle::Ghost, button::Status::Hovered) => {
                (Some(ColorToken::SurfaceAlt), ColorToken::Text)
            }
            (ButtonStyle::Ghost, button::Status::Pressed) => {
                (Some(ColorToken::Border), ColorToken::Text)
            }
            (ButtonStyle::Ghost, button::Status::Disabled) => (None, ColorToken::TextMuted),
        };

        button::Style {
            background: fill.map(|token| background(color(palette.get(token)))),
            text_color: color(palette.get(text)),
            border: Border {
                radius: crate::theme::corner(f32::from(radius_px(Radius::Sm))).into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// The style of a destructive confirm button.
pub fn danger_button(palette: Palette) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let fill = match status {
            button::Status::Active | button::Status::Hovered => ColorToken::Danger,
            button::Status::Pressed => ColorToken::Border,
            button::Status::Disabled => ColorToken::SurfaceAlt,
        };
        let text = if matches!(status, button::Status::Disabled) {
            ColorToken::TextMuted
        } else {
            ColorToken::OnAccent
        };

        button::Style {
            background: Some(background(color(palette.get(fill)))),
            text_color: color(palette.get(text)),
            border: Border {
                radius: crate::theme::corner(f32::from(radius_px(Radius::Sm))).into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// The style of a primitive container.
pub fn container_tone(
    palette: Palette,
    tone: SurfaceTone,
    border: bool,
) -> impl Fn(&Theme) -> container::Style {
    container_tone_rounded(palette, tone, border, None)
}

/// The style of a primitive container with an optional corner radius token
/// (Requirement 26.4). An absent radius keeps [`container_tone`]'s style.
pub fn container_tone_rounded(
    palette: Palette,
    tone: SurfaceTone,
    border: bool,
    radius: Option<view_model::layout::CornerRadius>,
) -> impl Fn(&Theme) -> container::Style {
    move |_theme| {
        // A tinted surface is a light wash of its tone with a hairline of the
        // same tone, the look the frame's own notices use.
        if let Some(token) = tone.wash() {
            let tint = color(palette.get(token));
            let mut edge = rounded(Color { a: 0.35, ..tint }, 1.0, Radius::Md);
            if let Some(radius) = radius {
                edge.radius = corner(f32::from(radius.px())).into();
            }
            return container::Style {
                text_color: Some(color(palette.get(ColorToken::Text))),
                background: Some(background(Color { a: 0.12, ..tint })),
                border: edge,
                shadow: Shadow::default(),
                snap: true,
            };
        }
        let fill = match tone {
            SurfaceTone::Surface | SurfaceTone::Card => Some(ColorToken::Surface),
            SurfaceTone::Raised => Some(ColorToken::SurfaceAlt),
            _ => None,
        };

        // A card always has its hairline and corners; `border` only matters
        // for the flat surfaces.
        let mut edge = if border || tone == SurfaceTone::Card {
            rounded(color(palette.get(ColorToken::Border)), 1.0, Radius::Md)
        } else {
            Border::default()
        };
        if let Some(radius) = radius {
            edge.radius = corner(f32::from(radius.px())).into();
        }
        let shadow = if tone == SurfaceTone::Card {
            Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.28),
                offset: Vector::new(0.0, 2.0),
                blur_radius: 12.0,
            }
        } else {
            Shadow::default()
        };
        container::Style {
            text_color: Some(color(palette.get(ColorToken::Text))),
            background: fill.map(|token| background(color(palette.get(token)))),
            border: edge,
            shadow,
            snap: true,
        }
    }
}

/// The style of a badge: a one-pixel outline in the tone colour.
pub fn badge(palette: Palette, tone: Tone) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        text_color: Some(color(palette.get(tone.color()))),
        background: None,
        border: rounded(color(palette.get(tone.color())), 1.0, Radius::Sm),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// The style of a tonal progress bar.
pub fn tone_progress(palette: Palette, tone: Tone) -> impl Fn(&Theme) -> progress_bar::Style {
    move |_theme| {
        let bar = match tone {
            Tone::Default => ColorToken::Accent,
            other => other.color(),
        };

        progress_bar::Style {
            background: background(color(palette.get(ColorToken::SurfaceAlt))),
            bar: background(color(palette.get(bar))),
            border: Border {
                radius: crate::theme::corner(f32::from(radius_px(Radius::Sm))).into(),
                ..Border::default()
            },
        }
    }
}

/// The style of a dialog card.
pub fn dialog_card(palette: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        text_color: Some(color(palette.get(ColorToken::Text))),
        background: Some(background(color(palette.get(ColorToken::Surface)))),
        border: rounded(color(palette.get(ColorToken::Border)), 1.0, Radius::Md),
        shadow: Shadow {
            color: Color::from_rgba8(0, 0, 0, 0.25),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 16.0,
        },
        snap: true,
    }
}

/// The translucent fill behind a dialog.
pub fn backdrop(palette: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_theme| {
        let mut fill = color(palette.get(ColorToken::Background));
        fill.a = 0.6;

        container::Style {
            text_color: None,
            background: Some(background(fill)),
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// The style of one notification card.
pub fn notification(palette: Palette, tone: Tone) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        text_color: Some(color(palette.get(tone.color()))),
        background: Some(background(color(palette.get(ColorToken::Surface)))),
        border: rounded(color(palette.get(tone.color())), 1.0, Radius::Md),
        shadow: Shadow {
            color: Color::from_rgba8(0, 0, 0, 0.18),
            offset: Vector::new(0.0, 2.0),
            blur_radius: 8.0,
        },
        snap: true,
    }
}

/// The style of the diagnostics drawer.
pub fn drawer(palette: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        text_color: Some(color(palette.get(ColorToken::Text))),
        background: Some(background(color(palette.get(ColorToken::Surface)))),
        border: Border {
            color: color(palette.get(ColorToken::Border)),
            width: 1.0,
            radius: 0.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// The style of a panel edge (the sidebar's, the assistant panel's).
///
/// At rest it is plain surface: the view card's own outline already marks
/// the boundary, so a second line beside it only adds noise. While it is
/// dragged, a soft accent stripe down its middle shows the handle under the
/// pointer.
pub fn divider(palette: Palette, dragging: bool) -> impl Fn(&Theme) -> container::Style {
    move |_theme| {
        let surface = color(palette.get(ColorToken::Surface));
        // At rest it paints nothing: the handle lies over the view card's
        // outline, and any fill here would hide that edge.
        if !dragging {
            return container::Style::default();
        }
        let mut accent = color(palette.get(ColorToken::Accent));
        accent.a = 0.7;
        let stripe = iced::gradient::Linear::new(iced::Radians(std::f32::consts::FRAC_PI_2))
            .add_stop(0.0, surface)
            .add_stop(0.3, surface)
            .add_stop(0.5, accent)
            .add_stop(0.7, surface)
            .add_stop(1.0, surface);
        container::Style {
            background: Some(Background::Gradient(iced::Gradient::Linear(stripe))),
            ..container::Style::default()
        }
    }
}
/// The style of a slider: an accent rail up to the handle and the border
/// tone after it, with a round handle on the surface colour ringed in the
/// accent. Hover and drag thicken the ring, so the handle responds without a
/// colour of its own.
pub fn slider(
    palette: Palette,
) -> impl Fn(&Theme, iced::widget::slider::Status) -> iced::widget::slider::Style {
    move |_theme, status| {
        use iced::widget::slider::{Handle, HandleShape, Rail, Status, Style};
        let accent = color(palette.get(ColorToken::Accent));
        let ring = match status {
            Status::Active => 2.0,
            Status::Hovered | Status::Dragged => 3.0,
        };
        Style {
            rail: Rail {
                backgrounds: (
                    background(accent),
                    background(color(palette.get(ColorToken::Border))),
                ),
                width: 4.0,
                border: rounded(Color::TRANSPARENT, 0.0, Radius::Sm),
            },
            handle: Handle {
                shape: HandleShape::Circle { radius: 8.0 },
                background: background(color(palette.get(ColorToken::Surface))),
                border_width: ring,
                border_color: accent,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette() -> Palette {
        crate::Assets::load().expect("assets").light
    }

    fn fill(style: &button::Style) -> Option<Color> {
        match style.background {
            Some(Background::Color(color)) => Some(color),
            _ => None,
        }
    }

    #[test]
    fn a_disabled_primary_button_is_muted_not_accent() {
        let palette = palette();
        let style = primitive_button(palette, ButtonStyle::Primary);

        let active = style(&Theme::Light, button::Status::Active);
        assert_eq!(fill(&active), Some(color(palette.get(ColorToken::Accent))));
        assert_eq!(active.text_color, color(palette.get(ColorToken::OnAccent)));

        // Disabled must differ from active in fill and text, so a button
        // without `on_press` is visibly disabled (Requirement 4.2).
        let disabled = style(&Theme::Light, button::Status::Disabled);
        assert_eq!(
            fill(&disabled),
            Some(color(palette.get(ColorToken::SurfaceAlt)))
        );
        assert_eq!(
            disabled.text_color,
            color(palette.get(ColorToken::TextMuted))
        );
        assert_ne!(fill(&active), fill(&disabled));
    }

    #[test]
    fn a_disabled_danger_button_is_readable_on_the_alternative_surface() {
        let palette = palette();
        let style = danger_button(palette);

        let active = style(&Theme::Light, button::Status::Active);
        assert_eq!(fill(&active), Some(color(palette.get(ColorToken::Danger))));
        assert_eq!(active.text_color, color(palette.get(ColorToken::OnAccent)));

        // A pending delete shows muted text on the alternative surface, never
        // accent text on a light fill.
        let disabled = style(&Theme::Light, button::Status::Disabled);
        assert_eq!(
            fill(&disabled),
            Some(color(palette.get(ColorToken::SurfaceAlt)))
        );
        assert_eq!(
            disabled.text_color,
            color(palette.get(ColorToken::TextMuted))
        );
        assert_ne!(
            disabled.text_color,
            color(palette.get(ColorToken::OnAccent))
        );
    }
}
