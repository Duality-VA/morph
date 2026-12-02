//! Uri_Action validation (Requirements 37.3, 37.6).
//!
//! The allowlist is a constant, and every URI reaches the Opener only through
//! [`CheckedUri`], so no code path can open an unchecked string.

/// The largest URI a Uri_Action may carry.
pub const MAX_URI_BYTES: usize = 2_048;

/// The schemes a Uri_Action may open. No plugin and no setting can extend it.
pub const URI_ALLOWLIST: [Scheme; 3] = [Scheme::Steam, Scheme::Http, Scheme::Https];

/// One allowed scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scheme {
    /// `steam:`
    Steam,
    /// `http:`
    Http,
    /// `https:`
    Https,
}

/// A URI that passed every check, with its scheme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedUri {
    text: String,
    scheme: Scheme,
}

impl CheckedUri {
    /// The URI as the plugin wrote it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Its allowlisted scheme.
    #[must_use]
    pub fn scheme(&self) -> Scheme {
        self.scheme
    }
}

/// Why a URI was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UriRefusal {
    /// The link is empty.
    #[error("the link is empty")]
    Empty,
    /// The link is too long.
    #[error("the link is longer than 2,048 bytes")]
    TooLong,
    /// The link contains a control character or a space.
    #[error("the link contains a control character or a space")]
    ControlCharacter,
    /// The link has no scheme.
    #[error("the link has no scheme")]
    NoScheme,
    /// The scheme is not allowlisted.
    #[error("links starting with {0}: are not allowed")]
    SchemeNotAllowed(String),
    /// An http or https URI has no host.
    #[error("the link has no host")]
    NoHost,
}

/// Checks one URI against Requirement 37.3. Pure; no IO.
///
/// # Errors
///
/// Returns the first refusal in the order of the design: empty, too long,
/// control or whitespace, no scheme, scheme not allowed, no host.
pub fn check(uri: &str) -> Result<CheckedUri, UriRefusal> {
    if uri.is_empty() {
        return Err(UriRefusal::Empty);
    }
    if uri.len() > MAX_URI_BYTES {
        return Err(UriRefusal::TooLong);
    }
    if uri
        .chars()
        .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err(UriRefusal::ControlCharacter);
    }
    let Some(colon) = uri.find(':') else {
        return Err(UriRefusal::NoScheme);
    };
    let scheme_text = &uri[..colon];
    if scheme_text.is_empty() || !valid_scheme(scheme_text) {
        return Err(UriRefusal::NoScheme);
    }
    let scheme = match scheme_text.to_ascii_lowercase().as_str() {
        "steam" => Scheme::Steam,
        "http" => Scheme::Http,
        "https" => Scheme::Https,
        _ => {
            let mut cut = scheme_text;
            while cut.len() > 32 {
                cut = &cut[..cut.len() - 1];
            }
            return Err(UriRefusal::SchemeNotAllowed(cut.to_owned()));
        }
    };
    match scheme {
        Scheme::Http | Scheme::Https => match url::Url::parse(uri) {
            Ok(parsed) if parsed.host_str().is_some_and(|host| !host.is_empty()) => {}
            _ => return Err(UriRefusal::NoHost),
        },
        Scheme::Steam => {
            let rest = &uri[colon + 1..];
            if !rest.starts_with("//") || rest.len() <= 2 {
                return Err(UriRefusal::NoHost);
            }
        }
    }
    Ok(CheckedUri {
        text: uri.to_owned(),
        scheme,
    })
}

/// `ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )` from RFC 3986.
fn valid_scheme(scheme: &str) -> bool {
    let mut characters = scheme.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && characters.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn allowed_schemes_pass() {
        for uri in [
            "https://example.org/games/x",
            "HTTPS://example.org/games/x",
            "http://example.org",
            "steam://run/12345",
        ] {
            let checked = check(uri).unwrap_or_else(|error| panic!("{uri}: {error}"));
            assert_eq!(checked.as_str(), uri);
        }
    }

    #[test]
    fn the_length_bound_is_exact() {
        let base = "https://example.org/";
        let fit = format!("{base}{}", "a".repeat(MAX_URI_BYTES - base.len()));
        assert_eq!(fit.len(), MAX_URI_BYTES);
        assert!(check(&fit).is_ok());
        let over = format!("{fit}a");
        assert_eq!(check(&over), Err(UriRefusal::TooLong));
    }

    #[test]
    fn empty_control_and_whitespace_are_refused() {
        assert_eq!(check(""), Err(UriRefusal::Empty));
        assert_eq!(
            check("https://example.org/a\nb"),
            Err(UriRefusal::ControlCharacter)
        );
        assert_eq!(
            check("https://example.org/a b"),
            Err(UriRefusal::ControlCharacter)
        );
        assert_eq!(
            check("https://example.org/a\u{0085}b"),
            Err(UriRefusal::ControlCharacter)
        );
    }

    #[test]
    fn schemes_are_checked_against_the_allowlist() {
        assert_eq!(check("example.org/x"), Err(UriRefusal::NoScheme));
        assert_eq!(
            check("file:///etc/passwd"),
            Err(UriRefusal::SchemeNotAllowed("file".to_owned()))
        );
        assert_eq!(
            check("javascript:alert(1)"),
            Err(UriRefusal::SchemeNotAllowed("javascript".to_owned()))
        );
        let long = format!("{}://host", "a".repeat(80));
        assert!(matches!(
            check(&long),
            Err(UriRefusal::SchemeNotAllowed(scheme)) if scheme.len() <= 32
        ));
    }

    /// An independent predicate written from Requirement 37.3.
    fn reference(uri: &str) -> bool {
        if uri.is_empty() || uri.len() > 2_048 {
            return false;
        }
        if uri.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return false;
        }
        let Some((scheme, rest)) = uri.split_once(':') else {
            return false;
        };
        let lower = scheme.to_ascii_lowercase();
        match lower.as_str() {
            "http" | "https" => {
                let Some(after) = rest.strip_prefix("//") else {
                    return false;
                };
                let host = after.split(['/', '?', '#']).next().unwrap_or_default();
                !host.is_empty() && host != "?"
            }
            "steam" => rest
                .strip_prefix("//")
                .is_some_and(|target| !target.is_empty()),
            _ => false,
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(200))]

        /// Property 27: only allowlisted, well-formed URIs pass the check.
        #[test]
        fn only_allowlisted_well_formed_uris_pass(
            uri in prop_oneof![
                any::<String>(),
                "https?://[a-z]{1,16}\\.[a-z]{2,6}(/[a-z0-9]{0,8})?",
                "steam://[a-z0-9/]{1,16}",
                "[A-Za-z]{0,8}:[^\u{0}-\u{1f}]{0,40}",
            ],
        ) {
            prop_assert_eq!(
                check(&uri).is_ok(),
                reference(&uri),
                "{}",
                format!("{uri:?}")
            );
        }
    }

    #[test]
    fn http_needs_a_host_and_steam_needs_a_target() {
        assert_eq!(check("https://"), Err(UriRefusal::NoHost));
        assert_eq!(check("https://?x"), Err(UriRefusal::NoHost));
        assert_eq!(check("steam:"), Err(UriRefusal::NoHost));
        assert_eq!(check("steam://"), Err(UriRefusal::NoHost));
    }
}
