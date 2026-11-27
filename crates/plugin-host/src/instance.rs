//! View_Instance identity and the Runtime-side lifecycle decisions.
//!
//! Why this file exists: whether to start, render, fail or ignore an answer is
//! plain bookkeeping that must be testable without a worker or a Lua state.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::protocol::Seq;
use crate::session::LocationSessionId;
use crate::view::ViewAddress;

/// One View_Instance. Never reused within a Runtime (Requirement 5.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewInstanceId(u64);

impl ViewInstanceId {
    /// The underlying number.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// Issues fresh View_Instance_Ids.
#[derive(Debug, Default)]
pub(crate) struct InstanceIds {
    next: AtomicU64,
}

impl InstanceIds {
    /// A new id, never issued before by this Runtime.
    pub(crate) fn issue(&self) -> ViewInstanceId {
        ViewInstanceId(self.next.fetch_add(1, Ordering::SeqCst) + 1)
    }
}

/// Where an instance is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InstancePhase {
    /// Data_Withheld holds; nothing is sent.
    Waiting,
    /// `Init` was sent and has not answered.
    Initialising,
    /// `Init` answered; Renders and Updates may run.
    Ready,
    /// A failure; only an end or a reload changes this.
    Failed,
}

/// The render bookkeeping of one instance.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RenderState {
    /// A Render sent and not answered.
    pub(crate) outstanding: Option<Seq>,
    /// A change arrived while `outstanding` was set.
    pub(crate) dirty: bool,
    /// The Render_Id actions must name.
    pub(crate) last_reported: Option<Seq>,
    /// Whether the first ViewNode has been reported.
    pub(crate) first_reported: bool,
}

impl RenderState {
    /// Records a change and returns whether a Render should go now.
    pub(crate) fn on_change(&mut self) -> bool {
        if self.outstanding.is_some() {
            self.dirty = true;
            false
        } else {
            true
        }
    }

    /// Records a Render was sent.
    pub(crate) fn sent(&mut self, seq: Seq) {
        self.outstanding = Some(seq);
    }

    /// Applies a Rendered answer; returns whether to report it and whether to
    /// send another Render at once.
    pub(crate) fn rendered(&mut self, seq: Seq) -> RenderedAnswer {
        if self.outstanding != Some(seq) {
            return RenderedAnswer::Discard;
        }
        self.outstanding = None;
        let newer = self.last_reported.is_none_or(|last| seq > last);
        if newer {
            self.last_reported = Some(seq);
        }
        let first = !self.first_reported;
        if newer {
            self.first_reported = true;
        }
        let send_next = self.dirty;
        self.dirty = false;
        if newer {
            RenderedAnswer::Report { send_next, first }
        } else {
            RenderedAnswer::Discard
        }
    }
}

/// What to do with a Rendered answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RenderedAnswer {
    /// Report the node (and maybe render again).
    Report {
        /// Send another Render because a change arrived.
        send_next: bool,
        /// This is the first ViewNode of the instance.
        first: bool,
    },
    /// An answer for an older or replaced Render.
    Discard,
}

/// One View_Instance as the Runtime tracks it.
#[derive(Debug)]
pub(crate) struct InstanceState {
    pub(crate) id: ViewInstanceId,
    pub(crate) address: ViewAddress,
    pub(crate) session: LocationSessionId,
    pub(crate) phase: InstancePhase,
    pub(crate) render: RenderState,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) no_update_logged: bool,
    pub(crate) updates_outstanding: u32,
    pub(crate) scrape: Option<crate::scrape::ScrapeJob>,
}

impl InstanceState {
    /// Starts an instance in `Initialising` (or `Waiting` under Data_Withheld).
    pub(crate) fn new(
        id: ViewInstanceId,
        address: ViewAddress,
        session: LocationSessionId,
        withheld: bool,
        has_scraper: bool,
    ) -> Self {
        Self {
            id,
            address,
            session,
            phase: if withheld {
                InstancePhase::Waiting
            } else {
                InstancePhase::Initialising
            },
            render: RenderState::default(),
            no_update_logged: false,
            updates_outstanding: 0,
            scrape: if has_scraper {
                Some(crate::scrape::ScrapeJob::default())
            } else {
                None
            },
        }
    }

    /// Whether the instance accepts Renders and Updates.
    pub(crate) fn is_ready(&self) -> bool {
        self.phase == InstancePhase::Ready
    }

    /// Whether a failure stops further requests.
    pub(crate) fn is_failed(&self) -> bool {
        self.phase == InstancePhase::Failed
    }

    /// Marks the instance failed and stops its scrape job.
    pub(crate) fn fail(&mut self) {
        self.phase = InstancePhase::Failed;
        if let Some(scrape) = self.scrape.as_mut() {
            scrape.stop(crate::scrape::ScrapeStop::Failures);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addresses() -> ViewAddress {
        crate::view::test_view_address("notes", "cards").expect("address")
    }

    fn instance() -> InstanceState {
        InstanceState::new(
            ViewInstanceId(1),
            addresses(),
            LocationSessionId::new(1),
            false,
            false,
        )
    }

    #[test]
    fn ids_are_never_reused() {
        let ids = InstanceIds::default();
        let first = ids.issue();
        let second = ids.issue();
        assert_ne!(first, second);
        assert!(first < second);
    }

    #[test]
    fn a_change_while_a_render_is_outstanding_sets_the_dirty_flag() {
        let mut state = RenderState::default();
        assert!(state.on_change());
        state.sent(Seq::new(7));
        assert!(!state.on_change());
        assert!(state.dirty);

        assert_eq!(
            state.rendered(Seq::new(7)),
            RenderedAnswer::Report {
                send_next: true,
                first: true
            }
        );
        assert_eq!(state.last_reported, Some(Seq::new(7)));
    }

    #[test]
    fn an_older_render_is_discarded() {
        let mut state = RenderState::default();
        state.sent(Seq::new(8));
        assert_eq!(
            state.rendered(Seq::new(8)),
            RenderedAnswer::Report {
                send_next: false,
                first: true
            }
        );
        state.sent(Seq::new(9));
        assert_eq!(
            state.rendered(Seq::new(9)),
            RenderedAnswer::Report {
                send_next: false,
                first: false
            }
        );
        // A late answer for 8 is no longer outstanding.
        assert_eq!(state.rendered(Seq::new(8)), RenderedAnswer::Discard);
    }

    #[test]
    fn a_failed_instance_stops_accepting_requests() {
        let mut state = instance();
        assert!(!state.is_ready());
        state.phase = InstancePhase::Ready;
        assert!(state.is_ready());
        state.fail();
        assert!(state.is_failed());
        assert!(!state.is_ready());
    }
}
