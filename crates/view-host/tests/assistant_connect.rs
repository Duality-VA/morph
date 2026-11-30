//! Setup transition tests for the assistant panel (Requirements 6, 7).
//!
//! Task 11.2 drives `PanelMessage` without a window: Empty to Provider to
//! Credentials to Testing to Model to Chat, Back and Cancel from every step,
//! the per-Provider field matrix, stale test results and save failures.

use view_host::frame::assistant::{
    PanelEffect, PanelMessage, PanelScreen, PanelState, SetupStep, default_base_url,
};
use view_host::frame::state::{DisplaySettings, FrameState};
use view_model::assistant::{Connection, ConnectionId, ModelRow, Provider};

fn frame() -> FrameState {
    let mut state = FrameState::new(DisplaySettings::default());
    state.assistant = PanelState {
        open: true,
        ..PanelState::default()
    };
    state
}

fn reduce(state: &mut FrameState, message: PanelMessage) -> Vec<PanelEffect> {
    view_host::frame::assistant::reduce(state, message)
}

fn setup(state: &FrameState) -> &view_host::frame::assistant::SetupState {
    state.assistant.setup.as_ref().expect("setup runs")
}

fn open_provider_step() -> FrameState {
    let mut state = frame();
    reduce(&mut state, PanelMessage::Connect);
    state
}

fn open_credentials(provider: Provider) -> FrameState {
    let mut state = open_provider_step();
    reduce(&mut state, PanelMessage::SetupChooseProvider(provider));
    state
}

fn fill_key(state: &mut FrameState, length: usize) {
    reduce(state, PanelMessage::SetupKeyChanged { length });
}

/// A minimal valid credential set for `provider`.
fn fill_valid(provider: Provider) -> FrameState {
    let mut state = open_credentials(provider);
    let fields = setup(&state).fields();
    if fields.show_base_url && setup(&state).base_url.is_empty() {
        reduce(
            &mut state,
            PanelMessage::SetupBaseUrlChanged("http://localhost:9000/v1".to_owned()),
        );
    }
    if fields.key_required {
        fill_key(&mut state, 24);
    }
    state
}

fn tested_state(provider: Provider) -> (FrameState, u64) {
    let mut state = fill_valid(provider);
    let effects = reduce(&mut state, PanelMessage::SetupTestRequested);
    let generation = match effects.as_slice() {
        [PanelEffect::TestConnection { generation }] => *generation,
        other => panic!("unexpected effects: {other:?}"),
    };
    (state, generation)
}

fn models() -> Vec<ModelRow> {
    vec![
        ModelRow {
            id: "alpha-model".to_owned(),
            context_window: Some(32_000),
            reasoning: Some(true),
            price: Some("$1/M".to_owned()),
        },
        ModelRow {
            id: "beta-model".to_owned(),
            context_window: None,
            reasoning: None,
            price: None,
        },
    ]
}

#[test]
fn connect_opens_the_provider_step_and_cancel_returns_to_empty() {
    let mut state = open_provider_step();
    assert_eq!(state.assistant.screen, PanelScreen::Setup);
    assert_eq!(setup(&state).step, SetupStep::Provider);
    assert!(setup(&state).provider.is_none());

    reduce(&mut state, PanelMessage::SetupCancel);
    assert!(state.assistant.setup.is_none());
    assert_eq!(state.assistant.screen, PanelScreen::Empty);
}

#[test]
fn every_provider_in_order_fills_the_documented_fields() {
    for provider in Provider::ALL {
        let mut state = open_provider_step();
        reduce(&mut state, PanelMessage::SetupChooseProvider(provider));
        let setup = setup(&state);
        assert_eq!(setup.step, SetupStep::Credentials);
        assert_eq!(setup.provider, Some(provider));
        assert_eq!(setup.label, provider.display_name());

        let fields = setup.fields();
        assert_eq!(fields.show_key, provider != Provider::Ollama);
        assert_eq!(
            fields.key_required,
            !matches!(
                provider,
                Provider::Ollama | Provider::LmStudio | Provider::CustomOpenAi
            )
        );
        assert_eq!(
            fields.show_base_url,
            matches!(
                provider,
                Provider::Ollama | Provider::LmStudio | Provider::CustomOpenAi
            )
        );
        assert_eq!(setup.base_url, default_base_url(provider));
    }

    assert_eq!(
        Provider::ALL.map(Provider::display_name),
        [
            "OpenAI",
            "Anthropic",
            "Google Gemini",
            "OpenRouter",
            "Groq",
            "DeepSeek",
            "Mistral",
            "xAI",
            "OpenCode Go",
            "Ollama",
            "LM Studio",
            "Custom OpenAI-compatible",
        ]
    );
}

#[test]
fn the_local_providers_are_badged_and_prefilled() {
    assert!(Provider::Ollama.is_local());
    assert!(Provider::LmStudio.is_local());
    assert!(!Provider::OpenAi.is_local());
    assert_eq!(default_base_url(Provider::Ollama), "http://localhost:11434");
    assert_eq!(
        default_base_url(Provider::LmStudio),
        "http://localhost:1234/v1"
    );
    assert_eq!(default_base_url(Provider::CustomOpenAi), "");
}

#[test]
fn a_required_field_disables_the_test_with_a_reason() {
    let mut state = open_credentials(Provider::OpenAi);
    reduce(
        &mut state,
        PanelMessage::SetupLabelChanged("   ".to_owned()),
    );
    assert_eq!(
        setup(&state).validation().reason,
        Some("Enter a name for this connection")
    );
    reduce(
        &mut state,
        PanelMessage::SetupLabelChanged("Work".to_owned()),
    );
    assert_eq!(setup(&state).validation().reason, Some("Enter an API key"));
    assert!(!setup(&state).validation().test_enabled());

    fill_key(&mut state, 12);
    assert!(setup(&state).validation().test_enabled());
}

#[test]
fn ollama_hides_the_key_and_accepts_its_default_url() {
    let state = open_credentials(Provider::Ollama);
    assert!(!setup(&state).fields().show_key);
    assert!(setup(&state).validation().test_enabled());
}

#[test]
fn lm_studio_marks_the_key_optional_and_requires_a_url() {
    let mut state = open_credentials(Provider::LmStudio);
    assert!(setup(&state).fields().show_key);
    assert!(!setup(&state).fields().key_required);
    assert!(setup(&state).validation().test_enabled());

    reduce(
        &mut state,
        PanelMessage::SetupBaseUrlChanged("not a url".to_owned()),
    );
    assert_eq!(
        setup(&state).validation().reason,
        Some("Enter a valid http or https URL")
    );
    reduce(
        &mut state,
        PanelMessage::SetupBaseUrlChanged("https://example.test/v1".to_owned()),
    );
    assert!(setup(&state).validation().test_enabled());
}

#[test]
fn custom_requires_a_base_url() {
    let mut state = open_credentials(Provider::CustomOpenAi);
    assert_eq!(setup(&state).validation().reason, Some("Enter a base URL"));
    reduce(
        &mut state,
        PanelMessage::SetupBaseUrlChanged("http://127.0.0.1:8080/v1".to_owned()),
    );
    assert!(setup(&state).validation().test_enabled());
}

#[test]
fn testing_keeps_the_screen_and_a_stale_result_is_dropped() {
    let (mut state, first) = tested_state(Provider::OpenAi);
    assert_eq!(setup(&state).step, SetupStep::Testing);
    assert!(setup(&state).testing);
    assert_eq!(state.assistant.screen, PanelScreen::Setup);

    reduce(&mut state, PanelMessage::SetupBack);
    assert_eq!(setup(&state).step, SetupStep::Credentials);

    let effects = reduce(&mut state, PanelMessage::SetupTestRequested);
    let second = match effects.as_slice() {
        [PanelEffect::TestConnection { generation }] => *generation,
        other => panic!("unexpected effects: {other:?}"),
    };
    assert_ne!(first, second, "a new test has a new generation");

    reduce(
        &mut state,
        PanelMessage::SetupTested {
            generation: first,
            models: models(),
            listing_supported: true,
            suggested_default: Some("alpha-model".to_owned()),
        },
    );
    assert_eq!(
        setup(&state).step,
        SetupStep::Testing,
        "the stale result changed nothing"
    );
}

#[test]
fn a_test_failure_stays_on_credentials_with_the_inline_error() {
    let (mut state, generation) = tested_state(Provider::Anthropic);
    reduce(
        &mut state,
        PanelMessage::SetupTestFailed {
            generation,
            message: "The API key was rejected".to_owned(),
        },
    );
    let setup = setup(&state);
    assert_eq!(setup.step, SetupStep::Credentials);
    assert!(!setup.testing);
    assert_eq!(setup.error.as_deref(), Some("The API key was rejected"));
}

#[test]
fn a_successful_test_saves_at_once_with_the_suggested_default() {
    let (mut state, generation) = tested_state(Provider::OpenAi);
    let effects = reduce(
        &mut state,
        PanelMessage::SetupTested {
            generation,
            models: models(),
            listing_supported: true,
            suggested_default: Some("beta-model".to_owned()),
        },
    );
    assert!(
        matches!(effects.as_slice(), [PanelEffect::SaveConnection { .. }]),
        "a listing provider skips the model step: {effects:?}"
    );
    let setup = setup(&state);
    assert_eq!(setup.step, SetupStep::Saving);
    assert_eq!(setup.models.len(), 2);
    assert_eq!(setup.selected_model.as_deref(), Some("beta-model"));
}

#[test]
fn an_unsupported_listing_shows_a_model_id_field_and_needs_one_to_save() {
    let (mut state, generation) = tested_state(Provider::Ollama);
    reduce(
        &mut state,
        PanelMessage::SetupTested {
            generation,
            models: Vec::new(),
            listing_supported: false,
            suggested_default: None,
        },
    );
    let view = setup(&state);
    assert_eq!(view.step, SetupStep::Model);
    assert!(!view.listing_supported);
    assert!(!view.can_save(), "Save waits for a model id");

    reduce(
        &mut state,
        PanelMessage::SetupModelIdChanged("llama-3".to_owned()),
    );
    assert!(setup(&state).can_save());
    assert_eq!(setup(&state).model_to_save().as_deref(), Some("llama-3"));
}

#[test]
fn the_filter_narrows_the_model_list_case_insensitively() {
    let (mut state, generation) = tested_state(Provider::OpenAi);
    reduce(
        &mut state,
        PanelMessage::SetupTested {
            generation,
            models: models(),
            listing_supported: true,
            suggested_default: None,
        },
    );
    reduce(
        &mut state,
        PanelMessage::SetupModelFilterChanged("ALPHA".to_owned()),
    );
    let visible: Vec<&str> = setup(&state)
        .visible_models()
        .into_iter()
        .map(|model| model.id.as_str())
        .collect();
    assert_eq!(visible, vec!["alpha-model"]);
}

#[test]
fn back_walks_the_steps_and_cancel_returns_to_empty() {
    let (mut state, generation) = tested_state(Provider::OpenAi);
    reduce(
        &mut state,
        PanelMessage::SetupTested {
            generation,
            models: models(),
            listing_supported: true,
            suggested_default: None,
        },
    );
    assert_eq!(setup(&state).step, SetupStep::Saving);

    reduce(&mut state, PanelMessage::SetupBack);
    assert_eq!(setup(&state).step, SetupStep::Credentials);
    reduce(&mut state, PanelMessage::SetupBack);
    assert_eq!(setup(&state).step, SetupStep::Provider);
    reduce(&mut state, PanelMessage::SetupBack);
    assert_eq!(state.assistant.screen, PanelScreen::Empty);

    reduce(&mut state, PanelMessage::SetupCancel);
    assert_eq!(state.assistant.screen, PanelScreen::Empty);
}

#[test]
fn a_save_failure_returns_to_the_step_the_user_acted_on() {
    let (mut state, generation) = tested_state(Provider::OpenAi);
    reduce(
        &mut state,
        PanelMessage::SetupTested {
            generation,
            models: models(),
            listing_supported: true,
            suggested_default: None,
        },
    );
    assert_eq!(setup(&state).step, SetupStep::Saving);
    reduce(
        &mut state,
        PanelMessage::SetupSaveFailed("The key store refused".to_owned()),
    );
    assert_eq!(setup(&state).step, SetupStep::Credentials);
    assert_eq!(
        setup(&state).error.as_deref(),
        Some("The key store refused")
    );

    // A server that cannot list models saves from its typed-model step.
    let (mut state, generation) = tested_state(Provider::Ollama);
    reduce(
        &mut state,
        PanelMessage::SetupTested {
            generation,
            models: Vec::new(),
            listing_supported: false,
            suggested_default: None,
        },
    );
    reduce(
        &mut state,
        PanelMessage::SetupModelIdChanged("llama-3".to_owned()),
    );
    let effects = reduce(&mut state, PanelMessage::SetupSaveRequested);
    assert!(matches!(
        effects.as_slice(),
        [PanelEffect::SaveConnection { .. }]
    ));
    assert_eq!(setup(&state).step, SetupStep::Saving);

    reduce(
        &mut state,
        PanelMessage::SetupSaveFailed("The key store refused".to_owned()),
    );
    assert_eq!(setup(&state).step, SetupStep::Model);
    assert_eq!(
        setup(&state).error.as_deref(),
        Some("The key store refused")
    );
}

#[test]
fn a_saved_connection_becomes_active_and_shows_chat() {
    let (mut state, generation) = tested_state(Provider::OpenAi);
    reduce(
        &mut state,
        PanelMessage::SetupTested {
            generation,
            models: models(),
            listing_supported: true,
            suggested_default: None,
        },
    );
    reduce(&mut state, PanelMessage::SetupSaveRequested);

    let connection = Connection {
        id: ConnectionId::from_bytes([7; 16]),
        label: "Work".to_owned(),
        provider: Provider::OpenAi,
        base_url: String::new(),
        model_id: "alpha-model".to_owned(),
    };
    reduce(&mut state, PanelMessage::SetupSaved(connection.clone()));

    assert!(state.assistant.setup.is_none());
    assert_eq!(state.assistant.screen, PanelScreen::Chat);
    assert_eq!(state.assistant.chat.active, Some(connection.id));
    assert_eq!(
        state
            .assistant
            .chat
            .active_connection()
            .map(|row| &row.label),
        Some(&"Work".to_owned())
    );
    assert_eq!(
        state.assistant.focus,
        view_host::frame::assistant::PanelFocus::Composer
    );
}

#[test]
fn the_session_only_note_appears_when_the_keychain_is_missing() {
    let (mut state, generation) = tested_state(Provider::OpenAi);
    reduce(
        &mut state,
        PanelMessage::SetupTested {
            generation,
            models: models(),
            listing_supported: true,
            suggested_default: None,
        },
    );
    assert!(!setup(&state).session_only);
    reduce(&mut state, PanelMessage::SetupSessionOnlyKey);
    assert!(setup(&state).session_only);
}

#[test]
fn the_key_projection_only_carries_a_length() {
    let mut state = open_credentials(Provider::OpenAi);
    fill_key(&mut state, 9);
    let view = setup(&state);
    assert_eq!(view.key.length, 9);
    assert_eq!(view.key.masked_text().chars().count(), 9);
    assert!(!view.key.visible);

    reduce(&mut state, PanelMessage::SetupKeyVisibilityToggled);
    assert!(setup(&state).key.visible);
}
