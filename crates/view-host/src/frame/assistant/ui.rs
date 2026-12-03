//! The assistant panel's Iced rendering and the responsive body slot.

use std::rc::Rc;

use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::widget::{
    button, container, mouse_area, row, rule, scrollable, text, text_editor, text_input,
};
use iced::{
    Alignment, Background, Border, Color, Element, Length, Padding, Rectangle, Shadow, Size, Theme,
    Vector, keyboard,
};
use view_model::assistant::{
    ConnectionId, Message, MessageRole, MessageStatus, Mode, Provider, Step, StepOutcome,
    TimelineItem,
};
use view_model::icon::IconName;
use view_model::node::ButtonStyle;
use view_model::palette::Palette;
use view_model::tokens::{ColorToken, Space as SpaceToken, TextSize};

use crate::assets::Assets;
use crate::frame::assistant::cards;
use crate::frame::assistant::kit;
use crate::frame::assistant::landing;
use crate::frame::assistant::markdown;
use crate::frame::assistant::message::PanelMessage;
use crate::frame::assistant::screens;
use crate::frame::assistant::state::{
    Catalog, ChatState, ComposerAction, ContextItem, PanelFocus, PanelLayout, PanelPopover,
    PanelScreen, SetupState, SetupStep, matching_models, panel_layout, step_output_text,
};
use crate::frame::message::FrameMessage;
use crate::frame::metrics;
use crate::frame::state::FrameState;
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
    secret: Option<&'a str>,
) -> Element<'a, M> {
    let map: Rc<dyn Fn(FrameMessage) -> M + 'a> = Rc::new(map);
    let panel = state.assistant.open.then(|| {
        let map = Rc::clone(&map);
        panel_element(state, assets, palette, secret).map(move |message| map(message))
    });

    if panel.is_none() && notifications.is_none() {
        return view;
    }

    Element::new(PanelBody {
        view,
        notifications,
        panel,
        sidebar: state.sidebar_px(),
        stored_width: state.assistant.stored_width,
        rendered: PanelLayout::Closed,
        window_width: 0,
        panel_left: 0.0,
        // The widget is rebuilt after every message, so the drag must live in
        // the frame state; a widget field would forget it after the press.
        dragging: state.assistant.open && state.assistant.dragging,
        panel_focused: state.assistant.has_focus(),
        map,
    })
}

fn panel_element<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    secret: Option<&'a str>,
) -> Element<'a, FrameMessage> {
    // The same soft edge as the sidebar's, mirrored: the view is on the left.
    let divider = mouse_area(
        container(iced::widget::Space::new())
            .width(Length::Fixed(f32::from(metrics::DIVIDER_HIT)))
            .height(Length::Fill)
            .style(theme::divider(palette, state.assistant.dragging)),
    )
    .on_press(FrameMessage::Assistant(PanelMessage::DividerPressed))
    .interaction(mouse::Interaction::ResizingHorizontally);

    let mut children: Vec<Element<'a, FrameMessage>> = vec![
        header(state, assets, palette),
        container(rule::horizontal(1).style(theme::separator(palette))).into(),
        screen_content(state, assets, palette, secret),
    ];
    if state.assistant.screen.is_chat()
        && let Some(card) = state.assistant.open_card()
    {
        children.push(cards::approval_dock(state, palette, card));
    }
    if state.assistant.screen.is_chat() && state.assistant.chat.has_connection() {
        if state.assistant.popover == Some(PanelPopover::Models) {
            children.push(model_picker(state, assets, palette));
        }
        if state.assistant.popover == Some(PanelPopover::Effort) {
            children.push(effort_picker(state, assets, palette));
        }
        if state.assistant.popover == Some(PanelPopover::Context) {
            children.push(context_picker(state, assets, palette));
        }
        children.push(composer(state, assets, palette));
    } else if state.assistant.screen == PanelScreen::PluginLanding {
        // No composer on the plugin hub: the Mode switch sits at the bottom
        // centre.
        children.push(
            container(mode_switch(state, palette))
                .width(Length::Fill)
                .center_x(Length::Fill)
                .padding(Padding {
                    top: space(SpaceToken::Xs),
                    right: space(SpaceToken::Md),
                    bottom: space(SpaceToken::Md),
                    left: space(SpaceToken::Md),
                })
                .into(),
        );
    }

    let content = container(
        iced::widget::column(children)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(panel_style(palette));

    row![divider, content]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// The panel header: the title, then New chat, History, Settings and Close as
/// icon buttons, so every control fits the 300 px minimum width.
fn header<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let screen = state.assistant.screen;
    let mut items: Vec<Element<'a, FrameMessage>> = vec![
        icon_element(
            assets,
            IconName::Assistant,
            f32::from(metrics::TOOLBAR_ICON),
            col(palette, ColorToken::Accent),
        ),
        text("Assistant")
            .size(px(state, TextSize::Md))
            .font(BOLD)
            .color(col(palette, ColorToken::Text))
            .into(),
        iced::widget::Space::new().width(Length::Fill).into(),
    ];
    let chat_controls = state.assistant.chat.has_connection()
        && matches!(
            screen,
            PanelScreen::Chat | PanelScreen::History | PanelScreen::Settings
        );
    if chat_controls {
        items.push(icon_button(
            state,
            assets,
            palette,
            IconName::Rename,
            "New chat",
            Some(PanelMessage::NewChat),
            false,
        ));
        items.push(icon_button(
            state,
            assets,
            palette,
            IconName::Note,
            "History",
            Some(PanelMessage::OpenHistory),
            screen == PanelScreen::History,
        ));
        items.push(icon_button(
            state,
            assets,
            palette,
            IconName::Settings,
            "Settings",
            Some(PanelMessage::OpenSettings),
            screen == PanelScreen::Settings,
        ));
    }
    items.push(icon_button(
        state,
        assets,
        palette,
        IconName::Close,
        "Close",
        Some(PanelMessage::Close),
        false,
    ));

    container(
        row(items)
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fixed(f32::from(metrics::PATH_BAR_HEIGHT)))
    .align_y(Alignment::Center)
    .padding(Padding::from([0.0, space(SpaceToken::Sm)]))
    .into()
}

/// The square, borderless size of a panel icon button.
const ICON_BUTTON: f32 = 28.0;
/// The icon size inside a panel icon button.
const ICON_SIZE: f32 = 16.0;

/// A square icon button with a tooltip naming it; `None` draws it disabled.
fn icon_button<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    icon: IconName,
    label: &'static str,
    message: Option<PanelMessage>,
    active: bool,
) -> Element<'a, FrameMessage> {
    let color = if message.is_none() {
        ColorToken::TextMuted
    } else if active {
        ColorToken::OnSelection
    } else {
        ColorToken::Text
    };
    let button = button(
        container(icon_element(assets, icon, ICON_SIZE, col(palette, color)))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fixed(ICON_BUTTON))
    .height(Length::Fixed(ICON_BUTTON))
    .padding(Padding::from(0))
    .style(theme::toolbar_button(palette, active))
    .on_press_maybe(message.map(FrameMessage::Assistant));

    iced::widget::tooltip(
        button,
        text(label).size(px(state, TextSize::Sm)),
        iced::widget::tooltip::Position::Bottom,
    )
    .gap(space(SpaceToken::Xs))
    .padding(space(SpaceToken::Xs))
    .style(theme::tooltip(palette))
    .delay(crate::frame::metrics::TOOLTIP_DELAY)
    .into()
}

fn screen_content<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    secret: Option<&'a str>,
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
            Some(setup) => setup_screen(state, setup, palette, secret),
            None => empty_state(state, assets, palette),
        },
        PanelScreen::Chat => chat_screen(state, assets, palette),
        PanelScreen::Project => project_screen(state, assets, palette),
        PanelScreen::PluginLanding => landing::landing_screen(state, assets, palette),
        PanelScreen::History => screens::history_screen(state, assets, palette),
        PanelScreen::Settings => screens::settings_screen(state, assets, palette),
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
    secret: Option<&'a str>,
) -> Element<'a, FrameMessage> {
    let mut children: Vec<Element<'a, FrameMessage>> = vec![setup_crumbs(state, setup, palette)];

    match setup.step {
        SetupStep::Provider => {
            children.push(heading(state, palette, "Choose a provider"));
            children.push(muted(
                state,
                palette,
                "Your API key stays on this computer, in the system keychain.",
            ));
            let mut list: Vec<Element<'a, FrameMessage>> = Vec::new();
            for provider in Provider::ALL {
                list.push(provider_row(state, palette, provider));
            }
            children.push(
                iced::widget::column(list)
                    .spacing(space(SpaceToken::Xs))
                    .into(),
            );
            children.push(action_button(
                state,
                palette,
                "Cancel",
                PanelMessage::SetupCancel,
                false,
            ));
        }
        SetupStep::Credentials | SetupStep::Testing => {
            if let Some(provider) = setup.provider {
                children.push(provider_card(state, palette, provider));
            }
            let fields = setup.fields();
            children.push(labelled(
                state,
                palette,
                "Name",
                field(
                    state,
                    palette,
                    "Name",
                    &setup.label,
                    false,
                    PanelMessage::SetupLabelChanged,
                ),
            ));
            if fields.show_key {
                let key_label = if setup.editing.is_some() {
                    "API key (leave empty to keep the saved key)"
                } else if fields.key_required {
                    "API key"
                } else {
                    "API key (optional)"
                };
                // Feed the real draft to the field in both states. When it is
                // hidden, iced supplies the dots itself; feeding bullets back
                // as the value would append them to every new keystroke.
                let value = secret.unwrap_or("");
                children.push(labelled(
                    state,
                    palette,
                    key_label,
                    row![
                        text_input("Paste your key", value)
                            .secure(!setup.key.visible)
                            .on_input(|text| FrameMessage::Assistant(
                                PanelMessage::SetupSecretInput(text)
                            ))
                            .on_submit(FrameMessage::Assistant(PanelMessage::SetupTestRequested))
                            .size(px(state, TextSize::Sm))
                            .padding(Padding::from([6.0, space(SpaceToken::Sm)]))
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
                    .align_y(Alignment::Center)
                    .into(),
                ));
            }
            if fields.show_base_url {
                children.push(labelled(
                    state,
                    palette,
                    "Base URL",
                    field(
                        state,
                        palette,
                        "https://…",
                        &setup.base_url,
                        false,
                        PanelMessage::SetupBaseUrlChanged,
                    ),
                ));
            }
            if let Some(help) = setup.provider.and_then(provider_help) {
                children.push(muted(state, palette, help));
            }
            if let Some(reason) = setup.validation().reason {
                children.push(danger(state, palette, reason));
            }
            if let Some(error) = &setup.error {
                children.push(danger(state, palette, error));
            }
            let connect: Element<'a, FrameMessage> = if setup.testing {
                disabled_button(state, palette, "Connecting\u{2026}")
            } else if setup.validation().test_enabled() {
                action_button(
                    state,
                    palette,
                    if setup.editing.is_some() {
                        "Save"
                    } else {
                        "Connect"
                    },
                    PanelMessage::SetupTestRequested,
                    true,
                )
            } else {
                disabled_button(state, palette, "Connect")
            };
            children.push(
                row![
                    action_button(state, palette, "Back", PanelMessage::SetupBack, false),
                    iced::widget::Space::new().width(Length::Fill),
                    connect,
                ]
                .spacing(space(SpaceToken::Xs))
                .align_y(Alignment::Center)
                .into(),
            );
        }
        SetupStep::Model | SetupStep::Saving => {
            if let Some(provider) = setup.provider {
                children.push(provider_card(state, palette, provider));
            }
            if setup.listing_supported {
                // A listing provider is saved straight after its test; this
                // only shows while that save runs.
                children.push(muted(state, palette, "Saving the connection\u{2026}"));
            } else {
                children.push(muted(
                    state,
                    palette,
                    "This server does not list its models. Type the model id to use.",
                ));
                children.push(labelled(
                    state,
                    palette,
                    "Model id",
                    field(
                        state,
                        palette,
                        "Model id",
                        &setup.model_id,
                        false,
                        PanelMessage::SetupModelIdChanged,
                    ),
                ));
            }
            if setup.session_only {
                children.push(muted(
                    state,
                    palette,
                    "No keychain found. The key will be forgotten when Morph exits.",
                ));
            }
            if let Some(error) = &setup.error {
                children.push(danger(state, palette, error));
            }
            let save: Element<'a, FrameMessage> = if setup.step == SetupStep::Saving {
                disabled_button(state, palette, "Saving\u{2026}")
            } else if setup.can_save() {
                action_button(
                    state,
                    palette,
                    "Save",
                    PanelMessage::SetupSaveRequested,
                    true,
                )
            } else {
                disabled_button(state, palette, "Save")
            };
            children.push(
                row![
                    action_button(state, palette, "Back", PanelMessage::SetupBack, false),
                    iced::widget::Space::new().width(Length::Fill),
                    save,
                ]
                .spacing(space(SpaceToken::Xs))
                .align_y(Alignment::Center)
                .into(),
            );
        }
    }

    scrollable(
        iced::widget::column(children)
            .width(Length::Fill)
            .spacing(space(SpaceToken::Md))
            // Room for the scrollbar, so row chevrons stay visible.
            .padding(Padding {
                top: 0.0,
                right: space(SpaceToken::Md),
                bottom: 0.0,
                left: 0.0,
            }),
    )
    .height(Length::Fill)
    .into()
}

/// The setup breadcrumbs: `Provider › Connect`, plus `Model` for a server
/// that cannot list models. Earlier crumbs go back.
fn setup_crumbs<'a>(
    state: &'a FrameState,
    setup: &'a SetupState,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let editing = setup.editing.is_some();
    let typed_model =
        matches!(setup.step, SetupStep::Model | SetupStep::Saving) && !setup.listing_supported;
    let current = match setup.step {
        SetupStep::Provider => 0,
        SetupStep::Credentials | SetupStep::Testing => 1,
        SetupStep::Model | SetupStep::Saving if typed_model => 2,
        SetupStep::Model | SetupStep::Saving => 1,
    };
    let mut crumbs: Vec<(&'static str, Option<PanelMessage>)> = Vec::new();
    if editing {
        crumbs.push(("Settings", Some(PanelMessage::SetupCancel)));
        crumbs.push(("Edit connection", None));
    } else {
        crumbs.push(("Provider", None));
        crumbs.push(("Connect", None));
    }
    if typed_model {
        crumbs.push(("Model", None));
    }

    let mut items: Vec<Element<'a, FrameMessage>> = Vec::new();
    for (index, (label, message)) in crumbs.into_iter().enumerate() {
        if index > 0 {
            items.push(
                text("\u{203a}")
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::TextMuted))
                    .into(),
            );
        }
        let is_current = index == current;
        let color = if is_current {
            ColorToken::Text
        } else {
            ColorToken::TextMuted
        };
        let label_text = text(label)
            .size(px(state, TextSize::Sm))
            .font(if is_current {
                BOLD
            } else {
                iced::Font::DEFAULT
            })
            .color(col(palette, color));
        // An earlier step is a link back; the provider crumb steps back from
        // Connect, the Settings crumb leaves an edit.
        let message = message.or_else(|| {
            (!editing && index < current && index + 1 == current).then_some(PanelMessage::SetupBack)
        });
        items.push(match message {
            Some(message) if !is_current => button(label_text)
                .padding(Padding::from([0.0, 2.0]))
                // Full-strength text, as before: these setup crumbs are not the path bar.
                .style(theme::crumb(palette, true))
                .on_press(FrameMessage::Assistant(message))
                .into(),
            _ => label_text.into(),
        });
    }
    row(items)
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center)
        .into()
}

/// A provider's initials badge. Morph draws no third-party logos.
fn provider_badge<'a>(
    palette: Palette,
    provider: Provider,
    size: f32,
) -> Element<'a, FrameMessage> {
    let mut fill = col(palette, ColorToken::Accent);
    fill.a = 0.18;
    container(
        text(provider_initials(provider))
            .size(size * 0.4)
            .font(BOLD)
            .color(col(palette, ColorToken::Accent)),
    )
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .center_x(Length::Fixed(size))
    .center_y(Length::Fixed(size))
    .style(move |_| container::Style {
        background: Some(Background::Color(fill)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: (size / 4.0).into(),
        },
        ..container::Style::default()
    })
    .into()
}

/// The two letters a provider badge shows.
fn provider_initials(provider: Provider) -> &'static str {
    match provider {
        Provider::OpenAi => "OA",
        Provider::Anthropic => "AN",
        Provider::Gemini => "GE",
        Provider::OpenRouter => "OR",
        Provider::Groq => "GQ",
        Provider::DeepSeek => "DS",
        Provider::Mistral => "MI",
        Provider::Xai => "XA",
        Provider::OpenCodeGo => "OC",
        Provider::Ollama => "OL",
        Provider::LmStudio => "LM",
        Provider::CustomOpenAi => "CU",
    }
}

/// The one-line description under a provider's name.
fn provider_subtitle(provider: Provider) -> &'static str {
    match provider {
        Provider::OpenCodeGo => "OpenCode Go subscription key",
        Provider::Ollama | Provider::LmStudio => "Runs on this computer",
        Provider::CustomOpenAi => "Any OpenAI-compatible server",
        _ => "Cloud API key",
    }
}

/// A hint under the credentials of providers that need one.
fn provider_help(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::OpenCodeGo => Some(
            "Requests go to opencode.ai/inference/go, which draws on the Go subscription's \
             limits rather than the workspace balance.",
        ),
        Provider::CustomOpenAi => {
            Some("Use the address that ends before /chat/completions, for example …/v1.")
        }
        _ => None,
    }
}

/// One row of the provider list.
fn provider_row<'a>(
    state: &'a FrameState,
    palette: Palette,
    provider: Provider,
) -> Element<'a, FrameMessage> {
    let mut subtitle = provider_subtitle(provider).to_owned();
    if provider.is_local() {
        subtitle.push_str(" \u{b7} local");
    }
    button(
        row![
            provider_badge(palette, provider, 32.0),
            iced::widget::column![
                text(provider.display_name())
                    .size(px(state, TextSize::Md))
                    .color(col(palette, ColorToken::Text)),
                text(subtitle)
                    .size(px(state, TextSize::Xs))
                    .color(col(palette, ColorToken::TextMuted)),
            ]
            .spacing(2.0)
            .width(Length::Fill),
            text("\u{203a}")
                .size(px(state, TextSize::Lg))
                .color(col(palette, ColorToken::TextMuted)),
        ]
        .spacing(space(SpaceToken::Sm))
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([
        space(SpaceToken::Xs),
        space(SpaceToken::Sm),
    ]))
    .style(theme::primitive_button(palette, ButtonStyle::Ghost))
    .on_press(FrameMessage::Assistant(PanelMessage::SetupChooseProvider(
        provider,
    )))
    .into()
}

/// The chosen provider above the credential fields.
fn provider_card<'a>(
    state: &'a FrameState,
    palette: Palette,
    provider: Provider,
) -> Element<'a, FrameMessage> {
    container(
        row![
            provider_badge(palette, provider, 36.0),
            iced::widget::column![
                text(provider.display_name())
                    .size(px(state, TextSize::Md))
                    .font(BOLD)
                    .color(col(palette, ColorToken::Text)),
                text(provider_subtitle(provider))
                    .size(px(state, TextSize::Xs))
                    .color(col(palette, ColorToken::TextMuted)),
            ]
            .spacing(2.0),
        ]
        .spacing(space(SpaceToken::Sm))
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(space(SpaceToken::Sm))
    .style(card_style(palette, None))
    .into()
}

/// A field with its label above it.
pub(crate) fn labelled<'a>(
    state: &'a FrameState,
    palette: Palette,
    label: &'a str,
    input: Element<'a, FrameMessage>,
) -> Element<'a, FrameMessage> {
    iced::widget::column![
        text(label)
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::TextMuted)),
        input,
    ]
    .spacing(space(SpaceToken::Xs))
    .into()
}

pub(crate) fn heading<'a>(
    state: &'a FrameState,
    palette: Palette,
    value: &'a str,
) -> Element<'a, FrameMessage> {
    text(value)
        .size(px(state, TextSize::Lg))
        .font(BOLD)
        .color(col(palette, ColorToken::Text))
        .into()
}

fn muted<'a>(state: &'a FrameState, palette: Palette, value: &'a str) -> Element<'a, FrameMessage> {
    text(value)
        .size(px(state, TextSize::Sm))
        .color(col(palette, ColorToken::TextMuted))
        .into()
}

fn danger<'a>(
    state: &'a FrameState,
    palette: Palette,
    value: &'a str,
) -> Element<'a, FrameMessage> {
    text(value)
        .size(px(state, TextSize::Sm))
        .color(col(palette, ColorToken::Danger))
        .into()
}

pub(crate) fn field<'a>(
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

/// The assistant's sparkle on an accent-washed rounded square.
pub(crate) fn hero_icon<'a>(
    assets: &'a Assets,
    palette: Palette,
    size: f32,
) -> Element<'a, FrameMessage> {
    container(icon_element(
        assets,
        IconName::Assistant,
        size * 0.5,
        col(palette, ColorToken::Accent),
    ))
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .center_x(Length::Fixed(size))
    .center_y(Length::Fixed(size))
    .style(move |_| container::Style {
        background: Some(Background::Color(kit::tint(
            col(palette, ColorToken::Accent),
            0.14,
        ))),
        border: Border {
            radius: (size * 0.3).into(),
            ..Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

/// The project header above the Chat timeline (Requirement 15.1).
fn project_screen<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let chat = chat_screen(state, assets, palette);
    match &state.assistant.project {
        Some(header) => iced::widget::column![
            container(crate::frame::assistant::project::header(
                state, palette, header
            ))
            .padding(Padding::from([
                space(SpaceToken::Xs),
                space(SpaceToken::Sm)
            ])),
            chat,
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into(),
        None => chat,
    }
}

fn chat_screen<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let chat = &state.assistant.chat;
    let mut children: Vec<Element<'a, FrameMessage>> = Vec::new();

    if chat.mode() == Mode::Plugin {
        let folder = chat
            .plugin_folder
            .clone()
            .unwrap_or_else(|| "the user plugin folder".to_owned());
        children.push(
            container(
                row![
                    icon_element(
                        assets,
                        IconName::Code,
                        14.0,
                        col(palette, ColorToken::Accent)
                    ),
                    text(format!("Plugin mode creates plugins in {folder}"))
                        .size(px(state, TextSize::Sm))
                        .color(col(palette, ColorToken::TextMuted)),
                ]
                .spacing(space(SpaceToken::Xs))
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(Padding::from([
                space(SpaceToken::Xs),
                space(SpaceToken::Md),
            ]))
            .style(card_style(palette, None))
            .into(),
        );
    }

    let mut transcript: Vec<Element<'a, FrameMessage>> = Vec::new();
    if chat.conversation.timeline.is_empty() {
        transcript.push(empty_conversation(state, assets, palette));
    }
    for (position, item) in chat.conversation.timeline.iter().enumerate() {
        transcript.push(timeline_item(state, assets, palette, position, item, chat));
    }
    if let Some(status) = &chat.status {
        transcript.push(
            text(status.clone())
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
        );
    }
    children.push(
        scrollable(
            iced::widget::column(transcript)
                .width(Length::Fill)
                .spacing(space(SpaceToken::Md))
                .padding(Padding::from([
                    space(SpaceToken::Md),
                    space(SpaceToken::Md),
                ])),
        )
        .id(iced::widget::Id::new(TRANSCRIPT_ID))
        .height(Length::Fill)
        .into(),
    );
    if chat.new_messages {
        children.push(
            container(action_button(
                state,
                palette,
                "New messages",
                PanelMessage::ScrollToBottom,
                false,
            ))
            .center_x(Length::Fill)
            .into(),
        );
    }

    iced::widget::column(children)
        .width(Length::Fill)
        .height(Length::Fill)
        .spacing(space(SpaceToken::Xs))
        .into()
}

/// The transcript widget id.
pub(crate) const TRANSCRIPT_ID: &str = "morph.assistant.transcript";

/// What an empty Conversation shows above the composer.
fn empty_conversation<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let hint = match state.assistant.chat.mode() {
        Mode::Assist => "Ask about the files in this folder or the current selection.",
        Mode::Plugin => "The assistant edits a draft plugin and asks before saving it.",
    };
    container(
        iced::widget::column![
            icon_element(
                assets,
                IconName::Assistant,
                px(state, TextSize::Xl) * 1.4,
                col(palette, ColorToken::TextMuted),
            ),
            text(hint)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted))
                .align_x(iced::alignment::Horizontal::Center),
        ]
        .spacing(space(SpaceToken::Sm))
        .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([
        space(SpaceToken::Lg) * 2.0,
        space(SpaceToken::Md),
    ]))
    .center_x(Length::Fill)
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
    assets: &'a Assets,
    palette: Palette,
    position: usize,
    item: &'a TimelineItem,
    chat: &'a ChatState,
) -> Element<'a, FrameMessage> {
    match item {
        TimelineItem::Message(message) => message_item(state, assets, palette, message),
        TimelineItem::StepSummary(summary) => {
            let expanded = chat.expanded_summaries.contains(&position);
            let chevron = if expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            };
            let mut list: Vec<Element<'a, FrameMessage>> = vec![
                button(
                    row![
                        icon_element(assets, chevron, 12.0, col(palette, ColorToken::TextMuted)),
                        text(summary.label())
                            .size(px(state, TextSize::Sm))
                            .color(col(palette, ColorToken::TextMuted)),
                    ]
                    .spacing(space(SpaceToken::Xs))
                    .align_y(Alignment::Center),
                )
                .padding(Padding::from([2.0, space(SpaceToken::Xs)]))
                .style(theme::primitive_button(palette, ButtonStyle::Ghost))
                .on_press(FrameMessage::Assistant(PanelMessage::StepSummaryToggled(
                    position,
                )))
                .into(),
            ];
            if expanded {
                for step in &summary.steps {
                    list.push(step_line(state, palette, step, chat));
                }
            }
            iced::widget::column(list)
                .spacing(space(SpaceToken::Xs))
                .into()
        }
        TimelineItem::Approval(card) => cards::timeline_card(state, assets, palette, card),
        TimelineItem::Success(card) => success_card(state, palette, card),
        TimelineItem::Error(card) => error_card(state, assets, palette, card),
        TimelineItem::Project(event) => crate::frame::assistant::project::event_row(
            state, assets, palette, position, event, chat,
        ),
        TimelineItem::Warning(text_value) => row![
            icon_element(
                assets,
                IconName::Warning,
                14.0,
                col(palette, ColorToken::Warning)
            ),
            text(text_value)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Warning)),
        ]
        .spacing(space(SpaceToken::Xs))
        .into(),
    }
}

/// A user Message as a right-aligned bubble, an assistant Message as
/// full-width Markdown under a small role label.
fn message_item<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    message: &'a Message,
) -> Element<'a, FrameMessage> {
    if message.role == MessageRole::User {
        let bubble = container(
            text(&message.text)
                .size(px(state, TextSize::Md))
                .color(col(palette, ColorToken::Text)),
        )
        .padding(Padding::from([
            space(SpaceToken::Sm),
            space(SpaceToken::Md),
        ]))
        .max_width(f32::from(state.assistant.clamped_width()) * 0.85)
        .style(bubble_style(palette));
        return container(bubble)
            .width(Length::Fill)
            .align_x(Alignment::End)
            .into();
    }

    let mut children: Vec<Element<'a, FrameMessage>> = vec![
        row![
            icon_element(
                assets,
                IconName::Assistant,
                14.0,
                col(palette, ColorToken::Accent)
            ),
            text("Assistant")
                .size(px(state, TextSize::Sm))
                .font(BOLD)
                .color(col(palette, ColorToken::TextMuted)),
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center)
        .into(),
        markdown::blocks(state, palette, &view_model::markdown::parse(&message.text)),
    ];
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
        .width(Length::Fill)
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
    assets: &'a Assets,
    palette: Palette,
    card: &'a view_model::assistant::ErrorCard,
) -> Element<'a, FrameMessage> {
    let mut children: Vec<Element<'a, FrameMessage>> = vec![
        row![
            icon_element(
                assets,
                IconName::Warning,
                14.0,
                col(palette, ColorToken::Danger)
            ),
            text(&card.title)
                .size(px(state, TextSize::Sm))
                .font(BOLD)
                .color(col(palette, ColorToken::Danger)),
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center)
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
    if !buttons.is_empty() {
        children.push(row(buttons).spacing(space(SpaceToken::Xs)).wrap().into());
    }
    card_container(children, palette, Some(ColorToken::Danger))
}

/// A transcript card: a padded column on a raised surface with a border.
fn card_container<'a>(
    children: Vec<Element<'a, FrameMessage>>,
    palette: Palette,
    accent: Option<ColorToken>,
) -> Element<'a, FrameMessage> {
    container(
        iced::widget::column(children)
            .spacing(space(SpaceToken::Xs))
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Padding::from([
        space(SpaceToken::Sm),
        space(SpaceToken::Md),
    ]))
    .style(card_style(palette, accent))
    .into()
}

/// The style of a transcript card; `accent` colours its border.
fn card_style(palette: Palette, accent: Option<ColorToken>) -> impl Fn(&Theme) -> container::Style {
    // The plain surface keeps secondary buttons, which use the alternative
    // surface, visible inside the card.
    move |_| container::Style {
        text_color: Some(col(palette, ColorToken::Text)),
        background: Some(Background::Color(col(palette, ColorToken::Surface))),
        border: Border {
            color: col(palette, accent.unwrap_or(ColorToken::Border)),
            width: 1.0,
            radius: crate::theme::corner(CARD_RADIUS).into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// The style of a user Message bubble.
fn bubble_style(palette: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        text_color: Some(col(palette, ColorToken::Text)),
        background: Some(Background::Color(col(palette, ColorToken::SurfaceAlt))),
        border: Border {
            color: col(palette, ColorToken::Border),
            width: 1.0,
            radius: crate::theme::corner(BUBBLE_RADIUS).into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// The corner radius of transcript cards.
const CARD_RADIUS: f32 = 8.0;
/// The corner radius of user bubbles and the composer card.
const BUBBLE_RADIUS: f32 = 12.0;

/// The picker surface shared by the model and effort pickers: a raised card
/// with the border and shadow of the model picker.
pub(crate) fn picker_surface(palette: Palette) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        text_color: Some(col(palette, ColorToken::Text)),
        background: Some(Background::Color(col(palette, ColorToken::Surface))),
        border: Border {
            color: col(palette, ColorToken::Border),
            width: 1.0,
            radius: crate::theme::corner(BUBBLE_RADIUS).into(),
        },
        shadow: Shadow {
            color: Color::from_rgba8(0, 0, 0, 0.35),
            offset: Vector::new(0.0, -2.0),
            blur_radius: 12.0,
        },
        snap: true,
    }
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

/// The icon of a selected context entry, by kind.
fn context_icon(item: &ContextItem) -> IconName {
    if item.is_folder {
        return IconName::Folder;
    }
    match item.kind {
        Some(view_model::attachment::AttachmentKind::Image(_)) => IconName::Image,
        Some(view_model::attachment::AttachmentKind::Pdf) => IconName::Pdf,
        Some(view_model::attachment::AttachmentKind::Audio(_)) => IconName::Audio,
        Some(view_model::attachment::AttachmentKind::Video(_)) => IconName::Video,
        Some(
            view_model::attachment::AttachmentKind::Text
            | view_model::attachment::AttachmentKind::Other,
        )
        | None => IconName::File,
    }
}

/// The composer's selection chip: the one selected entry's name, or a count.
/// It opens the list where an entry can be taken out of the selection.
/// `None` while nothing is selected.
fn selection_chip<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Option<Element<'a, FrameMessage>> {
    let items = &state.assistant.context_items;
    let first = items.first()?;
    let open = state.assistant.popover == Some(PanelPopover::Context);
    let sent = state
        .assistant
        .context_verdicts()
        .iter()
        .filter(|verdict| verdict.is_sent())
        .count();
    // The list holds a bounded number of rows; the status bar counts them all.
    let total = items
        .len()
        .max(usize::try_from(state.pane.selection.count).unwrap_or(usize::MAX));
    let (icon, label) = if items.len() == 1 && total == 1 {
        (context_icon(first), first.name.clone())
    } else {
        (IconName::Check, format!("{total} selected"))
    };
    let mut line = row![
        icon_element(assets, icon, 12.0, col(palette, ColorToken::TextMuted)),
        text(label)
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::Text))
            .wrapping(iced::widget::text::Wrapping::None),
    ]
    .spacing(space(SpaceToken::Xs))
    .align_y(Alignment::Center);
    if sent > 0 {
        line = line.push(
            text(format!("\u{b7} {sent} attached"))
                .size(px(state, TextSize::Xs))
                .color(col(palette, ColorToken::Accent))
                .wrapping(iced::widget::text::Wrapping::None),
        );
    }
    line = line.push(icon_element(
        assets,
        if open {
            IconName::ChevronUp
        } else {
            IconName::ChevronDown
        },
        12.0,
        col(palette, ColorToken::TextMuted),
    ));
    let chip = button(line)
        .padding(Padding::from([2.0, space(SpaceToken::Sm)]))
        .style(theme::toolbar_button(palette, open))
        .on_press(FrameMessage::Assistant(PanelMessage::ContextToggled));
    Some(
        iced::widget::tooltip(
            container(chip).max_width(260.0).clip(true),
            text("Selected in the view").size(px(state, TextSize::Sm)),
            iced::widget::tooltip::Position::Top,
        )
        .gap(space(SpaceToken::Xs))
        .padding(space(SpaceToken::Xs))
        .style(theme::tooltip(palette))
        .delay(crate::frame::metrics::TOOLTIP_DELAY)
        .into(),
    )
}

/// The list of selected entries: what each one does when the message is sent,
/// and a button that takes it out of the selection in the view as well.
fn context_picker<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let items = &state.assistant.context_items;
    let verdicts = state.assistant.context_verdicts();
    let mut list: Vec<Element<'a, FrameMessage>> = vec![
        container(
            text(format!("Selected in the view ({})", items.len()))
                .size(px(state, TextSize::Xs))
                .font(BOLD)
                .color(col(palette, ColorToken::TextMuted)),
        )
        .padding(Padding::from([2.0, space(SpaceToken::Sm)]))
        .into(),
    ];
    for (item, verdict) in items.iter().zip(verdicts) {
        let (status, token) = match verdict {
            view_model::attachment::Verdict::Send(_) => ("attached".to_owned(), ColorToken::Accent),
            view_model::attachment::Verdict::ByPath => {
                ("by path".to_owned(), ColorToken::TextMuted)
            }
            other => (other.reason().unwrap_or_default(), ColorToken::Warning),
        };
        let mut line = row![
            icon_element(
                assets,
                context_icon(item),
                14.0,
                col(palette, ColorToken::TextMuted)
            ),
            container(
                text(item.name.clone())
                    .size(px(state, TextSize::Sm))
                    .color(col(palette, ColorToken::Text))
                    .wrapping(iced::widget::text::Wrapping::None),
            )
            .width(Length::Fill)
            .clip(true),
            text(status)
                .size(px(state, TextSize::Xs))
                .color(col(palette, token))
                .wrapping(iced::widget::text::Wrapping::None),
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center);
        if let Some(size) = item.size.filter(|_| !item.is_folder) {
            line = line.push(
                text(kit::human_bytes(size))
                    .size(px(state, TextSize::Xs))
                    .color(col(palette, ColorToken::TextMuted))
                    .wrapping(iced::widget::text::Wrapping::None),
            );
        }
        line = line.push(kit::icon_button(
            state,
            assets,
            palette,
            IconName::Close,
            "Remove from the selection",
            Some(PanelMessage::ContextItemRemoved(item.key.clone())),
            kit::Kind::Ghost,
            false,
        ));
        list.push(
            container(line)
                .width(Length::Fill)
                .padding(Padding::from([0.0, space(SpaceToken::Sm)]))
                .into(),
        );
    }
    let card = container(
        scrollable(iced::widget::column(list).spacing(2.0).width(Length::Fill))
            .height(Length::Shrink),
    )
    .width(Length::Fill)
    .max_height(PICKER_MAX_HEIGHT)
    .padding(space(SpaceToken::Sm))
    .style(picker_surface(palette));

    container(card)
        .width(Length::Fill)
        .padding(Padding::from([0.0, space(SpaceToken::Md)]))
        .into()
}

/// The effort values supplied by the active model's catalog, or the default.
fn effort_levels(state: &FrameState) -> Vec<&str> {
    if state.assistant.efforts.is_empty() {
        vec!["default"]
    } else {
        state.assistant.efforts.iter().map(String::as_str).collect()
    }
}

/// The composer's reasoning-effort chip. It opens the effort picker.
fn effort_button<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let open = state.assistant.popover == Some(PanelPopover::Effort);
    let levels = effort_levels(state);
    let current = if levels.contains(&state.assistant.effort.as_str()) {
        state.assistant.effort.as_str()
    } else {
        levels.first().copied().unwrap_or("default")
    };
    let control = button(
        row![
            text(current.to_owned())
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Text))
                .wrapping(iced::widget::text::Wrapping::None),
            icon_element(
                assets,
                if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                },
                12.0,
                col(palette, ColorToken::TextMuted),
            ),
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
    .style(theme::toolbar_button(palette, open))
    .on_press(FrameMessage::Assistant(PanelMessage::EffortToggled));

    iced::widget::tooltip(
        container(control).max_width(100.0).clip(true),
        text("Reasoning effort").size(px(state, TextSize::Sm)),
        iced::widget::tooltip::Position::Top,
    )
    .gap(space(SpaceToken::Xs))
    .padding(space(SpaceToken::Xs))
    .style(theme::tooltip(palette))
    .delay(crate::frame::metrics::TOOLTIP_DELAY)
    .into()
}

/// A one-line hint for the effort values providers commonly spell; other
/// values show no hint.
fn effort_hint(level: &str) -> Option<&'static str> {
    match level {
        "default" => Some("Provider default"),
        "none" | "minimal" => Some("Fastest, little reasoning"),
        "low" => Some("Quick, light reasoning"),
        "medium" => Some("Balanced speed and depth"),
        "high" => Some("Deeper reasoning"),
        "xhigh" | "max" => Some("Deepest reasoning, slowest"),
        _ => None,
    }
}

/// The effort picker: the model picker's card with a title and one full-width
/// row per option, the current one checked.
fn effort_picker<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let levels = effort_levels(state);
    let current = if levels.contains(&state.assistant.effort.as_str()) {
        state.assistant.effort.as_str()
    } else {
        levels.first().copied().unwrap_or("default")
    };
    let mut list: Vec<Element<'a, FrameMessage>> = vec![
        container(
            text("Reasoning effort")
                .size(px(state, TextSize::Xs))
                .font(BOLD)
                .color(col(palette, ColorToken::TextMuted)),
        )
        .padding(Padding::from([2.0, space(SpaceToken::Sm)]))
        .into(),
    ];
    for level in levels {
        let chosen = level == current;
        let mark: Element<'a, FrameMessage> = if chosen {
            icon_element(
                assets,
                IconName::Check,
                14.0,
                col(palette, ColorToken::Accent),
            )
        } else {
            iced::widget::Space::new().width(Length::Fixed(14.0)).into()
        };
        let mut items: Vec<Element<'a, FrameMessage>> = vec![
            mark,
            text(level)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Text))
                .width(Length::Fill)
                .into(),
        ];
        if let Some(hint) = effort_hint(level) {
            items.push(
                text(hint)
                    .size(px(state, TextSize::Xs))
                    .color(col(palette, ColorToken::TextMuted))
                    .into(),
            );
        }
        list.push(
            button(
                row(items)
                    .spacing(space(SpaceToken::Xs))
                    .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
            .style(theme::toolbar_button(palette, false))
            .on_press(FrameMessage::Assistant(PanelMessage::EffortChosen(
                level.to_owned(),
            )))
            .into(),
        );
    }
    let card = container(
        scrollable(iced::widget::column(list).spacing(2.0).width(Length::Fill))
            .height(Length::Shrink),
    )
    .width(Length::Fill)
    .max_height(PICKER_MAX_HEIGHT)
    .padding(space(SpaceToken::Sm))
    .style(picker_surface(palette));

    container(card)
        .width(Length::Fill)
        .padding(Padding::from([0.0, space(SpaceToken::Md)]))
        .into()
}

/// The model picker's search field id.
pub(crate) const MODEL_SEARCH_ID: &str = "morph.assistant.model_search";

/// The composer's model button: the active model and a chevron. It opens the
/// model picker (Requirement 9.3).
fn model_button<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let open = state.assistant.popover == Some(PanelPopover::Models);
    let label = state
        .assistant
        .chat
        .active_connection()
        .map_or_else(|| "Choose a model".to_owned(), |row| row.model_id.clone());
    let button = button(
        row![
            text(label)
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Text))
                .wrapping(iced::widget::text::Wrapping::None),
            icon_element(
                assets,
                if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                },
                12.0,
                col(palette, ColorToken::TextMuted),
            ),
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
    .style(theme::toolbar_button(palette, open))
    .on_press(FrameMessage::Assistant(PanelMessage::ModelPickerToggled));

    iced::widget::tooltip(
        container(button).max_width(220.0).clip(true),
        text("Choose the model").size(px(state, TextSize::Sm)),
        iced::widget::tooltip::Position::Top,
    )
    .gap(space(SpaceToken::Xs))
    .padding(space(SpaceToken::Xs))
    .style(theme::tooltip(palette))
    .delay(crate::frame::metrics::TOOLTIP_DELAY)
    .into()
}

/// The model picker: a search field and every Connection's catalog, newest
/// choice checked, with `Add connection…` and `Manage connections` below.
fn model_picker<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let chat = &state.assistant.chat;
    let search = &state.assistant.model_search;
    let mut list: Vec<Element<'a, FrameMessage>> = Vec::new();

    for connection in &chat.connections {
        list.push(
            row![
                provider_badge(palette, connection.provider, 18.0),
                text(if connection.label == connection.provider.display_name() {
                    connection.label.clone()
                } else {
                    format!(
                        "{} \u{b7} {}",
                        connection.label,
                        connection.provider.display_name()
                    )
                })
                .size(px(state, TextSize::Xs))
                .font(BOLD)
                .color(col(palette, ColorToken::TextMuted)),
            ]
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center)
            .into(),
        );
        let active = chat.active == Some(connection.id);
        match chat.catalogs.get(&connection.id) {
            None | Some(Catalog::Loading) => {
                list.push(picker_note(
                    state,
                    palette,
                    "Loading models\u{2026}",
                    ColorToken::TextMuted,
                ));
            }
            Some(Catalog::Failed(message)) => {
                list.push(
                    row![
                        text(message)
                            .size(px(state, TextSize::Sm))
                            .color(col(palette, ColorToken::Danger))
                            .width(Length::Fill),
                        action_button(
                            state,
                            palette,
                            "Retry",
                            PanelMessage::ModelsRetry(connection.id),
                            false,
                        ),
                    ]
                    .spacing(space(SpaceToken::Xs))
                    .align_y(Alignment::Center)
                    .into(),
                );
            }
            Some(Catalog::Loaded(models)) => {
                let matches = matching_models(models, search);
                if matches.is_empty() {
                    list.push(picker_note(
                        state,
                        palette,
                        if models.is_empty() {
                            "This provider listed no models"
                        } else {
                            "No models match"
                        },
                        ColorToken::TextMuted,
                    ));
                }
                for model in matches {
                    let chosen = active && model.id == connection.model_id;
                    list.push(model_row(
                        state,
                        assets,
                        palette,
                        connection.id,
                        model,
                        chosen,
                    ));
                }
            }
        }
    }

    let search_field = text_input("Search models", search)
        .id(iced::widget::Id::new(MODEL_SEARCH_ID))
        .on_input(|text| FrameMessage::Assistant(PanelMessage::ModelSearchChanged(text)))
        .size(px(state, TextSize::Sm))
        .padding(Padding::from([6.0, space(SpaceToken::Sm)]))
        .style(theme::text_field(palette, false));

    let footer = row![
        button(
            text("Add connection\u{2026}")
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::Text)),
        )
        .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
        .style(theme::primitive_button(palette, ButtonStyle::Ghost))
        .on_press(FrameMessage::Assistant(PanelMessage::ConnectionChosen(
            None
        ))),
        iced::widget::Space::new().width(Length::Fill),
        button(
            text("Manage connections")
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::TextMuted)),
        )
        .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
        .style(theme::primitive_button(palette, ButtonStyle::Ghost))
        .on_press(FrameMessage::Assistant(PanelMessage::OpenSettings)),
    ]
    .align_y(Alignment::Center);

    let card = container(
        iced::widget::column![
            search_field,
            scrollable(
                iced::widget::column(list)
                    .spacing(2.0)
                    .padding(Padding {
                        top: 0.0,
                        right: space(SpaceToken::Sm),
                        bottom: 0.0,
                        left: 0.0,
                    })
                    .width(Length::Fill),
            )
            .height(Length::Shrink),
            container(rule::horizontal(1).style(theme::separator(palette))),
            footer,
        ]
        .spacing(space(SpaceToken::Xs)),
    )
    .width(Length::Fill)
    .max_height(PICKER_MAX_HEIGHT)
    .padding(space(SpaceToken::Sm))
    .style(move |_| container::Style {
        text_color: Some(col(palette, ColorToken::Text)),
        background: Some(Background::Color(col(palette, ColorToken::Surface))),
        border: Border {
            color: col(palette, ColorToken::Border),
            width: 1.0,
            radius: crate::theme::corner(BUBBLE_RADIUS).into(),
        },
        shadow: Shadow {
            color: Color::from_rgba8(0, 0, 0, 0.35),
            offset: Vector::new(0.0, -2.0),
            blur_radius: 12.0,
        },
        snap: true,
    });

    container(card)
        .width(Length::Fill)
        .padding(Padding::from([0.0, space(SpaceToken::Md)]))
        .into()
}

/// The model picker's greatest height; longer catalogs scroll.
const PICKER_MAX_HEIGHT: f32 = 380.0;

/// A muted or failure line inside the picker.
fn picker_note<'a>(
    state: &'a FrameState,
    palette: Palette,
    value: &'static str,
    color: ColorToken,
) -> Element<'a, FrameMessage> {
    container(
        text(value)
            .size(px(state, TextSize::Sm))
            .color(col(palette, color)),
    )
    .padding(Padding::from([2.0, space(SpaceToken::Sm)]))
    .into()
}

/// One selectable model: a check for the active one, its id, and its context
/// window when known.
fn model_row<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
    connection: ConnectionId,
    model: &'a view_model::assistant::ModelRow,
    chosen: bool,
) -> Element<'a, FrameMessage> {
    let check: Element<'a, FrameMessage> = if chosen {
        icon_element(
            assets,
            IconName::Check,
            14.0,
            col(palette, ColorToken::Accent),
        )
    } else {
        iced::widget::Space::new().width(Length::Fixed(14.0)).into()
    };
    let mut items: Vec<Element<'a, FrameMessage>> = vec![
        check,
        text(&model.id)
            .size(px(state, TextSize::Sm))
            .color(col(palette, ColorToken::Text))
            .width(Length::Fill)
            .into(),
    ];
    if let Some(window) = model.context_window {
        items.push(
            text(context_size(window))
                .size(px(state, TextSize::Xs))
                .color(col(palette, ColorToken::TextMuted))
                .into(),
        );
    }
    button(
        row(items)
            .spacing(space(SpaceToken::Xs))
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
    .style(theme::primitive_button(palette, ButtonStyle::Ghost))
    .on_press(FrameMessage::Assistant(PanelMessage::ModelChosen {
        connection,
        model: model.id.clone(),
    }))
    .into()
}

/// A context window as `128K` or `1M` tokens.
fn context_size(tokens: u64) -> String {
    if tokens >= 1_000_000 && tokens.is_multiple_of(1_000_000) {
        format!("{}M", tokens / 1_000_000)
    } else if tokens >= 1_000_000 {
        format!("{:.1}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1000 {
        format!("{}K", tokens / 1000)
    } else {
        tokens.to_string()
    }
}

/// The Assist and Plugin segments of the Mode switch.
fn mode_switch<'a>(state: &'a FrameState, palette: Palette) -> Element<'a, FrameMessage> {
    let current = state.assistant.chat.mode();
    let segment = |mode: Mode| -> Element<'a, FrameMessage> {
        let active = current == mode;
        button(text(mode.label()).size(px(state, TextSize::Sm)).color(col(
            palette,
            if active {
                ColorToken::OnSelection
            } else {
                ColorToken::TextMuted
            },
        )))
        .padding(Padding::from([2.0, space(SpaceToken::Sm)]))
        .style(theme::toolbar_button(palette, active))
        .on_press(FrameMessage::Assistant(PanelMessage::ModeChanged(mode)))
        .into()
    };
    container(row![segment(Mode::Assist), segment(Mode::Plugin)].spacing(2.0))
        .padding(2.0)
        .style(move |_| container::Style {
            background: Some(Background::Color(col(palette, ColorToken::Surface))),
            border: Border {
                color: col(palette, ColorToken::Border),
                width: 1.0,
                radius: crate::theme::corner(6.0).into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// The composer card: the context line, the editor, and a footer with the
/// Mode switch, the model dropdown and Send or Stop.
///
/// The context line sits on the card because it is exactly what the next
/// Turn sends (Requirement 9.6).
fn composer<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    palette: Palette,
) -> Element<'a, FrameMessage> {
    let line = px(state, TextSize::Md) * 1.4;
    let editor = text_editor(state.assistant.composer_editor.content())
        .id(iced::widget::Id::new(COMPOSER_ID))
        .placeholder("Ask the assistant")
        .on_action(|action| {
            FrameMessage::Assistant(PanelMessage::ComposerAction(ComposerAction(action)))
        })
        .key_binding(|press| {
            // Enter sends and Shift+Enter breaks the line (Requirements 9.9,
            // 9.10). While a Turn runs the send is refused by the reducer, so
            // the typed text stays (Requirement 9.11).
            if matches!(press.status, text_editor::Status::Focused { .. })
                && matches!(
                    press.key.as_ref(),
                    keyboard::Key::Named(keyboard::key::Named::Enter)
                )
                && !press.modifiers.shift()
            {
                return Some(text_editor::Binding::Custom(FrameMessage::Assistant(
                    PanelMessage::ComposerSubmitted,
                )));
            }
            text_editor::Binding::from_key_press(press)
        })
        .padding(Padding::from([space(SpaceToken::Xs), 0.0]))
        .size(px(state, TextSize::Md))
        .min_height(line)
        .max_height(line * 8.0)
        .style(move |_theme, _status| text_editor::Style {
            background: Background::Color(Color::TRANSPARENT),
            border: Border::default(),
            placeholder: col(palette, ColorToken::TextMuted),
            value: col(palette, ColorToken::Text),
            selection: col(palette, ColorToken::Selection),
        });

    let send: Element<'a, FrameMessage> = if state.assistant.chat.running {
        button(
            text("Stop")
                .size(px(state, TextSize::Sm))
                .color(col(palette, ColorToken::OnAccent)),
        )
        .padding(Padding::from([4.0, space(SpaceToken::Sm)]))
        .style(theme::primitive_button(palette, ButtonStyle::Primary))
        .on_press(FrameMessage::Assistant(PanelMessage::StopPressed))
        .into()
    } else {
        let enabled = state.assistant.can_send();
        let send = button(
            container(icon_element(
                assets,
                IconName::Up,
                ICON_SIZE,
                col(
                    palette,
                    if enabled {
                        ColorToken::OnAccent
                    } else {
                        ColorToken::TextMuted
                    },
                ),
            ))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        )
        .width(Length::Fixed(ICON_BUTTON))
        .height(Length::Fixed(ICON_BUTTON))
        .padding(Padding::from(0))
        .style(round_button(palette))
        .on_press_maybe(enabled.then_some(FrameMessage::Assistant(PanelMessage::SendPressed)));
        iced::widget::tooltip(
            send,
            text("Send (Enter)").size(px(state, TextSize::Sm)),
            iced::widget::tooltip::Position::Top,
        )
        .gap(space(SpaceToken::Xs))
        .padding(space(SpaceToken::Xs))
        .style(theme::tooltip(palette))
        .delay(crate::frame::metrics::TOOLTIP_DELAY)
        .into()
    };

    let full_path = state
        .pane
        .location
        .as_ref()
        .map(|location| format!("/{}", location.path.segments.join("/")))
        .unwrap_or_else(|| "/".to_owned());
    let mut context_line = row![
        icon_element(
            assets,
            IconName::Folder,
            12.0,
            col(palette, ColorToken::TextMuted)
        ),
        text(context_label(state))
            .size(px(state, TextSize::Xs))
            .color(col(palette, ColorToken::TextMuted)),
    ]
    .spacing(space(SpaceToken::Xs))
    .align_y(Alignment::Center);
    if let Some(chip) = selection_chip(state, assets, palette) {
        context_line = context_line.push(
            text("\u{b7}")
                .size(px(state, TextSize::Xs))
                .color(col(palette, ColorToken::TextMuted)),
        );
        context_line = context_line.push(chip);
    }
    let context = iced::widget::tooltip(
        context_line,
        text(full_path).size(px(state, TextSize::Sm)),
        iced::widget::tooltip::Position::Top,
    )
    .gap(space(SpaceToken::Xs))
    .padding(space(SpaceToken::Xs))
    .style(theme::tooltip(palette))
    .delay(crate::frame::metrics::TOOLTIP_DELAY);

    let footer = row![
        row![
            mode_switch(state, palette),
            model_button(state, assets, palette),
            effort_button(state, assets, palette)
        ]
        .spacing(space(SpaceToken::Xs))
        .align_y(Alignment::Center)
        .width(Length::Fill),
        send,
    ]
    .spacing(space(SpaceToken::Xs))
    .align_y(Alignment::Center);

    let focused = state.assistant.focus == PanelFocus::Composer;
    let card = container(
        iced::widget::column![context, editor, footer]
            .spacing(space(SpaceToken::Xs))
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(Padding::from([
        space(SpaceToken::Sm),
        space(SpaceToken::Md),
    ]))
    .style(move |_| container::Style {
        text_color: Some(col(palette, ColorToken::Text)),
        background: Some(Background::Color(col(palette, ColorToken::Background))),
        border: Border {
            color: col(
                palette,
                if focused {
                    ColorToken::Accent
                } else {
                    ColorToken::Border
                },
            ),
            width: 1.0,
            radius: crate::theme::corner(BUBBLE_RADIUS).into(),
        },
        shadow: Shadow::default(),
        snap: true,
    });

    container(card)
        .width(Length::Fill)
        .padding(Padding {
            top: space(SpaceToken::Xs),
            right: space(SpaceToken::Md),
            bottom: space(SpaceToken::Md),
            left: space(SpaceToken::Md),
        })
        .into()
}

/// The round accent style of the Send button.
fn round_button(palette: Palette) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let fill = match status {
            button::Status::Disabled => ColorToken::SurfaceAlt,
            button::Status::Active | button::Status::Hovered | button::Status::Pressed => {
                ColorToken::Accent
            }
        };
        button::Style {
            background: Some(Background::Color(col(palette, fill))),
            text_color: col(palette, ColorToken::OnAccent),
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: (ICON_BUTTON / 2.0).into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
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

/// How far the panel's edge shadow reaches left of the panel.
const PANEL_SHADOW_REACH: f32 = 16.0;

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
    panel_focused: bool,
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

    /// The cursor the view sees: none while the pointer is over the panel, so
    /// rows under an overlay panel show no hover state.
    fn view_cursor(&self, children: &[Layout<'_>], cursor: mouse::Cursor) -> mouse::Cursor {
        let over_panel = self.panel.is_some()
            && children
                .last()
                .is_some_and(|panel| cursor.is_over(panel.bounds()));
        if over_panel {
            mouse::Cursor::Unavailable
        } else {
            cursor
        }
    }

    /// Moves the keyboard out of the panel after a press outside it.
    ///
    /// The press reaches the panel with no cursor, so a focused composer or
    /// setup field loses its Iced focus and an open dropdown closes, even when
    /// another widget captured the press.
    #[expect(
        clippy::too_many_arguments,
        reason = "forwards the arguments of Widget::update"
    )]
    fn leave_panel(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        children: &[Layout<'_>],
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let index = self.child_count() - 1;
        let Some(panel) = self.panel.as_mut() else {
            return;
        };
        if self.panel_focused {
            shell.publish((self.map)(FrameMessage::Assistant(
                PanelMessage::PointerPressed { inside: false },
            )));
        }
        panel.as_widget_mut().update(
            &mut tree.children[index],
            event,
            children[index],
            mouse::Cursor::Unavailable,
            renderer,
            clipboard,
            shell,
            viewport,
        );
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
        let bounds = layout.bounds();
        let children = layout.children().collect::<Vec<_>>();
        let panel_bounds = self
            .panel
            .as_ref()
            .and_then(|_| children.last().map(|child| child.bounds()));
        let pressed = matches!(
            event,
            iced::Event::Mouse(mouse::Event::ButtonPressed(_))
                | iced::Event::Touch(iced::touch::Event::FingerPressed { .. })
        );
        let over_panel = panel_bounds
            .and_then(|panel| cursor.position_in(panel))
            .is_some();

        if shell.is_event_captured() {
            // A press the toolbar or path bar captured, such as a click into
            // the filter field, still takes the keyboard away from the panel.
            if pressed && !over_panel {
                self.leave_panel(tree, event, &children, renderer, clipboard, shell, viewport);
            }
            return;
        }

        // The divider is dragged here, because only the body widget sees the
        // pointer wherever it moves, including over the view area.
        if let Some(panel_bounds) = panel_bounds
            && let iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event
            && let Some(position) = cursor.position()
            && position.x >= panel_bounds.x
            && position.x <= panel_bounds.x + f32::from(metrics::DIVIDER_HIT)
            && position.y >= panel_bounds.y
            && position.y <= panel_bounds.y + panel_bounds.height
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
                    // The panel is right-aligned, so its width is the distance
                    // from the pointer to the body's right edge.
                    let width = (bounds.x + bounds.width - position.x)
                        .round()
                        .clamp(0.0, f32::from(u16::MAX)) as u16;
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

        // A press decides which side owns the keyboard until the next press.
        if pressed && over_panel {
            shell.publish((self.map)(FrameMessage::Assistant(
                PanelMessage::PointerPressed { inside: true },
            )));
        }

        // While the panel owns the keyboard, keys never reach the view: Enter
        // in the composer must not open the view's focused entry.
        let keyboard = matches!(event, iced::Event::Keyboard(_));
        let pointer_on_panel = over_panel
            && matches!(
                event,
                iced::Event::Mouse(
                    mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. }
                ) | iced::Event::Touch(_)
            );
        let to_view = if keyboard {
            !self.panel_focused
        } else {
            !pointer_on_panel
        };

        if to_view {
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

        let mut index = 1;
        if let Some(notifications) = self.notifications.as_mut() {
            if to_view && !shell.is_event_captured() {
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
        if pressed && !over_panel {
            self.leave_panel(tree, event, &children, renderer, clipboard, shell, viewport);
            return;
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
        use iced::advanced::Renderer as _;

        // Iced draws every quad of a layer before its text, so without layers
        // the view's text would show through the panel's background. Each
        // child gets its own layer, clipped to its bounds, in paint order.
        let children = layout.children().collect::<Vec<_>>();
        let view_cursor = self.view_cursor(&children, cursor);
        let view_bounds = children[0].bounds();
        renderer.with_layer(view_bounds, |renderer| {
            self.view.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                children[0],
                view_cursor,
                &view_bounds.intersection(viewport).unwrap_or(view_bounds),
            );
        });

        let mut index = 1;
        if let Some(notifications) = &self.notifications {
            let bounds = children[index].bounds();
            renderer.with_layer(bounds, |renderer| {
                notifications.as_widget().draw(
                    &tree.children[index],
                    renderer,
                    theme,
                    style,
                    children[index],
                    cursor,
                    viewport,
                );
            });
            index += 1;
        }
        if let Some(panel) = &self.panel {
            let bounds = children[index].bounds();
            // The layer reaches left of the panel so its edge shadow shows.
            let layer = Rectangle {
                x: bounds.x - PANEL_SHADOW_REACH,
                width: bounds.width + PANEL_SHADOW_REACH,
                ..bounds
            };
            renderer.with_layer(layer, |renderer| {
                panel.as_widget().draw(
                    &tree.children[index],
                    renderer,
                    theme,
                    style,
                    children[index],
                    cursor,
                    viewport,
                );
            });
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
        if self.dragging {
            return mouse::Interaction::ResizingHorizontally;
        }
        let children = layout.children().collect::<Vec<_>>();
        let mut interaction = self.view.as_widget().mouse_interaction(
            &tree.children[0],
            children[0],
            self.view_cursor(&children, cursor),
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

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        // Menus and tooltips of the view and the panel, such as the model
        // dropdown, draw through here.
        let elements = std::iter::once(&mut self.view)
            .chain(self.notifications.as_mut())
            .chain(self.panel.as_mut());
        let overlays: Vec<_> = elements
            .zip(tree.children.iter_mut())
            .zip(layout.children())
            .filter_map(|((element, state), layout)| {
                element
                    .as_widget_mut()
                    .overlay(state, layout, renderer, viewport, translation)
            })
            .collect();
        (!overlays.is_empty()).then(|| overlay::Group::with_children(overlays).overlay())
    }
}

/// An Approval_Card: its typed rows, its decision buttons and its outcomes.
#[allow(dead_code)] // Superseded by cards.rs/screens.rs after the merge.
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
    let accent = card.decision.is_none().then_some(ColorToken::Accent);
    card_container(children, palette, accent)
}

/// The button label of one decision.
#[allow(dead_code)] // Superseded by cards.rs/screens.rs after the merge.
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
    card_container(children, palette, Some(ColorToken::Success))
}

/// The History screen: saved Conversations newest first and the confirmations.
#[allow(dead_code)] // Superseded by cards.rs/screens.rs after the merge.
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
#[allow(dead_code)] // Superseded by cards.rs/screens.rs after the merge.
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

#[allow(dead_code)] // Superseded by cards.rs/screens.rs after the merge.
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
