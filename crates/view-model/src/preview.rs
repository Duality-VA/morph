//! The Preview_Summary of a rendered view.
//!
//! The Shell builds this from the `ViewNode` the Preview_Worker returned, using
//! the same formatting and grouping code the drawn template uses. `ai-host`
//! turns it into the text the model reads. Keeping the DTO here means neither
//! crate depends on the other.

use crate::field::FieldRef;

/// The template a preview summarises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PreviewTemplate {
    /// The table template.
    Table,
    /// The tree template.
    Tree,
    /// The grid template.
    Grid,
    /// The cards template.
    Cards,
}

impl PreviewTemplate {
    /// The name the Preview_Summary uses.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::Tree => "tree",
            Self::Grid => "grid",
            Self::Cards => "cards",
        }
    }
}

/// One column or tile field of a preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewColumn {
    /// The label the template shows.
    pub label: String,
    /// The field the column reads.
    pub field: FieldRef,
    /// The column's format, when it has one.
    pub format: Option<String>,
}

/// The Preview_Summary of one rendered view.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewData {
    /// The template kind.
    pub template: PreviewTemplate,
    /// The view's `matches` score.
    pub score: f64,
    /// The columns or tile fields, in display order.
    pub columns: Vec<PreviewColumn>,
    /// How many entries the render received.
    pub shown: usize,
    /// The groups and their counts, in display order.
    pub groups: Vec<(String, usize)>,
    /// The cell text of the first five entries, at most five rows.
    pub rows: Vec<Vec<String>>,
    /// The notes for columns that are empty for every shown entry.
    pub empty_columns: Vec<String>,
    /// The note when the render used the first 5,000 entries only.
    pub cut_note: Option<String>,
    /// The note when some shown entries have no cached scraped fields yet.
    pub scraped_note: Option<String>,
}
