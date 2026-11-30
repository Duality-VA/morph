//! Property 15: printing and parsing a valid document round trips.
//!
//! Feature: ai-panel, Property 15: Markdown printing and parsing round trip
//! **Validates: Requirements 13.1, 13.3, 13.4**

use proptest::prelude::*;
use view_model::assistant::{Inline, ListItem, MarkdownBlock, MarkdownDoc};
use view_model::markdown::{parse, print};

/// Text that stays on one line and contains nothing the printer must break.
fn plain_text() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            Just('a'),
            Just('b'),
            Just(' '),
            Just('*'),
            Just('`'),
            Just('['),
            Just(']'),
            Just('<'),
            Just('|'),
            Just('\\'),
            Just('é'),
            Just('→'),
        ],
        1..8,
    )
    .prop_map(|characters| {
        let mut text: String = characters.into_iter().collect();
        // The canonical spelling trims spaces at a heading, list item or table
        // cell boundary, so a generated text must not begin or end with one.
        if text.starts_with(' ') {
            text.insert(0, 'x');
        }
        if text.ends_with(' ') {
            text.pop();
            text.push('x');
        }
        text
    })
}

fn inline(depth: u32) -> impl Strategy<Value = Inline> {
    let leaf = prop_oneof![
        plain_text().prop_map(Inline::Text),
        prop::collection::vec(
            any::<char>().prop_filter("one line", |c| *c != '\n' && *c != '\r' && *c != '`'),
            1..8
        )
        .prop_map(|chars| Inline::Code(chars.into_iter().collect())),
        ("[a-z]{1,20}", "[A-Za-z0-9_./-]{1,20}").prop_map(|(label, target)| Inline::Link {
            label: vec![Inline::Text(label)],
            target,
        }),
    ];
    if depth == 0 {
        leaf.boxed()
    } else {
        prop_oneof![
            leaf,
            prop::collection::vec(inline(0), 1..4).prop_map(Inline::Bold),
            prop::collection::vec(inline(0), 1..4).prop_map(Inline::Italic),
        ]
        .boxed()
    }
}

/// Merges adjacent text and code spans, the one shape the canonical printer
/// cannot keep apart: two adjacent code spans would form one longer fence.
fn canonical(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut merged: Vec<Inline> = Vec::new();
    for inline in inlines.into_iter().map(canonical_inline) {
        match (merged.last_mut(), inline) {
            (Some(Inline::Text(previous)), Inline::Text(next)) => previous.push_str(&next),
            (Some(Inline::Code(previous)), Inline::Code(next)) => previous.push_str(&next),
            (_, inline) => merged.push(inline),
        }
    }
    merged
}

fn canonical_inline(inline: Inline) -> Inline {
    match inline {
        Inline::Bold(content) => Inline::Bold(canonical(content)),
        Inline::Italic(content) => Inline::Italic(canonical(content)),
        Inline::Link { label, target } => Inline::Link {
            label: canonical(label),
            target,
        },
        other => other,
    }
}

fn inlines() -> impl Strategy<Value = Vec<Inline>> {
    prop::collection::vec(inline(2), 0..5).prop_map(canonical)
}

fn list_item() -> impl Strategy<Value = ListItem> {
    (1u8..=3, inlines())
        .prop_map(|(depth, content)| ListItem::new(depth, content).expect("the depth is in range"))
}

fn block() -> impl Strategy<Value = MarkdownBlock> {
    prop_oneof![
        (1u8..=3, inlines()).prop_map(|(level, content)| {
            MarkdownBlock::heading(level, content).expect("the level is in range")
        }),
        prop::collection::vec(inline(2), 1..5)
            .prop_map(|inlines| MarkdownBlock::Paragraph(canonical(inlines))),
        (
            prop::option::of("[a-z]{1,10}"),
            prop::collection::vec(any::<char>(), 0..40)
                .prop_map(|chars| chars.into_iter().filter(|c| *c != '\r').collect::<String>())
        )
            .prop_map(|(language, code)| MarkdownBlock::CodeBlock { language, code }),
        (any::<bool>(), prop::collection::vec(list_item(), 1..6)).prop_map(|(ordered, items)| {
            MarkdownBlock::list(ordered, items).expect("the items are in range")
        }),
        (
            prop::collection::vec(inlines(), 1..=8),
            prop::collection::vec(prop::collection::vec(inlines(), 1..=8), 0..=10)
        )
            .prop_map(|(header, rows)| {
                let columns = header.len();
                let rows: Vec<_> = rows
                    .into_iter()
                    .map(|mut row| {
                        row.truncate(columns);
                        while row.len() < columns {
                            row.push(Vec::new());
                        }
                        row
                    })
                    .collect();
                MarkdownBlock::table(header, rows).expect("the table is within bounds")
            }),
    ]
}

fn document() -> impl Strategy<Value = MarkdownDoc> {
    prop::collection::vec(block(), 0..8).prop_map(MarkdownDoc::new)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn printing_then_parsing_returns_the_same_document(doc in document()) {
        let printed = print(&doc);
        let parsed = parse(&printed);
        prop_assert_eq!(parsed, doc, "printed document:\n{}", printed);
    }
}
