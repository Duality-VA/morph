//! Recursive folder sizes for a Size column with `folders = "size"`.
//!
//! Sizing a folder reads everything inside it, so the walk is lazy, runs one
//! folder at a time, and caches by the folder's modified time. Visible rows
//! are queued first.

use std::collections::{HashMap, HashSet, VecDeque};

use engine_core::{EngineError, Entry, VfsPath};
use plugin_host::SessionId as HostSessionId;
use view_model::value::FolderSize;

use crate::command::Command;

/// How many walks may run at once. One keeps a large folder from starving the
/// UI and the other folder measurements.
pub const CONCURRENT: usize = 1;
/// The most entries one walk may visit before it reports a cut size.
pub const ENTRY_LIMIT: u64 = 100_000;

/// One cached size and the modified time it was taken at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CachedSize {
    modified: Option<i64>,
    size: FolderSize,
}

/// One queued walk.
#[derive(Debug, Clone)]
struct Queued {
    id: HostSessionId,
    path: VfsPath,
    modified: Option<i64>,
}

/// The queue and cache of recursive folder sizes.
#[derive(Debug, Default)]
pub struct FolderSizes {
    cache: HashMap<HostSessionId, CachedSize>,
    queue: VecDeque<Queued>,
    in_flight: HashMap<HostSessionId, (u64, Option<i64>)>,
    generation: u64,
    wanted: bool,
    include_hidden: bool,
}

impl FolderSizes {
    /// Whether the active template reads folder sizes.
    pub fn set_wanted(&mut self, wanted: bool) {
        self.wanted = wanted;
        if !wanted {
            self.queue.clear();
        }
    }

    /// Whether the active template reads folder sizes, as last set.
    pub const fn is_wanted(&self) -> bool {
        self.wanted
    }

    /// Sets the hidden rule the walks use.
    pub fn set_vfs_hidden(&mut self, include_hidden: bool) {
        self.include_hidden = include_hidden;
    }

    /// The cached size, missing when the folder changed since it was taken.
    pub fn get(&self, id: &HostSessionId, modified: Option<i64>) -> Option<FolderSize> {
        let cached = self.cache.get(id)?;
        (cached.modified == modified).then_some(cached.size)
    }

    /// Requests sizes for `visible` folders first, then `all` folders.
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
        result: Result<FolderSize, EngineError>,
    ) -> Vec<Command> {
        let Some((wanted_generation, modified)) = self.in_flight.remove(&id) else {
            return Vec::new();
        };
        if wanted_generation != self.generation || generation != self.generation {
            return self.start_next();
        }
        if let Ok(size) = result {
            self.cache.insert(id, CachedSize { modified, size });
        }
        self.start_next()
    }

    /// Drops a cached size a watch event touched.
    pub fn invalidate(&mut self, id: &HostSessionId) {
        self.cache.remove(id);
    }

    /// Forgets everything when the Location_Session ends.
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
            commands.push(Command::MeasureFolderSize {
                generation: self.generation,
                id: next.id,
                path: next.path,
                include_hidden: self.include_hidden,
            });
        }
        commands
    }
}
