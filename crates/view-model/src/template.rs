//! Table, tree and grid template specifications.

use std::num::NonZeroU16;

use crate::action::SessionId;
use crate::field::FieldRef;
use crate::icon::ViewIcon;

/// The `format` of a column, a card field or a summary item (Requirement 20.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColumnFormat {
    /// Plain text.
    Text,
    /// A byte count.
    Size,
    /// An integer count.
    Count,
    /// A calendar date.
    Date,
    /// A calendar day without the time of day: `4 Nov 2026`.
    Day,
    /// A relative time.
    Relative,
    /// A number with at most `decimals` fraction digits.
    Number {
        /// 0 to 6.
        decimals: u8,
    },
    /// An amount with two fraction digits and an optional ISO code.
    Money {
        /// The three-letter code.
        currency: Option<Currency>,
    },
    /// A fraction shown as a percentage.
    Percent,
}

impl ColumnFormat {
    /// The format's Lua spelling.
    pub fn as_str(&self) -> String {
        match self {
            Self::Text => "text".to_owned(),
            Self::Size => "size".to_owned(),
            Self::Count => "count".to_owned(),
            Self::Date => "date".to_owned(),
            Self::Day => "day".to_owned(),
            Self::Relative => "relative".to_owned(),
            Self::Number { decimals } => format!("number({decimals})"),
            Self::Money { currency } => match currency {
                Some(currency) => format!("money({})", currency.as_str()),
                None => "money".to_owned(),
            },
            Self::Percent => "percent".to_owned(),
        }
    }
}

/// Three uppercase ASCII letters, for example `EUR` (Requirement 20.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Currency([u8; 3]);

impl Currency {
    /// Validates a three-letter ISO code.
    pub fn new(code: &str) -> Option<Self> {
        let bytes = code.as_bytes();
        (bytes.len() == 3 && bytes.iter().all(u8::is_ascii_uppercase))
            .then(|| Self([bytes[0], bytes[1], bytes[2]]))
    }

    /// The code.
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or("")
    }
}

/// A table or tree template (`view.md` §6.2–§6.3).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TableSpec {
    /// The visible columns.
    pub columns: Vec<ColumnSpec>,
    /// The initial sort, when one is set.
    pub sort: Option<SortSpec>,
    /// Optional groups.
    pub groups: Option<Vec<Group>>,
    /// A host-built grouping.
    pub group_by: Option<GroupBy>,
    /// The summary items.
    pub summary: Vec<SummaryItem>,
    /// Whether folders sort before files.
    pub folders_first: bool,
    /// A per-entry icon field: a host name or an `assets/*.svg` path.
    pub icon: Option<FieldRef>,
    /// The icons resolved for the entries that asked for one.
    pub icons: Vec<(SessionId, ViewIcon)>,
}

impl TableSpec {
    /// The default columns: `name` (weight 3), `size`, `kind` and `modified`.
    pub fn default_columns() -> Vec<ColumnSpec> {
        vec![
            column(FieldRef::Name, 3, ColumnAlign::Start),
            column(FieldRef::Size, 1, ColumnAlign::End),
            column(FieldRef::Kind, 1, ColumnAlign::Start),
            column(FieldRef::Modified, 1, ColumnAlign::Start),
        ]
    }
}

fn column(field: FieldRef, width: u16, align: ColumnAlign) -> ColumnSpec {
    ColumnSpec::of(
        field,
        NonZeroU16::new(width).expect("default column widths are non-zero"),
        align,
    )
}

/// One table column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnSpec {
    /// The field the column shows.
    pub field: FieldRef,
    /// An optional heading; the field name when absent.
    pub label: Option<String>,
    /// The relative width weight.
    pub width: NonZeroU16,
    /// How the cell content is aligned.
    pub align: ColumnAlign,
    /// The column's format, or its field's default.
    pub format: Option<ColumnFormat>,
    /// Cell rules, at most 8.
    pub rules: Vec<crate::rules::CellRule>,
    /// Whether the column is drawn.
    pub visible: bool,
    /// How a folder's cell is shown on a `size` column.
    pub folders: FolderCell,
    /// The computed-column definition.
    pub computed: Option<ComputedSpec>,
    /// A row button column (Requirement 49.10).
    pub button: Option<RowButton>,
}

/// One button column: a label and exactly one action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowButton {
    /// The button's label.
    pub label: String,
    /// What a press does.
    pub action: RowAction,
}

/// What a row button does, built by the host from the column and the row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowAction {
    /// Open the row's entry with the application for a Role.
    OpenWith(crate::action::Role),
    /// Open the URI held by one field of the row.
    OpenUri(FieldRef),
    /// Open the row's entry.
    Open,
}

impl ColumnSpec {
    /// A plain field column with every F3 property at its default.
    pub fn of(field: FieldRef, width: NonZeroU16, align: ColumnAlign) -> Self {
        Self {
            field,
            label: None,
            width,
            align,
            format: None,
            rules: Vec::new(),
            visible: true,
            folders: FolderCell::Default,
            computed: None,
            button: None,
        }
    }
}

impl Default for ColumnSpec {
    fn default() -> Self {
        Self::of(
            FieldRef::Name,
            NonZeroU16::new(1).expect("one is non-zero"),
            ColumnAlign::Start,
        )
    }
}

/// How a folder's cell is shown on a `size` column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FolderCell {
    /// The default: empty for a folder.
    #[default]
    Default,
    /// The folder's item count.
    Count,
    /// The folder's recursive size in bytes.
    Size,
}

/// A computed column's source and default effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComputedSpec {
    /// The field the rules read.
    pub from: FieldRef,
    /// The effect shown when no rule matches.
    pub default: crate::rules::RuleEffect,
}

impl Default for ComputedSpec {
    fn default() -> Self {
        Self {
            from: FieldRef::Name,
            default: crate::rules::RuleEffect::default(),
        }
    }
}

/// How a column aligns its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ColumnAlign {
    /// Align to the start.
    Start,
    /// Center the content.
    Center,
    /// Align to the end.
    End,
}

impl ColumnAlign {
    /// Every alignment.
    pub const ALL: [Self; 3] = [Self::Start, Self::Center, Self::End];

    /// The alignment's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Center => "center",
            Self::End => "end",
        }
    }

    /// Parses the alignment's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "start" => Some(Self::Start),
            "center" => Some(Self::Center),
            "end" => Some(Self::End),
            _ => None,
        }
    }
}

/// A sort instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortSpec {
    /// The field to sort by.
    pub by: FieldRef,
    /// The sort direction.
    pub dir: SortDir,
}

/// A sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SortDir {
    /// Ascending.
    Asc,
    /// Descending.
    Desc,
}

impl SortDir {
    /// Every sort direction.
    pub const ALL: [Self; 2] = [Self::Asc, Self::Desc];

    /// The direction's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Desc => "desc",
        }
    }

    /// Parses the direction's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "asc" => Some(Self::Asc),
            "desc" => Some(Self::Desc),
            _ => None,
        }
    }
}

/// A grid template (`view.md` §6.4).
/// A host-built grouping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupBy {
    /// The field that names each group.
    pub field: FieldRef,
    /// The bucket of a time or text field.
    pub bucket: Option<Bucket>,
}

/// How a `group_by` value is bucketed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucket {
    /// The calendar month.
    Month,
    /// The calendar year.
    Year,
    /// The first character, uppercased.
    FirstLetter,
    /// Today, Yesterday and the older relative windows.
    RelativeDate,
}

impl Bucket {
    /// The bucket's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Month => "month",
            Self::Year => "year",
            Self::FirstLetter => "first_letter",
            Self::RelativeDate => "relative_date",
        }
    }

    /// The bucket a spelling names.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "month" => Some(Self::Month),
            "year" => Some(Self::Year),
            "first_letter" => Some(Self::FirstLetter),
            "relative_date" => Some(Self::RelativeDate),
            _ => None,
        }
    }
}

/// One summary item of a template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryItem {
    /// The label shown before the value, at most 64 bytes.
    pub label: String,
    /// What the item aggregates.
    pub aggregate: Aggregate,
    /// The field aggregated; required for everything but `count`.
    pub field: Option<FieldRef>,
    /// The format of the value.
    pub format: Option<ColumnFormat>,
    /// The test that decides which entries contribute.
    pub filter: Option<crate::rules::RuleTest>,
}

/// The aggregate a summary item computes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aggregate {
    /// How many entries contributed.
    Count,
    /// The sum of the values.
    Sum,
    /// The smallest value.
    Min,
    /// The largest value.
    Max,
    /// The mean of the values.
    Avg,
}

impl Aggregate {
    /// The aggregate's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Count => "count",
            Self::Sum => "sum",
            Self::Min => "min",
            Self::Max => "max",
            Self::Avg => "avg",
        }
    }

    /// The aggregate a spelling names.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "count" => Some(Self::Count),
            "sum" => Some(Self::Sum),
            "min" => Some(Self::Min),
            "max" => Some(Self::Max),
            "avg" => Some(Self::Avg),
            _ => None,
        }
    }
}

/// One computed summary item, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryValue {
    /// The label.
    pub label: String,
    /// The value's text, `–` when no entry contributed.
    pub text: String,
    /// Whether a scraped value is still arriving.
    pub pending: bool,
}

/// The cards template (Requirement 24).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardsSpec {
    /// The title field; the display name when missing.
    pub title: FieldRef,
    /// An optional subtitle field.
    pub subtitle: Option<FieldRef>,
    /// At most six card fields.
    pub fields: Vec<CardField>,
    /// The badge over the image slot.
    pub badge: Option<CardBadge>,
    /// The image slot.
    pub image: Option<CardImage>,
    /// The card size.
    pub tile: TileSize,
    /// How the title line is aligned.
    pub title_align: TitleAlign,
    /// The card's surface.
    pub surface: CardSurface,
    /// Optional gap between the image and the title.
    pub gap: Option<crate::tokens::Space>,
    /// The initial sort.
    pub sort: Option<SortSpec>,
    /// A host-built grouping.
    pub group_by: Option<GroupBy>,
    /// Optional groups.
    pub groups: Option<Vec<Group>>,
    /// The summary items.
    pub summary: Vec<SummaryItem>,
    /// Whether folders sort before files.
    pub folders_first: bool,
}

impl Default for CardsSpec {
    fn default() -> Self {
        Self {
            title: FieldRef::Name,
            subtitle: None,
            fields: Vec::new(),
            badge: None,
            image: None,
            tile: TileSize::Md,
            title_align: TitleAlign::Start,
            surface: CardSurface::Card,
            gap: None,
            sort: None,
            group_by: None,
            groups: None,
            summary: Vec::new(),
            folders_first: false,
        }
    }
}

/// One line of a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardField {
    /// The field to show.
    pub field: FieldRef,
    /// The label; the field name when absent.
    pub label: Option<String>,
    /// The format.
    pub format: Option<ColumnFormat>,
    /// The rules.
    pub rules: Vec<crate::rules::CellRule>,
}

/// The badge over a card's image slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardBadge {
    /// The field read.
    pub field: FieldRef,
    /// The rules that give the badge its text and tone.
    pub rules: Vec<crate::rules::CellRule>,
}

/// Where a card's image comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardImage {
    /// The entry's icon, or the thumbnail from CP5.
    Entry,
    /// A file field.
    Field(FieldRef),
}

/// The decoded pixel size of a thumbnail (`view.md` §6.4).
///
/// The smallest bucket that covers the slot's logical size times the display
/// scale, capped at 256 pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ThumbBucket {
    /// 64 pixels on the longer side.
    Px64,
    /// 128 pixels.
    Px128,
    /// 256 pixels.
    Px256,
}

impl ThumbBucket {
    /// Every bucket, smallest first.
    pub const ALL: [Self; 3] = [Self::Px64, Self::Px128, Self::Px256];

    /// The bucket's pixel size.
    pub const fn px(self) -> u16 {
        match self {
            Self::Px64 => 64,
            Self::Px128 => 128,
            Self::Px256 => 256,
        }
    }

    /// The smallest bucket that covers `logical_px` at `scale`.
    pub fn for_slot(logical_px: u16, scale: f32) -> Self {
        let wanted = (f32::from(logical_px) * scale).ceil() as u16;
        Self::ALL
            .into_iter()
            .find(|bucket| bucket.px() >= wanted)
            .unwrap_or(Self::Px256)
    }
}

/// A grid tile template (`view.md` §6.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridSpec {
    /// The field shown as the tile title.
    pub title: FieldRef,
    /// An optional subtitle field.
    pub subtitle: Option<FieldRef>,
    /// An optional badge field.
    pub badges: Option<FieldRef>,
    /// The tile size.
    pub tile: TileSize,
    /// The initial sort, when one is set.
    pub sort: Option<SortSpec>,
    /// Optional groups.
    pub groups: Option<Vec<Group>>,
    /// A host-built grouping.
    pub group_by: Option<GroupBy>,
    /// The summary items.
    pub summary: Vec<SummaryItem>,
    /// Whether folders sort before files.
    pub folders_first: bool,
}

impl Default for GridSpec {
    fn default() -> Self {
        Self {
            title: FieldRef::Name,
            subtitle: None,
            badges: None,
            tile: TileSize::Md,
            sort: None,
            groups: None,
            group_by: None,
            summary: Vec::new(),
            folders_first: false,
        }
    }
}

/// A grid tile size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TileSize {
    /// Small tiles.
    Sm,
    /// Medium tiles.
    Md,
    /// Large tiles.
    Lg,
    /// Extra-large tiles.
    Xl,
}

impl TileSize {
    /// Every tile size.
    pub const ALL: [Self; 4] = [Self::Sm, Self::Md, Self::Lg, Self::Xl];

    /// The size's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sm => "sm",
            Self::Md => "md",
            Self::Lg => "lg",
            Self::Xl => "xl",
        }
    }

    /// Parses the size's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "sm" => Some(Self::Sm),
            "md" => Some(Self::Md),
            "lg" => Some(Self::Lg),
            "xl" => Some(Self::Xl),
            _ => None,
        }
    }
}

/// How a cards template aligns its title line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TitleAlign {
    /// Align to the start (the default, as before).
    #[default]
    Start,
    /// Centre the title.
    Center,
    /// Align to the end.
    End,
}

impl TitleAlign {
    /// Every alignment.
    pub const ALL: [Self; 3] = [Self::Start, Self::Center, Self::End];

    /// The alignment's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Center => "center",
            Self::End => "end",
        }
    }

    /// Parses the alignment's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "start" => Some(Self::Start),
            "center" => Some(Self::Center),
            "end" => Some(Self::End),
            _ => None,
        }
    }
}

/// The surface a cards template draws.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CardSurface {
    /// The raised card surface with a border (the default, as before).
    #[default]
    Card,
    /// No background or border; only the content and selection feedback.
    Plain,
}

impl CardSurface {
    /// Every surface.
    pub const ALL: [Self; 2] = [Self::Card, Self::Plain];

    /// The surface's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Card => "card",
            Self::Plain => "plain",
        }
    }

    /// Parses the surface's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "card" => Some(Self::Card),
            "plain" => Some(Self::Plain),
            _ => None,
        }
    }
}

/// A named group of entry ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The group's stable id.
    pub id: String,
    /// The group's heading.
    pub title: String,
    /// The entries in the group, in the order given.
    pub ids: Vec<SessionId>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn default_columns_match_the_design() {
        let columns = TableSpec::default_columns();

        assert_eq!(columns.len(), 4);
        assert_eq!(columns[0].field, FieldRef::Name);
        assert_eq!(columns[0].width.get(), 3);
        assert_eq!(columns[1].field, FieldRef::Size);
        assert_eq!(columns[1].width.get(), 1);
        assert_eq!(columns[1].align, ColumnAlign::End);
        assert_eq!(columns[2].field, FieldRef::Kind);
        assert_eq!(columns[2].width.get(), 1);
        assert_eq!(columns[3].field, FieldRef::Modified);
        assert_eq!(columns[3].width.get(), 1);

        for column in columns {
            assert_eq!(column.label, None);
        }
    }

    #[test]
    fn template_enums_round_trip() {
        for value in ColumnAlign::ALL {
            assert_eq!(ColumnAlign::from_name(value.as_str()), Some(value));
        }
        for value in SortDir::ALL {
            assert_eq!(SortDir::from_name(value.as_str()), Some(value));
        }
        for value in TileSize::ALL {
            assert_eq!(TileSize::from_name(value.as_str()), Some(value));
        }
        for value in TitleAlign::ALL {
            assert_eq!(TitleAlign::from_name(value.as_str()), Some(value));
        }
        for value in CardSurface::ALL {
            assert_eq!(CardSurface::from_name(value.as_str()), Some(value));
        }
    }

    // Feature: view-frame, Property 1: Named enums round-trip
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn template_enums_round_trip_through_names(value in prop::sample::select(
            ColumnAlign::ALL
                .into_iter()
                .map(|align| ("align", align.as_str()))
                .chain(SortDir::ALL.into_iter().map(|dir| ("dir", dir.as_str())))
                .chain(TileSize::ALL.into_iter().map(|size| ("tile", size.as_str())))
                .collect::<Vec<_>>()
        )) {
            match value.0 {
                "align" => prop_assert_eq!(
                    ColumnAlign::from_name(value.1),
                    Some(*ColumnAlign::ALL.iter().find(|item| item.as_str() == value.1).expect("known alignment"))
                ),
                "dir" => prop_assert_eq!(
                    SortDir::from_name(value.1),
                    Some(*SortDir::ALL.iter().find(|item| item.as_str() == value.1).expect("known direction"))
                ),
                "tile" => prop_assert_eq!(
                    TileSize::from_name(value.1),
                    Some(*TileSize::ALL.iter().find(|item| item.as_str() == value.1).expect("known tile size"))
                ),
                _ => unreachable!("only the three template enums are sampled"),
            }
        }
    }
}
