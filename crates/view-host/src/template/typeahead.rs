//! Type-ahead over the current Display_Order (`view.md` §6.1).

use std::time::{Duration, Instant};

use view_model::action::SessionId;

use crate::template::store::EntryStore;

/// The typed prefix and the instant of its last character.
#[derive(Debug, Clone, Default)]
pub struct TypeAhead {
    buffer: String,
    last: Option<Instant>,
}

impl TypeAhead {
    /// Appends a character, or restarts the buffer after a one-second pause.
    pub fn push(&mut self, c: char, now: Instant) -> &str {
        let continue_buffer = self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < Duration::from_secs(1));
        if !continue_buffer {
            self.buffer.clear();
        }
        self.buffer.push(c);
        self.last = Some(now);
        &self.buffer
    }

    /// Clears the buffer.
    pub fn clear(&mut self) {
        self.buffer.clear();
        self.last = None;
    }

    /// Whether the buffer is non-empty and younger than one second.
    pub fn is_active(&self, now: Instant) -> bool {
        !self.buffer.is_empty()
            && self
                .last
                .is_some_and(|last| now.saturating_duration_since(last) < Duration::from_secs(1))
    }
}

/// Finds the first matching entry in Display_Order, wrapping once.
pub fn search(
    store: &EntryStore,
    order: &[SessionId],
    focus: Option<&SessionId>,
    buffer: &str,
) -> Option<SessionId> {
    if order.is_empty() || buffer.is_empty() {
        return None;
    }

    let prefix = lowercase(buffer);
    let focus_index = focus.and_then(|focus| order.iter().position(|id| id == focus));
    let start = match (focus_index, buffer.chars().count()) {
        (Some(index), 1) => (index + 1) % order.len(),
        (Some(index), _) => index,
        (None, _) => 0,
    };

    for offset in 0..order.len() {
        let id = &order[(start + offset) % order.len()];
        let Some(entry) = store.get(id) else {
            continue;
        };
        if lowercase(&entry.name).starts_with(&prefix) {
            return Some(id.clone());
        }
    }
    None
}

fn lowercase(value: &str) -> String {
    value.chars().flat_map(char::to_lowercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::store::FixtureStore;

    fn ids(values: &[&str]) -> Vec<SessionId> {
        values.iter().map(|value| SessionId::new(*value)).collect()
    }

    #[test]
    fn buffer_continues_within_999_ms_and_restarts_at_1_s() {
        let start = Instant::now();
        let mut buffer = TypeAhead::default();
        assert_eq!(buffer.push('a', start), "a");
        assert_eq!(buffer.push('b', start + Duration::from_millis(999)), "ab");
        assert_eq!(buffer.push('c', start + Duration::from_millis(1_999)), "c");
        assert!(!buffer.is_active(start + Duration::from_millis(2_999)));
    }

    #[test]
    fn search_wraps_and_finds_children_and_starts_at_the_first_without_focus() {
        let mut store = FixtureStore::store(vec![
            FixtureStore::file("a", "alpha"),
            FixtureStore::file("b", "beta"),
        ]);
        store.set_children(
            SessionId::new("d"),
            vec![
                FixtureStore::file("c", "charlie"),
                FixtureStore::file("d1", "delta"),
            ],
        );
        let order = ids(&["a", "b"]);
        assert_eq!(
            search(&store, &order, Some(&SessionId::new("b")), "a"),
            Some(SessionId::new("a"))
        );
        assert_eq!(
            search(&store, &order, Some(&SessionId::new("a")), "a"),
            Some(SessionId::new("a"))
        );

        let tree_order = ids(&["a", "b", "c", "d1"]);
        assert_eq!(
            search(&store, &tree_order, None, "d"),
            Some(SessionId::new("d1"))
        );
        assert_eq!(
            search(&store, &tree_order, Some(&SessionId::new("a")), "c"),
            Some(SessionId::new("c"))
        );
    }

    #[test]
    fn no_match_and_case_folding() {
        let store = FixtureStore::store(vec![FixtureStore::file("a", "Alpha")]);
        let order = ids(&["a"]);
        assert_eq!(
            search(&store, &order, None, "ALP"),
            Some(SessionId::new("a"))
        );
        assert_eq!(search(&store, &order, None, "z"), None);
    }

    // Feature: view-templates, Property 9: Type-ahead finds the next match and wraps once
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        #[test]
        fn search_matches_a_naive_scan(
            names in proptest::collection::vec("[a-zA-Z0-9]{0,10}", 1..8),
            focus_index in proptest::option::of(0usize..8),
            buffer in "[a-zA-Z0-9]{1,4}",
        ) {
            let entries: Vec<_> = names
                .iter()
                .enumerate()
                .map(|(index, name)| FixtureStore::file(&index.to_string(), name))
                .collect();
            let store = FixtureStore::store(entries);
            let order: Vec<SessionId> = (0..names.len()).map(|index| SessionId::new(index.to_string())).collect();
            let focus = focus_index
                .filter(|index| *index < order.len())
                .map(|index| order[index].clone());
            let expected = naive(&store, &order, focus.as_ref(), &buffer);
            proptest::prop_assert_eq!(search(&store, &order, focus.as_ref(), &buffer), expected);
        }
    }

    fn naive(
        store: &EntryStore,
        order: &[SessionId],
        focus: Option<&SessionId>,
        buffer: &str,
    ) -> Option<SessionId> {
        let prefix = lowercase(buffer);
        let focus_index = focus.and_then(|focus| order.iter().position(|id| id == focus));
        let start = match (focus_index, buffer.chars().count()) {
            (Some(index), 1) => (index + 1) % order.len(),
            (Some(index), _) => index,
            (None, _) => 0,
        };
        for offset in 0..order.len() {
            let id = &order[(start + offset) % order.len()];
            if let Some(entry) = store.get(id)
                && lowercase(&entry.name).starts_with(&prefix)
            {
                return Some(id.clone());
            }
        }
        None
    }
}
