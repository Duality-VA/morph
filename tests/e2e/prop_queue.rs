//! Property 9: the Operation_Queue runs one at a time in order (task 16.3).
//!
//! Optional: the required example tests of task 16.10 and the scenarios of
//! tasks 22.5 to 22.8 cover Requirements 17.1, 17.3 and 17.4 too.
//!
//! **Validates: Requirements 17.1, 17.3, 17.4**

use engine_core::{OperationKind, OperationRequest, OperationSummary, ProviderId, VfsPath};
use morph::command::Command;
use morph::config::ConfigDir;
use morph::state::AppState;
use proptest::prelude::*;

const IDS: u8 = 12;

fn path(index: u8) -> VfsPath {
    VfsPath::new(
        ProviderId::new("queue"),
        std::env::temp_dir().join(format!("morph-queue-{index}")),
    )
    .expect("an absolute path")
}

fn shell() -> AppState {
    let root = std::env::temp_dir().join("morph-queue-config");
    AppState::new(
        Vec::new(),
        ConfigDir {
            settings_file: root.join("settings.toml"),
            user_plugins: root.join("plugins"),
            root,
        },
    )
}

fn request(index: u8) -> OperationRequest {
    OperationRequest {
        kind: OperationKind::Copy,
        sources: vec![path(index)],
        destination: Some(path(250)),
    }
}

/// The marker index of the request a batch of Commands starts, if any.
fn started(commands: Vec<Command>) -> Option<u8> {
    commands.into_iter().find_map(|command| match command {
        Command::StartOperation { request, .. } => {
            (0..IDS).find(|index| request.sources[0] == path(*index))
        }
        _ => None,
    })
}

fn finish(state: &mut AppState) -> Option<u8> {
    state.running.as_ref()?;
    started(morph::update::operations::event(
        state,
        engine_core::OperationEvent::Finished(OperationSummary::default()),
    ))
}

#[derive(Debug, Clone)]
enum Op {
    Enqueue(u8),
    Finish,
}

fn operation() -> impl Strategy<Value = Op> {
    prop_oneof![(0u8..IDS).prop_map(Op::Enqueue), Just(Op::Finish)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    // Feature: app-shell, Property 9: Operation queue runs one at a time in order
    #[test]
    fn the_queue_runs_one_at_a_time_in_enqueue_order(
        operations in prop::collection::vec(operation(), 0..20),
    ) {
        let mut state = shell();
        let mut enqueued: Vec<u8> = Vec::new();
        let mut started_order: Vec<u8> = Vec::new();

        for operation in operations {
            match operation {
                Op::Enqueue(index) => {
                    let was_running = state.running.is_some();
                    let next = started(morph::update::operations::enqueue(
                        &mut state,
                        request(index),
                    ));
                    enqueued.push(index);
                    if was_running {
                        prop_assert!(next.is_none(), "a second operation started while one ran");
                        prop_assert!(!state.op_queue.is_empty());
                    } else {
                        started_order.push(next.expect("the first operation starts"));
                    }
                }
                Op::Finish => {
                    if let Some(index) = finish(&mut state) {
                        started_order.push(index);
                    }
                }
            }

            // At most one operation runs at any point (Requirement 17.1).
            prop_assert!(state.running.is_some() || started_order.len() == enqueued.len());
            prop_assert!(state.op_queue.len() + usize::from(state.running.is_some()) <= enqueued.len());
        }

        while let Some(index) = finish(&mut state) {
            started_order.push(index);
        }

        prop_assert_eq!(
            started_order.len(),
            enqueued.len(),
            "every enqueued operation started once"
        );
        prop_assert_eq!(
            &started_order[..],
            &enqueued[..],
            "operations start in the order they were enqueued"
        );
    }
}
