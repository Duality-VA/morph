//! Property 31: Retry preserves completed work without replaying it.
//!
//! Feature: ai-panel, Property 31: Retry preserves completed work without
//! replaying it
//! **Validates: Requirements 23.9**

use ai_host::agent::retry_messages;
use ai_host::provider::ProviderMessage;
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
        project: None,
        created_at_ms: 0,
        changed_at_ms: 0,
    })
}

fn is_note(message: &ProviderMessage) -> bool {
    message.role == MessageRole::Assistant && message.text == ai_host::agent::UNANSWERED_NOTE
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn retry_drops_only_the_streaming_assistant_item(conversation in conversation()) {
        // What the model is sent: every message that is not streaming, in
        // order, with one note between two user messages in a row so that the
        // first reads as abandoned and not still pending.
        let mut expected: Vec<String> = Vec::new();
        let mut last_was_user = false;
        for message in conversation
            .messages
            .iter()
            .filter(|message| message.status != MessageStatus::Streaming)
        {
            let is_user = message.role == MessageRole::User;
            if is_user && last_was_user {
                expected.push(ai_host::agent::UNANSWERED_NOTE.to_owned());
            }
            expected.push(message.text.clone());
            last_was_user = is_user;
        }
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

    #[test]
    fn retry_never_sends_adjacent_users_and_notes_only_where_they_meet(
        conversation in conversation(),
    ) {
        let sent = retry_messages(&conversation);
        let kept: Vec<&Message> = conversation
            .messages
            .iter()
            .filter(|message| message.status != MessageStatus::Streaming)
            .collect();
        let expected_notes = kept
            .windows(2)
            .filter(|pair| pair[0].role == MessageRole::User && pair[1].role == MessageRole::User)
            .count();

        let mut notes = 0;
        for (index, message) in sent.iter().enumerate() {
            if is_note(message) {
                notes += 1;
                prop_assert_eq!(message.role, MessageRole::Assistant);
                prop_assert!(index > 0 && sent[index - 1].role == MessageRole::User);
                prop_assert!(
                    index + 1 < sent.len() && sent[index + 1].role == MessageRole::User
                );
            }
        }
        prop_assert_eq!(notes, expected_notes);

        for pair in sent.windows(2) {
            prop_assert!(
                pair[0].role != MessageRole::User || pair[1].role != MessageRole::User,
                "two user messages reached the model in a row"
            );
        }
    }
}
