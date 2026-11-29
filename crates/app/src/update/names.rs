//! The pre-filled New-folder name and its retry sequence (design "New folder
//! and rename", PD-4).
//!
//! The name is chosen against the Shell_Entry_List's location entries, hidden
//! ones included, exactly as view.md §4.5 asks (Requirement 18.1).

use view_host::LocationPath;
use view_host::frame::dialog::new_folder_name;

/// How many `create_dir` attempts the prefilled name may walk (PD-4).
pub const ATTEMPTS: u64 = 99;

/// The candidate names the New-folder dialog walks, the first one free.
///
/// The first entry is the name `new_folder_name` chose, so it never collides
/// with an existing name; the rest are the following numbered names, so an
/// `AlreadyExists` from a race retries with the next free one
/// (Requirements 18.1, 18.3).
#[must_use]
pub fn candidates(existing: impl IntoIterator<Item = String>) -> Vec<String> {
    let existing: Vec<String> = existing.into_iter().collect();
    let first = new_folder_name(
        existing.iter().map(String::as_str),
        LocationPath::host_style(),
    );
    let start = index_of(&first);
    (start..start + ATTEMPTS).map(name).collect()
}

/// The name at one position of the sequence.
#[must_use]
pub fn name(number: u64) -> String {
    if number <= 1 {
        "New folder".to_owned()
    } else {
        format!("New folder ({number})")
    }
}

/// The position `new_folder_name` returned.
fn index_of(first: &str) -> u64 {
    if first == "New folder" {
        return 1;
    }
    first
        .strip_prefix("New folder (")
        .and_then(|rest| rest.strip_suffix(')'))
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(1)
}
