//! Bounded teardown (design "Bounded teardown", PD-1, PD-2).
//!
//! The plugin wait (2 s) and the operation wait (3 s) start together from the
//! window close, and the Async_Runtime shutdown (1 s) follows them, so the
//! whole teardown stays inside 5 s: `max(operation, plugins + MARGIN) + runtime`
//! is 4 s, even when a Plugin_Worker is blocked in a hung read
//! (Requirements 3.1 to 3.8). Every wait is measured from that shared start, so
//! a wait that overruns cannot hand the next one a fresh budget.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use engine_core::{OperationKind, VfsPath};

use crate::command::Command;
use crate::state::{AppState, Phase};

/// The three limits of teardown (PD-1, PD-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// How long the plugin workers may take to join (PD-1).
    pub plugins: Duration,
    /// How long the running operation may take to report `Finished` (PD-2).
    pub operation: Duration,
    /// How long the Async_Runtime shutdown may take (PD-1).
    pub runtime: Duration,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            plugins: Duration::from_secs(2),
            operation: Duration::from_secs(3),
            runtime: Duration::from_secs(1),
        }
    }
}

impl Budget {
    /// The 5-second bound on the whole teardown (Requirement 3.6).
    pub const TOTAL: Duration = Duration::from_secs(5);

    /// The slack the plugin wait gets beyond its own deadline, so the teardown
    /// loop notices the shutdown thread reporting (PD-1).
    pub const MARGIN: Duration = Duration::from_secs(1);

    /// Whether the sub-budgets fit the 5-second bound, given that the two waits
    /// run concurrently and the runtime shutdown follows them.
    #[must_use]
    pub fn fits(&self) -> bool {
        self.operation.max(self.plugins + Self::MARGIN) + self.runtime <= Self::TOTAL
    }
}

/// What a running operation looked like when its wait expired
/// (Requirement 3.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationTimeout {
    /// What the operation was doing.
    pub kind: OperationKind,
    /// The `current` source of the latest `Progress`.
    pub current: Option<VfsPath>,
}

/// What teardown observed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Workers still running when the plugin deadline passed
    /// (Requirement 3.2).
    pub live_workers: usize,
    /// The operation that did not finish in time (Requirement 3.5).
    pub operation: Option<OperationTimeout>,
}

/// Enters teardown: cancels the operation, closes the Watch and stops
/// accepting new work (Requirements 3.4, 3.8).
pub fn begin(state: &mut AppState) -> Vec<Command> {
    if state.phase == Phase::TearingDown {
        return Vec::new();
    }
    state.phase = Phase::TearingDown;
    state.startup = None;
    if let Some(running) = state.running.as_ref() {
        running.cancel.cancel();
    }

    // Bumping the watch generation closes the stream inside its own task, so
    // the Shell still holds no watch handle (Requirement 3.8).
    vec![Command::CloseWatch {
        generation: state.load_generation.wrapping_add(1),
    }]
}

/// Runs the two concurrent waits and reports what they observed.
///
/// The caller has already dispatched the Commands [`begin`] returned and calls
/// this on the UI thread, which is about to leave the window loop. The plugin
/// wait runs on its own thread because `Runtime::shutdown_with_deadline`
/// consumes the Runtime and may block (Requirement 3.1).
pub fn run(state: &mut AppState, operation_done: &AtomicBool, budget: Budget) -> Report {
    debug_assert!(
        budget.fits(),
        "the teardown sub-budgets do not fit the {0:?} bound",
        Budget::TOTAL
    );

    let started = Instant::now();
    let mut report = Report::default();

    let plugin = state.plugin.take();
    let (sender, receiver) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("morph-plugin-shutdown".to_owned())
        .spawn(move || {
            let report = plugin.map(|runtime| runtime.shutdown_with_deadline(budget.plugins));
            let _ = sender.send(report);
        });
    if let Err(error) = spawned {
        eprintln!("morph: the plugin shutdown thread could not start: {error}");
    }

    let operation_deadline = started + budget.operation;
    while !operation_done.load(Ordering::SeqCst) {
        if Instant::now() >= operation_deadline {
            if let Some(running) = state.running.as_ref() {
                let timeout = OperationTimeout {
                    kind: running.kind,
                    current: running.current.clone(),
                };
                eprintln!(
                    "morph: the {} operation did not finish within {:?}; its current source was {}",
                    label(timeout.kind),
                    budget.operation,
                    timeout
                        .current
                        .as_ref()
                        .map_or_else(|| "unknown".to_owned(), VfsPath::display)
                );
                report.operation = Some(timeout);
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    // The plugin thread is bounded by its own deadline, measured from the
    // shared start, so the operation wait above cannot stretch it.
    let plugin_deadline = started + budget.plugins + Budget::MARGIN;
    match receiver.recv_timeout(plugin_deadline.saturating_duration_since(Instant::now())) {
        Ok(Some(shutdown)) => {
            report.live_workers = shutdown.live_workers;
            if shutdown.live_workers > 0 {
                eprintln!(
                    "morph: {} plugin worker(s) were still reading at the deadline and were detached",
                    shutdown.live_workers
                );
            }
        }
        Ok(None) => {}
        Err(_) => eprintln!("morph: the plugin shutdown did not report within its deadline"),
    }

    report
}

/// The operation's name for the log line.
fn label(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Copy => "copy",
        OperationKind::Move => "move",
        OperationKind::Trash => "Trash",
        _ => "delete",
    }
}
