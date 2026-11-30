//! Property 43: every persisted or logged sink applies redaction.
//!
//! Feature: ai-panel, Property 43: Every persisted or logged sink applies
//! redaction
//! **Validates: Requirements 28.3**

use std::fs;

use ai_host::chat_store::ChatStore;
use ai_host::redact::Redactor;
use ai_host::tool_log::{ToolLog, ToolLogEntry};
use proptest::prelude::*;
use view_model::assistant::{
    Conversation, ConversationId, Message, MessageRole, MessageStatus, Mode,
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
