//! Plain state of a Plugin_Project and its Project_Events.
//!
//! The Panel, the Shell and `ai-host` share these values without any of them
//! depending on another. The full landing and header DTOs arrive with the
//! workspace screens; the event types are needed at CP1 because the transcript
//! stores them.

/// Where a plugin comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluginOrigin {
    /// Found in a Bundled_Directory; read-only.
    Bundled,
    /// A plugin the user wrote.
    Yours,
    /// A plugin a Plugin_Project created.
    Generated,
}

impl PluginOrigin {
    /// The badge text.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Bundled => "Bundled",
            Self::Yours => "Yours",
            Self::Generated => "Generated",
        }
    }
}

/// How a Plugin_Project relates to its Saved_Plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProjectStatus {
    /// The project was never saved.
    Draft,
    /// The Draft and the Saved_Plugin are the same.
    Saved,
    /// The Draft differs from the Saved_Plugin.
    UnsavedChanges,
}

impl ProjectStatus {
    /// The header's text.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Draft => "Draft",
            Self::Saved => "Saved",
            Self::UnsavedChanges => "Unsaved changes",
        }
    }
}

/// How a plugin's load went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluginLoad {
    /// The worker has not answered yet.
    Loading,
    /// The plugin loaded and offers its views.
    Loaded,
    /// The load failed; the diagnostics say why.
    Failed,
}

impl PluginLoad {
    /// The status text.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Loading => "Loading",
            Self::Loaded => "Loaded",
            Self::Failed => "Failed",
        }
    }
}

/// A Starter a new plugin can begin from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Starter {
    /// A `ui.table` with name, size, kind and modified.
    Table,
    /// A `ui.tree` with the same columns.
    Tree,
    /// A `ui.grid` titled by name.
    Grid,
    /// A `ui.cards` with name, size and modified.
    Cards,
    /// A `ui.column` with one `ui.text`.
    Blank,
    /// The Projects_Example: branch, commit, last commit and dirty state.
    Projects,
}

impl Starter {
    /// The starter's directory name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::Tree => "tree",
            Self::Grid => "grid",
            Self::Cards => "cards",
            Self::Blank => "blank",
            Self::Projects => "projects",
        }
    }
}

/// What one Project_Event records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProjectEventKind {
    /// The project was created from a Starter.
    Created,
    /// The project was forked from another plugin.
    Forked,
    /// An existing plugin's project was opened.
    Opened,
    /// A Draft file changed.
    Edited,
    /// A Draft file was added.
    Added,
    /// A Draft file was removed.
    Removed,
    /// A Draft file was renamed.
    Renamed,
    /// The manifest changed.
    Manifest,
    /// A Draft_Reload finished.
    Reloaded,
    /// A preview ran.
    Preview,
    /// The Draft was saved.
    Saved,
    /// The Draft was reverted to the Saved_Plugin.
    Reverted,
    /// The project was discarded.
    Discarded,
}

/// One Project_Event row of the transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectEvent {
    /// What happened.
    pub kind: ProjectEventKind,
    /// The one-line text.
    pub text: String,
    /// The read-only unified diff, when the event is an edit.
    pub diff: Option<String>,
    /// When it happened, in milliseconds since the Unix epoch.
    pub at_ms: i64,
}

/// One row of the Plugin_Landing list (Requirement 13.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRow {
    /// The plugin id.
    pub id: String,
    /// The display name.
    pub name: String,
    /// The manifest `description`, when the plugin declares one.
    pub description: Option<String>,
    /// Where it comes from.
    pub origin: PluginOrigin,
    /// How its load went.
    pub load: PluginLoad,
    /// The view titles.
    pub view_titles: Vec<String>,
    /// Whether a Draft exists for it.
    pub has_draft: bool,
    /// Whether its Draft has never been saved, so the row warns about it.
    pub unsaved: bool,
    /// The Permissions it declares, and whether each is granted.
    pub permissions: Vec<PermissionRow>,
}

/// One Permission on a Plugin_Landing row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionRow {
    /// The Permission's manifest name.
    pub permission: String,
    /// The text a card shows.
    pub description: String,
    /// Whether it is granted, waits for the user, or was denied.
    pub state: PermissionState,
}

/// The state of one Permission on a row or a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionState {
    /// The user (or a bundled declaration) granted it.
    Granted,
    /// The plugin declares it and no grant exists.
    Pending,
    /// The user denied it in the open project.
    Denied,
}

/// The project header (Requirement 15.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectHeader {
    /// The plugin id.
    pub id: String,
    /// The display name.
    pub name: String,
    /// Draft, Saved or Unsaved changes.
    pub status: ProjectStatus,
    /// How many errors the newest reload reported.
    pub errors: usize,
    /// Whether Revert is available.
    pub ever_saved: bool,
}

/// The fixed Starter_Prompts of Requirement 14.1, in display order.
pub const STARTER_PROMPTS: [&str; 7] = [
    "Group files by type",
    "Show images as a grid",
    "Extract data from these spreadsheets",
    "Show folder item counts",
    "Show documents with their titles and page counts",
    "Make cards for each subfolder",
    "Show my projects with branch, last commit and dirty state",
];

/// Derives a plugin id from a display name (Requirement 13.6).
pub fn derive_id(name: &str, taken: &std::collections::BTreeSet<String>) -> String {
    let mut base = String::new();
    let mut last_dash = false;
    for character in name.chars().flat_map(char::to_lowercase) {
        if character.is_ascii_lowercase() || character.is_ascii_digit() {
            base.push(character);
            last_dash = false;
        } else if !last_dash {
            base.push('-');
            last_dash = true;
        }
    }
    let base = base.trim_matches('-').to_owned();
    let base = if base.is_empty() {
        "plugin".to_owned()
    } else {
        base
    };
    if !taken.contains(&base) {
        return cut_id(&base, 64);
    }
    let mut n = 2u32;
    loop {
        let suffix = format!("-{n}");
        let cut = cut_id(&base, 64 - suffix.len());
        let candidate = format!("{cut}{suffix}");
        if !taken.contains(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// `<source>-copy`, or the first free `<source>-copy-<n>` (Requirement 13.5).
pub fn fork_id(source: &str, taken: &std::collections::BTreeSet<String>) -> String {
    let base = format!("{source}-copy");
    if !taken.contains(&base) {
        return cut_id(&base, 64);
    }
    let mut n = 2u32;
    loop {
        let suffix = format!("-{n}");
        let candidate = format!("{}{}", cut_id(&base, 64 - suffix.len()), suffix);
        if !taken.contains(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

fn cut_id(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;

    use super::*;

    /// Whether `id` matches plugin.md §5.2, for the id tests.
    fn assistant_plugin_id_valid(id: &str) -> bool {
        let count = id.chars().count();
        (1..=64).contains(&count)
            && !id.starts_with('-')
            && !id.ends_with('-')
            && id.chars().all(|character| {
                character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
            })
    }

    #[test]
    fn a_name_becomes_a_plugin_id() {
        let taken = BTreeSet::new();
        assert_eq!(derive_id("Bills View", &taken), "bills-view");
        assert_eq!(derive_id("  --Hello, World!  ", &taken), "hello-world");
        assert_eq!(derive_id("", &taken), "plugin");
        assert_eq!(derive_id("!!!", &taken), "plugin");
    }

    #[test]
    fn a_taken_id_gets_the_smallest_suffix() {
        let mut taken = BTreeSet::new();
        taken.insert("bills".to_owned());
        assert_eq!(derive_id("Bills", &taken), "bills-2");
        taken.insert("bills-2".to_owned());
        assert_eq!(derive_id("Bills", &taken), "bills-3");
    }

    #[test]
    fn a_fork_id_is_copy_or_the_first_free_copy() {
        let mut taken = BTreeSet::new();
        assert_eq!(fork_id("notes", &taken), "notes-copy");
        taken.insert("notes-copy".to_owned());
        assert_eq!(fork_id("notes", &taken), "notes-copy-2");
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        // Feature: plugin-mode, Property 5: Plugin ids, plugin paths and Tool arguments decode only when valid
        #[test]
        fn every_derived_id_is_valid_and_free(
            name in any::<String>(),
            extra in prop::collection::vec("[a-z0-9-]{1,20}", 0..5),
        ) {
            let taken: BTreeSet<String> = extra.into_iter().collect();
            let id = derive_id(&name, &taken);
            prop_assert!(id.len() <= 64);
            prop_assert!(assistant_plugin_id_valid(&id));
            prop_assert!(!taken.contains(&id));
        }

        // Feature: plugin-mode, Property 5: Plugin ids, plugin paths and Tool arguments decode only when valid
        #[test]
        fn every_fork_id_is_valid_and_free(
            source in "[a-z0-9][a-z0-9-]{0,40}",
            extra in prop::collection::vec("[a-z0-9-]{1,20}", 0..5),
        ) {
            let taken: BTreeSet<String> = extra.into_iter().collect();
            let id = fork_id(&source, &taken);
            prop_assert!(id.len() <= 64);
            prop_assert!(assistant_plugin_id_valid(&id));
            prop_assert!(!taken.contains(&id));
        }
    }
}
