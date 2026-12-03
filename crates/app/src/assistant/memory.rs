//! What the assistant already found out in this conversation, and whether it
//! still holds.
//!
//! The model's history is text only, so a tool result vanishes after the turn
//! that made it and the model asks again. This keeps a short record of each
//! metadata result (listings, totals, searches, stats) so the next turn can
//! show it, marked `unchanged` or `changed`. Two things mark it changed: the
//! change journal, which hears the folder watcher and every plan the assistant
//! runs, and a fresh look at the folder's modified time, which the runner takes
//! at the start of the turn. File contents are never kept: showing them again
//! would send them to the provider again.

use std::path::{Path, PathBuf};

/// The metadata tools whose results are kept.
pub const REMEMBERED_TOOLS: &[&str] = &["list_folder", "stat", "find", "summarize"];

/// The most results kept; the oldest go first.
const MAX_ENTRIES: usize = 16;

/// The most bytes of one result kept.
const MAX_TEXT: usize = 1_400;

/// The most changes the journal keeps before it drops the oldest.
const MAX_JOURNAL: usize = 512;

/// One kept result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remembered {
    /// The journal position when it was kept.
    pub seq: u64,
    /// The tool.
    pub tool: String,
    /// The tool's arguments, without the step label.
    pub args: String,
    /// The folder or file the result is about.
    pub path: PathBuf,
    /// Whether hidden entries were shown when it was taken.
    pub show_hidden: bool,
    /// The folder's modified time when it was taken, if it could be read.
    pub modified_ms: Option<i64>,
    /// When it was kept, in milliseconds since the Unix epoch.
    pub at_ms: i64,
    /// The result, cut to a few lines.
    pub text: String,
}

/// The kept results and the journal of changes since.
#[derive(Debug, Default)]
pub struct Memory {
    entries: Vec<Remembered>,
    seq: u64,
    changes: Vec<(u64, PathBuf)>,
}

impl Memory {
    /// Forgets everything, as a new conversation starts.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.changes.clear();
    }

    /// Records that something at `path` changed, or may have.
    pub fn note_change(&mut self, path: &Path) {
        self.seq += 1;
        self.changes.push((self.seq, path.to_path_buf()));
        if self.changes.len() > MAX_JOURNAL {
            let excess = self.changes.len() - MAX_JOURNAL;
            self.changes.drain(..excess);
        }
    }

    /// Keeps a result, replacing an older one of the same call.
    pub fn remember(&mut self, mut entry: Remembered) {
        entry.seq = self.seq;
        entry.text = shorten(&entry.text, MAX_TEXT);
        self.entries.retain(|kept| {
            !(kept.tool == entry.tool && kept.path == entry.path && kept.args == entry.args)
        });
        self.entries.push(entry);
        if self.entries.len() > MAX_ENTRIES {
            self.entries.remove(0);
        }
    }

    /// The kept results, oldest first.
    pub fn entries(&self) -> &[Remembered] {
        &self.entries
    }

    /// Whether the journal heard of a change that touches `entry` after it was
    /// kept.
    pub fn journal_changed(&self, entry: &Remembered) -> bool {
        self.changes
            .iter()
            .any(|(seq, changed)| *seq > entry.seq && touches(changed, &entry.path))
    }
}

/// Whether a change at `changed` can alter a result about `target`: the same
/// path, something inside it, or something that contains it.
pub fn touches(changed: &Path, target: &Path) -> bool {
    changed.starts_with(target) || target.starts_with(changed)
}

/// API reference topics read in the current conversation.
///
/// The provider history is text only, so a topic read in one Turn would be
/// gone in the next and the model would ask for it again. Keeping the last few
/// topics in the context stops that loop without putting all of the reference
/// into every request.
#[derive(Debug, Default)]
pub struct ReferenceMemory {
    conversation: Option<view_model::assistant::ConversationId>,
    topics: Vec<(String, String)>,
    bytes: usize,
}

/// The most reference text kept for one conversation.
pub const MAX_REFERENCE_BYTES: usize = 24 * 1024;

impl ReferenceMemory {
    /// Starts a new cache when `conversation` differs from the kept one.
    pub fn enter(&mut self, conversation: view_model::assistant::ConversationId) {
        if self.conversation != Some(conversation) {
            self.conversation = Some(conversation);
            self.topics.clear();
            self.bytes = 0;
        }
    }

    /// Keeps `text` under `topic`, replacing an older copy.
    pub fn record(&mut self, topic: String, text: String) {
        if text.len() > MAX_REFERENCE_BYTES {
            return;
        }
        if let Some(index) = self.topics.iter().position(|(kept, _)| *kept == topic) {
            let (_, old) = self.topics.remove(index);
            self.bytes = self.bytes.saturating_sub(old.len());
        }
        while self.bytes + text.len() > MAX_REFERENCE_BYTES && !self.topics.is_empty() {
            let (_, old) = self.topics.remove(0);
            self.bytes = self.bytes.saturating_sub(old.len());
        }
        self.bytes += text.len();
        self.topics.push((topic, text));
    }

    /// The topics, oldest first.
    pub fn topics(&self) -> &[(String, String)] {
        &self.topics
    }
}

/// `text` cut to about `limit` bytes on a line boundary, keeping its first
/// lines, which carry the totals, and saying how many lines it left out.
pub fn shorten(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mut kept = String::new();
    let mut taken = 0usize;
    for line in text.lines() {
        if kept.len() + line.len() + 1 > limit {
            break;
        }
        kept.push_str(line);
        kept.push('\n');
        taken += 1;
    }
    if kept.is_empty() {
        // The first line alone is over the limit: cut it on a character.
        let first = text.lines().next().unwrap_or("");
        let mut used = 0usize;
        kept = first
            .chars()
            .take_while(|c| {
                used += c.len_utf8();
                used <= limit
            })
            .collect();
        kept.push_str("\u{2026}\n");
        taken = 1;
    }
    let left_out = text.lines().count().saturating_sub(taken);
    if left_out > 0 {
        kept.push_str(&format!(
            "({left_out} more lines not kept; call the tool again for them)\n"
        ));
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(tool: &str, path: &str, text: &str) -> Remembered {
        Remembered {
            seq: 0,
            tool: tool.to_owned(),
            args: format!("{{\"path\":\"{path}\"}}"),
            path: PathBuf::from(path),
            show_hidden: false,
            modified_ms: Some(1),
            at_ms: 0,
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_change_touches_what_is_inside_it_what_holds_it_and_itself() {
        assert!(touches(Path::new("/lab/docs"), Path::new("/lab/docs")));
        assert!(touches(
            Path::new("/lab/docs/a.txt"),
            Path::new("/lab/docs")
        ));
        assert!(touches(Path::new("/lab"), Path::new("/lab/docs")));
        assert!(!touches(Path::new("/lab/logs"), Path::new("/lab/docs")));
        // A shared name prefix is not a shared folder.
        assert!(!touches(Path::new("/lab/docs2"), Path::new("/lab/docs")));
    }

    #[test]
    fn only_a_change_after_the_result_marks_it_changed() {
        let mut memory = Memory::default();
        memory.note_change(Path::new("/lab/docs"));
        memory.remember(entry("list_folder", "/lab/docs", "docs: 7 entries"));
        let kept = memory.entries()[0].clone();
        assert!(
            !memory.journal_changed(&kept),
            "an older change is not news"
        );

        memory.note_change(Path::new("/lab/logs"));
        assert!(!memory.journal_changed(&kept), "another folder changed");
        memory.note_change(Path::new("/lab/docs/new.txt"));
        assert!(memory.journal_changed(&kept));
    }

    #[test]
    fn the_same_call_replaces_its_older_result() {
        let mut memory = Memory::default();
        memory.remember(entry("summarize", "/lab", "old"));
        memory.remember(entry("summarize", "/lab", "new"));
        memory.remember(entry("list_folder", "/lab", "other tool"));
        let texts: Vec<&str> = memory
            .entries()
            .iter()
            .map(|kept| kept.text.trim_end())
            .collect();
        assert_eq!(texts, vec!["new", "other tool"]);
    }

    #[test]
    fn the_oldest_result_goes_first_and_the_count_is_bounded() {
        let mut memory = Memory::default();
        for index in 0..(MAX_ENTRIES + 4) {
            memory.remember(entry("stat", &format!("/lab/f{index}"), "x"));
        }
        assert_eq!(memory.entries().len(), MAX_ENTRIES);
        assert_eq!(memory.entries()[0].path, PathBuf::from("/lab/f4"));
    }

    #[test]
    fn the_journal_is_bounded() {
        let mut memory = Memory::default();
        for index in 0..(MAX_JOURNAL + 10) {
            memory.note_change(Path::new(&format!("/lab/{index}")));
        }
        assert_eq!(memory.changes.len(), MAX_JOURNAL);
    }

    #[test]
    fn a_long_result_keeps_its_first_lines_and_says_what_it_left_out() {
        let text = format!(
            "header line with the totals\n{}",
            (0..200)
                .map(|index| format!("row {index}\n"))
                .collect::<String>()
        );
        let short = shorten(&text, 200);
        assert!(short.len() < 320);
        assert!(short.starts_with("header line with the totals\n"));
        assert!(short.contains("more lines not kept"));
        assert_eq!(shorten("small", 200), "small");
    }

    #[test]
    fn a_first_line_longer_than_the_limit_is_cut_on_a_character() {
        let text = "é".repeat(500);
        let short = shorten(&text, 101);
        assert_eq!(short.chars().filter(|c| *c == 'é').count(), 50);
        assert!(short.ends_with("\u{2026}\n"));
    }

    #[test]
    fn clearing_forgets_both_results_and_changes() {
        let mut memory = Memory::default();
        memory.note_change(Path::new("/lab"));
        memory.remember(entry("stat", "/lab", "x"));
        memory.clear();
        assert!(memory.entries().is_empty());
        assert!(memory.changes.is_empty());
    }
}
