//! Project_Events and their read-only diffs (Requirement 16).
//!
//! One short line per change, in Conversation order. A file edit takes the
//! model's `label` when it gave one of at most 60 characters, and otherwise the
//! change counts.

use ai_host::tools::project::args::clip_label;
use ai_host::tools::project::report::cap_diff;
use view_model::project::{ProjectEvent, ProjectEventKind};

/// The longest text one event carries.
pub const EVENT_TEXT_LIMIT: usize = 240;

/// When an event happened.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

/// `Plugin <id> created from the <starter> starter`.
pub fn created(id: &str, starter: &str, at: i64) -> ProjectEvent {
    event(
        ProjectEventKind::Created,
        format!("Plugin {id} created from the {starter} starter"),
        None,
        at,
    )
}

/// `Forked <source> as <id>`.
pub fn forked(source: &str, id: &str, at: i64) -> ProjectEvent {
    event(
        ProjectEventKind::Forked,
        format!("Forked {source} as {id}"),
        None,
        at,
    )
}

/// `Opened <id>`.
pub fn opened(id: &str, at: i64) -> ProjectEvent {
    event(ProjectEventKind::Opened, format!("Opened {id}"), None, at)
}

/// One Draft write, add, remove, rename or manifest change.
pub fn edited(
    kind: ProjectEventKind,
    path: &str,
    label: Option<&str>,
    added: usize,
    removed: usize,
    diff: Option<&str>,
    at: i64,
) -> ProjectEvent {
    let summary = clip_label(label)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("+{added} −{removed} lines"));
    let text = match kind {
        ProjectEventKind::Added => format!("Added {path}: {summary}"),
        ProjectEventKind::Removed => format!("Removed {path}: {summary}"),
        ProjectEventKind::Renamed => format!("Renamed {path}: {summary}"),
        ProjectEventKind::Manifest => format!("Manifest changed: {summary}"),
        _ => format!("Edited {path}: {summary}"),
    };
    event(kind, text, diff.map(cap_diff), at)
}

/// `Reloaded: <n> errors`.
pub fn reloaded(errors: usize, at: i64) -> ProjectEvent {
    event(
        ProjectEventKind::Reloaded,
        format!("Reloaded: {errors} errors"),
        None,
        at,
    )
}

/// `Preview: <n> columns, <m> rows`.
pub fn preview(columns: usize, rows: usize, at: i64) -> ProjectEvent {
    event(
        ProjectEventKind::Preview,
        format!("Preview: {columns} columns, {rows} rows"),
        None,
        at,
    )
}

/// `Saved`.
pub fn saved(at: i64) -> ProjectEvent {
    event(ProjectEventKind::Saved, "Saved".to_owned(), None, at)
}

/// `Reverted to the saved version`.
pub fn reverted(at: i64) -> ProjectEvent {
    event(
        ProjectEventKind::Reverted,
        "Reverted to the saved version".to_owned(),
        None,
        at,
    )
}

/// `Discarded the draft`.
pub fn discarded(at: i64) -> ProjectEvent {
    event(
        ProjectEventKind::Discarded,
        "Discarded the draft".to_owned(),
        None,
        at,
    )
}

fn event(kind: ProjectEventKind, text: String, diff: Option<String>, at: i64) -> ProjectEvent {
    ProjectEvent {
        kind,
        text: text.chars().take(EVENT_TEXT_LIMIT).collect(),
        diff,
        at_ms: at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_wins_and_long_labels_fall_back_to_counts() {
        let labelled = edited(
            ProjectEventKind::Edited,
            "views/table.lua",
            Some("add an Items column"),
            3,
            0,
            None,
            1,
        );
        assert_eq!(labelled.text, "Edited views/table.lua: add an Items column");

        let long = "x".repeat(61);
        let fallback = edited(
            ProjectEventKind::Edited,
            "views/table.lua",
            Some(&long),
            3,
            1,
            None,
            1,
        );
        assert_eq!(fallback.text, "Edited views/table.lua: +3 −1 lines");
    }

    #[test]
    fn a_diff_is_cut_to_four_kibibytes() {
        let diff = "x".repeat(10_000);
        let event = edited(
            ProjectEventKind::Edited,
            "init.lua",
            None,
            1,
            0,
            Some(&diff),
            1,
        );
        let diff = event.diff.expect("a diff");
        assert!(diff.len() <= ai_host::tools::project::report::RESULT_CAP);
    }

    #[test]
    fn every_creation_names_its_source() {
        assert_eq!(
            created("demo", "table", 0).text,
            "Plugin demo created from the table starter"
        );
        assert_eq!(forked("base", "copy", 0).text, "Forked base as copy");
        assert_eq!(opened("demo", 0).text, "Opened demo");
        assert_eq!(reloaded(2, 0).text, "Reloaded: 2 errors");
        assert_eq!(preview(4, 5, 0).text, "Preview: 4 columns, 5 rows");
    }
}
