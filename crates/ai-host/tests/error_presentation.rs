//! Property 32: error presentation never exposes secrets or raw bodies.
//!
//! Feature: ai-panel, Property 32: Error presentation never exposes secrets or
//! raw bodies
//! **Validates: Requirements 7.8, 23.4, 23.11, 29.3**

use ai_host::agent::error_card;
use ai_host::redact::{REDACTED, Redactor};
use ai_host::{ProviderError, SecretString};
use proptest::prelude::*;
use view_model::assistant::Provider;

/// One provider, sampled from the eleven the panel lists.
fn provider() -> impl Strategy<Value = Provider> {
    prop::sample::select(Provider::ALL.to_vec())
}

/// A provider-key shape of at least sixteen characters.
fn secret() -> impl Strategy<Value = String> {
    (
        prop_oneof![
            Just("sk-"),
            Just("sk-ant-"),
            Just("sk-or-"),
            Just("gsk_"),
            Just("xai-"),
            Just("AIza"),
        ],
        "[A-Za-z0-9_-]{16,40}",
    )
        .prop_map(|(prefix, tail)| format!("{prefix}{tail}"))
}

/// Arbitrary text around the secret in a provider body.
fn surrounding() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            Just("error ".to_owned()),
            Just("{\"message\":\"".to_owned()),
            Just("HTTP 400 ".to_owned()),
            ("[a-zA-Z0-9 ,.:_-]{0,20}",).prop_map(|(text,)| text),
        ],
        0..6,
    )
    .prop_map(|parts| parts.concat())
}

/// One typed failure, exactly as the panel receives it.
fn failure() -> impl Strategy<Value = ProviderError> {
    (
        provider(),
        any::<Option<u64>>(),
        prop_oneof![
            Just(ProviderError::Authentication),
            Just(ProviderError::ContextOverflow),
            Just(ProviderError::ToolsUnsupported),
            Just(ProviderError::IncompleteStream),
            Just(ProviderError::Other {
                message: "the provider returned an unexpected response".to_owned(),
            }),
        ],
    )
        .prop_flat_map(|(provider, retry, common)| {
            let variant = prop_oneof![
                Just(ProviderError::Unreachable { provider }),
                Just(ProviderError::RefusedHost { provider }),
                Just(ProviderError::Timeout { provider }),
                Just(ProviderError::RateLimit {
                    retry_after_seconds: retry,
                }),
                Just(common),
            ];
            variant
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn a_presented_failure_carries_no_secret_or_body(
        error in failure(),
        secret in secret(),
        before in surrounding(),
        after in surrounding(),
    ) {
        let body = format!("{before}{secret}{after} RAW_BODY_MARKER");
        let display = error.to_string();
        let debug = format!("{error:?}");
        let card = error_card(error.clone());

        for shown in [&display, &debug, &card.title, &card.message] {
            prop_assert!(!shown.contains(&secret), "a presented failure held the key");
            prop_assert!(!shown.contains("RAW_BODY_MARKER"), "a presented failure held the raw body");
            prop_assert!(!shown.contains(&body), "a presented failure held the raw body");
        }
        prop_assert!(!card.actions.is_empty());
    }

    #[test]
    fn a_secret_is_removed_before_it_could_reach_a_message(
        secret in secret(),
        before in surrounding(),
        after in surrounding(),
    ) {
        let redactor = Redactor::new([secret.clone()]);
        let body = format!("{before}{secret}{after}");
        let safe = redactor.redact(&body);
        prop_assert!(!safe.contains(&secret));
        prop_assert_eq!(redactor.redact(&safe), safe.clone());
        let error = ProviderError::Other { message: safe };
        prop_assert!(!error.to_string().contains(&secret));
    }

    #[test]
    fn a_secret_wrapper_never_prints_its_value(secret in secret()) {
        let wrapped = SecretString::new(secret.clone());
        let debug = format!("{:?}", wrapped);
        prop_assert!(!wrapped.to_string().contains(&secret));
        prop_assert!(!debug.contains(&secret));
        prop_assert_eq!(wrapped.to_string(), REDACTED);
    }
}

#[test]
fn every_failure_variant_has_a_safe_fixed_presentation() {
    let provider = Provider::Anthropic;
    let failures = [
        ProviderError::Unreachable { provider },
        ProviderError::RefusedHost { provider },
        ProviderError::Timeout { provider },
        ProviderError::Authentication,
        ProviderError::RateLimit {
            retry_after_seconds: Some(3),
        },
        ProviderError::ContextOverflow,
        ProviderError::ToolsUnsupported,
        ProviderError::IncompleteStream,
        ProviderError::Other {
            message: "the provider returned an unexpected response".to_owned(),
        },
    ];
    for failure in failures {
        let card = error_card(failure.clone());
        assert!(!card.message.contains("sk-"));
        assert!(!card.message.contains('{'));
        assert_eq!(card.message, failure.to_string());
    }
}
