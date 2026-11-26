//! Palette-to-Iced theme and component style functions.

use iced::border::Border;
use iced::theme::Palette as IcedPalette;
use iced::widget::rule::{self, FillMode};
use iced::widget::{button, container, progress_bar, svg, text_input};
use iced::{Background, Color, Shadow, Theme, Vector};
use view_model::palette::{Palette, ThemeMode};
use view_model::tokens::{ColorToken, Radius, Rgb, Tone, radius_px};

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

fn rounded(color: Color, width: f32, radius: Radius) -> Border {
    Border {
        color,
        width,
        radius: f32::from(radius_px(radius)).into(),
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
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        }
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
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// The style of a breadcrumb button.
pub fn crumb(palette: Palette) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (fill, text) = match status {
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
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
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
            palette.get(ColorToken::Accent)
        } else {
            palette.get(ColorToken::TextMuted)
        };

        text_input::Style {
            background: background(color(palette.get(ColorToken::Background))),
            border: rounded(
                color(border_color),
                if focused { 2.0 } else { 1.0 },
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
pub fn status_bar(palette: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        text_color: Some(color(palette.get(ColorToken::TextMuted))),
        background: Some(background(color(palette.get(ColorToken::Surface)))),
        border: Border::default(),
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
                radius: f32::from(radius_px(Radius::Md)).into(),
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
            radius: f32::from(radius_px(Radius::Sm)).into(),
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

/// The style of the sidebar divider, highlighted while dragging.
pub fn divider(palette: Palette, dragging: bool) -> impl Fn(&Theme) -> rule::Style {
    move |_theme| rule::Style {
        color: color(palette.get(if dragging {
            ColorToken::Accent
        } else {
            ColorToken::Border
        })),
        radius: 0.0.into(),
        fill_mode: FillMode::Full,
        snap: true,
    }
}

/// The style of a focused region ring.
pub fn region_focus_ring(palette: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        text_color: None,
        background: None,
        border: rounded(color(palette.get(ColorToken::Accent)), 2.0, Radius::Sm),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// The style of an icon.
pub fn icon(palette: Palette, tone: Tone) -> svg::Style {
    svg::Style {
        color: Some(color(palette.get(tone.color()))),
    }
}
