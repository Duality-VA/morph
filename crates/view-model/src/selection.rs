//! Host-owned selection state.

use std::collections::BTreeSet;

use crate::action::SessionId;

/// Host-owned selection (`view.md` §6.1). Gesture and range logic belongs to MOR-23.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Selection {
    ids: BTreeSet<SessionId>,
    anchor: Option<SessionId>,
    focus: Option<SessionId>,
}

impl Selection {
    /// The selected ids.
    pub fn ids(&self) -> &BTreeSet<SessionId> {
        &self.ids
    }

    /// The anchor id, when one exists.
    pub fn anchor(&self) -> Option<&SessionId> {
        self.anchor.as_ref()
    }

    /// The focused id, when one exists.
    pub fn focus(&self) -> Option<&SessionId> {
        self.focus.as_ref()
    }

    /// The number of selected ids.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether no id is selected.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Whether `id` is selected.
    pub fn contains(&self, id: &SessionId) -> bool {
        self.ids.contains(id)
    }

    /// Replaces the selection; anchor and focus become the first id given, or `None`.
    pub fn replace(&mut self, ids: impl IntoIterator<Item = SessionId>) {
        let mut set = BTreeSet::new();
        let mut first = None;

        for id in ids {
            if first.is_none() {
                first = Some(id.clone());
            }
            set.insert(id);
        }

        self.ids = set;
        self.anchor = first.clone();
        self.focus = first;
    }

    /// Clears the selection.
    pub fn clear(&mut self) {
        self.ids.clear();
        self.anchor = None;
        self.focus = None;
    }

    /// Keeps only ids for which `keep` is true; anchor and focus are dropped when removed.
    pub fn retain(&mut self, mut keep: impl FnMut(&SessionId) -> bool) {
        self.ids.retain(&mut keep);

        if self
            .anchor
            .as_ref()
            .is_some_and(|id| !self.ids.contains(id))
        {
            self.anchor = None;
        }
        if self.focus.as_ref().is_some_and(|id| !self.ids.contains(id)) {
            self.focus = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn session_strategy() -> impl Strategy<Value = SessionId> {
        any::<String>().prop_map(SessionId::new)
    }

    #[test]
    fn replace_sets_anchor_and_focus_to_the_first_id() {
        let mut selection = Selection::default();
        selection.replace([
            SessionId::new("e3"),
            SessionId::new("e1"),
            SessionId::new("e2"),
        ]);

        assert_eq!(selection.len(), 3);
        assert_eq!(selection.anchor(), Some(&SessionId::new("e3")));
        assert_eq!(selection.focus(), Some(&SessionId::new("e3")));
        assert!(selection.contains(&SessionId::new("e1")));
    }

    #[test]
    fn replace_with_nothing_clears_the_selection() {
        let mut selection = Selection::default();
        selection.replace([SessionId::new("e1")]);
        selection.replace([]);

        assert!(selection.is_empty());
        assert_eq!(selection.anchor(), None);
        assert_eq!(selection.focus(), None);
    }

    #[test]
    fn retain_drops_removed_anchor_and_focus() {
        let mut selection = Selection::default();
        selection.replace([SessionId::new("e1"), SessionId::new("e2")]);

        selection.retain(|id| id.as_str() == "e1");
        assert_eq!(selection.len(), 1);
        assert_eq!(selection.focus(), Some(&SessionId::new("e1")));

        selection.retain(|_| false);
        assert!(selection.is_empty());
        assert_eq!(selection.anchor(), None);
        assert_eq!(selection.focus(), None);
    }

    #[test]
    fn clear_removes_everything() {
        let mut selection = Selection::default();
        selection.replace([SessionId::new("e1")]);
        selection.clear();

        assert!(selection.is_empty());
        assert_eq!(selection.anchor(), None);
        assert_eq!(selection.focus(), None);
    }

    #[derive(Debug, Clone)]
    enum Operation {
        Replace(Vec<SessionId>),
        Retain(bool),
        Clear,
    }

    fn operation_strategy() -> impl Strategy<Value = Operation> {
        prop_oneof![
            proptest::collection::vec(session_strategy(), 0..5).prop_map(Operation::Replace),
            any::<bool>().prop_map(Operation::Retain),
            Just(Operation::Clear),
        ]
    }

    // Feature: view-frame, Property 9: Selection invariants
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn any_operation_sequence_keeps_the_invariants(
            operations in proptest::collection::vec(operation_strategy(), 0..12),
        ) {
            let mut selection = Selection::default();

            for operation in operations {
                match operation {
                    Operation::Replace(ids) => {
                        let first = ids.first().cloned();
                        selection.replace(ids);
                        prop_assert_eq!(selection.anchor().cloned(), first.clone());
                        prop_assert_eq!(selection.focus().cloned(), first);
                    }
                    Operation::Retain(keep_first) => {
                        let first = selection.ids().iter().next().cloned();
                        selection.retain(|id| keep_first && Some(id) == first.as_ref());
                    }
                    Operation::Clear => selection.clear(),
                }

                for id in [selection.anchor(), selection.focus()]
                    .into_iter()
                    .flatten()
                {
                    prop_assert!(selection.contains(id));
                }
            }
        }

        #[test]
        fn replace_keeps_exactly_the_given_ids(ids in proptest::collection::vec(session_strategy(), 0..20)) {
            let mut selection = Selection::default();
            selection.replace(ids.clone());

            let expected = ids.iter().cloned().collect::<BTreeSet<_>>();
            prop_assert_eq!(selection.ids(), &expected);
            prop_assert_eq!(selection.len(), expected.len());

            let first = ids.first().cloned();
            prop_assert_eq!(selection.anchor().cloned(), first.clone());
            prop_assert_eq!(selection.focus().cloned(), first);
        }

        #[test]
        fn retain_drops_anchor_and_focus_with_their_ids(
            ids in proptest::collection::vec(session_strategy(), 1..20),
            keep_first in any::<bool>(),
        ) {
            let mut selection = Selection::default();
            selection.replace(ids.clone());

            let kept = ids.first().cloned();
            selection.retain(|id| keep_first && Some(id) == kept.as_ref());

            if keep_first {
                prop_assert_eq!(selection.len(), 1);
                prop_assert_eq!(selection.anchor().cloned(), kept.clone());
                prop_assert_eq!(selection.focus().cloned(), kept);
            } else {
                prop_assert!(selection.is_empty());
                prop_assert_eq!(selection.anchor(), None);
                prop_assert_eq!(selection.focus(), None);
            }
        }
    }
}
