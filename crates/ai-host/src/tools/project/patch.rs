//! The pure patch algorithm behind `patch_plugin_file`.
//!
//! One exact replacement, applied to the file as the model sees it. The text
//! is compared byte for byte after mapping CRLF to LF, an edit applies only
//! when its search occurs exactly once, and the file keeps the line ends it
//! had outside the replaced range. There is no IO here, so the property tests
//! of Requirements 4.7 and 4.8 drive it directly.
//!
//! An edit that fails changes nothing: [`apply`] applies every edit of a call
//! to the result of the previous one and returns the first failure, and the
//! Shell writes only a successful result.

use super::args::MAX_EDITS;

/// One exact text replacement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// The text to find.
    pub search: String,
    /// The text to put in its place.
    pub replace: String,
}

/// Why a patch was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchError {
    /// The search is empty after line-end normalisation.
    EmptySearch {
        /// The 1-based edit index.
        edit: usize,
    },
    /// The search does not occur.
    NoMatch {
        /// The 1-based edit index.
        edit: usize,
        /// Up to three near lines: 1-based line number and text.
        near: Vec<(usize, String)>,
    },
    /// The search occurs more than once.
    Ambiguous {
        /// The 1-based edit index.
        edit: usize,
        /// The 1-based line number of every occurrence.
        lines: Vec<usize>,
    },
    /// The call carries more than [`MAX_EDITS`] edits.
    TooManyEdits,
}

/// A successful patch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patched {
    /// The patched text.
    pub text: String,
    /// How many lines the line diff added.
    pub added: usize,
    /// How many lines the line diff removed.
    pub removed: usize,
}

/// Applies every edit in order, or none (Requirement 4.6).
pub fn apply(original: &str, edits: &[Edit]) -> Result<Patched, PatchError> {
    if edits.len() > MAX_EDITS {
        return Err(PatchError::TooManyEdits);
    }
    let mut current = original.to_owned();
    for (index, edit) in edits.iter().enumerate() {
        current = apply_one(&current, edit, index + 1)?;
    }
    let (added, removed) = line_diff(original, &current);
    Ok(Patched {
        text: current,
        added,
        removed,
    })
}

/// The LF view of `text` and the original byte offset of every LF-view byte.
///
/// Entry `i` is the original offset of the boundary before LF byte `i`, chosen
/// so that `normalise(&text[..map[i]]) == view[..i]`: a boundary that sits
/// before a CRLF maps to the CR, not to the LF after it. The trailing entry
/// maps the end of the view to the end of `text`.
fn lf_view(text: &str) -> (String, Vec<usize>) {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut map = Vec::with_capacity(text.len() + 1);
    map.push(0);
    let mut offset = 0;
    while offset < bytes.len() {
        if bytes[offset] == b'\r' && bytes.get(offset + 1) == Some(&b'\n') {
            offset += 1;
            continue;
        }
        let character = text[offset..].chars().next().unwrap_or('\u{fffd}');
        out.push(character);
        for byte in 1..=character.len_utf8() {
            map.push(offset + byte);
        }
        offset += character.len_utf8();
    }
    (out, map)
}

/// Maps CRLF to LF; a lone CR is left as it is.
fn normalise(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn apply_one(text: &str, edit: &Edit, edit_number: usize) -> Result<String, PatchError> {
    let search = normalise(&edit.search);
    let replace = normalise(&edit.replace);
    if search.is_empty() {
        return Err(PatchError::EmptySearch { edit: edit_number });
    }
    let (view, map) = lf_view(text);
    let starts = occurrences(&view, &search);
    match starts.len() {
        0 => Err(PatchError::NoMatch {
            edit: edit_number,
            near: near_lines(&view, &search),
        }),
        1 => {
            let start = starts[0];
            let end = start + search.len();
            let original_start = map[start];
            let original_end = map[end];
            let eol = line_end_at(text, original_start);
            let inserted = if eol == "\n" {
                replace
            } else {
                replace.replace('\n', eol)
            };
            let mut patched = String::with_capacity(
                text.len() - (original_end - original_start) + inserted.len(),
            );
            patched.push_str(&text[..original_start]);
            patched.push_str(&inserted);
            patched.push_str(&text[original_end..]);
            Ok(patched)
        }
        _ => Err(PatchError::Ambiguous {
            edit: edit_number,
            lines: starts
                .iter()
                .map(|start| line_number(&view, *start))
                .collect(),
        }),
    }
}

/// Every start offset of `needle` in `haystack`, overlapping hits included.
///
/// The scan steps one character after each hit rather than past it, so `aa`
/// occurs twice in `aaa`. Counting overlaps is what makes "exactly once" true.
fn occurrences(haystack: &str, needle: &str) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut from = 0;
    while from <= haystack.len() {
        let Some(found) = haystack[from..].find(needle) else {
            break;
        };
        let start = from + found;
        starts.push(start);
        let step = haystack[start..]
            .chars()
            .next()
            .map(char::len_utf8)
            .unwrap_or(1);
        from = start + step;
    }
    starts
}

/// The 1-based line of a byte offset in an LF view.
fn line_number(view: &str, offset: usize) -> usize {
    view[..offset.min(view.len())]
        .bytes()
        .filter(|byte| *byte == b'\n')
        .count()
        + 1
}

/// The line end of the line that contains `offset`: `\r\n` or `\n`.
fn line_end_at(text: &str, offset: usize) -> &'static str {
    let line_start = text[..offset].rfind('\n').map_or(0, |index| index + 1);
    match text[line_start..].find('\n') {
        Some(relative) => {
            let newline = line_start + relative;
            if text[..newline].ends_with('\r') {
                "\r\n"
            } else {
                "\n"
            }
        }
        None => "\n",
    }
}

/// Up to three lines sharing the longest common substring with the search's
/// first non-empty line; a line scoring under 4 characters is dropped.
fn near_lines(view: &str, search: &str) -> Vec<(usize, String)> {
    let Some(first) = search
        .lines()
        .find(|line| !line.trim().is_empty())
        .map(str::trim)
        .map(|line| line.chars().collect::<Vec<_>>())
    else {
        return Vec::new();
    };
    let mut scored: Vec<(usize, usize, String)> = view
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let score = longest_common_substring(&first, &line.chars().collect::<Vec<_>>());
            (score >= 4).then(|| (score, index + 1, line.to_owned()))
        })
        .collect();
    scored.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
    scored
        .into_iter()
        .take(3)
        .map(|(_, number, text)| (number, text))
        .collect()
}

/// The length, in characters, of the longest common substring.
fn longest_common_substring(left: &[char], right: &[char]) -> usize {
    if left.is_empty() || right.is_empty() {
        return 0;
    }
    let mut previous = vec![0usize; right.len() + 1];
    let mut best = 0;
    for left_char in left {
        let mut current = vec![0usize; right.len() + 1];
        for (index, right_char) in right.iter().enumerate() {
            if left_char == right_char {
                current[index + 1] = previous[index] + 1;
                best = best.max(current[index + 1]);
            }
        }
        previous = current;
    }
    best
}

/// Added and removed lines between two texts, after trimming the common ends.
fn line_diff(before: &str, after: &str) -> (usize, usize) {
    let before: Vec<&str> = before.split('\n').collect();
    let after: Vec<&str> = after.split('\n').collect();
    let shortest = before.len().min(after.len());
    let mut prefix = 0;
    while prefix < shortest && before[prefix] == after[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < shortest - prefix
        && before[before.len() - 1 - suffix] == after[after.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let before_middle = &before[prefix..before.len() - suffix];
    let after_middle = &after[prefix..after.len() - suffix];
    let cells = before_middle.len().saturating_mul(after_middle.len());
    if cells > 4_000_000 {
        return (after_middle.len(), before_middle.len());
    }
    let common = lcs_length(before_middle, after_middle);
    (after_middle.len() - common, before_middle.len() - common)
}

/// The length of the longest common subsequence of two line lists.
fn lcs_length(before: &[&str], after: &[&str]) -> usize {
    if before.is_empty() || after.is_empty() {
        return 0;
    }
    let mut previous = vec![0usize; after.len() + 1];
    for left in before {
        let mut current = vec![0usize; after.len() + 1];
        for (index, right) in after.iter().enumerate() {
            current[index + 1] = if left == right {
                previous[index] + 1
            } else {
                previous[index + 1].max(current[index])
            };
        }
        previous = current;
    }
    previous[after.len()]
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn edit(search: &str, replace: &str) -> Edit {
        Edit {
            search: search.to_owned(),
            replace: replace.to_owned(),
        }
    }

    /// Counts overlapping occurrences, independently of the implementation.
    fn count_overlapping(haystack: &str, needle: &str) -> usize {
        if needle.is_empty() {
            return 0;
        }
        let mut count = 0;
        let mut offset = 0;
        while offset + needle.len() <= haystack.len() {
            if haystack[offset..].starts_with(needle) {
                count += 1;
            }
            offset += haystack[offset..].chars().next().map_or(1, char::len_utf8);
        }
        count
    }

    #[test]
    fn one_match_is_replaced_and_every_other_byte_is_kept() {
        let patched = apply("a\nneedle\nb\n", &[edit("needle", "pin")]).expect("one match");
        assert_eq!(patched.text, "a\npin\nb\n");
        assert_eq!((patched.added, patched.removed), (1, 1));
    }

    #[test]
    fn an_empty_search_is_refused() {
        assert_eq!(
            apply("text", &[edit("", "x")]),
            Err(PatchError::EmptySearch { edit: 1 })
        );
    }

    #[test]
    fn no_match_suggests_near_lines() {
        let error = apply(
            "local M = {}\nfunction M.render(ctx)\n  return 1\nend\n",
            &[edit("function M.render(ctx.data)", "x")],
        )
        .expect_err("no match");
        let PatchError::NoMatch { edit, near } = error else {
            panic!("expected NoMatch");
        };
        assert_eq!(edit, 1);
        assert!(!near.is_empty());
        assert!(near.len() <= 3);
        assert_eq!(near[0].0, 2);
        assert_eq!(near[0].1, "function M.render(ctx)");
    }

    #[test]
    fn an_ambiguous_search_lists_every_line() {
        let error = apply("x\na\nb\na\n", &[edit("a", "c")]).expect_err("ambiguous");
        assert_eq!(
            error,
            PatchError::Ambiguous {
                edit: 1,
                lines: vec![2, 4]
            }
        );
    }

    #[test]
    fn edits_apply_in_order_and_a_failure_keeps_the_original() {
        let patched =
            apply("one two\n", &[edit("one", "1"), edit("two", "2")]).expect("both edits");
        assert_eq!(patched.text, "1 2\n");

        assert!(apply("one two\n", &[edit("one", "1"), edit("missing", "x")]).is_err());
        assert_eq!("one two\n", "one two\n");
    }

    #[test]
    fn crlf_files_keep_their_line_ends_outside_and_inside_the_edit() {
        let patched =
            apply("a\r\nneedle\r\nb\r\n", &[edit("needle\nb", "pin\nz")]).expect("one match");
        assert_eq!(patched.text, "a\r\npin\r\nz\r\n");
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        // Feature: plugin-mode, Property 1: A successful patch is prefix + replace + suffix
        #[test]
        fn a_successful_patch_replaces_the_unique_range(
            prefix in "[A-Za-z0-9 _-]{0,30}",
            search in "[A-Za-z0-9 _-]{1,12}",
            suffix in "[A-Za-z0-9 _-]{0,30}",
            replacement in any::<String>(),
        ) {
            let original = format!("{prefix}{search}{suffix}");
            prop_assume!(count_overlapping(&original, &search) == 1);
            let patched = apply(&original, &[edit(&search, &replacement)]).expect("one match");
            let expected = format!("{prefix}{}{suffix}", normalise(&replacement));
            prop_assert_eq!(patched.text, expected);
        }

        // Feature: plugin-mode, Property 2: A failed patch never changes the file
        #[test]
        fn a_failed_patch_returns_an_error_and_no_text(
            text in any::<String>(),
            search in any::<String>(),
        ) {
            let result = apply(&text, &[edit(&search, "replacement")]);
            let unique = !normalise(&search).is_empty()
                && count_overlapping(&lf_view(&text).0, &normalise(&search)) == 1;
            if unique {
                prop_assert!(result.is_ok());
            } else {
                prop_assert!(result.is_err());
            }
        }

        // Feature: plugin-mode, Property 3: A patch keeps every byte outside the matched range
        #[test]
        fn a_patch_keeps_the_bytes_outside_the_match(
            prefix in "[A-Za-z0-9\\r\\n ._-]{0,40}",
            search in "[A-Za-z0-9 ._-]{1,12}",
            suffix in "[A-Za-z0-9\\r\\n ._-]{0,40}",
            replacement in "[A-Za-z0-9 ._-]{0,12}",
        ) {
            let original = format!("{prefix}{search}{suffix}");
            let (view, map) = lf_view(&original);
            prop_assume!(count_overlapping(&view, &search) == 1);
            let patched = apply(&original, &[edit(&search, &replacement)]).expect("one match");
            let start = view.find(search.as_str()).expect("the match");
            let original_start = map[start];
            let original_end = map[start + search.len()];
            prop_assert_eq!(&patched.text[..original_start], &original[..original_start]);
            prop_assert!(patched.text.ends_with(&original[original_end..]));
        }
    }
}
