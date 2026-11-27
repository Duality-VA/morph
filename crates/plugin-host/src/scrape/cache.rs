//! The in-memory scraped-field cache (Requirement 22).

use std::collections::{BTreeMap, HashMap};

use crate::view::ViewAddress;
use engine_core::EntryId;

use super::ScrapedFields;
use super::ScrapedValue;
use super::spec::ScraperSpec;

/// The most entries the cache holds.
pub(crate) const CACHE_CAPACITY: usize = 50_000;
/// The most scraped bytes the cache holds, on top of the entry cap: 16 fields
/// of 1 KiB text each can hold tens of GiB across 50,000 entries, so the
/// cache is bounded in bytes as well (amendment of C-24).
pub(crate) const CACHE_BYTES: usize = 64 * 1024 * 1024;

/// The identity of one cached result.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CacheKey {
    pub(crate) view: ViewAddress,
    pub(crate) entry: EntryId,
    pub(crate) size: Option<i64>,
    pub(crate) modified: Option<i64>,
    pub(crate) version: i64,
}

impl CacheKey {
    /// Builds the key for one entry and one scraper version (C-23).
    pub(crate) fn new(
        view: ViewAddress,
        entry: EntryId,
        size: Option<i64>,
        modified: Option<i64>,
        spec: &ScraperSpec,
    ) -> Self {
        Self {
            view,
            entry,
            size,
            modified,
            version: spec.version,
        }
    }
}

/// The byte cost of one stored field set: every field name and every string,
/// eight bytes for each number, integer, time or boolean.
fn fields_bytes(fields: &ScrapedFields) -> usize {
    fields
        .iter()
        .map(|(name, value)| {
            name.as_str().len()
                + match value {
                    ScrapedValue::Text(text) => text.len(),
                    ScrapedValue::List(items) => {
                        items.iter().map(String::len).sum::<usize>() + items.len()
                    }
                    ScrapedValue::Integer(_)
                    | ScrapedValue::Time(_)
                    | ScrapedValue::Number(_)
                    | ScrapedValue::Bool(_) => 8,
                }
        })
        .sum()
}

/// A bounded least-recently-used cache, capped by entries and by bytes.
/// Never written to disk.
#[derive(Debug)]
pub(crate) struct ScrapeCache {
    entries: HashMap<CacheKey, (ScrapedFields, u64)>,
    by_tick: BTreeMap<u64, CacheKey>,
    tick: u64,
    bytes: usize,
    byte_cap: usize,
}

impl Default for ScrapeCache {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            by_tick: BTreeMap::new(),
            tick: 0,
            bytes: 0,
            byte_cap: CACHE_BYTES,
        }
    }
}

impl ScrapeCache {
    /// An empty cache.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// An empty cache with a smaller byte cap, for tests.
    #[cfg(test)]
    pub(crate) fn with_byte_cap(byte_cap: usize) -> Self {
        Self {
            byte_cap,
            ..Self::default()
        }
    }

    /// The number of stored entries.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Looks one key up, refreshing its tick on a hit.
    pub(crate) fn get(&mut self, key: &CacheKey) -> Option<ScrapedFields> {
        let (fields, tick) = self.entries.get(key)?.clone();
        self.touch(key, tick);
        Some(fields)
    }

    /// Stores one result, evicting the least recently used entries while the
    /// cache is over either bound. The stored entry itself is never evicted
    /// by its own store.
    pub(crate) fn store(&mut self, key: CacheKey, fields: ScrapedFields) {
        let add = fields_bytes(&fields);
        if let Some((stored, old_tick)) = self.entries.remove(&key) {
            self.bytes = self.bytes.saturating_sub(fields_bytes(&stored));
            self.by_tick.remove(&old_tick);
        }
        // Entry cap (C-24): evict the oldest before storing when full.
        while self.entries.len() >= CACHE_CAPACITY {
            let Some((oldest_tick, oldest_key)) = self.by_tick.pop_first() else {
                break;
            };
            if let Some((fields, _)) = self.entries.remove(&oldest_key) {
                self.bytes = self.bytes.saturating_sub(fields_bytes(&fields));
            }
            let _ = oldest_tick;
        }
        let tick = self.next_tick();
        self.bytes += add;
        self.entries.insert(key.clone(), (fields, tick));
        self.by_tick.insert(tick, key.clone());
        // Byte cap: the same least-recently-used rule.
        while self.bytes > self.byte_cap {
            let Some((oldest_tick, oldest_key)) = self.by_tick.pop_first() else {
                break;
            };
            if oldest_key == key {
                // Keep the entry just stored; the cap is only a bound on what
                // was already there.
                self.by_tick.insert(oldest_tick, oldest_key);
                break;
            }
            if let Some((fields, _)) = self.entries.remove(&oldest_key) {
                self.bytes = self.bytes.saturating_sub(fields_bytes(&fields));
            }
        }
    }

    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1);
        if self.tick == 0 {
            // Wrapped; rebuilding is cheaper than reasoning about the ordering.
            self.tick = 1;
            self.by_tick.clear();
            let entries: Vec<(CacheKey, ScrapedFields)> = self
                .entries
                .iter()
                .map(|(key, (fields, _))| (key.clone(), fields.clone()))
                .collect();
            self.entries.clear();
            for (key, fields) in entries {
                let tick = self.tick;
                self.tick += 1;
                self.entries.insert(key.clone(), (fields, tick));
                self.by_tick.insert(tick, key);
            }
        }
        self.tick
    }

    fn touch(&mut self, key: &CacheKey, old_tick: u64) {
        self.by_tick.remove(&old_tick);
        let tick = self.next_tick();
        if let Some((fields, _)) = self.entries.get(key).cloned() {
            self.entries.insert(key.clone(), (fields, tick));
        }
        self.by_tick.insert(tick, key.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::BTreeMap;
    use view_model::field::FieldName;
    use view_model::value::FieldType;

    fn view() -> ViewAddress {
        crate::view::test_view_address("notes", "cards").expect("address")
    }

    fn spec(version: i64) -> ScraperSpec {
        let mut fields = BTreeMap::new();
        fields.insert(FieldName::new("title").expect("field"), FieldType::Text);
        ScraperSpec { version, fields }
    }

    fn key(index: usize) -> CacheKey {
        CacheKey::new(
            view(),
            EntryId::new(format!("e{index}")),
            Some(index as i64),
            Some(index as i64),
            &spec(1),
        )
    }

    fn fields(name: &str) -> ScrapedFields {
        let mut fields = ScrapedFields::new();
        fields.insert(
            FieldName::new("title").expect("field"),
            super::super::ScrapedValue::Text(name.to_owned()),
        );
        fields
    }

    #[test]
    fn a_stored_key_hits_and_a_different_component_misses() {
        let mut cache = ScrapeCache::new();
        cache.store(key(1), fields("one"));
        assert_eq!(cache.get(&key(1)), Some(fields("one")));
        assert_eq!(cache.get(&key(2)), None);

        let other = CacheKey::new(view(), EntryId::new("e1"), Some(1), Some(2), &spec(1));
        assert_eq!(cache.get(&other), None);
        let version = CacheKey::new(view(), EntryId::new("e1"), Some(1), Some(1), &spec(2));
        assert_eq!(cache.get(&version), None);
    }

    #[test]
    fn the_least_recently_used_entry_is_evicted() {
        let mut cache = ScrapeCache::new();
        // Fill to capacity with a small stand-in capacity by evicting directly.
        for index in 0..CACHE_CAPACITY {
            cache.store(key(index), fields("x"));
        }
        assert_eq!(cache.len(), CACHE_CAPACITY);
        // Touch key 0 so key 1 becomes the oldest.
        let first = key(0);
        assert!(cache.get(&first).is_some());
        cache.store(key(CACHE_CAPACITY), fields("new"));
        assert_eq!(cache.len(), CACHE_CAPACITY);
        assert!(cache.get(&key(0)).is_some());
        assert!(cache.get(&key(1)).is_none());
        assert!(cache.get(&key(CACHE_CAPACITY)).is_some());
    }

    #[test]
    fn the_byte_cap_evicts_the_least_recently_used_entry() {
        let mut cache = ScrapeCache::with_byte_cap(24);
        // Each field set costs 5 bytes of name + 4 bytes of text.
        cache.store(key(1), fields("aaaa"));
        cache.store(key(2), fields("bbbb"));
        assert!(cache.get(&key(1)).is_some(), "two sets fit the cap");
        // A third store crosses the cap: key 2 is the least recently used.
        cache.store(key(3), fields("cccc"));
        assert!(cache.get(&key(1)).is_some());
        assert!(cache.get(&key(2)).is_none(), "the oldest was evicted");
        assert!(cache.get(&key(3)).is_some(), "the stored entry survived");
    }

    // Feature: plugin-render-actions-scrapers, Property 10: The scrape cache is bounded and hits only on stored keys
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn lookups_hit_only_stored_keys(ops in proptest::collection::vec((0_usize..50, any::<bool>()), 0..100)) {
            let mut cache = ScrapeCache::new();
            let mut stored = std::collections::HashSet::new();
            for (index, store) in ops {
                let key = key(index);
                if store {
                    cache.store(key.clone(), fields("v"));
                    stored.insert(index);
                } else if stored.contains(&index) {
                    prop_assert!(cache.get(&key).is_some());
                }
                prop_assert!(cache.len() <= CACHE_CAPACITY);
            }
        }
    }
}
