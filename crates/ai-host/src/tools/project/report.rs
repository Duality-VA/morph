//! Text for the Tool results the model reads.
//!
//! Every project Tool result goes through [`cap_result`] before it becomes a
//! `ToolResult`, and the Edit_Report keeps its two essential lines ahead of
//! everything else. The renderers work from plain DTOs, so `ai-host` needs no
//! dependency on `plugin-host` or `view-host`.

use view_model::preview::{PreviewData, PreviewTemplate};
use view_model::project::{PluginLoad, PluginOrigin};

use crate::project::DiagnosticDto;

/// The most bytes one Plugin-mode Tool result carries.
pub const RESULT_CAP: usize = 4 * 1024;


/// The most diagnostics an Edit_Report shows.
pub const REPORT_DIAGNOSTICS: usize = 10;

/// The most cells one preview cell carries.
pub const CELL_CAP: usize = 80;

/// The most rows a Preview_Summary shows.
pub const PREVIEW_ROWS: usize = 5;

/// Cuts `text` to [`RESULT_CAP`] bytes at a UTF-8 boundary.
///
/// The ending names how many bytes were left out so the model can ask for a
/// narrower range. The result never exceeds the cap, the ending included.
pub fn cap_result(text: &str) -> String {
    cap_with(text, RESULT_CAP, "ask for a narrower range")
}


fn cap_with(text: &str, cap: usize, advice: &str) -> String {
    if text.len() <= cap {
        return text.to_owned();
    }
    // Reserve the longest ending this text can need, then use the real count.
    let reserve = format!("… {} more bytes; {advice}", text.len()).len();
    let mut cut = cap.saturating_sub(reserve).min(text.len());
    while !text.is_char_boundary(cut) {
        cut = cut.saturating_sub(1);
    }
    let more = text.len() - cut;
    let mut result = String::with_capacity(cap);
    result.push_str(&text[..cut]);
    result.push_str(&format!("… {more} more bytes; {advice}"));
    result
}

/// A read-only unified diff, cut to [`RESULT_CAP`] (Requirement 16.3).
pub fn cap_diff(diff: &str) -> String {
    cap_result(diff)
}

/// One Structured_Diagnostic as `<severity> <file>:<line> <phase>: <message>`,
/// omitting what is unknown.
pub fn diagnostic_line(diagnostic: &DiagnosticDto) -> String {
    let location = match (&diagnostic.file, diagnostic.line) {
        (Some(file), Some(line)) => format!("{file}:{line} "),
        (Some(file), None) => format!("{file} "),
        _ => String::new(),
    };
    format!(
        "{} {}{}: {}",
        diagnostic.severity, location, diagnostic.phase, diagnostic.message
    )
}

/// One Edit_Report, as the model reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct EditReport {
    /// The change line, such as `patched views/table.lua: 1 edit, +3 −0 lines`.
    pub change: String,
    /// `reloaded: <n> errors`, or `reload failed`.
    pub outcome: String,
    /// The Structured_Diagnostics of the reload.
    pub diagnostics: Vec<DiagnosticDto>,
    /// The Preview_Summary of the view on screen or the first view.
    pub preview: Option<PreviewData>,
    /// The note of a scraper run that produced no fields.
    pub scraper_note: Option<String>,
    /// The repeated-error instruction after the third identical failure.
    pub repeat_note: Option<String>,
    /// The Permissions the Draft declares that still wait for the user.
    pub permission_note: Option<String>,
}

impl EditReport {
    /// Renders the report, never cutting the change line or the reload outcome.
    ///
    /// The preview is dropped first, then the oldest diagnostics; at most
    /// [`REPORT_DIAGNOSTICS`] diagnostics are ever shown.
    pub fn render(&self, limit: usize) -> String {
        let essential = format!("{}\n{}", self.change, self.outcome);
        let preview = self.preview.as_ref().map(preview_text);
        let diagnostics: Vec<String> = self
            .diagnostics
            .iter()
            .take(REPORT_DIAGNOSTICS)
            .map(diagnostic_line)
            .collect();
        let trailing: Vec<String> = [
            self.scraper_note.clone(),
            self.repeat_note.clone(),
            self.permission_note.clone(),
        ]
        .into_iter()
        .flatten()
        .collect();

        let full = assemble(&essential, preview.as_deref(), &diagnostics, &trailing);
        if full.len() <= limit {
            return full;
        }
        let without_preview = assemble(&essential, None, &diagnostics, &trailing);
        if without_preview.len() <= limit {
            return without_preview;
        }
        // Drop the oldest diagnostics until the rest fits; the trailing notes
        // are instructions the model must still read.
        let mut kept = diagnostics;
        while !kept.is_empty() {
            kept.pop();
            let candidate = assemble(&essential, None, &kept, &trailing);
            if candidate.len() <= limit {
                return candidate;
            }
        }
        let candidate = assemble(&essential, None, &[], &trailing);
        if candidate.len() <= limit {
            candidate
        } else {
            essential
        }
    }
}

fn assemble(
    essential: &str,
    preview: Option<&str>,
    diagnostics: &[String],
    trailing: &[String],
) -> String {
    let mut out = essential.to_owned();
    for section in preview
        .into_iter()
        .chain(diagnostics.iter().map(String::as_str))
        .chain(trailing.iter().map(String::as_str))
    {
        out.push('\n');
        out.push_str(section);
    }
    out
}

/// The Preview_Summary text (Requirement 6.2).
pub fn preview_text(preview: &PreviewData) -> String {
    let kind = match preview.template {
        PreviewTemplate::Table => "ui.table",
        PreviewTemplate::Tree => "ui.tree",
        PreviewTemplate::Grid => "ui.grid",
        PreviewTemplate::Cards => "ui.cards",
    };
    let noun = match preview.template {
        PreviewTemplate::Grid | PreviewTemplate::Cards => "tile fields",
        PreviewTemplate::Table | PreviewTemplate::Tree => "columns",
    };
    let mut lines = vec![format!(
        "preview {} (matches {}): {}, {} {}",
        preview.template.label(),
        score(preview.score),
        kind,
        preview.columns.len(),
        noun
    )];
    if !preview.columns.is_empty() {
        lines.push(format!(
            "  {}",
            preview
                .columns
                .iter()
                .map(|column| cap_cell(&column.label))
                .collect::<Vec<_>>()
                .join(" | ")
        ));
        let details: Vec<String> = preview
            .columns
            .iter()
            .filter(|column| {
                column.format.is_some() || column.field.to_string() != column.label.to_lowercase()
            })
            .map(|column| match &column.format {
                Some(format) => format!("{}={} ({format})", column.label, column.field),
                None => format!("{}={}", column.label, column.field),
            })
            .collect();
        if !details.is_empty() {
            lines.push(format!("  fields: {}", details.join(", ")));
        }
    }
    if !preview.groups.is_empty() {
        lines.push(format!(
            "  groups: {}",
            preview
                .groups
                .iter()
                .map(|(name, count)| format!("{} ({count})", cap_cell(name)))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    for row in preview.rows.iter().take(PREVIEW_ROWS) {
        lines.push(format!(
            "  {}",
            row.iter()
                .map(|cell| cap_cell(cell))
                .collect::<Vec<_>>()
                .join(" | ")
        ));
    }
    if preview.shown > preview.rows.len().min(PREVIEW_ROWS) {
        lines.push("  …".to_owned());
    }
    if let Some(note) = &preview.cut_note {
        lines.push(note.clone());
    }
    if let Some(note) = &preview.scraped_note {
        lines.push(note.clone());
    }
    if preview
        .rows
        .iter()
        .flatten()
        .any(|cell| cell.trim_start().starts_with('…'))
    {
        lines.push(
            "  … is a lazy folder count or size still loading; it fills in the open view, \
             so keep the field and do not scrape for it."
                .to_owned(),
        );
    }
    for label in &preview.empty_columns {
        lines.push(format!(
            "column \"{}\" is empty for all {} shown entries",
            cap_cell(label),
            preview.shown
        ));
    }
    lines.join("\n")
}

/// One cell, at most [`CELL_CAP`] characters.
pub fn cap_cell(cell: &str) -> String {
    if cell.chars().count() <= CELL_CAP {
        return cell.to_owned();
    }
    let mut cut: String = cell.chars().take(CELL_CAP - 1).collect();
    cut.push('…');
    cut
}

/// A score without a pointless decimal: `50` rather than `50.0`.
pub fn score(score: f64) -> String {
    if score.fract() == 0.0 && score.abs() < 1e15 {
        format!("{}", score as i64)
    } else {
        format!("{score}")
    }
}

/// One plugin row of `list_plugins`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginLine {
    /// The plugin id.
    pub id: String,
    /// The display name.
    pub name: String,
    /// Where it comes from.
    pub origin: PluginOrigin,
    /// How its load went.
    pub load: PluginLoad,
    /// The view titles.
    pub views: Vec<String>,
    /// Whether a Draft is open for it.
    pub has_draft: bool,
    /// Whether its Draft was never saved.
    pub unsaved: bool,
}

/// The `list_plugins` text: one line per plugin, sorted by id (Requirement 2.1).
pub fn list_plugins_text(rows: &[PluginLine]) -> String {
    let mut rows = rows.to_vec();
    rows.sort_by(|left, right| left.id.cmp(&right.id));
    rows.iter()
        .map(|row| {
            let views = row.views.join(", ");
            format!(
                "{} · {} · {} · {} · views: {} · draft: {} · unsaved: {}",
                row.id,
                row.name,
                row.origin.label(),
                row.load.label(),
                views,
                if row.has_draft { "open" } else { "no" },
                if row.unsaved { "yes" } else { "no" }
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One entry of `sample_data`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SampleRow {
    /// The entry's display name.
    pub name: String,
    /// Its kind.
    pub kind: String,
    /// Its extension, without the dot.
    pub ext: String,
    /// Its size in bytes.
    pub size: u64,
    /// Its last-modified time, as the host prints it.
    pub modified: Option<String>,
    /// The Child_Count, when known.
    pub child_count: Option<usize>,
    /// The Draft_Plugin's scraped fields.
    pub fields: Vec<(String, String)>,
}

/// The `sample_data` text (Requirement 6.6).
pub fn sample_data_text(rows: &[SampleRow]) -> String {
    rows.iter()
        .map(|row| {
            let items = row
                .child_count
                .map_or_else(|| "-".to_owned(), |count| count.to_string());
            let fields = if row.fields.is_empty() {
                String::new()
            } else {
                format!(
                    " · fields: {}",
                    row.fields
                        .iter()
                        .map(|(name, value)| format!("{name}={}", quote(value)))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            format!(
                "{} · {} · {} · {} · {} · {} · {}",
                row.name,
                row.kind,
                row.ext,
                row.size,
                row.modified.as_deref().unwrap_or("-"),
                items,
                fields.trim_start_matches(" · ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One entry of `test_scraper`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrapeProbe {
    /// The entry's path.
    pub path: String,
    /// What `wants` answered.
    pub wants: bool,
    /// How long `run` took.
    pub millis: u64,
    /// The validated fields.
    pub fields: Vec<(String, String)>,
    /// The dropped fields with their reasons.
    pub dropped: Vec<(String, String)>,
    /// The Structured_Diagnostics of the probe.
    pub diagnostics: Vec<DiagnosticDto>,
}

/// The `test_scraper` text (Requirement 7.4, 31.3).
pub fn test_scraper_text(probes: &[ScrapeProbe]) -> String {
    let mut lines: Vec<String> = probes
        .iter()
        .map(|probe| {
            let fields = probe
                .fields
                .iter()
                .map(|(name, value)| format!("{name}={}", quote(value)))
                .collect::<Vec<_>>()
                .join(", ");
            let dropped = probe
                .dropped
                .iter()
                .map(|(name, reason)| format!("{name} ({reason})"))
                .collect::<Vec<_>>()
                .join(", ");
            let mut line = format!("{} wants={} {} ms", probe.path, probe.wants, probe.millis);
            if !fields.is_empty() {
                line.push_str(&format!(" fields: {fields}"));
            }
            if !dropped.is_empty() {
                line.push_str(&format!("; dropped: {dropped}"));
            }
            for diagnostic in &probe.diagnostics {
                line.push_str(&format!("; {}", diagnostic_line(diagnostic)));
            }
            line
        })
        .collect();
    let empty = probes
        .iter()
        .filter(|probe| probe.fields.is_empty())
        .count();
    if !probes.is_empty() && empty == probes.len() {
        lines.push(format!(
            "the scraper returned no fields for {empty} of {} tested entries",
            probes.len()
        ));
    }
    lines.join("\n")
}

fn quote(value: &str) -> String {
    if value.parse::<f64>().is_ok() {
        value.to_owned()
    } else {
        format!("\"{}\"", value.replace('"', "\\\""))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use view_model::field::FieldRef;

    fn diagnostic(index: usize) -> DiagnosticDto {
        DiagnosticDto {
            severity: "error".to_owned(),
            file: Some(format!("views/v{index}.lua")),
            line: Some(1),
            phase: "render".to_owned(),
            message: "boom".to_owned(),
        }
    }

    fn preview(rows: usize) -> PreviewData {
        PreviewData {
            template: PreviewTemplate::Table,
            score: 50.0,
            columns: vec![view_model::preview::PreviewColumn {
                label: "Name".to_owned(),
                field: FieldRef::Name,
                format: None,
            }],
            shown: rows,
            groups: Vec::new(),
            rows: (0..rows)
                .map(|index| vec![format!("row {index}")])
                .collect(),
            empty_columns: Vec::new(),
            cut_note: None,
            scraped_note: None,
        }
    }

    #[test]
    fn a_short_result_is_unchanged() {
        assert_eq!(cap_result("short"), "short");
    }

    #[test]
    fn a_long_result_is_cut_at_the_cap_with_the_note() {
        let text = "a".repeat(RESULT_CAP * 2);
        let capped = cap_result(&text);
        assert!(capped.len() <= RESULT_CAP);
        assert!(capped.contains("more bytes; ask for a narrower range"));
        assert!(capped.starts_with("aaaa"));
    }

    #[test]
    fn a_multibyte_cut_stays_valid_utf8() {
        let text = "é".repeat(RESULT_CAP);
        let capped = cap_result(&text);
        assert!(capped.len() <= RESULT_CAP);
        assert!(capped.starts_with('é'));
        assert!(capped.contains("more bytes; ask for a narrower range"));
    }

    #[test]
    fn the_report_keeps_the_change_and_outcome() {
        let report = EditReport {
            change: "patched views/table.lua: 1 edit, +3 −0 lines".to_owned(),
            outcome: "reloaded: 0 errors".to_owned(),
            diagnostics: Vec::new(),
            preview: Some(preview(2)),
            scraper_note: None,
            repeat_note: None,
            permission_note: None,
        };
        let text = report.render(RESULT_CAP);
        assert!(text.starts_with(&report.change));
        assert!(text.contains(&report.outcome));
        assert!(text.contains("preview table (matches 50)"));
    }

    #[test]
    fn the_report_drops_the_preview_before_the_diagnostics() {
        let report = EditReport {
            change: "patched views/table.lua".to_owned(),
            outcome: "reload failed".to_owned(),
            diagnostics: vec![diagnostic(1)],
            preview: Some(preview(5)),
            scraper_note: None,
            repeat_note: None,
            permission_note: None,
        };
        let essential = format!("{}\n{}", report.change, report.outcome);
        let diagnostics = diagnostic_line(&diagnostic(1));
        let limit = essential.len() + 1 + diagnostics.len();
        let text = report.render(limit);
        assert_eq!(text, format!("{essential}\n{diagnostics}"));
    }

    #[test]
    fn the_report_shows_at_most_ten_diagnostics() {
        let report = EditReport {
            change: "c".to_owned(),
            outcome: "o".to_owned(),
            diagnostics: (0..15).map(diagnostic).collect(),
            preview: None,
            scraper_note: None,
            repeat_note: None,
            permission_note: None,
        };
        let text = report.render(usize::MAX);
        assert_eq!(text.lines().count(), 2 + REPORT_DIAGNOSTICS);
    }

    #[test]
    fn diagnostics_omit_unknown_parts() {
        assert_eq!(
            diagnostic_line(&DiagnosticDto {
                severity: "error".to_owned(),
                file: None,
                line: None,
                phase: "load".to_owned(),
                message: "boom".to_owned(),
            }),
            "error load: boom"
        );
        assert_eq!(
            diagnostic_line(&DiagnosticDto {
                severity: "warning".to_owned(),
                file: Some("init.lua".to_owned()),
                line: Some(3),
                phase: "init".to_owned(),
                message: "slow".to_owned(),
            }),
            "warning init.lua:3 init: slow"
        );
    }

    #[test]
    fn previews_state_empty_columns_and_notes() {
        let mut data = preview(5);
        data.empty_columns = vec!["Items".to_owned()];
        data.cut_note = Some("rendered the first 5,000 entries".to_owned());
        data.scraped_note = Some("fields: 2 of 5 shown entries scraped so far".to_owned());
        let text = preview_text(&data);
        assert!(text.contains("column \"Items\" is empty for all 5 shown entries"));
        assert!(text.contains("rendered the first 5,000 entries"));
        assert!(text.contains("fields: 2 of 5 shown entries scraped so far"));
        assert!(text.lines().count() <= 5 + 5);
    }

    #[test]
    fn plugins_sort_by_id_and_name_every_field() {
        let text = list_plugins_text(&[
            PluginLine {
                id: "zeta".to_owned(),
                name: "Zeta".to_owned(),
                origin: PluginOrigin::Yours,
                load: PluginLoad::Loaded,
                views: vec!["Cards".to_owned()],
                has_draft: true,
                unsaved: true,
            },
            PluginLine {
                id: "alpha".to_owned(),
                name: "Alpha".to_owned(),
                origin: PluginOrigin::Bundled,
                load: PluginLoad::Failed,
                views: Vec::new(),
                has_draft: false,
                unsaved: false,
            },
        ]);
        let mut lines = text.lines();
        assert_eq!(
            lines.next().expect("first"),
            "alpha · Alpha · Bundled · Failed · views:  · draft: no · unsaved: no"
        );
        assert_eq!(
            lines.next().expect("second"),
            "zeta · Zeta · Yours · Loaded · views: Cards · draft: open · unsaved: yes"
        );
    }

    #[test]
    fn a_scraper_with_no_fields_says_so() {
        let probes = vec![ScrapeProbe {
            path: "a.xlsx".to_owned(),
            wants: true,
            millis: 14,
            fields: Vec::new(),
            dropped: vec![("total".to_owned(), "expected number".to_owned())],
            diagnostics: Vec::new(),
        }];
        let text = test_scraper_text(&probes);
        assert!(text.contains("a.xlsx wants=true 14 ms"));
        assert!(text.contains("dropped: total (expected number)"));
        assert!(text.contains("the scraper returned no fields for 1 of 1 tested entries"));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        // Feature: plugin-mode, Property 6: Tool results respect their size caps
        #[test]
        fn cap_result_never_exceeds_the_cap(
            text in prop::collection::vec(
                prop_oneof![Just('a'), Just('é'), Just('🦀'), Just('\n')],
                0..6_000,
            ),
        ) {
            let text: String = text.into_iter().collect();
            let capped = cap_result(&text);
            if text.len() <= RESULT_CAP {
                prop_assert_eq!(capped, text);
            } else {
                prop_assert!(capped.len() <= RESULT_CAP);
                prop_assert!(capped.contains("more bytes; ask for a narrower range"));
            }
        }

        // Feature: plugin-mode, Property 6: Tool results respect their size caps
        #[test]
        fn edit_reports_keep_the_essential_lines(
            diagnostics in 0usize..30,
            rows in 0usize..12,
            limit in 512usize..=RESULT_CAP,
        ) {
            let report = EditReport {
                change: "patched views/table.lua: 1 edit".to_owned(),
                outcome: "reloaded: 0 errors".to_owned(),
                diagnostics: (0..diagnostics).map(diagnostic).collect(),
                preview: Some(preview(rows)),
                scraper_note: None,
                repeat_note: None,
            permission_note: None,
            };
            let text = report.render(limit);
            prop_assert!(text.starts_with(&report.change));
            prop_assert!(text.contains(&report.outcome));
            prop_assert!(text.len() <= limit);
        }

        // Feature: plugin-mode, Property 6: Tool results respect their size caps
        #[test]
        fn diffs_are_cut_at_the_same_cap(lines in 0usize..2000) {
            let diff: String = (0..lines).map(|index| format!("+line {index}\n")).collect();
            let capped = cap_diff(&diff);
            prop_assert!(capped.len() <= RESULT_CAP);
            prop_assert!(capped.is_char_boundary(capped.len()));
        }
    }
}
