//! Linux filename rules.
//!
//! Linux only adds a length limit to the portable rules: a single path
//! component may not exceed 255 bytes, whatever the name contains.

use std::ffi::OsStr;

use engine_core::NameRule;
use engine_fs_local::names::portable_rules;

/// Applies the portable rules, then refuses a name longer than 255 bytes.
///
/// The check is on the native bytes, so a multi-byte name is measured the way
/// the kernel measures it. Pure: no syscall and no panic.
pub fn validate_name(name: &OsStr) -> Result<(), NameRule> {
    portable_rules(name)?;
    if name.as_encoded_bytes().len() > 255 {
        return Err(NameRule::TooLong);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn the_255_byte_limit_is_exact() {
        let accepted = "a".repeat(255);
        let refused = "a".repeat(256);
        assert_eq!(validate_name(OsStr::new(&accepted)), Ok(()));
        assert_eq!(validate_name(OsStr::new(&refused)), Err(NameRule::TooLong));
    }

    #[test]
    fn the_limit_counts_bytes_not_characters() {
        // 128 characters, 256 bytes in UTF-8: too long.
        let name = "\u{e9}".repeat(128);
        assert_eq!(name.chars().count(), 128);
        assert_eq!(validate_name(OsStr::new(&name)), Err(NameRule::TooLong));

        // 127 characters, 254 bytes: accepted.
        let name = "\u{e9}".repeat(127);
        assert_eq!(validate_name(OsStr::new(&name)), Ok(()));
    }

    #[test]
    fn portable_rules_come_first() {
        assert_eq!(validate_name(OsStr::new("")), Err(NameRule::Empty));
        assert_eq!(validate_name(OsStr::new(".")), Err(NameRule::DotOrDotDot));
        assert_eq!(validate_name(OsStr::new("a/b")), Err(NameRule::Separator));
        // A too-long name still reports the earlier rule it breaks.
        let with_separator = format!("{}/x", "a".repeat(300));
        assert_eq!(
            validate_name(OsStr::new(&with_separator)),
            Err(NameRule::Separator)
        );
    }

    proptest! {
        // Feature: engine-operations, Property 4: `validate_name` is total
        // **Validates: Requirements 5.8, 5.9, 24.4**
        #[test]
        fn p4_validate_name_is_total_for_any_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
            use std::os::unix::ffi::OsStrExt;
            let name = OsStr::from_bytes(&bytes);
            let got = validate_name(name);
            // An independent reference: the first broken rule, in order.
            let expected = if bytes.is_empty() {
                Some(NameRule::Empty)
            } else if bytes == b"." || bytes == b".." {
                Some(NameRule::DotOrDotDot)
            } else if bytes.contains(&0) {
                Some(NameRule::Nul)
            } else if bytes.contains(&b'/') {
                Some(NameRule::Separator)
            } else if bytes.len() > 255 {
                Some(NameRule::TooLong)
            } else {
                None
            };
            prop_assert_eq!(got.err(), expected);
        }
    }
}
