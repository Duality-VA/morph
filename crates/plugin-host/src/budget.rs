//! Plugin phases and the kinds of execution budget.
//!
//! Why this file exists: every call into third-party Lua code needs one place that bounds its time, instructions and memory.
//!
//! `plugin.md` §13–§14 name the phases a plugin can run in and the limits that
//! apply to each. This module holds the shared vocabulary and the enforcement
//! guard; the worker enters it around every call.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{HookTriggers, Lua, VmState};

/// The Lua memory limit for one plugin (`plugin.md` §14).
pub(crate) const MEMORY_LIMIT_BYTES: usize = crate::limits::LUA_MEMORY_BYTES;

/// How often the instruction hook fires.
pub(crate) const HOOK_INTERVAL: u32 = 10_000;

/// The time one `update` or `scrape.run` call may spend blocked in `fs.*`.
pub(crate) const FS_TOTAL_LIMIT: Duration =
    Duration::from_millis(crate::limits::FS_CALL_TIMEOUT_MS);

/// The bytes one `run` call may read through `fs.read` in total.
pub(crate) const READ_TOTAL_LIMIT: u64 = crate::limits::SCRAPE_READ_BUDGET_BYTES;

/// The plugin entry point being executed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Phase {
    /// Loading the entry script and the modules it requires.
    Load,
    /// Evaluating a view's `matches` predicate.
    Matches,
    /// Initialising a view instance.
    Init,
    /// Rendering a view definition.
    Render,
    /// Applying an action to a view's state.
    Update,
    /// The cheap scrape filter.
    ScrapeWants,
    /// Extracting fields from one entry.
    ScrapeRun,
}

impl fmt::Display for Phase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Load => "load",
            Self::Matches => "matches",
            Self::Init => "init",
            Self::Render => "render",
            Self::Update => "update",
            Self::ScrapeWants => "scrape.wants",
            Self::ScrapeRun => "scrape.run",
        })
    }
}

/// Which limit a call exceeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BudgetKind {
    /// The instruction-count limit.
    Instructions,
    /// The wall-clock limit.
    WallClock,
    /// The Lua memory limit.
    Memory,
}

impl fmt::Display for BudgetKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Instructions => "instructions",
            Self::WallClock => "wall clock",
            Self::Memory => "memory",
        })
    }
}

/// The limits for one phase. Missing fields mean the limit does not apply.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PhaseLimits {
    pub(crate) instructions: Option<u64>,
    pub(crate) wall_clock: Option<Duration>,
}

/// Enabled phase limits.
pub(crate) const PHASE_LIMITS: &[(Phase, PhaseLimits)] = &[
    (
        Phase::Load,
        PhaseLimits {
            instructions: Some(10_000_000),
            wall_clock: Some(Duration::from_millis(250)),
        },
    ),
    (
        Phase::Matches,
        PhaseLimits {
            instructions: Some(1_000_000),
            wall_clock: Some(Duration::from_millis(10)),
        },
    ),
    (
        Phase::Init,
        PhaseLimits {
            instructions: None,
            wall_clock: Some(Duration::from_millis(50)),
        },
    ),
    (
        Phase::Render,
        PhaseLimits {
            instructions: None,
            wall_clock: Some(Duration::from_millis(50)),
        },
    ),
    (
        Phase::Update,
        PhaseLimits {
            instructions: None,
            wall_clock: Some(Duration::from_millis(50)),
        },
    ),
    (
        Phase::ScrapeWants,
        PhaseLimits {
            instructions: Some(100_000),
            wall_clock: Some(Duration::from_millis(2)),
        },
    ),
    (
        Phase::ScrapeRun,
        PhaseLimits {
            instructions: None,
            wall_clock: Some(Duration::from_millis(20)),
        },
    ),
];

/// The limits for `phase`, or `None` when the phase is not enabled yet.
pub(crate) fn limits_for(phase: Phase) -> Option<PhaseLimits> {
    PHASE_LIMITS
        .iter()
        .find(|(enabled, _)| *enabled == phase)
        .map(|(_, limits)| *limits)
}

/// What one call spent outside its Lua execution.
///
/// The guard subtracts `paused` from the wall clock, `fs_api` records time
/// blocked in the Vfs, and a `run` call records the bytes `fs.read` returned.
#[derive(Debug, Default)]
pub(crate) struct CallMeter {
    pub(crate) paused: Cell<Duration>,
    pub(crate) fs_spent: Cell<Duration>,
    pub(crate) read_bytes: Cell<u64>,
    pub(crate) read_exceeded: Cell<bool>,
    pub(crate) doc_reads: Cell<u32>,
    pub(crate) hashed_bytes: Cell<u64>,
}

impl CallMeter {
    /// A fresh meter for one call.
    pub(crate) fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    /// Clears every counter, for the next call.
    pub(crate) fn reset(&self) {
        self.paused.set(Duration::ZERO);
        self.fs_spent.set(Duration::ZERO);
        self.read_bytes.set(0);
        self.read_exceeded.set(false);
        self.doc_reads.set(0);
        self.hashed_bytes.set(0);
    }

    /// Adds time blocked in `fs.*` to both the pause and the phase total.
    pub(crate) fn add_fs(&self, blocked: Duration) {
        self.paused.set(self.paused.get() + blocked);
        self.fs_spent.set(self.fs_spent.get() + blocked);
    }

    /// How long a later `fs.*` call may wait before the 2 s total would be crossed.
    pub(crate) fn fs_remaining(&self) -> Duration {
        FS_TOTAL_LIMIT.saturating_sub(self.fs_spent.get())
    }

    /// Whether the phase has already spent its whole `fs.*` allowance.
    pub(crate) fn fs_exhausted(&self) -> bool {
        self.fs_spent.get() >= FS_TOTAL_LIMIT
    }

    /// Whether a read of `bytes` would cross the 4 MiB total for this call.
    pub(crate) fn read_would_exceed(&self, bytes: u64) -> bool {
        self.read_bytes.get().saturating_add(bytes) > READ_TOTAL_LIMIT
    }

    /// Records bytes returned by a successful `fs.read`.
    pub(crate) fn add_read(&self, bytes: u64) {
        self.read_bytes.set(self.read_bytes.get() + bytes);
    }

    /// Counts one `doc.read` call for the per-entry limit.
    pub(crate) fn count_doc_read(&self) {
        self.doc_reads.set(self.doc_reads.get() + 1);
    }

    /// The `doc.read` calls made in this entry.
    pub(crate) fn doc_reads(&self) -> u32 {
        self.doc_reads.get()
    }

    /// Whether a hash of `bytes` would cross the 16 MiB total.
    pub(crate) fn hash_would_exceed(&self, bytes: u64) -> bool {
        self.hashed_bytes.get().saturating_add(bytes) > crate::limits::HASH_CALL_TOTAL
    }

    /// Records bytes hashed in this call.
    pub(crate) fn add_hashed(&self, bytes: u64) {
        self.hashed_bytes.set(self.hashed_bytes.get() + bytes);
    }
}

/// Enforces the instruction and wall-clock limits of one call.
///
/// The guard installs the hook on construction and removes it on drop, so an
/// idle worker consumes no budget.
pub(crate) struct BudgetGuard<'lua> {
    lua: &'lua Lua,
    tripped: Rc<Cell<Option<BudgetKind>>>,
}

impl<'lua> BudgetGuard<'lua> {
    pub(crate) fn enter(
        lua: &'lua Lua,
        limits: PhaseLimits,
        tripped: Rc<Cell<Option<BudgetKind>>>,
        meter: Rc<CallMeter>,
    ) -> mlua::Result<Self> {
        tripped.set(None);
        let hook_tripped = Rc::clone(&tripped);
        let instructions = Rc::new(Cell::new(0_u64));
        let instruction_limit = limits.instructions;
        let deadline = limits.wall_clock.map(|limit| Instant::now() + limit);

        lua.set_hook(
            HookTriggers::new().every_nth_instruction(HOOK_INTERVAL),
            move |_, _| {
                let count = instructions.get() + u64::from(HOOK_INTERVAL);
                instructions.set(count);

                let kind = instruction_limit
                    .filter(|limit| count > *limit)
                    .map(|_| BudgetKind::Instructions)
                    .or_else(|| {
                        deadline
                            .filter(|deadline| Instant::now() >= *deadline + meter.paused.get())
                            .map(|_| BudgetKind::WallClock)
                    });

                if let Some(kind) = kind {
                    hook_tripped.set(Some(kind));
                    return Err(budget_error(kind));
                }
                Ok(VmState::Continue)
            },
        )?;

        Ok(Self { lua, tripped })
    }

    /// The limit that was exceeded, if any. Sticky for the rest of the call.
    pub(crate) fn tripped(&self) -> Option<BudgetKind> {
        self.tripped.get()
    }
}

impl Drop for BudgetGuard<'_> {
    fn drop(&mut self) {
        self.lua.remove_hook();
    }
}

#[derive(Debug)]
pub(crate) struct BudgetExceeded {
    kind: BudgetKind,
}

pub(crate) fn budget_error(kind: BudgetKind) -> mlua::Error {
    mlua::Error::external(BudgetExceeded { kind })
}

impl fmt::Display for BudgetExceeded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} budget exceeded", self.kind)
    }
}

impl std::error::Error for BudgetExceeded {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_use_the_names_from_the_spec() {
        assert_eq!(Phase::Load.to_string(), "load");
        assert_eq!(Phase::Matches.to_string(), "matches");
        assert_eq!(Phase::Init.to_string(), "init");
        assert_eq!(Phase::Render.to_string(), "render");
        assert_eq!(Phase::Update.to_string(), "update");
        assert_eq!(Phase::ScrapeWants.to_string(), "scrape.wants");
        assert_eq!(Phase::ScrapeRun.to_string(), "scrape.run");
    }

    #[test]
    fn every_phase_has_the_documented_row() {
        let matches = limits_for(Phase::Matches).expect("matches has a row");
        assert_eq!(matches.instructions, Some(1_000_000));
        assert_eq!(matches.wall_clock, Some(Duration::from_millis(10)));

        for phase in [Phase::Init, Phase::Render, Phase::Update] {
            let limits = limits_for(phase).expect("view phase has a row");
            assert_eq!(limits.instructions, None, "{phase}");
            assert_eq!(
                limits.wall_clock,
                Some(Duration::from_millis(50)),
                "{phase}"
            );
        }

        let wants = limits_for(Phase::ScrapeWants).expect("wants has a row");
        assert_eq!(wants.instructions, Some(100_000));
        assert_eq!(wants.wall_clock, Some(Duration::from_millis(2)));

        let run = limits_for(Phase::ScrapeRun).expect("run has a row");
        assert_eq!(run.instructions, None);
        assert_eq!(run.wall_clock, Some(Duration::from_millis(20)));
    }

    #[test]
    fn a_paused_interval_moves_the_deadline() {
        let lua = Lua::new();
        let tripped = Rc::new(Cell::new(None));
        let meter = CallMeter::new();
        // A 30 ms limit with 25 ms of paused time: the hook must not trip at 30 ms.
        let guard = BudgetGuard::enter(
            &lua,
            PhaseLimits {
                instructions: None,
                wall_clock: Some(Duration::from_millis(30)),
            },
            Rc::clone(&tripped),
            Rc::clone(&meter),
        )
        .expect("guard");
        meter.add_fs(Duration::from_millis(25));
        std::thread::sleep(Duration::from_millis(35));
        let result: mlua::Result<()> = lua
            .load("local x = 0 for i = 1, 10000 do x = x + i end")
            .exec();
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(guard.tripped(), None);
    }

    #[test]
    fn fs_and_read_meters_are_bounded() {
        let meter = CallMeter::new();
        assert!(!meter.fs_exhausted());
        assert_eq!(meter.fs_remaining(), FS_TOTAL_LIMIT);
        meter.add_fs(FS_TOTAL_LIMIT);
        assert!(meter.fs_exhausted());
        assert_eq!(meter.fs_remaining(), Duration::ZERO);

        assert!(!meter.read_would_exceed(READ_TOTAL_LIMIT));
        assert!(meter.read_would_exceed(READ_TOTAL_LIMIT + 1));
        meter.add_read(READ_TOTAL_LIMIT);
        assert!(meter.read_would_exceed(1));
    }

    #[test]
    fn budget_kinds_are_readable() {
        assert_eq!(BudgetKind::Instructions.to_string(), "instructions");
        assert_eq!(BudgetKind::WallClock.to_string(), "wall clock");
        assert_eq!(BudgetKind::Memory.to_string(), "memory");
    }
}
