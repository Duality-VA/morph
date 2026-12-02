//! The release-only Performance_Check for the shipped `default-explorer` view
//! (Requirement 26).
//!
//! Run it with the scoped release command, never with a bare `--ignored`:
//!
//! ```text
//! cargo test --release -p morph --test shipped_performance -- --ignored
//! ```
//!
//! The budgets are the `docs/specs/view.md` 8.1 targets and are never changed
//! here: the first content after the first listing page of a 10,000-entry
//! folder costs at most 100 ms, and one scroll frame of the 10,000-entry
//! `default-explorer.details` table costs at most 16 ms.
//!
//! - The first check drives the app e2e driver (`crates/app/tests/e2e`). The
//!   Large_Fixture is generated in memory with `FakePlatform::builder().files`,
//!   so no entry exists on disk. The clock starts when the driver feeds back
//!   the Large_Fixture's first `Reply::Listed`, so the listing latency is not
//!   part of the measurement.
//! - The scroll check renders the shipped plugin through the `plugin-host`
//!   Runtime, derives the template configuration with the public
//!   `view_host::template::config_from`, and draws one headless frame per
//!   scroll offset, the procedure of
//!   `crates/view-host/tests/template_performance.rs`.
//!
//! Each measured value is printed with its unit, its budget, the build profile
//! and the platform. A value over budget fails the test with both numbers
//! printed; the budget is not adjusted.

use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{
    DirectoryPage, Entry, EntryId, EntryKind, ProviderId, RootKind, Timestamp, VfsPath,
};
use engine_fs_local::testing::FakePlatform;
use iced::advanced::renderer::Headless;
use iced::mouse;
use iced_test::futures::futures::executor::block_on;
use iced_test::renderer::Renderer;
use iced_test::runtime::user_interface;
use morph::command::{self, Command, RunnerCtx};
use morph::message::{Msg, Reply};
use morph::state::AppState;
use plugin_host::{LocationEvent, Runtime, RuntimeConfig, ViewNode};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use view_host::Assets;
use view_host::frame::state::FocusRegion;
use view_host::template::{
    FixtureStore, RenderCtx, TemplateMessage, TemplateMetrics, TemplateState, ViewportReport,
};
use view_model::format::FixedOffset;
use view_model::selection::Selection;
use view_model::tokens::{Density, FontScale};

use support::driver::HeadlessDriver;

/// The e2e support module, shared with the `e2e` target through `#[path]`. It
/// stays at the crate root so the module's own `crate::support` paths resolve.
#[allow(dead_code, reason = "the e2e support module is shared")]
#[path = "e2e/support/mod.rs"]
mod support;

/// The first-content budget of `docs/specs/view.md` 8.1.
const FIRST_CONTENT_BUDGET: Duration = Duration::from_millis(100);
/// The scroll-frame budget of `docs/specs/view.md` 8.1.
const SCROLL_FRAME_BUDGET: Duration = Duration::from_millis(16);
/// The Large_Fixture size of Requirement 26.1.
const LARGE_FIXTURE_ENTRIES: usize = 10_000;
/// How long one Command may take before the check fails.
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the app may be silent before its startup is treated as settled.
const IDLE_SETTLE: Duration = Duration::from_millis(500);
/// The shipped view the Large_Fixture is opened with (Requirement 26.2).
const DETAILS: &str = "default-explorer.details";

/// The repository `plugins/` directory, the path a third party takes.
fn repo_plugins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins")
}

/// A Fake_Provider holding the 10,000-entry Large_Fixture in memory.
fn large_fixture() -> FakePlatform {
    let names = (0..LARGE_FIXTURE_ENTRIES).map(|index| (format!("file{index:05}.dat"), false));
    FakePlatform::builder()
        .dir("home")
        .files("home/large", names)
        .add_root("home", None, RootKind::Home)
        .build()
}

/// The 10,000-entry store the scroll check draws.
fn details_store() -> view_host::template::EntryStore {
    FixtureStore::store(
        (0..LARGE_FIXTURE_ENTRIES)
            .map(|index| {
                let mut entry =
                    FixtureStore::file(&index.to_string(), &format!("file{index:05}.dat"));
                entry.size = Some(index as u64);
                entry
            })
            .collect(),
    )
}

/// Whether the Shell has shown its first content (Requirement 26.3).
fn content_ready(state: &AppState) -> bool {
    state
        .active_view
        .as_ref()
        .map(plugin_host::ViewAddress::as_str)
        == Some(DETAILS)
        && state
            .template
            .as_ref()
            .is_some_and(|template| !template.display().entry_ids.is_empty())
}

/// Prints a measured value against its budget and fails when it is over.
///
/// The budget passed in is the `docs/specs/view.md` 8.1 target; this function
/// never changes it.
fn report(name: &str, value: Duration, unit: &str, budget: Duration) {
    let measured = value.as_secs_f64() * 1_000.0;
    let limit = budget.as_secs_f64() * 1_000.0;
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    eprintln!(
        "{name}: {measured:.3} {unit} (budget {limit:.3} {unit}, profile: {profile}, os: {})",
        std::env::consts::OS
    );
    assert!(
        value <= budget,
        "{name} measured {measured:.3} {unit}, over the {limit:.3} {unit} budget \
         (profile: {profile}, os: {})",
        std::env::consts::OS
    );
}

/// The app's message loop, driven by this target.
///
/// `HeadlessDriver`'s own `next_message` / `receive` pair is private and A-39
/// allows no new accessor, so the Performance_Check runs the same
/// `morph::update::update` / `morph::command::run` pair over the driver's
/// `AppState` and `RunnerCtx`. It therefore must own the plugin `Responses`
/// pump from the first `startup` message, which is why it never calls
/// `HeadlessDriver::boot`.
struct Pump {
    runner: RunnerCtx,
    handle: tokio::runtime::Handle,
    sink: UnboundedSender<Msg>,
    replies: UnboundedReceiver<Msg>,
}

impl Pump {
    fn new(runner: RunnerCtx) -> Self {
        let handle = runner.handle.clone();
        let (sink, replies) = mpsc::unbounded_channel();
        Self {
            runner,
            handle,
            sink,
            replies,
        }
    }

    /// Starts every Command the reducer returned.
    fn dispatch(&self, commands: Vec<Command>) {
        for command in commands {
            match command {
                // The e2e driver records these instead of running them.
                Command::RunFrameEffects(_) => {}
                runnable => command::run(runnable, self.runner.clone(), self.sink.clone()),
            }
        }
    }

    /// Applies one message and starts what it asked for.
    fn receive(&mut self, state: &mut AppState, message: Msg) {
        let commands = morph::update::update(state, message);
        self.dispatch(commands);
    }

    /// Blocks for the next message, failing the check if none arrives.
    fn next(&mut self) -> Msg {
        let received = self
            .handle
            .block_on(async { tokio::time::timeout(REPLY_TIMEOUT, self.replies.recv()).await });
        match received {
            Ok(Some(message)) => message,
            Ok(None) => panic!("the message sink closed while a Command was outstanding"),
            Err(_) => panic!("a Command did not reply within {REPLY_TIMEOUT:?}"),
        }
    }

    /// Applies messages until the app has been silent for `idle`.
    fn drain_idle(&mut self, state: &mut AppState, idle: Duration) {
        loop {
            let received = self
                .handle
                .block_on(async { tokio::time::timeout(idle, self.replies.recv()).await });
            match received {
                Ok(Some(message)) => self.receive(state, message),
                Ok(None) | Err(_) => return,
            }
        }
    }
}

/// Opens the Large_Fixture with `default-explorer.details` and returns the
/// elapsed time from the driver's first `Reply::Listed` for it to the first
/// state with a non-empty Display_Order (Requirement 26.3).
///
/// The first state is reached from the first listing page, which is the
/// provider's default page of the 10,000 entries; the later pages keep arriving
/// after the measurement, exactly as Requirement 26.3 defines the interval.
fn first_content_time() -> Duration {
    let mut driver = HeadlessDriver::over_platform(large_fixture(), vec![repo_plugins()])
        .expect("a driver over the Fake_Provider");
    let mut pump = Pump::new(driver.runner().clone());

    pump.dispatch(morph::update::startup(driver.state_mut()));
    pump.drain_idle(driver.state_mut(), IDLE_SETTLE);
    let startup_deadline = Instant::now() + Duration::from_secs(5);
    while driver.state().plugin.is_none() {
        assert!(
            Instant::now() < startup_deadline,
            "the plugin runtime did not start"
        );
        pump.drain_idle(driver.state_mut(), Duration::from_millis(50));
    }

    let target = support::fake_path("home/large");
    pump.receive(
        driver.state_mut(),
        Msg::Frame(view_host::FrameMessage::PathBarBlankPressed),
    );
    pump.receive(
        driver.state_mut(),
        Msg::Frame(view_host::FrameMessage::PathEditChanged(target.display())),
    );
    pump.receive(
        driver.state_mut(),
        Msg::Frame(view_host::FrameMessage::PathEditSubmitted),
    );

    // The clock starts at the delivery of the Large_Fixture's first page, not
    // at the call that opens the Location, so the listing latency is excluded.
    let start = loop {
        let message = pump.next();
        let instant = matches!(
            &message,
            Msg::Reply(Reply::Listed { path, .. }) if path == &target
        )
        .then(Instant::now);
        pump.receive(driver.state_mut(), message);
        if let Some(instant) = instant {
            break instant;
        }
    };

    let mut elapsed = start.elapsed();
    let content_deadline = Instant::now() + Duration::from_secs(10);
    while !content_ready(driver.state()) {
        assert!(
            Instant::now() < content_deadline,
            "the first content did not arrive"
        );
        let message = pump.next();
        pump.receive(driver.state_mut(), message);
        elapsed = start.elapsed();
    }

    let state = driver.state();
    assert_eq!(
        state
            .active_view
            .as_ref()
            .map(plugin_host::ViewAddress::as_str),
        Some(DETAILS),
        "the Large_Fixture is open with the shipped details view"
    );
    assert_eq!(
        state.location.as_ref(),
        Some(&target),
        "the Large_Fixture is the open Location"
    );
    driver.assert_vfs_idle_on_driving_thread();
    elapsed
}

/// One `Entry` of the page the Runtime renders the shipped plugin with.
fn entry(name: &str) -> Entry {
    Entry {
        id: EntryId::new(name),
        path: VfsPath::new(
            ProviderId::new("performance"),
            std::env::temp_dir()
                .join("morph-shipped-performance")
                .join(name),
        )
        .expect("an absolute entry path"),
        display_name: name.to_owned(),
        kind: EntryKind::File,
        size: Some(2_048),
        modified_at: Some(Timestamp::from_millis(1_700_000_000_000)),
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden: false,
        symlink_target: None,
        details: Default::default(),
    }
}

/// Renders the shipped `default-explorer.details` definition through the
/// Runtime, as `crates/plugin-host/tests/golden.rs` does, and returns its
/// `ViewNode`.
fn shipped_details_node() -> ViewNode {
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![repo_plugins()],
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    });
    let location = VfsPath::new(
        ProviderId::new("performance"),
        std::env::temp_dir().join("morph-shipped-performance"),
    )
    .expect("an absolute location");
    runtime.open_location(location.clone());
    runtime
        .add_page(DirectoryPage {
            path: location,
            entries: vec![entry("alpha.dat")],
            next_cursor: None,
        })
        .expect("the page is applied");

    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let response = match responses.try_recv() {
            Ok(response) => response,
            Err(_) => {
                assert!(
                    Instant::now() < deadline,
                    "the shipped details view rendered"
                );
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
        };
        for event in runtime.observe(&response) {
            match event {
                LocationEvent::Rendered(view) if view.address.as_str() == DETAILS => {
                    return view.node;
                }
                // Any other initial choice is switched to details explicitly.
                LocationEvent::ViewChosen(choice)
                    if choice
                        .active
                        .as_ref()
                        .is_some_and(|active| active.as_str() != DETAILS) =>
                {
                    let details = choice
                        .offered
                        .iter()
                        .find(|offered| offered.address.as_str() == DETAILS)
                        .map(|offered| offered.address.clone());
                    if let Some(details) = details {
                        for event in runtime
                            .choose_view(&details)
                            .expect("the details view is offered")
                        {
                            if let LocationEvent::Rendered(view) = event
                                && view.address.as_str() == DETAILS
                            {
                                return view.node;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// The median of one headless frame drawn per scroll offset on the shipped
/// `default-explorer.details` table (Requirement 26.4).
fn scroll_frame_median() -> Duration {
    let node = shipped_details_node();
    let config =
        view_host::template::config_from(&node).expect("the details view renders a table template");
    assert_eq!(
        config.kind,
        view_host::template::TemplateKind::Table,
        "the shipped details view is a table"
    );
    assert_eq!(
        config.columns.len(),
        4,
        "the shipped details table has four columns"
    );
    let store = details_store();
    let (mut state, _) = TemplateState::create(
        &config,
        &store,
        TemplateMetrics::new(Density::Comfortable, config.grid.map(|grid| grid.tile)),
    );
    let selection = Selection::default();
    state.update(
        TemplateMessage::Viewport(ViewportReport {
            epoch: 0,
            y: 0.0,
            width: 900.0,
            height: 560.0,
        }),
        &store,
        &selection,
        false,
    );

    let assets = Assets::load().expect("the embedded assets");
    let ctx = RenderCtx {
        thumbs: &view_host::template::NO_THUMBS,
        assets: &assets,
        palette: assets.light,
        density: Density::Comfortable,
        scale: FontScale::DEFAULT,
        zone: FixedOffset::UTC,
        focus: FocusRegion::ViewArea,
        captures_input: false,
        now_ms: 0,
        scraping: false,
        roles: &view_host::template::NoRoles,
    };
    let identity = |message: TemplateMessage| message;
    let mut renderer = block_on(Renderer::new(
        iced::Font::with_name("Fira Sans"),
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("the headless renderer");

    let mut cache = user_interface::Cache::default();
    let mut durations = Vec::with_capacity(3);
    for offset in [0.0, 1_000.0, 5_000.0] {
        state.update(
            TemplateMessage::Viewport(ViewportReport {
                epoch: 0,
                y: offset,
                width: 900.0,
                height: 560.0,
            }),
            &store,
            &selection,
            false,
        );
        let element =
            view_host::template::render(&store, &state, &selection, config, ctx, &identity);
        let start = Instant::now();
        let mut ui = user_interface::UserInterface::build(
            element,
            iced::Size::new(900.0, 560.0),
            cache,
            &mut renderer,
        );
        ui.draw(
            &mut renderer,
            &iced::Theme::Light,
            &iced::advanced::renderer::Style::default(),
            mouse::Cursor::Unavailable,
        );
        black_box(&ui);
        durations.push(start.elapsed());
        cache = ui.into_cache();
    }
    durations.sort();
    durations[durations.len() / 2]
}

/// The first content of the 10,000-entry Large_Fixture stays inside the 100 ms
/// budget of `docs/specs/view.md` 8.1 (Requirements 26.1 to 26.3, 26.8).
#[test]
#[ignore = "release-only performance budget: cargo test --release -p morph --test shipped_performance -- --ignored"]
fn first_content_10000_under_100ms_budget() {
    let measured = first_content_time();
    report(
        "first content after the first page, 10,000 entries, default-explorer.details",
        measured,
        "ms",
        FIRST_CONTENT_BUDGET,
    );
}

/// One scroll frame of the 10,000-entry shipped details table stays inside the
/// 16 ms budget of `docs/specs/view.md` 8.1 (Requirement 26.4).
#[test]
#[ignore = "release-only performance budget: cargo test --release -p morph --test shipped_performance -- --ignored"]
fn scroll_frame_10000_details_under_16ms_budget() {
    let measured = scroll_frame_median();
    report(
        "scroll frame, 10,000 entries, default-explorer.details",
        measured,
        "ms",
        SCROLL_FRAME_BUDGET,
    );
}
