//! Pure geometry for page keys, grids, keyboard moves and tree parents.

use crate::template::TemplateKind;
use crate::template::band::{Band, BandLayout};
use crate::template::display::{DisplayOrder, Row};

/// The page count: whole Rows or Tile_Rows that fit in the viewport, at least one.
pub fn page_count(viewport: f32, band_height: u32) -> usize {
    let height = band_height.max(1) as f32;
    let viewport = if viewport.is_finite() {
        viewport.max(0.0)
    } else {
        0.0
    };
    ((viewport / height).floor() as usize).max(1)
}

/// The number of tiles in a Tile_Row, at least one.
pub fn grid_columns(width: f32, tile_width: u32) -> usize {
    let tile_width = tile_width.max(1) as f32;
    let width = if width.is_finite() {
        width.max(0.0)
    } else {
        0.0
    };
    ((width / tile_width).floor() as usize).max(1)
}

/// A keyboard movement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    /// Previous row or tile row.
    Up,
    /// Next row or tile row.
    Down,
    /// Previous entry in a grid.
    Left,
    /// Next entry in a grid.
    Right,
    /// First entry.
    Home,
    /// Last entry.
    End,
    /// Back by one page.
    PageUp,
    /// Forward by one page.
    PageDown,
}

/// The target Entry_Row of a keyboard move.
pub fn move_target(
    layout: &BandLayout,
    kind: TemplateKind,
    entry_count: usize,
    focus: Option<usize>,
    movement: Move,
    page: usize,
) -> Option<usize> {
    if entry_count == 0 {
        return None;
    }
    let last = entry_count - 1;

    let Some(focus) = focus else {
        return Some(if movement == Move::End { last } else { 0 });
    };
    let focus = focus.min(last);
    let page = page.max(1);

    match kind {
        TemplateKind::Table | TemplateKind::Tree => match movement {
            Move::Up => Some(focus.saturating_sub(1)),
            Move::Down => Some((focus + 1).min(last)),
            Move::Home => Some(0),
            Move::End => Some(last),
            Move::PageUp => Some(focus.saturating_sub(page)),
            Move::PageDown => Some((focus + page).min(last)),
            Move::Left | Move::Right => None,
        },
        TemplateKind::Grid | TemplateKind::Cards => {
            let tile_rows = tile_rows(layout);
            if tile_rows.is_empty() {
                return Some(focus);
            }
            let Some(current_row) = tile_rows
                .iter()
                .position(|(first, len)| *first <= focus && focus < first + len)
            else {
                return Some(focus);
            };
            let (first, _len) = tile_rows[current_row];
            let column = focus - first;

            match movement {
                Move::Left => Some(focus.saturating_sub(1)),
                Move::Right => Some((focus + 1).min(last)),
                Move::Home => Some(0),
                Move::End => Some(last),
                Move::Up | Move::Down | Move::PageUp | Move::PageDown => {
                    let target_row = match movement {
                        Move::Up => current_row.saturating_sub(1),
                        Move::Down => (current_row + 1).min(tile_rows.len() - 1),
                        Move::PageUp => current_row.saturating_sub(page),
                        Move::PageDown => (current_row + page).min(tile_rows.len() - 1),
                        _ => unreachable!("only vertical moves reach this branch"),
                    };

                    if target_row == current_row {
                        return Some(focus);
                    }
                    let (target_first, target_len) = tile_rows[target_row];
                    Some(target_first + column.min(target_len.saturating_sub(1)))
                }
            }
        }
    }
}

fn tile_rows(layout: &BandLayout) -> Vec<(usize, usize)> {
    (0..layout.len())
        .filter_map(|index| match layout.band(index) {
            Some(Band::Tiles { first, len }) => Some((first, len)),
            _ => None,
        })
        .collect()
}

/// The parent folder's entry index of a tree Row at Depth 2 or deeper.
pub fn parent_of(order: &DisplayOrder, entry_index: usize) -> Option<usize> {
    let mut cursor = 0;
    let mut last_at_depth = Vec::<Option<usize>>::new();

    for row in &order.rows {
        let Row::Entry { depth, .. } = row else {
            continue;
        };
        let depth = *depth as usize;
        if cursor == entry_index {
            if depth < 2 {
                return None;
            }
            return last_at_depth.get(depth - 1).copied().flatten();
        }

        if last_at_depth.len() <= depth {
            last_at_depth.resize(depth + 1, None);
        }
        last_at_depth[depth] = Some(cursor);
        cursor += 1;
    }

    None
}

/// Pixels one unit of column weight is worth at full size. With the default
/// weights (name 3, other fields 1) a table is 720 px wide.
pub const COLUMN_UNIT_PX: f32 = 120.0;

/// The pixel width of each table or tree column.
///
/// A column is `weight * COLUMN_UNIT_PX` wide, so the columns stop where
/// their content ends and the rest of a wide view stays empty, as in
/// Explorer's details view. When the view is narrower than that, every
/// column shrinks by the same factor, so the weights stay relative and the
/// table still fits.
pub fn column_widths(weights: &[u16], available: f32) -> Vec<f32> {
    let natural: f32 = weights
        .iter()
        .map(|weight| f32::from(*weight) * COLUMN_UNIT_PX)
        .sum();
    let scale = if available.is_finite() && available > 0.0 && available < natural {
        available / natural
    } else {
        1.0
    };
    weights
        .iter()
        .map(|weight| (f32::from(*weight) * COLUMN_UNIT_PX * scale).floor())
        .collect()
}
#[cfg(test)]
mod tests {
    #[test]
    fn columns_keep_their_width_in_a_wide_view_and_shrink_in_a_narrow_one() {
        assert_eq!(column_widths(&[3, 1, 1], 2000.0), vec![360.0, 120.0, 120.0]);
        assert_eq!(column_widths(&[3, 1, 1], 300.0), vec![180.0, 60.0, 60.0]);
        // An unknown width (before the first viewport report) keeps full size.
        assert_eq!(column_widths(&[3, 1], 0.0), vec![360.0, 120.0]);
        assert_eq!(column_widths(&[3, 1], f32::NAN), vec![360.0, 120.0]);
    }
    use super::*;
    use crate::template::band::BandLayout;
    use crate::template::display::{Chevron, DisplayOrder};
    use view_model::action::SessionId;

    fn grid_order() -> DisplayOrder {
        let ids: Vec<SessionId> = (0..5)
            .map(|index| SessionId::new(index.to_string()))
            .collect();
        DisplayOrder {
            rows: ids
                .iter()
                .map(|id| Row::Entry {
                    id: id.clone(),
                    depth: 1,
                    chevron: Chevron::None,
                })
                .collect(),
            entry_ids: ids,
            columns: Vec::new(),
            computed: std::collections::HashMap::new(),
            summary: Vec::new(),
            notes: Vec::new(),
        }
    }

    #[test]
    fn page_and_columns_are_at_least_one() {
        assert_eq!(page_count(0.0, 24), 1);
        assert_eq!(page_count(120.0, 24), 5);
        assert_eq!(page_count(f32::NAN, 24), 1);
        assert_eq!(grid_columns(0.0, 120), 1);
        assert_eq!(grid_columns(500.0, 120), 4);
    }

    #[test]
    fn grid_moves_keep_the_column_and_clamp_at_edges() {
        let order = grid_order();
        let layout = BandLayout::grid(&order, 2, 24, 100);
        assert_eq!(
            move_target(&layout, TemplateKind::Grid, 5, Some(0), Move::Down, 1),
            Some(2)
        );
        assert_eq!(
            move_target(&layout, TemplateKind::Grid, 5, Some(1), Move::Down, 1),
            Some(3)
        );
        assert_eq!(
            move_target(&layout, TemplateKind::Grid, 5, Some(4), Move::Down, 1),
            Some(4)
        );
        assert_eq!(
            move_target(&layout, TemplateKind::Grid, 5, Some(0), Move::Up, 1),
            Some(0)
        );
        assert_eq!(
            move_target(&layout, TemplateKind::Grid, 5, Some(2), Move::Left, 1),
            Some(1)
        );
    }

    #[test]
    fn table_moves_clamp_and_page() {
        let order = DisplayOrder::default();
        let layout = BandLayout::rows(&order, 24);
        assert_eq!(
            move_target(&layout, TemplateKind::Table, 5, None, Move::End, 1),
            Some(4)
        );
        assert_eq!(
            move_target(&layout, TemplateKind::Table, 5, None, Move::Up, 1),
            Some(0)
        );
        assert_eq!(
            move_target(&layout, TemplateKind::Table, 5, Some(3), Move::PageUp, 2),
            Some(1)
        );
        assert_eq!(
            move_target(&layout, TemplateKind::Table, 5, Some(3), Move::PageDown, 2),
            Some(4)
        );
    }

    #[test]
    fn parent_of_finds_the_nearest_parent() {
        let order = DisplayOrder {
            rows: vec![
                Row::Entry {
                    id: SessionId::new("a"),
                    depth: 1,
                    chevron: Chevron::Expanded,
                },
                Row::Entry {
                    id: SessionId::new("b"),
                    depth: 2,
                    chevron: Chevron::Expanded,
                },
                Row::Entry {
                    id: SessionId::new("c"),
                    depth: 3,
                    chevron: Chevron::None,
                },
            ],
            entry_ids: vec![
                SessionId::new("a"),
                SessionId::new("b"),
                SessionId::new("c"),
            ],
            columns: Vec::new(),
            computed: std::collections::HashMap::new(),
            summary: Vec::new(),
            notes: Vec::new(),
        };
        assert_eq!(parent_of(&order, 2), Some(1));
        assert_eq!(parent_of(&order, 1), Some(0));
        assert_eq!(parent_of(&order, 0), None);
    }
}
