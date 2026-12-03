//! Shared widgets, styles and formatters of the assistant panel.
//!
//! Every screen of the panel builds its buttons, tiles and text from here, so
//! a change of radius, hover colour or spacing happens in one place.

use iced::widget::svg::Style as SvgStyle;
use iced::widget::{button, container, row, svg, text, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow, Theme};
use view_model::assistant::Provider;
use view_model::icon::IconName;
use view_model::palette::Palette;
use view_model::tokens::{ColorToken, Space as SpaceToken, TextSize};

use crate::assets::Assets;
use crate::frame::assistant::message::PanelMessage;
use crate::frame::message::FrameMessage;
use crate::frame::state::FrameState;
use crate::frame::ui::{col, icon_element, px, space};
use crate::theme;

/// The corner radius of buttons, tiles and cards.
pub(crate) const RADIUS: f32 = 8.0;
/// The side of a square icon button.
pub(crate) const ICON_BUTTON: f32 = 28.0;
/// The side of an icon inside a button.
pub(crate) const ICON_SIZE: f32 = 16.0;

/// What a button means; the style follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The one action a screen wants: filled with the accent colour.
    Primary,
    /// A normal action: a quiet filled button.
    Secondary,
    /// A control that only shows a background under the pointer.
    Ghost,
    /// A destructive action: red text, a red wash under the pointer.
    Danger,
}

/// A colour mixed `amount` of the way from `from` to `to`.
pub(crate) fn mix(from: Color, to: Color, amount: f32) -> Color {
    Color {
        r: from.r + (to.r - from.r) * amount,
        g: from.g + (to.g - from.g) * amount,
        b: from.b + (to.b - from.b) * amount,
        a: from.a + (to.a - from.a) * amount,
    }
}

/// `color` at `alpha` opacity.
pub(crate) fn tint(color: Color, alpha: f32) -> Color {
    Color { a: alpha, ..color }
}

/// The text colour a button of `kind` draws with.
pub(crate) fn foreground(palette: Palette, kind: Kind, enabled: bool) -> Color {
    if !enabled {
        return col(palette, ColorToken::TextMuted);
    }
    match kind {
        Kind::Primary => col(palette, ColorToken::OnAccent),
        Kind::Secondary | Kind::Ghost => col(palette, ColorToken::Text),
        Kind::Danger => col(palette, ColorToken::Danger),
    }
}

/// The style of a button of `kind`; `active` keeps a Ghost button highlighted.
pub(crate) fn button_style(
    palette: Palette,
    kind: Kind,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let text_color = col(palette, ColorToken::Text);
        let muted = col(palette, ColorToken::TextMuted);
        let accent = col(palette, ColorToken::Accent);
        let alt = col(palette, ColorToken::SurfaceAlt);
        let danger = col(palette, ColorToken::Danger);

        let (fill, color) = match (kind, status) {
            (Kind::Primary, button::Status::Active) => {
                (Some(accent), col(palette, ColorToken::OnAccent))
            }
            (Kind::Primary, button::Status::Hovered) => (
                Some(mix(accent, Color::WHITE, 0.14)),
                col(palette, ColorToken::OnAccent),
            ),
            (Kind::Primary, button::Status::Pressed) => (
                Some(mix(accent, Color::BLACK, 0.14)),
                col(palette, ColorToken::OnAccent),
            ),
            (Kind::Primary, button::Status::Disabled) => (Some(alt), muted),
            (Kind::Secondary, button::Status::Active) => (Some(alt), text_color),
            (Kind::Secondary, button::Status::Hovered) => {
                (Some(mix(alt, text_color, 0.10)), text_color)
            }
            (Kind::Secondary, button::Status::Pressed) => {
                (Some(mix(alt, text_color, 0.16)), text_color)
            }
            (Kind::Secondary, button::Status::Disabled) => (Some(tint(alt, 0.5)), muted),
            (Kind::Ghost, button::Status::Active) if active => (
                Some(col(palette, ColorToken::Selection)),
                col(palette, ColorToken::OnSelection),
            ),
            (Kind::Ghost, button::Status::Active) => (None, text_color),
            (Kind::Ghost, button::Status::Hovered) => (Some(alt), text_color),
            (Kind::Ghost, button::Status::Pressed) => {
                (Some(mix(alt, text_color, 0.08)), text_color)
            }
            (Kind::Ghost, button::Status::Disabled) => (None, muted),
            (Kind::Danger, button::Status::Active) => (None, danger),
            (Kind::Danger, button::Status::Hovered) => (Some(tint(danger, 0.14)), danger),
            (Kind::Danger, button::Status::Pressed) => (Some(tint(danger, 0.22)), danger),
            (Kind::Danger, button::Status::Disabled) => (None, muted),
        };

        button::Style {
            background: fill.map(Background::Color),
            text_color: color,
            border: Border {
                radius: RADIUS.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// A text button. `None` for `message` draws it disabled.
pub(crate) fn text_button<'a>(
    state: &'a FrameState,
    palette: Palette,
    label: impl Into<String>,
    message: Option<PanelMessage>,
    kind: Kind,
) -> Element<'a, FrameMessage> {
    let label: String = label.into();
    button(text(label).size(px(state, TextSize::Sm)))
        .padding(Padding::from([6.0, space(SpaceToken::Md)]))
        .style(button_style(palette, kind, false))
        .on_press_maybe(message.map(FrameMessage::Assistant))
        .into()
}

/// A text button with an icon before its label.
pub(crate) fn icon_text_button<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    icon: IconName,
    label: impl Into<String>,
    message: Option<PanelMessage>,
    kind: Kind,
) -> Element<'a, FrameMessage> {
    let label: String = label.into();
    let color = foreground(palette, kind, message.is_some());
    button(
        row![
            icon_element(assets, icon, 14.0, color),
            text(label).size(px(state, TextSize::Sm)),
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([6.0, space(SpaceToken::Md)]))
    .style(button_style(palette, kind, false))
    .on_press_maybe(message.map(FrameMessage::Assistant))
    .into()
}

/// A square icon button whose glyph takes an explicit colour when enabled.
#[expect(
    clippy::too_many_arguments,
    reason = "the drawing context (state, assets, palette) plus the button's own five properties"
)]
pub(crate) fn icon_button_colored<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    icon: IconName,
    label: &'static str,
    message: Option<PanelMessage>,
    kind: Kind,
    color: iced::Color,
) -> Element<'a, FrameMessage> {
    let ink = if message.is_some() {
        color
    } else {
        foreground(palette, kind, false)
    };
    let button = button(
        container(icon_element(assets, icon, ICON_SIZE, ink))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fixed(ICON_BUTTON))
    .height(Length::Fixed(ICON_BUTTON))
    .padding(Padding::from(0))
    .style(button_style(palette, kind, false))
    .on_press_maybe(message.map(FrameMessage::Assistant));

    tooltip(
        button,
        text(label).size(px(state, TextSize::Sm)),
        tooltip::Position::Bottom,
    )
    .gap(space(SpaceToken::Xs))
    .padding(space(SpaceToken::Xs))
    .style(theme::tooltip(palette))
    .into()
}

/// A square icon button with a tooltip naming it. `None` draws it disabled.
#[expect(
    clippy::too_many_arguments,
    reason = "the drawing context (state, assets, palette) plus the button's own five properties"
)]
pub(crate) fn icon_button<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    icon: IconName,
    label: &'static str,
    message: Option<PanelMessage>,
    kind: Kind,
    active: bool,
) -> Element<'a, FrameMessage> {
    let color = if active {
        col(palette, ColorToken::OnSelection)
    } else {
        foreground(palette, kind, message.is_some())
    };
    let button = button(
        container(icon_element(assets, icon, ICON_SIZE, color))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fixed(ICON_BUTTON))
    .height(Length::Fixed(ICON_BUTTON))
    .padding(Padding::from(0))
    .style(button_style(palette, kind, active))
    .on_press_maybe(message.map(FrameMessage::Assistant));

    tooltip(
        button,
        text(label).size(px(state, TextSize::Sm)),
        tooltip::Position::Bottom,
    )
    .gap(space(SpaceToken::Xs))
    .padding(space(SpaceToken::Xs))
    .style(theme::tooltip(palette))
    .into()
}

/// A provider's logo tinted `color`, or a generic icon when it has none.
pub(crate) fn logo<'a>(
    assets: &'a Assets,
    provider: Provider,
    size: f32,
    color: Color,
) -> Element<'a, FrameMessage> {
    match assets.provider_handle(provider) {
        Some(handle) => svg(handle)
            .width(size)
            .height(size)
            .style(move |_, _| SvgStyle { color: Some(color) })
            .into(),
        None => icon_element(assets, IconName::Network, size, color),
    }
}

/// A provider's logo on a rounded tile.
pub(crate) fn logo_tile<'a>(
    assets: &'a Assets,
    palette: Palette,
    provider: Provider,
    size: f32,
) -> Element<'a, FrameMessage> {
    let fill = col(palette, ColorToken::SurfaceAlt);
    container(logo(
        assets,
        provider,
        (size * 0.56).round(),
        col(palette, ColorToken::Text),
    ))
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .center_x(Length::Fixed(size))
    .center_y(Length::Fixed(size))
    .style(move |_| container::Style {
        background: Some(Background::Color(fill)),
        border: Border {
            radius: (size * 0.28).into(),
            ..Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

/// A card: a padded block on a raised surface. A border is drawn only when
/// `edge` names a colour, for the one state that must stand out.
pub(crate) fn card_style(
    palette: Palette,
    fill: ColorToken,
    edge: Option<ColorToken>,
) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        text_color: Some(col(palette, ColorToken::Text)),
        background: Some(Background::Color(col(palette, fill))),
        border: Border {
            color: edge.map_or(Color::TRANSPARENT, |edge| col(palette, edge)),
            width: if edge.is_some() { 1.0 } else { 0.0 },
            radius: RADIUS.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// A card washed with `token` at low opacity, for notices.
pub(crate) fn wash_style(
    palette: Palette,
    token: ColorToken,
) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        text_color: Some(col(palette, ColorToken::Text)),
        background: Some(Background::Color(tint(col(palette, token), 0.10))),
        border: Border {
            radius: RADIUS.into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// `bytes` as `512 B`, `12.3 KB` or `4.1 MB`.
pub(crate) fn human_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let value = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if value < KB * KB {
        format!("{:.1} KB", value / KB)
    } else {
        format!("{:.1} MB", value / (KB * KB))
    }
}

/// `milliseconds` as `0.4s`, `9.2s`, `51s` or `1m 12s`.
#[allow(dead_code)] // Only the unit tests below use it, after the merge.
pub(crate) fn duration_text(milliseconds: u64) -> String {
    if milliseconds < 10_000 {
        return format!("{:.1}s", milliseconds as f64 / 1000.0);
    }
    let seconds = (milliseconds + 500) / 1000;
    if seconds < 60 {
        format!("{seconds}s")
    } else {
        format!("{}m {}s", seconds / 60, seconds % 60)
    }
}

/// How long ago `then_ms` was at `now_ms`, or an empty string when unknown.
pub(crate) fn relative_time(then_ms: i64, now_ms: i64) -> String {
    if then_ms <= 0 || now_ms < then_ms {
        return String::new();
    }
    let seconds = (now_ms - then_ms) / 1000;
    match seconds {
        0..=59 => "just now".to_owned(),
        60..=3599 => format!("{} min ago", seconds / 60),
        3600..=86_399 => format!("{} h ago", seconds / 3600),
        86_400..=172_799 => "yesterday".to_owned(),
        _ => format!("{} days ago", seconds / 86_400),
    }
}

/// The wall clock in milliseconds since the Unix epoch.
///
/// Drawing reads the clock only to word a relative time such as "2 h ago".
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_read_in_the_largest_fitting_unit() {
        assert_eq!(human_bytes(52), "52 B");
        assert_eq!(human_bytes(12_582), "12.3 KB");
        assert_eq!(human_bytes(145_923), "142.5 KB");
        assert_eq!(human_bytes(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn durations_keep_a_decimal_only_while_it_matters() {
        assert_eq!(duration_text(0), "0.0s");
        assert_eq!(duration_text(240), "0.2s");
        assert_eq!(duration_text(9_240), "9.2s");
        assert_eq!(duration_text(51_000), "51s");
        assert_eq!(duration_text(72_400), "1m 12s");
    }

    #[test]
    fn relative_times_round_down_and_hide_unknown_ones() {
        let now = 10_000_000_000;
        assert_eq!(relative_time(0, now), "");
        assert_eq!(relative_time(now + 5, now), "");
        assert_eq!(relative_time(now - 20_000, now), "just now");
        assert_eq!(relative_time(now - 5 * 60_000, now), "5 min ago");
        assert_eq!(relative_time(now - 3 * 3_600_000, now), "3 h ago");
        assert_eq!(relative_time(now - 30 * 3_600_000, now), "yesterday");
        assert_eq!(relative_time(now - 4 * 86_400_000, now), "4 days ago");
    }

    #[test]
    fn mixing_moves_from_the_first_colour_to_the_second() {
        let mixed = mix(Color::BLACK, Color::WHITE, 0.5);
        assert!((mixed.r - 0.5).abs() < f32::EPSILON);
        assert_eq!(mix(Color::BLACK, Color::WHITE, 0.0), Color::BLACK);
    }
}
