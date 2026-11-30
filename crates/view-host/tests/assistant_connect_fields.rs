//! Property 5: setup fields and validation follow the provider model.
//!
//! Task 11.3. Required by the maintainer's decision of 2026-11-30; it
//! complements the field-matrix examples of task 11.2.

use proptest::prelude::*;
use view_host::frame::assistant::{ProviderFields, SetupState, SetupStep, valid_base_url};
use view_model::assistant::Provider;

fn provider() -> impl Strategy<Value = Provider> {
    prop::sample::select(Provider::ALL.to_vec())
}

fn base_url() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::new()),
        Just("http://localhost:11434".to_owned()),
        Just("https://api.example.test/v1".to_owned()),
        Just("http://".to_owned()),
        Just("ftp://example.test".to_owned()),
        Just("http://exa mple.test".to_owned()),
        "[a-zA-Z0-9:/.-]{0,24}",
    ]
}

fn label() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("Work".to_owned()),
        Just("  ".to_owned()),
        "[a-z ]{0,12}",
    ]
}

// Feature: ai-panel, Property 5: Setup fields and validation follow the provider model
proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn setup_fields_and_validation_follow_the_provider_model(
        provider in provider(),
        label in label(),
        key_length in 0usize..80,
        base_url in base_url(),
    ) {
        let mut setup = SetupState::provider_step();
        setup.choose(provider);
        setup.label = label.clone();
        setup.key = view_host::frame::assistant::KeyProjection::new(key_length);
        if setup.fields().show_base_url {
            setup.base_url = base_url.clone();
        }
        setup.step = SetupStep::Credentials;

        let fields = setup.fields();
        prop_assert_eq!(fields, ProviderFields::for_provider(Some(provider)));
        prop_assert_eq!(fields.show_key, provider != Provider::Ollama);
        prop_assert_eq!(
            fields.key_required,
            !matches!(provider, Provider::Ollama | Provider::LmStudio | Provider::CustomOpenAi)
        );
        prop_assert_eq!(
            fields.show_base_url,
            matches!(provider, Provider::Ollama | Provider::LmStudio | Provider::CustomOpenAi)
        );

        let label_ok = !label.trim().is_empty();
        let key_ok = !fields.key_required || key_length > 0;
        let url_ok = !fields.show_base_url
            || (!base_url.trim().is_empty() && valid_base_url(&base_url));

        let validation = setup.validation();
        prop_assert_eq!(validation.test_enabled(), label_ok && key_ok && url_ok);

        if !fields.show_base_url {
            prop_assert_eq!(setup.base_url, view_host::frame::assistant::default_base_url(provider));
        }
        if setup.provider == Some(Provider::Ollama) {
            prop_assert!(!fields.show_key);
        }
    }
}
