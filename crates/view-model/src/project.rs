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
