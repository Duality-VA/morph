//! Property 41: store paths never escape the Data_Directory.
//!
//! Feature: ai-panel, Property 41: Store paths never escape the DataDirectory
//! **Validates: Requirements 27.12**

use ai_host::chat_store::ChatStore;
use ai_host::redact::Redactor;
use proptest::prelude::*;
use view_model::assistant::{
    Conversation, ConversationId, Message, MessageRole, MessageStatus, Mode,
};

fn conversation() -> impl Strategy<Value = Conversation> {
    (any::<[u8; 16]>(), "[a-zA-Z0-9 ]{0,20}", any::<bool>()).prop_map(|(id, title, plugin)| {
        Conversation {
            id: ConversationId::from_bytes(id),
            title,
            mode: if plugin { Mode::Plugin } else { Mode::Assist },
            messages: vec![Message {
                role: MessageRole::User,
                status: MessageStatus::Complete,
                text: "hello".to_owned(),
                created_at_ms: 0,
            }],
            timeline: Vec::new(),
            project: None,
            created_at_ms: 0,
            changed_at_ms: 1,
        }
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn every_chat_path_stays_below_the_data_directory(
        data_dir in "[a-z/]{1,20}",
        conversation in conversation(),
    ) {
        let root = std::env::temp_dir().join(&data_dir);
        let store = ChatStore::new(&root, Redactor::new(Vec::new()));
        let path = store.path_for(&conversation.id).expect("a path");

        prop_assert!(path.starts_with(&root));
        prop_assert!(path.starts_with(root.join("chats")));
        prop_assert_eq!(path.file_name().and_then(|name| name.to_str()).map(|name| name.ends_with(".json")), Some(true));
        // No component escapes upwards.
        prop_assert!(path.components().all(|component| !matches!(component, std::path::Component::ParentDir)));
    }

    #[test]
    fn save_writes_only_below_the_chats_directory(
        conversation in conversation(),
    ) {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = ChatStore::new(dir.path(), Redactor::new(Vec::new()));
        store.save(&conversation).expect("save");

        let chats = dir.path().join("chats");
        let mut found = 0;
        for entry in std::fs::read_dir(&chats).expect("the chats directory").flatten() {
            found += 1;
            prop_assert!(entry.path().starts_with(&chats));
        }
        prop_assert_eq!(found, 1);
    }
}
