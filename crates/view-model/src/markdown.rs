//! The deterministic Markdown subset parser and printer.
//!
//! Morph does not depend on a Markdown crate: the assistant transcript needs a
//! small, total parser with an exact round trip, and unsupported syntax must stay
//! visible rather than disappear. This module interprets only the constructs in
//! [`SUPPORTED_CONSTRUCTS`]; anything else becomes a [`MarkdownBlock::Literal`]
//! or [`Inline::Literal`] holding its source text.
//!
//! Limits are part of the contract: headings 1..=3, list depth 1..=3, tables up
//! to 8 columns and 50 rows. Excess structure becomes literal rather than being
//! silently truncated.

use crate::assistant::{Inline, ListItem, MarkdownBlock, MarkdownDoc};

/// The constructs this subset interprets, in canonical order.
///
/// The compiled Agents_Instructions embed this list, and a test compares the two
/// so the prompt and the parser cannot drift apart.
pub const SUPPORTED_CONSTRUCTS: &[&str] = &[
    "heading",
    "paragraph",
    "code-block",
    "list",
    "table",
    "bold",
    "italic",
    "code-span",
    "link",
];

// The table limits are public so the instructions' consistency test can
// compare them with the limits written down for the model.
/// The largest number of columns in a parsed table.
pub const MAX_TABLE_COLUMNS: usize = 8;
/// The largest number of body rows in a parsed table.
pub const MAX_TABLE_ROWS: usize = 50;

/// The deepest nested inline structure the scanner accepts.
const MAX_INLINE_DEPTH: usize = 4;

/// Parses a provider string.
pub fn parse(source: &str) -> MarkdownDoc {
    MarkdownDoc::new(parse_blocks(source))
}

/// Parses a byte fragment, replacing invalid UTF-8 with U+FFFD.
///
/// A stream fragment may end inside a code point; lossy conversion is the only
/// total reading that preserves the text around it.
pub fn parse_bytes(bytes: &[u8]) -> MarkdownDoc {
    parse(&String::from_utf8_lossy(bytes))
}

/// Prints the canonical Markdown spelling of `doc`.
pub fn print(doc: &MarkdownDoc) -> String {
    let blocks: Vec<String> = doc.blocks.iter().map(print_block).collect();
    if blocks.is_empty() {
        String::new()
    } else {
        let mut text = blocks.join("\n\n");
        text.push('\n');
        text
    }
}

// ---------------------------------------------------------------------------
// Block parsing
// ---------------------------------------------------------------------------

fn parse_blocks(source: &str) -> Vec<MarkdownBlock> {
    let lines: Vec<&str> = source
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let mut blocks = Vec::new();
    let mut paragraph: Vec<&str> = Vec::new();
    let mut index = 0;

    while index < lines.len() {
        let line = lines[index];

        if line.trim().is_empty() {
            flush_paragraph(&mut paragraph, &mut blocks);
            index += 1;
            continue;
        }

        if let Some(language) = fence_open(line) {
            flush_paragraph(&mut paragraph, &mut blocks);
            let mut end = index + 1;
            while end < lines.len() && !is_fence_close(lines[end]) {
                end += 1;
            }
            if end == lines.len() {
                // An unclosed fence is literal source, not an error.
                blocks.push(MarkdownBlock::Literal(lines[index..].join("\n")));
                return blocks;
            }
            let code = lines[index + 1..end].join("\n");
            blocks.push(MarkdownBlock::CodeBlock {
                language: language.map(str::to_owned),
                code,
            });
            index = end + 1;
            continue;
        }

        if line.trim_start().starts_with('#') {
            flush_paragraph(&mut paragraph, &mut blocks);
            match heading(line) {
                Some(block) => blocks.push(block),
                None => blocks.push(MarkdownBlock::Literal(line.to_owned())),
            }
            index += 1;
            continue;
        }

        if list_marker(line).is_some() {
            flush_paragraph(&mut paragraph, &mut blocks);
            let (block, next) = parse_list(&lines, index);
            blocks.push(block);
            index = next;
            continue;
        }

        if is_table_header(&lines, index) {
            flush_paragraph(&mut paragraph, &mut blocks);
            let (block, next) = parse_table(&lines, index);
            blocks.push(block);
            index = next;
            continue;
        }

        let trimmed = line.trim_start();
        if trimmed.starts_with('<') || trimmed.starts_with("![") || trimmed.starts_with("[^") {
            // HTML, images and footnotes are never interpreted.
            flush_paragraph(&mut paragraph, &mut blocks);
            blocks.push(MarkdownBlock::Literal(line.to_owned()));
            index += 1;
            continue;
        }

        paragraph.push(line);
        index += 1;
    }

    flush_paragraph(&mut paragraph, &mut blocks);
    blocks
}

fn flush_paragraph(paragraph: &mut Vec<&str>, blocks: &mut Vec<MarkdownBlock>) {
    if paragraph.is_empty() {
        return;
    }
    let text = paragraph.join("\n");
    blocks.push(MarkdownBlock::Paragraph(parse_inlines(&text)));
    paragraph.clear();
}

/// The language of an opening fence, or `None` when the line is not one.
///
/// `Some(None)` means a fence with no language; the outer option distinguishes
/// that from "not a fence".
fn fence_open(line: &str) -> Option<Option<&str>> {
    let trimmed = line.trim_start();
    let ticks = trimmed.chars().take_while(|c| *c == '`').count();
    if ticks < 3 {
        return None;
    }
    let rest = trimmed[ticks..].trim();
    if rest.contains('`') || rest.contains(' ') && rest.split_whitespace().count() > 1 {
        // A language is one token; anything else is not our fence.
        return None;
    }
    Some((!rest.is_empty()).then_some(rest))
}

fn is_fence_close(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.len() >= 3 && trimmed.chars().all(|c| c == '`')
}

fn heading(line: &str) -> Option<MarkdownBlock> {
    let trimmed = line.trim_start();
    let level = trimmed.chars().take_while(|c| *c == '#').count();
    if !(1..=3).contains(&level) {
        return None;
    }
    let rest = trimmed[level..].strip_prefix(' ')?;
    MarkdownBlock::heading(level as u8, parse_inlines(rest.trim()))
}

struct ListMarker {
    ordered: bool,
    depth: u8,
    text: String,
}

fn list_marker(line: &str) -> Option<ListMarker> {
    let indent = line.chars().take_while(|c| *c == ' ').count();
    let depth = u8::try_from(indent / 2 + 1).ok()?;
    if depth > 3 {
        return None;
    }
    let rest = &line[indent..];
    let (ordered, len) =
        if rest.starts_with("- ") || rest.starts_with("* ") || rest.starts_with("+ ") {
            (false, 2)
        } else {
            let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
            if digits == 0 || !rest[digits..].starts_with(". ") {
                return None;
            }
            (true, digits + 2)
        };
    let text = rest[len..].trim().to_owned();
    Some(ListMarker {
        ordered,
        depth,
        text,
    })
}

fn parse_list(lines: &[&str], start: usize) -> (MarkdownBlock, usize) {
    let first = list_marker(lines[start]).expect("the caller checked the first line");
    let mut items = Vec::new();
    let mut index = start;
    let mut source = Vec::new();

    while index < lines.len() {
        let Some(marker) = list_marker(lines[index]) else {
            break;
        };
        if marker.ordered != first.ordered {
            break;
        }
        source.push(lines[index]);
        match ListItem::new(marker.depth, parse_inlines(&marker.text)) {
            Some(item) => items.push(item),
            // A shape outside the subset makes the whole block literal.
            None => {
                return (MarkdownBlock::Literal(source.join("\n")), index + 1);
            }
        }
        index += 1;
    }

    match MarkdownBlock::list(first.ordered, items) {
        Some(block) => (block, index),
        None => (MarkdownBlock::Literal(source.join("\n")), index),
    }
}

fn is_table_header(lines: &[&str], index: usize) -> bool {
    if index + 1 >= lines.len() || !lines[index].contains('|') {
        return false;
    }
    let separator = lines[index + 1];
    separator.contains('|')
        && separator
            .split('|')
            .skip(1)
            .filter(|cell| !cell.trim().is_empty())
            .all(|cell| {
                let cell = cell.trim();
                !cell.is_empty() && cell.chars().all(|c| c == '-' || c == ':')
            })
        && separator
            .split('|')
            .skip(1)
            .filter(|cell| !cell.trim().is_empty())
            .count()
            > 0
}

fn table_cells(line: &str) -> Vec<String> {
    let trimmed = line.trim().trim_matches('|');
    split_unescaped(trimmed, '|')
        .into_iter()
        .map(|cell| cell.trim().to_owned())
        .collect()
}

/// Splits on `separator`, honouring a backslash only before the separator and
/// skipping code spans so a `|` inside backticks does not split the cell.
fn split_unescaped(text: &str, separator: char) -> Vec<String> {
    let characters: Vec<char> = text.chars().collect();
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut escaped = false;
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        if escaped {
            if character != separator {
                current.push('\\');
            }
            current.push(character);
            escaped = false;
            index += 1;
        } else if character == '\\' {
            escaped = true;
            index += 1;
        } else if character == '`' {
            let ticks = count_run(&characters, index, '`');
            if let Some(end) = find_run(&characters, index + ticks, '`', ticks) {
                current.extend(&characters[index..end + ticks]);
                index = end + ticks;
            } else {
                current.push(character);
                index += 1;
            }
        } else if character == separator {
            cells.push(std::mem::take(&mut current));
            index += 1;
        } else {
            current.push(character);
            index += 1;
        }
    }
    if escaped {
        current.push('\\');
    }
    cells.push(current);
    cells
}

fn parse_table(lines: &[&str], start: usize) -> (MarkdownBlock, usize) {
    let header_cells = table_cells(lines[start]);
    let mut source: Vec<&str> = vec![lines[start], lines[start + 1]];
    let mut rows = Vec::new();
    let mut index = start + 2;

    while index < lines.len() && lines[index].contains('|') && !lines[index].trim().is_empty() {
        source.push(lines[index]);
        rows.push(table_cells(lines[index]));
        index += 1;
    }

    let columns = header_cells.len();
    let too_wide = columns > MAX_TABLE_COLUMNS;
    let too_many = rows.len() > MAX_TABLE_ROWS;
    let ragged = rows.iter().any(|row| row.len() != columns);
    if too_wide || too_many || ragged {
        return (MarkdownBlock::Literal(source.join("\n")), index);
    }

    let header = header_cells
        .iter()
        .map(|cell| parse_inlines(cell))
        .collect();
    let rows: Vec<Vec<Vec<Inline>>> = rows
        .iter()
        .map(|row| row.iter().map(|cell| parse_inlines(cell)).collect())
        .collect();
    match MarkdownBlock::table(header, rows) {
        Some(block) => (block, index),
        None => (MarkdownBlock::Literal(source.join("\n")), index),
    }
}

// ---------------------------------------------------------------------------
// Inline parsing
// ---------------------------------------------------------------------------

fn parse_inlines(text: &str) -> Vec<Inline> {
    parse_inlines_depth(text, 0)
}

fn parse_inlines_depth(text: &str, depth: usize) -> Vec<Inline> {
    if depth > MAX_INLINE_DEPTH {
        return vec![Inline::Literal(text.to_owned())];
    }
    let characters: Vec<char> = text.chars().collect();
    let mut inlines = Vec::new();
    let mut text_run = String::new();
    let mut index = 0;

    while index < characters.len() {
        let character = characters[index];
        match character {
            '\\' => {
                if let Some(next) = characters.get(index + 1) {
                    text_run.push(*next);
                    index += 2;
                } else {
                    text_run.push('\\');
                    index += 1;
                }
            }
            '`' => {
                flush_text(&mut text_run, &mut inlines);
                let ticks = count_run(&characters, index, '`');
                let closed = find_run(&characters, index + ticks, '`', ticks);
                match closed {
                    Some(end) => {
                        let code: String = characters[index + ticks..end].iter().collect();
                        inlines.push(Inline::Code(code));
                        index = end + ticks;
                    }
                    None => {
                        push_literal(&mut inlines, &characters[index..]);
                        return inlines;
                    }
                }
            }
            '*' => {
                flush_text(&mut text_run, &mut inlines);
                let double = characters.get(index + 1) == Some(&'*');
                let marker = if double { "**" } else { "*" };
                let start = index + marker.len();
                match find_delimiter(&characters, start, marker) {
                    Some(end) => {
                        let inner: String = characters[start..end].iter().collect();
                        let parsed = parse_inlines_depth(&inner, depth + 1);
                        inlines.push(if double {
                            Inline::Bold(parsed)
                        } else {
                            Inline::Italic(parsed)
                        });
                        index = end + marker.len();
                    }
                    None => {
                        push_literal(&mut inlines, &characters[index..]);
                        return inlines;
                    }
                }
            }
            '[' => {
                flush_text(&mut text_run, &mut inlines);
                let following = characters.get(index + 1).copied();
                if following == Some('^') {
                    // A footnote reference stays source text.
                    let end = characters[index..]
                        .iter()
                        .position(|c| *c == ']')
                        .map(|offset| index + offset + 1)
                        .unwrap_or(characters.len());
                    push_literal(&mut inlines, &characters[index..end]);
                    index = end;
                    continue;
                }
                if following == Some('!') {
                    // An image stays source text.
                    let end = characters[index..]
                        .iter()
                        .position(|c| *c == ')')
                        .map(|offset| index + offset + 1)
                        .unwrap_or(characters.len());
                    push_literal(&mut inlines, &characters[index..end]);
                    index = end;
                    continue;
                }
                match parse_link(&characters, index) {
                    Some((label, target, end)) => {
                        inlines.push(Inline::Link {
                            label: parse_inlines_depth(&label, depth + 1),
                            target,
                        });
                        index = end;
                    }
                    None => {
                        push_literal(&mut inlines, &characters[index..]);
                        return inlines;
                    }
                }
            }
            '!' if characters.get(index + 1) == Some(&'[') => {
                flush_text(&mut text_run, &mut inlines);
                let end = characters[index..]
                    .iter()
                    .position(|c| *c == ')')
                    .map(|offset| index + offset + 1)
                    .unwrap_or(characters.len());
                push_literal(&mut inlines, &characters[index..end]);
                index = end;
            }
            '<' => {
                flush_text(&mut text_run, &mut inlines);
                let end = characters[index..]
                    .iter()
                    .position(|c| *c == '>')
                    .map(|offset| index + offset + 1);
                match end {
                    Some(end) => {
                        push_literal(&mut inlines, &characters[index..end]);
                        index = end;
                    }
                    None => {
                        push_literal(&mut inlines, &characters[index..]);
                        return inlines;
                    }
                }
            }
            _ => {
                text_run.push(character);
                index += 1;
            }
        }
    }

    flush_text(&mut text_run, &mut inlines);
    inlines
}

fn parse_link(characters: &[char], start: usize) -> Option<(String, String, usize)> {
    let close_bracket = find_char(characters, start + 1, ']')?;
    if characters.get(close_bracket + 1) != Some(&'(') {
        return None;
    }
    let close_paren = find_char(characters, close_bracket + 2, ')')?;
    let label: String = characters[start + 1..close_bracket].iter().collect();
    let target: String = characters[close_bracket + 2..close_paren].iter().collect();
    if target.trim().is_empty() || target.chars().any(char::is_whitespace) {
        return None;
    }
    Some((label, target, close_paren + 1))
}

fn find_char(characters: &[char], start: usize, wanted: char) -> Option<usize> {
    characters
        .iter()
        .enumerate()
        .skip(start)
        .find_map(|(index, character)| (*character == wanted).then_some(index))
}

fn count_run(characters: &[char], start: usize, wanted: char) -> usize {
    characters[start..]
        .iter()
        .take_while(|character| **character == wanted)
        .count()
}

fn find_run(characters: &[char], start: usize, wanted: char, length: usize) -> Option<usize> {
    let mut index = start;
    while index < characters.len() {
        if characters[index] == wanted {
            let run = count_run(characters, index, wanted);
            if run == length {
                return Some(index);
            }
            index += run;
        } else {
            index += 1;
        }
    }
    None
}

/// Finds `marker` not escaped by a backslash and not inside a code span.
fn find_delimiter(characters: &[char], start: usize, marker: &str) -> Option<usize> {
    let marker: Vec<char> = marker.chars().collect();
    let mut index = start;
    while index < characters.len() {
        let escaped = is_escaped(characters, start, index);
        if !escaped && characters[index] == '`' {
            let ticks = count_run(characters, index, '`');
            if let Some(end) = find_run(characters, index + ticks, '`', ticks) {
                index = end + ticks;
                continue;
            }
        }
        if index + marker.len() > characters.len() {
            return None;
        }
        if !escaped && characters[index..index + marker.len()] == marker[..] {
            return Some(index);
        }
        index += 1;
    }
    None
}

/// Whether the character at `index` has an odd number of backslashes before it.
fn is_escaped(characters: &[char], start: usize, index: usize) -> bool {
    let mut escaped = false;
    let mut previous = index;
    while previous > start {
        previous -= 1;
        if characters[previous] == '\\' {
            escaped = !escaped;
        } else {
            break;
        }
    }
    escaped
}

fn flush_text(text_run: &mut String, inlines: &mut Vec<Inline>) {
    if !text_run.is_empty() {
        inlines.push(Inline::Text(std::mem::take(text_run)));
    }
}

fn push_literal(inlines: &mut Vec<Inline>, source: &[char]) {
    if !source.is_empty() {
        inlines.push(Inline::Literal(source.iter().collect()));
    }
}

// ---------------------------------------------------------------------------
// Printing
// ---------------------------------------------------------------------------

fn print_block(block: &MarkdownBlock) -> String {
    match block {
        MarkdownBlock::Heading { level, content } => {
            format!(
                "{} {}",
                "#".repeat(usize::from(*level)),
                print_inlines(content)
            )
        }
        MarkdownBlock::Paragraph(content) => print_inlines(content),
        MarkdownBlock::CodeBlock { language, code } => {
            let fence = fence_for(code);
            let language = language.as_deref().unwrap_or("");
            format!("{fence}{language}\n{code}\n{fence}")
        }
        MarkdownBlock::List { ordered, items } => items
            .iter()
            .map(|item| {
                let indent = "  ".repeat(usize::from(item.depth.saturating_sub(1)));
                let marker = if *ordered { "1. " } else { "- " };
                format!("{indent}{marker}{}", print_inlines(&item.content))
            })
            .collect::<Vec<_>>()
            .join("\n"),
        MarkdownBlock::Table { header, rows } => {
            let mut lines = Vec::new();
            lines.push(print_row(header));
            lines.push(format!("| {} |", vec!["---"; header.len()].join(" | ")));
            for row in rows {
                lines.push(print_row(row));
            }
            lines.join("\n")
        }
        MarkdownBlock::Literal(text) => text.clone(),
    }
}

fn print_row(cells: &[Vec<Inline>]) -> String {
    let cells: Vec<String> = cells.iter().map(|cell| print_inlines(cell)).collect();
    format!("| {} |", cells.join(" | "))
}

/// A fence longer than every backtick run in `code`.
fn fence_for(code: &str) -> String {
    let mut longest = 0;
    let mut current = 0;
    for character in code.chars() {
        if character == '`' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    "`".repeat((longest + 1).max(3))
}

fn print_inlines(inlines: &[Inline]) -> String {
    inlines.iter().map(print_inline).collect()
}

fn print_inline(inline: &Inline) -> String {
    match inline {
        Inline::Text(text) => escape_text(text),
        Inline::Bold(content) => format!("**{}**", print_inlines(content)),
        Inline::Italic(content) => format!("*{}*", print_inlines(content)),
        Inline::Code(code) => {
            let fence = "`".repeat(longest_backtick_run(code) + 1);
            format!("{fence}{code}{fence}")
        }
        Inline::Link { label, target } => format!("[{}]({target})", print_inlines(label)),
        Inline::Literal(text) => text.clone(),
    }
}

fn longest_backtick_run(text: &str) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for character in text.chars() {
        if character == '`' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}

/// Escapes the characters that would otherwise start another construct.
fn escape_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '\\' | '*' | '`' | '[' | ']' | '<' | '|') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> Inline {
        Inline::Text(value.to_owned())
    }

    #[test]
    fn every_supported_construct_parses() {
        let source = "\
# Heading
## Second
### Third

A paragraph with **bold**, *italic*, `code` and [a link](https://example.com).

```rust
let x = 1;
```

- one
  - nested
1. first
2. second

| name | value |
| --- | --- |
| a | 1 |
";
        let doc = parse(source);
        assert!(matches!(
            &doc.blocks[0],
            MarkdownBlock::Heading { level: 1, content } if content == &vec![text("Heading")]
        ));
        assert!(matches!(
            &doc.blocks[1],
            MarkdownBlock::Heading { level: 2, .. }
        ));
        assert!(matches!(
            &doc.blocks[2],
            MarkdownBlock::Heading { level: 3, .. }
        ));
        assert!(matches!(&doc.blocks[3], MarkdownBlock::Paragraph(_)));
        assert!(matches!(
            &doc.blocks[4],
            MarkdownBlock::CodeBlock { language: Some(language), code } if language == "rust" && code == "let x = 1;"
        ));
        assert!(
            matches!(&doc.blocks[5], MarkdownBlock::List { ordered: false, items } if items.len() == 2)
        );
        assert!(
            matches!(&doc.blocks[6], MarkdownBlock::List { ordered: true, items } if items.len() == 2)
        );
        assert!(
            matches!(&doc.blocks[7], MarkdownBlock::Table { header, rows } if header.len() == 2 && rows.len() == 1)
        );
    }

    #[test]
    fn inline_constructs_parse_with_their_content() {
        let doc = parse("**bold** *italic* `code` [label](https://example.com)");
        let MarkdownBlock::Paragraph(inlines) = &doc.blocks[0] else {
            panic!("expected a paragraph");
        };
        assert!(matches!(&inlines[0], Inline::Bold(content) if content == &vec![text("bold")]));
        assert!(matches!(&inlines[2], Inline::Italic(content) if content == &vec![text("italic")]));
        assert!(matches!(&inlines[4], Inline::Code(code) if code == "code"));
        assert!(matches!(
            &inlines[6],
            Inline::Link { label, target } if label == &vec![text("label")] && target == "https://example.com"
        ));
    }

    #[test]
    fn an_http_target_is_kept_verbatim() {
        let doc = parse("[site](https://example.com/a?b=c)");
        let MarkdownBlock::Paragraph(inlines) = &doc.blocks[0] else {
            panic!("expected a paragraph");
        };
        assert!(matches!(
            &inlines[0],
            Inline::Link { target, .. } if target == "https://example.com/a?b=c"
        ));
    }

    #[test]
    fn html_image_and_footnote_stay_literal() {
        assert!(matches!(
            &parse("<div>x</div>").blocks[0],
            MarkdownBlock::Literal(source) if source == "<div>x</div>"
        ));
        assert!(matches!(
            &parse("![alt](image.png)").blocks[0],
            MarkdownBlock::Literal(source) if source == "![alt](image.png)"
        ));
        assert!(matches!(
            &parse("note[^1]").blocks[0],
            MarkdownBlock::Paragraph(inlines) if matches!(&inlines[1], Inline::Literal(source) if source == "[^1]")
        ));
    }

    #[test]
    fn an_unclosed_fence_stays_literal() {
        let doc = parse("```rust\nlet x = 1;");
        assert!(matches!(
            &doc.blocks[0],
            MarkdownBlock::Literal(source) if source == "```rust\nlet x = 1;"
        ));
    }

    #[test]
    fn unfinished_emphasis_stays_literal() {
        let doc = parse("**bold");
        let MarkdownBlock::Paragraph(inlines) = &doc.blocks[0] else {
            panic!("expected a paragraph");
        };
        assert_eq!(inlines, &vec![Inline::Literal("**bold".to_owned())]);
    }

    #[test]
    fn an_oversize_table_stays_literal() {
        let mut source = String::from(
            "| a | b | c | d | e | f | g | h | i |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- |\n",
        );
        source.push_str("| 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 |\n");
        assert!(matches!(
            &parse(&source).blocks[0],
            MarkdownBlock::Literal(_)
        ));
    }

    #[test]
    fn a_table_at_the_documented_limits_parses_and_one_over_does_not() {
        let header = (0..MAX_TABLE_COLUMNS)
            .map(|column| format!("c{column}"))
            .collect::<Vec<_>>()
            .join(" | ");
        let separator = vec!["---"; MAX_TABLE_COLUMNS].join(" | ");
        let row = |number: usize| {
            (0..MAX_TABLE_COLUMNS)
                .map(|column| format!("r{number}c{column}"))
                .collect::<Vec<_>>()
                .join(" | ")
        };
        let mut source = format!("| {header} |\n| {separator} |\n");
        for number in 0..MAX_TABLE_ROWS {
            source.push_str(&format!("| {} |\n", row(number)));
        }
        assert!(matches!(
            &parse(&source).blocks[0],
            MarkdownBlock::Table { header, rows }
                if header.len() == MAX_TABLE_COLUMNS && rows.len() == MAX_TABLE_ROWS
        ));

        let mut too_wide = format!("| {header} | extra |\n| {separator} | --- |\n");
        too_wide.push_str(&format!("| {} | x |\n", row(0)));
        assert!(matches!(
            &parse(&too_wide).blocks[0],
            MarkdownBlock::Literal(_)
        ));

        let mut too_many = source;
        too_many.push_str(&format!("| {} |\n", row(MAX_TABLE_ROWS)));
        assert!(matches!(
            &parse(&too_many).blocks[0],
            MarkdownBlock::Literal(_)
        ));
    }

    #[test]
    fn a_truncated_code_point_becomes_replacement_text() {
        let doc = parse_bytes(&[b'a', 0xF0, 0x9F]);
        assert!(matches!(&doc.blocks[0], MarkdownBlock::Paragraph(_)));
    }

    #[test]
    fn printing_uses_one_canonical_spelling() {
        let doc = parse("#  title  \n\n-  item\n");
        assert_eq!(print(&doc), "# title\n\n- item\n");
    }
}
