//! Approval cards: the pinned dock that asks, and the timeline record of what
//! was asked, decided and done.
//!
//! A card that waits for an answer is drawn in the dock between the transcript
//! and the composer, so it is on screen however long the transcript is and
//! however far the running steps have pushed it. Once answered, the same card
//! stays in the transcript as three separate parts: the proposal (collapsed to
//! a summary), the decision, and the result (a count of what worked and what
//! did not, with the detail one press away). Nothing is dropped: every row and
//! every outcome is still there when a part is opened.

use iced::widget::{button, container, row, scrollable, text};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use view_model::assistant::{ApprovalCard, ApprovalDecision, ApprovalRow};
use view_model::icon::IconName;
use view_model::palette::Palette;
use view_model::tokens::{ColorToken, Space as SpaceToken, TextSize};

use crate::assets::Assets;
use crate::frame::assistant::kit::{self, Kind};
use crate::frame::assistant::message::PanelMessage;
use crate::frame::assistant::state::CardPart;
use crate::frame::assistant::ui::picker_surface;
use crate::frame::message::FrameMessage;
use crate::frame::state::FrameState;
use crate::frame::ui::{BOLD, col, icon_element, px, space};

/// The tallest the list of rows grows before it scrolls.
const ROWS_MAX_HEIGHT: f32 = 180.0;

/// The width of the verb column, so every path starts at the same place.
const VERB_WIDTH: f32 = 92.0;

/// The padding inside the dock and inside each answer.
const PAD: f32 = 12.0;

fn muted<'a>(state: &'a FrameState, palette: Palette, value: String) -> Element<'a, FrameMessage> {
    text(value)
        .size(px(state, TextSize::Xs))
        .color(col(palette, ColorToken::TextMuted))
        .into()
}

/// A thin rule that separates two parts of a card.
fn rule<'a>(palette: Palette) -> Element<'a, FrameMessage> {
    container(iced::widget::rule::horizontal(1).style(crate::theme::separator(palette))).into()
}

/// The marker for a path outside the folder: plain amber text, no box.
fn outside_text<'a>(
    state: &'a FrameState,
    palette: Palette,
    outside: &str,
    own_path: &str,
) -> Element<'a, FrameMessage> {
    text(outside_label(outside, own_path))
        .size(px(state, TextSize::Xs))
        .color(col(palette, ColorToken::Warning))
        .wrapping(iced::widget::text::Wrapping::None)
        .into()
}

/// What the "outside" marker says. A marker that only repeats the row's own
/// path says it briefly; one that names a different path (a destination) keeps
/// the path.
fn outside_label(outside: &str, description: &str) -> String {
    if outside.ends_with(description) {
        "outside this folder".to_owned()
    } else {
        outside.to_owned()
    }
}

/// One row of a plan: the verb in a fixed column, then the path, with the
/// destination under it. A row without the split (a permission or install row)
/// is its sentence, with the outside marker at the end of the same line.
fn plan_row<'a>(
    state: &'a FrameState,
    palette: Palette,
    row_data: &'a ApprovalRow,
    result: Option<&'a str>,
) -> Element<'a, FrameMessage> {
    let wrap = iced::widget::text::Wrapping::WordOrGlyph;
    let body = |value: String, token: ColorToken| {
        text(value)
            .size(px(state, TextSize::Sm))
            .color(col(palette, token))
            .wrapping(wrap)
            .width(Length::Fill)
    };
    let indent = || iced::widget::Space::new().width(Length::Fixed(VERB_WIDTH));
    let mut lines: Vec<Element<'a, FrameMessage>> = Vec::new();

    match (&row_data.verb, &row_data.subject) {
        (Some(verb), Some(subject)) => {
            // Removal is the one verb that gets a colour: it is the one a
            // person wants to notice.
            let verb_color = if verb == "Trash" {
                ColorToken::Danger
            } else {
                ColorToken::TextMuted
            };
            let mut line = row![
                text(verb.clone())
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, verb_color))
                    .wrapping(iced::widget::text::Wrapping::None)
                    .width(Length::Fixed(VERB_WIDTH)),
                body(subject.clone(), ColorToken::Text),
            ]
            .align_y(Alignment::Start);
            if let Some(detail) = &row_data.detail {
                line = line.push(muted(state, palette, detail.clone()));
            }
            lines.push(line.into());
            if let Some(to) = &row_data.to {
                lines.push(
                    row![
                        indent(),
                        body(format!("\u{2192} {to}"), ColorToken::TextMuted)
                    ]
                    .into(),
                );
            }
            if let Some(outside) = &row_data.outside {
                lines.push(row![indent(), outside_text(state, palette, outside, subject)].into());
            }
        }
        _ => {
            let mut line = row![body(row_data.description.clone(), ColorToken::Text)]
                .spacing(space(SpaceToken::Sm))
                .align_y(Alignment::Center);
            if let Some(outside) = &row_data.outside {
                line = line.push(outside_text(state, palette, outside, &row_data.description));
            }
            lines.push(line.into());
        }
    }
    if let Some(result) = result {
        let token = if result.starts_with("failed") {
            ColorToken::Danger
        } else {
            ColorToken::TextMuted
        };
        lines.push(
            row![
                indent(),
                text(result.to_owned())
                    .size(px(state, TextSize::Xs))
                    .color(col(palette, token))
                    .wrapping(wrap)
                    .width(Length::Fill),
            ]
            .into(),
        );
    }
    iced::widget::column(lines).spacing(2.0).into()
}

/// Whether the card asks to let a Draft use a Permission (Requirement 47.3).
///
/// Its one row only repeats the title, so the card draws no row list.
pub(crate) fn is_draft_permission(card: &ApprovalCard) -> bool {
    card.title.starts_with("Allow draft")
}

/// The text of a Permission line of a Save card, and whether it is granted.
///
/// A pending line reads `asks to <description>` and a granted one
/// `allowed: <description>`. Anything else is a file row.
fn permission_line(row_data: &ApprovalRow) -> Option<(bool, &str)> {
    let verb = row_data.verb.as_deref()?;
    if let Some(text) = row_data.description.strip_prefix("asks to ")
        && verb == "Allow"
    {
        return Some((false, text));
    }
    if let Some(text) = row_data.description.strip_prefix("allowed: ")
        && verb == "Allowed"
    {
        return Some((true, text));
    }
    None
}

/// The Permission section of a Save card: `This plugin asks to:` with one
/// line per pending Permission, then `Allowed: <description>` for each one
/// that is already granted. A card without Permissions has no section.
fn permission_section<'a>(
    state: &'a FrameState,
    palette: Palette,
    card: &'a ApprovalCard,
) -> Vec<Element<'a, FrameMessage>> {
    if !card.title.starts_with("Save plugin") {
        return Vec::new();
    }
    let lines: Vec<(bool, &str)> = card.rows.iter().filter_map(permission_line).collect();
    let mut section: Vec<Element<'a, FrameMessage>> = Vec::new();
    if lines.iter().any(|(granted, _)| !granted) {
        section.push(
            text("This plugin asks to:")
                .size(px(state, TextSize::Sm))
                .font(BOLD)
                .color(col(palette, ColorToken::Text))
                .into(),
        );
        for (_, description) in lines.iter().filter(|(granted, _)| !granted) {
            section.push(
                text(format!("\u{2022} {description}"))
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::Text))
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                    .width(Length::Fill)
                    .into(),
            );
        }
    }
    for (_, description) in lines.iter().filter(|(granted, _)| *granted) {
        section.push(muted(state, palette, format!("Allowed: {description}")));
    }
    section
}

/// The rows in a box that stops growing and scrolls.
fn rows_list<'a>(
    state: &'a FrameState,
    palette: Palette,
    card: &'a ApprovalCard,
    with_results: bool,
) -> Element<'a, FrameMessage> {
    if is_draft_permission(card) {
        return iced::widget::Space::new().into();
    }
    let is_save = card.title.starts_with("Save plugin");
    let mut rows: Vec<Element<'a, FrameMessage>> = card
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row_data)| !(is_save && permission_line(row_data).is_some()))
        .map(|(index, row_data)| {
            let result = with_results
                .then(|| card.outcomes.get(index).map(String::as_str))
                .flatten();
            plan_row(state, palette, row_data, result)
        })
        .collect();
    let section = permission_section(state, palette, card);
    if !section.is_empty() {
        rows.push(
            iced::widget::column(section)
                .spacing(2.0)
                .padding(Padding::from([space(SpaceToken::Xs), 0.0]))
                .into(),
        );
    }
    scrollable(
        container(iced::widget::column(rows).spacing(space(SpaceToken::Sm)))
            .width(Length::Fill)
            .padding(Padding {
                top: 0.0,
                right: space(SpaceToken::Sm),
                bottom: 0.0,
                left: 0.0,
            }),
    )
    .height(Length::Shrink)
    .into()
}

/// `Create folder 4 · Move 40`, so the shape of a plan is one glance.
fn verb_summary<'a>(
    state: &'a FrameState,
    palette: Palette,
    card: &ApprovalCard,
) -> Element<'a, FrameMessage> {
    // The Permission lines of a Save card are not files and are not counted.
    let mut counts: Vec<(String, usize)> = Vec::new();
    for row_data in card
        .rows
        .iter()
        .filter(|row| permission_line(row).is_none())
    {
        let Some(verb) = &row_data.verb else { continue };
        match counts.iter_mut().find(|(name, _)| name == verb) {
            Some((_, count)) => *count += 1,
            None => counts.push((verb.clone(), 1)),
        }
    }
    let line = counts
        .into_iter()
        .map(|(verb, count)| format!("{verb} {count}"))
        .collect::<Vec<_>>()
        .join("  \u{b7}  ");
    muted(state, palette, line)
}

/// The label of one answer.
fn option_label(decision: ApprovalDecision) -> &'static str {
    match decision {
        ApprovalDecision::Approve => "Approve",
        ApprovalDecision::ApproveForSession => "Approve for this session",
        ApprovalDecision::ApproveForFolder => "Always for this folder",
        ApprovalDecision::Deny => "Deny",
    }
}

/// How one answer is drawn. Approve is green and Deny is red, each as a quiet
/// tint, and the two grants between them are plain. The highlighted answer is
/// a little stronger, whichever it is.
fn answer_style(
    palette: Palette,
    decision: ApprovalDecision,
    highlighted: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (tone, base) = match decision {
            ApprovalDecision::Approve => (col(palette, ColorToken::Success), 0.12_f32),
            ApprovalDecision::Deny => (col(palette, ColorToken::Danger), 0.10),
            _ => (col(palette, ColorToken::Text), 0.0),
        };
        let strength: f32 = match (highlighted, status) {
            (_, button::Status::Pressed) => base + 0.22,
            (true, _) => base + 0.16,
            (_, button::Status::Hovered) => base + 0.08,
            _ => base,
        };
        let fill = if strength > 0.0 {
            // A plain answer is tinted with the text colour, which reads as a
            // light grey on either theme.
            Some(Background::Color(kit::tint(tone, strength.min(0.4))))
        } else {
            None
        };
        button::Style {
            background: fill,
            text_color: match decision {
                ApprovalDecision::Approve => col(palette, ColorToken::Success),
                ApprovalDecision::Deny => col(palette, ColorToken::Danger),
                _ => col(palette, ColorToken::Text),
            },
            border: Border {
                radius: kit::RADIUS.into(),
                ..Border::default()
            },
            shadow: iced::Shadow::default(),
            snap: true,
        }
    }
}

/// The card that waits for an answer, pinned above the composer.
///
/// Three parts with a rule between each: what is asked, what it acts on, and
/// the answers in one column. ↑ and ↓ move the highlight, Enter takes it, the
/// digits take one directly, and a press takes it too.
pub(crate) fn approval_dock<'a>(
    state: &'a FrameState,
    palette: Palette,
    card: &'a ApprovalCard,
) -> Element<'a, FrameMessage> {
    let options = card.options();
    let cursor = state
        .assistant
        .card_cursor
        .min(options.len().saturating_sub(1));

    // What is asked: the title, and for a plan the shape of it.
    let mut ask: Vec<Element<'a, FrameMessage>> = vec![
        text(card.title.clone())
            .size(px(state, TextSize::Md))
            .font(BOLD)
            .color(col(palette, ColorToken::Text))
            .wrapping(iced::widget::text::Wrapping::Word)
            .width(Length::Fill)
            .into(),
    ];
    if card.rows.len() > 1 && !card.verb_counts().is_empty() {
        ask.push(verb_summary(state, palette, card));
    }

    let mut sections: Vec<Element<'a, FrameMessage>> =
        vec![iced::widget::column(ask).spacing(4.0).into()];
    if !card.rows.is_empty() && !is_draft_permission(card) {
        sections.push(rule(palette));
        sections.push(rows_list_capped(state, palette, card));
    }
    sections.push(rule(palette));

    let mut answers: Vec<Element<'a, FrameMessage>> = Vec::new();
    for (index, decision) in options.iter().copied().enumerate() {
        let highlighted = index == cursor;
        let mut line = row![
            text(format!("{}", index + 1))
                .size(px(state, TextSize::Xs))
                .color(col(palette, ColorToken::TextMuted))
                .width(Length::Fixed(16.0)),
            text(option_label(decision))
                .size(px(state, TextSize::Sm))
                .font(if decision == ApprovalDecision::Approve {
                    BOLD
                } else {
                    iced::Font::DEFAULT
                })
                .width(Length::Fill),
        ]
        .align_y(Alignment::Center);
        if highlighted {
            line = line.push(muted(state, palette, "Enter".to_owned()));
        }
        answers.push(
            button(line)
                .width(Length::Fill)
                .padding(Padding::from([6.0, 10.0]))
                .style(answer_style(palette, decision, highlighted))
                .on_press(FrameMessage::Assistant(PanelMessage::CardDecision {
                    id: card.id,
                    decision,
                }))
                .into(),
        );
    }
    sections.push(iced::widget::column(answers).spacing(4.0).into());
    sections.push(muted(
        state,
        palette,
        "\u{2191}\u{2193} choose  \u{b7}  Enter confirm  \u{b7}  1\u{2013}4 pick".to_owned(),
    ));

    container(
        container(
            iced::widget::column(sections)
                .spacing(space(SpaceToken::Sm))
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .padding(PAD)
        .style(picker_surface(palette)),
    )
    .width(Length::Fill)
    .padding(Padding::from([
        space(SpaceToken::Xs),
        space(SpaceToken::Md),
    ]))
    .into()
}

/// The dock's rows, in a box no taller than [`ROWS_MAX_HEIGHT`].
fn rows_list_capped<'a>(
    state: &'a FrameState,
    palette: Palette,
    card: &'a ApprovalCard,
) -> Element<'a, FrameMessage> {
    container(rows_list(state, palette, card, false))
        .max_height(ROWS_MAX_HEIGHT)
        .into()
}

/// A card in the transcript: a line that points at the dock while it waits,
/// and three separate parts once it is answered.
pub(crate) fn timeline_card<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    card: &'a ApprovalCard,
) -> Element<'a, FrameMessage> {
    let Some(decision) = card.decision else {
        return row![
            icon_element(
                assets,
                IconName::Eye,
                14.0,
                col(palette, ColorToken::Accent)
            ),
            text(format!(
                "{} \u{b7} waiting for your answer below",
                card.title
            ))
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::TextMuted)),
        ]
        .spacing(space(SpaceToken::Sm))
        .align_y(Alignment::Center)
        .into();
    };

    let mut parts: Vec<Element<'a, FrameMessage>> =
        vec![proposal_part(state, assets, palette, card, decision)];
    if !card.outcomes.is_empty() {
        parts.push(result_part(state, assets, palette, card));
    }
    iced::widget::column(parts)
        .spacing(space(SpaceToken::Xs))
        .width(Length::Fill)
        .into()
}

/// A part's header: a chevron, a label and a summary, pressed to open it.
fn toggle_header<'a>(
    assets: &'a Assets,
    palette: Palette,
    id: view_model::assistant::DecisionId,
    part: CardPart,
    open: bool,
    label: Element<'a, FrameMessage>,
) -> Element<'a, FrameMessage> {
    button(
        row![
            icon_element(
                assets,
                if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                },
                12.0,
                col(palette, ColorToken::TextMuted),
            ),
            label,
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([4.0, space(SpaceToken::Xs)]))
    .style(kit::button_style(palette, Kind::Ghost, false))
    .on_press(FrameMessage::Assistant(PanelMessage::CardPartToggled {
        id,
        part,
    }))
    .into()
}

/// The wash colour of an answered card: every approval is green, a denial red.
fn decision_wash(decision: ApprovalDecision) -> ColorToken {
    if decision == ApprovalDecision::Deny {
        ColorToken::Danger
    } else {
        ColorToken::Success
    }
}

/// What was proposed: collapsed to its shape, open to every row.
fn proposal_part<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    card: &'a ApprovalCard,
    decision: ApprovalDecision,
) -> Element<'a, FrameMessage> {
    let open = state.assistant.card_part_open(card.id, CardPart::Proposal);
    let mut label = vec![
        text(card.title.clone())
            .size(px(state, TextSize::Sm))
            .font(BOLD)
            .color(col(palette, ColorToken::Text))
            .into(),
    ];
    if card.rows.len() > 1 && !card.verb_counts().is_empty() {
        label.push(verb_summary(state, palette, card));
    }
    let header = toggle_header(
        assets,
        palette,
        card.id,
        CardPart::Proposal,
        open,
        row(label)
            .spacing(space(SpaceToken::Sm))
            .align_y(Alignment::Center)
            .into(),
    );
    let mut body: Vec<Element<'a, FrameMessage>> = vec![header];
    if open || card.rows.len() == 1 {
        body.push(
            container(rows_list_capped(state, palette, card))
                .padding(Padding::from([0.0, space(SpaceToken::Sm)]))
                .into(),
        );
    }
    container(iced::widget::column(body).spacing(space(SpaceToken::Xs)))
        .width(Length::Fill)
        .padding(Padding::from([
            space(SpaceToken::Xs),
            space(SpaceToken::Xs),
        ]))
        // The answer is the box's colour: there is no separate line to read.
        .style(kit::wash_style(palette, decision_wash(decision)))
        .into()
}

/// How an outcome string reads: done, failed, or not reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Done,
    Failed,
    NotRun,
}

fn classify(outcome: &str) -> Outcome {
    if outcome.starts_with("failed") {
        Outcome::Failed
    } else if outcome == "not run" {
        Outcome::NotRun
    } else {
        Outcome::Done
    }
}

/// How many rows succeeded, failed and were not reached.
fn result_counts(card: &ApprovalCard) -> (usize, usize, usize) {
    let count = |wanted: Outcome| {
        card.outcomes
            .iter()
            .filter(|outcome| classify(outcome) == wanted)
            .count()
    };
    (
        count(Outcome::Done),
        count(Outcome::Failed),
        count(Outcome::NotRun),
    )
}

/// What happened: counts first, every outcome one press away.
fn result_part<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    card: &'a ApprovalCard,
) -> Element<'a, FrameMessage> {
    let open = state.assistant.card_part_open(card.id, CardPart::Result);
    let (done, failed, not_run) = result_counts(card);
    let token = if failed > 0 {
        ColorToken::Danger
    } else {
        ColorToken::Success
    };
    let mut label: Vec<Element<'a, FrameMessage>> = vec![
        text(format!("\u{2713} {done} succeeded"))
            .size(px(state, TextSize::Sm))
            .font(BOLD)
            .color(col(palette, ColorToken::Success))
            .into(),
        text(format!("\u{2717} {failed} failed"))
            .size(px(state, TextSize::Sm))
            .font(BOLD)
            .color(col(
                palette,
                if failed > 0 {
                    ColorToken::Danger
                } else {
                    ColorToken::TextMuted
                },
            ))
            .into(),
    ];
    if not_run > 0 {
        label.push(muted(state, palette, format!("{not_run} not run")));
    }
    let header = toggle_header(
        assets,
        palette,
        card.id,
        CardPart::Result,
        open,
        row(label)
            .spacing(space(SpaceToken::Md))
            .align_y(Alignment::Center)
            .into(),
    );
    let mut body: Vec<Element<'a, FrameMessage>> = vec![header];
    if open {
        body.push(
            container(
                container(rows_list(state, palette, card, true)).max_height(ROWS_MAX_HEIGHT * 1.4),
            )
            .padding(Padding::from([0.0, space(SpaceToken::Sm)]))
            .into(),
        );
    }
    container(iced::widget::column(body).spacing(space(SpaceToken::Xs)))
        .width(Length::Fill)
        .padding(Padding::from([
            space(SpaceToken::Xs),
            space(SpaceToken::Xs),
        ]))
        .style(kit::wash_style(palette, token))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::Assets;
    use crate::frame::state::DisplaySettings;
    use iced_test::core::{Settings, Size};
    use iced_test::simulator::Simulator;
    use view_model::assistant::DecisionId;

    fn palette() -> Palette {
        Assets::load().expect("assets").light
    }

    fn card(id: u8) -> ApprovalCard {
        ApprovalCard {
            id: DecisionId::from_bytes([id; 16]),
            title: "Approve this plan (1 operations)".to_owned(),
            rows: vec![ApprovalRow {
                description: "Move old.log to the Trash".to_owned(),
                ..Default::default()
            }],
            decision: None,
            outcomes: Vec::new(),
        }
    }

    #[test]
    fn an_outcome_reads_as_done_failed_or_not_run() {
        assert_eq!(classify("ok: Moved as a.jpg"), Outcome::Done);
        assert_eq!(classify("failed: no space"), Outcome::Failed);
        assert_eq!(classify("not run"), Outcome::NotRun);
    }

    #[test]
    fn a_marker_that_repeats_the_row_path_is_said_briefly() {
        assert_eq!(outside_label("Outside /tmp", "/tmp"), "outside this folder");
        // A marker that names a different path (a destination) keeps it.
        assert_eq!(
            outside_label("Outside /var/x", "Move a.txt"),
            "Outside /var/x"
        );
    }

    #[test]
    fn an_install_offers_two_answers_and_a_plan_four() {
        let labels = |card: &ApprovalCard| {
            card.options()
                .into_iter()
                .map(option_label)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(&card(1)),
            vec![
                "Approve",
                "Approve for this session",
                "Always for this folder",
                "Deny"
            ]
        );
        for title in [
            "Save plugin photo-tags",
            "Delete plugin photo-tags",
            "Discard draft",
        ] {
            let mut card = card(1);
            card.title = title.to_owned();
            assert_eq!(labels(&card), vec!["Approve", "Deny"], "{title}");
        }
    }

    #[test]
    fn the_answer_and_the_decided_card_take_the_decision_colour() {
        let palette = palette();
        for (decision, wash, answer, alpha) in [
            (
                ApprovalDecision::Approve,
                ColorToken::Success,
                ColorToken::Success,
                0.12_f32,
            ),
            (
                ApprovalDecision::ApproveForSession,
                ColorToken::Success,
                ColorToken::Text,
                0.0,
            ),
            (
                ApprovalDecision::ApproveForFolder,
                ColorToken::Success,
                ColorToken::Text,
                0.0,
            ),
            (
                ApprovalDecision::Deny,
                ColorToken::Danger,
                ColorToken::Danger,
                0.10,
            ),
        ] {
            assert_eq!(decision_wash(decision), wash, "{decision:?}");
            let style =
                answer_style(palette, decision, false)(&iced::Theme::Light, button::Status::Active);
            assert_eq!(style.text_color, col(palette, answer), "{decision:?}");
            let expected =
                (alpha > 0.0).then(|| Background::Color(kit::tint(col(palette, answer), alpha)));
            assert_eq!(style.background, expected, "{decision:?}");
        }

        let alpha = |style: button::Style| match style.background {
            Some(Background::Color(color)) => color.a,
            _ => 0.0,
        };
        let plain = answer_style(palette, ApprovalDecision::Approve, false)(
            &iced::Theme::Light,
            button::Status::Active,
        );
        let highlighted = answer_style(palette, ApprovalDecision::Approve, true)(
            &iced::Theme::Light,
            button::Status::Active,
        );
        assert!(
            alpha(highlighted) > alpha(plain),
            "the chosen answer stands out"
        );
    }

    #[test]
    fn the_enter_hint_sits_on_the_highlighted_answer() {
        let palette = palette();
        let card = card(1);
        for cursor in [0, 2] {
            let mut state = FrameState::new(DisplaySettings::default());
            state.assistant.card_cursor = cursor;
            let label = option_label(card.options()[cursor]);
            let mut ui = Simulator::with_size(
                Settings::default(),
                Size::new(460.0, 760.0),
                approval_dock(&state, palette, &card),
            );
            let answer = ui
                .find(label)
                .unwrap_or_else(|_| panic!("{label}"))
                .bounds();
            let hint = ui.find("Enter").expect("the Enter hint").bounds();
            assert!(
                (hint.center_y() - answer.center_y()).abs() < 4.0,
                "cursor {cursor}: hint {hint:?} is off the {label} row {answer:?}"
            );
            assert!(
                hint.x >= answer.x + answer.width - 2.0,
                "cursor {cursor}: the hint must follow {label}, not lead it"
            );
        }
    }

    #[test]
    fn result_counts_separate_done_failed_and_not_run() {
        let mut card = card(1);
        assert_eq!(result_counts(&card), (0, 0, 0));
        card.outcomes = vec![
            "ok: Moved as a.jpg".to_owned(),
            "failed: no space".to_owned(),
            "not run".to_owned(),
            "ok: Moved b.jpg".to_owned(),
        ];
        assert_eq!(result_counts(&card), (2, 1, 1));
    }

    #[test]
    fn a_card_part_header_emits_its_own_toggle_message() {
        let assets = Assets::load().expect("assets");
        let palette = assets.light;
        let card = card(1);
        for (part, label) in [
            (CardPart::Proposal, "Approve this plan (1 operations)"),
            (CardPart::Result, "✓ 2 succeeded"),
        ] {
            let mut ui = Simulator::with_size(
                Settings::default(),
                Size::new(460.0, 760.0),
                toggle_header(&assets, palette, card.id, part, false, text(label).into()),
            );
            assert!(ui.click(label).is_ok(), "{label} must be clickable");
            assert_eq!(
                ui.into_messages().collect::<Vec<_>>(),
                vec![FrameMessage::Assistant(PanelMessage::CardPartToggled {
                    id: card.id,
                    part,
                })]
            );
        }
    }
}
