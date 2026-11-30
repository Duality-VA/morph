//! Property 27: tool-log lines are redacted metadata only.
//!
//! Feature: ai-panel, Property 27: Tool-log lines are redacted metadata only
//! **Validates: Requirements 21.1**

use std::fs;

use ai_host::redact::Redactor;
use ai_host::tool_log::{ToolLog, ToolLogEntry};
use proptest::prelude::*;

const SECRET: &str = "sk-secretkey0123456789";

fn entry() -> impl Strategy<Value = ToolLogEntry> {
    (
        any::<i64>(),
        prop_oneof![Just(format!("chat {SECRET}")), "[a-z ]{0,20}"],
        "[0-9a-f]{0,32}",
        "[a-z_]{1,20}",
        prop_oneof![Just("allow"), Just("ask"), Just("refuse")],
        prop_oneof![Just("succeeded"), Just("failed")],
        any::<u64>(),
    )
        .prop_map(
            |(at_ms, conversation, turn, tool, decision, outcome, bytes)| ToolLogEntry {
                at_ms,
                conversation,
                turn,
                tool,
                decision: decision.to_owned(),
                outcome: outcome.to_owned(),
                bytes,
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn every_line_is_redacted_one_line_json(entry in entry()) {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let log = ToolLog::new(dir.path(), Redactor::new([SECRET.to_owned()]));
        log.record(&entry).expect("append");

        let text = fs::read_to_string(log.current_path()).expect("read the log");
        prop_assert!(!text.contains(SECRET));
        let lines: Vec<&str> = text.lines().collect();
        prop_assert_eq!(lines.len(), 1);
        let parsed: serde_json::Value = serde_json::from_str(lines[0]).expect("one JSON line");
        prop_assert!(parsed.get("tool").is_some());
        prop_assert!(parsed.get("content").is_none());
        prop_assert!(parsed.get("key").is_none());
    }
}
