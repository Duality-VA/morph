//! Worker-side render pacing and request selection (design S1, S2, S7).
//!
//! The Runtime has no timer, so the worker parks a `Render` that is not due and
//! supersedes an older parked one when a newer arrives. This module holds the
//! pure decisions, so they can be tested with a fake clock and generated queues.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::instance::ViewInstanceId;
use crate::protocol::{Queued, Request, Seq};

/// The minimum spacing between two `render` call starts for one instance.
pub(crate) const RENDER_SPACING: Duration = Duration::from_millis(100);

/// Picks the next queued request (design S7).
///
/// `Shutdown` wins regardless of arrival. Otherwise the oldest Interactive or
/// Control request wins, and Background only when neither is queued. A parked
/// Render is pushed back with its original arrival, so every rule sees it as an
/// Interactive request that arrived when it did.
pub(crate) fn next_request(queue: &mut VecDeque<Queued>) -> Option<Queued> {
    let shutdown = queue
        .iter()
        .enumerate()
        .filter(|(_, queued)| matches!(&queued.envelope.request, Request::Shutdown))
        .min_by_key(|(_, queued)| queued.arrival)
        .map(|(index, _)| index);
    let index = shutdown.or_else(|| {
        queue
            .iter()
            .enumerate()
            .min_by_key(|(_, queued)| (queued.class.priority(), queued.arrival))
            .map(|(index, _)| index)
    })?;
    queue.remove(index)
}

/// Answers every queued Render that a newer queued Render for the same
/// View_Instance supersedes, without running Lua (R6.6). Returns the
/// superseded requests in queue order; only the Render with the highest
/// Sequence_Number stays queued.
pub(crate) fn collapse_renders(queue: &mut VecDeque<Queued>) -> Vec<Queued> {
    let mut newest: std::collections::HashMap<ViewInstanceId, Seq> =
        std::collections::HashMap::new();
    for queued in queue.iter() {
        if let Request::Render(request) = &queued.envelope.request
            && newest
                .get(&request.instance)
                .is_none_or(|seq| queued.envelope.seq > *seq)
        {
            newest.insert(request.instance, queued.envelope.seq);
        }
    }
    let mut superseded = Vec::new();
    let mut index = 0;
    while index < queue.len() {
        let drop = match &queue[index].envelope.request {
            Request::Render(request) => newest
                .get(&request.instance)
                .is_some_and(|seq| queue[index].envelope.seq < *seq),
            _ => false,
        };
        if drop {
            let Some(queued) = queue.remove(index) else {
                index += 1;
                continue;
            };
            superseded.push(queued);
        } else {
            index += 1;
        }
    }
    superseded
}

/// When a Render for one instance becomes due.
pub(crate) fn due_at(last_start: Option<Instant>, spacing: Duration, now: Instant) -> Instant {
    match last_start {
        Some(start) => start + spacing,
        None => now,
    }
}

/// Whether a Render may start now.
pub(crate) fn is_due(last_start: Option<Instant>, spacing: Duration, now: Instant) -> bool {
    now >= due_at(last_start, spacing, now)
}

/// The spacing for this worker: the constant, or the test override.
pub(crate) fn spacing(override_spacing: Option<Duration>) -> Duration {
    override_spacing.unwrap_or(RENDER_SPACING)
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, VecDeque};

    use proptest::prelude::*;
    use view_model::action::{Action, ActionKey, ActionValue};

    use super::*;
    use crate::bridge::LocationSnapshot;
    use crate::instance::ViewInstanceId;
    use crate::protocol::{
        Envelope, InitRequest, MatchesRequest, RenderRequest, RequestClass, ScrapeBatch, Seq,
        UpdateRequest,
    };
    use crate::session::{LocationSessionId, SessionId};

    #[test]
    fn the_first_render_is_due_at_once() {
        let now = Instant::now();
        assert!(is_due(None, RENDER_SPACING, now));
        assert_eq!(due_at(None, RENDER_SPACING, now), now);
    }

    #[test]
    fn a_second_render_waits_for_the_spacing() {
        let now = Instant::now();
        assert!(!is_due(Some(now), RENDER_SPACING, now));
        assert!(is_due(Some(now), RENDER_SPACING, now + RENDER_SPACING));
    }

    fn address() -> crate::view::ViewAddress {
        crate::view::ViewAddress::new(
            crate::manifest::PluginId::from_validated("p".to_owned()),
            crate::view::ViewId::parse("v").expect("valid view id"),
        )
    }

    fn action() -> Action {
        let mut fields = BTreeMap::new();
        fields.insert(
            ActionKey::Name("type".to_owned()),
            ActionValue::String("test".to_owned()),
        );
        Action::new(fields).expect("valid action")
    }

    /// Builds one request of the eight kinds. `kind` is 0..8.
    fn request(kind: usize) -> Request {
        match kind {
            0 => Request::Load,
            1 => Request::Matches(MatchesRequest {
                session: LocationSessionId::new(1),
                location: LocationSnapshot {
                    id: SessionId::new("e1"),
                    name: "d".to_owned(),
                    display_path: "/d".to_owned(),
                },
                sample: Vec::new(),
            }),
            2 => Request::Init(InitRequest {
                instance: ViewInstanceId::default(),
                address: address(),
                location: LocationSnapshot {
                    id: SessionId::new("e1"),
                    name: "d".to_owned(),
                    display_path: "/d".to_owned(),
                },
                sample: Vec::new(),
            }),
            3 => Request::Render(RenderRequest {
                instance: ViewInstanceId::default(),
            }),
            4 => Request::Update(UpdateRequest {
                instance: ViewInstanceId::default(),
                action: action(),
            }),
            5 => Request::Scrape(ScrapeBatch {
                instance: ViewInstanceId::default(),
                items: Vec::new(),
                consecutive_failures: 0,
                runs_left: 5_000,
            }),
            6 => Request::Reload,
            _ => Request::Shutdown,
        }
    }

    fn queued(kind: usize, arrival: u64) -> Queued {
        let request = request(kind);
        Queued {
            arrival,
            class: RequestClass::of(&request),
            envelope: Envelope {
                seq: Seq::new(arrival + 1),
                request,
            },
        }
    }

    fn expected(queue: &VecDeque<Queued>) -> u64 {
        if let Some(shutdown) = queue
            .iter()
            .filter(|queued| matches!(&queued.envelope.request, Request::Shutdown))
            .map(|queued| queued.arrival)
            .min()
        {
            return shutdown;
        }
        let mut foreground = queue
            .iter()
            .filter(|queued| queued.class != RequestClass::Background)
            .map(|queued| queued.arrival);
        if let Some(arrival) = foreground.next() {
            return foreground.fold(arrival, u64::min);
        }
        queue
            .iter()
            .map(|queued| queued.arrival)
            .min()
            .expect("non-empty")
    }

    #[test]
    fn shutdown_wins_even_when_it_arrived_later() {
        let mut queue = VecDeque::from([queued(0, 0), queued(1, 1), queued(5, 2), queued(7, 3)]);
        assert!(matches!(
            next_request(&mut queue).expect("pick").envelope.request,
            Request::Shutdown
        ));
    }

    #[test]
    fn foreground_runs_before_background_and_keeps_one_fifo() {
        let mut queue = VecDeque::from([queued(5, 0), queued(6, 1), queued(3, 2)]);
        assert!(matches!(
            next_request(&mut queue).expect("pick").envelope.request,
            Request::Reload
        ));
        assert!(matches!(
            next_request(&mut queue).expect("pick").envelope.request,
            Request::Render(_)
        ));
        assert!(matches!(
            next_request(&mut queue).expect("pick").envelope.request,
            Request::Scrape(_)
        ));
    }

    fn render_for(instance: u64, seq: u64, arrival: u64) -> Queued {
        Queued {
            arrival,
            class: RequestClass::Interactive,
            envelope: Envelope {
                seq: Seq::new(seq),
                request: Request::Render(RenderRequest {
                    instance: ViewInstanceId::test_id(instance),
                }),
            },
        }
    }

    #[test]
    fn only_the_newest_queued_render_survives_per_instance() {
        let mut queue = VecDeque::from([
            render_for(1, 10, 0),
            queued(4, 1),
            render_for(1, 12, 2),
            render_for(2, 11, 3),
            render_for(1, 11, 4),
        ]);
        let superseded = collapse_renders(&mut queue);
        assert_eq!(
            superseded
                .iter()
                .map(|queued| queued.envelope.seq.get())
                .collect::<Vec<_>>(),
            vec![10, 11],
            "the two older renders of instance 1 are superseded in queue order"
        );
        let remaining: Vec<(u64, u64)> = queue
            .iter()
            .filter_map(|queued| match &queued.envelope.request {
                Request::Render(request) => {
                    Some((request.instance.get(), queued.envelope.seq.get()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            remaining,
            vec![(1, 12), (2, 11)],
            "the newest render per instance stays, other requests untouched"
        );
        assert_eq!(queue.len(), 3, "the Update was left alone");
    }

    // Feature: plugin-render-actions-scrapers, Property 12: The worker never starts Background work while foreground work waits
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn the_scheduler_keeps_the_priority_rules(kinds in proptest::collection::vec(0_usize..8, 0..16)) {
            let mut queue: VecDeque<Queued> = kinds
                .iter()
                .enumerate()
                .map(|(arrival, kind)| queued(*kind, arrival as u64))
                .collect();
            let mut picked = 0_usize;
            while !queue.is_empty() {
                let expected = expected(&queue);
                let Some(request) = next_request(&mut queue) else {
                    break;
                };
                prop_assert_eq!(request.arrival, expected);
                picked += 1;
            }
            prop_assert_eq!(picked, kinds.len());
        }
    }

    // Feature: plugin-render-actions-scrapers, Property 11: Render pacing keeps the rate
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn render_starts_stay_at_least_the_spacing_apart(
            gaps in proptest::collection::vec(0_u64..250, 1..20),
            spacing_ms in 10_u64..200,
        ) {
            let spacing = Duration::from_millis(spacing_ms);
            let mut now = Instant::now();
            let mut last: Option<Instant> = None;
            for gap in gaps {
                now += Duration::from_millis(gap);
                let due = due_at(last, spacing, now);
                let start = now.max(due);
                if let Some(previous) = last {
                    prop_assert!(start.duration_since(previous) >= spacing);
                }
                last = Some(start);
            }
        }
    }
}
