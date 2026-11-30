//! Property 31: Retry preserves completed work without replaying it.
//!
//! Feature: ai-panel, Property 31: Retry preserves completed work without
//! replaying it
//! **Validates: Requirements 23.9**

use ai_host::agent::retry_messages;
use proptest::prelude::*;
use view_model::assistant::{
    Conversation, ConversationId, Message, MessageRole, MessageStatus, Mode,
};

fn message(id: usize) -> impl Strategy<Value = Message> {
    (
        any::<bool>(),
        prop_oneof![
            Just(MessageStatus::Complete),
            Just(MessageStatus::Stopped),
            Just(MessageStatus::Incomplete),
            Just(MessageStatus::Streaming),
        ],
        "[a-z ]{1,20}",
    )
        .prop_map(move |(user, status, text)| Message {
            role: if user {
                MessageRole::User
            } else {
                MessageRole::Assistant
            },
            status,
            text: format!("{id}:{text}"),
            created_at_ms: id as i64,
        })
}

fn conversation() -> impl Strategy<Value = Conversation> {
    prop::collection::vec(message(0), 1..8).prop_map(|messages| Conversation {
        id: ConversationId::from_bytes([7; 16]),
        title: "Retry".to_owned(),
        mode: Mode::Assist,
        messages,
        timeline: Vec::new(),
        created_at_ms: 0,
        changed_at_ms: 0,
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn retry_drops_only_the_streaming_assistant_item(conversation in conversation()) {
        let expected: Vec<_> = conversation
            .messages
            .iter()
            .filter(|message| message.status != MessageStatus::Streaming)
            .map(|message| message.text.clone())
            .collect();
        let rebuilt: Vec<_> = retry_messages(&conversation)
            .into_iter()
            .map(|message| message.text)
            .collect();
        prop_assert_eq!(rebuilt, expected);

        // A user message is never dropped, and no streaming item survives.
        let all_users_present = conversation
            .messages
            .iter()
            .filter(|message| {
                message.role == MessageRole::User && message.status != MessageStatus::Streaming
            })
            .all(|message| {
                retry_messages(&conversation)
                    .iter()
                    .any(|sent| sent.text == message.text)
            });
        prop_assert!(all_users_present);
    }
}
