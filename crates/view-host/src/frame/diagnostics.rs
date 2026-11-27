//! The Diagnostics_Panel model: bounded, newest-first rows and retry targets.

use std::borrow::Cow;

use view_model::format::FixedOffset;

use crate::frame::state::PluginRef;

/// One row the application hands the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticRow {
    /// The plugin the row belongs to, when known.
    pub plugin: Option<PluginRef>,
    /// The plugin's display label.
    pub plugin_label: String,
    /// The view's title, when known.
    pub view: Option<String>,
    /// The phase, when known.
    pub phase: Option<String>,
    /// The message.
    pub message: String,
    /// The time in milliseconds since the Unix epoch.
    pub time_ms: i64,
}

/// The diagnostics drawer's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticsPanel {
    /// Whether the drawer is open.
    pub open: bool,
    rows: Vec<DiagnosticRow>,
    /// The offset used to format row times.
    pub zone: FixedOffset,
}

impl Default for DiagnosticsPanel {
    fn default() -> Self {
        Self {
            open: false,
            rows: Vec::new(),
            zone: FixedOffset::UTC,
        }
    }
}

impl DiagnosticsPanel {
    /// The most rows the drawer draws.
    pub const SHOWN: usize = 500;

    /// The most characters of a message the drawer lays out.
    pub const MESSAGE_LIMIT: usize = 1_000;

    /// Replaces the rows, ordered newest first.
    ///
    /// Reversing before the stable descending sort puts a later input position
    /// first among equal times.
    pub fn set_rows(&mut self, mut rows: Vec<DiagnosticRow>) {
        rows.reverse();
        rows.sort_by_key(|row| std::cmp::Reverse(row.time_ms));
        self.rows = rows;
    }

    /// All rows, newest first.
    pub fn rows(&self) -> &[DiagnosticRow] {
        &self.rows
    }

    /// One retry target per distinct plugin, in the order of its newest row.
    pub fn retry_targets(&self) -> Vec<(&PluginRef, &str)> {
        let mut seen = Vec::new();
        let mut targets = Vec::new();

        for row in &self.rows {
            let Some(plugin) = &row.plugin else {
                continue;
            };
            if seen.contains(&plugin) {
                continue;
            }
            seen.push(plugin);
            targets.push((plugin, row.plugin_label.as_str()));
        }

        targets
    }

    /// How many rows are older than the drawn limit.
    pub fn hidden_count(&self) -> usize {
        self.rows.len().saturating_sub(Self::SHOWN)
    }

    /// The rows the drawer draws.
    pub fn shown_rows(&self) -> &[DiagnosticRow] {
        let end = self.rows.len().min(Self::SHOWN);
        &self.rows[..end]
    }
}

/// The line that says how many diagnostics are not shown.
pub fn older_text(hidden: usize) -> String {
    format!("{hidden} older diagnostics not shown")
}

/// A row message cut to the layout limit on a character boundary.
pub fn display_message(message: &str) -> Cow<'_, str> {
    if message.chars().count() <= DiagnosticsPanel::MESSAGE_LIMIT {
        return Cow::Borrowed(message);
    }

    let mut cut = String::new();
    for character in message.chars().take(DiagnosticsPanel::MESSAGE_LIMIT) {
        cut.push(character);
    }
    cut.push('…');
    Cow::Owned(cut)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(plugin: &str, time_ms: i64, message: &str) -> DiagnosticRow {
        DiagnosticRow {
            plugin: Some(PluginRef::new(plugin)),
            plugin_label: plugin.to_owned(),
            view: None,
            phase: None,
            message: message.to_owned(),
            time_ms,
        }
    }

    #[test]
    fn rows_are_newest_first_with_later_input_first_on_ties() {
        let mut panel = DiagnosticsPanel::default();
        panel.set_rows(vec![
            row("a", 100, "first"),
            row("b", 300, "newest"),
            row("c", 100, "second"),
        ]);

        let messages: Vec<_> = panel
            .rows()
            .iter()
            .map(|row| row.message.as_str())
            .collect();
        assert_eq!(messages, vec!["newest", "second", "first"]);
    }

    #[test]
    fn retry_targets_are_distinct_and_in_newest_order() {
        let mut panel = DiagnosticsPanel::default();
        panel.set_rows(vec![
            row("a", 100, "a1"),
            row("b", 300, "b1"),
            row("a", 200, "a2"),
            DiagnosticRow {
                plugin: None,
                plugin_label: String::new(),
                view: None,
                phase: None,
                message: "no plugin".to_owned(),
                time_ms: 400,
            },
        ]);

        let targets = panel.retry_targets();
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].0.as_str(), "b");
        assert_eq!(targets[1].0.as_str(), "a");
    }

    #[test]
    fn the_panel_shows_at_most_500_rows() {
        let mut panel = DiagnosticsPanel::default();
        let rows = (0..700).map(|index| row("a", index, "m")).collect();
        panel.set_rows(rows);

        assert_eq!(panel.shown_rows().len(), DiagnosticsPanel::SHOWN);
        assert_eq!(panel.hidden_count(), 200);
        assert_eq!(older_text(200), "200 older diagnostics not shown");
    }

    #[test]
    fn messages_are_cut_at_1000_characters() {
        let short = "a".repeat(1_000);
        assert!(matches!(display_message(&short), Cow::Borrowed(_)));

        let long = "é".repeat(1_100);
        let shown = display_message(&long);
        assert_eq!(shown.chars().count(), 1_001);
        assert!(shown.ends_with('…'));
    }

    // Feature: view-primitives, Property 11: Diagnostics order and retry targets
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        #[test]
        fn order_and_retry_targets(
            rows in proptest::collection::vec((0usize..5, -20i64..20), 0..40),
        ) {
            let input: Vec<_> = rows
                .iter()
                .enumerate()
                .map(|(index, (plugin, time))| row(&format!("p{plugin}"), *time, &format!("row{index}")))
                .collect();
            let mut panel = DiagnosticsPanel::default();
            panel.set_rows(input.clone());

            // Ordering: descending time, later input first on ties.
            for pair in panel.rows().windows(2) {
                proptest::prop_assert!(pair[0].time_ms > pair[1].time_ms
                    || (pair[0].time_ms == pair[1].time_ms
                        && index_of(&input, &pair[1].message) < index_of(&input, &pair[0].message)));
            }

            let targets = panel.retry_targets();
            let mut expected = Vec::new();
            for row in panel.rows() {
                if let Some(plugin) = &row.plugin
                    && !expected.contains(&plugin.as_str())
                {
                    expected.push(plugin.as_str());
                }
            }
            let actual: Vec<_> = targets.iter().map(|(plugin, _)| plugin.as_str()).collect();
            proptest::prop_assert_eq!(actual, expected);
        }
    }

    fn index_of(rows: &[DiagnosticRow], message: &str) -> usize {
        rows.iter()
            .position(|row| row.message == message)
            .unwrap_or(usize::MAX)
    }
}
