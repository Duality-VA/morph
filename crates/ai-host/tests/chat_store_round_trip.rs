//! Property 39: chat persistence round trips its canonical safe form.
//!
//! Feature: ai-panel, Property 39: Chat persistence round trips its canonical
//! safe form
//! **Validates: Requirements 11.8, 27.3, 27.4, 27.5, 27.9**

use ai_host::chat_store::ChatStore;
use ai_host::redact::Redactor;
use proptest::prelude::*;
use view_model::assistant::{
    ApprovalCard, ApprovalDecision, ApprovalRow, Conversation, ConversationId, DecisionId,
    ErrorAction, ErrorCard, Message, MessageRole, MessageStatus, Mode, Step, StepId, StepOutcome,
    StepSummary, SuccessAction, SuccessActionKind, SuccessCard, TimelineItem,
};
use view_model::project::{ProjectEvent, ProjectEventKind};

const SECRET: &str = "sk-secretkey0123456789";

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-zA-Z0-9 ,.!'\n]{0,40}",
        Just(format!("a key {SECRET} here")),
        Just(String::new()),
    ]
}

fn id(seed: u8) -> impl Strategy<Value = [u8; 16]> {
    Just([seed; 16])
}

fn message() -> impl Strategy<Value = Message> {
    (
        any::<bool>(),
        prop_oneof![
            Just(MessageStatus::Streaming),
            Just(MessageStatus::Complete),
            Just(MessageStatus::Stopped),
            Just(MessageStatus::Incomplete),
        ],
        text(),
        any::<i64>(),
    )
        .prop_map(|(user, status, text, created_at_ms)| Message {
            role: if user {
                MessageRole::User
            } else {
                MessageRole::Assistant
            },
            status,
            text,
            created_at_ms,
        })
}

fn step() -> impl Strategy<Value = Step> {
    (
        any::<u8>(),
        prop_oneof![Just("read_file"), Just("list_folder"), Just("propose_plan")],
        text(),
        prop_oneof![
            Just(StepOutcome::Running),
            text().prop_map(|output| StepOutcome::Succeeded { output }),
            text().prop_map(|error| StepOutcome::Failed { error }),
            Just(StepOutcome::NotRun),
        ],
        text(),
        any::<u64>(),
    )
        .prop_map(
            |(seed, tool, label, outcome, reasoning, duration_ms)| Step {
                id: StepId::from_bytes([seed; 16]),
                tool: tool.to_owned(),
                label,
                input: String::new(),
                outcome,
                reasoning,
                duration_ms,
            },
        )
}

fn timeline_item() -> impl Strategy<Value = TimelineItem> {
    prop_oneof![
        message().prop_map(TimelineItem::Message),
        prop::collection::vec(step(), 0..4).prop_map(|steps| {
            TimelineItem::StepSummary(StepSummary {
                steps,
                duration_ms: 1234,
            })
        }),
        (text(), prop::collection::vec(step(), 0..3)).prop_map(|(title, steps)| {
            TimelineItem::Approval(ApprovalCard {
                id: DecisionId::from_bytes([5; 16]),
                title,
                rows: steps
                    .iter()
                    .map(|step| ApprovalRow {
                        description: step.label.clone(),
                        outside: None,
                        ..Default::default()
                    })
                    .collect(),
                decision: Some(ApprovalDecision::Approve),
                outcomes: steps.iter().map(|step| step.label.clone()).collect(),
            })
        }),
        (text(), text()).prop_map(|(title, body)| {
            TimelineItem::Success(SuccessCard {
                title,
                body: vec![body],
                actions: vec![SuccessAction {
                    label: "Switch".to_owned(),
                    kind: SuccessActionKind::SwitchView("grid".to_owned()),
                }],
            })
        }),
        (text(), text()).prop_map(|(title, message)| {
            TimelineItem::Error(ErrorCard {
                title,
                message,
                actions: vec![ErrorAction::Retry],
            })
        }),
        text().prop_map(TimelineItem::Warning),
        (
            prop_oneof![
                Just(0u8),
                Just(1u8),
                Just(2u8),
                Just(3u8),
                Just(4u8),
                Just(5u8),
                Just(6u8),
                Just(7u8),
                Just(8u8),
                Just(9u8),
                Just(10u8),
                Just(11u8),
                Just(12u8),
            ],
            text(),
            prop::option::of(text()),
            any::<i64>(),
        )
            .prop_map(
                |(kind, text, diff, at_ms)| TimelineItem::Project(ProjectEvent {
                    kind: [
                        ProjectEventKind::Created,
                        ProjectEventKind::Forked,
                        ProjectEventKind::Opened,
                        ProjectEventKind::Edited,
                        ProjectEventKind::Added,
                        ProjectEventKind::Removed,
                        ProjectEventKind::Renamed,
                        ProjectEventKind::Manifest,
                        ProjectEventKind::Reloaded,
                        ProjectEventKind::Preview,
                        ProjectEventKind::Saved,
                        ProjectEventKind::Reverted,
                        ProjectEventKind::Discarded,
                    ][usize::from(kind)],
                    text,
                    diff,
                    at_ms,
                })
            ),
    ]
}

fn conversation() -> impl Strategy<Value = Conversation> {
    (
        id(1),
        text(),
        any::<bool>(),
        prop::collection::vec(message(), 0..4),
        prop::collection::vec(timeline_item(), 0..6),
        prop::option::of(text()),
        any::<i64>(),
        any::<i64>(),
    )
        .prop_map(
            |(id, title, plugin, messages, timeline, project, created, changed)| Conversation {
                id: ConversationId::from_bytes(id),
                title,
                mode: if plugin { Mode::Plugin } else { Mode::Assist },
                messages,
                timeline,
                project,
                created_at_ms: created,
                changed_at_ms: changed,
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn save_and_load_round_trips_the_canonical_form(conversation in conversation()) {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = ChatStore::new(dir.path(), Redactor::new([SECRET.to_owned()]));
        let canonical = store.canonical(&conversation);

        store.save(&conversation).expect("save");
        let loaded = store.load(&conversation.id).expect("load");

        prop_assert_eq!(loaded, canonical);
    }

    #[test]
    fn save_and_load_keeps_all_approval_row_fields(conversation in conversation()) {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = ChatStore::new(dir.path(), Redactor::new([SECRET.to_owned()]));
        let row = ApprovalRow {
            description: "Move draft.txt to Archive".to_owned(),
            outside: None,
            verb: Some("Move".to_owned()),
            subject: Some("draft.txt".to_owned()),
            to: Some("Archive/draft.txt".to_owned()),
            detail: Some("4 KiB".to_owned()),
        };
        let mut conversation = conversation;
        conversation.timeline = vec![TimelineItem::Approval(ApprovalCard {
            id: DecisionId::from_bytes([6; 16]),
            title: "Approve this plan".to_owned(),
            rows: vec![row.clone()],
            decision: Some(ApprovalDecision::Approve),
            outcomes: vec!["done".to_owned()],
        })];

        store.save(&conversation).expect("save");
        let loaded = store.load(&conversation.id).expect("load");

        let Some(TimelineItem::Approval(card)) = loaded.timeline.first() else {
            panic!("the approval card was lost");
        };
        prop_assert_eq!(card.rows.len(), 1);
        prop_assert_eq!(&card.rows[0], &row);
    }

    #[test]
    fn a_saved_file_never_contains_the_key(conversation in conversation()) {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let store = ChatStore::new(dir.path(), Redactor::new([SECRET.to_owned()]));
        store.save(&conversation).expect("save");

        let path = store.path_for(&conversation.id).expect("a path");
        let bytes = std::fs::read(&path).expect("the saved file");
        let text = String::from_utf8_lossy(&bytes);
        prop_assert!(!text.contains(SECRET));
    }
}
