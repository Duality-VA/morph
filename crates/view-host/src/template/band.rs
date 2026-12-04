//! Band layout, the Visible_Range and the Band hit test (`view.md` §6.1, D3).

use std::ops::Range;

use view_model::template::TileSize;
use view_model::tokens::{Density, Space, space_px};

use view_model::action::SessionId;

use crate::template::display::{DisplayOrder, Row};

/// One unit a template virtualises and hit-tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Band {
    /// A table or tree Row.
    Row {
        /// Index into [`DisplayOrder::rows`].
        row: usize,
    },
    /// A grid Group_Header.
    Header {
        /// Index into [`DisplayOrder::rows`].
        row: usize,
    },
    /// A grid Tile_Row holding entries `first..first + len` of `entry_ids`.
    Tiles {
        /// The first entry index.
        first: usize,
        /// The number of entries.
        len: usize,
    },
}

/// The Band sequence with prefix offsets in whole logical pixels.
#[derive(Debug, Clone, Default)]
pub struct BandLayout {
    bands: Vec<Band>,
    tops: Vec<u32>,
    entry_band: Vec<u32>,
    min_height: u32,
}

impl BandLayout {
    /// A table or tree layout: one Band per Display_Order Row.
    pub fn rows(order: &DisplayOrder, row_height: u32) -> Self {
        let row_height = row_height.max(1);
        let mut bands = Vec::with_capacity(order.rows.len());
        let mut entry_band = vec![u32::MAX; order.entry_ids.len()];
        let mut entry_index = 0;

        for (row, value) in order.rows.iter().enumerate() {
            bands.push(Band::Row { row });
            if matches!(value, Row::Entry { .. }) {
                if let Some(slot) = entry_band.get_mut(entry_index) {
                    *slot = row as u32;
                }
                entry_index += 1;
            }
        }

        let mut layout = Self::from_bands(bands, row_height);
        layout.entry_band = entry_band;
        layout
    }

    /// A grid layout: Group_Header Bands and Tile_Row Bands.
    pub fn grid(order: &DisplayOrder, columns: usize, row_height: u32, tile_height: u32) -> Self {
        let row_height = row_height.max(1);
        let tile_height = tile_height.max(1);
        let columns = columns.max(1);
        let mut bands = Vec::new();
        let mut heights = Vec::new();
        let mut entry_band = vec![u32::MAX; order.entry_ids.len()];
        let mut entry_index = 0;
        let mut current: Option<(usize, usize)> = None;

        let flush = |bands: &mut Vec<Band>,
                     heights: &mut Vec<u32>,
                     current: &mut Option<(usize, usize)>,
                     entry_band: &mut [u32]| {
            if let Some((first, len)) = current.take() {
                let band = bands.len();
                for at in first..first + len {
                    if let Some(slot) = entry_band.get_mut(at) {
                        *slot = band as u32;
                    }
                }
                bands.push(Band::Tiles { first, len });
                heights.push(tile_height);
            }
        };

        for (row, value) in order.rows.iter().enumerate() {
            match value {
                Row::Group { .. } => {
                    flush(&mut bands, &mut heights, &mut current, &mut entry_band);
                    bands.push(Band::Header { row });
                    heights.push(row_height);
                }
                Row::Entry { .. } => {
                    let (first, len) = *current.get_or_insert((entry_index, 0));
                    current = Some((first, len + 1));
                    entry_index += 1;
                    if current.is_some_and(|(_, len)| len >= columns) {
                        flush(&mut bands, &mut heights, &mut current, &mut entry_band);
                    }
                }
            }
        }
        flush(&mut bands, &mut heights, &mut current, &mut entry_band);

        let mut layout = Self::from_heights(bands, heights);
        layout.entry_band = entry_band;
        layout
    }

    fn from_bands(bands: Vec<Band>, height: u32) -> Self {
        let heights = vec![height.max(1); bands.len()];
        Self::from_heights(bands, heights)
    }

    fn from_heights(bands: Vec<Band>, heights: Vec<u32>) -> Self {
        let mut tops = Vec::with_capacity(bands.len() + 1);
        tops.push(0u32);
        let mut min_height = u32::MAX;
        for height in &heights {
            let height = (*height).max(1);
            min_height = min_height.min(height);
            let next = tops.last().copied().unwrap_or(0u32).saturating_add(height);
            tops.push(next);
        }
        Self {
            bands,
            tops,
            entry_band: Vec::new(),
            min_height: if min_height == u32::MAX {
                1
            } else {
                min_height
            },
        }
    }

    /// The number of Bands.
    pub fn len(&self) -> usize {
        self.bands.len()
    }

    /// Whether there are no Bands.
    pub fn is_empty(&self) -> bool {
        self.bands.is_empty()
    }

    /// One Band.
    pub fn band(&self, index: usize) -> Option<Band> {
        self.bands.get(index).copied()
    }

    /// A Band's top offset.
    pub fn top(&self, index: usize) -> Option<u32> {
        self.tops.get(index).copied()
    }

    /// A Band's height.
    pub fn height(&self, index: usize) -> Option<u32> {
        match (self.tops.get(index), self.tops.get(index + 1)) {
            (Some(top), Some(bottom)) => Some(bottom - top),
            _ => None,
        }
    }

    /// The content height.
    pub fn content_height(&self) -> u32 {
        self.tops.last().copied().unwrap_or(0)
    }

    /// The Band showing an entry.
    pub fn band_of_entry(&self, entry_index: usize) -> Option<usize> {
        self.entry_band
            .get(entry_index)
            .copied()
            .filter(|band| *band != u32::MAX)
            .map(|band| band as usize)
    }

    /// The Band whose half-open span holds a content offset.
    pub fn band_at(&self, y: f32) -> Option<usize> {
        let content = self.content_height();
        if !y.is_finite() || y < 0.0 || f64::from(y) >= f64::from(content) {
            return None;
        }
        let y = f64::from(y);
        let index = self.tops[1..].partition_point(|bottom| f64::from(*bottom) <= y);
        (index < self.bands.len()).then_some(index)
    }

    /// The spacer heights above and below a built range.
    pub fn spacers(&self, range: Range<usize>) -> (u32, u32) {
        let top = self
            .top(range.start)
            .unwrap_or_else(|| self.content_height());
        let bottom = self.top(range.end).unwrap_or_else(|| self.content_height());
        (top, self.content_height().saturating_sub(bottom))
    }

    /// The smallest Band height, used by the 11.7 bound.
    pub fn min_height(&self) -> u32 {
        self.min_height
    }
}

/// The Bands to build for a scroll offset and viewport height.
///
/// Total: clamps non-finite or negative offsets and viewports, and treats a negative
/// or non-finite viewport as zero.
pub fn visible_range(offset: f32, viewport: f32, layout: &BandLayout) -> Range<usize> {
    let count = layout.len();
    if count == 0 {
        return 0..0;
    }

    let content = f64::from(layout.content_height());
    let viewport = if viewport.is_finite() {
        f64::from(viewport.max(0.0))
    } else {
        0.0
    };
    let offset = if offset.is_finite() {
        f64::from(offset).clamp(0.0, (content - viewport).max(0.0))
    } else {
        0.0
    };

    let start = layout.tops[1..].partition_point(|bottom| f64::from(*bottom) <= offset);
    let end = layout.tops[..count].partition_point(|top| f64::from(*top) < offset + viewport);

    start.saturating_sub(OVERSCAN)..(end + OVERSCAN).min(count)
}

/// The overscan above and below the viewport.
pub const OVERSCAN: usize = 10;

/// What a press at a content-space point hits.
pub fn hit(
    layout: &BandLayout,
    order: &DisplayOrder,
    x: f32,
    y: f32,
    tile_width: u32,
) -> crate::template::RowHit {
    let Some(index) = layout.band_at(y) else {
        return crate::template::RowHit::Void;
    };
    match layout.band(index) {
        Some(Band::Row { row }) => match order.rows.get(row) {
            Some(Row::Group { .. }) => crate::template::RowHit::GroupHeader,
            Some(Row::Entry { id, .. }) => crate::template::RowHit::Entry(id.clone()),
            None => crate::template::RowHit::Void,
        },
        Some(Band::Header { .. }) => crate::template::RowHit::GroupHeader,
        Some(Band::Tiles { first, len }) => {
            if !x.is_finite() || x < 0.0 || tile_width == 0 {
                return crate::template::RowHit::Void;
            }
            let column = (x / tile_width as f32).floor() as usize;
            if column >= len {
                return crate::template::RowHit::Void;
            }
            match order.entry_ids.get(first + column) {
                Some(id) => crate::template::RowHit::Entry(id.clone()),
                None => crate::template::RowHit::Void,
            }
        }
        None => crate::template::RowHit::Void,
    }
}

/// The entries a drag rectangle touches, in Display_Order.
///
/// `top..bottom` and `left..right` are in the body's content coordinates,
/// the same space [`hit`] uses. A table or tree row spans the full width, so
/// only its vertical extent and `row_extent`, where its last column ends,
/// matter; a tile counts when its column overlaps
/// the rectangle horizontally. Group_Headers are never selected.
pub fn entries_in(
    layout: &BandLayout,
    order: &DisplayOrder,
    (left, top): (f32, f32),
    (right, bottom): (f32, f32),
    tile_width: u32,
    row_extent: f32,
) -> Vec<SessionId> {
    let mut ids = Vec::new();
    if !(top.is_finite() && bottom.is_finite() && left.is_finite() && right.is_finite()) {
        return ids;
    }
    let top = top.max(0.0);
    for index in 0..layout.len() {
        let (Some(band_top), Some(height)) = (layout.top(index), layout.height(index)) else {
            continue;
        };
        let band_top = band_top as f32;
        let band_bottom = band_top + height as f32;
        if band_bottom <= top {
            continue;
        }
        if band_top >= bottom {
            break;
        }
        match layout.band(index) {
            // A row counts only when the rectangle reaches its columns.
            Some(Band::Row { row }) if left < row_extent => {
                if let Some(Row::Entry { id, .. }) = order.rows.get(row) {
                    ids.push(id.clone());
                }
            }
            Some(Band::Tiles { first, len }) if tile_width > 0 => {
                let width = tile_width as f32;
                for column in 0..len {
                    let tile_left = column as f32 * width;
                    if tile_left < right
                        && tile_left + width > left
                        && let Some(id) = order.entry_ids.get(first + column)
                    {
                        ids.push(id.clone());
                    }
                }
            }
            _ => {}
        }
    }
    ids
}

/// The new offset that shows a Band completely by the smallest move.
pub fn scroll_into_view(
    layout: &BandLayout,
    index: usize,
    offset: f32,
    viewport: f32,
) -> Option<f32> {
    let top = layout.top(index)?;
    let bottom = layout.top(index + 1)?;
    let offset = if offset.is_finite() {
        offset.max(0.0)
    } else {
        0.0
    };
    let viewport = if viewport.is_finite() {
        viewport.max(0.0)
    } else {
        0.0
    };

    let top = top as f32;
    let bottom = bottom as f32;
    if top < offset || (bottom - top) > viewport {
        return (top != offset).then_some(top);
    }
    if bottom > offset + viewport {
        return Some(bottom - viewport);
    }
    None
}

/// Tile width and height for a tile size and density.
pub fn tile_px(size: TileSize, density: Density) -> (u32, u32) {
    let compact = density == Density::Compact;
    match size {
        TileSize::Sm if compact => (112, 88),
        TileSize::Sm => (120, 104),
        TileSize::Md if compact => (152, 120),
        TileSize::Md => (160, 140),
        TileSize::Lg if compact => (208, 168),
        TileSize::Lg => (220, 192),
        TileSize::Xl if compact => (280, 224),
        TileSize::Xl => (300, 248),
    }
}

/// The lines a card draws below its image slot (Requirement 24.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardLines {
    /// Whether the card has an image slot.
    pub image: bool,
    /// Whether the card has a subtitle line.
    pub subtitle: bool,
    /// How many card field lines it has, at most 6.
    pub fields: u8,
}

/// The image slot's height for a tile size.
pub const fn card_image_px(size: TileSize) -> u32 {
    match size {
        TileSize::Sm => 64,
        TileSize::Md => 96,
        TileSize::Lg => 128,
        TileSize::Xl => 192,
    }
}

/// The height of one subtitle or field line.
pub const fn card_line_px(density: Density) -> u32 {
    match density {
        Density::Compact => 16,
        Density::Comfortable => 18,
    }
}

/// The height of the title line.
pub const CARD_TITLE_PX: u32 = 20;

/// The padding on each side of a card.
pub const CARD_PADDING_PX: u32 = 8;

/// Card width and height for a tile size, a density and the card's content.
///
/// Every card of one template has this size, so the grid's band layout
/// virtualises cards unchanged.
pub fn card_px(
    size: TileSize,
    density: Density,
    lines: CardLines,
    gap: Option<Space>,
) -> (u32, u32) {
    let compact = density == Density::Compact;
    let width = match size {
        TileSize::Sm if compact => 184,
        TileSize::Sm => 200,
        TileSize::Md if compact => 240,
        TileSize::Md => 260,
        TileSize::Lg if compact => 296,
        TileSize::Lg => 320,
        TileSize::Xl if compact => 400,
        TileSize::Xl => 440,
    };
    let line = card_line_px(density);
    let mut height = 2 * CARD_PADDING_PX + 8 + CARD_TITLE_PX;
    if lines.image {
        height += card_image_px(size);
    }
    if let Some(gap) = gap {
        height += u32::from(space_px(gap));
    }
    if lines.subtitle {
        height += line;
    }
    height += line * u32::from(lines.fields);
    (width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::display::{Chevron, DisplayOrder};
    use crate::template::store::FixtureStore;
    use proptest::prelude::*;
    use view_model::action::SessionId;

    fn order(rows: Vec<Row>, entry_ids: Vec<SessionId>) -> DisplayOrder {
        DisplayOrder {
            rows,
            entry_ids,
            columns: Vec::new(),
            computed: std::collections::HashMap::new(),
            summary: Vec::new(),
            notes: Vec::new(),
        }
    }

    #[test]
    fn card_sizes_follow_the_design_table() {
        let bare = CardLines {
            image: false,
            subtitle: false,
            fields: 0,
        };
        for (size, comfortable, compact) in [
            (TileSize::Sm, 200, 184),
            (TileSize::Md, 260, 240),
            (TileSize::Lg, 320, 296),
            (TileSize::Xl, 440, 400),
        ] {
            assert_eq!(card_px(size, Density::Comfortable, bare, None).0, comfortable);
            assert_eq!(card_px(size, Density::Compact, bare, None).0, compact);
        }
        // 2 x 8 padding + 8 gap + 20 title.
        assert_eq!(card_px(TileSize::Md, Density::Comfortable, bare, None).1, 44);
        let full = CardLines {
            image: true,
            subtitle: true,
            fields: 3,
        };
        assert_eq!(
            card_px(TileSize::Md, Density::Comfortable, full, None).1,
            44 + 96 + 18 + 3 * 18
        );
        assert_eq!(
            card_px(TileSize::Lg, Density::Compact, full, None).1,
            44 + 128 + 16 + 3 * 16
        );
    }

    #[test]
    fn rows_and_spacers_are_uniform() {
        let order = order(
            vec![
                Row::Entry {
                    id: SessionId::new("a"),
                    depth: 1,
                    chevron: Chevron::None,
                },
                Row::Entry {
                    id: SessionId::new("b"),
                    depth: 1,
                    chevron: Chevron::None,
                },
            ],
            vec![SessionId::new("a"), SessionId::new("b")],
        );
        let layout = BandLayout::rows(&order, 32);

        assert_eq!(layout.len(), 2);
        assert_eq!(layout.content_height(), 64);
        assert_eq!(layout.spacers(1..1), (32, 32));
        assert_eq!(visible_range(0.0, 20.0, &layout), 0..2);
        assert_eq!(layout.band_at(0.0), Some(0));
        assert_eq!(layout.band_at(31.0), Some(0));
        assert_eq!(layout.band_at(32.0), Some(1));
        assert_eq!(layout.band_at(64.0), None);
    }

    #[test]
    fn grid_headers_and_tiles_are_mixed_bands() {
        let order = order(
            vec![
                Row::Group {
                    title: "one".to_owned(),
                    count: 3,
                },
                Row::Entry {
                    id: SessionId::new("a"),
                    depth: 1,
                    chevron: Chevron::None,
                },
                Row::Entry {
                    id: SessionId::new("b"),
                    depth: 1,
                    chevron: Chevron::None,
                },
                Row::Entry {
                    id: SessionId::new("c"),
                    depth: 1,
                    chevron: Chevron::None,
                },
            ],
            vec![
                SessionId::new("a"),
                SessionId::new("b"),
                SessionId::new("c"),
            ],
        );
        let layout = BandLayout::grid(&order, 2, 24, 120);

        assert_eq!(layout.len(), 3);
        assert_eq!(layout.content_height(), 264);
        assert!(matches!(layout.band(0), Some(Band::Header { .. })));
        assert!(matches!(
            layout.band(1),
            Some(Band::Tiles { first: 0, len: 2 })
        ));
        assert!(matches!(
            layout.band(2),
            Some(Band::Tiles { first: 2, len: 1 })
        ));
        assert_eq!(layout.band_of_entry(2), Some(2));
    }

    #[test]
    fn visible_range_is_total() {
        let layout = BandLayout::rows(
            &order(
                (0..20)
                    .map(|index| Row::Entry {
                        id: SessionId::new(index.to_string()),
                        depth: 1,
                        chevron: Chevron::None,
                    })
                    .collect(),
                (0..20)
                    .map(|index| SessionId::new(index.to_string()))
                    .collect(),
            ),
            24,
        );

        assert_eq!(visible_range(f32::NAN, 48.0, &layout), 0..12);
        assert_eq!(visible_range(-10.0, 48.0, &layout), 0..12);
        assert_eq!(visible_range(10_000.0, 48.0, &layout), 8..20);
        assert_eq!(visible_range(0.0, 0.0, &layout), 0..10);
        assert_eq!(visible_range(0.0, f32::NAN, &layout), 0..10);
    }

    #[test]
    fn hit_separates_rows_headers_tiles_and_void() {
        let order = order(
            vec![
                Row::Group {
                    title: "g".to_owned(),
                    count: 1,
                },
                Row::Entry {
                    id: SessionId::new("a"),
                    depth: 1,
                    chevron: Chevron::None,
                },
            ],
            vec![SessionId::new("a")],
        );
        let layout = BandLayout::grid(&order, 2, 24, 100);

        assert_eq!(
            hit(&layout, &order, 0.0, 12.0, 100),
            crate::template::RowHit::GroupHeader
        );
        assert_eq!(
            hit(&layout, &order, 0.0, 24.0, 100),
            crate::template::RowHit::Entry(SessionId::new("a"))
        );
        assert_eq!(
            hit(&layout, &order, 100.0, 24.0, 100),
            crate::template::RowHit::Void
        );
        assert_eq!(
            hit(&layout, &order, 0.0, 124.0, 100),
            crate::template::RowHit::Void
        );
    }

    #[test]
    fn tile_pixels_and_scroll_into_view() {
        assert_eq!(tile_px(TileSize::Sm, Density::Compact), (112, 88));
        assert_eq!(tile_px(TileSize::Lg, Density::Comfortable), (220, 192));
        assert_eq!(tile_px(TileSize::Xl, Density::Comfortable), (300, 248));
        let layout = BandLayout::rows(
            &order(
                (0..3)
                    .map(|index| Row::Entry {
                        id: SessionId::new(index.to_string()),
                        depth: 1,
                        chevron: Chevron::None,
                    })
                    .collect(),
                (0..3)
                    .map(|index| SessionId::new(index.to_string()))
                    .collect(),
            ),
            24,
        );
        assert_eq!(scroll_into_view(&layout, 2, 0.0, 48.0), Some(24.0));
        assert_eq!(scroll_into_view(&layout, 0, 0.0, 48.0), None);
    }

    #[test]
    fn fixtures_are_available_to_band_tests() {
        let entry = FixtureStore::file("a", "a.txt");
        assert_eq!(entry.name, "a.txt");
    }

    // Feature: view-templates, Property 10: The Visible_Range never skips or duplicates a Band
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn visible_range_never_skips_or_duplicates(
            heights in proptest::collection::vec(1u32..200, 0..30),
            offset in any::<f32>(),
            viewport in any::<f32>(),
        ) {
            let bands = (0..heights.len()).map(|row| Band::Row { row }).collect();
            let layout = BandLayout::from_heights(bands, heights.clone());
            let range = visible_range(offset, viewport, &layout);

            prop_assert!(range.start <= range.end);
            prop_assert!(range.end <= layout.len());
            let content = layout.content_height();
            let offset = if offset.is_finite() { f64::from(offset.max(0.0)) } else { 0.0 };
            let viewport = if viewport.is_finite() { f64::from(viewport.max(0.0)) } else { 0.0 };
            let offset = offset.clamp(0.0, (f64::from(content) - viewport).max(0.0));
            for index in 0..layout.len() {
                let top = f64::from(layout.top(index).expect("index in range"));
                let bottom = f64::from(layout.top(index + 1).expect("index in range"));
                if top < offset + viewport && bottom > offset {
                    prop_assert!((range.start..range.end).contains(&index));
                }
            }
        }
    }

    // Feature: view-templates, Property 11: The hit test selects the one Band under the offset
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn band_at_matches_a_linear_scan(
            heights in proptest::collection::vec(1u32..200, 0..30),
            y in any::<f32>(),
        ) {
            let bands = (0..heights.len()).map(|row| Band::Row { row }).collect();
            let layout = BandLayout::from_heights(bands, heights.clone());
            let content = layout.content_height();
            let expected = if y.is_finite() && y >= 0.0 && f64::from(y) < f64::from(content) {
                let y = f64::from(y);
                (0..layout.len()).find(|index| {
                    let top = f64::from(layout.top(*index).expect("index"));
                    let bottom = f64::from(layout.top(*index + 1).expect("index"));
                    top <= y && y < bottom
                })
            } else {
                None
            };
            prop_assert_eq!(layout.band_at(y), expected);
        }
    }
}
