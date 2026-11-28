//! Natural, case-insensitive name order (`view.md` §6.1, D11).
//!
//! Names are compared as a sequence of [`Natural_Token`]s: maximal runs of ASCII
//! digits, or one character that is not an ASCII digit. Digit runs compare by numeric
//! value without parsing them into an integer; other characters compare after
//! per-character Unicode lowercasing. A digit run sorts before a non-digit character,
//! and a proper prefix sorts first.

use std::cmp::Ordering;

/// Compares two names in natural, case-insensitive order.
pub fn cmp(a: &str, b: &str) -> Ordering {
    cmp_chars(a.chars(), b.chars())
}

/// The same natural order over two character sequences.
///
/// A caller can use this to compare text it produces lazily, such as the `kind` label,
/// without building a `String`.
pub fn cmp_chars<A, B>(a: A, b: B) -> Ordering
where
    A: Iterator<Item = char>,
    B: Iterator<Item = char>,
{
    let mut a = a.peekable();
    let mut b = b.peekable();

    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(left), Some(right)) => {
                let left_digit = left.is_ascii_digit();
                let right_digit = right.is_ascii_digit();

                match (left_digit, right_digit) {
                    (true, false) => return Ordering::Less,
                    (false, true) => return Ordering::Greater,
                    (true, true) => {
                        // Skip leading zeros: they carry no numeric value, and a run
                        // that is entirely zero equals every other zero run.
                        while a.peek() == Some(&'0') {
                            let _ = a.next();
                        }
                        while b.peek() == Some(&'0') {
                            let _ = b.next();
                        }

                        let mut first_difference = Ordering::Equal;
                        loop {
                            let left_digit = a.peek().copied().filter(char::is_ascii_digit);
                            let right_digit = b.peek().copied().filter(char::is_ascii_digit);

                            match (left_digit, right_digit) {
                                (None, None) => break,
                                (None, Some(_)) => return Ordering::Less,
                                (Some(_), None) => return Ordering::Greater,
                                (Some(left), Some(right)) => {
                                    let _ = a.next();
                                    let _ = b.next();
                                    if first_difference == Ordering::Equal {
                                        first_difference = left.cmp(&right);
                                    }
                                }
                            }
                        }

                        if first_difference != Ordering::Equal {
                            return first_difference;
                        }
                    }
                    (false, false) => {
                        let order = left.to_lowercase().cmp(right.to_lowercase());
                        let _ = a.next();
                        let _ = b.next();
                        if order != Ordering::Equal {
                            return order;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn natural_examples_match_the_spec() {
        assert_eq!(cmp("file2", "file10"), Ordering::Less);
        assert_eq!(cmp("a", "B"), Ordering::Less);
        assert_eq!(cmp("Apple", "apple"), Ordering::Equal);
        assert_eq!(cmp("2fast", "alpha"), Ordering::Less);
        assert_eq!(cmp("file2", "filea"), Ordering::Less);
        assert_eq!(cmp("1", "_"), Ordering::Less);
        assert_eq!(cmp("file", "file2"), Ordering::Less);
    }

    #[test]
    fn leading_zeros_are_equal() {
        assert_eq!(cmp("02", "2"), Ordering::Equal);
        assert_eq!(cmp("a002", "a2"), Ordering::Equal);
        assert_eq!(cmp("000", "0"), Ordering::Equal);
    }

    #[test]
    fn long_digit_runs_do_not_overflow() {
        let long = "9".repeat(50);
        assert_eq!(cmp(&long, "1"), Ordering::Greater);
        assert_eq!(
            cmp(&format!("{long}0"), &format!("{long}1")),
            Ordering::Less
        );
    }

    #[test]
    fn empty_all_digit_and_multibyte_names_are_total() {
        assert_eq!(cmp("", ""), Ordering::Equal);
        assert_eq!(cmp("", "a"), Ordering::Less);
        assert_eq!(cmp("123", "123"), Ordering::Equal);
        assert_eq!(cmp("Ä", "ä"), Ordering::Equal);
        assert_eq!(cmp("ä", "b"), Ordering::Greater);
    }

    #[test]
    fn cmp_and_cmp_chars_agree() {
        for (left, right) in [
            ("file2", "file10"),
            ("Apple", "apple"),
            ("2fast", "alpha"),
            ("a", "B"),
            ("", "x"),
        ] {
            assert_eq!(cmp(left, right), cmp_chars(left.chars(), right.chars()));
        }
    }

    // Feature: view-templates, Property 3: A digit-led name sorts before a letter-led one
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn digit_led_names_sort_first(
            digit in prop::char::range('0', '9'),
            letter in prop::char::range('a', 'z'),
            left_tail in ".*",
            right_tail in ".*",
        ) {
            let left = format!("{digit}{left_tail}");
            let right = format!("{letter}{right_tail}");
            prop_assert_eq!(cmp(&left, &right), Ordering::Less);
        }
    }
}
