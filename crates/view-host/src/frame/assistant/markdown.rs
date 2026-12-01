//! Rendering of the `view-model` Markdown tree with the frame's own tokens.
//!
//! The parser lives in `view_model::markdown`; this module only projects the
//! tree onto ordinary Iced widgets. Two projections are security-relevant and
//! are therefore pure and tested here (Requirement 13.6, Property 17):
//!
//! - only an `http` or `https` target becomes an openable link, every other
//!   scheme renders as plain text;
//! - an inline code span becomes a file link only when the Shell has marked it
//!   resolved under the Turn's Scope_Folder, so a model cannot turn arbitrary
//!   prose into a navigation request.

use std::collections::BTreeSet;

use std::sync::Arc;

use iced::font::{Family, Style, Weight};
use iced::widget::text::Span;
use iced::widget::{container, rich_text, row, text};
use iced::{Background, Element, Font, Length, Padding};
use view_model::assistant::{Inline, ListItem, MarkdownBlock, MarkdownDoc};
use view_model::palette::Palette;
use view_model::tokens::{ColorToken, Space as SpaceToken, TextSize};

use crate::frame::assistant::message::PanelMessage;
use crate::frame::assistant::ui::{action_button, panel_style};
use crate::frame::message::FrameMessage;
use crate::frame::state::FrameState;
use crate::frame::ui::{BOLD, col, px, space};

/// What a link target becomes when it is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkTarget {
    /// An `http` or `https` URL that may be handed to the opener.
    Openable,
    /// Any other scheme or malformed target: plain text.
    Plain,
}

/// Projects a link target onto its rendering (Requirement 13.6).
///
/// The check is deliberately syntactic and exact: a scheme is only `http` or
/// `https` when it is spelled that way and is followed by a non-empty host.
#[must_use]
pub fn link_target(target: &str) -> LinkTarget {
    let target = target.trim();
    let rest = match target
        .strip_prefix("https://")
        .or_else(|| target.strip_prefix("http://"))
    {
        Some(rest) => rest,
        None => return LinkTarget::Plain,
    };
    if rest.is_empty() || rest.chars().any(char::is_whitespace) {
        return LinkTarget::Plain;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let host = host.split(':').next().unwrap_or_default();
    if host.is_empty() || !host.contains(|character: char| character.is_ascii_alphanumeric()) {
        return LinkTarget::Plain;
    }
    LinkTarget::Openable
}

/// Whether `target` may be opened (Requirement 13.6).
#[must_use]
pub fn is_openable_link(target: &str) -> bool {
    link_target(target) == LinkTarget::Openable
}

/// The file-link target of an inline code span.
///
/// A code span is a file link only when the Shell marked its exact text as a
/// resolved path under the Turn's Scope_Folder. Everything else is code.
#[must_use]
pub fn file_link<'a>(code: &'a str, resolved: &BTreeSet<String>) -> Option<&'a str> {
    let trimmed = code.trim();
    if trimmed.is_empty() || !resolved.contains(trimmed) {
        return None;
    }
    Some(trimmed)
}

/// Renders a document as a column of blocks.
pub fn blocks<'a>(
    state: &'a FrameState,
    palette: Palette,
    doc: &MarkdownDoc,
) -> Element<'a, FrameMessage> {
    let mut children: Vec<Element<'a, FrameMessage>> = Vec::new();
    for block in &doc.blocks {
        children.push(block_element(state, palette, block));
    }
    iced::widget::column(children)
        .spacing(space(SpaceToken::Xs))
        .into()
}

/// Renders one block.
pub fn block_element<'a>(
    state: &'a FrameState,
    palette: Palette,
    block: &MarkdownBlock,
) -> Element<'a, FrameMessage> {
    match block {
        MarkdownBlock::Heading { level, content } => text(plain_text(content))
            .size(px(
                state,
                match level {
                    1 => TextSize::Xl,
                    2 => TextSize::Lg,
                    _ => TextSize::Md,
                },
            ))
            .font(BOLD)
            .color(col(palette, ColorToken::Text))
            .into(),
        MarkdownBlock::Paragraph(content) => inline_element(state, palette, content),
        MarkdownBlock::CodeBlock { code, .. } => container(
            text(code.clone())
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Text)),
        )
        .padding(Padding::from(space(SpaceToken::Xs)))
        .style(panel_style(palette))
        .into(),
        MarkdownBlock::List { items, ordered } => {
            let rows: Vec<Element<'a, FrameMessage>> = items
                .iter()
                .enumerate()
                .map(|(index, item)| list_item(state, palette, item, *ordered, index))
                .collect();
            iced::widget::column(rows)
                .spacing(space(SpaceToken::Xs))
                .into()
        }
        MarkdownBlock::Table { header, rows } => table_element(state, palette, header, rows),
        MarkdownBlock::Literal(source) => text(source.clone())
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::Text))
            .into(),
    }
}

fn list_item<'a>(
    state: &'a FrameState,
    palette: Palette,
    item: &ListItem,
    ordered: bool,
    index: usize,
) -> Element<'a, FrameMessage> {
    let marker = if ordered {
        format!("{}.", index + 1)
    } else {
        "\u{2022}".to_owned()
    };
    let indent = "  ".repeat(usize::from(item.depth.saturating_sub(1)));
    row![
        text(format!("{indent}{marker} "))
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::TextMuted)),
        inline_element(state, palette, &item.content),
    ]
    .spacing(0.0)
    .into()
}

/// Renders one inline run.
pub fn inline_element<'a>(
    state: &'a FrameState,
    palette: Palette,
    inlines: &[Inline],
) -> Element<'a, FrameMessage> {
    // A lone link or file link is drawn as a button so it is keyboard
    // reachable; everything else is one text run.
    if inlines.len() == 1 {
        match &inlines[0] {
            Inline::Link { label, target } => {
                let label = plain_text(label);
                if is_openable_link(target) {
                    return action_button(
                        state,
                        palette,
                        label,
                        PanelMessage::LinkPressed(target.clone()),
                        false,
                    );
                }
                return plain(state, palette, label);
            }
            Inline::Code(code) => {
                if let Some(path) = file_link(code, &state.assistant.chat.resolved_file_links) {
                    return action_button(
                        state,
                        palette,
                        path.to_owned(),
                        PanelMessage::FileLinkPressed(path.to_owned()),
                        false,
                    );
                }
            }
            _ => {}
        }
    }
    rich_inline(state, palette, inlines, Look::default())
}

/// How enclosing `**` and `*` change the font of a run.
#[derive(Debug, Clone, Copy, Default)]
struct Look {
    bold: bool,
    italic: bool,
}

impl Look {
    /// The font for this look, or `None` to inherit the surrounding one.
    fn font(self) -> Option<Font> {
        if !self.bold && !self.italic {
            return None;
        }
        Some(Font {
            family: Family::Name("Inter"),
            weight: if self.bold {
                Weight::Bold
            } else {
                Weight::Normal
            },
            style: if self.italic {
                Style::Italic
            } else {
                Style::Normal
            },
            ..Font::DEFAULT
        })
    }
}

/// Styled spans for `inlines`: bold, italic, code and links keep their look.
///
/// An inline code span is monospace on a tinted background. Only a link the
/// shell may open (see [`is_openable_link`]) is clickable, so a model cannot
/// make prose navigate anywhere else; any other target shows its label alone.
fn push_spans(
    palette: Palette,
    inlines: &[Inline],
    look: Look,
    out: &mut Vec<Span<'static, String>>,
) {
    let text_color = col(palette, ColorToken::Text);
    for inline in inlines {
        match inline {
            Inline::Text(value) | Inline::Literal(value) => {
                out.push(
                    Span::new(value.clone())
                        .color(text_color)
                        .font_maybe(look.font()),
                );
            }
            Inline::Bold(content) => push_spans(palette, content, Look { bold: true, ..look }, out),
            Inline::Italic(content) => push_spans(
                palette,
                content,
                Look {
                    italic: true,
                    ..look
                },
                out,
            ),
            Inline::Code(value) => out.push(
                Span::new(value.clone())
                    .font(Font::MONOSPACE)
                    .color(text_color)
                    .background(Background::Color(col(palette, ColorToken::SurfaceAlt)))
                    .padding(Padding::from([0.0, 3.0])),
            ),
            Inline::Link { label, target } => {
                let mut label_spans = Vec::new();
                push_spans(palette, label, look, &mut label_spans);
                if is_openable_link(target) {
                    out.extend(label_spans.into_iter().map(|span| {
                        span.link(target.clone())
                            .underline(true)
                            .color(col(palette, ColorToken::Accent))
                    }));
                } else {
                    out.extend(label_spans);
                }
            }
        }
    }
}

/// One inline run as styled, wrapping text.
fn rich_inline<'a>(
    state: &'a FrameState,
    palette: Palette,
    inlines: &[Inline],
    look: Look,
) -> Element<'a, FrameMessage> {
    let mut spans = Vec::new();
    push_spans(palette, inlines, look, &mut spans);
    rich_text(spans)
        .size(px(state, TextSize::Sm))
        .on_link_click(|target: String| FrameMessage::Assistant(PanelMessage::LinkPressed(target)))
        .into()
}

/// A table as a grid: bold header, thin rules between cells, cells that wrap.
///
/// A column takes room in proportion to its longest cell, so a short `Name`
/// column does not get as much width as a long `Path` one.
fn table_element<'a>(
    state: &'a FrameState,
    palette: Palette,
    header: &[Vec<Inline>],
    rows: &[Vec<Vec<Inline>>],
) -> Element<'a, FrameMessage> {
    let rows: Arc<Vec<Vec<Vec<Inline>>>> = Arc::new(rows.to_vec());
    let columns: Vec<_> = header
        .iter()
        .enumerate()
        .map(|(index, head)| {
            let longest = std::iter::once(head)
                .chain(rows.iter().filter_map(|row| row.get(index)))
                .map(|cell| plain_text(cell).chars().count())
                .max()
                .unwrap_or(1);
            let weight = u16::try_from(longest.clamp(6, 40)).unwrap_or(40);
            let rows = Arc::clone(&rows);
            iced::widget::table::column(
                rich_inline(
                    state,
                    palette,
                    head,
                    Look {
                        bold: true,
                        italic: false,
                    },
                ),
                move |row: usize| match rows.get(row).and_then(|cells| cells.get(index)) {
                    Some(cell) => rich_inline(state, palette, cell, Look::default()),
                    None => text("").into(),
                },
            )
            .width(Length::FillPortion(weight))
        })
        .collect();
    let count = rows.len();
    container(
        iced::widget::table(columns, 0..count)
            .padding_x(space(SpaceToken::Sm))
            .padding_y(space(SpaceToken::Xs))
            .separator(1),
    )
    .width(Length::Fill)
    .into()
}

fn plain<'a>(state: &'a FrameState, palette: Palette, value: String) -> Element<'a, FrameMessage> {
    text(value)
        .size(px(state, TextSize::Sm))
        .color(col(palette, ColorToken::Text))
        .width(Length::Shrink)
        .into()
}

/// The visible text of an inline run, ignoring formatting.
#[must_use]
pub fn plain_text(inlines: &[Inline]) -> String {
    let mut value = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(text) | Inline::Code(text) | Inline::Literal(text) => value.push_str(text),
            Inline::Bold(content) | Inline::Italic(content) => value.push_str(&plain_text(content)),
            Inline::Link { label, .. } => value.push_str(&plain_text(label)),
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    // Feature: ai-panel, Property 17: Only safe web schemes become openable links
    // **Validates: Requirements 13.6**
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn only_http_and_https_targets_are_openable(target in "\\PC{0,60}") {
            let projected = is_openable_link(&target);
            let trimmed = target.trim();
            let syntactic = trimmed
                .strip_prefix("https://")
                .or_else(|| trimmed.strip_prefix("http://"))
                .is_some();
            // An openable target always carries one of the two schemes; no
            // other scheme, relative path or bare word ever does.
            if projected {
                prop_assert!(syntactic, "openable without an http(s) scheme: {target:?}");
                let rest = trimmed
                    .strip_prefix("https://")
                    .or_else(|| trimmed.strip_prefix("http://"))
                    .unwrap_or_default();
                prop_assert!(!rest.is_empty(), "openable with an empty remainder: {target:?}");
                prop_assert!(
                    !rest.chars().any(char::is_whitespace),
                    "openable with whitespace: {target:?}"
                );
            }
            // Every dangerous scheme stays plain text.
            for scheme in ["javascript:", "file:", "ftp:", "mailto:", "data:", "vbscript:"] {
                let candidate = format!("{scheme}{target}");
                prop_assert!(
                    !is_openable_link(&candidate),
                    "a {scheme} target was openable: {candidate:?}"
                );
            }
        }

        #[test]
        fn only_marked_code_spans_are_file_links(code in "\\PC{0,40}") {
            let mut resolved = BTreeSet::new();
            let trimmed = code.trim();
            prop_assert!(file_link(&code, &resolved).is_none());
            resolved.insert(trimmed.to_owned());
            if trimmed.is_empty() {
                prop_assert!(file_link(&code, &resolved).is_none());
            } else {
                prop_assert_eq!(file_link(&code, &resolved), Some(trimmed));
            }
            // An unrelated span is never a file link.
            let mut other = BTreeSet::new();
            other.insert(format!("{trimmed}/other"));
            if !trimmed.is_empty() {
                prop_assert!(file_link(&code, &other).is_none());
            }
        }
    }

    #[test]
    fn a_relative_or_scheme_less_target_is_plain() {
        for target in [
            "",
            "/etc/passwd",
            "notes/a.txt",
            "javascript:alert(1)",
            "HTTP://example.test",
            "http://",
            "https:///path",
        ] {
            assert!(!is_openable_link(target), "{target:?} must not be openable");
        }
        assert!(is_openable_link("https://example.test/a"));
        assert!(is_openable_link("http://localhost:8080"));
    }

    fn palette() -> Palette {
        crate::Assets::load().expect("assets").light
    }

    fn spans(inlines: &[Inline], look: Look) -> Vec<Span<'static, String>> {
        let mut out = Vec::new();
        push_spans(palette(), inlines, look, &mut out);
        out
    }

    #[test]
    fn a_table_header_span_is_bold() {
        let header = spans(
            &[Inline::Text("Name".to_owned())],
            Look {
                bold: true,
                italic: false,
            },
        );
        assert_eq!(header.len(), 1);
        assert_eq!(header[0].text.as_ref(), "Name");
        let font = header[0].font.expect("a bold header carries its font");
        assert_eq!(font.weight, Weight::Bold);
        assert_eq!(font.style, Style::Normal);
        assert_eq!(Look::default().font(), None);
    }

    #[test]
    fn nested_bold_and_italic_spans_keep_both_looks() {
        let inlines = vec![Inline::Bold(vec![Inline::Italic(vec![Inline::Text(
            "deep".to_owned(),
        )])])];
        let styled = spans(&inlines, Look::default());
        assert_eq!(styled.len(), 1);
        assert_eq!(styled[0].text.as_ref(), "deep");
        let font = styled[0].font.expect("the nested look carries a font");
        assert_eq!(font.family, Family::Name("Inter"));
        assert_eq!(font.weight, Weight::Bold);
        assert_eq!(font.style, Style::Italic);
    }

    #[test]
    fn an_inline_code_span_is_monospace_on_a_tinted_background() {
        let styled = spans(&[Inline::Code("let n = 1;".to_owned())], Look::default());
        assert_eq!(styled.len(), 1);
        assert_eq!(styled[0].text.as_ref(), "let n = 1;");
        assert_eq!(styled[0].font, Some(Font::MONOSPACE));
        let highlight = styled[0].highlight.expect("code has a tinted background");
        assert_eq!(
            highlight.background,
            Background::Color(col(palette(), ColorToken::SurfaceAlt))
        );
    }

    #[test]
    fn only_web_link_spans_are_clickable() {
        for target in ["https://example.test/a", "http://localhost:8080"] {
            let styled = spans(
                &[Inline::Link {
                    label: vec![Inline::Text("Open".to_owned())],
                    target: target.to_owned(),
                }],
                Look::default(),
            );
            assert_eq!(styled.len(), 1);
            assert_eq!(styled[0].link.as_deref(), Some(target));
            assert!(styled[0].underline);
            assert_eq!(styled[0].color, Some(col(palette(), ColorToken::Accent)));
        }

        for target in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "notes/a.md",
            "HTTP://example.test",
        ] {
            let styled = spans(
                &[Inline::Link {
                    label: vec![Inline::Text("Open".to_owned())],
                    target: target.to_owned(),
                }],
                Look::default(),
            );
            assert_eq!(styled.len(), 1);
            assert_eq!(styled[0].link, None);
            assert!(!styled[0].underline);
        }
    }
}
