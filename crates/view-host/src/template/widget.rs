//! The Iced template widgets: a virtualised body and the key/pointer shell.

use std::time::Instant;

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::keyboard;
use iced::keyboard::key::Named;
use iced::widget::scrollable::Viewport;
use iced::widget::svg::Style as SvgStyle;
use iced::widget::{
    Space, button, column, container, mouse_area, row, scrollable, stack, svg, text,
};
use iced::{
    Alignment, Background, Border, Color, Element, Event, Length, Padding, Rectangle, Size, Vector,
    window,
};
use view_model::field::FieldRef;
use view_model::icon::IconName;
use view_model::selection::Selection;
use view_model::tokens::{ColorToken, TextSize, row_height_px, text_px};

use crate::frame::keymap::Mods;
use crate::frame::state::FocusRegion;
use crate::frame::ui::chord_from_iced;
use crate::template::band::{Band, BandLayout, hit, tile_px, visible_range};
use crate::template::display::{Chevron, DisplayOrder, Row};
use crate::template::icons::{EntryIcon, icon_for};
use crate::template::kind::{CellContent, cell_text};
use crate::template::state::TemplateState;
use crate::template::store::{EntryStore, StoreEntry};
use crate::template::{
    RenderCtx, TEMPLATE_SCROLL_ID, TemplateConfig, TemplateKind, TemplateMessage, ViewportReport,
};

/// Draws a template.
pub fn render<'a, M: Clone + 'a>(
    store: &'a EntryStore,
    state: &'a TemplateState,
    selection: &'a Selection,
    node: TemplateConfig<'a>,
    ctx: RenderCtx<'a>,
    map: &'a dyn Fn(TemplateMessage) -> M,
) -> Element<'a, M> {
    let row_height = u32::from(row_height_px(ctx.density)) as f32;
    let header = if node.kind.is_tiles() {
        None
    } else {
        Some(header(state, &ctx, map, row_height))
    };
    // The Summary_Strip sits above the entries and the header, outside the
    // scrollable body, so the band layout and the offset do not change.
    let strip = (!state.display().summary.is_empty())
        .then(|| summary_strip(&state.display().summary, &ctx));
    let body = body(store, state, selection, node, &ctx, map);
    let mut parts: Vec<Element<'a, M>> = Vec::new();
    let mut chrome = 0.0;
    if let Some(strip) = strip {
        parts.push(strip);
        chrome += row_height;
    }
    if let Some(header) = header {
        parts.push(header);
        chrome += row_height;
    }
    let inner = if parts.is_empty() {
        body
    } else {
        parts.push(body);
        column(parts).spacing(0).into()
    };

    Element::new(TemplateView::new(inner, state, ctx, map, chrome))
}

/// The Summary_Strip: one row of `<label> <value>` items (Requirement 25.3).
///
/// A pending value ends in `…` while a scrape still fills fields, and a strip
/// wider than the view is clipped on its last item.
fn summary_strip<'a, M: Clone + 'a>(
    values: &'a [view_model::template::SummaryValue],
    ctx: &RenderCtx<'a>,
) -> Element<'a, M> {
    let row_height = u32::from(row_height_px(ctx.density)) as f32;
    let items: Vec<Element<'a, M>> = values
        .iter()
        .map(|value| {
            let shown = if value.pending {
                format!("{}\u{2026}", value.text)
            } else {
                value.text.clone()
            };
            row![
                text(value.label.clone())
                    .size(px(ctx, TextSize::Sm))
                    .color(col(ctx, ColorToken::TextMuted))
                    .wrapping(iced::widget::text::Wrapping::None),
                text(shown)
                    .size(px(ctx, TextSize::Sm))
                    .color(col(ctx, ColorToken::Text))
                    .wrapping(iced::widget::text::Wrapping::None),
            ]
            .spacing(4)
            .into()
        })
        .collect();
    let surface = col(ctx, ColorToken::SurfaceAlt);
    container(
        row(items)
            .spacing(12)
            .align_y(Alignment::Center)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(row_height))
    .padding(Padding::from([0.0, 8.0]))
    .clip(true)
    .style(move |_| container::Style {
        background: Some(Background::Color(surface)),
        ..container::Style::default()
    })
    .into()
}

/// Side padding inside every cell, header cells included, so a column's
/// heading starts exactly where its values do.
const CELL_PAD: f32 = 10.0;
/// How wide the resize handle on a column divider is.
const COLUMN_HANDLE: f32 = 6.0;
/// Corner radius of a selected or hovered row.
const ROW_RADIUS: f32 = 6.0;

/// The column headings: quiet muted labels on the card, a hairline below,
/// and the sorted column in full text with its direction.
fn header<'a, M: Clone + 'a>(
    state: &'a TemplateState,
    ctx: &RenderCtx<'a>,
    map: &'a dyn Fn(TemplateMessage) -> M,
    row_height: f32,
) -> Element<'a, M> {
    let mut cells: Vec<Element<'a, M>> = Vec::new();
    let widths = state.column_widths(state.width());
    for (index, (column, width)) in state.display().columns.iter().zip(widths).enumerate() {
        if column.button.is_some() {
            // A Row_Button_Column's heading is blank and never sorts.
            cells.push(resizable_cell(
                container(Space::new())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding(Padding::from([3.0, 0.0]))
                    .into(),
                index,
                width,
                map,
            ));
            continue;
        }
        let label = column
            .label
            .clone()
            .unwrap_or_else(|| field_label(&column.field));
        let sorted = state.sort.by == column.field;
        let ink = if sorted {
            col(ctx, ColorToken::Text)
        } else {
            col(ctx, ColorToken::TextMuted)
        };
        let label: Element<'a, M> = text(label)
            .size(px(ctx, TextSize::Sm))
            .color(ink)
            .wrapping(iced::widget::text::Wrapping::None)
            .into();
        // The label lines up with the column's values; the sort arrow goes
        // on the side away from that edge, so it never pushes the label off.
        let arrow = sorted.then(|| {
            icon_svg(
                ctx,
                match state.sort.dir {
                    view_model::template::SortDir::Asc => IconName::ChevronUp,
                    view_model::template::SortDir::Desc => IconName::ChevronDown,
                },
                12.0,
                col(ctx, ColorToken::TextMuted),
            )
        });
        // The heading follows the plugin's alignment for the column, so a
        // centred column has a centred heading and Name stays left.
        let parts: Vec<Element<'a, M>> = match arrow {
            Some(arrow) => vec![label, arrow],
            None => vec![label],
        };
        let content = row(parts).spacing(4).align_y(Alignment::Center);
        let field = column.field.clone();
        let button = button(
            container(content)
                .align_x(alignment(column.align))
                .center_y(Length::Fill)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::from([0.0, CELL_PAD]))
        .style(crate::theme::toolbar_button(ctx.palette, false))
        .on_press((map)(TemplateMessage::HeaderClicked(field)));
        cells.push(resizable_cell(
            container(button)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(Padding::from([3.0, 0.0]))
                .into(),
            index,
            width,
            map,
        ));
    }
    // The pointer's x is relative to this row, so the divider drag can size
    // the column from the header's own origin.
    // The listener spans the whole view width, not just the columns, so a
    // drag can cross the table's edge (shrinking or growing the last column).
    let cells = mouse_area(
        container(
            row(cells)
                .height(Length::Fixed((row_height - 1.0).max(0.0)))
                .spacing(0),
        )
        .width(Length::Fill)
        .height(Length::Fixed((row_height - 1.0).max(0.0)))
        .align_x(Alignment::Start),
    )
    .on_move(move |point| (map)(TemplateMessage::ColumnResizeMoved(point.x)))
    .on_release((map)(TemplateMessage::ColumnResizeEnded));
    // The hairline is part of the header's fixed height, so the body below
    // still starts exactly one row down.
    column![
        cells,
        iced::widget::rule::horizontal(1.0).style(crate::theme::separator(ctx.palette)),
    ]
    .width(Length::Fill)
    .height(Length::Fixed(row_height))
    .into()
}

/// Wraps one header cell with its right-edge resize handle. The handle is an
/// overlay, so it never widens the column it resizes.
fn resizable_cell<'a, M: Clone + 'a>(
    cell: Element<'a, M>,
    index: usize,
    width: f32,
    map: &'a dyn Fn(TemplateMessage) -> M,
) -> Element<'a, M> {
    let handle = mouse_area(
        container(Space::new())
            .width(Length::Fixed(COLUMN_HANDLE))
            .height(Length::Fill),
    )
    .on_press((map)(TemplateMessage::ColumnResizeStarted(index)))
    .interaction(mouse::Interaction::ResizingHorizontally);
    let overlay = container(handle)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End);
    container(stack(vec![cell, overlay.into()]))
        .width(Length::Fixed(width))
        .height(Length::Fill)
        .into()
}

fn body<'a, M: Clone + 'a>(
    store: &'a EntryStore,
    state: &'a TemplateState,
    selection: &'a Selection,
    node: TemplateConfig<'a>,
    ctx: &RenderCtx<'a>,
    map: &'a dyn Fn(TemplateMessage) -> M,
) -> Element<'a, M> {
    let order = state.display();
    let layout = state.bands();
    let range = visible_range(state.scroll_request().1, state.viewport(), layout);
    let widths = state.column_widths(state.width());
    // Where a table row ends; a grid or cards has no row extent.
    let row_extent = if node.grid.is_some() || node.cards.is_some() {
        f32::INFINITY
    } else {
        widths.iter().sum()
    };
    let (top, bottom) = layout.spacers(range.clone());
    let mut children: Vec<Element<'a, M>> = vec![spacer(top)];
    for index in range {
        match layout.band(index) {
            Some(Band::Row { row }) => match order.rows.get(row) {
                Some(Row::Entry { id, depth, chevron }) => {
                    if let Some(entry) = store.get(id) {
                        children.push(entry_row(
                            entry,
                            *depth,
                            *chevron,
                            selection,
                            ctx,
                            order,
                            node.columns,
                            store,
                            map,
                            &widths,
                            node.kind == TemplateKind::Tree,
                        ));
                    }
                }
                Some(Row::Group { title, count }) => {
                    children.push(group_row(
                        title,
                        *count,
                        ctx,
                        node.kind == TemplateKind::Cards,
                    ));
                }
                None => {}
            },
            Some(Band::Header { row }) => {
                if let Some(Row::Group { title, count }) = order.rows.get(row) {
                    children.push(group_row(
                        title,
                        *count,
                        ctx,
                        node.kind == TemplateKind::Cards,
                    ));
                }
            }
            Some(Band::Tiles { first, len }) => {
                let mut tiles: Vec<Element<'a, M>> = Vec::new();
                for at in first..first + len {
                    let Some(entry) = order.entry_ids.get(at).and_then(|id| store.get(id)) else {
                        continue;
                    };
                    if let Some(cards) = node.cards {
                        tiles.push(crate::template::cards::card(
                            entry,
                            cards,
                            ctx,
                            selection.contains(&entry.id),
                            selection.focus() == Some(&entry.id),
                            store.is_cut(&entry.id),
                        ));
                    } else if let Some(grid) = node.grid {
                        tiles.push(grid_tile(entry, grid, selection, ctx, store));
                    }
                }
                if let Some((_, tile_height)) = state.tile_px() {
                    // No spacing: each tile cell is exactly `tile_width`
                    // wide, so the hit test's column maths matches what is
                    // drawn; the visible gap is inside each cell.
                    children.push(
                        row(tiles)
                            .spacing(0)
                            .width(Length::Fill)
                            .height(Length::Fixed(tile_height as f32))
                            .into(),
                    );
                }
            }
            None => {}
        }
    }
    children.push(spacer(bottom));

    let content = column(children).spacing(0).width(Length::Fill);
    let body = Element::new(BandBody::new(
        content.into(),
        order,
        layout,
        map,
        state.tile_px().map_or(1, |(width, _)| width),
        col(ctx, ColorToken::Accent),
        row_extent,
        col(ctx, ColorToken::SurfaceAlt),
    ));
    let epoch = state.scroll_request().0;
    scrollable(body)
        .id(iced::widget::Id::new(TEMPLATE_SCROLL_ID))
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::default(),
        ))
        // Reserve room for the scrollbar instead of floating it over the
        // table's last column.
        .spacing(2.0)
        .on_scroll(move |viewport: Viewport| {
            (map)(TemplateMessage::Viewport(ViewportReport {
                epoch,
                y: viewport.absolute_offset().y,
                width: viewport.bounds().width,
                height: viewport.bounds().height,
            }))
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

#[allow(clippy::too_many_arguments)]
fn entry_row<'a, M: Clone + 'a>(
    entry: &'a StoreEntry,
    depth: u8,
    chevron: Chevron,
    selection: &'a Selection,
    ctx: &RenderCtx<'a>,
    order: &'a DisplayOrder,
    originals: &'a [view_model::template::ColumnSpec],
    store: &'a EntryStore,
    map: &'a dyn Fn(TemplateMessage) -> M,
    widths: &[f32],
    tree: bool,
) -> Element<'a, M> {
    let selected = selection.contains(&entry.id);
    let focused = selection.focus() == Some(&entry.id);
    let cut = store.is_cut(&entry.id);
    // The name is the row's subject in full text; the other columns are
    // detail in the muted tone. A cut entry is muted throughout, and a
    // selected row uses the colour drawn on the selection.
    let (name_color, detail_color) = if cut {
        (
            col(ctx, ColorToken::TextMuted),
            col(ctx, ColorToken::TextMuted),
        )
    } else if selected {
        (
            col(ctx, ColorToken::OnSelection),
            col(ctx, ColorToken::OnSelection),
        )
    } else {
        (col(ctx, ColorToken::Text), col(ctx, ColorToken::TextMuted))
    };
    let mut cells: Vec<Element<'a, M>> = Vec::new();

    for (column, width) in order.columns.iter().zip(widths.iter().copied()) {
        if let Some(row_button) = &column.button {
            // The column's index in the Definition, not in the shown
            // columns: hidden columns are gone from the latter.
            let index = originals
                .iter()
                .position(|original| original == column)
                .unwrap_or(0);
            cells.push(
                container(row_button_view(
                    row_button, index, &entry.id, ctx, name_color, map,
                ))
                .width(Length::Fixed(width))
                .height(Length::Fill)
                .padding(Padding::from([0.0, CELL_PAD]))
                .align_x(alignment(column.align))
                .center_y(Length::Fill)
                .into(),
            );
            continue;
        }
        let drawn = crate::template::kind::cell(
            entry,
            column,
            view_model::format::FormatTime {
                zone: &ctx.zone,
                now_ms: ctx.now_ms,
            },
        );
        // A rule's tone colours the text, but a selected or cut row keeps its
        // own colour so the text stays readable.
        let color = if cut || selected {
            detail_color
        } else {
            drawn
                .tone
                .map_or(detail_color, |tone| tone_color(ctx.palette, tone))
        };
        let content = if column.field == FieldRef::Name {
            name_cell(entry, depth, chevron, ctx, name_color, selected, tree, map)
        } else {
            cell_view(drawn, ctx, color, cut || selected)
        };
        cells.push(
            container(content)
                .width(Length::Fixed(width))
                .height(Length::Fill)
                .padding(Padding::from([0.0, CELL_PAD]))
                .align_x(alignment(column.align))
                .center_y(Length::Fill)
                .clip(true)
                .into(),
        );
    }

    let row_height = u32::from(row_height_px(ctx.density)) as f32;
    // The row is as wide as its columns, so its highlight stops at the last
    // column and the rest of the line is empty space.
    container(row(cells).height(Length::Fixed(row_height)).spacing(0))
        .width(Length::Fixed(widths.iter().sum()))
        .height(Length::Fixed(row_height))
        .style(row_style(
            selected,
            focused,
            col(ctx, ColorToken::Selection),
            col(ctx, ColorToken::Accent),
        ))
        .into()
}

#[allow(clippy::too_many_arguments)]
fn name_cell<'a, M: Clone + 'a>(
    entry: &'a StoreEntry,
    depth: u8,
    chevron: Chevron,
    ctx: &RenderCtx<'a>,
    text_color: Color,
    selected: bool,
    tree: bool,
    map: &'a dyn Fn(TemplateMessage) -> M,
) -> Element<'a, M> {
    let mut parts: Vec<Element<'a, M>> = Vec::new();
    if depth > 1 {
        parts.push(
            Space::new()
                .width(Length::Fixed(f32::from(depth - 1) * 16.0))
                .into(),
        );
    }
    // The tree's chevron comes first, before the icon, as in Explorer; a
    // tree row without one keeps the column so names line up. A table has
    // no chevrons, so it keeps no column: its icons start at the cell's
    // padding, exactly under the heading.
    if chevron != Chevron::None {
        let id = entry.id.clone();
        let chevron_icon = if chevron == Chevron::Expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        parts.push(
            button(
                container(icon_svg(
                    ctx,
                    chevron_icon,
                    12.0,
                    col(ctx, ColorToken::TextMuted),
                ))
                .center(Length::Fill),
            )
            .padding(0)
            .width(Length::Fixed(16.0))
            .height(Length::Fixed(16.0))
            .style(crate::theme::toolbar_button(ctx.palette, false))
            .on_press((map)(TemplateMessage::ChevronToggled(id)))
            .into(),
        );
    } else if tree {
        parts.push(Space::new().width(Length::Fixed(16.0)).into());
    }
    let color = entry_icon_color(entry, ctx, selected);
    if let Some(icon) = entry.icon.as_ref() {
        parts.push(view_icon_svg(ctx, icon, 16.0, color));
    } else {
        let icon = icon_for(entry.kind, &entry.ext, chevron == Chevron::Expanded);
        parts.push(icon_element(icon, ctx, color));
    }
    parts.push(
        text(entry.name.clone())
            .size(px(ctx, TextSize::Md))
            .color(text_color)
            .wrapping(iced::widget::text::Wrapping::None)
            .into(),
    );
    row(parts)
        .spacing(6)
        .align_y(Alignment::Center)
        .height(Length::Fill)
        .into()
}

/// An entry's icon colour: folders in the accent so they stand out from
/// files, files in the muted tone, and the selection's own colour on a
/// selected row.
fn entry_icon_color(entry: &StoreEntry, ctx: &RenderCtx<'_>, selected: bool) -> Color {
    if selected {
        col(ctx, ColorToken::OnSelection)
    } else if entry.kind == engine_core::EntryKind::Directory {
        col(ctx, ColorToken::Accent)
    } else {
        col(ctx, ColorToken::TextMuted)
    }
}

/// The tooltip of a Row_Button_Column button: the application an Open_With
/// action names, or the fact that none is configured.
pub fn row_button_tip(
    action: &view_model::template::RowAction,
    roles: &dyn crate::template::RoleLookup,
) -> Option<String> {
    match action {
        view_model::template::RowAction::OpenWith(role) => Some(match roles.label(*role) {
            Some(display) => format!("Open in {display}"),
            None => format!("No {} configured", role.as_str()),
        }),
        _ => None,
    }
}

/// One Row_Button_Column button: a small button with the column's label whose
/// press names its column and row (Requirement 49.10).
fn row_button_view<'a, M: Clone + 'a>(
    row_button: &'a view_model::template::RowButton,
    column: usize,
    entry: &view_model::action::SessionId,
    ctx: &RenderCtx<'a>,
    text_color: Color,
    map: &'a dyn Fn(TemplateMessage) -> M,
) -> Element<'a, M> {
    let pressed = (map)(TemplateMessage::RowButton {
        column,
        entry: entry.clone(),
    });
    let widget = button(
        text(row_button.label.clone())
            .size(px(ctx, TextSize::Sm))
            .color(text_color),
    )
    .padding(Padding::from([2.0, 8.0]))
    .style(crate::theme::primitive_button(
        ctx.palette,
        view_model::node::ButtonStyle::Secondary,
    ))
    .on_press(pressed);
    match row_button_tip(&row_button.action, ctx.roles) {
        Some(tip) => iced::widget::tooltip(
            widget,
            text(tip).size(px(ctx, TextSize::Sm)),
            iced::widget::tooltip::Position::Bottom,
        )
        .gap(4)
        .padding(4)
        .style(crate::theme::tooltip(ctx.palette))
        .into(),
        None => widget.into(),
    }
}

/// Draws one formatted cell: text in the rule's tone, in a badge when the rule
/// asks for one (Requirement 21.3).
fn cell_view<'a, M: Clone + 'a>(
    drawn: crate::template::kind::Cell,
    ctx: &RenderCtx<'a>,
    text_color: Color,
    plain: bool,
) -> Element<'a, M> {
    let badge = drawn.badge && !plain;
    let tone = drawn.tone;
    let content: Element<'a, M> = match drawn.content {
        CellContent::Empty => return Space::new().into(),
        CellContent::Text(value) => text(value)
            .size(px(ctx, TextSize::Sm))
            .color(text_color)
            .wrapping(iced::widget::text::Wrapping::None)
            .into(),
        CellContent::Check => icon_svg(ctx, IconName::Check, 14.0, text_color),
        CellContent::Badges(items) => text(items.join(", "))
            .size(px(ctx, TextSize::Sm))
            .color(text_color)
            .wrapping(iced::widget::text::Wrapping::None)
            .into(),
    };
    if !badge {
        return content;
    }
    let tint = tone.map_or(text_color, |tone| tone_color(ctx.palette, tone));
    container(content)
        .padding(Padding::from([1.0, 6.0]))
        .style(move |_| container::Style {
            background: Some(Background::Color(Color { a: 0.14, ..tint })),
            border: Border {
                color: Color { a: 0.5, ..tint },
                width: 1.0,
                radius: 4.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// A group heading: its name and count, followed by a hairline that runs to
/// the edge, on the card itself rather than a band.
fn group_row<'a, M: Clone + 'a>(
    title: &str,
    count: u64,
    ctx: &RenderCtx<'a>,
    combined: bool,
) -> Element<'a, M> {
    let row_height = u32::from(row_height_px(ctx.density)) as f32;
    let digits = view_model::format::group_digits(count);
    let (heading, count_text): (String, Option<String>) = if combined {
        (format!("{title} ({digits})"), None)
    } else {
        (title.to_owned(), Some(digits))
    };
    let mut parts: Vec<Element<'a, M>> = vec![
        text(heading)
            .size(px(ctx, TextSize::Sm))
            .font(crate::frame::ui::BOLD)
            .color(col(ctx, ColorToken::Text))
            .wrapping(iced::widget::text::Wrapping::None)
            .into(),
    ];
    if let Some(count_text) = count_text {
        parts.push(
            text(count_text)
                .size(px(ctx, TextSize::Xs))
                .color(col(ctx, ColorToken::TextMuted))
                .into(),
        );
    }
    parts.push(
        container(iced::widget::rule::horizontal(1.0).style(crate::theme::separator(ctx.palette)))
            .width(Length::Fill)
            .center_y(Length::Fill)
            .into(),
    );
    container(row(parts).spacing(8).align_y(Alignment::Center))
        .width(Length::Fill)
        .height(Length::Fixed(row_height))
        .padding(Padding::from([0.0, CELL_PAD]))
        .center_y(Length::Fixed(row_height))
        .into()
}

/// Gap kept around each tile inside its cell, so selected tiles never touch.
const TILE_GAP: f32 = 3.0;

/// One tile: a large icon centred over the name, then the optional
/// subtitle and badges, all centred; a rounded fill when selected.
fn grid_tile<'a, M: Clone + 'a>(
    entry: &'a StoreEntry,
    grid: &'a view_model::template::GridSpec,
    selection: &'a Selection,
    ctx: &RenderCtx<'a>,
    store: &'a EntryStore,
) -> Element<'a, M> {
    let selected = selection.contains(&entry.id);
    let focused = selection.focus() == Some(&entry.id);
    let cut = store.is_cut(&entry.id);
    let text_color = if cut {
        col(ctx, ColorToken::TextMuted)
    } else if selected {
        col(ctx, ColorToken::OnSelection)
    } else {
        col(ctx, ColorToken::Text)
    };
    let muted = if selected {
        col(ctx, ColorToken::OnSelection)
    } else {
        col(ctx, ColorToken::TextMuted)
    };
    let (width, height) = tile_px(grid.tile, ctx.density);
    // The icon takes about a third of the tile's height.
    let icon_size = ((height as f32) * 0.36).clamp(28.0, 64.0).round();
    let icon = icon_for(entry.kind, &entry.ext, false);
    let title = match cell_text(entry, &grid.title, &ctx.zone) {
        CellContent::Empty | CellContent::Check => entry.name.clone(),
        CellContent::Text(value) => value,
        CellContent::Badges(items) => items.join(", "),
    };
    // An image entry shows its thumbnail, or the image icon in the same square
    // until the Shell has decoded it (Requirement 35.5). Every tile reserves
    // that square, so text and log tiles line up with image tiles instead of
    // sitting higher.
    let slot = crate::template::band::card_image_px(grid.tile) as f32;
    let color = entry_icon_color(entry, ctx, selected);
    let content: Element<'a, M> = if let Some(custom) = entry.icon.as_ref() {
        view_icon_svg(ctx, custom, icon_size, color)
    } else if matches!(icon.base, IconName::Image | IconName::Spreadsheet) {
        // Spreadsheets get the Shell's sheet preview in the same slot.
        crate::template::thumbs::image_slot(Some(&entry.id), icon.base, slot as u16, ctx, color)
    } else {
        icon_svg(ctx, icon.base, icon_size, color)
    };
    let picture: Element<'a, M> = container(content)
        .width(Length::Fill)
        .height(Length::Fixed(slot))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into();
    let mut parts: Vec<Element<'a, M>> = vec![
        picture,
        text(title)
            .size(px(ctx, TextSize::Sm))
            .color(text_color)
            .align_x(iced::alignment::Horizontal::Center)
            .width(Length::Fill)
            .into(),
    ];
    if let Some(subtitle) = grid.subtitle.as_ref()
        && let CellContent::Text(value) = cell_text(entry, subtitle, &ctx.zone)
    {
        parts.push(
            text(value)
                .size(px(ctx, TextSize::Xs))
                .color(muted)
                .align_x(iced::alignment::Horizontal::Center)
                .width(Length::Fill)
                .into(),
        );
    }
    if let Some(badges) = grid.badges.as_ref() {
        match cell_text(entry, badges, &ctx.zone) {
            CellContent::Badges(items) => {
                parts.push(
                    container(
                        row(items
                            .into_iter()
                            .map(|item| text(item).size(px(ctx, TextSize::Xs)).color(muted).into())
                            .collect::<Vec<Element<'a, M>>>())
                        .spacing(4),
                    )
                    .center_x(Length::Fill)
                    .into(),
                );
            }
            CellContent::Text(value) => parts.push(
                text(value)
                    .size(px(ctx, TextSize::Xs))
                    .color(muted)
                    .align_x(iced::alignment::Horizontal::Center)
                    .width(Length::Fill)
                    .into(),
            ),
            CellContent::Check | CellContent::Empty => {}
        }
    }
    // The outer cell is exactly the tile's width, so a tile's position
    // matches the grid hit test; the gap is inside it.
    container(
        container(
            column(parts)
                .spacing(6)
                .align_x(Alignment::Center)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::from([10.0, 6.0]))
        .clip(true)
        .style(row_style(
            selected,
            focused,
            col(ctx, ColorToken::Selection),
            col(ctx, ColorToken::Accent),
        )),
    )
    .width(Length::Fixed(width as f32))
    .height(Length::Fixed(height as f32))
    .padding(Padding::from(TILE_GAP))
    .into()
}

fn icon_element<'a, M: Clone + 'a>(
    icon: EntryIcon,
    ctx: &RenderCtx<'a>,
    color: Color,
) -> Element<'a, M> {
    // Always one 16 px box: a link's badge is drawn on the icon's corner, so
    // a link's name starts where every other name does.
    let base = icon_svg(ctx, icon.base, 16.0, color);
    if !icon.link_overlay {
        return base;
    }
    iced::widget::stack![
        base,
        container(icon_svg(ctx, IconName::Link, 8.0, color))
            .align_right(Length::Fixed(16.0))
            .align_bottom(Length::Fixed(16.0)),
    ]
    .width(Length::Fixed(16.0))
    .height(Length::Fixed(16.0))
    .into()
}

fn icon_svg<'a, M: Clone + 'a>(
    ctx: &RenderCtx<'a>,
    name: IconName,
    size: f32,
    color: Color,
) -> Element<'a, M> {
    svg(ctx.assets.icon_handle(name))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_, _| SvgStyle { color: Some(color) })
        .into()
}

fn view_icon_svg<'a, M: Clone + 'a>(
    ctx: &RenderCtx<'a>,
    icon: &view_model::icon::ViewIcon,
    size: f32,
    color: Color,
) -> Element<'a, M> {
    match icon {
        view_model::icon::ViewIcon::Host(name) => icon_svg(ctx, *name, size, color),
        view_model::icon::ViewIcon::Asset { bytes, .. } => {
            let widget = svg(iced::widget::svg::Handle::from_memory(bytes.to_vec()))
                .width(Length::Fixed(size))
                .height(Length::Fixed(size));
            // A colourful plugin icon keeps its own colours; a monochrome
            // one takes the tone like a host icon.
            if icon.tinted() {
                widget
                    .style(move |_, _| SvgStyle { color: Some(color) })
                    .into()
            } else {
                widget.into()
            }
        }
    }
}

/// A row's or tile's highlight: the selection as a rounded fill, and the
/// keyboard focus as a thin accent edge on the same rounded shape.
fn row_style<'a>(
    selected: bool,
    focused: bool,
    selection: Color,
    accent: Color,
) -> impl Fn(&iced::Theme) -> container::Style + 'a {
    move |_| {
        let mut edge = accent;
        edge.a = 0.6;
        container::Style {
            background: selected.then_some(Background::Color(selection)),
            border: Border {
                color: if focused { edge } else { Color::TRANSPARENT },
                width: if focused { 1.0 } else { 0.0 },
                radius: crate::theme::corner(ROW_RADIUS).into(),
            },
            ..container::Style::default()
        }
    }
}

fn spacer<'a, M: Clone + 'a>(height: u32) -> Element<'a, M> {
    Space::new()
        .width(Length::Fill)
        .height(Length::Fixed(height as f32))
        .into()
}

fn col(ctx: &RenderCtx<'_>, token: ColorToken) -> Color {
    crate::theme::color(ctx.palette.get(token))
}

fn px(ctx: &RenderCtx<'_>, size: TextSize) -> f32 {
    f32::from(text_px(size, ctx.scale))
}

fn alignment(align: view_model::template::ColumnAlign) -> Alignment {
    match align {
        view_model::template::ColumnAlign::Start => Alignment::Start,
        view_model::template::ColumnAlign::Center => Alignment::Center,
        view_model::template::ColumnAlign::End => Alignment::End,
    }
}

/// The palette colour of a rule's tone.
pub fn tone_color(palette: view_model::palette::Palette, tone: view_model::tokens::Tone) -> Color {
    crate::theme::color(palette.get(tone.color()))
}

pub(crate) fn field_label(field: &FieldRef) -> String {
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
        FieldRef::Computed(name) => name.as_str().to_owned(),
        FieldRef::Scraped(name) => name.as_str().to_owned(),
    }
}

fn mods_from(modifiers: keyboard::Modifiers) -> Mods {
    Mods {
        ctrl: modifiers.control(),
        alt: modifiers.alt(),
        shift: modifiers.shift(),
        logo: modifiers.logo(),
    }
}

#[derive(Debug, Default)]
struct ViewState {
    applied_epoch: Option<u64>,
    width: f32,
    height: f32,
    token: u64,
}

struct TemplateView<'a, M> {
    content: Element<'a, M>,
    state: &'a TemplateState,
    ctx: RenderCtx<'a>,
    map: &'a dyn Fn(TemplateMessage) -> M,
    header_height: f32,
}

impl<'a, M> TemplateView<'a, M> {
    fn new(
        content: Element<'a, M>,
        state: &'a TemplateState,
        ctx: RenderCtx<'a>,
        map: &'a dyn Fn(TemplateMessage) -> M,
        header_height: f32,
    ) -> Self {
        Self {
            content,
            state,
            ctx,
            map,
            header_height,
        }
    }
}

impl<M> Widget<M, iced::Theme, iced::Renderer> for TemplateView<'_, M> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<ViewState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(ViewState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        // A recreated template state starts with no viewport. The widget may
        // have kept its old size, so clear it and make the next redraw report
        // the real viewport; otherwise the body renders only the ten-row
        // fallback and looks half empty.
        let view = tree.state.downcast_mut::<ViewState>();
        if view.token != self.state.token() {
            view.token = self.state.token();
            view.width = 0.0;
            view.height = 0.0;
        }
        tree.diff_children(&[self.content.as_widget()]);
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    #[allow(clippy::collapsible_if)]
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let (epoch, offset) = self.state.scroll_request();
        let view = tree.state.downcast_mut::<ViewState>();
        if view.applied_epoch != Some(epoch) {
            view.applied_epoch = Some(epoch);
            let mut operation = iced::advanced::widget::operation::scrollable::scroll_to::<()>(
                iced::widget::Id::new(TEMPLATE_SCROLL_ID),
                scrollable::AbsoluteOffset {
                    x: None,
                    y: Some(offset),
                },
            );
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout,
                renderer,
                &mut operation,
            );
        }

        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        | Event::Touch(iced::touch::Event::FingerPressed { .. }) = event
            && cursor.position_over(layout.bounds()).is_some()
        {
            shell.publish((self.map)(TemplateMessage::PointerDown));
        }

        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) = event
            && let Some(position) = cursor.position_over(layout.bounds())
        {
            shell.publish((self.map)(TemplateMessage::ContextAt {
                x: position.x,
                y: position.y,
            }));
        }

        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );

        if let Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            modifiers,
            repeat,
            ..
        }) = event
        {
            if !shell.is_event_captured()
                && self.ctx.focus == FocusRegion::ViewArea
                && !self.ctx.captures_input
                && let Some(chord) = chord_from_iced(key, *modifiers)
                && crate::frame::keymap::lookup(chord).is_none()
            {
                let now = Instant::now();
                shell.publish((self.map)(TemplateMessage::Key {
                    chord,
                    repeat: *repeat,
                    now,
                }));
                if !modifiers.control() && !modifiers.alt() && !modifiers.logo() {
                    if let Some(character) = printable(key) {
                        shell.publish((self.map)(TemplateMessage::Char { c: character, now }));
                    }
                }
            }
        }

        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            let bounds = layout.bounds();
            let width = bounds.width;
            let height = (bounds.height - self.header_height).max(0.0);
            let view = tree.state.downcast_mut::<ViewState>();
            if (view.width - width).abs() > f32::EPSILON
                || (view.height - height).abs() > f32::EPSILON
            {
                view.width = width;
                view.height = height;
                shell.publish((self.map)(TemplateMessage::Viewport(ViewportReport {
                    epoch,
                    y: offset,
                    width,
                    height,
                })));
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

fn printable(key: &keyboard::Key) -> Option<char> {
    match key {
        keyboard::Key::Character(text) => text.chars().find(|character| !character.is_control()),
        keyboard::Key::Named(Named::Space) => Some(' '),
        _ => None,
    }
}

#[derive(Debug, Default)]
struct BodyState {
    mods: keyboard::Modifiers,
    previous_click: Option<mouse::Click>,
    drag: Option<Drag>,
    /// The highlight last drawn, so a repaint is asked for only when the
    /// pointer moves onto another row or tile.
    hovered: Option<Rectangle>,
}

/// A left-button press that may become a drag selection.
#[derive(Debug)]
struct Drag {
    /// Where the press landed, relative to the body.
    origin: iced::Point,
    /// Where the pointer is now, relative to the body.
    current: iced::Point,
    /// Whether the pointer has moved far enough to be a drag.
    active: bool,
    /// Whether Ctrl was held at the press.
    additive: bool,
    /// The entries last reported, so an unchanged rectangle sends nothing.
    last: Vec<view_model::action::SessionId>,
}

/// How far the pointer must move before a press becomes a drag selection, so
/// a slightly shaky click still reads as a click.
const DRAG_THRESHOLD: f32 = 4.0;

impl Drag {
    /// The rectangle between the press and the pointer, in body coordinates.
    fn rectangle(&self) -> Rectangle {
        let left = self.origin.x.min(self.current.x);
        let top = self.origin.y.min(self.current.y);
        Rectangle {
            x: left,
            y: top,
            width: (self.origin.x - self.current.x).abs(),
            height: (self.origin.y - self.current.y).abs(),
        }
    }
}

struct BandBody<'a, M> {
    content: Element<'a, M>,
    order: &'a DisplayOrder,
    layout: &'a BandLayout,
    map: &'a dyn Fn(TemplateMessage) -> M,
    tile_width: u32,
    accent: Color,
    /// Where a table row ends, in body coordinates; infinite in a grid.
    row_extent: f32,
    /// The fill under the hovered row or tile.
    hover: Color,
}

impl<'a, M> BandBody<'a, M> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        content: Element<'a, M>,
        order: &'a DisplayOrder,
        layout: &'a BandLayout,
        map: &'a dyn Fn(TemplateMessage) -> M,
        tile_width: u32,
        accent: Color,
        row_extent: f32,
        hover: Color,
    ) -> Self {
        Self {
            content,
            order,
            layout,
            map,
            tile_width,
            accent,
            row_extent,
            hover,
        }
    }
}

impl<M> BandBody<'_, M> {
    /// The bounds of the entry row or tile under the pointer, if any.
    ///
    /// Only entries highlight: a group heading or the space past the last
    /// column does not. A tile's highlight is inset by its gap, matching its
    /// selection fill.
    fn hovered(&self, layout: Layout<'_>, cursor: mouse::Cursor) -> Option<Rectangle> {
        let point = cursor.position()?;
        let local = cursor.position_in(layout.bounds())?;
        if !matches!(self.target(local), crate::template::RowHit::Entry(_)) {
            return None;
        }
        let line = layout
            .children()
            .find(|child| child.bounds().contains(point))?;
        if self.row_extent.is_finite() {
            return Some(line.bounds());
        }
        // A tile row: its one child is the row of tiles, whose children are
        // the tile cells.
        line.children()
            .flat_map(|tiles| tiles.children())
            .map(|tile| tile.bounds())
            .find(|bounds| bounds.contains(point))
            .map(|bounds| Rectangle {
                x: bounds.x + TILE_GAP,
                y: bounds.y + TILE_GAP,
                width: (bounds.width - 2.0 * TILE_GAP).max(0.0),
                height: (bounds.height - 2.0 * TILE_GAP).max(0.0),
            })
    }

    /// What a press at `position` (body coordinates) hits. Past the last
    /// column a table row is empty space, so the press clears the
    /// selection, starts a drag rectangle and opens the folder menu.
    fn target(&self, position: iced::Point) -> crate::template::RowHit {
        if position.x >= self.row_extent {
            return crate::template::RowHit::Void;
        }
        hit(
            self.layout,
            self.order,
            position.x,
            position.y,
            self.tile_width,
        )
    }
}

impl<M> Widget<M, iced::Theme, iced::Renderer> for BandBody<'_, M> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<BodyState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(BodyState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.content.as_widget()]);
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        // The hover highlight goes under the content, so text and icons sit
        // on top of it; a selected row's own fill covers it.
        if let Some(bounds) = self.hovered(layout, cursor) {
            use iced::advanced::Renderer as _;
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: Border {
                        radius: crate::theme::corner(ROW_RADIUS).into(),
                        ..Border::default()
                    },
                    ..renderer::Quad::default()
                },
                Background::Color(self.hover),
            );
        }
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        // The drag rectangle: a faint accent fill with a crisp accent edge,
        // drawn over the rows so the selected ones show through it.
        if let Some(drag) = &tree.state.downcast_ref::<BodyState>().drag
            && drag.active
        {
            use iced::advanced::Renderer as _;
            let origin = layout.bounds().position();
            let local = drag.rectangle();
            let bounds = Rectangle {
                x: origin.x + local.x,
                y: origin.y + local.y,
                ..local
            };
            let mut fill = self.accent;
            fill.a = 0.15;
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: Border {
                        color: self.accent,
                        width: 1.0,
                        radius: 2.0.into(),
                    },
                    ..renderer::Quad::default()
                },
                Background::Color(fill),
            );
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if let Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) = event {
            tree.state.downcast_mut::<BodyState>().mods = *modifiers;
        }
        // Iced repaints only on request, and the hover highlight is drawn by
        // this body, so it asks for one whenever the hovered entry changes.
        if let Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) = event {
            let now = self.hovered(layout, cursor);
            let body = tree.state.downcast_mut::<BodyState>();
            if body.hovered != now {
                body.hovered = now;
                shell.request_redraw();
            }
        }

        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );

        // A drag runs from the press until the release, wherever the pointer
        // goes; the scrollable hands the body a levitating cursor once the
        // pointer leaves it, so `land` reads its position anyway.
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let origin = layout.bounds().position();
                let body = tree.state.downcast_mut::<BodyState>();
                if let Some(drag) = body.drag.as_mut()
                    && let Some(point) = cursor.land().position()
                {
                    drag.current = iced::Point::new(point.x - origin.x, point.y - origin.y);
                    if !drag.active && drag.origin.distance(drag.current) >= DRAG_THRESHOLD {
                        drag.active = true;
                    }
                    if drag.active {
                        let area = drag.rectangle();
                        let ids = crate::template::band::entries_in(
                            self.layout,
                            self.order,
                            (area.x, area.y),
                            (area.x + area.width, area.y + area.height),
                            self.tile_width,
                            self.row_extent,
                        );
                        if ids != drag.last {
                            drag.last.clone_from(&ids);
                            shell.publish((self.map)(TemplateMessage::Marquee {
                                ids,
                                additive: drag.additive,
                            }));
                        }
                        shell.request_redraw();
                        shell.capture_event();
                        return;
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)) => {
                if let Some(position) = cursor.position_in(layout.bounds()) {
                    let row = self.target(position);
                    shell.publish((self.map)(TemplateMessage::MiddlePress(row)));
                    shell.capture_event();
                    return;
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                if let Some(position) = cursor.position_in(layout.bounds()) {
                    // Past the last column is empty space: the folder menu.
                    let row = self.target(position);
                    shell.publish((self.map)(TemplateMessage::ContextPress(row)));
                    shell.capture_event();
                    return;
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let body = tree.state.downcast_mut::<BodyState>();
                if let Some(drag) = body.drag.take()
                    && drag.active
                {
                    shell.publish((self.map)(TemplateMessage::MarqueeEnded));
                    shell.request_redraw();
                }
            }
            _ => {}
        }

        if shell.is_event_captured() {
            return;
        }

        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        | Event::Touch(iced::touch::Event::FingerPressed { .. }) = event
            && let Some(position) = cursor.position_in(layout.bounds())
        {
            let body = tree.state.downcast_mut::<BodyState>();
            let click = mouse::Click::new(position, mouse::Button::Left, body.previous_click);
            body.previous_click = Some(click);
            let row = self.target(position);
            let body = tree.state.downcast_mut::<BodyState>();
            body.drag = Some(Drag {
                origin: position,
                current: position,
                active: false,
                additive: body.mods.control(),
                last: Vec::new(),
            });
            shell.publish((self.map)(TemplateMessage::Press {
                row,
                mods: mods_from(body.mods),
                double: click.kind() == mouse::click::Kind::Double,
            }));
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use view_model::tokens::contrast_ratio;

    #[test]
    fn a_cut_entry_on_a_selected_row_meets_the_contrast_target() {
        let assets = crate::assets::Assets::load().expect("assets load");
        for palette in [assets.light, assets.dark] {
            let ratio = contrast_ratio(
                palette.get(ColorToken::TextMuted),
                palette.get(ColorToken::Selection),
            );
            assert!(
                ratio >= 4.5,
                "text_muted on selection is {ratio:.2}:1, below 4.5:1"
            );
        }
    }
}
