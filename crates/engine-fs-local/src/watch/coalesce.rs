//! The `Coalescer`: merges raw OS notices into net changes.
//!
//! It is pure. Every method that depends on time takes `now` explicitly, and
//! the type reads no clock, does no I/O, and calls no platform. That is what
//! lets the merge rules be tested against synthetic `Instant`s and generated
//! input.
//!
//! The rules are the tables in `design.md` §8.3: each name's operations within
//! one window fold into "did it exist before" (first operation) and "does it
//! exist after" (last operation), and the two halves of one rename pair by key
//! across the whole window.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::time::Instant;

use crate::spi::{GoneReason, RawWatchEvent, RenameKey};
use crate::watch::timing::{WatchTiming, add};

/// Distinct names one window may hold before it is treated as an overflow.
///
/// A mass change is not worth merging one name at a time: the consumer has to
/// re-read the directory anyway.
pub(crate) const WINDOW_NAME_CAP: usize = 4096;

/// Which label an upsert carries. Both are applied the same way by a consumer;
/// the label is a presentation hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpsertLabel {
    /// The entry did not exist before the window.
    Created,
    /// The entry existed before the window and still exists.
    Modified,
}

/// One merged result of a [`Flush`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NetChange {
    /// The name exists after the window; `label` says whether it is new.
    Upsert {
        /// The entry's own name.
        name: OsString,
        /// Presentation hint for the consumer.
        label: UpsertLabel,
    },
    /// The name existed before the window and is gone after it.
    Delete {
        /// The entry's own name.
        name: OsString,
    },
    /// The name moved from `from` to `to` within the watched directory.
    Rename {
        /// The name before the move.
        from: OsString,
        /// The name after the move.
        to: OsString,
    },
    /// The window was unreliable: the consumer must re-read the directory.
    Rescan,
}

/// What one window produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Flush {
    /// At most one net change per name, or exactly `[Rescan]`.
    pub(crate) changes: Vec<NetChange>,
    /// Set once any `WatchedGone` has been pushed, and never cleared.
    pub(crate) gone: Option<GoneReason>,
    /// Names whose operations were carried into the next window instead of
    /// being folded into this flush.
    pub(crate) carried: BTreeSet<OsString>,
}

impl Flush {
    /// Whether this flush is a rescan, in which case `changes` is exactly
    /// `[NetChange::Rescan]`.
    pub(crate) fn is_rescan(&self) -> bool {
        matches!(self.changes.as_slice(), [NetChange::Rescan])
    }
}

/// One operation on one name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Created,
    Modified,
    Removed,
    MovedFrom(RenameKey),
    MovedTo(RenameKey),
}

impl Op {
    /// Whether the operation implies the name existed before the window, when
    /// it is the name's first operation.
    fn existed_before(self) -> bool {
        matches!(self, Self::Modified | Self::Removed | Self::MovedFrom(_))
    }

    /// Whether the operation implies the name exists after the window, when it
    /// is the name's last operation.
    fn exists_after(self) -> bool {
        matches!(self, Self::Created | Self::Modified | Self::MovedTo(_))
    }
}

/// The operations on one name in the current window, in arrival order.
#[derive(Debug, Default)]
struct NameOps {
    ops: Vec<(Instant, Op)>,
}

/// Collects raw events into windows and merges each window into net changes.
///
/// One window opens with the first raw event after a flush. It is due when no
/// event has arrived for `debounce`, when it has been open for `max_latency`,
/// or at once when it holds an `Overflow`, a `WatchedGone`, or more than
/// [`WINDOW_NAME_CAP`] distinct names.
#[derive(Debug)]
pub(crate) struct Coalescer {
    timing: WatchTiming,
    /// Every name touched in the open window, plus names carried over from the
    /// previous flush.
    names: BTreeMap<OsString, NameOps>,
    /// Arrival of the first event of the open window.
    start: Option<Instant>,
    /// Arrival of the most recent event of the open window.
    last: Option<Instant>,
    /// The earliest time at which the window became due at once.
    due: Option<Instant>,
    overflowed: bool,
    too_many_names: bool,
    gone: Option<GoneReason>,
}

impl Coalescer {
    /// A coalescer with no window open.
    pub(crate) fn new(timing: WatchTiming) -> Self {
        Self {
            timing,
            names: BTreeMap::new(),
            start: None,
            last: None,
            due: None,
            overflowed: false,
            too_many_names: false,
            gone: None,
        }
    }

    /// Adds raw events that arrived at `now`.
    ///
    /// An empty batch (the result of a timeout or a wake-up) opens no window.
    /// The `Overflow` and `WatchedGone` flags are sticky until the next flush.
    pub(crate) fn push(&mut self, now: Instant, events: impl IntoIterator<Item = RawWatchEvent>) {
        for event in events {
            match event {
                RawWatchEvent::Overflow => {
                    self.overflowed = true;
                    self.mark_due(now);
                }
                RawWatchEvent::WatchedGone { reason } => {
                    self.gone.get_or_insert(reason);
                    self.mark_due(now);
                }
                named => {
                    let (name, op) = match named {
                        RawWatchEvent::Created { name } => (name, Op::Created),
                        RawWatchEvent::Modified { name } => (name, Op::Modified),
                        RawWatchEvent::Removed { name } => (name, Op::Removed),
                        RawWatchEvent::MovedFrom { name, key } => (name, Op::MovedFrom(key)),
                        RawWatchEvent::MovedTo { name, key } => (name, Op::MovedTo(key)),
                        // Handled above.
                        RawWatchEvent::Overflow | RawWatchEvent::WatchedGone { .. } => continue,
                    };
                    self.open(now);
                    self.record(now, name, op);
                }
            }
        }
    }

    /// When the open window becomes due, or `None` when nothing is pending.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        let window = match (self.start, self.last) {
            (Some(start), Some(last)) => {
                let quiet = add(last, self.timing.debounce);
                let cap = add(start, self.timing.max_latency);
                Some(quiet.min(cap))
            }
            _ => None,
        };
        match (window, self.due) {
            (Some(quiet_or_cap), Some(now)) => Some(quiet_or_cap.min(now)),
            (only, none) => only.or(none),
        }
    }

    /// Whether the open window is due at `now`.
    pub(crate) fn is_due(&self, now: Instant) -> bool {
        self.deadline().is_some_and(|deadline| now >= deadline)
    }

    /// Closes the window and produces its net changes.
    ///
    /// A window holding an `Overflow` or more than [`WINDOW_NAME_CAP`] distinct
    /// names becomes exactly `[Rescan]` and discards everything pending. A
    /// cap-forced flush carries a young, unpaired `MovedFrom` into the next
    /// window instead of reporting it as a removal.
    pub(crate) fn flush(&mut self, now: Instant) -> Flush {
        let gone = self.gone;

        if self.overflowed || self.too_many_names {
            self.discard_window();
            return Flush {
                changes: vec![NetChange::Rescan],
                gone,
                carried: BTreeSet::new(),
            };
        }

        let cap_flush = self
            .start
            .is_some_and(|start| now >= add(start, self.timing.max_latency));
        let carried = if cap_flush {
            self.names_to_carry(now)
        } else {
            BTreeSet::new()
        };

        let changes = self.merge(&carried);

        self.names.retain(|name, _| carried.contains(name));
        self.due = None;
        if self.names.is_empty() {
            self.start = None;
            self.last = None;
        } else {
            // The carried operations wait one more debounce for their partner,
            // counted from this flush rather than from their old timestamps:
            // an old timestamp would make the new window due at once.
            //
            // The window's hard cap is anchored so that it lands on
            // `now + pair_grace`, not `now + max_latency`. A carried name can
            // no longer pair once the grace has passed, so a longer window only
            // delays delivering an event that is already too old to pair; with
            // the cap anchored at `now`, a steady stream of unrelated events
            // could keep the carried name waiting a whole `max_latency` past
            // the flush that carried it.
            let cap_reach = self
                .timing
                .max_latency
                .saturating_sub(self.timing.pair_grace);
            self.start = Some(now.checked_sub(cap_reach).unwrap_or(now));
            self.last = Some(now);
        }

        Flush {
            changes,
            gone,
            carried,
        }
    }

    /// Opens the window at `now` when nothing is pending, and moves its
    /// "most recent event" stamp.
    fn open(&mut self, now: Instant) {
        if self.start.is_none() {
            self.start = Some(now);
        }
        self.last = Some(now);
    }

    /// Records one operation, and treats a name past the cap as an overflow.
    fn record(&mut self, now: Instant, name: OsString, op: Op) {
        self.names.entry(name).or_default().ops.push((now, op));
        if self.names.len() > WINDOW_NAME_CAP {
            self.too_many_names = true;
            self.mark_due(now);
        }
    }

    /// Makes the window due at `now`, keeping the earliest such time.
    fn mark_due(&mut self, now: Instant) {
        self.due = Some(self.due.map_or(now, |due| due.min(now)));
    }

    /// Drops every pending operation and both flags, keeping `gone`.
    fn discard_window(&mut self) {
        self.names.clear();
        self.overflowed = false;
        self.too_many_names = false;
        self.start = None;
        self.last = None;
        self.due = None;
    }

    /// The names whose trailing `MovedFrom` is unpaired and young enough to
    /// wait one more window for its partner.
    fn names_to_carry(&self, now: Instant) -> BTreeSet<OsString> {
        let paired: HashSet<RenameKey> = self
            .names
            .values()
            .flat_map(|state| state.ops.iter())
            .filter_map(|(_, op)| match op {
                Op::MovedTo(key) => Some(*key),
                _ => None,
            })
            .collect();
        let young_after = now.checked_sub(self.timing.pair_grace);
        let mut carried = BTreeSet::new();
        for (name, state) in &self.names {
            let Some((arrived, Op::MovedFrom(key))) = state.ops.last() else {
                continue;
            };
            if paired.contains(key) {
                continue;
            }
            // A timestamp that cannot be placed before `young_after` is at
            // least as recent as the grace window allows, so it counts as
            // young.
            let young = young_after.is_none_or(|limit| *arrived > limit);
            if young {
                carried.insert(name.clone());
            }
        }
        carried
    }

    /// Folds one window into net changes, skipping `carried` names.
    fn merge(&self, carried: &BTreeSet<OsString>) -> Vec<NetChange> {
        // A pairing candidate is a name whose last operation is `MovedFrom`.
        let mut sources: HashMap<RenameKey, &OsString> = HashMap::new();
        for (name, state) in &self.names {
            if let Some((_, Op::MovedFrom(key))) = state.ops.last() {
                sources.entry(*key).or_insert(name);
            }
        }

        let mut pairs: Vec<(OsString, OsString)> = Vec::new();
        let mut consumed: BTreeSet<&OsString> = BTreeSet::new();
        for (name, state) in &self.names {
            let Some((_, Op::MovedTo(key))) = state.ops.first() else {
                continue;
            };
            let Some(&from) = sources.get(key) else {
                continue;
            };
            if from == name {
                continue;
            }
            // The destination must be new, and nothing but modifications may
            // follow its `MovedTo`.
            if !state.ops.iter().skip(1).all(|(_, op)| *op == Op::Modified) {
                continue;
            }
            // The source must have existed before the window.
            let Some(from_ops) = self.names.get(from).and_then(|s| s.ops.first()) else {
                continue;
            };
            if !from_ops.1.existed_before() {
                continue;
            }
            pairs.push((from.clone(), name.clone()));
            consumed.insert(from);
            consumed.insert(name);
            // A key pairs once: a second `MovedTo` with the same key would
            // otherwise produce a second rename from the same source, which
            // Property 3 forbids. Real platforms never reuse a key; `inject`
            // can.
            sources.remove(key);
        }
        pairs.sort();

        let mut changes: Vec<NetChange> = pairs
            .into_iter()
            .map(|(from, to)| NetChange::Rename { from, to })
            .collect();

        let mut deletes = Vec::new();
        let mut created = Vec::new();
        let mut modified = Vec::new();
        for (name, state) in &self.names {
            if carried.contains(name) || consumed.contains(name) {
                continue;
            }
            let before = state.ops.first().is_some_and(|(_, op)| op.existed_before());
            let after = state.ops.last().is_some_and(|(_, op)| op.exists_after());
            match (before, after) {
                (false, true) => created.push(name.clone()),
                (true, false) => deletes.push(name.clone()),
                (true, true) => modified.push(name.clone()),
                (false, false) => {}
            }
        }

        changes.extend(deletes.into_iter().map(|name| NetChange::Delete { name }));
        changes.extend(created.into_iter().map(|name| NetChange::Upsert {
            name,
            label: UpsertLabel::Created,
        }));
        changes.extend(modified.into_iter().map(|name| NetChange::Upsert {
            name,
            label: UpsertLabel::Modified,
        }));
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::LocalFsConfig;
    use std::time::Duration;

    fn timing_ms(debounce_ms: u64) -> WatchTiming {
        WatchTiming::new(Some(debounce_ms), &LocalFsConfig::default())
    }

    fn base() -> Instant {
        Instant::now()
    }

    fn at(base: Instant, millis: u64) -> Instant {
        base + Duration::from_millis(millis)
    }

    /// The default test debounce: 100 ms, so `max_latency` is 1 s.
    fn timing() -> WatchTiming {
        timing_ms(100)
    }

    fn created(name: &str) -> RawWatchEvent {
        RawWatchEvent::Created { name: name.into() }
    }

    fn modified(name: &str) -> RawWatchEvent {
        RawWatchEvent::Modified { name: name.into() }
    }

    fn removed(name: &str) -> RawWatchEvent {
        RawWatchEvent::Removed { name: name.into() }
    }

    fn moved_from(name: &str, key: u64) -> RawWatchEvent {
        RawWatchEvent::MovedFrom {
            name: name.into(),
            key: RenameKey(key),
        }
    }

    fn moved_to(name: &str, key: u64) -> RawWatchEvent {
        RawWatchEvent::MovedTo {
            name: name.into(),
            key: RenameKey(key),
        }
    }

    fn delete(name: &str) -> NetChange {
        NetChange::Delete { name: name.into() }
    }

    fn upsert(name: &str, label: UpsertLabel) -> NetChange {
        NetChange::Upsert {
            name: name.into(),
            label,
        }
    }

    fn renamed(from: &str, to: &str) -> NetChange {
        NetChange::Rename {
            from: from.into(),
            to: to.into(),
        }
    }

    /// Pushes `events` into one window and flushes it at the quiet deadline.
    fn one_window(events: Vec<RawWatchEvent>) -> Flush {
        let start = base();
        let mut coalescer = Coalescer::new(timing());
        coalescer.push(start, events);
        coalescer.flush(at(start, 100))
    }

    // ---- the common-sequences table ----

    #[test]
    fn created_then_modified_twice_is_created() {
        assert_eq!(
            one_window(vec![created("a"), modified("a"), modified("a")]).changes,
            [upsert("a", UpsertLabel::Created)]
        );
    }

    #[test]
    fn fifty_modifications_are_one_modified() {
        let events = (0..50).map(|_| modified("a")).collect();
        assert_eq!(
            one_window(events).changes,
            [upsert("a", UpsertLabel::Modified)]
        );
    }

    #[test]
    fn created_then_removed_produces_nothing() {
        assert!(
            one_window(vec![created("a"), removed("a")])
                .changes
                .is_empty()
        );
    }

    #[test]
    fn modified_then_removed_is_removed() {
        assert_eq!(
            one_window(vec![modified("a"), removed("a")]).changes,
            [delete("a")]
        );
    }

    #[test]
    fn removed_then_created_is_modified() {
        assert_eq!(
            one_window(vec![removed("a"), created("a")]).changes,
            [upsert("a", UpsertLabel::Modified)]
        );
    }

    #[test]
    fn an_unpaired_moved_to_is_created() {
        assert_eq!(
            one_window(vec![moved_to("a", 1)]).changes,
            [upsert("a", UpsertLabel::Created)]
        );
    }

    #[test]
    fn an_unpaired_moved_from_is_removed() {
        assert_eq!(one_window(vec![moved_from("a", 1)]).changes, [delete("a")]);
    }

    #[test]
    fn an_overflow_anywhere_makes_the_window_a_rescan() {
        for position in 0..4 {
            let mut events = vec![created("a"), modified("b"), removed("c")];
            events.insert(position, RawWatchEvent::Overflow);
            let flush = one_window(events);
            assert_eq!(flush.changes, [NetChange::Rescan], "position {position}");
            assert!(flush.is_rescan());
        }
    }

    // ---- the rename table ----

    #[test]
    fn a_rename_pair_is_one_rename() {
        assert_eq!(
            one_window(vec![moved_from("a", 7), moved_to("b", 7)]).changes,
            [renamed("a", "b")]
        );
    }

    #[test]
    fn one_key_pairs_with_one_source_only() {
        // `inject` can hand out a duplicate key. The second destination must
        // not become a second rename from the same source (Property 3).
        assert_eq!(
            one_window(vec![moved_from("a", 7), moved_to("b", 7), moved_to("c", 7)]).changes,
            [renamed("a", "b"), upsert("c", UpsertLabel::Created)]
        );
    }

    #[test]
    fn a_rename_pair_with_a_later_modification_is_one_rename() {
        assert_eq!(
            one_window(vec![moved_from("a", 7), moved_to("b", 7), modified("b")]).changes,
            [renamed("a", "b")]
        );
    }

    #[test]
    fn a_rename_pair_whose_destination_is_removed_removes_the_source() {
        assert_eq!(
            one_window(vec![moved_from("a", 7), moved_to("b", 7), removed("b")]).changes,
            [delete("a")]
        );
    }

    #[test]
    fn chained_renames_decompose_into_delete_and_create() {
        assert_eq!(
            one_window(vec![
                moved_from("a", 7),
                moved_to("b", 7),
                moved_from("b", 8),
                moved_to("c", 8),
            ])
            .changes,
            [delete("a"), upsert("c", UpsertLabel::Created)]
        );
    }

    #[test]
    fn an_atomic_save_creates_the_target_when_the_platform_reports_no_removal() {
        assert_eq!(
            one_window(vec![
                created("tmp"),
                modified("tmp"),
                moved_from("tmp", 7),
                moved_to("target", 7),
            ])
            .changes,
            [upsert("target", UpsertLabel::Created)]
        );
    }

    #[test]
    fn an_atomic_save_modifies_the_target_when_the_platform_reports_the_removal() {
        assert_eq!(
            one_window(vec![
                removed("target"),
                created("tmp"),
                modified("tmp"),
                moved_from("tmp", 7),
                moved_to("target", 7),
            ])
            .changes,
            [upsert("target", UpsertLabel::Modified)]
        );
    }

    #[test]
    fn a_rename_of_a_name_delivered_in_an_earlier_window_is_a_rename() {
        let start = base();
        let mut coalescer = Coalescer::new(timing());
        coalescer.push(start, [created("tmp")]);
        let first = coalescer.flush(at(start, 100));
        assert_eq!(first.changes, [upsert("tmp", UpsertLabel::Created)]);

        coalescer.push(
            at(start, 200),
            [moved_from("tmp", 7), moved_to("target", 7)],
        );
        let second = coalescer.flush(at(start, 400));
        assert_eq!(second.changes, [renamed("tmp", "target")]);
    }

    // ---- output order ----

    #[test]
    fn output_is_ordered_renames_deletes_created_modified() {
        let flush = one_window(vec![
            modified("m"),
            created("c"),
            removed("d"),
            created("tmp"),
            removed("tmp"),
            moved_from("z", 2),
            moved_to("y", 2),
            moved_from("a", 1),
            moved_to("b", 1),
            modified("tmp"),
        ]);
        assert_eq!(
            flush.changes,
            [
                renamed("a", "b"),
                renamed("z", "y"),
                delete("d"),
                upsert("c", UpsertLabel::Created),
                upsert("tmp", UpsertLabel::Created),
                upsert("m", UpsertLabel::Modified),
            ]
        );
    }

    // ---- deadlines ----

    #[test]
    fn an_empty_coalescer_has_no_deadline_and_is_not_due() {
        let coalescer = Coalescer::new(timing());
        assert_eq!(coalescer.deadline(), None);
        assert!(!coalescer.is_due(base()));
    }

    #[test]
    fn one_push_is_due_one_debounce_later() {
        let start = base();
        let mut coalescer = Coalescer::new(timing());
        coalescer.push(start, [created("a")]);
        assert_eq!(coalescer.deadline(), Some(at(start, 100)));
        assert!(!coalescer.is_due(at(start, 99)));
        assert!(coalescer.is_due(at(start, 100)));
    }

    #[test]
    fn a_push_of_an_empty_batch_opens_no_window() {
        let start = base();
        let mut coalescer = Coalescer::new(timing());
        coalescer.push(start, []);
        assert_eq!(coalescer.deadline(), None);
        assert!(!coalescer.is_due(at(start, 1000)));
        assert!(coalescer.flush(at(start, 1000)).changes.is_empty());
    }

    #[test]
    fn continuous_pushes_stay_due_at_the_cap() {
        let start = base();
        let mut coalescer = Coalescer::new(timing());
        for step in 0..=20 {
            coalescer.push(at(start, step * 50), [modified("a")]);
        }
        assert_eq!(coalescer.deadline(), Some(at(start, 1000)));
        assert!(!coalescer.is_due(at(start, 999)));
        assert!(coalescer.is_due(at(start, 1000)));
    }

    #[test]
    fn an_overflow_or_watched_gone_is_due_at_once() {
        let start = base();
        for event in [
            RawWatchEvent::Overflow,
            RawWatchEvent::WatchedGone {
                reason: GoneReason::Deleted,
            },
        ] {
            let mut coalescer = Coalescer::new(timing());
            coalescer.push(at(start, 250), [event.clone()]);
            assert_eq!(coalescer.deadline(), Some(at(start, 250)), "{event:?}");
            assert!(coalescer.is_due(at(start, 250)), "{event:?}");
        }
    }

    #[test]
    fn a_watched_gone_flush_reports_gone_once_and_keeps_it() {
        let start = base();
        let mut coalescer = Coalescer::new(timing());
        coalescer.push(
            start,
            [RawWatchEvent::WatchedGone {
                reason: GoneReason::Moved,
            }],
        );
        // `WatchedGone` alone carries no net changes: the pump delivers the
        // final `RescanRequired` itself, once.
        let first = coalescer.flush(at(start, 0));
        assert!(first.changes.is_empty());
        assert_eq!(first.gone, Some(GoneReason::Moved));
        let second = coalescer.flush(at(start, 100));
        assert!(second.changes.is_empty());
        assert_eq!(second.gone, Some(GoneReason::Moved));
    }

    #[test]
    fn an_overflow_and_a_watched_gone_flush_as_a_rescan_with_gone_set() {
        let flush = one_window(vec![
            RawWatchEvent::Overflow,
            RawWatchEvent::WatchedGone {
                reason: GoneReason::Deleted,
            },
            created("a"),
        ]);
        assert_eq!(flush.changes, [NetChange::Rescan]);
        assert_eq!(flush.gone, Some(GoneReason::Deleted));
    }

    #[test]
    fn exactly_the_name_cap_is_not_a_rescan_but_one_more_name_is() {
        let events: Vec<RawWatchEvent> = (0..WINDOW_NAME_CAP)
            .map(|i| created(&format!("n{i:05}")))
            .collect();
        let flush = one_window(events);
        assert!(!flush.is_rescan());
        assert_eq!(flush.changes.len(), WINDOW_NAME_CAP);

        let mut events: Vec<RawWatchEvent> = (0..WINDOW_NAME_CAP)
            .map(|i| created(&format!("n{i:05}")))
            .collect();
        events.push(created("one-more"));
        assert!(one_window(events).is_rescan());
    }

    #[test]
    fn a_cap_flush_carries_a_young_unpaired_move_and_keeps_a_deadline() {
        let start = base();
        let mut coalescer = Coalescer::new(timing());
        coalescer.push(start, [created("a")]);
        // The `MovedFrom` arrives 50 ms before the cap flush, well inside the
        // 100 ms grace.
        coalescer.push(at(start, 950), [moved_from("tmp", 7)]);
        let flush = coalescer.flush(at(start, 1000));
        assert_eq!(flush.changes, [upsert("a", UpsertLabel::Created)]);
        assert!(
            coalescer.deadline().is_some(),
            "a carried name must keep the window open"
        );

        // The partner arrives in the next window and pairs.
        coalescer.push(at(start, 1050), [moved_to("target", 7)]);
        let second = coalescer.flush(at(start, 1200));
        assert_eq!(second.changes, [renamed("tmp", "target")]);
    }

    #[test]
    fn a_carried_move_cannot_be_postponed_past_its_grace() {
        let start = base();
        let mut coalescer = Coalescer::new(timing());
        coalescer.push(start, [created("a")]);
        coalescer.push(at(start, 950), [moved_from("tmp", 7)]);
        // Cap flush: `tmp` is young and unpaired, so it is carried.
        let flush = coalescer.flush(at(start, 1000));
        assert_eq!(flush.carried.len(), 1, "the unpaired move is carried");

        // A steady stream of unrelated events keeps `last` fresh, so the quiet
        // deadline never binds and only the hard cap decides. A carried name
        // can no longer pair after `pair_grace`, so the window must be due by
        // then; tying the cap to `now + max_latency` postpones an event that is
        // already too old to pair.
        for step in 1..=9 {
            coalescer.push(at(start, 1000 + step * 100), [created("b")]);
        }
        let deadline = coalescer.deadline().expect("the carried name is pending");
        assert!(
            deadline <= at(start, 1100),
            "a carried name waited past its grace: due at {deadline:?}, expected no later than {:?}",
            at(start, 1100)
        );
    }

    #[test]
    fn an_old_unpaired_move_is_not_carried() {
        let start = base();
        let mut coalescer = Coalescer::new(timing());
        coalescer.push(start, [moved_from("tmp", 7)]);
        let flush = coalescer.flush(at(start, 1000));
        assert_eq!(flush.changes, [delete("tmp")]);
        assert_eq!(coalescer.deadline(), None);
    }

    #[test]
    fn a_paired_move_is_not_carried() {
        let start = base();
        let mut coalescer = Coalescer::new(timing());
        coalescer.push(start, [created("a")]);
        coalescer.push(
            at(start, 950),
            [moved_from("tmp", 7), moved_to("target", 7)],
        );
        let flush = coalescer.flush(at(start, 1000));
        assert_eq!(
            flush.changes,
            [renamed("tmp", "target"), upsert("a", UpsertLabel::Created)]
        );
        assert_eq!(coalescer.deadline(), None);
    }

    #[test]
    fn a_rescan_discards_every_pending_operation() {
        let start = base();
        let mut coalescer = Coalescer::new(timing());
        coalescer.push(start, [created("a"), modified("b")]);
        coalescer.push(at(start, 10), [RawWatchEvent::Overflow]);
        let flush = coalescer.flush(at(start, 10));
        assert_eq!(flush.changes, [NetChange::Rescan]);
        // Nothing is pending any more: the next window opens from scratch.
        assert_eq!(coalescer.deadline(), None);
        coalescer.push(at(start, 20), [created("c")]);
        assert_eq!(
            coalescer.flush(at(start, 120)).changes,
            [upsert("c", UpsertLabel::Created)]
        );
    }

    // ------------------------------------------------------------------
    // Property tests
    // ------------------------------------------------------------------
    //
    // The generator below builds a model of a watched directory, turns valid
    // model operations into raw events, splits them into arrival batches with
    // gaps, and replays the batches into the `Coalescer` with synthetic time.
    // One base `Instant` is taken per case; every later instant is that base
    // plus a generated offset, so nothing sleeps and no clock is read.

    use proptest::collection::vec as prop_vec;
    use proptest::prelude::*;

    /// The name pool: 24 distinct names, drawn from for the initial set.
    const POOL: usize = 24;

    fn pool_name(index: usize) -> OsString {
        format!("n{index:02}").into()
    }

    /// A generated watch history.
    #[derive(Debug, Clone)]
    struct Scenario {
        /// Bitmask of the names present before any operation.
        initial: u32,
        /// `(millisecond offset from the base, event)` in arrival order.
        raw: Vec<(u64, RawWatchEvent)>,
        /// The model state after each raw event, as a bitmask.
        after: Vec<u32>,
        /// Arrival batch sizes, cycled.
        batches: Vec<usize>,
        /// Gap in milliseconds between consecutive batches.
        gaps: Vec<u64>,
        debounce_ms: u64,
    }

    impl Scenario {
        fn timing(&self) -> WatchTiming {
            timing_ms(self.debounce_ms)
        }

        fn max_latency_ms(&self) -> u64 {
            self.debounce_ms.saturating_mul(10)
        }
    }

    fn name_mask(mask: u32, present: bool) -> Vec<usize> {
        (0..POOL)
            .filter(|i| ((mask >> i) & 1 == 1) == present)
            .collect()
    }

    /// Turns generated intents into a valid history: each intent may only touch
    /// names the model has, so no operation is ever invalid.
    #[allow(clippy::too_many_arguments)]
    fn build_scenario(
        initial_bits: u32,
        intents: Vec<(u8, u16, u16)>,
        batches: Vec<usize>,
        gaps: Vec<u64>,
        debounce_ms: u64,
        key_seed: u64,
    ) -> Scenario {
        // At most 16 initial names, chosen from the pool in order.
        let mut initial = 0u32;
        let mut chosen = 0usize;
        for index in 0..POOL {
            if initial_bits >> index & 1 == 1 && chosen < 16 {
                initial |= 1 << index;
                chosen += 1;
            }
        }

        let mut present = initial;
        let mut raw: Vec<(u64, RawWatchEvent)> = Vec::new();
        let mut after: Vec<u32> = Vec::new();
        let mut next_key = key_seed | 1;

        for (kind, x, y) in intents {
            let here = name_mask(present, true);
            let absent = name_mask(present, false);
            let pick = |list: &[usize], index: u16| list[index as usize % list.len()];
            let mut events: Vec<RawWatchEvent> = Vec::new();
            match kind {
                0 if !absent.is_empty() => {
                    let name = pick(&absent, x);
                    present |= 1 << name;
                    events.push(RawWatchEvent::Created {
                        name: pool_name(name),
                    });
                }
                1 if !here.is_empty() => {
                    let name = pick(&here, x);
                    events.push(RawWatchEvent::Modified {
                        name: pool_name(name),
                    });
                }
                2 if !here.is_empty() => {
                    let name = pick(&here, x);
                    present &= !(1 << name);
                    events.push(RawWatchEvent::Removed {
                        name: pool_name(name),
                    });
                }
                3 if !here.is_empty() && !absent.is_empty() => {
                    let from = pick(&here, x);
                    let to = pick(&absent, y);
                    present &= !(1 << from);
                    present |= 1 << to;
                    let key = RenameKey(next_key);
                    next_key = next_key.wrapping_add(1).max(1);
                    events.push(RawWatchEvent::MovedFrom {
                        name: pool_name(from),
                        key,
                    });
                    events.push(RawWatchEvent::MovedTo {
                        name: pool_name(to),
                        key,
                    });
                }
                4 if here.len() >= 2 => {
                    let from = pick(&here, x);
                    let mut to = pick(&here, y);
                    if to == from {
                        to = pick(&here, x.wrapping_add(1));
                    }
                    if to != from {
                        present &= !(1 << from);
                        let key = RenameKey(next_key);
                        next_key = next_key.wrapping_add(1).max(1);
                        // A platform that reports the removal of the replaced
                        // target sends it before the `MovedTo`, which is the
                        // unambiguous form of "rename over an existing name"
                        // (Requirement 7.5). The no-removal form is exercised
                        // by the table tests, where the target stays present.
                        events.push(RawWatchEvent::Removed {
                            name: pool_name(to),
                        });
                        events.push(RawWatchEvent::MovedFrom {
                            name: pool_name(from),
                            key,
                        });
                        events.push(RawWatchEvent::MovedTo {
                            name: pool_name(to),
                            key,
                        });
                    }
                }
                5 if !here.is_empty() => {
                    let from = pick(&here, x);
                    present &= !(1 << from);
                    events.push(RawWatchEvent::MovedFrom {
                        name: pool_name(from),
                        key: RenameKey(next_key),
                    });
                    next_key = next_key.wrapping_add(1).max(1);
                }
                6 if !absent.is_empty() => {
                    let to = pick(&absent, x);
                    present |= 1 << to;
                    events.push(RawWatchEvent::MovedTo {
                        name: pool_name(to),
                        key: RenameKey(next_key),
                    });
                    next_key = next_key.wrapping_add(1).max(1);
                }
                _ => {}
            }
            for event in events {
                raw.push((0, event));
                after.push(present);
            }
        }

        Scenario {
            initial,
            raw,
            after,
            batches,
            gaps,
            debounce_ms,
        }
    }

    fn scenario_strategy() -> impl Strategy<Value = Scenario> {
        (
            any::<u32>(),
            prop_vec((0u8..7, any::<u16>(), any::<u16>()), 0..=64),
            prop_vec(1usize..=16, 1..=8),
            prop_vec(0u64..=40_000, 1..=8),
            10u64..=2000,
            any::<u64>(),
        )
            .prop_map(|(initial, intents, batches, gaps, debounce, key_seed)| {
                build_scenario(initial, intents, batches, gaps, debounce, key_seed)
            })
    }

    /// One recorded flush.
    #[derive(Debug)]
    struct Recorded {
        at_ms: u64,
        changes: Vec<NetChange>,
        /// Raw-event indices folded into this flush, including operations that
        /// were carried into it from an earlier flush.
        events: Vec<usize>,
    }

    /// The name a raw event is about, when it has one.
    fn raw_name(event: &RawWatchEvent) -> Option<&OsString> {
        match event {
            RawWatchEvent::Created { name }
            | RawWatchEvent::Modified { name }
            | RawWatchEvent::Removed { name }
            | RawWatchEvent::MovedFrom { name, .. }
            | RawWatchEvent::MovedTo { name, .. } => Some(name),
            RawWatchEvent::Overflow | RawWatchEvent::WatchedGone { .. } => None,
        }
    }

    /// Replays a scenario and records every flush with synthetic time.
    ///
    /// Between two batches it flushes at every deadline the coalescer reports
    /// that falls before the next batch, exactly as the watch thread's
    /// `next_events(timeout = deadline)` does.
    fn replay(scenario: &Scenario) -> Vec<Recorded> {
        let base = Instant::now();
        let timing = scenario.timing();
        let mut coalescer = Coalescer::new(timing);
        let mut records = Vec::new();
        let mut at_ms = 0u64;
        let mut index = 0usize;
        // Raw indices per name that no flush has folded yet. A carried name
        // keeps its indices until the flush that finally folds them, so a
        // carried event is attributed to the flush that delivered it.
        let mut unfolded: BTreeMap<OsString, Vec<usize>> = BTreeMap::new();
        let mut batch_cursor = 0usize;

        fn record(
            coalescer: &mut Coalescer,
            records: &mut Vec<Recorded>,
            unfolded: &mut BTreeMap<OsString, Vec<usize>>,
            at_ms: u64,
            base: Instant,
        ) {
            let flush = coalescer.flush(base + Duration::from_millis(at_ms));
            let mut events = Vec::new();
            let mut keep = BTreeMap::new();
            for (name, indices) in std::mem::take(unfolded) {
                if flush.carried.contains(&name) {
                    keep.insert(name, indices);
                } else {
                    events.extend(indices);
                }
            }
            *unfolded = keep;
            events.sort_unstable();
            records.push(Recorded {
                at_ms,
                changes: flush.changes,
                events,
            });
        }

        while index < scenario.raw.len() {
            let size = scenario.batches[batch_cursor % scenario.batches.len()];
            batch_cursor += 1;
            let gap = scenario.gaps[batch_cursor % scenario.gaps.len()];
            let next = at_ms.saturating_add(gap.min(scenario.max_latency_ms().saturating_mul(2)));

            // Flush every deadline that falls before the batch arrives, the way
            // a `next_events` call with that timeout returns an empty vector.
            while let Some(deadline) = coalescer.deadline() {
                let deadline_ms = deadline.saturating_duration_since(base).as_millis() as u64;
                if deadline_ms >= next {
                    break;
                }
                record(
                    &mut coalescer,
                    &mut records,
                    &mut unfolded,
                    deadline_ms,
                    base,
                );
            }

            at_ms = next;
            let end = (index + size).min(scenario.raw.len());
            for (offset, (_, event)) in scenario.raw[index..end].iter().enumerate() {
                if let Some(name) = raw_name(event) {
                    unfolded
                        .entry(name.clone())
                        .or_default()
                        .push(index + offset);
                }
            }
            let events: Vec<RawWatchEvent> = scenario.raw[index..end]
                .iter()
                .map(|(_, event)| event.clone())
                .collect();
            coalescer.push(base + Duration::from_millis(at_ms), events);
            index = end;

            if coalescer.is_due(base + Duration::from_millis(at_ms)) {
                record(&mut coalescer, &mut records, &mut unfolded, at_ms, base);
            }
        }

        // Drain: flush as the coalescer itself asks, until nothing is pending.
        let mut guard = 0;
        while let Some(deadline) = coalescer.deadline() {
            guard += 1;
            assert!(guard < 8, "the coalescer never drained");
            let at_ms = deadline.saturating_duration_since(base).as_millis() as u64;
            record(&mut coalescer, &mut records, &mut unfolded, at_ms, base);
        }

        records
    }

    /// Applies net changes to a name set as name operations.
    fn apply_net(initial: u32, records: &[Recorded]) -> u32 {
        let mut names = initial;
        let index_of = |name: &OsString| -> usize {
            (0..POOL)
                .find(|i| pool_name(*i) == *name)
                .unwrap_or_else(|| panic!("unexpected name {name:?}"))
        };
        for record in records {
            for change in &record.changes {
                match change {
                    NetChange::Upsert { name, .. } => names |= 1 << index_of(name),
                    NetChange::Delete { name } => names &= !(1 << index_of(name)),
                    NetChange::Rename { from, to } => {
                        names &= !(1 << index_of(from));
                        names |= 1 << index_of(to);
                    }
                    NetChange::Rescan => panic!("the generated history never overflows"),
                }
            }
        }
        names
    }

    /// Applies raw events one by one, as the naive mapping does.
    fn apply_naive(scenario: &Scenario) -> u32 {
        let mut names = scenario.initial;
        let index_of = |name: &OsString| -> usize {
            (0..POOL)
                .find(|i| pool_name(*i) == *name)
                .unwrap_or_else(|| panic!("unexpected name {name:?}"))
        };
        for (_, event) in &scenario.raw {
            match event {
                RawWatchEvent::Created { name }
                | RawWatchEvent::Modified { name }
                | RawWatchEvent::MovedTo { name, .. } => names |= 1 << index_of(name),
                RawWatchEvent::Removed { name } | RawWatchEvent::MovedFrom { name, .. } => {
                    names &= !(1 << index_of(name));
                }
                RawWatchEvent::Overflow | RawWatchEvent::WatchedGone { .. } => {}
            }
        }
        names
    }

    /// The last raw event for `name` among `indices`.
    fn last_op(scenario: &Scenario, indices: &[usize], name: &OsString) -> Option<RawWatchEvent> {
        let mut found = None;
        for &index in indices {
            let (_, event) = &scenario.raw[index];
            let event_name = match event {
                RawWatchEvent::Created { name }
                | RawWatchEvent::Modified { name }
                | RawWatchEvent::Removed { name }
                | RawWatchEvent::MovedFrom { name, .. }
                | RawWatchEvent::MovedTo { name, .. } => name,
                RawWatchEvent::Overflow | RawWatchEvent::WatchedGone { .. } => continue,
            };
            if event_name == name {
                found = Some(event.clone());
            }
        }
        found
    }

    /// Whether a raw event, as the last operation on a name, implies the name
    /// exists at the end of the window.
    fn event_implies_present(event: &RawWatchEvent) -> bool {
        matches!(
            event,
            RawWatchEvent::Created { .. }
                | RawWatchEvent::Modified { .. }
                | RawWatchEvent::MovedTo { .. }
        )
    }

    /// The names touched by the raw events at `indices`.
    fn touched(scenario: &Scenario, indices: &[usize]) -> Vec<(usize, OsString)> {
        let mut seen = Vec::new();
        for &index in indices {
            let (_, event) = &scenario.raw[index];
            let name = match event {
                RawWatchEvent::Created { name }
                | RawWatchEvent::Modified { name }
                | RawWatchEvent::Removed { name }
                | RawWatchEvent::MovedFrom { name, .. }
                | RawWatchEvent::MovedTo { name, .. } => name,
                RawWatchEvent::Overflow | RawWatchEvent::WatchedGone { .. } => continue,
            };
            let index = (0..POOL)
                .find(|i| pool_name(*i) == *name)
                .unwrap_or_else(|| panic!("unexpected name {name:?}"));
            seen.push((index, name.clone()));
        }
        seen
    }

    fn upserted(changes: &[NetChange]) -> Vec<OsString> {
        let mut names = Vec::new();
        for change in changes {
            match change {
                NetChange::Upsert { name, .. } => names.push(name.clone()),
                NetChange::Rename { to, .. } => names.push(to.clone()),
                NetChange::Delete { .. } | NetChange::Rescan => {}
            }
        }
        names
    }

    // Property 1: State equivalence
    // **Validates: Requirements 5.10, 5.12, 5.2, 5.3, 5.4, 5.5, 5.6, 6.3, 6.4, 6.5, 7.2, 7.3, 10.4**
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn net_changes_reproduce_the_raw_state(
            scenario in scenario_strategy(),
        ) {
            let mut records = replay(&scenario);
            if records.is_empty() && scenario.raw.is_empty() {
                prop_assert_eq!(apply_net(scenario.initial, &records), apply_naive(&scenario));
                return Ok(());
            }
            let before = apply_net(scenario.initial, &records);
            prop_assert_eq!(before, apply_naive(&scenario));
            prop_assert_eq!(before, scenario.after.last().copied().unwrap_or(scenario.initial));
            records.clear();
        }

        // Property 2: No lost change
        // **Validates: Requirements 5.11, 6.6**
        #[test]
        fn every_name_present_at_the_end_of_a_window_is_reported(
            scenario in scenario_strategy(),
        ) {
            for record in replay(&scenario) {
                if record.changes == [NetChange::Rescan] {
                    continue;
                }
                let reported = upserted(&record.changes);
                let mut seen: Vec<OsString> = Vec::new();
                for (_, name) in touched(&scenario, &record.events) {
                    if seen.contains(&name) {
                        continue;
                    }
                    seen.push(name.clone());
                    let present = last_op(&scenario, &record.events, &name)
                        .as_ref()
                        .is_some_and(event_implies_present);
                    if present {
                        prop_assert!(
                            reported.contains(&name),
                            "{} exists at the end of the window but was not upserted: {:?}",
                            name.to_string_lossy(),
                            record.changes
                        );
                    }
                }
            }
        }

        // Property 3: One event per name
        // **Validates: Requirements 5.1**
        #[test]
        fn a_flush_names_each_entry_at_most_once(scenario in scenario_strategy()) {
            for record in replay(&scenario) {
                if record.changes == [NetChange::Rescan] {
                    continue;
                }
                let mut seen: Vec<OsString> = Vec::new();
                for change in &record.changes {
                    let names: Vec<OsString> = match change {
                        NetChange::Upsert { name, .. } | NetChange::Delete { name } => {
                            vec![name.clone()]
                        }
                        NetChange::Rename { from, to } => vec![from.clone(), to.clone()],
                        NetChange::Rescan => Vec::new(),
                    };
                    for name in names {
                        prop_assert!(
                            !seen.contains(&name),
                            "{} appears twice in {:?}",
                            name.to_string_lossy(),
                            record.changes
                        );
                        seen.push(name);
                    }
                }
            }
        }

        // Property 4: Renames are real
        // **Validates: Requirements 6.2, 6.8**
        #[test]
        fn a_reported_rename_moves_an_absent_name_to_a_present_one(
            scenario in scenario_strategy(),
        ) {
            for record in replay(&scenario) {
                for change in &record.changes {
                    let NetChange::Rename { from, to } = change else {
                        continue;
                    };
                    prop_assert_ne!(from, to);
                    let from_last = last_op(&scenario, &record.events, from);
                    prop_assert!(
                        matches!(from_last, Some(RawWatchEvent::MovedFrom { .. })),
                        "the last operation on {} is not a `MovedFrom`: {from_last:?}",
                        from.to_string_lossy()
                    );
                    let to_last = last_op(&scenario, &record.events, to);
                    prop_assert!(
                        to_last.as_ref().is_some_and(event_implies_present),
                        "the last operation on {} does not imply it exists: {to_last:?}",
                        to.to_string_lossy()
                    );
                }
            }
        }

        // Property 6: Bounded delay
        // **Validates: Requirements 4.6, 4.7, 4.8, 4.10, 6.7**
        #[test]
        fn every_event_is_flushed_within_its_bound(scenario in scenario_strategy()) {
            let records = replay(&scenario);
            let bound = scenario.max_latency_ms().saturating_add(scenario.debounce_ms);
            let mut batch_cursor = 0usize;
            let mut at_ms = 0u64;
            let mut index = 0usize;
            while index < scenario.raw.len() {
                let size = scenario.batches[batch_cursor % scenario.batches.len()];
                batch_cursor += 1;
                let gap = scenario.gaps[batch_cursor % scenario.gaps.len()];
                at_ms = at_ms.saturating_add(gap.min(scenario.max_latency_ms().saturating_mul(2)));
                index = (index + size).min(scenario.raw.len());
                let flushed_at = records
                    .iter()
                    .find(|record| record.events.contains(&(index - 1)))
                    .map(|record| record.at_ms)
                    .unwrap_or(u64::MAX);
                prop_assert!(
                    flushed_at <= at_ms.saturating_add(bound),
                    "an event at {at_ms} ms was flushed at {flushed_at} ms, later than {} ms",
                    at_ms.saturating_add(bound)
                );
            }
        }
    }

    // Property 5: Overflow dominance
    // **Validates: Requirements 4.9, 13.1, 13.2**
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn an_overflow_in_a_generated_history_makes_the_window_a_rescan(
            scenario in scenario_strategy(),
            position in any::<prop::sample::Index>(),
            // A second kind: 4097 to 4160 distinct names, no overflow.
            extra in 4097usize..=4160,
            use_names in any::<bool>(),
        ) {
            let start = base();
            if use_names {
                let events: Vec<RawWatchEvent> = (0..extra)
                    .map(|i| RawWatchEvent::Created { name: format!("n{i:05}").into() })
                    .collect();
                let mut coalescer = Coalescer::new(timing());
                coalescer.push(start, events);
                prop_assert_eq!(coalescer.flush(start).changes, [NetChange::Rescan]);
                return Ok(());
            }
            let mut events: Vec<RawWatchEvent> = scenario.raw.iter().map(|(_, e)| e.clone()).collect();
            events.insert(position.index(events.len().max(1)), RawWatchEvent::Overflow);
            let mut coalescer = Coalescer::new(timing());
            coalescer.push(start, events);
            prop_assert_eq!(coalescer.flush(start).changes, [NetChange::Rescan]);
        }

        // Property 8: Pairing tolerates interleaving
        // **Validates: Requirements 6.1, 6.9**
        #[test]
        fn interleaving_other_names_does_not_change_a_pair(
            other_events in prop_vec((0u8..5, any::<u16>()), 0..=12),
            // Two independent positions: the halves must be split apart, with
            // other names between them, not inserted side by side.
            split_from in 0usize..=12,
            split_to in 0usize..=12,
        ) {
            let start = base();
            let pair = [moved_from("a", 99), moved_to("b", 99)];
            let mut others: Vec<RawWatchEvent> = Vec::new();
            for (kind, pick) in &other_events {
                let name = format!("o{:02}", usize::from(*pick) % 24);
                if name == "a" || name == "b" {
                    continue;
                }
                others.push(match kind {
                    0 => created(&name),
                    1 => modified(&name),
                    2 => removed(&name),
                    3 => moved_from(&name, 1000 + u64::from(*pick)),
                    _ => moved_to(&name, 2000 + u64::from(*pick)),
                });
            }

            let len = others.len();
            let from_at = split_from.min(len);
            let to_at = split_to.min(len);
            let (from_at, to_at) = (from_at.min(to_at), from_at.max(to_at));
            let mut combined: Vec<RawWatchEvent> = Vec::with_capacity(len + 2);
            for (index, event) in others.iter().enumerate() {
                if index == from_at {
                    combined.push(pair[0].clone());
                }
                if index == to_at {
                    combined.push(pair[1].clone());
                }
                combined.push(event.clone());
            }
            if from_at == len {
                combined.push(pair[0].clone());
            }
            if to_at == len {
                combined.push(pair[1].clone());
            }

            let mut coalescer = Coalescer::new(timing());
            coalescer.push(start, combined);
            let combined_flush = coalescer.flush(start).changes;

            let mut pair_coalescer = Coalescer::new(timing());
            pair_coalescer.push(start, pair.to_vec());
            let pair_changes = pair_coalescer.flush(start).changes;
            let mut others_coalescer = Coalescer::new(timing());
            others_coalescer.push(start, others);
            let other_changes = others_coalescer.flush(start).changes;

            let mut expected = pair_changes;
            expected.extend(other_changes);
            let mut got = combined_flush;
            got.sort_by_key(|change| format!("{change:?}"));
            expected.sort_by_key(|change| format!("{change:?}"));
            prop_assert_eq!(got, expected);
        }
    }
}
