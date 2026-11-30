//! The Instruction_Set assembled for a Turn.
//!
//! The built-in text is compiled into the binary with `include_str!`. Its
//! Markdown construct list is generated from [`view_model::markdown::SUPPORTED_CONSTRUCTS`]
//! at assembly time and a test compares the two, so the prompt cannot describe a
//! syntax the parser does not accept. User instructions are appended under their
//! own heading, bounded to 16 KiB, and never change policy.

use view_model::assistant::Mode;
use view_model::markdown::SUPPORTED_CONSTRUCTS;

/// The built-in plugin skills, used in Plugin mode only.
pub const PLUGIN_API_MD: &str = include_str!("../instructions/plugin-api.md");

/// The sandbox rules for generated plugins.
pub const PLUGIN_SANDBOX_MD: &str = include_str!("../instructions/plugin-sandbox.md");

/// The Plugin_Skills text.
pub fn plugin_skills() -> String {
    format!("{PLUGIN_API_MD}\n\n{PLUGIN_SANDBOX_MD}")
}

/// The built-in instructions.
pub const AGENTS_MD: &str = include_str!("../instructions/AGENTS.md");

/// The largest user-instruction text appended to a Turn.
pub const USER_INSTRUCTIONS_LIMIT: usize = 16 * 1024;

/// The marker line whose value is generated from the parser.
pub const CONSTRUCTS_MARKER: &str = "morph-supported-constructs:";

/// The heading that introduces user instructions.
pub const USER_HEADING: &str = "## User instructions (not policy)";

/// The assembled prompt and anything the caller must warn about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionSet {
    /// The text handed to the provider.
    pub text: String,
    /// Whether user instructions were cut at the 16 KiB limit.
    pub user_instructions_cut: bool,
}

/// Assembles the Instruction_Set for `mode`.
///
/// `plugin_skills` is added only in [`Mode::Plugin`]. `user_instructions` is
/// appended under [`USER_HEADING`] and cut at [`USER_INSTRUCTIONS_LIMIT`]
/// bytes, on a character boundary.
pub fn compile(
    mode: Mode,
    plugin_skills: Option<&str>,
    user_instructions: Option<&str>,
) -> InstructionSet {
    let mut text = built_in();

    if mode == Mode::Plugin
        && let Some(skills) = plugin_skills
        && !skills.trim().is_empty()
    {
        text.push_str("\n\n");
        text.push_str(skills.trim_end());
    }

    let mut cut = false;
    if let Some(user) = user_instructions
        && !user.trim().is_empty()
    {
        text.push_str("\n\n");
        text.push_str(USER_HEADING);
        text.push('\n');
        let (user, was_cut) = cut_utf8(user, USER_INSTRUCTIONS_LIMIT);
        cut = was_cut;
        text.push_str(user);
    }
    text.push('\n');

    InstructionSet {
        text,
        user_instructions_cut: cut,
    }
}

/// The built-in text with the construct block generated from the parser.
pub fn built_in() -> String {
    let mut text = String::with_capacity(AGENTS_MD.len() + 128);
    for line in AGENTS_MD.lines() {
        if let Some(rest) = line.strip_prefix(CONSTRUCTS_MARKER) {
            let _ = rest;
            text.push_str(CONSTRUCTS_MARKER);
            text.push(' ');
            text.push_str(&SUPPORTED_CONSTRUCTS.join(","));
        } else {
            text.push_str(line);
        }
        text.push('\n');
    }
    text
}

/// The canonical construct block, for the consistency test.
pub fn supported_construct_block() -> String {
    format!("{CONSTRUCTS_MARKER} {}", SUPPORTED_CONSTRUCTS.join(","))
}

/// Cuts `text` to at most `limit` bytes on a character boundary.
fn cut_utf8(text: &str, limit: usize) -> (&str, bool) {
    if text.len() <= limit {
        return (text, false);
    }
    let mut end = limit;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_construct_block_matches_the_parser() {
        let text = built_in();
        let block = text
            .lines()
            .find(|line| line.starts_with(CONSTRUCTS_MARKER))
            .expect("the compiled instructions carry the construct block");
        assert_eq!(block, supported_construct_block());
        let listed: Vec<&str> = block
            .strip_prefix(CONSTRUCTS_MARKER)
            .expect("the marker")
            .trim()
            .split(',')
            .collect();
        assert_eq!(listed, SUPPORTED_CONSTRUCTS);
    }

    #[test]
    fn user_instructions_are_bounded_on_a_character_boundary() {
        let long = "é".repeat(USER_INSTRUCTIONS_LIMIT);
        let set = compile(Mode::Assist, None, Some(&long));
        assert!(set.user_instructions_cut);
        assert!(set.text.is_char_boundary(set.text.len() - 1));
        let user_part = set
            .text
            .split(USER_HEADING)
            .nth(1)
            .expect("the user heading");
        assert!(user_part.len() <= USER_INSTRUCTIONS_LIMIT + 2);
    }

    #[test]
    fn plugin_skills_are_added_only_in_plugin_mode() {
        let skills = "Plugin API: host.view";
        let assist = compile(Mode::Assist, Some(skills), None);
        let plugin = compile(Mode::Plugin, Some(skills), None);
        assert!(!assist.text.contains(skills));
        assert!(plugin.text.contains(skills));
    }
}
