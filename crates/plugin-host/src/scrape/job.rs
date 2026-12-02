//! The pure Scrape_Job: candidates, batches, counters and progress (Requirements 19, 21).

use std::collections::{HashMap, HashSet, VecDeque};

use crate::projection::EntryRecord;
use crate::session::SessionId;

use super::{ScrapeItem, ScrapeProgress, ScrapeResult, ScrapeStop, ScrapedFields};

/// The largest batch the Runtime sends.
pub(crate) const BATCH_SIZE: usize = 25;
/// Consecutive `run` failures that stop a job.
pub(crate) const FAILURE_LIMIT: u8 = 20;
/// The most `run` calls one job makes.
pub(crate) const RUN_LIMIT: u32 = crate::limits::SCRAPE_MAX_ENTRIES;

/// The scrape work of one View_Instance.
#[derive(Debug, Default)]
pub(crate) struct ScrapeJob {
    queue: VecDeque<SessionId>,
    considered: HashSet<SessionId>,
    wanted: HashMap<SessionId, bool>,
    counted: HashSet<SessionId>,
    settled: HashSet<SessionId>,
    /// Whether the first ViewNode was reported, so scraping may run (R19.1).
    started: bool,
    outstanding: bool,
    consecutive_failures: u8,
    runs: u32,
    stopped: Option<ScrapeStop>,
}

impl ScrapeJob {
    /// Starts the job with the entries and expanded children in C-19 order.
    ///
    /// Before this call the job tracks nothing: no batch may be sent before
    /// the View_Instance's first ViewNode (Requirement 19.1).
    pub(crate) fn start(&mut self, entries: Vec<SessionId>, children: Vec<SessionId>) {
        self.queue.clear();
        self.considered.clear();
        self.wanted.clear();
        self.counted.clear();
        self.settled.clear();
        self.started = true;
        for id in entries.into_iter().chain(children) {
            if self.considered.insert(id.clone()) {
                self.queue.push_back(id);
            }
        }
    }

    /// Reconciles the queue with the ids currently in Data, in order.
    pub(crate) fn sync(&mut self, ids: Vec<SessionId>) {
        if !self.started || self.stopped.is_some() {
            return;
        }
        let keep: HashSet<SessionId> = ids.iter().cloned().collect();
        self.queue.retain(|id| keep.contains(id));
        self.considered.retain(|id| keep.contains(id));
        self.counted.retain(|id| keep.contains(id));
        self.settled.retain(|id| keep.contains(id));
        self.wanted.retain(|id, _| keep.contains(id));
        for id in ids {
            if self.considered.insert(id.clone()) {
                self.queue.push_back(id);
            }
        }
    }

    /// Re-queues one entry whose size or modified time changed (R22.3). The
    /// entry is never queued twice by a repeat rescrape (R19.10).
    pub(crate) fn rescrape(&mut self, id: SessionId) {
        if !self.started || self.stopped.is_some() {
            return;
        }
        self.queue.retain(|queued| queued != &id);
        self.considered.remove(&id);
        self.counted.remove(&id);
        self.settled.remove(&id);
        self.wanted.remove(&id);
        if self.considered.insert(id.clone()) {
            self.queue.push_back(id);
        }
    }

    /// The stop reason, if the job stopped.
    pub(crate) fn stopped(&self) -> Option<ScrapeStop> {
        self.stopped
    }

    /// Stops the job; the first reason wins.
    pub(crate) fn stop(&mut self, reason: ScrapeStop) {
        self.stopped.get_or_insert(reason);
        self.queue.clear();
    }

    /// The current progress.
    ///
    /// `total` is every Wanted_Entry the job has taken on, `done` those whose
    /// fields settled, cache hits included. Both come from the same sets an
    /// entry leaves with, so `done` can never exceed `total` (R21.5, R21.8).
    pub(crate) fn progress(&self) -> ScrapeProgress {
        ScrapeProgress {
            done: self.settled.len() as u32,
            total: self.counted.len() as u32,
            stopped: self.stopped,
        }
    }

    /// The consecutive-failure count a batch starts with.
    pub(crate) fn consecutive_failures(&self) -> u8 {
        self.consecutive_failures
    }

    /// The `run` calls left in this job.
    pub(crate) fn runs_left(&self) -> u32 {
        RUN_LIMIT.saturating_sub(self.runs)
    }

    /// Builds the next batch, or `None` when the job may not send one.
    pub(crate) fn next_batch(
        &mut self,
        render_outstanding: bool,
        update_outstanding: bool,
        lookup: impl Fn(&SessionId) -> Option<EntryRecord>,
        mut cached: impl FnMut(&SessionId, &EntryRecord) -> Option<ScrapedFields>,
    ) -> Option<Vec<ScrapeItem>> {
        if !self.started
            || self.stopped.is_some()
            || self.outstanding
            || render_outstanding
            || update_outstanding
            || self.queue.is_empty()
        {
            return None;
        }
        let mut items = Vec::with_capacity(BATCH_SIZE);
        while items.len() < BATCH_SIZE {
            let Some(id) = self.queue.pop_front() else {
                break;
            };
            let Some(record) = lookup(&id) else {
                self.considered.remove(&id);
                continue;
            };
            let wants = self.wanted.get(&id).copied();
            let cached_fields = cached(&id, &record);
            if wants == Some(true) && !self.counted.contains(&id) {
                self.counted.insert(id.clone());
            }
            items.push(ScrapeItem {
                id,
                record,
                wants,
                cached: cached_fields,
            });
        }
        if items.is_empty() {
            return None;
        }
        self.outstanding = true;
        Some(items)
    }

    /// Applies one batch report and returns the entries the report settled.
    pub(crate) fn apply(
        &mut self,
        results: &[ScrapeResult],
        runs: u32,
        stopped: Option<ScrapeStop>,
    ) {
        self.outstanding = false;
        self.runs = self.runs.saturating_add(runs).min(RUN_LIMIT);
        for result in results {
            if let Some(wants) = result.wants {
                self.wanted.insert(result.id.clone(), wants);
            }
            let wanted =
                result.wants.unwrap_or(false) || self.wanted.get(&result.id) == Some(&true);
            if wanted
                && !self.counted.contains(&result.id)
                && !matches!(result.outcome, super::ScrapeOutcome::NotWanted)
            {
                self.counted.insert(result.id.clone());
            }
            match result.outcome {
                // A cache hit calls no `run`, so it neither adds to nor resets
                // the consecutive-failure count (R21.3).
                super::ScrapeOutcome::Settled(_) if result.cached => {
                    if wanted {
                        self.settled.insert(result.id.clone());
                    }
                }
                super::ScrapeOutcome::Settled(_) => {
                    self.consecutive_failures = 0;
                    if wanted {
                        self.settled.insert(result.id.clone());
                    }
                }
                super::ScrapeOutcome::Failed => {
                    self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                    if wanted {
                        self.settled.insert(result.id.clone());
                    }
                }
                super::ScrapeOutcome::NotWanted => {}
            }
        }
        if self.consecutive_failures >= FAILURE_LIMIT {
            self.stop(ScrapeStop::Failures);
        } else if self.runs >= RUN_LIMIT {
            self.stop(ScrapeStop::Limit);
        }
        if let Some(reason) = stopped {
            self.stop(reason);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::project;
    use crate::scrape::ScrapeOutcome;
    use engine_core::{Entry, EntryId, EntryKind, ProviderId, VfsPath};
    use proptest::prelude::*;

    fn record(name: &str) -> EntryRecord {
        let entry = Entry {
            id: EntryId::new(name),
            path: VfsPath::new(
                ProviderId::new("test"),
                std::env::temp_dir().join("morph-scrape").join(name),
            )
            .expect("absolute"),
            display_name: name.to_owned(),
            kind: EntryKind::File,
            size: Some(1),
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        };
        project(&SessionId::new(name), &entry)
    }

    fn id(name: &str) -> SessionId {
        SessionId::new(name)
    }

    #[test]
    fn batches_are_at_most_25_and_each_id_once() {
        let mut job = ScrapeJob::default();
        let ids: Vec<SessionId> = (0..60).map(|index| id(&format!("e{index}"))).collect();
        job.start(ids.clone(), Vec::new());
        let first = job
            .next_batch(false, false, |id| Some(record(id.as_str())), |_, _| None)
            .expect("first batch");
        assert_eq!(first.len(), 25);
        assert!(
            job.next_batch(false, false, |id| Some(record(id.as_str())), |_, _| None)
                .is_none(),
            "one outstanding batch"
        );
        job.apply(&results(&first), first.len() as u32, None);
        let second = job
            .next_batch(false, false, |id| Some(record(id.as_str())), |_, _| None)
            .expect("second batch");
        assert_eq!(second.len(), 25);
        job.apply(&results(&second), second.len() as u32, None);
        let third = job
            .next_batch(false, false, |id| Some(record(id.as_str())), |_, _| None)
            .expect("third batch");
        assert_eq!(third.len(), 10);
        let mut seen = HashSet::new();
        for item in first.iter().chain(&second).chain(&third) {
            assert!(seen.insert(item.id.clone()));
        }
    }

    #[test]
    fn no_batch_before_start_or_while_a_render_or_update_is_outstanding() {
        let mut job = ScrapeJob::default();
        assert!(
            job.next_batch(false, false, |_| Some(record("a")), |_, _| None)
                .is_none()
        );
        job.start(vec![id("a")], Vec::new());
        assert!(
            job.next_batch(true, false, |_| Some(record("a")), |_, _| None)
                .is_none()
        );
        assert!(
            job.next_batch(false, true, |_| Some(record("a")), |_, _| None)
                .is_none()
        );
        assert!(
            job.next_batch(false, false, |_| Some(record("a")), |_, _| None)
                .is_some()
        );
    }

    #[test]
    fn sync_drops_queued_candidates_and_rescrape_requeues_one() {
        let mut job = ScrapeJob::default();
        job.start(vec![id("a"), id("b")], Vec::new());
        job.sync(vec![id("b")]);
        let batch = job
            .next_batch(false, false, |id| Some(record(id.as_str())), |_, _| None)
            .expect("batch");
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].id, id("b"));
        job.apply(&results(&batch), 1, None);
        // A repeat rescrape of a queued entry must not queue it twice.
        job.sync(vec![id("a"), id("b")]);
        job.rescrape(id("a"));
        job.rescrape(id("a"));
        let batch = job
            .next_batch(false, false, |id| Some(record(id.as_str())), |_, _| None)
            .expect("rescrape batch");
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].id, id("a"));
        job.apply(&results(&batch), 1, None);
        // An entry that left Data and rejoined is a new candidate (R19.9).
        job.sync(Vec::new());
        job.sync(vec![id("b")]);
        let batch = job
            .next_batch(false, false, |id| Some(record(id.as_str())), |_, _| None)
            .expect("rejoined batch");
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].id, id("b"));
    }

    #[test]
    fn done_never_exceeds_total_across_sync_and_rescrape() {
        let mut job = ScrapeJob::default();
        job.start(vec![id("a"), id("b")], Vec::new());
        let batch = job
            .next_batch(false, false, |id| Some(record(id.as_str())), |_, _| None)
            .expect("batch");
        assert_eq!(batch.len(), 2);
        job.apply(&results(&batch), 2, None);
        let progress = job.progress();
        assert_eq!((progress.done, progress.total), (2, 2));
        // One entry leaves Data: both counters drop with it, so `done` never
        // exceeds `total` (R21.8).
        job.sync(vec![id("b")]);
        let progress = job.progress();
        assert_eq!((progress.done, progress.total), (1, 1));
        // A rescrape re-opens its entry without ever counting it twice.
        job.rescrape(id("b"));
        let progress = job.progress();
        assert_eq!((progress.done, progress.total), (0, 0));
        let batch = job
            .next_batch(false, false, |id| Some(record(id.as_str())), |_, _| None)
            .expect("rescrape batch");
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].id, id("b"));
        job.apply(&results(&batch), 1, None);
        let progress = job.progress();
        assert_eq!((progress.done, progress.total), (1, 1));
    }

    fn results(items: &[ScrapeItem]) -> Vec<ScrapeResult> {
        items
            .iter()
            .map(|item| ScrapeResult {
                id: item.id.clone(),
                record: record(item.id.as_str()),
                outcome: ScrapeOutcome::Settled(ScrapedFields::new()),
                wants: Some(true),
                in_data: true,
                cached: false,
            })
            .collect()
    }

    // Feature: plugin-render-actions-scrapers, Property 8: Scrape batches cover each candidate at most once
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn each_candidate_appears_in_one_batch(
            snapshots in proptest::collection::vec(proptest::collection::vec(0_usize..20, 0..5), 0..6),
        ) {
            let mut job = ScrapeJob::default();
            // No batch before the first ViewNode starts the job (R19.1).
            assert!(
                job.next_batch(false, false, |id| Some(record(id.as_str())), |_, _| None)
                    .is_none()
            );
            job.start(Vec::new(), Vec::new());
            let mut live: HashSet<String> = HashSet::new();
            let mut seen = HashSet::new();
            for snapshot in snapshots {
                let next: HashSet<String> =
                    snapshot.iter().map(|index| format!("e{index}")).collect();
                // An entry that left Data may be a candidate again when it
                // rejoins (R19.9), so its earlier batch no longer counts.
                for gone in live.difference(&next) {
                    seen.remove(&id(gone));
                }
                live = next;
                job.sync(snapshot.iter().map(|index| id(&format!("e{index}"))).collect());
                while let Some(batch) = job.next_batch(false, false, |id| {
                    live.contains(id.as_str()).then(|| record(id.as_str()))
                }, |_, _| None) {
                    prop_assert!((1..=25).contains(&batch.len()));
                    for item in &batch {
                        prop_assert!(live.contains(item.id.as_str()));
                        prop_assert!(seen.insert(item.id.clone()), "duplicate candidate");
                    }
                    job.apply(&results(&batch), batch.len() as u32, None);
                    prop_assert!(job.progress().done <= job.progress().total);
                }
            }
        }
    }

    #[test]
    fn a_cache_hit_neither_adds_to_nor_resets_the_failure_count() {
        let mut job = ScrapeJob::default();
        job.start(vec![id("a"), id("b"), id("c")], Vec::new());
        let batch = job
            .next_batch(false, false, |id| Some(record(id.as_str())), |_, _| None)
            .expect("batch");
        // A run of failures, then a cache hit between them (R21.3).
        let mut results = Vec::new();
        for (position, item) in batch.iter().enumerate() {
            results.push(ScrapeResult {
                id: item.id.clone(),
                record: record(item.id.as_str()),
                outcome: if position == 1 {
                    ScrapeOutcome::Settled(ScrapedFields::new())
                } else {
                    ScrapeOutcome::Failed
                },
                wants: Some(true),
                in_data: true,
                cached: position == 1,
            });
        }
        job.apply(&results, 2, None);
        assert_eq!(job.consecutive_failures(), 2, "the hit kept the count");
        // A later non-cached success resets it.
        let result = ScrapeResult {
            id: id("a"),
            record: record("a"),
            outcome: ScrapeOutcome::Settled(ScrapedFields::new()),
            wants: Some(true),
            in_data: true,
            cached: false,
        };
        job.apply(&[result], 1, None);
        assert_eq!(job.consecutive_failures(), 0);
    }

    // Feature: plugin-render-actions-scrapers, Property 9: Scrape counters stop exactly at their limits
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn failures_stop_at_twenty_and_never_earlier(
            outcomes in proptest::collection::vec(any::<bool>(), 1..60),
        ) {
            let mut job = ScrapeJob::default();
            let ids: Vec<SessionId> = (0..outcomes.len()).map(|index| id(&format!("e{index}"))).collect();
            job.start(ids.clone(), Vec::new());
            let mut consecutive = 0_u8;
            for (index, failed) in outcomes.iter().enumerate() {
                if job.stopped().is_some() {
                    break;
                }
                let result = ScrapeResult {
                    id: ids[index].clone(),
                    record: record(ids[index].as_str()),
                    outcome: if *failed {
                        ScrapeOutcome::Failed
                    } else {
                        ScrapeOutcome::Settled(ScrapedFields::new())
                    },
                    wants: Some(true),
                    in_data: true,
                    cached: false,
                };
                consecutive = if *failed { consecutive.saturating_add(1) } else { 0 };
                job.apply(&[result], 1, None);
                if consecutive >= 20 {
                    prop_assert_eq!(job.stopped(), Some(ScrapeStop::Failures));
                } else {
                    prop_assert!(job.stopped().is_none());
                }
                prop_assert!(job.progress().done <= job.progress().total);
            }
        }

        #[test]
        fn the_run_limit_is_exact(runs in prop_oneof![Just(4_999_u32), Just(5_000), Just(5_001)]) {
            let mut job = ScrapeJob::default();
            job.start(vec![id("a")], Vec::new());
            let result = ScrapeResult {
                id: id("a"),
                record: record("a"),
                outcome: ScrapeOutcome::Settled(ScrapedFields::new()),
                wants: Some(true),
                in_data: true,
                cached: false,
            };
            job.apply(&[result], runs, None);
            prop_assert_eq!(job.stopped(), (runs >= 5_000).then_some(ScrapeStop::Limit));
        }
    }
}
