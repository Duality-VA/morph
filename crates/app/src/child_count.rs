//! Child_Counts of the open Location's folders (Requirement 23).

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use engine_core::{EngineError, Entry, VfsPath};
use plugin_host::SessionId as HostSessionId;
use view_model::value::ChildCount;

use crate::command::Command;

/// How many folder listings may run at once.
pub const CONCURRENT: usize = 4;
/// The most entries one count reports.
pub const COUNT_MAX: u32 = plugin_host::limits::FS_COUNT_MAX as u32;
/// How long a viewport report waits before the queue is reordered.
pub const QUEUE_DEBOUNCE: Duration = Duration::from_millis(100);

/// One cached count and the modified time it was taken at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CachedCount {
    modified: Option<i64>,
    count: ChildCount,
}

/// One queued count.
#[derive(Debug, Clone)]
struct Queued {
    id: HostSessionId,
    path: VfsPath,
    modified: Option<i64>,
}

/// The queue and cache of Child_Counts.
#[derive(Debug, Default)]
pub struct ChildCounts {
    cache: HashMap<HostSessionId, CachedCount>,
    queue: VecDeque<Queued>,
    in_flight: HashMap<HostSessionId, (u64, Option<i64>)>,
    generation: u64,
    wanted: bool,
    include_hidden: bool,
}

impl ChildCounts {
    /// Whether the active template reads `child_count`.
    pub fn set_wanted(&mut self, wanted: bool) {
        self.wanted = wanted;
        if !wanted {
            self.queue.clear();
        }
    }

    /// Whether the active template reads `child_count`, as last set.
    pub const fn is_wanted(&self) -> bool {
        self.wanted
    }

    /// Sets the hidden rule the folder listings use.
    pub fn set_vfs_hidden(&mut self, include_hidden: bool) {
        self.include_hidden = include_hidden;
    }

    /// The cached count, missing when the folder changed since it was taken.
    pub fn get(&self, id: &HostSessionId, modified: Option<i64>) -> Option<ChildCount> {
        let cached = self.cache.get(id)?;
        (cached.modified == modified).then_some(cached.count)
    }

    /// Requests counts for `visible` folders first, then `all` folders.
    pub fn demand(
        &mut self,
        visible: &[view_model::action::SessionId],
        all: &[(HostSessionId, &Entry)],
    ) -> Vec<Command> {
        if !self.wanted {
            return Vec::new();
        }
        let visible: HashSet<String> = visible.iter().map(|id| id.as_str().to_owned()).collect();
        let mut ordered: Vec<Queued> = Vec::new();
        let mut seen = HashSet::new();
        for first in [true, false] {
            for (id, entry) in all {
                if entry.kind != engine_core::dto::EntryKind::Directory {
                    continue;
                }
                let is_visible = visible.contains(id.as_str());
                if first != is_visible {
                    continue;
                }
                if !seen.insert(id.clone()) {
                    continue;
                }
                if self.in_flight.contains_key(id) || self.cache.contains_key(id) {
                    continue;
                }
                ordered.push(Queued {
                    id: id.clone(),
                    path: entry.path.clone(),
                    modified: entry.modified_at.map(engine_core::Timestamp::as_millis),
                });
            }
        }
        self.queue = ordered.into();
        self.start_next()
    }

    /// Stores one result when its generation is current, then starts the next.
    pub fn finished(
        &mut self,
        id: HostSessionId,
        generation: u64,
        result: Result<ChildCount, EngineError>,
    ) -> Vec<Command> {
        let Some((wanted_generation, modified)) = self.in_flight.remove(&id) else {
            return Vec::new();
        };
        if wanted_generation != self.generation || generation != self.generation {
            return self.start_next();
        }
        if let Ok(count) = result {
            self.cache.insert(id, CachedCount { modified, count });
        }
        self.start_next()
    }

    /// Drops a cached count a watch event touched (Requirement 23.4).
    pub fn invalidate(&mut self, id: &HostSessionId) {
        self.cache.remove(id);
    }

    /// Forgets everything when the Location_Session ends (Requirement 23.3).
    pub fn reset(&mut self) {
        self.cache.clear();
        self.queue.clear();
        self.in_flight.clear();
        self.generation = self.generation.wrapping_add(1);
    }

    fn start_next(&mut self) -> Vec<Command> {
        let mut commands = Vec::new();
        while self.in_flight.len() < CONCURRENT {
            let Some(next) = self.queue.pop_front() else {
                break;
            };
            if self.cache.contains_key(&next.id) {
                continue;
            }
            self.in_flight
                .insert(next.id.clone(), (self.generation, next.modified));
            commands.push(Command::CountChildren {
                generation: self.generation,
                id: next.id,
                path: next.path,
                include_hidden: self.include_hidden,
            });
        }
        commands
    }
}

#[cfg(test)]
mod tests {
    use engine_core::{EntryId, EntryKind};

    use super::*;

    fn entry(index: usize) -> (HostSessionId, Entry) {
        let id = HostSessionId::new(format!("e{index}"));
        (
            id.clone(),
            Entry {
                id: EntryId::new(format!("e{index}")),
                path: VfsPath::new(
                    engine_core::ProviderId::new("test"),
                    std::env::temp_dir().join(format!("child-{index}")),
                )
                .expect("absolute path"),
                display_name: format!("f{index}"),
                kind: EntryKind::Directory,
                size: None,
                modified_at: None,
                created_at: None,
                accessed_at: None,
                readonly: false,
                hidden: false,
                symlink_target: None,
                details: Default::default(),
            },
        )
    }

    #[test]
    fn at_most_four_counts_start_and_visible_rows_come_first() {
        let entries: Vec<(HostSessionId, Entry)> = (0..6).map(entry).collect();
        let all: Vec<(HostSessionId, &Entry)> = entries
            .iter()
            .map(|(id, entry)| (id.clone(), entry))
            .collect();
        let visible = vec![view_model::action::SessionId::new("e5")];
        let mut counts = ChildCounts::default();
        counts.set_wanted(true);
        let commands = counts.demand(&visible, &all);
        assert_eq!(commands.len(), CONCURRENT);
        match &commands[0] {
            Command::CountChildren { id, .. } => assert_eq!(id.as_str(), "e5"),
            _ => panic!("a count command"),
        }
    }

    #[test]
    fn a_stale_generation_is_dropped() {
        let (id, _) = entry(0);
        let mut counts = ChildCounts::default();
        counts.set_wanted(true);
        let started = counts.demand(&[], &[(id.clone(), &entry(0).1)]);
        assert_eq!(started.len(), 1);
        let commands = counts.finished(
            id.clone(),
            counts.generation.wrapping_sub(1),
            Ok(ChildCount { n: 3, cut: false }),
        );
        assert!(commands.is_empty());
        assert_eq!(counts.get(&id, None), None);

        let (again, _) = entry(0);
        counts.demand(&[], &[(again, &entry(0).1)]);
        let commands = counts.finished(
            id.clone(),
            counts.generation,
            Ok(ChildCount { n: 3, cut: false }),
        );
        assert!(commands.is_empty());
        assert_eq!(counts.get(&id, None), Some(ChildCount { n: 3, cut: false }));
    }

    #[test]
    fn reset_drops_queued_and_cached_work() {
        let (id, _) = entry(0);
        let mut counts = ChildCounts::default();
        counts.set_wanted(true);
        counts.demand(&[], &[(id.clone(), &entry(0).1)]);
        counts.reset();
        assert_eq!(counts.get(&id, None), None);
    }

    // Feature: plugin-mode, Property 18: Child_Counts are capped and shown consistently
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]

        #[test]
        fn demand_is_bounded_and_visible_first(
            count in 0usize..30,
            visible_index in proptest::option::of(0usize..30),
        ) {
            let entries: Vec<(HostSessionId, Entry)> = (0..count).map(entry).collect();
            let all: Vec<(HostSessionId, &Entry)> =
                entries.iter().map(|(id, entry)| (id.clone(), entry)).collect();
            let visible: Vec<view_model::action::SessionId> = visible_index
                .filter(|index| *index < count)
                .map(|index| view_model::action::SessionId::new(format!("e{index}")))
                .into_iter()
                .collect();
            let mut counts = ChildCounts::default();
            counts.set_wanted(true);
            let commands = counts.demand(&visible, &all);
            proptest::prop_assert!(commands.len() <= CONCURRENT);
            let ids: Vec<String> = commands
                .iter()
                .filter_map(|command| match command {
                    Command::CountChildren { id, .. } => Some(id.as_str().to_owned()),
                    _ => None,
                })
                .collect();
            let unique: std::collections::HashSet<&String> = ids.iter().collect();
            proptest::prop_assert_eq!(unique.len(), ids.len());
            if let Some(index) = visible_index.filter(|index| *index < count) {
                proptest::prop_assert_eq!(&ids[0], &format!("e{index}"));
            }
        }
    }
}
