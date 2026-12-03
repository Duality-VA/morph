//! The Iced application: one window holding the frame and the view area.
//!
//! The application is a thin adapter. Every decision is taken by the pure
//! `Update_Function`; this module turns the Commands it returns into Iced
//! `Task`s that run on the Async_Runtime, and turns the window events Iced
//! reports into `Msg`s.
//!
//! # Why there is a second message type
//!
//! Iced's widgets clone the message they carry, so the application's message
//! type must be `Clone`. A `Msg` cannot be: `Msg::Response` holds a
//! `plugin_host::Response` and a `Reply` will hold the `plugin_host::Runtime`,
//! and neither is `Clone`. The Iced message here therefore carries only the
//! cloneable messages directly, while a Command's resulting `Msg` values wait
//! in a queue that `Message::Pump` drains into the `Update_Function`.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use iced::{Element, Font, Subscription, Task};
use view_host::frame::message::WindowAction;
use view_host::template::{EntryStore, RenderCtx, TemplateMessage, TemplateState};
use view_host::view_area::ViewAreaMessage;
use view_host::view_area::model::ListingPhase;
use view_host::{Assets, FrameMessage, INTER_BOLD, INTER_REGULAR};
use view_model::format::FixedOffset;
use view_model::palette::ThemeMode;
use view_model::selection::Selection;

use crate::command::{self, Command, RunnerCtx};
use crate::config::{ConfigDir, Startup};
use crate::engine;
use crate::message::{Lifecycle, Msg};
use crate::state::AppState;

/// How often the tick subscription wakes the shell, so timeouts and timed
/// notices advance (Requirement 2.5).
const TICK: Duration = Duration::from_millis(500);

/// The long-lived values the Shell owns outside `AppState`.
///
/// The Async_Runtime is here, not in `AppState`, so the pure `Update_Function`
/// cannot reach it and so `AppState` holds no OS handle (Requirements 2.9,
/// 2.10). It is shared with the boot closure through an `Arc`.
pub struct Shell {
    /// The Async_Runtime every Command runs on.
    ///
    /// Held only to keep it alive for the window's whole life and to shut it
    /// down with a timeout after the loop ends (Requirement 3.3); the Commands
    /// reach it through the `Handle` in `runner`.
    runtime: std::sync::Mutex<Option<tokio::runtime::Runtime>>,
    /// The engine and runtime handle each Command is given.
    runner: RunnerCtx,
    /// The per-user directories (Requirement 23.11).
    config_dir: ConfigDir,
    /// The Plugin_Directories the state starts with.
    plugin_dirs: Vec<PathBuf>,
    /// The fonts, palette and icons the frame draws with.
    assets: Assets,
}

impl Shell {
    /// Resolves the directories, opens the engine and starts the runtime.
    ///
    /// # Errors
    ///
    /// Fails when the Config_Directory cannot be resolved, when the embedded
    /// assets cannot be parsed, or when the Async_Runtime cannot be built.
    pub fn new(startup: &Startup) -> anyhow::Result<Self> {
        let config_dir = ConfigDir::resolve(startup)?;
        let assets = Assets::load().context("loading the embedded assets")?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("morph-worker")
            .build()
            .context("starting the async runtime")?;
        let provider: Arc<dyn ai_host::ProviderClient> = match ai_host::ProviderAdapter::new() {
            // Every provider request and failure goes to
            // `<data_dir>/assistant.log` for debugging; keys are redacted.
            Ok(adapter) => {
                Arc::new(adapter.with_debug_log(ai_host::DebugLog::new(&config_dir.data_dir)))
            }
            Err(_) => crate::assistant::commands::unavailable_provider(),
        };
        let runner = RunnerCtx::new(engine::local_vfs(), runtime.handle().clone())
            .with_assistant_provider(provider);
        Ok(Self {
            runtime: Mutex::new(Some(runtime)),
            runner,
            config_dir,
            plugin_dirs: startup.plugin_dirs.clone(),
            assets,
        })
    }

    /// Takes the Async_Runtime out, so the caller can shut it down with a
    /// timeout after the window loop returns (Requirement 3.3).
    pub fn take_runtime(&self) -> Option<tokio::runtime::Runtime> {
        self.runtime
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

/// The Iced message: the cloneable half of `Msg` plus the Command queue.
#[derive(Clone)]
enum Message {
    /// A message from the frame.
    Frame(FrameMessage),
    /// A message from the active template.
    Template(TemplateMessage),
    /// A message from the view area.
    ViewArea(ViewAreaMessage),
    /// One update tick, carrying the clock so `update` reads none.
    Tick(Instant),
    /// A window event Iced reported; only focus is acted on.
    Window(iced::window::Event),
    /// The window asked to close.
    CloseRequested,
    /// A Command produced at least one `Msg`; drain the queue.
    Pump,
}

/// The Iced state: the shell's `AppState` plus the values it must own.
pub struct App {
    state: AppState,
    shell: Arc<Shell>,
    /// `Msg` values a Command produced, waiting for `Message::Pump`.
    pending: Arc<Mutex<VecDeque<Msg>>>,
}

impl App {
    /// Builds the state with the frame showing the loading state.
    fn new(shell: Arc<Shell>) -> Self {
        let mut state = AppState::new(shell.plugin_dirs.clone(), shell.config_dir.clone());
        state.frame.font_families = crate::fonts::families();
        state
            .view_area
            .set_listing(ListingPhase::Pending { since: state.now });
        Self {
            state,
            shell,
            pending: Arc::new(Mutex::new(VecDeque::new())),
        }
    }

    /// Applies one Iced message and returns the work it asked for.
    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::CloseRequested => self.close_requested(),
            Message::Pump => Task::batch(self.drain().into_iter().map(|msg| self.deliver(msg))),
            Message::Frame(FrameMessage::Window(action)) => self.window_action(action),
            Message::Frame(message) => self.deliver(Msg::Frame(message)),
            Message::Template(message) => self.deliver(Msg::Template(message)),
            Message::ViewArea(message) => self.deliver(Msg::ViewArea(message)),
            Message::Tick(now) => self.deliver(Msg::Lifecycle(Lifecycle::Tick(now))),
            // Only focus matters to the Shell: it re-reads the Places
            // (Requirement 6.2).
            Message::Window(iced::window::Event::Focused) => {
                self.deliver(Msg::Lifecycle(Lifecycle::Focused))
            }
            // A resize is the only moment the maximised state can change, so ask
            // then rather than polling.
            Message::Window(iced::window::Event::Resized(_)) => iced::window::oldest()
                .and_then(iced::window::is_maximized)
                .map(|maximized| Message::Frame(FrameMessage::WindowMaximized(maximized))),
            Message::Window(_) => Task::none(),
        }
    }

    /// Performs a title-bar request. The window has no native caption, so the
    /// shell moves, minimises, maximises and closes it.
    fn window_action(&mut self, action: WindowAction) -> Task<Message> {
        match action {
            WindowAction::Drag => iced::window::oldest().and_then(iced::window::drag),
            WindowAction::Minimize => {
                iced::window::oldest().and_then(|id| iced::window::minimize(id, true))
            }
            WindowAction::ToggleMaximize => {
                iced::window::oldest().and_then(iced::window::toggle_maximize)
            }
            // The normal close path, so teardown still runs.
            WindowAction::Close => self.close_requested(),
        }
    }

    /// Runs one `Msg` through the `Update_Function` and starts its Commands.
    fn deliver(&mut self, message: Msg) -> Task<Message> {
        let commands = crate::update::update(&mut self.state, message);
        Task::batch(
            commands
                .into_iter()
                .map(|command| command_task(self.shell.runner.clone(), &self.pending, command)),
        )
    }

    /// Runs bounded teardown and then leaves the window loop
    /// (Requirements 3.1 to 3.8).
    ///
    /// The plugin wait runs on its own thread and the operation wait on this
    /// one, both from the window close, so neither delays the other. The
    /// Async_Runtime shutdown happens in `run` once the loop has returned.
    fn close_requested(&mut self) -> Task<Message> {
        if self.state.phase == crate::state::Phase::TearingDown {
            return Task::none();
        }

        let commands =
            crate::update::update(&mut self.state, Msg::Lifecycle(Lifecycle::CloseRequested));
        let (sink, _receiver) = tokio::sync::mpsc::unbounded_channel();
        for command in commands {
            command::run(command, self.shell.runner.clone(), sink.clone());
        }

        let _report = crate::update::teardown::run(
            &mut self.state,
            &self.shell.runner.operation_done,
            crate::update::teardown::Budget::default(),
        );
        iced::exit()
    }

    /// Takes every `Msg` a Command has produced since the last drain.
    fn drain(&self) -> Vec<Msg> {
        let mut queue = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        queue.drain(..).collect()
    }

    /// Draws the window: the frame around the view area.
    fn view(&self) -> Element<'_, Message> {
        let map: &'static dyn Fn(ViewAreaMessage) -> Message = &view_area_message;
        let context = RenderCtx {
            assets: &self.shell.assets,
            palette: self.palette(),
            density: self.state.frame.settings.density,
            scale: self.state.frame.settings.font_scale,
            zone: FixedOffset::UTC,
            focus: self.state.frame.focus,
            captures_input: self.state.frame.captures_input(),
            now_ms: crate::command::now_millis(),
            scraping: self.state.frame.scrape.is_some(),
            thumbs: &self.state,
            roles: &self.state,
        };
        let slot = template_slot(
            &self.state.store,
            self.state.template.as_ref(),
            &self.state.selection,
            context,
        );
        let area = self.state.view_area.view_with_lookups(
            &self.state.frame,
            &self.shell.assets,
            map,
            Some(&slot),
            &self.state,
            &self.state,
        );
        let secret = self
            .state
            .assistant
            .secret
            .as_ref()
            .map(|draft| draft.expose());
        view_host::view_with_secret(
            &self.state.frame,
            &self.shell.assets,
            area,
            Message::Frame,
            secret,
        )
    }

    /// The palette of the current theme and platform mode.
    fn palette(&self) -> view_model::palette::Palette {
        let mode = self
            .state
            .frame
            .settings
            .theme
            .resolve(self.state.frame.system_mode);
        match mode {
            ThemeMode::Light => self.shell.assets.light,
            ThemeMode::Dark => self.shell.assets.dark,
        }
    }

    /// The application style: the theme's own background.
    ///
    /// The window is opaque, so this is only what shows for a moment before
    /// the first frame is drawn.
    fn style(&self, theme: &iced::Theme) -> iced::theme::Style {
        iced::theme::Style {
            background_color: theme.palette().background,
            text_color: theme.palette().text,
        }
    }
    /// The window title: the open tab's folder, then the app, as the
    /// taskbar shows it.
    fn title(&self) -> String {
        let frame = &self.state.frame;
        match frame.tabs.get(frame.active_tab) {
            Some(tab) => format!("{tab} - Morph"),
            None => "Morph".to_owned(),
        }
    }

    /// The window theme, from the display settings and the platform mode.
    fn theme(&self) -> iced::Theme {
        let mode = self
            .state
            .frame
            .settings
            .theme
            .resolve(self.state.frame.system_mode);
        let palette = match mode {
            ThemeMode::Light => self.shell.assets.light,
            ThemeMode::Dark => self.shell.assets.dark,
        };
        view_host::theme::iced_theme(&palette, mode)
    }

    /// Keys (including Ctrl+L for the path bar), the view area's events, the
    /// tick, the window events and the close request.
    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            view_host::subscription(&self.state.frame).map(Message::Frame),
            self.state.view_area.subscription().map(Message::ViewArea),
            iced::time::every(TICK).map(Message::Tick),
            iced::window::events().map(|(_id, event)| Message::Window(event)),
            iced::window::close_requests().map(|_| Message::CloseRequested),
        ])
    }
}

/// Maps a view-area message into the Iced message.
fn view_area_message(message: ViewAreaMessage) -> Message {
    Message::ViewArea(message)
}

/// Maps a template message into the Iced message.
fn template_message(message: TemplateMessage) -> Message {
    Message::Template(message)
}

/// The template slot's message mapping, alive for the element's lifetime.
static TEMPLATE_MESSAGE: fn(TemplateMessage) -> Message = template_message;

/// The slot that draws a Template_Node from the Shell's single
/// `Option<TemplateState>`.
fn template_slot<'a>(
    store: &'a EntryStore,
    state: Option<&'a TemplateState>,
    selection: &'a Selection,
    context: RenderCtx<'a>,
) -> impl Fn(&'a view_model::node::ViewNode) -> Element<'a, Message> {
    move |node| match (view_host::template::config_from(node), state) {
        (Some(config), Some(state)) => {
            view_host::template::render(store, state, selection, config, context, &TEMPLATE_MESSAGE)
        }
        _ => iced::widget::text("No template state").into(),
    }
}
/// Turns one Command into the `Task` that performs it.
///
/// Frame effects are Iced widget tasks. Every other Command is spawned on the
/// Async_Runtime by the runner; each `Msg` it sends is queued and wakes the
/// application with `Message::Pump`, in the order the runner produced it.
fn command_task(
    runner: RunnerCtx,
    pending: &Arc<Mutex<VecDeque<Msg>>>,
    command: Command,
) -> Task<Message> {
    match command {
        Command::RunFrameEffects(effects) => view_host::run_effects(effects).map(Message::Frame),
        Command::RunRestore(ops) => view_host::view_area::restore_task(ops).map(Message::ViewArea),
        command => {
            let (sink, receiver) = tokio::sync::mpsc::unbounded_channel();
            command::run(command, runner, sink);
            let pending = Arc::clone(pending);
            Task::stream(iced::futures::stream::unfold(
                receiver,
                move |mut receiver| {
                    let pending = Arc::clone(&pending);
                    async move {
                        receiver.recv().await.map(|message| {
                            pending
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .push_back(message);
                            (Message::Pump, receiver)
                        })
                    }
                },
            ))
        }
    }
}

/// Runs Morph: resolves the directories, then opens the window.
///
/// # Errors
///
/// Fails when the startup values cannot be resolved or Iced cannot run.
pub fn run(startup: Startup) -> anyhow::Result<()> {
    let shell = Arc::new(Shell::new(&startup)?);
    let bootstrap = Arc::clone(&shell);
    // Apply the saved family before the first frame, so the window does not
    // flash the fallback. The async settings load still runs as usual.
    let font = std::fs::read_to_string(&shell.config_dir.settings_file)
        .ok()
        .and_then(|text| crate::settings::parse(&text).ok())
        .map(|settings| settings.sanitised().font_family)
        .unwrap_or_else(|| crate::fonts::DEFAULT.to_owned());
    crate::fonts::apply(&font);

    let outcome = iced::application(
        move || {
            let mut app = App::new(Arc::clone(&bootstrap));
            let boot = crate::update::startup(&mut app.state);
            let tasks = Task::batch(
                boot.into_iter()
                    .map(|command| command_task(app.shell.runner.clone(), &app.pending, command)),
            );
            (
                app,
                Task::batch([view_host::system_theme().map(Message::Frame), tasks]),
            )
        },
        App::update,
        App::view,
    )
    .title(App::title)
    .theme(App::theme)
    .style(App::style)
    .subscription(App::subscription)
    .font(INTER_REGULAR)
    .font(INTER_BOLD)
    .default_font(Font::DEFAULT)
    .window(iced::window::Settings {
        size: view_host::frame::metrics::DEFAULT_WINDOW.into(),
        min_size: Some(view_host::frame::metrics::MIN_WINDOW.into()),
        // Morph draws its own title bar; see iew_host::frame::ui.
        decorations: false,
        // Opaque on purpose. A transparent surface let the desktop show
        // through the whole window once it was maximised, so the rounded
        // corners come from Windows instead (`window_platform_specific`).
        transparent: false,
        platform_specific: window_platform_specific(square_corners(
            &shell.config_dir.settings_file,
        )),
        ..Default::default()
    })
    .exit_on_close_request(false)
    .run()
    .map_err(|error| anyhow::anyhow!("the window loop failed: {error}"));

    // The Async_Runtime shuts down with its own budget once the plugin and
    // operation waits have ended (Requirement 3.3, PD-1), whether the window
    // loop ended cleanly or reported a failure.
    if let Some(runtime) = shell.take_runtime() {
        runtime.shutdown_timeout(crate::update::teardown::Budget::default().runtime);
    }
    outcome
}

/// Whether the stored settings ask for square corners.
///
/// The window's corners are fixed when it opens, before the settings are
/// loaded the usual way, so the file is read here once. Any problem with it
/// means the default, rounded; the normal load still reports it.
fn square_corners(path: &std::path::Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| crate::settings::parse(&text).ok())
        .is_some_and(|settings| settings.square_corners)
}

/// Windows 11 rounds the corners of an undecorated window when asked, and
/// squares them again when it is maximised; square corners ask it not to
/// round at all. Other platforms keep the default.
#[cfg_attr(not(windows), allow(unused_variables))]
fn window_platform_specific(square: bool) -> iced::window::settings::PlatformSpecific {
    #[cfg(windows)]
    {
        use iced::window::settings::platform::CornerPreference;
        iced::window::settings::PlatformSpecific {
            corner_preference: if square {
                CornerPreference::DoNotRound
            } else {
                CornerPreference::Round
            },
            ..Default::default()
        }
    }
    #[cfg(not(windows))]
    {
        Default::default()
    }
}
