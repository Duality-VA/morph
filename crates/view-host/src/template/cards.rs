//! The cards template: one fixed-size card per entry (Requirement 24).
//!
//! From top to bottom a card draws the image slot with the badge over its
//! top-right corner, the title, the subtitle, and one `<label>  <value>` line
//! per card field. A field without a value leaves its line empty, so the lines
//! stay aligned across cards.

use iced::widget::text::Wrapping;
use iced::widget::{Space, column, container, row, stack, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use view_model::action::SessionId;
use view_model::field::FieldRef;
use view_model::format::FormatTime;
use view_model::icon::IconName;
use view_model::template::{CardImage, CardSurface, CardsSpec, ColumnSpec, TitleAlign};
use view_model::tokens::{ColorToken, TextSize, space_px, text_px};
use view_model::value::FieldValue;

use crate::template::band::{
    CARD_PADDING_PX, CARD_TITLE_PX, CardLines, card_image_px, card_line_px, card_px,
};
use crate::template::icons::icon_for;
use crate::template::kind::{Cell, CellContent, cell};
use crate::template::store::StoreEntry;
use crate::template::thumbs;
use crate::template::widget::tone_color;
use crate::template::{RenderCtx, TemplateConfig};

/// The Iced alignment for a cards title.
fn alignment_of(align: TitleAlign) -> Alignment {
    match align {
        TitleAlign::Start => Alignment::Start,
        TitleAlign::Center => Alignment::Center,
        TitleAlign::End => Alignment::End,
    }
}

/// The lines a cards spec draws, for the card size.
#[must_use]
pub fn lines_of(spec: &CardsSpec) -> CardLines {
    CardLines {
        image: spec.image.is_some(),
        subtitle: spec.subtitle.is_some(),
        fields: u8::try_from(spec.fields.len()).unwrap_or(u8::MAX),
    }
}

/// The card size of a cards configuration, in logical pixels.
#[must_use]
pub fn size_of(
    config: &TemplateConfig<'_>,
    density: view_model::tokens::Density,
) -> Option<(u32, u32)> {
    config
        .cards
        .map(|cards| card_px(cards.tile, density, lines_of(cards), cards.gap))
}

/// A column that formats one card value like a table cell.
fn column_of(field: &FieldRef) -> ColumnSpec {
    ColumnSpec {
        field: field.clone(),
        ..ColumnSpec::default()
    }
}

/// The text of the card's title: the field's value, or the display name when
/// the field has none (Requirement 24.7).
#[must_use]
pub fn title_text(entry: &StoreEntry, spec: &CardsSpec, at: FormatTime<'_>) -> String {
    match cell(entry, &column_of(&spec.title), at).content {
        CellContent::Text(value) if !value.is_empty() => value,
        CellContent::Badges(items) if !items.is_empty() => items.join(", "),
        _ => entry.name.clone(),
    }
}

/// The text of the subtitle line, when it has a value.
#[must_use]
pub fn subtitle_text(entry: &StoreEntry, spec: &CardsSpec, at: FormatTime<'_>) -> Option<String> {
    let field = spec.subtitle.as_ref()?;
    match cell(entry, &column_of(field), at).content {
        CellContent::Text(value) if !value.is_empty() => Some(value),
        _ => None,
    }
}

/// The label and cell of every card field, in order.
#[must_use]
pub fn field_lines(
    entry: &StoreEntry,
    spec: &CardsSpec,
    at: FormatTime<'_>,
) -> Vec<(String, Cell)> {
    spec.fields
        .iter()
        .map(|field| {
            let column = ColumnSpec {
                field: field.field.clone(),
                format: field.format.clone(),
                rules: field.rules.clone(),
                ..ColumnSpec::default()
            };
            let label = field
                .label
                .clone()
                .unwrap_or_else(|| field_label(&field.field));
            (label, cell(entry, &column, at))
        })
        .collect()
}

/// The badge's text and tone, when the badge field has a value.
#[must_use]
pub fn badge_of(entry: &StoreEntry, spec: &CardsSpec, at: FormatTime<'_>) -> Option<Cell> {
    let badge = spec.badge.as_ref()?;
    let column = ColumnSpec {
        field: badge.field.clone(),
        rules: badge.rules.clone(),
        ..ColumnSpec::default()
    };
    let drawn = cell(entry, &column, at);
    matches!(drawn.content, CellContent::Text(_)).then_some(drawn)
}

/// The entry a card's image slot shows: the entry itself for `"entry"`, or the
/// entry a `file` field names (Requirement 24.4). `None` draws the icon.
#[must_use]
pub fn image_source<'a>(entry: &'a StoreEntry, spec: &CardsSpec) -> Option<&'a SessionId> {
    match spec.image.as_ref()? {
        CardImage::Entry => Some(&entry.id),
        CardImage::Field(FieldRef::Scraped(name)) => match entry.fields.get(name) {
            Some(FieldValue::File(id)) => Some(id),
            _ => None,
        },
        CardImage::Field(_) => None,
    }
}

fn field_label(field: &FieldRef) -> String {
    match field {
        FieldRef::Name => "Name".to_owned(),
        FieldRef::Size => "Size".to_owned(),
        FieldRef::Modified => "Modified".to_owned(),
        FieldRef::Created => "Created".to_owned(),
        FieldRef::Accessed => "Accessed".to_owned(),
        FieldRef::Mode => "Permissions".to_owned(),
        FieldRef::Owner => "Owner".to_owned(),
        FieldRef::Group => "Group".to_owned(),
        FieldRef::Attributes => "Attributes".to_owned(),
        FieldRef::Kind => "Kind".to_owned(),
        FieldRef::Ext => "Ext".to_owned(),
        FieldRef::ChildCount => "Items".to_owned(),
        FieldRef::Computed(name) | FieldRef::Scraped(name) => name.as_str().to_owned(),
    }
}

fn col(ctx: &RenderCtx<'_>, token: ColorToken) -> Color {
    crate::theme::color(ctx.palette.get(token))
}

fn px(ctx: &RenderCtx<'_>, size: TextSize) -> f32 {
    f32::from(text_px(size, ctx.scale))
}

/// One line that keeps its height and clips what does not fit.
fn line<'a, M: Clone + 'a>(height: u32, content: Element<'a, M>) -> Element<'a, M> {
    container(content)
        .width(Length::Fill)
        .height(Length::Fixed(height as f32))
        .align_y(Alignment::Center)
        .clip(true)
        .into()
}

fn clipped<'a>(value: String, size: f32, color: Color) -> iced::widget::Text<'a> {
    text(value).size(size).color(color).wrapping(Wrapping::None)
}

/// Draws one card.
#[must_use]
pub fn card<'a, M: Clone + 'a>(
    entry: &'a StoreEntry,
    spec: &'a CardsSpec,
    ctx: &RenderCtx<'a>,
    selected: bool,
    focused: bool,
    cut: bool,
) -> Element<'a, M> {
    let at = FormatTime {
        zone: &ctx.zone,
        now_ms: ctx.now_ms,
    };
    let text_color = if cut {
        col(ctx, ColorToken::TextMuted)
    } else if selected {
        col(ctx, ColorToken::OnSelection)
    } else {
        col(ctx, ColorToken::Text)
    };
    let muted = if selected {
        text_color
    } else {
        col(ctx, ColorToken::TextMuted)
    };
    let (width, height) = card_px(spec.tile, ctx.density, lines_of(spec), spec.gap);
    let line_height = card_line_px(ctx.density);
    let badge = badge_of(entry, spec, at);

    let mut parts: Vec<Element<'a, M>> = Vec::new();
    if spec.image.is_some() {
        let slot = card_image_px(spec.tile);
        let icon = icon_for(entry.kind, &entry.ext, false);
        let source = image_source(entry, spec);
        let picture: Element<'a, M> = container(thumbs::image_slot(
            source,
            icon.base,
            slot as u16,
            ctx,
            text_color,
        ))
        .width(Length::Fill)
        .height(Length::Fixed(slot as f32))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into();
        match &badge {
            Some(badge) => {
                let corner: Element<'a, M> = container(badge_view(badge, ctx, text_color))
                    .width(Length::Fill)
                    .height(Length::Fixed(slot as f32))
                    .align_x(Alignment::End)
                    .align_y(Alignment::Start)
                    .into();
                parts.push(
                    container(stack![picture, corner])
                        .width(Length::Fill)
                        .height(Length::Fixed(slot as f32))
                        .into(),
                );
            }
            None => parts.push(picture),
        }
    }

    let title = clipped(
        title_text(entry, spec, at),
        px(ctx, TextSize::Md),
        text_color,
    )
    .font(crate::frame::ui::BOLD);
    // Without an image slot the badge sits on the title line.
    let title_alignment = alignment_of(spec.title_align);
    let title_line: Element<'a, M> = match (&badge, spec.image.is_some()) {
        (Some(badge), false) => row![
            container(title)
                .width(Length::Fill)
                .align_x(title_alignment),
            badge_view(badge, ctx, text_color)
        ]
        .align_y(Alignment::Center)
        .spacing(4)
        .into(),
        _ => container(title)
            .width(Length::Fill)
            .align_x(title_alignment)
            .into(),
    };
    if spec.image.is_some() {
        if let Some(gap) = spec.gap {
            parts.push(Space::new().height(f32::from(space_px(gap))).into());
        }
    }
    parts.push(line(CARD_TITLE_PX, title_line));
    if spec.subtitle.is_some() {
        let value = subtitle_text(entry, spec, at).unwrap_or_default();
        parts.push(line(
            line_height,
            clipped(value, px(ctx, TextSize::Sm), muted).into(),
        ));
    }
    for (label, drawn) in field_lines(entry, spec, at) {
        parts.push(line(
            line_height,
            field_line(label, drawn, ctx, text_color, muted, selected),
        ));
    }

    let selection = col(ctx, ColorToken::Selection);
    let accent = col(ctx, ColorToken::Accent);
    let surface = col(ctx, ColorToken::SurfaceAlt);
    let border = col(ctx, ColorToken::Border);
    let plain = spec.surface == CardSurface::Plain;
    // The outer box is exactly the tile the band layout reserves; the visible
    // card sits inside it with a 2 px margin, so neighbours do not touch.
    container(
        container(
            column(parts)
                .spacing(0)
                .padding(Padding::from(CARD_PADDING_PX as f32))
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(move |_| container::Style {
            background: if plain && !selected {
                None
            } else {
                Some(Background::Color(if selected { selection } else { surface }))
            },
            border: Border {
                color: if focused { accent } else { border },
                width: if plain && !focused && !selected {
                    0.0
                } else {
                    1.0
                },
                radius: 6.0.into(),
            },
            ..container::Style::default()
        }),
    )
    .width(Length::Fixed(width as f32))
    .height(Length::Fixed(height as f32))
    .padding(2)
    .into()
}

fn field_line<'a, M: Clone + 'a>(
    label: String,
    drawn: Cell,
    ctx: &RenderCtx<'a>,
    text_color: Color,
    muted: Color,
    selected: bool,
) -> Element<'a, M> {
    let size = px(ctx, TextSize::Sm);
    let value_color = if selected {
        text_color
    } else {
        drawn
            .tone
            .map_or(text_color, |tone| tone_color(ctx.palette, tone))
    };
    let value = match drawn.content {
        CellContent::Text(value) => value,
        CellContent::Badges(items) => items.join(", "),
        CellContent::Check => "\u{2713}".to_owned(),
        CellContent::Empty => String::new(),
    };
    row![
        clipped(label, size, muted),
        Space::new().width(Length::Fixed(8.0)),
        clipped(value, size, value_color),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn badge_view<'a, M: Clone + 'a>(
    drawn: &Cell,
    ctx: &RenderCtx<'a>,
    text_color: Color,
) -> Element<'a, M> {
    let tint = drawn
        .tone
        .map_or(text_color, |tone| tone_color(ctx.palette, tone));
    let value = match &drawn.content {
        CellContent::Text(value) => value.clone(),
        _ => String::new(),
    };
    container(clipped(value, px(ctx, TextSize::Xs), tint))
        .padding(Padding::from([1.0, 6.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(Color { a: 0.18, ..tint })),
            border: Border {
                color: Color { a: 0.5, ..tint },
                width: 1.0,
                radius: 4.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// The icon the image slot draws before thumbnails exist.
#[must_use]
pub const fn fallback_icon() -> IconName {
    IconName::Folder
}
