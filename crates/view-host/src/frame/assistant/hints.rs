//! The example text the empty composer shows.
//!
//! Each example is a task the assistant supports in the current mode. One is
//! picked per conversation, so a new chat shows a different one. The choice
//! depends only on the conversation count and a per-process seed, never on
//! the draw, so the text does not change while the user looks at it.

use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use view_model::assistant::Mode;
use view_model::project::STARTER_PROMPTS;

use crate::frame::state::FrameState;

/// Assist examples: reading and organising the current folder.
const ASSIST: [&str; 6] = [
    "Find the largest files in this folder",
    "Sort these files into folders by type",
    "What is in the selected file?",
    "List the files I changed this week",
    "Which files here look like duplicates?",
    "Create a folder called Archive and move the old files into it",
];

/// Plugin examples while a plugin is open for editing.
const EDIT: [&str; 5] = [
    "Add a column for the modified date",
    "Show item counts for folders",
    "Group the rows by file type",
    "Make the size column easier to read",
    "Colour files older than a year",
];

/// A per-process value, so the first example differs between launches.
fn seed() -> u64 {
    static SEED: OnceLock<u64> = OnceLock::new();
    *SEED.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| u64::from(elapsed.subsec_nanos()))
    })
}

/// Spreads `value` so that consecutive inputs pick unrelated entries.
const fn scramble(value: u64) -> u64 {
    let mixed = value.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    mixed ^ (mixed >> 29)
}

fn pick(list: &'static [&'static str], key: u64) -> &'static str {
    let index = scramble(seed() ^ key) % list.len() as u64;
    list[index as usize]
}

/// The placeholder of the empty composer for the current mode and project.
#[must_use]
pub(crate) fn placeholder(state: &FrameState) -> &'static str {
    let key = state.assistant.chat.conversation_count();
    match state.assistant.chat.mode() {
        Mode::Assist => pick(&ASSIST, key),
        Mode::Plugin if state.assistant.project.is_some() => pick(&EDIT, key),
        Mode::Plugin => pick(&STARTER_PROMPTS, key),
    }
}
