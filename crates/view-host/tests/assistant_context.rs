//! Context-selection tests for the assistant panel's pure reducer.
//!
//! Covers when a selected entry justifies asking the provider for its input
//! catalog, when that answer is invalidated, and how the Context popover closes.

use view_host::frame::assistant::{
    ContextItem, PanelEffect, PanelFocus, PanelMessage, PanelPopover, PanelScreen, PanelState,
    SetupState, reduce,
};
use view_host::frame::message::{Effect, FieldSlot};
use view_host::frame::state::{DisplaySettings, FrameState};
use view_model::assistant::{Connection, ConnectionId, Provider};
use view_model::attachment::{AttachmentKind, InputSupport};

fn connection() -> Connection {
    Connection {
        id: ConnectionId::from_bytes([4; 16]),
        label: "Work".to_owned(),
        provider: Provider::OpenAi,
        base_url: String::new(),
        model_id: "alpha".to_owned(),
    }
}

fn second_connection() -> Connection {
    Connection {
        id: ConnectionId::from_bytes([9; 16]),
        label: "Personal".to_owned(),
        ..connection()
    }
}

fn panel() -> FrameState {
    let mut state = FrameState::new(DisplaySettings::default());
    state.assistant = PanelState {
        open: true,
        screen: PanelScreen::Chat,
        ..PanelState::default()
    };
    state
        .assistant
        .chat
        .set_connections(vec![connection()], Some(connection().id));
    state
}

fn entry(name: &str, kind: Option<AttachmentKind>) -> ContextItem {
    ContextItem {
        key: name.to_owned(),
        name: name.to_owned(),
        is_folder: false,
        size: None,
        kind,
    }
}

fn catalog_item() -> ContextItem {
    entry("diagram.pdf", Some(AttachmentKind::Pdf))
}

fn selected(state: &mut FrameState, items: Vec<ContextItem>) -> Vec<PanelEffect> {
    reduce(state, PanelMessage::ContextItemsChanged(items))
}

#[test]
fn items_without_a_catalog_kind_never_request_models() {
    let mut state = panel();
    let folder = ContextItem {
        is_folder: true,
        ..entry("notes", None)
    };
    for item in [
        entry("notes.txt", None),
        entry("notes.txt", Some(AttachmentKind::Text)),
        folder,
    ] {
        assert!(selected(&mut state, vec![item]).is_empty());
        assert!(!state.assistant.inputs_loading);
    }
    assert!(!state.assistant.inputs_known);
}

#[test]
fn a_catalog_item_requests_models_once_until_inputs_arrive() {
    let mut state = panel();
    let id = connection().id;

    assert_eq!(
        selected(&mut state, vec![catalog_item()]),
        vec![PanelEffect::LoadModels(id)]
    );
    assert!(state.assistant.inputs_loading, "a request is now in flight");
    assert!(
        selected(&mut state, vec![catalog_item()]).is_empty(),
        "a second selection must not duplicate the request"
    );

    let support = InputSupport {
        pdf: true,
        ..InputSupport::default()
    };
    assert!(reduce(&mut state, PanelMessage::InputsLoaded(support.clone())).is_empty());
    assert!(state.assistant.inputs_known);
    assert!(!state.assistant.inputs_loading);
    assert_eq!(state.assistant.inputs, support);
    assert!(
        selected(&mut state, vec![catalog_item()]).is_empty(),
        "known inputs are reused for later selections"
    );
}

#[test]
fn a_model_switch_invalidates_known_inputs() {
    let mut state = panel();
    let id = connection().id;
    state.assistant.inputs_known = true;
    state.assistant.inputs_loading = true;

    let effects = reduce(
        &mut state,
        PanelMessage::ModelChosen {
            connection: id,
            model: "beta".to_owned(),
        },
    );
    assert!(effects.contains(&PanelEffect::ConnectionModelChanged(id)));
    assert!(!state.assistant.inputs_known);
    assert!(!state.assistant.inputs_loading);
    assert_eq!(
        selected(&mut state, vec![catalog_item()]),
        vec![PanelEffect::LoadModels(id)]
    );
}

#[test]
fn changing_the_active_connection_invalidates_known_inputs() {
    let mut state = panel();
    let second = second_connection();
    state
        .assistant
        .chat
        .set_connections(vec![connection(), second.clone()], Some(connection().id));
    state.assistant.inputs_known = true;
    state.assistant.inputs_loading = true;

    let effects = reduce(&mut state, PanelMessage::ConnectionSetActive(second.id));
    assert!(effects.contains(&PanelEffect::ConnectionSetActive(second.id)));
    assert!(!state.assistant.inputs_known);
    assert!(!state.assistant.inputs_loading);
    assert_eq!(
        selected(&mut state, vec![catalog_item()]),
        vec![PanelEffect::LoadModels(second.id)]
    );
}

#[test]
fn a_saved_connection_invalidates_known_inputs() {
    let mut state = panel();
    state.assistant.setup = Some(SetupState::default());
    state.assistant.inputs_known = true;
    state.assistant.inputs_loading = true;
    let saved = Connection {
        id: ConnectionId::from_bytes([7; 16]),
        label: "New".to_owned(),
        ..connection()
    };

    let effects = reduce(&mut state, PanelMessage::SetupSaved(saved.clone()));
    assert!(effects.contains(&PanelEffect::LoadModels(saved.id)));
    assert!(!state.assistant.inputs_known);
    assert!(!state.assistant.inputs_loading);
    assert_eq!(state.assistant.chat.active, Some(saved.id));
    assert_eq!(
        selected(&mut state, vec![catalog_item()]),
        vec![PanelEffect::LoadModels(saved.id)]
    );
}

#[test]
fn an_outside_click_and_escape_each_close_the_context_popover() {
    let mut state = panel();
    state.assistant.context_items = vec![catalog_item()];

    reduce(&mut state, PanelMessage::ContextToggled);
    assert_eq!(state.assistant.popover, Some(PanelPopover::Context));
    reduce(&mut state, PanelMessage::PointerPressed { inside: false });
    assert_eq!(state.assistant.popover, None);
    assert_eq!(state.assistant.focus, PanelFocus::Outside);

    reduce(&mut state, PanelMessage::ContextToggled);
    assert_eq!(state.assistant.popover, Some(PanelPopover::Context));
    let effects = reduce(&mut state, PanelMessage::Escape);
    assert_eq!(state.assistant.popover, None);
    assert_eq!(state.assistant.focus, PanelFocus::Composer);
    assert!(effects.contains(&PanelEffect::Widget(Effect::FocusField(
        FieldSlot::PanelComposer
    ))));
    assert!(
        state.assistant.open,
        "closing a popover keeps the panel open"
    );
}
