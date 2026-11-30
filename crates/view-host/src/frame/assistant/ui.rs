//! The assistant panel's Iced rendering and the responsive body slot.

use std::rc::Rc;

use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::widget::{
    button, container, mouse_area, row, rule, scrollable, text, text_editor, text_input,
};
use iced::{
    Alignment, Background, Border, Element, Length, Padding, Rectangle, Shadow, Size, Theme, Vector,
};
use view_model::assistant::{
    Message, MessageRole, MessageStatus, Mode, Provider, Step, StepOutcome, TimelineItem,
};
use view_model::icon::IconName;
use view_model::node::ButtonStyle;
use view_model::palette::Palette;
use view_model::tokens::{ColorToken, Space as SpaceToken, TextSize};

use crate::assets::Assets;
use crate::frame::assistant::markdown;
use crate::frame::assistant::message::PanelMessage;
use crate::frame::assistant::state::{
    ChatState, ComposerAction, PanelLayout, PanelScreen, SetupState, SetupStep, panel_layout,
    step_output_text,
};
use crate::frame::message::FrameMessage;
use crate::frame::metrics;
use crate::frame::state::FrameState;
use crate::frame::toolbar::{self, LabelMode};
use crate::frame::ui::{BOLD, col, icon_element, px, space};
use crate::theme;

/// The composer's widget id.
pub(crate) const COMPOSER_ID: &str = "morph.assistant.composer";

/// The Empty_State's exact title.
pub const EMPTY_TITLE: &str = "Connect a model to use the assistant";

/// The Empty_State's local-key sentence.
pub const EMPTY_LOCAL_KEYS: &str =
    "Your API keys stay on this computer and are only read when they are needed.";

/// Composes the body's view slot and the assistant panel.
///
/// Notifications are handed to the same widget so their right inset follows the
/// rendered panel width in both docked and overlay modes (Requirement 3.11).
pub(crate) fn body<'a, M: Clone + 'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    view: Element<'a, M>,
    notifications: Option<Element<'a, M>>,
    palette: Palette,
    map: impl Fn(FrameMessage) -> M + Clone + 'a,
) -> Element<'a, M> {
    let map: Rc<dyn Fn(FrameMessage) -> M + 'a> = Rc::new(map);
    let panel = state.assistant.open.then(|| {
        let map = Rc::clone(&map);
        panel_element(state, assets, palette).map(move |message| map(message))
    });

    if panel.is_none() && notifications.is_none() {
        return view;
    }

    Element::new(PanelBody {
        view,
        notifications,
        panel,
        sidebar: state.settings.sidebar_width.px(),
        stored_width: state.assistant.stored_width,
        rendered: PanelLayout::Closed,
        window_width: 0,
        panel_left: 0.0,
        dragging: false,
        map,
    })
}

/// The Assistant control appended after the View group's Settings control.
pub(crate) fn toolbar_control<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    mode: LabelMode,
) -> Element<'a, FrameMessage> {
    let active = state.assistant.open;
    let color = if active {
        col(palette, ColorToken::OnSelection)
    } else {
        col(palette, ColorToken::Text)
    };
    let mut content = vec![icon_element(
        assets,
        IconName::Assistant,
        f32::from(metrics::TOOLBAR_ICON),
        color,
    )];
    if mode == LabelMode::IconAndLabel {
        content.push(
            text(toolbar::ASSISTANT_LABEL)
                .size(px(state, TextSize::Md))
                .color(color)
                .into(),
        );
    }

    let labelled = mode == LabelMode::IconAndLabel;
    let mut button = iced::widget::button(
        row(content)
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center),
    )
    .height(Length::Fixed(f32::from(metrics::TOOLBAR_LABEL_HEIGHT)))
    .style(theme::toolbar_button(palette, active))
    .on_press(FrameMessage::Assistant(PanelMessage::Toggle));

    button = if labelled {
        button.padding(Padding::from([0.0, space(SpaceToken::Xs)]))
    } else {
        button
            .width(Length::Fixed(f32::from(metrics::TOOLBAR_BUTTON)))
            .padding(Padding::from(0))
    };

    iced::widget::tooltip(
        button,
        text(toolbar::assistant_tooltip()).size(px(state, TextSize::Sm)),
        iced::widget::tooltip::Position::Bottom,
    )
    .gap(space(SpaceToken::Xs))
    .padding(space(SpaceToken::Xs))
    .style(theme::tooltip(palette))
    .into()
}

fn panel_element<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let divider = mouse_area(
        container(
            rule::vertical(f32::from(metrics::DIVIDER_WIDTH))
                .style(theme::divider(palette, state.assistant.dragging)),
        )
        .width(Length::Fixed(f32::from(metrics::DIVIDER_HIT)))
        .height(Length::Fill)
        .align_x(Alignment::Center),
    )
    .on_press(FrameMessage::Assistant(PanelMessage::DividerPressed))
    .interaction(mouse::Interaction::ResizingHorizontally);

    let header = container(
        row![
            icon_element(
                assets,
                IconName::Assistant,
                f32::from(metrics::TOOLBAR_ICON),
                col(palette, ColorToken::Text),
            ),
            text("Assistant")
                .size(px(state, TextSize::Lg))
                .font(crate::frame::ui::BOLD)
                .color(col(palette, ColorToken::Text)),
            iced::widget::Space::new().width(Length::Fill),
            close_button(assets, palette),
        ]
        .spacing(space(SpaceToken::Sm))
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([
        space(SpaceToken::Sm),
        space(SpaceToken::Md),
    ]));

    let mut children: Vec<Element<'a, FrameMessage>> = vec![header.into()];
    children.push(container(rule::horizontal(1).style(theme::separator(palette))).into());
    children.push(screen_content(state, assets, palette));
    if state.assistant.screen == PanelScreen::Chat {
        children.push(composer(state, palette));
    }

    let content = container(
        iced::widget::column(children)
            .width(Length::Fill)
            .height(Length::Fill)
            .spacing(space(SpaceToken::Sm)),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(panel_style(palette));

    row![divider, content]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn close_button<'a>(assets: &'a Assets, palette: Palette) -> Element<'a, FrameMessage> {
    iced::widget::button(icon_element(
        assets,
        IconName::Close,
        f32::from(metrics::TOOLBAR_ICON),
        col(palette, ColorToken::TextMuted),
    ))
    .width(Length::Fixed(f32::from(metrics::TOOLBAR_BUTTON)))
    .height(Length::Fixed(f32::from(metrics::TOOLBAR_BUTTON)))
    .padding(Padding::from(0))
    .style(theme::toolbar_button(palette, false))
    .on_press(FrameMessage::Assistant(PanelMessage::Close))
    .into()
}

fn screen_content<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let chat = &state.assistant.chat;
    if !chat.has_connection() && matches!(state.assistant.screen, PanelScreen::Chat) {
        return container(empty_state(state, assets, palette))
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    let content: Element<'a, FrameMessage> = match state.assistant.screen {
        PanelScreen::Empty => empty_state(state, assets, palette),
        PanelScreen::Setup => match &state.assistant.setup {
            Some(setup) => setup_screen(state, setup, palette),
            None => empty_state(state, assets, palette),
        },
        PanelScreen::Chat => chat_screen(state, palette),
        PanelScreen::History => history_screen(state, palette),
        PanelScreen::Settings => settings_screen(state, palette),
    };

    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding::from(space(SpaceToken::Md)))
        .into()
}

/// A small text button carrying one panel message.
pub(crate) fn action_button<'a>(
    state: &'a FrameState,
    palette: Palette,
    label: impl Into<String>,
    message: PanelMessage,
    primary: bool,
) -> Element<'a, FrameMessage> {
    let style = if primary {
        ButtonStyle::Primary
    } else {
        ButtonStyle::Secondary
    };
    let color = if primary {
        ColorToken::OnAccent
    } else {
        ColorToken::Text
    };
    let label: String = label.into();
    button(
        text(label)
            .size(px(state, TextSize::Sm))
            .color(col(palette, color)),
    )
    .padding(Padding::from([2.0, space(SpaceToken::Sm)]))
    .style(theme::primitive_button(palette, style))
    .on_press(FrameMessage::Assistant(message))
    .into()
}

/// A control that looks like a button but emits nothing.
fn disabled_button<'a>(
    state: &'a FrameState,
    palette: Palette,
    label: impl Into<String>,
) -> Element<'a, FrameMessage> {
    let label: String = label.into();
    button(
        text(label)
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::TextMuted)),
    )
    .padding(Padding::from([2.0, space(SpaceToken::Sm)]))
    .style(theme::primitive_button(palette, ButtonStyle::Secondary))
    .into()
}

fn setup_screen<'a>(
    state: &'a FrameState,
    setup: &'a SetupState,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let mut children: Vec<Element<'a, FrameMessage>> = Vec::new();
    children.push(
        text(match setup.step {
            SetupStep::Provider => "Choose a provider",
            SetupStep::Credentials => "Connect",
            SetupStep::Testing => "Testing the connection",
            SetupStep::Model => "Choose a model",
            SetupStep::Saving => "Saving the connection",
        })
        .size(px(state, TextSize::Lg))
        .font(BOLD)
        .color(col(palette, ColorToken::Text))
        .into(),
    );

    match setup.step {
        SetupStep::Provider => {
            for provider in Provider::ALL {
                let mut label = provider.display_name().to_owned();
                if provider.is_local() {
                    label.push_str("  \u{b7} local");
                }
                children.push(action_button(
                    state,
                    palette,
                    label,
                    PanelMessage::SetupChooseProvider(provider),
                    false,
                ));
            }
            children.push(action_button(
                state,
                palette,
                "Cancel",
                PanelMessage::SetupCancel,
                false,
            ));
        }
        SetupStep::Credentials | SetupStep::Testing => {
            let fields = setup.fields();
            children.push(field(
                state,
                palette,
                "Name",
                &setup.label,
                false,
                PanelMessage::SetupLabelChanged,
            ));
            if fields.show_key {
                let key_label = if fields.key_required {
                    "API key"
                } else {
                    "API key (optional)"
                };
                let value = setup.key.masked_text();
                children.push(
                    row![
                        text_input(key_label, &value)
                            .secure(!setup.key.visible)
                            .on_input(|text| FrameMessage::Assistant(
                                PanelMessage::SetupSecretInput(text)
                            ))
                            .size(px(state, TextSize::Sm))
                            .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
                            .style(theme::text_field(palette, false)),
                        action_button(
                            state,
                            palette,
                            if setup.key.visible { "Hide" } else { "Show" },
                            PanelMessage::SetupKeyVisibilityToggled,
                            false,
                        ),
                    ]
                    .spacing(space(SpaceToken::Xs))
                    .into(),
                );
            }
            if fields.show_base_url {
                children.push(field(
                    state,
                    palette,
                    "Base URL",
                    &setup.base_url,
                    false,
                    PanelMessage::SetupBaseUrlChanged,
                ));
            }
            if let Some(reason) = setup.validation().reason {
                children.push(
                    text(reason)
                        .size(px(state, TextSize::Sm))
                        .color(col(palette, ColorToken::Danger))
                        .into(),
                );
            }
            if let Some(error) = &setup.error {
                children.push(
                    text(error)
                        .size(px(state, TextSize::Sm))
                        .color(col(palette, ColorToken::Danger))
                        .into(),
                );
            }
            let test: Element<'a, FrameMessage> = if setup.testing {
                text("Testing\u{2026}")
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::TextMuted))
                    .into()
            } else {
                if setup.validation().test_enabled() {
                    action_button(
                        state,
                        palette,
                        "Test connection",
                        PanelMessage::SetupTestRequested,
                        true,
                    )
                } else {
                    disabled_button(state, palette, "Test connection")
                }
            };
            children.push(test);
            children.push(action_button(
                state,
                palette,
                "Back",
                PanelMessage::SetupBack,
                false,
            ));
        }
        SetupStep::Model | SetupStep::Saving => {
            if setup.listing_supported {
                children.push(field(
                    state,
                    palette,
                    "Search models",
                    &setup.model_search,
                    false,
                    PanelMessage::SetupModelFilterChanged,
                ));
                for model in setup.visible_models() {
                    let selected = setup.selected_model.as_deref() == Some(model.id.as_str());
                    let mark = if selected { "\u{2713} " } else { "  " };
                    let label = format!(
                        "{mark}{}  {}  {}  {}",
                        model.id,
                        model
                            .context_window
                            .map_or_else(String::new, |window| format!("{window} tokens")),
                        model.reasoning.map_or_else(String::new, |reasoning| {
                            if reasoning {
                                "reasoning".to_owned()
                            } else {
                                "no reasoning".to_owned()
                            }
                        }),
                        model.price.clone().unwrap_or_default(),
                    );
                    children.push(action_button(
                        state,
                        palette,
                        label,
                        PanelMessage::SetupModelSelected(model.id.clone()),
                        selected,
                    ));
                }
            } else {
                children.push(field(
                    state,
                    palette,
                    "Model id",
                    &setup.model_id,
                    false,
                    PanelMessage::SetupModelIdChanged,
                ));
            }
            if setup.session_only {
                children.push(
                    text("No keychain found. The key will be forgotten when Morph exits.")
                        .size(px(state, TextSize::Sm))
                        .color(col(palette, ColorToken::TextMuted))
                        .into(),
                );
            }
            if let Some(error) = &setup.error {
                children.push(
                    text(error)
                        .size(px(state, TextSize::Sm))
                        .color(col(palette, ColorToken::Danger))
                        .into(),
                );
            }
            if setup.step == SetupStep::Saving {
                children.push(
                    text("Saving\u{2026}")
                        .size(px(state, TextSize::Sm))
                        .color(col(palette, ColorToken::TextMuted))
                        .into(),
                );
            } else {
                if setup.can_save() {
                    children.push(action_button(
                        state,
                        palette,
                        "Save",
                        PanelMessage::SetupSaveRequested,
                        true,
                    ));
                } else {
                    children.push(disabled_button(state, palette, "Save"));
                }
            }
            children.push(action_button(
                state,
                palette,
                "Back",
                PanelMessage::SetupBack,
                false,
            ));
        }
    }

    scrollable(
        iced::widget::column(children)
            .width(Length::Fill)
            .spacing(space(SpaceToken::Sm)),
    )
    .height(Length::Fill)
    .into()
}

fn field<'a>(
    state: &'a FrameState,
    palette: Palette,
    label: &'a str,
    value: &'a str,
    secure: bool,
    message: fn(String) -> PanelMessage,
) -> Element<'a, FrameMessage> {
    text_input(label, value)
        .secure(secure)
        .on_input(move |text| FrameMessage::Assistant(message(text)))
        .size(px(state, TextSize::Sm))
        .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
        .style(theme::text_field(palette, false))
        .into()
}

fn chat_screen<'a>(state: &'a FrameState, palette: Palette) -> Element<'a, FrameMessage> {
    let chat = &state.assistant.chat;
    let header = chat_header(state, palette);
    let mut children: Vec<Element<'a, FrameMessage>> = vec![header];

    if chat.mode() == Mode::Plugin {
        let folder = chat
            .plugin_folder
            .clone()
            .unwrap_or_else(|| "the user plugin folder".to_owned());
        children.push(
            text(format!("Creates plugins in {folder}"))
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
        );
    }

    // A failing view of a plugin this Conversation installed offers a repair
    // turn (Requirement 24.15).
    if let Some(plugin) = chat.repair_offer.clone() {
        children.push(
            row![
                text(format!("The view from {plugin} failed."))
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::Warning)),
                action_button(
                    state,
                    palette,
                    "Send diagnostics to the assistant",
                    PanelMessage::SendDiagnostics(plugin),
                    false,
                ),
            ]
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center)
            .wrap()
            .into(),
        );
    }

    let full_path = state
        .pane
        .location
        .as_ref()
        .map(|location| format!("/{}", location.path.segments.join("/")))
        .unwrap_or_else(|| "/".to_owned());
    children.push(
        iced::widget::tooltip(
            text(context_label(state))
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted)),
            text(full_path).size(px(state, TextSize::Sm)),
            iced::widget::tooltip::Position::Top,
        )
        .gap(space(SpaceToken::Xs))
        .padding(space(SpaceToken::Xs))
        .style(theme::tooltip(palette))
        .into(),
    );

    let mut transcript: Vec<Element<'a, FrameMessage>> = Vec::new();
    for item in &chat.conversation.timeline {
        transcript.push(timeline_item(state, palette, item, chat));
    }
    if let Some(status) = &chat.status {
        transcript.push(
            text(status.clone())
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
        );
    }
    if chat.new_messages {
        transcript.push(action_button(
            state,
            palette,
            "New messages",
            PanelMessage::ScrollToBottom,
            false,
        ));
    }
    children.push(
        scrollable(
            iced::widget::column(transcript)
                .width(Length::Fill)
                .spacing(space(SpaceToken::Sm)),
        )
        .id(iced::widget::Id::new(TRANSCRIPT_ID))
        .height(Length::Fill)
        .into(),
    );

    iced::widget::column(children)
        .width(Length::Fill)
        .height(Length::Fill)
        .spacing(space(SpaceToken::Sm))
        .into()
}

/// The transcript widget id.
pub(crate) const TRANSCRIPT_ID: &str = "morph.assistant.transcript";

fn chat_header<'a>(state: &'a FrameState, palette: Palette) -> Element<'a, FrameMessage> {
    let mode = state.assistant.chat.mode();
    let mut header = row![
        action_button(
            state,
            palette,
            Mode::Assist.label(),
            PanelMessage::ModeChanged(Mode::Assist),
            mode == Mode::Assist,
        ),
        action_button(
            state,
            palette,
            Mode::Plugin.label(),
            PanelMessage::ModeChanged(Mode::Plugin),
            mode == Mode::Plugin,
        ),
    ]
    .spacing(space(SpaceToken::Xs));

    for connection in &state.assistant.chat.connections {
        let mark = if state.assistant.chat.active == Some(connection.id) {
            "\u{2713} "
        } else {
            "  "
        };
        header = header.push(action_button(
            state,
            palette,
            format!("{mark}{} \u{b7} {}", connection.label, connection.model_id),
            PanelMessage::ConnectionChosen(Some(connection.id)),
            state.assistant.chat.active == Some(connection.id),
        ));
    }
    header = header
        .push(action_button(
            state,
            palette,
            "Add connection\u{2026}",
            PanelMessage::ConnectionChosen(None),
            false,
        ))
        .push(action_button(
            state,
            palette,
            "New",
            PanelMessage::NewChat,
            false,
        ))
        .push(action_button(
            state,
            palette,
            "History",
            PanelMessage::OpenHistory,
            false,
        ))
        .push(action_button(
            state,
            palette,
            "Settings",
            PanelMessage::OpenSettings,
            false,
        ));
    header
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center)
        .into()
}

/// The context bar: the last two path segments and the selection count.
fn context_label(state: &FrameState) -> String {
    let path = state
        .pane
        .location
        .as_ref()
        .map(|location| location.path.segments.join("/"))
        .unwrap_or_default();
    let mut segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if segments.len() > 2 {
        segments = segments[segments.len() - 2..].to_vec();
    }
    let mut label = segments.join("/");
    if label.is_empty() {
        label = "/".to_owned();
    }
    let count = state.pane.selection.count;
    if count > 0 {
        label.push_str(&format!(" \u{b7} {count} selected"));
    }
    label
}

fn timeline_item<'a>(
    state: &'a FrameState,
    palette: Palette,
    item: &'a TimelineItem,
    chat: &'a ChatState,
) -> Element<'a, FrameMessage> {
    match item {
        TimelineItem::Message(message) => message_item(state, palette, message),
        TimelineItem::StepSummary(summary) => {
            let mut list: Vec<Element<'a, FrameMessage>> = vec![action_button(
                state,
                palette,
                summary.label(),
                PanelMessage::StepSummaryToggled,
                chat.summary_expanded,
            )];
            if chat.summary_expanded {
                for step in &summary.steps {
                    list.push(step_line(state, palette, step, chat));
                }
            }
            iced::widget::column(list)
                .spacing(space(SpaceToken::Xs))
                .into()
        }
        TimelineItem::Approval(card) => approval_card(state, palette, card),
        TimelineItem::Success(card) => success_card(state, palette, card),
        TimelineItem::Error(card) => error_card(state, palette, card),
        TimelineItem::Warning(text_value) => text(text_value)
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::Warning))
            .into(),
    }
}

fn message_item<'a>(
    state: &'a FrameState,
    palette: Palette,
    message: &'a Message,
) -> Element<'a, FrameMessage> {
    let muted = message.role == MessageRole::User;
    let mut children: Vec<Element<'a, FrameMessage>> = Vec::new();
    if muted {
        children.push(
            text(&message.text)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Text))
                .into(),
        );
    } else {
        children.push(markdown::blocks(
            state,
            palette,
            &view_model::markdown::parse(&message.text),
        ));
    }
    match message.status {
        MessageStatus::Stopped => children.push(
            text("Stopped")
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
        ),
        MessageStatus::Incomplete => children.push(
            text("Incomplete")
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Warning))
                .into(),
        ),
        MessageStatus::Streaming | MessageStatus::Complete => {}
    }
    iced::widget::column(children)
        .spacing(space(SpaceToken::Xs))
        .into()
}

fn step_line<'a>(
    state: &'a FrameState,
    palette: Palette,
    step: &'a Step,
    chat: &'a ChatState,
) -> Element<'a, FrameMessage> {
    let expanded = chat.expanded_steps.contains(&step.id);
    let failure = if matches!(step.outcome, StepOutcome::Failed { .. }) {
        " \u{2717}"
    } else {
        ""
    };
    let mut children: Vec<Element<'a, FrameMessage>> = vec![action_button(
        state,
        palette,
        format!(
            "{}{} \u{b7} {:.1} s",
            step.label,
            failure,
            step.duration_ms as f64 / 1000.0
        ),
        PanelMessage::StepToggled(step.id),
        expanded,
    )];
    if expanded {
        if !step.input.is_empty() {
            children.push(
                text(format!("Input: {}", step.input))
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::TextMuted))
                    .into(),
            );
        }
        match &step.outcome {
            StepOutcome::Succeeded { output } => {
                children.push(
                    text(step_output_text(output))
                        .size(px(state, TextSize::Sm))
                        .color(col(palette, ColorToken::Text))
                        .into(),
                );
            }
            StepOutcome::Failed { error } => {
                children.push(
                    text(error)
                        .size(px(state, TextSize::Sm))
                        .color(col(palette, ColorToken::Danger))
                        .into(),
                );
            }
            StepOutcome::Running | StepOutcome::NotRun => {}
        }
        if !step.reasoning.is_empty() {
            children.push(
                text(&step.reasoning)
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::TextMuted))
                    .into(),
            );
        }
    }
    iced::widget::column(children)
        .spacing(space(SpaceToken::Xs))
        .into()
}

fn error_card<'a>(
    state: &'a FrameState,
    palette: Palette,
    card: &'a view_model::assistant::ErrorCard,
) -> Element<'a, FrameMessage> {
    let mut children: Vec<Element<'a, FrameMessage>> = vec![
        text(&card.title)
            .size(px(state, TextSize::Sm))
            .font(BOLD)
            .color(col(palette, ColorToken::Danger))
            .into(),
        text(&card.message)
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::Text))
            .into(),
    ];
    let mut buttons: Vec<Element<'a, FrameMessage>> = Vec::new();
    for action in &card.actions {
        buttons.push(action_button(
            state,
            palette,
            action.label(),
            PanelMessage::CardAction(*action),
            false,
        ));
    }
    children.push(row(buttons).spacing(space(SpaceToken::Xs)).wrap().into());
    iced::widget::column(children)
        .spacing(space(SpaceToken::Xs))
        .into()
}

fn empty_state<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let connect = iced::widget::button(
        text("Connect")
            .size(px(state, TextSize::Md))
            .color(col(palette, ColorToken::OnAccent)),
    )
    .padding(Padding::from([
        space(SpaceToken::Xs),
        space(SpaceToken::Md),
    ]))
    .style(theme::primitive_button(palette, ButtonStyle::Primary))
    .on_press(FrameMessage::Assistant(PanelMessage::Connect));

    container(
        iced::widget::column![
            icon_element(
                assets,
                IconName::Assistant,
                px(state, TextSize::Xl) * 1.6,
                col(palette, ColorToken::TextMuted),
            ),
            text(EMPTY_TITLE)
                .size(px(state, TextSize::Lg))
                .font(BOLD)
                .color(col(palette, ColorToken::Text)),
            text(EMPTY_LOCAL_KEYS)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted)),
            connect,
        ]
        .spacing(space(SpaceToken::Md))
        .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .into()
}

fn composer<'a>(state: &'a FrameState, palette: Palette) -> Element<'a, FrameMessage> {
    let lines = state.assistant.composer.lines().count().clamp(1, 8);
    let editor = text_editor(state.assistant.composer_editor.content())
        .id(iced::widget::Id::new(COMPOSER_ID))
        .placeholder("Ask the assistant")
        .on_action(|action| {
            use iced::widget::text_editor::{Action, Edit};
            let action = match action {
                Action::Edit(Edit::Insert(character)) => ComposerAction::Insert(character),
                Action::Edit(Edit::Paste(text)) => ComposerAction::Paste(text.to_string()),
                Action::Edit(Edit::Enter) => ComposerAction::Enter,
                Action::Edit(Edit::Backspace | Edit::Delete) => ComposerAction::Backspace,
                _ => ComposerAction::Insert('\0'),
            };
            FrameMessage::Assistant(PanelMessage::ComposerAction(action))
        })
        .padding(Padding::from([
            space(SpaceToken::Xs),
            space(SpaceToken::Sm),
        ]))
        .size(px(state, TextSize::Md))
        .height(Length::Fixed(
            (lines as f32) * px(state, TextSize::Md) * 1.4,
        ));

    let send: Element<'a, FrameMessage> = if state.assistant.chat.running {
        action_button(state, palette, "Stop", PanelMessage::StopPressed, true)
    } else if state.assistant.can_send() {
        action_button(state, palette, "Send", PanelMessage::SendPressed, true)
    } else {
        disabled_button(state, palette, "Send")
    };

    container(
        row![editor, send]
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::End),
    )
    .width(Length::Fill)
    .padding(Padding {
        top: 0.0,
        right: space(SpaceToken::Md),
        bottom: space(SpaceToken::Md),
        left: space(SpaceToken::Md),
    })
    .into()
}

pub(crate) fn panel_style(palette: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let mut shadow = col(palette, ColorToken::Border);
        shadow.a = 0.35;
        container::Style {
            text_color: Some(col(palette, ColorToken::Text)),
            background: Some(Background::Color(col(palette, ColorToken::Surface))),
            border: Border {
                color: col(palette, ColorToken::Border),
                width: 0.0,
                radius: 0.0.into(),
            },
            shadow: Shadow {
                color: shadow,
                offset: Vector::new(-4.0, 0.0),
                blur_radius: 12.0,
            },
            snap: true,
        }
    }
}

/// The body widget: the view region, notifications and the panel.
///
/// A custom widget is needed because the docked/overlay decision depends on
/// the window width, which is known only during layout. The children are laid
/// out from the pure [`panel_layout`] result, then drawn in the same order.
struct PanelBody<'a, M> {
    view: Element<'a, M>,
    notifications: Option<Element<'a, M>>,
    panel: Option<Element<'a, M>>,
    sidebar: u16,
    stored_width: u16,
    rendered: PanelLayout,
    window_width: u16,
    panel_left: f32,
    dragging: bool,
    map: Rc<dyn Fn(FrameMessage) -> M + 'a>,
}

impl<M> PanelBody<'_, M> {
    fn children_refs(&self) -> Vec<&dyn Widget<M, Theme, iced::Renderer>> {
        let mut children: Vec<&dyn Widget<M, Theme, iced::Renderer>> = vec![self.view.as_widget()];
        if let Some(notifications) = &self.notifications {
            children.push(notifications.as_widget());
        }
        if let Some(panel) = &self.panel {
            children.push(panel.as_widget());
        }
        children
    }

    fn child_count(&self) -> usize {
        1 + usize::from(self.notifications.is_some()) + usize::from(self.panel.is_some())
    }
}

fn fixed_limits(width: f32, height: f32) -> layout::Limits {
    layout::Limits::new(Size::ZERO, Size::new(width.max(0.0), height.max(0.0)))
        .width(Length::Fixed(width.max(0.0)))
        .height(Length::Fixed(height.max(0.0)))
}

impl<M> Widget<M, Theme, iced::Renderer> for PanelBody<'_, M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn children(&self) -> Vec<Tree> {
        self.children_refs().into_iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children_refs());
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let bounds = limits.max();
        let width = if bounds.width.is_finite() {
            bounds.width
        } else {
            metrics::DEFAULT_WINDOW.0
        };
        let height = if bounds.height.is_finite() {
            bounds.height
        } else {
            metrics::DEFAULT_WINDOW.1
        };

        let window = (width.round().max(0.0).min(f32::from(u16::MAX)) as u16)
            .saturating_add(self.sidebar)
            .saturating_add(metrics::DIVIDER_HIT);
        self.window_width = window;
        self.rendered = if self.panel.is_some() {
            panel_layout(window, self.sidebar, self.stored_width)
        } else {
            PanelLayout::Closed
        };
        let panel_width = f32::from(self.rendered.width());
        self.panel_left = (width - panel_width).max(0.0);
        // Only a docked panel takes width from the view; an overlay floats over
        // the full-width view area (Requirements 4.5 to 4.7).
        let view_width = match self.rendered {
            PanelLayout::Docked { .. } => (width - panel_width).max(0.0),
            PanelLayout::Closed | PanelLayout::Overlay { .. } => width,
        };
        let notification_width = (width - panel_width).max(0.0);

        let mut nodes = Vec::with_capacity(self.child_count());
        let view = self.view.as_widget_mut().layout(
            &mut tree.children[0],
            renderer,
            &fixed_limits(view_width, height),
        );
        nodes.push(view);

        let mut index = 1;
        if let Some(notifications) = self.notifications.as_mut() {
            let node = notifications.as_widget_mut().layout(
                &mut tree.children[index],
                renderer,
                &fixed_limits(notification_width, height),
            );
            nodes.push(node);
            index += 1;
        }
        if let Some(panel) = self.panel.as_mut() {
            let node = panel
                .as_widget_mut()
                .layout(
                    &mut tree.children[index],
                    renderer,
                    &fixed_limits(panel_width, height),
                )
                .move_to((width - panel_width, 0.0));
            nodes.push(node);
        }

        layout::Node::with_children(Size::new(width, height), nodes)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if shell.is_event_captured() {
            return;
        }

        // The panel's six-pixel divider is dragged here, because only the body
        // widget knows both the pointer position and the window width.
        let divider_left = layout.bounds().x + self.panel_left;
        if self.panel.is_some()
            && let iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event
            && let Some(position) = cursor.position()
            && position.x >= divider_left
            && position.x <= divider_left + f32::from(metrics::DIVIDER_HIT)
        {
            self.dragging = true;
            shell.publish((self.map)(FrameMessage::Assistant(
                PanelMessage::DividerPressed,
            )));
            shell.capture_event();
            return;
        }
        if self.dragging {
            match event {
                iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    let width =
                        self.window_width.saturating_sub(
                            position.x.round().max(0.0).min(f32::from(u16::MAX)) as u16,
                        );
                    shell.publish((self.map)(FrameMessage::Assistant(
                        PanelMessage::DividerMoved { width },
                    )));
                    shell.capture_event();
                    return;
                }
                iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                | iced::Event::Mouse(mouse::Event::CursorLeft) => {
                    self.dragging = false;
                    shell.publish((self.map)(FrameMessage::Assistant(PanelMessage::DragEnded)));
                    shell.capture_event();
                    return;
                }
                _ => {}
            }
        }

        let children = layout.children().collect::<Vec<_>>();
        let panel_bounds = children.last().and_then(|layout| {
            (self.panel.is_some() && self.rendered != PanelLayout::Closed).then(|| layout.bounds())
        });
        let over_panel = matches!(self.rendered, PanelLayout::Overlay { .. })
            && panel_bounds
                .and_then(|bounds| cursor.position_in(bounds))
                .is_some();

        if !over_panel {
            self.view.as_widget_mut().update(
                &mut tree.children[0],
                event,
                children[0],
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }

        if shell.is_event_captured() {
            return;
        }

        let mut index = 1;
        if let Some(notifications) = self.notifications.as_mut() {
            if !over_panel {
                notifications.as_widget_mut().update(
                    &mut tree.children[index],
                    event,
                    children[index],
                    cursor,
                    renderer,
                    clipboard,
                    shell,
                    viewport,
                );
            }
            index += 1;
        }
        if shell.is_event_captured() {
            return;
        }
        if let Some(panel) = self.panel.as_mut() {
            panel.as_widget_mut().update(
                &mut tree.children[index],
                event,
                children[index],
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let children = layout.children().collect::<Vec<_>>();
        self.view.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            children[0],
            cursor,
            viewport,
        );

        let mut index = 1;
        if let Some(notifications) = &self.notifications {
            notifications.as_widget().draw(
                &tree.children[index],
                renderer,
                theme,
                style,
                children[index],
                cursor,
                viewport,
            );
            index += 1;
        }
        if let Some(panel) = &self.panel {
            panel.as_widget().draw(
                &tree.children[index],
                renderer,
                theme,
                style,
                children[index],
                cursor,
                viewport,
            );
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let children = layout.children().collect::<Vec<_>>();
        self.view
            .as_widget_mut()
            .operate(&mut tree.children[0], children[0], renderer, operation);

        let mut index = 1;
        if let Some(notifications) = self.notifications.as_mut() {
            notifications.as_widget_mut().operate(
                &mut tree.children[index],
                children[index],
                renderer,
                operation,
            );
            index += 1;
        }
        if let Some(panel) = self.panel.as_mut() {
            panel.as_widget_mut().operate(
                &mut tree.children[index],
                children[index],
                renderer,
                operation,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let children = layout.children().collect::<Vec<_>>();
        let mut interaction = self.view.as_widget().mouse_interaction(
            &tree.children[0],
            children[0],
            cursor,
            viewport,
            renderer,
        );

        let mut index = 1;
        if let Some(notifications) = &self.notifications {
            interaction = interaction.max(notifications.as_widget().mouse_interaction(
                &tree.children[index],
                children[index],
                cursor,
                viewport,
                renderer,
            ));
            index += 1;
        }
        if let Some(panel) = &self.panel {
            interaction = interaction.max(panel.as_widget().mouse_interaction(
                &tree.children[index],
                children[index],
                cursor,
                viewport,
                renderer,
            ));
        }
        interaction
    }

    fn overlay<'a>(
        &'a mut self,
        _tree: &'a mut Tree,
        _layout: Layout<'a>,
        _renderer: &iced::Renderer,
        _viewport: &Rectangle,
        _translation: Vector,
    ) -> Option<overlay::Element<'a, M, Theme, iced::Renderer>> {
        None
    }
}

/// An Approval_Card: its typed rows, its decision buttons and its outcomes.
fn approval_card<'a>(
    state: &'a FrameState,
    palette: Palette,
    card: &'a view_model::assistant::ApprovalCard,
) -> Element<'a, FrameMessage> {
    use view_model::assistant::ApprovalDecision;
    let mut children: Vec<Element<'a, FrameMessage>> = vec![
        text(&card.title)
            .size(px(state, TextSize::Sm))
            .font(BOLD)
            .color(col(palette, ColorToken::Text))
            .into(),
    ];
    for row in &card.rows {
        let mut line = row.description.clone();
        if let Some(outside) = &row.outside {
            line.push_str(&format!("  ({outside})"));
        }
        children.push(
            text(line)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
        );
    }
    if let Some(decision) = card.decision {
        children.push(
            text(format!("Decision: {}", decision_label(decision)))
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Text))
                .into(),
        );
    } else {
        let mut buttons = Vec::new();
        let install = card.title.starts_with("Install plugin");
        for decision in [
            ApprovalDecision::Approve,
            ApprovalDecision::ApproveForSession,
            ApprovalDecision::ApproveForFolder,
            ApprovalDecision::Deny,
        ] {
            // A plugin install has only `Approve` and `Deny` (PD-17).
            if install && !matches!(decision, ApprovalDecision::Approve | ApprovalDecision::Deny) {
                continue;
            }
            buttons.push(action_button(
                state,
                palette,
                decision_label(decision),
                PanelMessage::CardDecision {
                    id: card.id,
                    decision,
                },
                decision == ApprovalDecision::Approve,
            ));
        }
        children.push(row(buttons).spacing(space(SpaceToken::Xs)).wrap().into());
    }
    for outcome in &card.outcomes {
        children.push(
            text(outcome)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
        );
    }
    iced::widget::column(children)
        .spacing(space(SpaceToken::Xs))
        .into()
}

/// The button label of one decision.
fn decision_label(decision: view_model::assistant::ApprovalDecision) -> &'static str {
    use view_model::assistant::ApprovalDecision;
    match decision {
        ApprovalDecision::Approve => "Approve",
        ApprovalDecision::ApproveForSession => "Approve for this session",
        ApprovalDecision::ApproveForFolder => "Always for this folder",
        ApprovalDecision::Deny => "Deny",
    }
}

fn success_card<'a>(
    state: &'a FrameState,
    palette: Palette,
    card: &'a view_model::assistant::SuccessCard,
) -> Element<'a, FrameMessage> {
    let mut children: Vec<Element<'a, FrameMessage>> = vec![
        text(&card.title)
            .size(px(state, TextSize::Sm))
            .font(BOLD)
            .color(col(palette, ColorToken::Text))
            .into(),
    ];
    for line in &card.body {
        children.push(
            text(line)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
        );
    }
    if !card.actions.is_empty() {
        let mut buttons = Vec::new();
        for action in &card.actions {
            buttons.push(action_button(
                state,
                palette,
                action.label.clone(),
                PanelMessage::SuccessActionPressed(action.kind.clone()),
                false,
            ));
        }
        children.push(row(buttons).spacing(space(SpaceToken::Xs)).wrap().into());
    }
    iced::widget::column(children)
        .spacing(space(SpaceToken::Xs))
        .into()
}

/// The History screen: saved Conversations newest first and the confirmations.
fn history_screen<'a>(state: &'a FrameState, palette: Palette) -> Element<'a, FrameMessage> {
    let history = &state.assistant.history;
    let mut children: Vec<Element<'a, FrameMessage>> = vec![
        row![
            action_button(state, palette, "Back", PanelMessage::Escape, false),
            text("History")
                .size(px(state, TextSize::Md))
                .font(BOLD)
                .color(col(palette, ColorToken::Text)),
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center)
        .into(),
    ];

    if history.rows.is_empty() {
        children.push(
            text("No saved conversations yet.")
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
        );
    }

    for row_value in &history.rows {
        let damaged = row_value.damaged;
        let mut line: Vec<Element<'a, FrameMessage>> = Vec::new();
        let title = if damaged {
            format!("Damaged chat: {}", row_value.title)
        } else {
            format!("{}  · {}", row_value.title, row_value.mode.label())
        };
        line.push(
            text(title)
                .size(px(state, TextSize::Sm))
                .color(col(
                    palette,
                    if damaged {
                        ColorToken::Warning
                    } else {
                        ColorToken::Text
                    },
                ))
                .into(),
        );
        if let Some(id) = row_value.id {
            if let Some((draft_id, draft)) = &history.rename_draft
                && *draft_id == id
            {
                line.push(
                    text_input("Title", draft)
                        .size(px(state, TextSize::Sm))
                        .on_input(move |title| {
                            FrameMessage::Assistant(PanelMessage::HistoryRenameDraft { id, title })
                        })
                        .on_submit(FrameMessage::Assistant(PanelMessage::HistoryRename {
                            id,
                            title: draft.clone(),
                        }))
                        .into(),
                );
            }
            if !damaged {
                line.push(action_button(
                    state,
                    palette,
                    "Open",
                    PanelMessage::HistoryOpen(id),
                    false,
                ));
            }
            if !damaged && history.rename_draft.as_ref().map(|(draft, _)| *draft) != Some(id) {
                line.push(action_button(
                    state,
                    palette,
                    "Rename",
                    PanelMessage::HistoryRenameDraft {
                        id,
                        title: row_value.title.clone(),
                    },
                    false,
                ));
            }
            line.push(action_button(
                state,
                palette,
                if history.confirming == Some(id) {
                    "Confirm delete"
                } else {
                    "Delete"
                },
                PanelMessage::HistoryDelete(id),
                false,
            ));
        }
        children.push(
            row(line)
                .spacing(space(SpaceToken::Xs))
                .align_y(Alignment::Center)
                .wrap()
                .into(),
        );
    }

    children.push(action_button(
        state,
        palette,
        if history.confirming_clear {
            "Confirm clear all"
        } else {
            "Clear all"
        },
        PanelMessage::HistoryClearAll,
        false,
    ));

    scrollable(
        iced::widget::column(children)
            .spacing(space(SpaceToken::Xs))
            .width(Length::Fill),
    )
    .height(Length::Fill)
    .into()
}

/// Panel_Settings: Connections, Permissions and Privacy.
fn settings_screen<'a>(state: &'a FrameState, palette: Palette) -> Element<'a, FrameMessage> {
    let settings = &state.assistant.settings;
    let mut children: Vec<Element<'a, FrameMessage>> = vec![
        row![
            action_button(state, palette, "Back", PanelMessage::Escape, false),
            text("Settings")
                .size(px(state, TextSize::Md))
                .font(BOLD)
                .color(col(palette, ColorToken::Text)),
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center)
        .into(),
    ];

    if let Some(error) = &settings.error {
        children.push(
            text(error.clone())
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Danger))
                .into(),
        );
    }

    children.push(section_title(state, palette, "Connections"));
    for connection in &state.assistant.chat.connections {
        let active = state.assistant.chat.active == Some(connection.id);
        let label = format!(
            "{}{} · {}",
            if active { "\u{2713} " } else { "" },
            connection.label,
            connection.model_id
        );
        children.push(
            row![
                text(label)
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::Text)),
                action_button(
                    state,
                    palette,
                    "Set active",
                    PanelMessage::ConnectionSetActive(connection.id),
                    false,
                ),
                action_button(
                    state,
                    palette,
                    "Edit",
                    PanelMessage::ConnectionEdit(connection.id),
                    false,
                ),
                action_button(
                    state,
                    palette,
                    if settings.confirming_remove == Some(connection.id) {
                        "Confirm remove"
                    } else {
                        "Remove"
                    },
                    PanelMessage::ConnectionRemove(connection.id),
                    false,
                ),
            ]
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center)
            .wrap()
            .into(),
        );
    }
    children.push(action_button(
        state,
        palette,
        "Add connection…",
        PanelMessage::Connect,
        false,
    ));

    children.push(section_title(state, palette, "Permissions"));
    for grant in &settings.grants {
        children.push(
            row![
                text(format!("{} · {}", grant.folder, grant.capability.id()))
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::Text)),
                action_button(
                    state,
                    palette,
                    "Revoke",
                    PanelMessage::RevokeGrant {
                        capability: grant.capability,
                        folder: grant.folder.clone(),
                    },
                    false,
                ),
            ]
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center)
            .wrap()
            .into(),
        );
    }

    children.push(section_title(state, palette, "Privacy"));
    children.push(
        text(format!(
            "{} bytes sent this session",
            settings.privacy_total
        ))
        .size(px(state, TextSize::Sm))
        .color(col(palette, ColorToken::TextMuted))
        .into(),
    );
    for record in &settings.privacy {
        children.push(
            text(record.line.clone())
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Text))
                .into(),
        );
    }

    scrollable(
        iced::widget::column(children)
            .spacing(space(SpaceToken::Xs))
            .width(Length::Fill),
    )
    .height(Length::Fill)
    .into()
}

fn section_title<'a>(
    state: &'a FrameState,
    palette: Palette,
    title: &str,
) -> Element<'a, FrameMessage> {
    text(title.to_owned())
        .size(px(state, TextSize::Sm))
        .font(BOLD)
        .color(col(palette, ColorToken::TextMuted))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_empty_state_text_is_exact() {
        assert_eq!(EMPTY_TITLE, "Connect a model to use the assistant");
        assert!(EMPTY_LOCAL_KEYS.contains("this computer"));
        const {
            assert!(crate::frame::assistant::state::PANEL_MIN_WIDTH >= 300);
        }
    }
}
