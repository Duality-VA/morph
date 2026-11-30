//! Property 42: redaction is complete and idempotent.
//!
//! Feature: ai-panel, Property 42: Redaction is complete and idempotent
//! **Validates: Requirements 28.1, 28.2, 28.4**

use ai_host::redact::{REDACTED, Redactor};
use proptest::prelude::*;

/// A body fragment that may or may not contain a secret.
fn body() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            Just("plain text ".to_owned()),
            Just("a key ".to_owned()),
            ("[a-zA-Z0-9 _.-]{0,12}",).prop_map(|(text,)| text),
            prop::collection::vec(any::<char>(), 0..12)
                .prop_map(|chars| chars.into_iter().collect()),
        ],
        0..8,
    )
    .prop_map(|parts| parts.concat())
}

/// One of the supported provider-key shapes, at least sixteen characters.
fn provider_secret() -> impl Strategy<Value = String> {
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

/// An arbitrary saved key of at least sixteen characters.
fn saved_key() -> impl Strategy<Value = String> {
    "[A-Za-z0-9_-]{16,48}"
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn a_provider_key_never_survives(
        secret in provider_secret(),
        before in body(),
        after in body(),
    ) {
        let redactor = Redactor::new(Vec::new());
        let text = format!("{before}{secret}{after}");
        let once = redactor.redact(&text);
        prop_assert!(!once.contains(&secret));
        prop_assert_eq!(redactor.redact(&once), once);
    }

    #[test]
    fn a_saved_key_never_survives(
        key in saved_key(),
        before in body(),
        after in body(),
    ) {
        let redactor = Redactor::new([key.clone()]);
        let text = format!("{before}{key}{after}");
        let once = redactor.redact(&text);
        prop_assert!(!once.contains(&key));
        prop_assert_eq!(redactor.redact(&once), once);
    }

    #[test]
    fn redaction_is_idempotent_for_arbitrary_text(text in body()) {
        let redactor = Redactor::new(["sk-abcdefghijklmnop".to_owned()]);
        let once = redactor.redact(&text);
        prop_assert_eq!(redactor.redact(&once), once);
    }
}

#[test]
fn the_replacement_is_the_documented_literal() {
    let redactor = Redactor::new(Vec::new());
    assert_eq!(redactor.redact("sk-abcdefghijklmnop"), REDACTED);
}
