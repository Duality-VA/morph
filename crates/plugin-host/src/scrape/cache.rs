//! The in-memory scraped-field cache (Requirement 22).

use std::collections::{BTreeMap, HashMap};

use engine_core::{EntryId, VfsPath};
use view_model::field::FieldName;

use crate::session::{IdRecord, IdTable};
use crate::view::ViewAddress;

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

/// One cached value. A `file` keeps the id record instead of the Session_Id,
/// because the id belongs to the session that issued it and the cache outlives
/// that session (Requirement 33.2).
#[derive(Clone, Debug, PartialEq)]
enum CachedValue {
    Text(String),
    Integer(i64),
    Time(i64),
    Number(f64),
    Bool(bool),
    List(Vec<String>),
    File(IdRecord),
}

/// One cached field set.
type CachedFields = BTreeMap<FieldName, CachedValue>;

impl CachedValue {
    fn from_scraped(value: &ScrapedValue, ids: &IdTable) -> Option<Self> {
        Some(match value {
            ScrapedValue::Text(text) => Self::Text(text.clone()),
            ScrapedValue::Integer(value) => Self::Integer(*value),
            ScrapedValue::Time(value) => Self::Time(*value),
            ScrapedValue::Number(value) => Self::Number(*value),
            ScrapedValue::Bool(value) => Self::Bool(*value),
            ScrapedValue::List(items) => Self::List(items.clone()),
            ScrapedValue::File(id) => Self::File(ids.lookup(id)?.clone()),
        })
    }

    fn into_scraped(self) -> Option<ScrapedValue> {
        Some(match self {
            Self::Text(text) => ScrapedValue::Text(text),
            Self::Integer(value) => ScrapedValue::Integer(value),
            Self::Time(value) => ScrapedValue::Time(value),
            Self::Number(value) => ScrapedValue::Number(value),
            Self::Bool(value) => ScrapedValue::Bool(value),
            Self::List(items) => ScrapedValue::List(items),
            Self::File(_) => return None,
        })
    }

    fn bytes(&self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            Self::List(items) => items.iter().map(String::len).sum::<usize>() + items.len(),
            Self::File(record) => record.name.len() + record.path.display().len(),
            Self::Integer(_) | Self::Time(_) | Self::Number(_) | Self::Bool(_) => 8,
        }
    }
}

/// The byte cost of one stored field set.
fn fields_bytes(fields: &CachedFields) -> usize {
    fields
        .iter()
        .map(|(name, value)| name.as_str().len() + value.bytes())
        .sum()
}

/// A bounded least-recently-used cache, capped by entries and by bytes.
/// Never written to disk.
#[derive(Debug)]
pub(crate) struct ScrapeCache {
    entries: HashMap<CacheKey, (CachedFields, u64)>,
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

    /// Drops every entry cached for one plugin's views (Requirement 47.7).
    pub(crate) fn discard_plugin(&mut self, plugin: &crate::manifest::PluginId) {
        let doomed: Vec<CacheKey> = self
            .entries
            .keys()
            .filter(|key| key.view.plugin() == plugin)
            .cloned()
            .collect();
        for key in doomed {
            if let Some((fields, _)) = self.entries.remove(&key) {
                self.bytes = self.bytes.saturating_sub(fields_bytes(&fields));
            }
            self.by_tick.retain(|_, stored| stored != &key);
        }
    }

    /// Looks one key up, refreshing its tick on a hit.
    ///
    /// A `file` value is re-issued as a current Session_Id only while its path
    /// is still at or below the entry the cache key belongs to. Any other
    /// value, or a file that left the entry, is missing.
    pub(crate) fn get(
        &mut self,
        key: &CacheKey,
        ids: &mut IdTable,
        scraped: &VfsPath,
    ) -> Option<ScrapedFields> {
        let (fields, tick) = self.entries.get(key)?.clone();
        self.touch(key, tick);
        let mut out = ScrapedFields::new();
        for (name, value) in fields {
            match value {
                CachedValue::File(record) => {
                    if !record.path.is_within(scraped) || (record.hidden && !ids.show_hidden()) {
                        continue;
                    }
                    let id = ids.issue_record(record);
                    out.insert(name, ScrapedValue::File(id));
                }
                other => {
                    if let Some(value) = other.into_scraped() {
                        out.insert(name, value);
                    }
                }
            }
        }
        Some(out)
    }

    /// Stores one result, evicting the least recently used entries while the
    /// cache is over either bound. The stored entry itself is never evicted
    /// by its own store.
    pub(crate) fn store(&mut self, key: CacheKey, fields: &ScrapedFields, ids: &IdTable) {
        let mut cached = CachedFields::new();
        for (name, value) in fields {
            if let Some(value) = CachedValue::from_scraped(value, ids) {
                cached.insert(name.clone(), value);
            }
        }
        let add = fields_bytes(&cached);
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
        self.entries.insert(key.clone(), (cached, tick));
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
            let entries: Vec<(CacheKey, CachedFields)> = self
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
    use engine_core::{Entry, EntryKind, ProviderId};
    use proptest::prelude::*;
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

    fn table() -> (IdTable, VfsPath) {
        let mut table = IdTable::new();
        let provider = ProviderId::new("test");
        let root =
            VfsPath::new(provider, std::env::temp_dir().join("morph-cache")).expect("absolute");
        table.open(root.clone());
        (table, root)
    }

    #[test]
    fn a_stored_key_hits_and_a_different_component_misses() {
        let (ids, root) = table();
        let mut cache = ScrapeCache::new();
        cache.store(key(1), &fields("one"), &ids);
        let mut ids = ids;
        assert_eq!(cache.get(&key(1), &mut ids, &root), Some(fields("one")));
        assert_eq!(cache.get(&key(2), &mut ids, &root), None);

        let other = CacheKey::new(view(), EntryId::new("e1"), Some(1), Some(2), &spec(1));
        assert_eq!(cache.get(&other, &mut ids, &root), None);
        let version = CacheKey::new(view(), EntryId::new("e1"), Some(1), Some(1), &spec(2));
        assert_eq!(cache.get(&version, &mut ids, &root), None);
    }

    #[test]
    fn the_least_recently_used_entry_is_evicted() {
        let (ids, root) = table();
        let mut cache = ScrapeCache::new();
        // Fill to capacity with a small stand-in capacity by evicting directly.
        for index in 0..CACHE_CAPACITY {
            cache.store(key(index), &fields("x"), &ids);
        }
        assert_eq!(cache.len(), CACHE_CAPACITY);
        // Touch key 0 so key 1 becomes the oldest.
        let mut ids = ids;
        let first = key(0);
        assert!(cache.get(&first, &mut ids, &root).is_some());
        cache.store(key(CACHE_CAPACITY), &fields("new"), &ids);
        assert_eq!(cache.len(), CACHE_CAPACITY);
        assert!(cache.get(&key(0), &mut ids, &root).is_some());
        assert!(cache.get(&key(1), &mut ids, &root).is_none());
        assert!(cache.get(&key(CACHE_CAPACITY), &mut ids, &root).is_some());
    }

    #[test]
    fn the_byte_cap_evicts_the_least_recently_used_entry() {
        let (ids, root) = table();
        let mut cache = ScrapeCache::with_byte_cap(24);
        // Each field set costs 5 bytes of name + 4 bytes of text.
        cache.store(key(1), &fields("aaaa"), &ids);
        cache.store(key(2), &fields("bbbb"), &ids);
        let mut ids = ids;
        assert!(
            cache.get(&key(1), &mut ids, &root).is_some(),
            "two sets fit the cap"
        );
        // A third store crosses the cap: key 2 is the least recently used.
        cache.store(key(3), &fields("cccc"), &ids);
        assert!(cache.get(&key(1), &mut ids, &root).is_some());
        assert!(
            cache.get(&key(2), &mut ids, &root).is_none(),
            "the oldest was evicted"
        );
        assert!(
            cache.get(&key(3), &mut ids, &root).is_some(),
            "the stored entry survived"
        );
    }

    #[test]
    fn a_cached_file_is_reissued_in_the_current_session() {
        let mut ids = IdTable::new();
        let provider = ProviderId::new("test");
        let root = VfsPath::new(provider.clone(), std::env::temp_dir().join("morph-cache"))
            .expect("absolute");
        ids.open(root.clone());
        let poster = VfsPath::new(
            provider,
            std::env::temp_dir().join("morph-cache/poster.png"),
        )
        .expect("absolute");
        let entry = Entry {
            id: EntryId::new("poster"),
            path: poster.clone(),
            display_name: "poster.png".to_owned(),
            kind: EntryKind::File,
            size: Some(4),
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        };
        let first = ids.entry_id(&entry, 1);
        let mut fields = ScrapedFields::new();
        fields.insert(
            FieldName::new("poster").expect("field"),
            ScrapedValue::File(first.clone()),
        );
        let mut cache = ScrapeCache::new();
        cache.store(key(1), &fields, &ids);

        // A new Location_Session drops every id, but the cache survives.
        let (_, _) = ids.open(root.clone());
        assert!(ids.lookup(&first).is_none());
        let hit = cache.get(&key(1), &mut ids, &root).expect("hit");
        let ScrapedValue::File(current) = hit
            .get(&FieldName::new("poster").expect("field"))
            .expect("poster")
        else {
            panic!("not a file value");
        };
        assert_ne!(current, &first);
        assert_eq!(
            ids.lookup(current).expect("current record").name,
            "poster.png"
        );
    }

    #[test]
    fn a_cached_file_outside_the_scraped_entry_is_missing() {
        let mut ids = IdTable::new();
        let provider = ProviderId::new("test");
        let root = VfsPath::new(provider.clone(), std::env::temp_dir().join("morph-cache"))
            .expect("absolute");
        ids.open(root.clone());
        let outside = VfsPath::new(provider, std::env::temp_dir().join("morph-cache/other.png"))
            .expect("absolute");
        let entry = Entry {
            id: EntryId::new("other"),
            path: outside,
            display_name: "other.png".to_owned(),
            kind: EntryKind::File,
            size: Some(4),
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        };
        let id = ids.entry_id(&entry, 1);
        let mut fields = ScrapedFields::new();
        fields.insert(
            FieldName::new("poster").expect("field"),
            ScrapedValue::File(id),
        );
        let mut cache = ScrapeCache::new();
        cache.store(key(1), &fields, &ids);
        let scraped = root.join("game").expect("folder");
        let hit = cache.get(&key(1), &mut ids, &scraped).expect("hit");
        assert!(hit.is_empty(), "the file is not below the scraped entry");
    }

    // Feature: plugin-render-actions-scrapers, Property 10: The scrape cache is bounded and hits only on stored keys
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn lookups_hit_only_stored_keys(ops in proptest::collection::vec((0_usize..50, any::<bool>()), 0..100)) {
            let (ids, root) = table();
            let mut ids = ids;
            let mut cache = ScrapeCache::new();
            let mut stored = std::collections::HashSet::new();
            for (index, store) in ops {
                let key = key(index);
                if store {
                    cache.store(key.clone(), &fields("v"), &ids);
                    stored.insert(index);
                } else if stored.contains(&index) {
                    prop_assert!(cache.get(&key, &mut ids, &root).is_some());
                }
                prop_assert!(cache.len() <= CACHE_CAPACITY);
            }
        }
    }
}
