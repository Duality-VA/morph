//! `HeadlessDriver`: the whole update loop without a window.
//!
//! The driver owns an `AppState`, sends `Msg`s to the pure `Update_Function` on
//! the driving thread, runs the Commands it returns on a tokio runtime, and
//! feeds the replies back until nothing is outstanding. It never draws, and it
//! records `Command::RunFrameEffects` instead of running them.
//!
//! Every provider the driver builds is wrapped in a [`RecordingVfs`], so a
//! test can prove no engine call happened on the driving thread
//! (Requirement 25.2).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use engine_core::{ProviderId, Vfs};
use engine_fs_local::provider::LocalFs;
use engine_fs_local::testing::{FakePlatform, FixtureChange};
use tempfile::TempDir;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender, error::TryRecvError};
use view_host::Effect;

use morph::command::{self, Command, RunnerCtx};
use morph::config::{ConfigDir, Startup};
use morph::message::{Msg, Reply};
use morph::state::AppState;

use super::recording_vfs::{CallLog, RecordingVfs};

/// How long one Command may take before the harness fails the test.
///
/// Every Command sends exactly one reply today, so a silence longer than this
/// means the engine or a plugin wedged rather than that the test is slow. The
/// bound has to survive a *loaded* machine as well: a full workspace run puts
/// every command's worth of work on every core at once, and the heaviest
/// scenario here boots two shells and installs a plugin inside one test. Five
/// seconds was reached on Windows under that load while the command was still
/// running, so the guard matches the thirty seconds the performance harness
/// already uses (`tests/shipped_performance.rs`) and still reports a wedge long
/// before nextest's own four-minute kill.
/// A full workspace run can load the machine enough that an asynchronous
/// Command needs more than the old 30 s. This is a backstop, not a target.
pub const REPLY_TIMEOUT: Duration = Duration::from_secs(60);

/// The update loop, driven by the test itself.
pub struct HeadlessDriver {
    state: AppState,
    runtime: tokio::runtime::Runtime,
    runner: RunnerCtx,
    log: Arc<CallLog>,
    driving_thread: ThreadId,
    sink: UnboundedSender<Msg>,
    replies: UnboundedReceiver<Msg>,
    pending: usize,
    /// The effects recorded instead of run, one batch per Command.
    #[allow(dead_code)]
    frame_effects: Vec<Vec<Effect>>,
    config_root: TempDir,
    /// The temporary Data_Directory, held for the Chat_Store.
    #[allow(dead_code)]
    data_root: TempDir,
    /// The real temporary directory, held so it outlives the driver's engine.
    #[allow(dead_code)]
    directory: Option<TempDir>,
    /// The empty plugin root used when a test names none, held so it outlives
    /// the driver's plugin directories.
    #[allow(dead_code)]
    plugins: TempDir,
    platform: Option<Arc<FakePlatform>>,
    responses: Vec<(String, u64)>,
    watch_events: usize,
    /// Whether a test deliberately calls the engine on the driving thread, as
    /// the Recording_Vfs proof does.
    allow_driving_thread_calls: bool,
}

impl HeadlessDriver {
    /// A driver over the Fake_Provider, with a temporary Config_Directory and
    /// an empty Plugin_Directory.
    ///
    /// # Errors
    ///
    /// Fails when a temporary directory or the runtime cannot be created.
    pub fn fake() -> std::io::Result<Self> {
        Self::over_platform(Self::fixture_platform(), Vec::new())
    }

    /// A driver over a real temporary directory, with a temporary
    /// Config_Directory and an empty Plugin_Directory.
    ///
    /// The scenarios that need a real directory are platform-gated and skipped
    /// with a reason (Requirement 26.14), so no scenario builds this today.
    ///
    /// # Errors
    ///
    /// Fails when a temporary directory or the runtime cannot be created.
    #[allow(dead_code)]
    pub fn temp_dir() -> std::io::Result<Self> {
        let directory = TempDir::new()?;
        Self::with_provider(
            morph::engine::local_vfs(),
            Some(directory),
            Vec::new(),
            None,
        )
    }

    /// A driver over the Fake_Provider that loads the given Fixture_Plugins
    /// through `Startup.plugin_dirs` (Requirement 10.6).
    ///
    /// # Errors
    ///
    /// Fails when a temporary directory or the runtime cannot be created.
    pub fn with_plugins(plugin_dirs: Vec<PathBuf>) -> std::io::Result<Self> {
        Self::over_platform(Self::fixture_platform(), plugin_dirs)
    }

    /// The Fake_Provider the other constructors use: `home`, a note, a folder
    /// and one Home root.
    #[must_use]
    pub fn fixture_platform() -> FakePlatform {
        FakePlatform::builder()
            .dir("home")
            .file("home/notes.txt", b"notes")
            .dir("home/docs")
            .file("home/docs/report.pdf", b"%PDF-1.4")
            .dir("home/generated")
            .add_root("home", None, engine_core::RootKind::Home)
            .build()
    }

    /// A driver over a caller-built Fake_Provider.
    ///
    /// # Errors
    ///
    /// Fails when a temporary directory or the runtime cannot be created.
    pub fn over_platform(
        platform: FakePlatform,
        plugin_dirs: Vec<PathBuf>,
    ) -> std::io::Result<Self> {
        let platform = Arc::new(platform);
        let provider = LocalFs::new(
            ProviderId::new(morph::engine::PROVIDER_ID),
            Arc::clone(&platform),
        );
        Self::with_provider(Arc::new(provider), None, plugin_dirs, Some(platform))
    }

    /// A driver over a caller-supplied engine.
    ///
    /// # Errors
    ///
    /// Fails when a temporary directory or the runtime cannot be created.
    pub fn over_vfs(vfs: Arc<dyn Vfs>, plugin_dirs: Vec<PathBuf>) -> std::io::Result<Self> {
        Self::with_provider(vfs, None, plugin_dirs, None)
    }

    /// Wraps `inner` in the Recording_Vfs and builds everything else.
    fn with_provider<V: Vfs + ?Sized + 'static>(
        inner: Arc<V>,
        directory: Option<TempDir>,
        plugin_dirs: Vec<PathBuf>,
        platform: Option<Arc<FakePlatform>>,
    ) -> std::io::Result<Self> {
        let driving_thread = std::thread::current().id();
        let recording = Arc::new(RecordingVfs::new(inner, driving_thread));
        let log = recording.log();
        let vfs: Arc<dyn Vfs> = recording;

        let config_root = TempDir::new()?;
        let data_root = TempDir::new()?;
        let config_dir = ConfigDir::resolve(&Startup {
            config_dir: Some(config_root.path().to_path_buf()),
            data_dir: Some(data_root.path().to_path_buf()),
            plugin_dirs: Vec::new(),
        })
        .map_err(|error| std::io::Error::other(error.to_string()))?;

        // An empty directory is the override whenever a test names no plugin,
        // so the resolver never searches the developer's real directories.
        let plugins = TempDir::new()?;
        let plugin_dirs = if plugin_dirs.is_empty() {
            vec![plugins.path().to_path_buf()]
        } else {
            plugin_dirs
        };

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("morph-e2e")
            .build()
            .map_err(std::io::Error::other)?;
        let runner = RunnerCtx::new(vfs, runtime.handle().clone());
        let (sink, replies) = mpsc::unbounded_channel();

        Ok(Self {
            state: AppState::new(plugin_dirs, config_dir),
            runtime,
            runner,
            log,
            driving_thread,
            sink,
            replies,
            pending: 0,
            frame_effects: Vec::new(),
            config_root,
            data_root,
            directory,
            plugins,
            platform,
            responses: Vec::new(),
            watch_events: 0,
            allow_driving_thread_calls: false,
        })
    }

    /// Runs the Commands the Shell issues at startup: the plugins start and
    /// the Places are read (Requirements 10.2, 6.1).
    pub fn boot(&mut self) {
        let commands = morph::update::startup(&mut self.state);
        self.dispatch(commands);
        self.settle();
    }

    /// Sends one message through `update` and runs what it asked for until the
    /// replies settle.
    pub fn send(&mut self, message: Msg) {
        let commands = morph::update::update(&mut self.state, message);
        self.dispatch(commands);
        self.settle();
    }

    /// Sends messages in order.
    pub fn send_all(&mut self, messages: impl IntoIterator<Item = Msg>) {
        for message in messages {
            self.send(message);
        }
    }

    /// Runs Commands a test produced outside `update`, then settles them.
    ///
    /// The property tests that feed the `LocationEvent` dispatcher directly
    /// need this, because the dispatcher is not reached by a `Msg`.
    pub fn run_commands(&mut self, commands: Vec<Command>) {
        self.dispatch(commands);
        self.settle();
    }

    /// Feeds messages back until `count` plugin `Response`s have arrived.
    ///
    /// Plugin work is asynchronous and outlives the Commands that asked for
    /// it, so a test that looks at a rendered view waits here.
    pub fn wait_for_responses(&mut self, count: usize) {
        while self.responses.len() < count {
            let message = self.next_message();
            self.receive(message);
        }
        self.settle();
    }

    /// Feeds messages back until the Watch reported `count` changes.
    pub fn wait_for_watch_events(&mut self, count: usize) {
        while self.watch_events < count {
            let message = self.next_message();
            self.receive(message);
        }
        self.settle();
    }

    /// Feeds messages back until no operation runs and the queue is empty.
    pub fn wait_for_operation(&mut self) {
        self.wait_until(|state| state.running.is_none() && state.op_queue.is_empty());
    }

    /// Lets a test call the engine on the driving thread on purpose.
    ///
    /// Only `scenario_recording` needs it: it makes a deliberate `Vfs` call to
    /// prove the guard fires and names the call.
    pub fn allow_driving_thread_calls(&mut self) {
        self.allow_driving_thread_calls = true;
    }

    /// The runner every Command is given, so a test can read its channels.
    #[must_use]
    pub fn runner(&self) -> &RunnerCtx {
        &self.runner
    }

    /// Installs the provider the Assistant_Runtime starts with.
    pub fn use_assistant_provider(&mut self, provider: Arc<dyn ai_host::ProviderClient>) {
        self.runner.assistant_provider = Some(provider);
    }

    /// Installs a memory Key_Store and returns it, so a test can read the
    /// saved key.
    pub fn use_memory_key_store(&mut self) -> Arc<ai_host::MemoryKeyStore> {
        let store = Arc::new(ai_host::MemoryKeyStore::new());
        self.runner.key_store = Some(store.clone());
        store
    }

    /// The tokio runtime the driver runs Commands on.
    #[must_use]
    pub fn runtime(&self) -> &tokio::runtime::Runtime {
        &self.runtime
    }

    /// The temporary Data_Directory (Requirement 27.11).
    #[must_use]
    pub fn data_root(&self) -> &Path {
        self.data_root.path()
    }

    /// Installs a recording Opener for the rest of the test
    /// (Requirement 22.1).
    pub fn use_recording_opener(&mut self) -> Arc<super::opener::RecordingOpener> {
        let opener = Arc::new(super::opener::RecordingOpener::default());
        self.runner.opener = opener.clone();
        opener
    }

    /// Installs a recording Launcher for the rest of the test
    /// (Requirement 49.6).
    pub fn use_recording_launcher(&mut self) -> Arc<super::launcher::RecordingLauncher> {
        let launcher = Arc::new(super::launcher::RecordingLauncher::default());
        self.runner.launcher = launcher.clone();
        launcher
    }

    /// Installs a Role_Resolver environment (Requirement 50.7).
    pub fn use_role_env(&mut self, env: Arc<dyn morph::open_with::RoleEnv>) {
        self.state.role_env = env;
    }

    /// Feeds messages back until `ready` holds for the shell's state.
    ///
    /// Fails the test after [`REPLY_TIMEOUT`] when no message satisfies it.
    pub fn wait_until(&mut self, mut ready: impl FnMut(&AppState) -> bool) {
        while !ready(&self.state) {
            let message = self.next_message();
            self.receive(message);
        }
        self.settle();
    }

    /// Feeds messages back until `ready` holds or `timeout` elapses.
    ///
    /// Unlike [`Self::wait_until`], this checks the predicate while the message
    /// queue is empty, so it can wait for a background worker's state that does
    /// not produce a message of its own. Returns whether `ready` was observed.
    pub fn wait_until_within(
        &mut self,
        timeout: Duration,
        mut ready: impl FnMut(&AppState) -> bool,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if ready(&self.state) {
                self.settle();
                return true;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            let received = self
                .runtime
                .block_on(async { tokio::time::timeout(remaining, self.replies.recv()).await });
            match received {
                Ok(Some(message)) => self.receive(message),
                // The condition may have become true without a message (a
                // worker entering a read, for example), so check it once more
                // before reporting the timeout.
                Ok(None) | Err(_) => {
                    return if ready(&self.state) {
                        self.settle();
                        true
                    } else {
                        false
                    };
                }
            }
        }
    }

    /// The state the shell is in.
    #[must_use]
    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// The state the shell is in, for a test that seeds it.
    pub fn state_mut(&mut self) -> &mut AppState {
        &mut self.state
    }

    /// The frame effects the shell asked the widgets for, one batch per
    /// `Command::RunFrameEffects`, in order.
    ///
    /// No scenario asserts on them yet; the driver records them instead of
    /// running them, because it draws nothing.
    #[allow(dead_code)]
    #[must_use]
    pub fn frame_effects(&self) -> &[Vec<Effect>] {
        &self.frame_effects
    }

    /// Every engine call the Recording_Vfs has seen.
    #[must_use]
    pub fn vfs_log(&self) -> &Arc<CallLog> {
        &self.log
    }

    /// The names of the engine calls made on the driving thread; empty is the
    /// Requirement 25 guarantee.
    #[must_use]
    pub fn vfs_calls_on_driving_thread(&self) -> Vec<&'static str> {
        self.log.names_on(self.driving_thread)
    }

    /// Fails, naming each offending call, when the update thread touched the
    /// engine.
    pub fn assert_vfs_idle_on_driving_thread(&self) {
        let offending = self.vfs_calls_on_driving_thread();
        assert!(
            offending.is_empty(),
            "the update thread made engine calls: {offending:?}"
        );
    }

    /// The plugin `Response`s the Response_Pump delivered, as
    /// `(plugin id, sequence number)` in receive order (Requirement 10.8).
    #[must_use]
    pub fn responses(&self) -> &[(String, u64)] {
        &self.responses
    }

    /// The temporary Config_Directory every write must stay inside.
    #[must_use]
    pub fn config_root(&self) -> &Path {
        self.config_root.path()
    }

    /// The Fake_Provider, so a test can change the tree from outside.
    ///
    /// # Panics
    ///
    /// Panics for the driver built over a real directory.
    #[must_use]
    pub fn platform(&self) -> &Arc<FakePlatform> {
        self.platform
            .as_ref()
            .expect("this driver has no Fake_Provider")
    }

    /// A fresh listing of `path` through the Shell's own engine, every page
    /// followed (Requirements 8.14, 26).
    ///
    /// # Panics
    ///
    /// Panics when the provider refuses the listing, which is a test bug.
    #[must_use]
    pub fn fresh_listing(&self, path: &engine_core::VfsPath) -> Vec<engine_core::Entry> {
        let vfs = Arc::clone(&self.runner.vfs);
        let path = path.clone();
        // The listing runs on a runtime worker, not on the thread that drives
        // the `Update_Function`: the harness is not the Shell, and the call must
        // not look like the Shell's own (Requirements 25.2, 25.3).
        self.runtime.block_on(async move {
            tokio::spawn(async move {
                let mut entries = Vec::new();
                let mut cursor = None;
                loop {
                    let page = vfs
                        .list(
                            &path,
                            engine_core::ListOptions {
                                include_hidden: true,
                                cursor,
                                ..engine_core::ListOptions::default()
                            },
                        )
                        .await
                        .expect("the fresh listing succeeds");
                    entries.extend(page.entries);
                    match page.next_cursor {
                        Some(next) => cursor = Some(next),
                        None => return entries,
                    }
                }
            })
            .await
            .expect("the listing task")
        })
    }

    /// Applies one change to the Fake_Provider's tree.
    ///
    /// # Panics
    ///
    /// Panics when the change is invalid for the tree, which is a test bug.
    pub fn apply(&self, change: &FixtureChange) {
        self.platform()
            .apply(change)
            .expect("the fixture change is valid");
    }

    /// Starts every Command the reducer returned.
    fn dispatch(&mut self, commands: Vec<Command>) {
        for command in commands {
            match command {
                Command::RunFrameEffects(effects) => self.frame_effects.push(effects),
                // These never complete, or complete without a reply of their
                // own, so they must not hold the harness open.
                Command::PumpResponses(_)
                | Command::PumpAssistant(_)
                | Command::CloseWatch { .. }
                | Command::RunRestore(_) => {
                    command::run(command, self.runner.clone(), self.sink.clone());
                }
                runnable => {
                    self.pending += 1;
                    command::run(runnable, self.runner.clone(), self.sink.clone());
                }
            }
        }
    }

    /// Feeds replies back into `update` until every Command has answered.
    fn settle(&mut self) {
        loop {
            match self.replies.try_recv() {
                Ok(message) => self.receive(message),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.pending = 0;
                    break;
                }
            }

            if self.pending == 0 {
                break;
            }
            let message = self.next_message();
            self.receive(message);
        }
        self.assert_no_engine_call_on_driving_thread();
    }

    /// Fails the test when the thread that drives the `Update_Function` made an
    /// engine call (Requirements 25.2, 25.3).
    ///
    /// Every `send`, `boot`, `run_commands` and wait ends here, so a scenario
    /// gets the guarantee without having to remember the assertion.
    fn assert_no_engine_call_on_driving_thread(&self) {
        if self.allow_driving_thread_calls {
            return;
        }
        let offending = self.log.names_on(self.driving_thread);
        assert!(
            offending.is_empty(),
            "the update thread made engine calls: {offending:?}"
        );
    }

    /// Blocks for the next message, failing the test if none arrives.
    fn next_message(&mut self) -> Msg {
        let received = self
            .runtime
            .block_on(async { tokio::time::timeout(REPLY_TIMEOUT, self.replies.recv()).await });
        match received {
            Ok(Some(message)) => message,
            Ok(None) => panic!("the message sink closed while a Command was outstanding"),
            Err(_) => panic!("a Command did not reply within {REPLY_TIMEOUT:?}"),
        }
    }

    /// Applies one message and starts what it asked for.
    fn receive(&mut self, message: Msg) {
        match &message {
            Msg::Reply(reply) if reply.is_terminal() => {
                self.pending = self.pending.saturating_sub(1);
            }
            Msg::Reply(Reply::WatchEvent { .. }) => self.watch_events += 1,
            Msg::Response(response) => self
                .responses
                .push((response.plugin.as_str().to_owned(), response.seq.get())),
            _ => {}
        }

        let commands = morph::update::update(&mut self.state, message);
        self.dispatch(commands);
    }
}
