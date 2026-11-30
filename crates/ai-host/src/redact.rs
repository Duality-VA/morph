//! Secret redaction for everything Morph persists, logs or displays.
//!
//! Redaction runs in three passes: every active saved key by exact match
//! (longest first), the provider adapter's baseline detector, then Morph's own
//! provider-prefix patterns. The replacement is always the same literal
//! `[redacted]`, so redacting twice changes nothing.
//!
//! No Rig name appears in this module: the adapter installs its detector as a
//! plain callback, and the callback is crate-private.

use std::fmt;
use std::sync::Arc;

/// The one replacement text.
pub const REDACTED: &str = "[redacted]";

/// Morph's own provider-key prefixes.
const PREFIXES: &[&str] = &["sk-ant-", "sk-or-", "sk-", "gsk_", "xai-", "AIza"];

/// The shortest candidate worth replacing.
const MIN_SECRET_LEN: usize = 16;

/// A callback that applies an adapter's own detector.
type Baseline = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// Redacts secret-looking text.
#[derive(Clone)]
pub struct Redactor {
    keys: Vec<String>,
    baseline: Option<Baseline>,
}

impl fmt::Debug for Redactor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Redactor")
            .field("key_count", &self.keys.len())
            .field("has_baseline", &self.baseline.is_some())
            .finish()
    }
}

impl Redactor {
    /// A redactor for `keys`, with the provider adapter's baseline detector.
    ///
    /// Empty keys are dropped and the rest are tried longest first, so a key
    /// that contains another cannot leave the longer one partly visible.
    pub fn new(keys: impl IntoIterator<Item = String>) -> Self {
        let mut keys: Vec<String> = keys.into_iter().filter(|key| !key.is_empty()).collect();
        keys.sort_by_key(|key| std::cmp::Reverse(key.len()));
        Self {
            keys,
            baseline: None,
        }
        .with_provider_baseline()
    }

    /// Installs the provider adapter's baseline detector.
    pub fn with_baseline(mut self, baseline: Baseline) -> Self {
        self.baseline = Some(baseline);
        self
    }

    /// Installs the adapter's Rig-backed detector as the middle pass.
    ///
    /// This crate-private setter keeps every Rig name out of this module: the
    /// callback is built in the private adapter and is a plain function here.
    pub(crate) fn with_provider_baseline(mut self) -> Self {
        self.baseline = Some(crate::providers::baseline_redactor());
        self
    }

    /// Replaces every saved key and every recognized key form.
    pub fn redact(&self, text: &str) -> String {
        let mut redacted = text.to_owned();
        for key in &self.keys {
            redacted = redacted.replace(key.as_str(), REDACTED);
        }
        if let Some(baseline) = &self.baseline {
            redacted = baseline(&redacted);
        }
        redact_patterns(&redacted)
    }
}

/// Replaces provider-prefix tokens, ignoring short candidates.
fn redact_patterns(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut token = String::new();

    for character in text.chars() {
        if is_token_character(character) {
            token.push(character);
        } else {
            flush_token(&mut token, &mut output);
            output.push(character);
        }
    }
    flush_token(&mut token, &mut output);
    output
}

fn flush_token(token: &mut String, output: &mut String) {
    if token.is_empty() {
        return;
    }
    match secret_start(token) {
        Some(start) => {
            output.push_str(&token[..start]);
            output.push_str(REDACTED);
        }
        None => output.push_str(token),
    }
    token.clear();
}

/// The byte index where a provider-key prefix begins, when the suffix is long
/// enough to be a key.
///
/// A key pasted directly after a word has no separator, so the prefix is
/// searched inside the token rather than only at its start. The earliest
/// qualifying match wins, not the first prefix in the list: a `gsk_` key that
/// also contains `sk-` must be cut at `gsk_`, otherwise the leftover `gsk_`
/// tail would be redacted a second time and the operation would stop being
/// idempotent. A false positive costs a few redacted words; a false negative
/// would store a key.
fn secret_start(token: &str) -> Option<usize> {
    PREFIXES
        .iter()
        .filter_map(|prefix| token.find(prefix))
        .filter(|start| token.len() - start >= MIN_SECRET_LEN)
        .min()
}

fn is_token_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '-' || character == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_key_is_replaced_and_redaction_is_idempotent() {
        let key = "sk-abcdefghijklmnopqrstuvwxyz";
        let redactor = Redactor::new([key.to_owned()]);
        let once = redactor.redact(&format!("key={key}&next"));
        assert!(!once.contains(key));
        assert_eq!(once, "key=[redacted]&next");
        assert_eq!(redactor.redact(&once), once);
    }

    #[test]
    fn the_longest_key_wins() {
        let long = "sk-abcdefghijklmnopqrstuvwxyz";
        let short = "sk-abcdefghijkl";
        let redactor = Redactor::new([short.to_owned(), long.to_owned()]);
        let text = redactor.redact(long);
        assert_eq!(text, REDACTED);
    }

    #[test]
    fn provider_prefixes_are_recognized() {
        let cases = [
            "sk-abcdefghijklmnop",
            "sk-ant-abcdefghijklmnop",
            "sk-or-abcdefghijklmnop",
            "gsk_abcdefghijklmnop",
            "xai-abcdefghijklmnop",
            "AIzaabcdefghijklmnop",
        ];
        for secret in cases {
            let redactor = Redactor::new(Vec::new());
            assert_eq!(redactor.redact(secret), REDACTED, "{secret}");
        }
    }

    #[test]
    fn short_candidates_and_ordinary_words_are_kept() {
        let redactor = Redactor::new(Vec::new());
        assert_eq!(redactor.redact("sk-short"), "sk-short");
        assert_eq!(
            redactor.redact("this is ordinary text"),
            "this is ordinary text"
        );
    }

    #[test]
    fn the_baseline_callback_runs_between_the_passes() {
        let redactor = Redactor::new(Vec::new())
            .with_baseline(Arc::new(|text: &str| text.replace("secret", REDACTED)));
        assert_eq!(
            redactor.redact("a secret sk-abcdefghijklmnop"),
            "a [redacted] [redacted]"
        );
    }
}
