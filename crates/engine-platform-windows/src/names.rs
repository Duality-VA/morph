//! Windows filename rules.
//!
//! The rules live here, not behind `#[cfg(windows)]`, so their unit tests run
//! on every target, Linux CI included. One rule function works over UTF-16
//! units; [`validate`] feeds it native names and
//! [`validate_windows_name_str`] feeds it test text.

use std::ffi::OsStr;

use engine_core::NameRule;

/// Characters Windows forbids in a name, besides the control range.
const FORBIDDEN: [char; 7] = ['<', '>', ':', '"', '|', '?', '*'];

/// Names Microsoft reserves, with or without an extension and in any case.
///
/// `COM0` and `LPT0` are not reserved; the list starts at 1. The superscript
/// digits are separate names: `COM¹` is reserved and `COM1` is not `COM¹`.
const RESERVED: [&str; 28] = [
    "CON",
    "PRN",
    "AUX",
    "NUL",
    "COM1",
    "COM2",
    "COM3",
    "COM4",
    "COM5",
    "COM6",
    "COM7",
    "COM8",
    "COM9",
    "COM\u{b9}",
    "COM\u{b2}",
    "COM\u{b3}",
    "LPT1",
    "LPT2",
    "LPT3",
    "LPT4",
    "LPT5",
    "LPT6",
    "LPT7",
    "LPT8",
    "LPT9",
    "LPT\u{b9}",
    "LPT\u{b2}",
    "LPT\u{b3}",
];

/// Applies the Windows rules to a native name.
///
/// On Windows the name is read through `encode_wide`, so a non-Unicode name is
/// measured the way the filesystem measures it. Everywhere else the function
/// exists only so the module compiles; it delegates to
/// [`validate_windows_name_str`] when the name is valid text.
pub fn validate(name: &OsStr) -> Result<(), NameRule> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let units: Vec<u16> = name.encode_wide().collect();
        check_units(&units)
    }
    #[cfg(not(windows))]
    match name.to_str() {
        Some(text) => validate_windows_name_str(text),
        // Windows paths are UTF-16, so this cannot happen on the target; on
        // another host the function exists only for compilation.
        None => Ok(()),
    }
}

/// Applies the Windows rules to `name` on every target.
///
/// The text is measured in UTF-16 units, so `TooLong` counts the way Windows
/// does: a non-BMP character is two units.
// On Windows only the tests below call this: a native name goes through
// [`validate`], which reads the OS's own UTF-16 units directly.
#[cfg_attr(windows, allow(dead_code))]
pub fn validate_windows_name_str(name: &str) -> Result<(), NameRule> {
    let units: Vec<u16> = name.encode_utf16().collect();
    check_units(&units)
}

/// The rule order Requirement 5.8 fixes, over UTF-16 units.
fn check_units(units: &[u16]) -> Result<(), NameRule> {
    let dot = u16::from(b'.');
    if units.is_empty() {
        return Err(NameRule::Empty);
    }
    if units == [dot] || units == [dot, dot] {
        return Err(NameRule::DotOrDotDot);
    }
    if units.contains(&0) {
        return Err(NameRule::Nul);
    }
    let slash = u16::from(b'/');
    let backslash = u16::from(b'\\');
    if units.contains(&slash) || units.contains(&backslash) {
        return Err(NameRule::Separator);
    }
    if let Some(unit) = units.iter().copied().find(|&unit| {
        let is_forbidden_control = (0x0001..=0x001f).contains(&unit);
        is_forbidden_control
            || char::from_u32(u32::from(unit)).is_some_and(|c| FORBIDDEN.contains(&c))
    }) {
        let character = char::from_u32(u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER);
        return Err(NameRule::ForbiddenCharacter(character));
    }
    let stem_length = units
        .iter()
        .position(|&unit| unit == dot)
        .unwrap_or(units.len());
    if RESERVED
        .iter()
        .any(|reserved| eq_ignore_ascii_case(&units[..stem_length], reserved))
    {
        return Err(NameRule::ReservedName);
    }
    let last = units[units.len() - 1];
    if last == dot || last == u16::from(b' ') {
        return Err(NameRule::TrailingDotOrSpace);
    }
    if units.len() > 255 {
        return Err(NameRule::TooLong);
    }
    Ok(())
}

/// Compares UTF-16 units against ASCII text, folding ASCII letters only.
fn eq_ignore_ascii_case(mut units: &[u16], text: &str) -> bool {
    let mut expected = text.encode_utf16();
    loop {
        match (units.split_first(), expected.next()) {
            (None, None) => return true,
            (Some((&left, rest)), Some(right)) => {
                if fold(left) != fold(right) {
                    return false;
                }
                units = rest;
            }
            _ => return false,
        }
    }
}

/// Lowercases one ASCII letter and leaves every other unit alone.
fn fold(unit: u16) -> u16 {
    if (u16::from(b'A')..=u16::from(b'Z')).contains(&unit) {
        unit + 32
    } else {
        unit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn check(name: &str) -> Result<(), NameRule> {
        validate_windows_name_str(name)
    }

    #[test]
    fn empty_and_dot_names_are_refused() {
        assert_eq!(check(""), Err(NameRule::Empty));
        assert_eq!(check("."), Err(NameRule::DotOrDotDot));
        assert_eq!(check(".."), Err(NameRule::DotOrDotDot));
    }

    #[test]
    fn nul_beats_every_later_rule() {
        assert_eq!(check("a\0b"), Err(NameRule::Nul));
        assert_eq!(check("con\0"), Err(NameRule::Nul));
        assert_eq!(check("a\0?"), Err(NameRule::Nul));
    }

    #[test]
    fn both_separators_are_refused() {
        assert_eq!(check("a/b"), Err(NameRule::Separator));
        assert_eq!(check("a\\b"), Err(NameRule::Separator));
    }

    #[test]
    fn each_forbidden_character_is_named() {
        for c in FORBIDDEN {
            assert_eq!(
                check(&format!("a{c}b")),
                Err(NameRule::ForbiddenCharacter(c)),
                "{c:?}"
            );
        }
        assert_eq!(check("a\u{1}b"), Err(NameRule::ForbiddenCharacter('\u{1}')));
        assert_eq!(
            check("a\u{1f}b"),
            Err(NameRule::ForbiddenCharacter('\u{1f}'))
        );
        // The first forbidden character is the one reported.
        assert_eq!(check("a?*"), Err(NameRule::ForbiddenCharacter('?')));
    }

    #[test]
    fn the_first_forbidden_character_in_the_name_is_reported() {
        assert_eq!(check("<>"), Err(NameRule::ForbiddenCharacter('<')));
        assert_eq!(check("x|y?"), Err(NameRule::ForbiddenCharacter('|')));
    }

    #[test]
    fn every_reserved_name_is_refused_with_and_without_an_extension() {
        for reserved in RESERVED {
            assert_eq!(check(reserved), Err(NameRule::ReservedName), "{reserved}");
            assert_eq!(
                check(&format!("{reserved}.txt")),
                Err(NameRule::ReservedName),
                "{reserved}.txt"
            );
            assert_eq!(
                check(&reserved.to_lowercase()),
                Err(NameRule::ReservedName),
                "lowercase {reserved}"
            );
            let mixed = reserved
                .chars()
                .enumerate()
                .map(|(i, c)| {
                    if i % 2 == 0 {
                        c.to_ascii_uppercase()
                    } else {
                        c.to_ascii_lowercase()
                    }
                })
                .collect::<String>();
            assert_eq!(
                check(&mixed),
                Err(NameRule::ReservedName),
                "mixed case {mixed}"
            );
        }
    }

    #[test]
    fn only_the_part_before_the_first_dot_is_checked_for_reserved_names() {
        assert_eq!(check("con.notes.txt"), Err(NameRule::ReservedName));
        assert_eq!(check("mycon.txt"), Ok(()));
        assert_eq!(check("con-artist.txt"), Ok(()));
    }

    #[test]
    fn the_superscript_forms_are_reserved_and_zero_is_not() {
        for reserved in [
            "COM\u{b9}",
            "COM\u{b2}",
            "COM\u{b3}",
            "LPT\u{b9}",
            "LPT\u{b2}",
            "LPT\u{b3}",
        ] {
            assert_eq!(check(reserved), Err(NameRule::ReservedName), "{reserved}");
        }
        assert_eq!(check("COM0"), Ok(()));
        assert_eq!(check("LPT0"), Ok(()));
    }

    #[test]
    fn a_trailing_dot_or_space_is_refused() {
        assert_eq!(check("notes."), Err(NameRule::TrailingDotOrSpace));
        assert_eq!(check("notes "), Err(NameRule::TrailingDotOrSpace));
        assert_eq!(check(" notes"), Ok(()));
        assert_eq!(check("no tes"), Ok(()));
    }

    #[test]
    fn the_reserved_rule_beats_the_trailing_dot_rule() {
        assert_eq!(check("con."), Err(NameRule::ReservedName));
        // A trailing space is part of the stem, so "nul " is not the reserved
        // name and falls through to the trailing-space rule.
        assert_eq!(check("nul "), Err(NameRule::TrailingDotOrSpace));
    }

    #[test]
    fn the_length_limit_counts_utf16_units_without_splitting_a_non_bmp_character() {
        // U+1D11E is two UTF-16 units.
        let non_bmp = '\u{1d11e}';
        let at_limit = format!("{}{}", "a".repeat(253), non_bmp);
        assert_eq!(at_limit.encode_utf16().count(), 255);
        assert_eq!(check(&at_limit), Ok(()));

        let past_limit = format!("{}{}", "a".repeat(254), non_bmp);
        assert_eq!(past_limit.encode_utf16().count(), 256);
        assert_eq!(check(&past_limit), Err(NameRule::TooLong));

        let plain = "a".repeat(255);
        assert_eq!(check(&plain), Ok(()));
        assert_eq!(check(&"a".repeat(256)), Err(NameRule::TooLong));
    }

    #[test]
    fn the_names_requirement_11_accepts_are_accepted() {
        for name in [
            ".gitignore",
            " leading",
            "x.y",
            "naive",
            "a b",
            "interior space",
        ] {
            assert_eq!(check(name), Ok(()), "{name:?}");
        }
    }

    proptest! {
        // Feature: engine-operations, Property 4: `validate_name` is total
        // **Validates: Requirements 5.8, 5.9, 24.4**
        #[test]
        fn p4_windows_rules_are_total(name in any::<String>()) {
            let got = validate_windows_name_str(&name);
            let units: Vec<u16> = name.encode_utf16().collect();
            let expected = reference(&units);
            prop_assert_eq!(got.err(), expected);
        }
    }

    /// An independent implementation of Requirement 5.8's order, used only to
    /// check the function under test.
    fn reference(units: &[u16]) -> Option<NameRule> {
        let dot = u16::from(b'.');
        if units.is_empty() {
            return Some(NameRule::Empty);
        }
        if units == [dot] || units == [dot, dot] {
            return Some(NameRule::DotOrDotDot);
        }
        if units.contains(&0) {
            return Some(NameRule::Nul);
        }
        if units.contains(&u16::from(b'/')) || units.contains(&u16::from(b'\\')) {
            return Some(NameRule::Separator);
        }
        for &unit in units {
            let is_control = (1..=0x1f).contains(&unit);
            let is_forbidden =
                char::from_u32(u32::from(unit)).is_some_and(|c| FORBIDDEN.contains(&c));
            if is_control || is_forbidden {
                return Some(NameRule::ForbiddenCharacter(
                    char::from_u32(u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER),
                ));
            }
        }
        let stem_length = units
            .iter()
            .position(|&unit| unit == dot)
            .unwrap_or(units.len());
        let stem: String = String::from_utf16_lossy(&units[..stem_length]);
        if RESERVED
            .iter()
            .any(|reserved| stem.eq_ignore_ascii_case(reserved))
        {
            return Some(NameRule::ReservedName);
        }
        if matches!(units.last(), Some(&unit) if unit == dot || unit == u16::from(b' ')) {
            return Some(NameRule::TrailingDotOrSpace);
        }
        if units.len() > 255 {
            return Some(NameRule::TooLong);
        }
        None
    }
}
