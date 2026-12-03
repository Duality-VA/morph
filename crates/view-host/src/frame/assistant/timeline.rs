//! What the assistant did: the live indicator of a running Turn and the
//! expandable step list that stays in the transcript afterwards.
//!
//! While a Turn runs, one line names the current action and animates. When the
//! Turn ends, that line becomes a collapsed "Worked for 51s · 21 steps" row.
//! Either list opens to one row per Step, and a row opens to its input, result
//! and reasoning, so the whole task can be reviewed step by step.

use iced::widget::{button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Font, Length, Padding};
use view_model::assistant::{Step, StepOutcome, StepSummary};
use view_model::icon::IconName;
use view_model::palette::Palette;
use view_model::tokens::{ColorToken, Space as SpaceToken, TextSize};

use crate::assets::Assets;
use crate::frame::assistant::kit::{self, Kind};
use crate::frame::assistant::markdown;
use crate::frame::assistant::message::PanelMessage;
use crate::frame::assistant::project;
use crate::frame::assistant::state::{ChatState, THINKING, step_output_text};
use crate::frame::message::FrameMessage;
use crate::frame::state::FrameState;
use crate::frame::ui::{BOLD, col, icon_element, px, space};

/// The longest a details block grows before it scrolls.
const DETAILS_MAX_HEIGHT: f32 = 200.0;

/// The finished Turn's row: a collapsed summary that opens to its Steps.
pub(crate) fn summary_group<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    position: usize,
    summary: &'a StepSummary,
    chat: &'a ChatState,
) -> Element<'a, FrameMessage> {
    let expanded = chat.expanded_summaries.contains(&position);
    let commands = summary
        .steps
        .iter()
        .filter(|step| step.tool != "thinking")
        .count();
    let thoughts = summary
        .steps
        .iter()
        .filter(|step| step.tool == "thinking" || !step.reasoning.trim().is_empty())
        .count();
    let mut label = format!(
        "{commands} {}",
        if commands == 1 { "command" } else { "commands" }
    );
    if thoughts > 0 {
        label.push_str(&format!(
            " \u{b7} {thoughts} {}",
            if thoughts == 1 { "thought" } else { "thoughts" }
        ));
    }
    if summary.duration_ms > 0 {
        label = format!(
            "Worked for {} \u{b7} {label}",
            kit::duration_text(summary.duration_ms)
        );
    }
    let failed = summary
        .steps
        .iter()
        .filter(|step| matches!(step.outcome, StepOutcome::Failed { .. }))
        .count();

    let mut line: Vec<Element<'a, FrameMessage>> = vec![
        chevron(assets, palette, expanded),
        text(label)
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::TextMuted))
            .into(),
    ];
    if failed > 0 {
        line.push(
            text(format!("\u{b7} {failed} failed"))
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Danger))
                .into(),
        );
    }
    let header = button(
        row(line)
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center),
    )
    .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
    .style(kit::button_style(palette, Kind::Ghost, false))
    .on_press(FrameMessage::Assistant(PanelMessage::StepSummaryToggled(
        position,
    )));

    let mut group: Vec<Element<'a, FrameMessage>> = vec![header.into()];
    if expanded {
        group.push(step_list(state, assets, palette, &summary.steps, chat));
    }
    column(group).spacing(2.0).into()
}

/// A run of Project_Events, collapsed to one row so a long edit list does not
/// bury the answer. Expanding it shows each event and its diff.
pub(crate) fn project_group<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    position: usize,
    events: &[(usize, &'a view_model::project::ProjectEvent)],
    chat: &'a ChatState,
) -> Element<'a, FrameMessage> {
    let expanded = chat.expanded_project_groups.contains(&position);
    let label = format!(
        "{} project {}",
        events.len(),
        if events.len() == 1 {
            "change"
        } else {
            "changes"
        }
    );
    let header = button(
        row![
            chevron(assets, palette, expanded),
            icon_element(
                assets,
                IconName::File,
                12.0,
                col(palette, ColorToken::TextMuted)
            ),
            text(label)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted)),
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
    .style(kit::button_style(palette, Kind::Ghost, false))
    .on_press(FrameMessage::Assistant(PanelMessage::ProjectGroupToggled(
        position,
    )));

    let mut group: Vec<Element<'a, FrameMessage>> = vec![header.into()];
    if expanded {
        for (event_position, event) in events {
            group.push(project::event_row(
                state,
                assets,
                palette,
                *event_position,
                event,
                chat,
            ));
        }
    }
    column(group).spacing(2.0).into()
}

/// The running Turn's indicator: an animated line that names the current
/// action and stays until the next one replaces it.
pub(crate) fn live_group<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let chat = &state.assistant.chat;
    let label = chat.status.as_deref().unwrap_or(THINKING);
    let steps = chat.live_steps();

    let mut line: Vec<Element<'a, FrameMessage>> = vec![
        dots(palette, chat.anim),
        text(label)
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::Text))
            .into(),
        iced::widget::Space::new().width(Length::Fill).into(),
    ];
    if !steps.is_empty() {
        line.push(
            text(format!(
                "{} {}",
                steps.len(),
                if steps.len() == 1 { "step" } else { "steps" }
            ))
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::TextMuted))
            .into(),
        );
        line.push(chevron(assets, palette, chat.live_expanded));
    }
    let line = row(line)
        .spacing(space(SpaceToken::Sm))
        .align_y(Alignment::Center);

    let header: Element<'a, FrameMessage> = if steps.is_empty() {
        container(line)
            .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
            .into()
    } else {
        button(line)
            .width(Length::Fill)
            .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
            .style(kit::button_style(palette, Kind::Ghost, false))
            .on_press(FrameMessage::Assistant(PanelMessage::LiveStepsToggled))
            .into()
    };

    let mut group: Vec<Element<'a, FrameMessage>> = vec![header];
    if chat.live_expanded && !steps.is_empty() {
        group.push(step_list(state, assets, palette, steps, chat));
    }
    column(group).spacing(2.0).into()
}

/// Three dots that rise and fall in turn, one step per animation frame.
fn dots<'a>(palette: Palette, frame: u32) -> Element<'a, FrameMessage> {
    const PERIOD: u32 = 12;
    let accent = col(palette, ColorToken::Accent);
    let dot = |index: u32| -> Element<'a, FrameMessage> {
        let phase = ((frame + index * 3) % PERIOD) as f32 / PERIOD as f32;
        let level = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
        let color = kit::tint(accent, 0.25 + 0.75 * level);
        container(iced::widget::Space::new())
            .width(Length::Fixed(5.0))
            .height(Length::Fixed(5.0))
            .style(move |_| container::Style {
                background: Some(iced::Background::Color(color)),
                border: iced::Border {
                    radius: 2.5.into(),
                    ..iced::Border::default()
                },
                ..container::Style::default()
            })
            .into()
    };
    row![dot(0), dot(1), dot(2)]
        .spacing(3.0)
        .align_y(Alignment::Center)
        .into()
}

/// A disclosure arrow.
fn chevron<'a>(assets: &'a Assets, palette: Palette, expanded: bool) -> Element<'a, FrameMessage> {
    icon_element(
        assets,
        if expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        },
        12.0,
        col(palette, ColorToken::TextMuted),
    )
}

/// One row per Step, indented under its header.
fn step_list<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    steps: &'a [Step],
    chat: &'a ChatState,
) -> Element<'a, FrameMessage> {
    let rows: Vec<Element<'a, FrameMessage>> = steps
        .iter()
        .map(|step| step_row(state, assets, palette, step, chat))
        .collect();
    container(column(rows).spacing(1.0))
        .padding(Padding {
            top: 0.0,
            right: 0.0,
            bottom: space(SpaceToken::Xs),
            left: space(SpaceToken::Md),
        })
        .into()
}

/// The icon that stands for what a tool does.
fn tool_icon(tool: &str) -> IconName {
    match tool {
        "list_folder" => IconName::FolderOpen,
        "stat" => IconName::File,
        "read_file" => IconName::Document,
        "find" => IconName::Search,
        "summarize" => IconName::Views,
        "disk_space" => IconName::Drive,
        "search_text" => IconName::Search,
        "propose_plan" => IconName::Check,
        "propose_plugin" => IconName::Code,
        "thinking" => IconName::Assistant,
        _ => IconName::More,
    }
}

/// Whether a Step has anything to show when opened.
fn has_details(step: &Step) -> bool {
    let result = match &step.outcome {
        StepOutcome::Succeeded { output } => !output.is_empty(),
        StepOutcome::Failed { error } => !error.is_empty(),
        // A running Step opens to say so, and one the Turn ended first opens
        // to say it did not finish: either way the row is never a dead click.
        StepOutcome::Running | StepOutcome::NotRun => true,
    };
    result || !step.input.is_empty() || !step.reasoning.is_empty()
}

/// One Step: its tool icon, its label, how long it took when that is worth
/// saying, and an arrow when it opens.
fn step_row<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    step: &'a Step,
    chat: &'a ChatState,
) -> Element<'a, FrameMessage> {
    let failed = matches!(step.outcome, StepOutcome::Failed { .. });
    let running = matches!(step.outcome, StepOutcome::Running);
    let openable = has_details(step);
    let expanded = openable && chat.expanded_steps.contains(&step.id);

    let (icon, icon_color) = if failed {
        (IconName::Warning, ColorToken::Danger)
    } else {
        (tool_icon(&step.tool), ColorToken::TextMuted)
    };
    let mut line: Vec<Element<'a, FrameMessage>> = vec![
        icon_element(assets, icon, 14.0, col(palette, icon_color)),
        text(&step.label)
            .size(px(state, TextSize::Sm))
            .color(col(
                palette,
                if running || expanded {
                    ColorToken::Text
                } else {
                    ColorToken::TextMuted
                },
            ))
            .width(Length::Fill)
            .into(),
    ];
    // A local read takes microseconds; "0.0s" next to every row says nothing.
    if step.duration_ms >= 100 {
        line.push(
            text(kit::duration_text(step.duration_ms))
                .size(px(state, TextSize::Xs))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
        );
    }
    if openable {
        line.push(chevron(assets, palette, expanded));
    }
    let head = button(
        row(line)
            .spacing(space(SpaceToken::Sm))
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
    .style(kit::button_style(palette, Kind::Ghost, false))
    .on_press_maybe(
        openable.then_some(FrameMessage::Assistant(PanelMessage::StepToggled(step.id))),
    );

    if expanded {
        column![head, details(state, palette, step)]
            .spacing(4.0)
            .into()
    } else {
        head.into()
    }
}

/// The opened Step: input, result or error, and reasoning.
fn details<'a>(
    state: &'a FrameState,
    palette: Palette,
    step: &'a Step,
) -> Element<'a, FrameMessage> {
    let mut parts: Vec<Element<'a, FrameMessage>> = Vec::new();
    if !step.input.is_empty() {
        parts.push(block(
            state,
            palette,
            "Input",
            code(state, palette, step.input.clone(), false),
        ));
    }
    match &step.outcome {
        StepOutcome::Succeeded { output } if !output.is_empty() => {
            // The API reference is prose, often with tables. Showing it as a
            // monospaced file hid the very answers it exists to give.
            let body = if step.tool == "api_reference" {
                prose(state, palette, step_output_text(output))
            } else {
                code(state, palette, step_output_text(output), false)
            };
            parts.push(block(state, palette, "Result", body));
        }
        StepOutcome::Failed { error } if !error.is_empty() => {
            parts.push(block(
                state,
                palette,
                "Error",
                code(state, palette, error.clone(), true),
            ));
        }
        StepOutcome::Running => parts.push(block(
            state,
            palette,
            "Result",
            text("This step is still running.")
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
        )),
        StepOutcome::NotRun => parts.push(block(
            state,
            palette,
            "Result",
            text("The turn ended before this step ran.")
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Warning))
                .into(),
        )),
        _ => {}
    }
    if !step.reasoning.is_empty() {
        parts.push(block(
            state,
            palette,
            "Reasoning",
            text(&step.reasoning)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
        ));
    }
    container(
        container(
            column(parts)
                .spacing(space(SpaceToken::Sm))
                .width(Length::Fill),
        )
        .padding(space(SpaceToken::Sm))
        .width(Length::Fill)
        .style(kit::card_style(palette, ColorToken::SurfaceAlt, None)),
    )
    .padding(Padding {
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
        left: space(SpaceToken::Sm),
    })
    .into()
}

/// A titled section of the opened Step.
fn block<'a>(
    state: &'a FrameState,
    palette: Palette,
    title: &'static str,
    body: Element<'a, FrameMessage>,
) -> Element<'a, FrameMessage> {
    column![
        text(title)
            .size(px(state, TextSize::Xs))
            .font(BOLD)
            .color(col(palette, ColorToken::TextMuted)),
        body,
    ]
    .spacing(2.0)
    .into()
}

/// Markdown prose that scrolls when it grows past [`DETAILS_MAX_HEIGHT`].
fn prose<'a>(state: &'a FrameState, palette: Palette, value: String) -> Element<'a, FrameMessage> {
    let document = view_model::markdown::parse(&value);
    container(scrollable(
        container(markdown::blocks(state, palette, &document)).width(Length::Fill),
    ))
    .max_height(DETAILS_MAX_HEIGHT)
    .width(Length::Fill)
    .into()
}

/// Monospaced text that scrolls when it grows past [`DETAILS_MAX_HEIGHT`].
fn code<'a>(
    state: &'a FrameState,
    palette: Palette,
    value: String,
    error: bool,
) -> Element<'a, FrameMessage> {
    container(scrollable(
        text(value)
            .font(Font::MONOSPACE)
            .size(px(state, TextSize::Xs))
            .color(col(
                palette,
                if error {
                    ColorToken::Danger
                } else {
                    ColorToken::Text
                },
            ))
            .width(Length::Fill),
    ))
    .max_height(DETAILS_MAX_HEIGHT)
    .width(Length::Fill)
    .into()
}
