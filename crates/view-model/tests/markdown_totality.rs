//! Property 16: parsing is total and unsupported syntax stays literal.
//!
//! Feature: ai-panel, Property 16: Markdown parsing is total and unsupported
//! syntax stays literal
//! **Validates: Requirements 13.2, 13.5**

use proptest::prelude::*;
use view_model::assistant::{Inline, MarkdownBlock, MarkdownDoc};
use view_model::markdown::{SUPPORTED_CONSTRUCTS, parse, parse_bytes, print};

fn text() -> impl Strategy<Value = String> {
    prop::collection::vec(any::<char>(), 0..80).prop_map(|chars| chars.into_iter().collect())
}

/// Every valid printed document truncated at an arbitrary byte boundary,
/// including inside a code point and inside every unfinished construct.
fn truncated_print() -> impl Strategy<Value = Vec<u8>> {
    (
        prop::collection::vec(
            prop_oneof![
                text().prop_map(|text| format!("# {text}")),
                text().prop_map(|text| format!("```\n{text}")),
                text().prop_map(|text| format!("**{text}")),
                text().prop_map(|text| format!("*{text}")),
                text().prop_map(|text| format!("[label]({text}")),
                text().prop_map(|text| format!("`{text}")),
                text().prop_map(|text| format!("| a |\n| --- |\n| {text} |")),
                text().prop_map(|text| format!("![{text}")),
                text().prop_map(|text| format!("<{text}")),
                text().prop_map(|text| format!("[^{text}")),
            ],
            0..6,
        ),
        any::<prop::sample::Index>(),
    )
        .prop_map(|(blocks, index)| {
            let document = MarkdownDoc::new(
                blocks
                    .into_iter()
                    .map(MarkdownBlock::Literal)
                    .collect::<Vec<_>>(),
            );
            let printed = print(&document);
            let bytes = printed.into_bytes();
            if bytes.is_empty() {
                return bytes;
            }
            let cut = index.index(bytes.len());
            bytes[..cut].to_vec()
        })
}

/// Checks every structural limit the parser promises.
fn assert_bounded(doc: &MarkdownDoc) {
    for block in &doc.blocks {
        match block {
            MarkdownBlock::Heading { level, content } => {
                assert!((1..=3).contains(level));
                assert_inlines(content);
            }
            MarkdownBlock::List { items, .. } => {
                assert!(!items.is_empty());
                for item in items {
                    assert!((1..=3).contains(&item.depth));
                }
            }
            MarkdownBlock::Table { header, rows } => {
                assert!(!header.is_empty() && header.len() <= 8);
                assert!(rows.len() <= 50);
                assert!(rows.iter().all(|row| row.len() == header.len()));
            }
            MarkdownBlock::Paragraph(content) => {
                assert_inlines(content);
            }
            MarkdownBlock::CodeBlock { .. } | MarkdownBlock::Literal(_) => {}
        }
    }
}

fn assert_inlines(inlines: &[Inline]) {
    for inline in inlines {
        match inline {
            Inline::Bold(content) | Inline::Italic(content) => assert_inlines(content),
            Inline::Link { label, .. } => assert_inlines(label),
            Inline::Text(_) | Inline::Code(_) | Inline::Literal(_) => {}
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn parsing_is_total_for_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..256)) {
        let doc = parse_bytes(&bytes);
        assert_bounded(&doc);
    }

    #[test]
    fn a_truncated_document_never_panics(bytes in truncated_print()) {
        let doc = parse_bytes(&bytes);
        assert_bounded(&doc);
    }
}

#[test]
fn unsupported_constructs_stay_literal() {
    let cases = [
        "<div>html</div>",
        "![alt](image.png)",
        "A footnote[^1]",
        "```````",
        "**open",
        "*open",
        "[label](",
        "| a | b |\n| --- | --- |\n| 1 | 2 | 3 |",
    ];
    for source in cases {
        let doc = parse(source);
        assert!(
            doc.blocks.iter().any(|block| matches!(
                block,
                MarkdownBlock::Literal(_) | MarkdownBlock::Paragraph(_)
            )),
            "{source:?} produced no literal or paragraph: {doc:?}"
        );
        // The source survives, so a person can still see what the model sent.
        if let Some(MarkdownBlock::Literal(text)) = doc.blocks.first() {
            assert_eq!(text, source);
        }
    }
    assert!(SUPPORTED_CONSTRUCTS.contains(&"heading"));
    assert!(SUPPORTED_CONSTRUCTS.contains(&"table"));
}
