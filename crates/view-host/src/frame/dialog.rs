//! The dialog model: requests, the four dialogs and their pure helpers.

use std::collections::HashSet;
use std::ops::Range;

use iced::widget::text_input::Value;
use view_model::format::{count as item_count, group_digits};

use crate::frame::state::PathStyle;

/// What the application asks the frame to ask the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogRequest {
    /// Create a folder with a prefilled name.
    NewFolder {
        /// The prefilled name.
        name: String,
    },
    /// Create an empty file with a prefilled name.
    NewFile {
        /// The prefilled name.
        name: String,
    },
    /// Rename an entry.
    Rename {
        /// The current name.
        name: String,
        /// Whether the entry is a folder.
        is_folder: bool,
    },
    /// Confirm a permanent delete.
    DeletePermanently {
        /// How many items go.
        count: u64,
        /// The names to show, at most three are kept.
        names: Vec<String>,
    },
    /// Confirm a permanent delete because the location has no Trash.
    NoTrash {
        /// How many items go.
        count: u64,
        /// The names to show, at most three are kept.
        names: Vec<String>,
    },
    /// Confirm that a view may open a link (Requirement 37.5).
    OpenUri {
        /// The plugin's display name.
        plugin_name: String,
        /// The URI, which passed every check.
        uri: String,
    },
    /// Confirm that a view may open an entry with the user's application
    /// (Requirement 49.5).
    OpenWith {
        /// The plugin's display name.
        plugin_name: String,
        /// The entry's display name.
        entry_name: String,
        /// The application's display name.
        display: String,
        /// The application's program path, as text.
        program: String,
    },
    /// Confirm that a plugin may use a Permission (Requirement 47.6).
    GrantPermission {
        /// The plugin id.
        plugin: String,
        /// The Permission's manifest name.
        permission: String,
        /// The text that says what the Permission allows.
        description: String,
    },
}

/// One open dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dialog {
    /// The New_Folder_Dialog.
    NewFolder(NameDialog),
    /// The new-file dialog.
    NewFile(NameDialog),
    /// The Rename_Dialog.
    Rename(NameDialog),
    /// The Delete_Dialog.
    DeletePermanently(ConfirmDialog),
    /// The No_Trash_Dialog.
    NoTrash(ConfirmDialog),
    /// The dialog that asks before a link is opened.
    OpenUri(OpenUriDialog),
    /// The dialog that asks before an entry is opened with an application.
    OpenWith(OpenWithDialog),
    /// The dialog that asks before a Permission is granted.
    GrantPermission(GrantDialog),
}

/// The state of the dialog that asks before a link is opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenUriDialog {
    /// The plugin's display name.
    pub plugin_name: String,
    /// The full URI.
    pub uri: String,
    /// The inline error, when the last submission was rejected.
    pub error: Option<String>,
    /// Whether a request is in flight.
    pub pending: bool,
}

/// The state of the dialog that asks before an entry is opened with an
/// application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWithDialog {
    /// The plugin's display name.
    pub plugin_name: String,
    /// The entry's display name.
    pub entry_name: String,
    /// The application's display name.
    pub display: String,
    /// The application's program path.
    pub program: String,
    /// The inline error, when the last submission was rejected.
    pub error: Option<String>,
    /// Whether a request is in flight.
    pub pending: bool,
}

/// The state of the dialog that asks before a Permission is granted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantDialog {
    /// The plugin id.
    pub plugin: String,
    /// The Permission's manifest name.
    pub permission: String,
    /// The text that says what the Permission allows.
    pub description: String,
    /// The inline error, when the last submission was rejected.
    pub error: Option<String>,
    /// Whether a request is in flight.
    pub pending: bool,
}

/// The state of a name dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameDialog {
    /// The name field's text.
    pub text: String,
    /// The name the entry had, for Rename.
    pub original: Option<String>,
    /// The inline error, when the last submission was rejected.
    pub error: Option<String>,
    /// Whether a request is in flight.
    pub pending: bool,
}

/// The state of a confirmation dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmDialog {
    /// How many items go.
    pub count: u64,
    /// The names to show, at most three.
    pub names: Vec<String>,
    /// The inline error, when the last submission was rejected.
    pub error: Option<String>,
    /// Whether a request is in flight.
    pub pending: bool,
}

/// A message from a dialog's widgets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogMessage {
    /// The name field changed.
    NameChanged(String),
    /// The dialog was submitted.
    Submit,
    /// The dialog was cancelled.
    Cancel,
}

impl Dialog {
    /// Builds the dialog for a request, cutting delete names to three.
    pub fn from_request(request: DialogRequest) -> Self {
        match request {
            DialogRequest::NewFile { name } => Self::NewFile(NameDialog {
                text: name,
                original: None,
                error: None,
                pending: false,
            }),
            DialogRequest::NewFolder { name } => Self::NewFolder(NameDialog {
                text: name,
                original: None,
                error: None,
                pending: false,
            }),
            DialogRequest::Rename { name, .. } => Self::Rename(NameDialog {
                text: name.clone(),
                original: Some(name),
                error: None,
                pending: false,
            }),
            DialogRequest::DeletePermanently { count, names } => {
                Self::DeletePermanently(ConfirmDialog {
                    count,
                    names: names.into_iter().take(3).collect(),
                    error: None,
                    pending: false,
                })
            }
            DialogRequest::NoTrash { count, names } => Self::NoTrash(ConfirmDialog {
                count,
                names: names.into_iter().take(3).collect(),
                error: None,
                pending: false,
            }),
            DialogRequest::OpenUri { plugin_name, uri } => Self::OpenUri(OpenUriDialog {
                plugin_name,
                uri,
                error: None,
                pending: false,
            }),
            DialogRequest::OpenWith {
                plugin_name,
                entry_name,
                display,
                program,
            } => Self::OpenWith(OpenWithDialog {
                plugin_name,
                entry_name,
                display,
                program,
                error: None,
                pending: false,
            }),
            DialogRequest::GrantPermission {
                plugin,
                permission,
                description,
            } => Self::GrantPermission(GrantDialog {
                plugin,
                permission,
                description,
                error: None,
                pending: false,
            }),
        }
    }

    /// The card's title.
    pub fn title(&self) -> String {
        match self {
            Self::NewFolder(_) => "New folder".to_owned(),
            Self::NewFile(_) => "New file".to_owned(),
            Self::Rename(_) => "Rename".to_owned(),
            Self::DeletePermanently(confirm) => delete_title(confirm.count, &confirm.names),
            Self::NoTrash(_) => no_trash_title().to_owned(),
            Self::OpenUri(_) => "Open link?".to_owned(),
            Self::OpenWith(open) => open_with_title(&open.display),
            Self::GrantPermission(grant) => grant_title(&grant.plugin),
        }
    }

    /// The confirm button's label.
    pub fn confirm_label(&self) -> &'static str {
        match self {
            Self::NewFolder(_) | Self::NewFile(_) => "Create",
            Self::Rename(_) => "Rename",
            Self::DeletePermanently(_) | Self::NoTrash(_) => "Delete permanently",
            Self::OpenUri(_) | Self::OpenWith(_) => "Open",
            Self::GrantPermission(_) => "Grant",
        }
    }

    /// Whether this is a name dialog.
    pub fn is_name(&self) -> bool {
        matches!(
            self,
            Self::NewFolder(_) | Self::NewFile(_) | Self::Rename(_)
        )
    }

    /// Whether this is a delete dialog.
    pub fn is_delete(&self) -> bool {
        matches!(self, Self::DeletePermanently(_) | Self::NoTrash(_))
    }

    /// The name dialog, when this is one.
    pub fn name(&self) -> Option<&NameDialog> {
        match self {
            Self::NewFolder(name) | Self::NewFile(name) | Self::Rename(name) => Some(name),
            _ => None,
        }
    }

    /// The name dialog mutably, when this is one.
    pub fn name_mut(&mut self) -> Option<&mut NameDialog> {
        match self {
            Self::NewFolder(name) | Self::NewFile(name) | Self::Rename(name) => Some(name),
            _ => None,
        }
    }

    /// The pending flag, for every dialog kind.
    pub fn pending(&self) -> bool {
        match self {
            Self::NewFolder(name) | Self::NewFile(name) | Self::Rename(name) => name.pending,
            Self::DeletePermanently(confirm) | Self::NoTrash(confirm) => confirm.pending,
            Self::OpenUri(open) => open.pending,
            Self::OpenWith(open) => open.pending,
            Self::GrantPermission(grant) => grant.pending,
        }
    }

    /// Sets the inline error on either dialog kind.
    pub fn set_error(&mut self, error: Option<String>) {
        match self {
            Self::NewFolder(name) | Self::NewFile(name) | Self::Rename(name) => name.error = error,
            Self::DeletePermanently(confirm) | Self::NoTrash(confirm) => {
                confirm.error = error;
            }
            Self::OpenUri(open) => open.error = error,
            Self::OpenWith(open) => open.error = error,
            Self::GrantPermission(grant) => grant.error = error,
        }
    }

    /// Marks the dialog pending or not.
    pub fn set_pending(&mut self, pending: bool) {
        match self {
            Self::NewFolder(name) | Self::NewFile(name) | Self::Rename(name) => {
                name.pending = pending
            }
            Self::DeletePermanently(confirm) | Self::NoTrash(confirm) => {
                confirm.pending = pending;
            }
            Self::OpenUri(open) => open.pending = pending,
            Self::OpenWith(open) => open.pending = pending,
            Self::GrantPermission(grant) => grant.pending = pending,
        }
    }
}

/// Whether the confirm control is enabled.
pub fn confirm_enabled(dialog: &Dialog) -> bool {
    if dialog.pending() {
        return false;
    }

    match dialog {
        Dialog::NewFolder(name) | Dialog::NewFile(name) | Dialog::Rename(name) => {
            !name.text.trim().is_empty()
        }
        Dialog::DeletePermanently(_)
        | Dialog::NoTrash(_)
        | Dialog::OpenUri(_)
        | Dialog::OpenWith(_)
        | Dialog::GrantPermission(_) => true,
    }
}

/// The first free `New folder` candidate.
///
/// Windows compares names case-insensitively, by Unicode lowercase per
/// character; Unix compares them exactly.
pub fn new_folder_name<'a>(
    existing: impl IntoIterator<Item = &'a str>,
    style: PathStyle,
) -> String {
    let existing: HashSet<String> = existing
        .into_iter()
        .map(|name| compare_key(name, style))
        .collect();

    let candidate = |n: u64| -> String {
        if n == 1 {
            "New folder".to_owned()
        } else {
            // Ungrouped digits, as Requirement 13.1 specifies: the name is a
            // filesystem label, not a count the formatter groups.
            format!("New folder ({n})")
        }
    };

    for n in 1..=9_999u64 {
        let name = candidate(n);
        if !existing.contains(&compare_key(&name, style)) {
            return name;
        }
    }

    "New folder".to_owned()
}

fn compare_key(name: &str, style: PathStyle) -> String {
    match style {
        PathStyle::Unix => name.to_owned(),
        PathStyle::Windows => name.chars().flat_map(char::to_lowercase).collect(),
    }
}

/// The byte range to preselect in a rename field.
pub fn stem_range(name: &str, is_folder: bool) -> Range<usize> {
    if is_folder {
        return 0..name.len();
    }

    match name.rfind('.') {
        Some(index) if index > 0 && index < name.len().saturating_sub(1) => 0..index,
        _ => 0..name.len(),
    }
}

/// Converts a byte range into `text_input::Value` grapheme positions.
pub fn grapheme_range(text: &str, bytes: Range<usize>) -> (usize, usize) {
    let (start, end) = if bytes.start <= bytes.end {
        (bytes.start, bytes.end)
    } else {
        (bytes.end, bytes.start)
    };
    let start = floor_boundary(text, start.min(text.len()));
    let end = floor_boundary(text, end.min(text.len()));

    (
        Value::new(&text[..start]).len(),
        Value::new(&text[..end]).len(),
    )
}

fn floor_boundary(text: &str, mut index: usize) -> usize {
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// The Delete_Dialog title.
pub fn delete_title(count: u64, names: &[String]) -> String {
    if count == 1
        && let Some(name) = names.first()
    {
        return format!("Delete \"{name}\" permanently?");
    }

    format!("Delete {} permanently?", item_count(count, "item"))
}

/// The title of the dialog that asks before an entry is opened with an
/// application.
pub fn open_with_title(display: &str) -> String {
    format!("Open in {display}?")
}

/// The title of the dialog that asks before a Permission is granted.
pub fn grant_title(plugin: &str) -> String {
    format!("Allow {plugin} to use a Permission?")
}

/// The No_Trash_Dialog title.
pub fn no_trash_title() -> &'static str {
    "This location has no Trash"
}

/// The No_Trash_Dialog question.
pub fn no_trash_question(count: u64, names: &[String]) -> String {
    if count == 1
        && let Some(name) = names.first()
    {
        return format!("Delete \"{name}\" permanently instead?");
    }

    format!("Delete {} permanently instead?", item_count(count, "item"))
}

/// The first three names followed by `and <k> more` when more exist.
pub fn listed_names(count: u64, names: &[String]) -> Vec<String> {
    let mut listed: Vec<String> = names.iter().take(3).cloned().collect();
    let hidden = count.saturating_sub(listed.len() as u64);
    if hidden > 0 {
        listed.push(format!("and {} more", group_digits(hidden)));
    }
    listed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn stem_ranges_match_the_story_examples() {
        assert_eq!(stem_range("report.pdf", false), 0..6);
        assert_eq!(stem_range("archive.tar.gz", false), 0..11);
        assert_eq!(stem_range(".bashrc", false), 0..7);
        assert_eq!(stem_range("file.", false), 0..5);
        assert_eq!(stem_range("README", false), 0..6);
        assert_eq!(stem_range("photos.2024", true), 0..11);
        assert_eq!(stem_range("", false), 0..0);
    }

    #[test]
    fn grapheme_ranges_handle_multibyte_stems() {
        let name = "éé.pdf";
        let bytes = stem_range(name, false);
        assert_eq!(grapheme_range(name, bytes), (0, 2));

        let emoji = "🙂🙂.txt";
        assert_eq!(grapheme_range(emoji, stem_range(emoji, false)), (0, 2));

        // The whole name for a folder.
        assert_eq!(grapheme_range(name, stem_range(name, true)), (0, 6));
    }

    #[test]
    fn new_folder_names_are_fresh_examples() {
        assert_eq!(
            new_folder_name(Vec::<&str>::new(), PathStyle::Unix),
            "New folder"
        );
        assert_eq!(
            new_folder_name(["New folder"], PathStyle::Unix),
            "New folder (2)"
        );
        assert_eq!(
            new_folder_name(["New folder", "New folder (2)"], PathStyle::Unix),
            "New folder (3)"
        );
        assert_eq!(
            new_folder_name(["new folder"], PathStyle::Windows),
            "New folder (2)"
        );
        // Unix is case-sensitive.
        assert_eq!(
            new_folder_name(["new folder"], PathStyle::Unix),
            "New folder"
        );
    }

    #[test]
    fn every_candidate_taken_returns_new_folder() {
        let mut existing = Vec::new();
        existing.push("New folder".to_owned());
        for n in 2..=9_999u64 {
            existing.push(format!("New folder ({n})"));
        }
        let borrowed: Vec<&str> = existing.iter().map(String::as_str).collect();
        assert_eq!(new_folder_name(borrowed, PathStyle::Unix), "New folder");
    }

    #[test]
    fn candidates_use_ungrouped_digits() {
        // Requirement 13.1 says `New folder (n)`; the count formatter's
        // grouping never applies to a filesystem label.
        let taken: Vec<String> = (1..=999u64)
            .map(|n| {
                if n == 1 {
                    "New folder".to_owned()
                } else {
                    format!("New folder ({n})")
                }
            })
            .collect();
        let borrowed: Vec<&str> = taken.iter().map(String::as_str).collect();
        assert_eq!(
            new_folder_name(borrowed, PathStyle::Unix),
            "New folder (1000)"
        );

        let four_digits: Vec<String> = (1..=9_999u64)
            .map(|n| {
                if n == 1 {
                    "New folder".to_owned()
                } else {
                    format!("New folder ({n})")
                }
            })
            .collect();
        let borrowed: Vec<&str> = four_digits.iter().map(String::as_str).collect();
        assert_eq!(new_folder_name(borrowed, PathStyle::Unix), "New folder");
    }

    #[test]
    fn delete_titles_and_lists() {
        assert_eq!(
            delete_title(1, &names(&["report.pdf"])),
            "Delete \"report.pdf\" permanently?"
        );
        assert_eq!(
            delete_title(1_234, &names(&["a"])),
            "Delete 1,234 items permanently?"
        );
        assert_eq!(no_trash_title(), "This location has no Trash");
        assert_eq!(
            no_trash_question(1, &names(&["a"])),
            "Delete \"a\" permanently instead?"
        );
        assert_eq!(
            no_trash_question(1_234, &names(&["a"])),
            "Delete 1,234 items permanently instead?"
        );
        assert_eq!(
            listed_names(5, &names(&["a", "b", "c", "d"])),
            names(&["a", "b", "c", "and 2 more"])
        );
        assert_eq!(listed_names(2, &names(&["a", "b"])), names(&["a", "b"]));
    }

    #[test]
    fn confirm_enabled_follows_pending_and_empty() {
        let mut dialog = Dialog::NewFolder(NameDialog {
            text: "  ".to_owned(),
            original: None,
            error: None,
            pending: false,
        });
        assert!(!confirm_enabled(&dialog));
        dialog.name_mut().expect("name dialog").text = "x".to_owned();
        assert!(confirm_enabled(&dialog));
        dialog.set_pending(true);
        assert!(!confirm_enabled(&dialog));

        let delete = Dialog::DeletePermanently(ConfirmDialog {
            count: 1,
            names: names(&["a"]),
            error: None,
            pending: false,
        });
        assert!(confirm_enabled(&delete));
    }

    // Feature: view-primitives, Property 7: Rename preselection is a valid prefix
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        #[test]
        fn rename_preselection_is_a_valid_prefix(
            name in ".*",
            is_folder in proptest::prelude::any::<bool>(),
        ) {
            let range = stem_range(&name, is_folder);
            proptest::prop_assert_eq!(range.start, 0);
            proptest::prop_assert!(range.end <= name.len());
            proptest::prop_assert!(name.is_char_boundary(range.end));
            proptest::prop_assert!(name.is_empty() || range.end > 0);

            let (start, end) = grapheme_range(&name, range.clone());
            proptest::prop_assert!(start <= end);
            let total = Value::new(&name).len();
            proptest::prop_assert!(end <= total);

            if is_folder {
                proptest::prop_assert_eq!(range.end, name.len());
            } else {
                match name.rfind('.') {
                    Some(index) if index > 0 && index < name.len().saturating_sub(1) => {
                        proptest::prop_assert_eq!(range.end, index);
                    }
                    _ => proptest::prop_assert_eq!(range.end, name.len()),
                }
            }
        }
    }

    // Feature: view-primitives, Property 8: New folder names are fresh
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        #[test]
        fn new_folder_names_are_fresh(
            taken in proptest::collection::vec(0u64..9_999, 0..30),
            windows in proptest::prelude::any::<bool>(),
        ) {
            let style = if windows { PathStyle::Windows } else { PathStyle::Unix };
            let existing: Vec<String> = taken
                .iter()
                .map(|n| {
                    if *n == 0 {
                        "New folder".to_owned()
                    } else {
                        format!("New folder ({})", n + 1)
                    }
                })
                .collect();
            let borrowed: Vec<&str> = existing.iter().map(String::as_str).collect();
            let chosen = new_folder_name(borrowed, style);
            proptest::prop_assert!(!existing.iter().any(|name| compare_key(name, style) == compare_key(&chosen, style)));

            // No smaller candidate is free.
            let mut n = 1u64;
            while n <= 9_999 {
                let candidate = if n == 1 {
                    "New folder".to_owned()
                } else {
                    format!("New folder ({n})")
                };
                if compare_key(&candidate, style) == compare_key(&chosen, style) {
                    break;
                }
                // Every earlier candidate must be taken.
                proptest::prop_assert!(existing.iter().any(|name| compare_key(name, style) == compare_key(&candidate, style)));
                n += 1;
            }
        }
    }
}
