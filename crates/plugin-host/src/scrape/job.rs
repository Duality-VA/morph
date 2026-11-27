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
pub(crate) const RUN_LIMIT: u32 = 5_000;

/// The scrape work of one View_Instance.
#[derive(Debug, Default)]
pub(crate) struct ScrapeJob {
    queue: VecDeque<SessionId>,
    considered: HashSet<SessionId>,
    wanted: HashMap<SessionId, bool>,
    counted: HashSet<SessionId>,
    outstanding: bool,
    consecutive_failures: u8,
    runs: u32,
    done: i64,
    total: i64,
    stopped: Option<ScrapeStop>,
}

impl ScrapeJob {
    /// Starts the job with the entries and expanded children in C-19 order.
    pub(crate) fn start(&mut self, entries: Vec<SessionId>, children: Vec<SessionId>) {
        self.queue.clear();
        self.considered.clear();
        for id in entries.into_iter().chain(children) {
            if self.considered.insert(id.clone()) {
                self.queue.push_back(id);
            }
        }
    }

    /// Appends new candidates in the order they were added (R19.7).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn add(&mut self, ids: impl IntoIterator<Item = SessionId>) {
        if self.stopped.is_some() {
            return;
        }
        for id in ids {
            if self.considered.insert(id.clone()) {
                self.queue.push_back(id);
            }
        }
    }

    /// Drops queued candidates that left Data (R19.9).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn remove(&mut self, ids: &[SessionId]) {
        let gone: HashSet<&SessionId> = ids.iter().collect();
        self.queue.retain(|id| !gone.contains(id));
        for id in ids {
            self.considered.remove(id);
        }
    }

    /// Reconciles the queue with the ids currently in Data, in order.
    pub(crate) fn sync(&mut self, ids: Vec<SessionId>) {
        if self.stopped.is_some() {
            return;
        }
        let keep: HashSet<SessionId> = ids.iter().cloned().collect();
        self.queue.retain(|id| keep.contains(id));
        self.considered.retain(|id| keep.contains(id));
        for id in ids {
            if self.considered.insert(id.clone()) {
                self.queue.push_back(id);
            }
        }
    }

    /// Re-queues one entry whose size or modified time changed (R22.3).
    pub(crate) fn rescrape(&mut self, id: SessionId) {
        if self.stopped.is_some() {
            return;
        }
        self.considered.remove(&id);
        self.counted.remove(&id);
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
    pub(crate) fn progress(&self) -> ScrapeProgress {
        ScrapeProgress {
            done: self.done.max(0) as u32,
            total: self.total.max(0) as u32,
            stopped: self.stopped,
        }
    }

    /// Whether a batch, a Render or an Update is outstanding (design S6).
    #[allow(dead_code)]
    pub(crate) fn outstanding(&self) -> bool {
        self.outstanding
    }

    /// The consecutive-failure count a batch starts with.
    pub(crate) fn consecutive_failures(&self) -> u8 {
        self.consecutive_failures
    }

    /// The `run` calls left in the whole job.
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
        if self.stopped.is_some()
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
                self.total += 1;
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
                self.total += 1;
            }
            match result.outcome {
                super::ScrapeOutcome::NotWanted => {}
                super::ScrapeOutcome::Settled(_) => {
                    self.consecutive_failures = 0;
                    if wanted {
                        self.done += 1;
                    }
                }
                super::ScrapeOutcome::Failed => {
                    self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                    if wanted {
                        self.done += 1;
                    }
                }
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
    fn remove_drops_queued_candidates_and_rescrape_requeues_one() {
        let mut job = ScrapeJob::default();
        job.start(vec![id("a"), id("b")], Vec::new());
        job.remove(&[id("a")]);
        let batch = job
            .next_batch(false, false, |id| Some(record(id.as_str())), |_, _| None)
            .expect("batch");
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].id, id("b"));
        job.apply(&results(&batch), 1, None);
        job.rescrape(id("a"));
        let batch = job
            .next_batch(false, false, |id| Some(record(id.as_str())), |_, _| None)
            .expect("rescrape batch");
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].id, id("a"));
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
            })
            .collect()
    }

    // Feature: plugin-render-actions-scrapers, Property 8: Scrape batches cover each candidate at most once
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn each_candidate_appears_in_one_batch(
            adds in proptest::collection::vec(proptest::collection::vec(0_usize..20, 0..5), 0..6),
            removals in proptest::collection::vec(0_usize..20, 0..5),
        ) {
            let mut job = ScrapeJob::default();
            let mut live: HashSet<String> = HashSet::new();
            for add in adds {
                job.add(add.iter().map(|index| id(&format!("e{index}"))));
                live.extend(add.iter().map(|index| format!("e{index}")));
            }
            job.remove(&removals.iter().map(|index| id(&format!("e{index}"))).collect::<Vec<_>>());
            for index in removals {
                live.remove(&format!("e{index}"));
            }
            let mut seen = HashSet::new();
            while let Some(batch) = job.next_batch(false, false, |id| {
                live.contains(id.as_str()).then(|| record(id.as_str()))
            }, |_, _| None) {
                prop_assert!((1..=25).contains(&batch.len()));
                for item in &batch {
                    prop_assert!(live.contains(item.id.as_str()));
                    prop_assert!(seen.insert(item.id.clone()), "duplicate candidate");
                }
                job.apply(&results(&batch), batch.len() as u32, None);
            }
        }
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
            };
            job.apply(&[result], runs, None);
            prop_assert_eq!(job.stopped(), (runs >= 5_000).then_some(ScrapeStop::Limit));
        }
    }
}
