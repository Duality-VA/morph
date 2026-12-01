//! History and Settings transition tests (Requirements 5.4, 27.6, 27.8, 27.10).
//!
//! Task 22.3: Chat -> History -> Chat and Chat -> Settings -> Chat by Back and
//! Escape, the delete confirmations and the damaged rows.

use view_host::frame::assistant::{
    HistoryRow, PanelEffect, PanelMessage, PanelScreen, PanelState, reduce,
};
use view_host::frame::state::{DisplaySettings, FrameState};
use view_model::assistant::{ConversationId, Mode};

fn panel() -> FrameState {
    let mut state = FrameState::new(DisplaySettings::default());
    state.assistant = PanelState {
        open: true,
        screen: PanelScreen::Chat,
        ..PanelState::default()
    };
    state
}

fn rows() -> Vec<HistoryRow> {
    vec![
        HistoryRow {
            id: Some(ConversationId::from_bytes([1; 16])),
            title: "First".to_owned(),
            mode: Mode::Assist,
            changed_at_ms: 10,
            damaged: false,
            project: None,
        },
        HistoryRow {
            id: None,
            title: "/tmp/x.json".to_owned(),
            mode: Mode::Assist,
            changed_at_ms: 5,
            damaged: true,
            project: None,
        },
    ]
}

#[test]
fn history_opens_and_loads_lazily() {
    let mut state = panel();
    let effects = reduce(&mut state, PanelMessage::OpenHistory);
    assert_eq!(state.assistant.screen, PanelScreen::History);
    assert_eq!(effects, vec![PanelEffect::LoadHistory]);

    reduce(&mut state, PanelMessage::HistoryChanged(rows()));
    assert_eq!(state.assistant.history.rows.len(), 2);
}

#[test]
fn escape_returns_history_and_settings_to_chat() {
    for screen in [PanelScreen::History, PanelScreen::Settings] {
        let mut state = panel();
        state.assistant.screen = screen;
        let effects = reduce(&mut state, PanelMessage::Escape);
        assert!(effects.is_empty(), "Escape closes no Turn");
        assert_eq!(state.assistant.screen, PanelScreen::Chat, "{screen:?}");
        assert!(state.assistant.open, "Escape never closes the panel");
    }
}

#[test]
fn deleting_a_chat_needs_a_second_press() {
    let mut state = panel();
    reduce(&mut state, PanelMessage::HistoryChanged(rows()));
    let id = ConversationId::from_bytes([1; 16]);

    let first = reduce(&mut state, PanelMessage::HistoryDelete(id));
    assert!(first.is_empty(), "the first press asks for confirmation");
    assert_eq!(state.assistant.history.confirming, Some(id));

    let second = reduce(&mut state, PanelMessage::HistoryDelete(id));
    assert_eq!(second, vec![PanelEffect::HistoryDelete(id)]);
    assert_eq!(state.assistant.history.confirming, None);
}

#[test]
fn clearing_needs_a_second_press() {
    let mut state = panel();
    reduce(&mut state, PanelMessage::HistoryChanged(rows()));
    assert!(reduce(&mut state, PanelMessage::HistoryClearAll).is_empty());
    assert_eq!(
        reduce(&mut state, PanelMessage::HistoryClearAll),
        vec![PanelEffect::HistoryClearAll]
    );
}

#[test]
fn a_rename_is_trimmed_and_bounded() {
    let mut state = panel();
    let id = ConversationId::from_bytes([1; 16]);
    assert!(
        reduce(
            &mut state,
            PanelMessage::HistoryRename {
                id,
                title: "   ".to_owned()
            }
        )
        .is_empty()
    );
    assert!(
        reduce(
            &mut state,
            PanelMessage::HistoryRename {
                id,
                title: "x".repeat(61)
            }
        )
        .is_empty()
    );
    assert_eq!(
        reduce(
            &mut state,
            PanelMessage::HistoryRename {
                id,
                title: "  Keeping books  ".to_owned()
            }
        ),
        vec![PanelEffect::HistoryRename {
            id,
            title: "Keeping books".to_owned()
        }]
    );
}

#[test]
fn opening_and_removing_a_connection_emit_their_effects() {
    let mut state = panel();
    let id = view_model::assistant::ConnectionId::from_bytes([3; 16]);
    assert_eq!(
        reduce(&mut state, PanelMessage::ConnectionEdit(id)),
        vec![PanelEffect::ConnectionEdit(id)]
    );
    assert!(reduce(&mut state, PanelMessage::ConnectionRemove(id)).is_empty());
    assert_eq!(
        reduce(&mut state, PanelMessage::ConnectionRemove(id)),
        vec![PanelEffect::ConnectionRemove(id)]
    );
    assert_eq!(
        reduce(&mut state, PanelMessage::ConnectionSetActive(id)),
        vec![PanelEffect::ConnectionSetActive(id)]
    );
}
