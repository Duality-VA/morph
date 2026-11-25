//! Plugin phases and the kinds of execution budget.
//!
//! Why this file exists: every call into third-party Lua code needs one place that bounds its time, instructions and memory.
//!
//! `plugin.md` §13–§14 name the phases a plugin can run in and the limits that
//! apply to each. This module holds the shared vocabulary; enforcement lives in
//! the worker (MOR-19 task 11).

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{HookTriggers, Lua, VmState};

/// The Lua memory limit for one plugin (`plugin.md` §14).
pub(crate) const MEMORY_LIMIT_BYTES: usize = 64 * 1024 * 1024;

/// How often the instruction hook fires.
pub(crate) const HOOK_INTERVAL: u32 = 10_000;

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

/// Enabled phase limits. MOR-19 defines only `Load`; MOR-20/21 add rows.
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
];

/// The limits for `phase`, or `None` when the phase is not enabled yet.
pub(crate) fn limits_for(phase: Phase) -> Option<PhaseLimits> {
    PHASE_LIMITS
        .iter()
        .find(|(enabled, _)| *enabled == phase)
        .map(|(_, limits)| *limits)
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
                            .filter(|deadline| Instant::now() >= *deadline)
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
    fn matches_uses_the_documented_budget() {
        let limits = limits_for(Phase::Matches).expect("matches has a row");
        assert_eq!(limits.instructions, Some(1_000_000));
        assert_eq!(limits.wall_clock, Some(Duration::from_millis(10)));
    }

    #[test]
    fn budget_kinds_are_readable() {
        assert_eq!(BudgetKind::Instructions.to_string(), "instructions");
        assert_eq!(BudgetKind::WallClock.to_string(), "wall clock");
        assert_eq!(BudgetKind::Memory.to_string(), "memory");
    }
}
