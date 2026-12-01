//! Property 43: every persisted or logged sink applies redaction.
//!
//! Feature: ai-panel, Property 43: Every persisted or logged sink applies
//! redaction
//! **Validates: Requirements 28.3**

use std::fs;

use ai_host::chat_store::ChatStore;
use ai_host::redact::{REDACTED, Redactor};
use ai_host::tool_log::{ToolLog, ToolLogEntry};
use proptest::prelude::*;
use view_model::assistant::{
    ApprovalCard, ApprovalRow, Conversation, ConversationId, DecisionId, Message, MessageRole,
    MessageStatus, Mode, TimelineItem,
};

const SECRET: &str = "sk-secretkey0123456789";

fn secret() -> impl Strategy<Value = String> {
    prop_oneof![Just(SECRET.to_owned()), "[A-Za-z0-9 _-]{1,20}",]
}

fn conversation_with(text: String) -> Conversation {
    Conversation {
        id: ConversationId::from_bytes([4; 16]),
        title: text.clone(),
        mode: Mode::Assist,
        messages: vec![Message {
            role: MessageRole::User,
            status: MessageStatus::Complete,
            text,
            created_at_ms: 0,
        }],
        timeline: Vec::new(),
        project: None,
        created_at_ms: 0,
        changed_at_ms: 0,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn a_chat_file_and_a_tool_log_never_contain_the_secret(text in secret()) {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let redactor = Redactor::new([SECRET.to_owned()]);

        let store = ChatStore::new(dir.path(), redactor.clone());
        let conversation = conversation_with(text.clone());
        store.save(&conversation).expect("save the chat");
        let chat = fs::read_to_string(store.path_for(&conversation.id).expect("a path"))
            .expect("read the chat");
        prop_assert!(!chat.contains(SECRET));

        let log = ToolLog::new(dir.path(), redactor);
        log.record(&ToolLogEntry {
            at_ms: 0,
            conversation: text,
            turn: "0".to_owned(),
            tool: "read_file".to_owned(),
            decision: "allow".to_owned(),
            outcome: "succeeded".to_owned(),
            bytes: 0,
        })
        .expect("append the tool log");
        let tool_log = fs::read_to_string(log.current_path()).expect("read the tool log");
        prop_assert!(!tool_log.contains(SECRET));
    }
}

#[test]
fn a_chat_file_redacts_approval_subject_and_to() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let store = ChatStore::new(dir.path(), Redactor::new([SECRET.to_owned()]));
    let mut conversation = conversation_with("an ordinary title".to_owned());
    conversation.timeline = vec![TimelineItem::Approval(ApprovalCard {
        id: DecisionId::from_bytes([7; 16]),
        title: "Approve this plan".to_owned(),
        rows: vec![ApprovalRow {
            description: "Copy a file".to_owned(),
            outside: None,
            verb: Some("Copy".to_owned()),
            subject: Some(format!("file-{SECRET}.txt")),
            to: Some(format!("dest/{SECRET}")),
            detail: Some("4 KiB".to_owned()),
        }],
        decision: None,
        outcomes: Vec::new(),
    })];

    store.save(&conversation).expect("save the chat");
    let chat = fs::read_to_string(store.path_for(&conversation.id).expect("a path"))
        .expect("read the chat");
    assert!(!chat.contains(SECRET), "the chat file contains the secret");

    let loaded = store.load(&conversation.id).expect("load the chat");
    let Some(TimelineItem::Approval(card)) = loaded.timeline.first() else {
        panic!("the approval card was lost");
    };
    let expected_subject = format!("file-{REDACTED}.txt");
    let expected_to = format!("dest/{REDACTED}");
    assert_eq!(
        card.rows[0].subject.as_deref(),
        Some(expected_subject.as_str())
    );
    assert_eq!(card.rows[0].to.as_deref(), Some(expected_to.as_str()));
}
