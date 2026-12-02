//! Table, tree and grid template specifications.

use std::num::NonZeroU16;

use crate::action::SessionId;
use crate::field::FieldRef;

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableSpec {
    /// The visible columns.
    pub columns: Vec<ColumnSpec>,
    /// The initial sort, when one is set.
    pub sort: Option<SortSpec>,
    /// Optional groups.
    pub groups: Option<Vec<Group>>,
    /// Whether folders sort before files.
    pub folders_first: bool,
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
    ColumnSpec {
        field,
        label: None,
        width: NonZeroU16::new(width).expect("default column widths are non-zero"),
        align,
    }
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
}

/// How a column aligns its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ColumnAlign {
    /// Align to the start.
    Start,
    /// Align to the end.
    End,
}

impl ColumnAlign {
    /// Every alignment.
    pub const ALL: [Self; 2] = [Self::Start, Self::End];

    /// The alignment's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::End => "end",
        }
    }

    /// Parses the alignment's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "start" => Some(Self::Start),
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
    /// Whether folders sort before files.
    pub folders_first: bool,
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
}

impl TileSize {
    /// Every tile size.
    pub const ALL: [Self; 3] = [Self::Sm, Self::Md, Self::Lg];

    /// The size's Lua spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sm => "sm",
            Self::Md => "md",
            Self::Lg => "lg",
        }
    }

    /// Parses the size's Lua spelling.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "sm" => Some(Self::Sm),
            "md" => Some(Self::Md),
            "lg" => Some(Self::Lg),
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
