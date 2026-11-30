//! What the assistant sent, and the metadata-only audit log.
//!
//! [`PrivacyLog`] is memory only: one record for each content-bearing result
//! actually sent to a provider, newest first, with the saturating total bytes.
//! [`ToolLog`] is one redacted JSON line per finished call under the
//! Data_Directory; it never contains file contents, keys or prompts.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::redact::Redactor;

/// The most bytes the current tool log may reach before rotation.
pub const TOOL_LOG_LIMIT: u64 = 5 * 1024 * 1024;

/// One content-bearing send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivacyRecord {
    /// When it was sent, in milliseconds since the Unix epoch.
    pub at_ms: i64,
    /// The path the content came from, when known.
    pub path: Option<String>,
    /// How many bytes were sent.
    pub bytes: u64,
    /// The Connection's label.
    pub connection_label: String,
    /// The Conversation's title.
    pub conversation_title: String,
}

/// The session's privacy records, newest first.
#[derive(Debug, Clone, Default)]
pub struct PrivacyLog {
    records: Vec<PrivacyRecord>,
    total_bytes: u64,
}

impl PrivacyLog {
    /// An empty log.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one record at the front and saturates the total.
    pub fn record(&mut self, record: PrivacyRecord) {
        self.total_bytes = self.total_bytes.saturating_add(record.bytes);
        self.records.insert(0, record);
    }

    /// The records, newest first.
    pub fn records(&self) -> &[PrivacyRecord] {
        &self.records
    }

    /// The saturating total of every recorded byte count.
    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }
}

/// The metadata of one finished tool call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolLogEntry {
    /// When it finished, in milliseconds since the Unix epoch.
    pub at_ms: i64,
    /// The Conversation's title.
    pub conversation: String,
    /// The Turn's id as hex.
    pub turn: String,
    /// The tool name.
    pub tool: String,
    /// The gate's decision: `allow`, `ask` or `refuse`.
    pub decision: String,
    /// A short outcome label such as `succeeded` or `failed`.
    pub outcome: String,
    /// How many result bytes were produced.
    pub bytes: u64,
}

/// The append-only redacted tool log.
#[derive(Debug, Clone)]
pub struct ToolLog {
    root: PathBuf,
    redactor: Redactor,
}

impl ToolLog {
    /// A log under `<data_dir>/tool-log.jsonl`.
    pub fn new(data_dir: impl AsRef<Path>, redactor: Redactor) -> Self {
        Self {
            root: data_dir.as_ref().to_path_buf(),
            redactor,
        }
    }

    /// The current file.
    pub fn current_path(&self) -> PathBuf {
        self.root.join("tool-log.jsonl")
    }

    /// The rotated file.
    pub fn rotated_path(&self) -> PathBuf {
        self.root.join("tool-log.1.jsonl")
    }

    /// Appends one redacted line, rotating first when the current file is full.
    pub fn record(&self, entry: &ToolLogEntry) -> std::io::Result<()> {
        fs::create_dir_all(&self.root)?;
        let current = self.current_path();
        if fs::metadata(&current).map(|meta| meta.len()).unwrap_or(0) >= TOOL_LOG_LIMIT {
            self.rotate()?;
        }

        let entry = ToolLogEntry {
            conversation: self.redactor.redact(&entry.conversation),
            tool: self.redactor.redact(&entry.tool),
            decision: self.redactor.redact(&entry.decision),
            outcome: self.redactor.redact(&entry.outcome),
            ..entry.clone()
        };
        let line = serde_json::to_string(&entry)
            .map_err(|error| std::io::Error::other(format!("tool log: {error}")))?;

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&current)?;
        file.write_all(line.as_bytes())?;
        file.write_all(b"\n")?;
        Ok(())
    }

    /// Renames the current file to `.1`, replacing any previous rotation.
    pub fn rotate(&self) -> std::io::Result<()> {
        let current = self.current_path();
        let rotated = self.rotated_path();
        if rotated.exists() {
            fs::remove_file(&rotated)?;
        }
        if current.exists() {
            fs::rename(&current, &rotated)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_privacy_total_saturates_and_orders_newest_first() {
        let mut log = PrivacyLog::new();
        log.record(PrivacyRecord {
            at_ms: 1,
            path: Some("a".to_owned()),
            bytes: u64::MAX,
            connection_label: "c".to_owned(),
            conversation_title: "t".to_owned(),
        });
        log.record(PrivacyRecord {
            at_ms: 2,
            path: None,
            bytes: 5,
            connection_label: "c".to_owned(),
            conversation_title: "t".to_owned(),
        });
        assert_eq!(log.total_bytes(), u64::MAX);
        assert_eq!(log.records()[0].at_ms, 2);
    }

    #[test]
    fn tool_log_lines_are_redacted_json_lines() {
        let dir = tempfile::tempdir().expect("temp dir");
        let log = ToolLog::new(
            dir.path(),
            Redactor::new(["sk-secretkey0123456789".to_owned()]),
        );
        log.record(&ToolLogEntry {
            at_ms: 1,
            conversation: "sk-secretkey0123456789".to_owned(),
            turn: "00".to_owned(),
            tool: "read_file".to_owned(),
            decision: "allow".to_owned(),
            outcome: "succeeded".to_owned(),
            bytes: 10,
        })
        .expect("append");

        let text = fs::read_to_string(log.current_path()).expect("read");
        assert!(!text.contains("sk-secretkey0123456789"));
        let parsed: serde_json::Value = serde_json::from_str(text.trim()).expect("one JSON line");
        assert_eq!(parsed["tool"], "read_file");
    }

    #[test]
    fn rotation_replaces_the_previous_rotated_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let log = ToolLog::new(dir.path(), Redactor::new(Vec::new()));
        log.record(&ToolLogEntry {
            at_ms: 1,
            conversation: "first".to_owned(),
            turn: "00".to_owned(),
            tool: "stat".to_owned(),
            decision: "allow".to_owned(),
            outcome: "succeeded".to_owned(),
            bytes: 1,
        })
        .expect("append");
        log.rotate().expect("rotate");
        assert!(log.rotated_path().exists());
        assert!(!log.current_path().exists());
    }
}
