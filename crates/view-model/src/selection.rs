//! Host-owned selection state.

use std::collections::BTreeSet;

use crate::action::SessionId;

/// Host-owned selection (`view.md` §6.1). Gesture and range logic lives in this module.
///
/// The selected ids are unique because they are held in a `BTreeSet`. The anchor and
/// the focus may name entries that are not selected: Ctrl+click can deselect the anchor,
/// and Ctrl+move can move the focus without selecting (Requirement 7.8).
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

    /// Builds a selection from its parts.
    ///
    /// The anchor and the focus are kept exactly as given, even when they are not among
    /// the selected ids (Requirement 7.8). The gesture model uses this to represent a
    /// deselected anchor or a focus that is not selected.
    pub fn from_parts(
        ids: impl IntoIterator<Item = SessionId>,
        anchor: Option<SessionId>,
        focus: Option<SessionId>,
    ) -> Self {
        Self {
            ids: ids.into_iter().collect(),
            anchor,
            focus,
        }
    }

    /// Clears the selection.
    pub fn clear(&mut self) {
        self.ids.clear();
        self.anchor = None;
        self.focus = None;
    }

    /// Keeps only ids for which `keep` is true; anchor and focus are dropped when removed.
    ///
    /// This is the MOR-22 selected-set operation. It drops an anchor or focus that is
    /// not selected, so templates prune through the separate `prune` function instead
    /// (Requirement 10.8, decision T18).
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

/// How one resolved pointer or keyboard gesture changes the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectMode {
    /// Plain click or plain move: select only the target.
    Replace,
    /// Ctrl+click: toggle the target's membership.
    Toggle,
    /// Shift+click: select anchor..=target.
    Range,
    /// Ctrl+Shift+click: add anchor..=target.
    AddRange,
    /// Shift+move, with or without Ctrl, decided by the previous focus.
    KeyRange,
    /// Ctrl+move without Shift: move only the focus.
    FocusOnly,
}

/// One gesture the Selection_Model applies to a Display_Order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gesture {
    /// Act on one Entry_Row already resolved to its id.
    Select {
        /// The target entry.
        id: SessionId,
        /// How the target changes the selection.
        mode: SelectMode,
    },
    /// Clear the selected ids, the anchor and the focus.
    Clear,
    /// Ctrl+Space: toggle the focused entry's membership.
    ToggleFocus,
}

/// Applies one gesture against the Entry_Row ids of a Display_Order.
///
/// `order` holds the Entry_Rows in Display_Order with Group_Headers removed. A gesture
/// naming an id absent from `order` is ignored (Requirement 7.9, 10.5). The result keeps
/// every selected id, the anchor and the focus among `order` whenever `current` does.
pub fn apply(current: &Selection, order: &[SessionId], gesture: Gesture) -> Selection {
    match gesture {
        Gesture::Clear => Selection::default(),
        Gesture::ToggleFocus => {
            let Some(focus) = current.focus() else {
                return current.clone();
            };
            if !order.contains(focus) {
                return current.clone();
            }

            let mut ids = current.ids.clone();
            if !ids.remove(focus) {
                ids.insert(focus.clone());
            }
            Selection::from_parts(ids, Some(focus.clone()), Some(focus.clone()))
        }
        Gesture::Select { id, mode } => {
            let Some(index) = order.iter().position(|candidate| candidate == &id) else {
                return current.clone();
            };
            let anchor_index = current
                .anchor()
                .and_then(|anchor| order.iter().position(|candidate| candidate == anchor));
            let previous_focus_index = current
                .focus()
                .and_then(|focus| order.iter().position(|candidate| candidate == focus));

            match mode {
                SelectMode::Replace => replace_with(&id),
                SelectMode::Toggle => {
                    let mut ids = current.ids.clone();
                    if !ids.remove(&id) {
                        ids.insert(id.clone());
                    }
                    Selection::from_parts(ids, Some(id.clone()), Some(id.clone()))
                }
                SelectMode::Range => {
                    let Some(anchor) = anchor_index else {
                        return replace_with(&id);
                    };
                    Selection::from_parts(
                        slice(order, anchor, index),
                        current.anchor().cloned(),
                        Some(id),
                    )
                }
                SelectMode::AddRange => {
                    let mut ids = current.ids.clone();
                    if let Some(anchor) = anchor_index {
                        ids.extend(slice(order, anchor, index));
                        Selection::from_parts(ids, current.anchor().cloned(), Some(id))
                    } else {
                        ids.insert(id.clone());
                        Selection::from_parts(ids, Some(id.clone()), Some(id))
                    }
                }
                SelectMode::KeyRange => {
                    let Some(focus) = previous_focus_index else {
                        return replace_with(&id);
                    };
                    if let Some(anchor) = anchor_index {
                        Selection::from_parts(
                            slice(order, anchor, index),
                            current.anchor().cloned(),
                            Some(id),
                        )
                    } else {
                        Selection::from_parts(
                            slice(order, focus, index),
                            current.focus().cloned(),
                            Some(id),
                        )
                    }
                }
                SelectMode::FocusOnly => {
                    if previous_focus_index.is_some() {
                        Selection::from_parts(
                            current.ids.clone(),
                            current.anchor().cloned(),
                            Some(id),
                        )
                    } else {
                        replace_with(&id)
                    }
                }
            }
        }
    }
}

/// The Selection holding every Entry_Row, anchored on the first.
///
/// The current focus is kept when it is still an Entry_Row and is the first Entry_Row
/// otherwise (Requirement 10.7).
pub fn select_all(current: &Selection, order: &[SessionId]) -> Selection {
    let first = order.first().cloned();
    let focus = current
        .focus()
        .filter(|focus| order.contains(focus))
        .cloned()
        .or_else(|| first.clone());

    Selection::from_parts(order.iter().cloned(), first, focus)
}

/// Removes selected ids that are not Entry_Rows of `order`.
///
/// An anchor or focus that is still in `order` is kept even when it is not selected;
/// an anchor or focus outside `order` is cleared (Requirements 7.8, 10.8, Q16). This is
/// the template's pruning rule; `Selection::retain` remains the selected-set operation.
pub fn prune(current: &Selection, order: &[SessionId]) -> Selection {
    let in_order: std::collections::HashSet<&SessionId> = order.iter().collect();
    let ids: Vec<SessionId> = current
        .ids
        .iter()
        .filter(|id| in_order.contains(*id))
        .cloned()
        .collect();
    let anchor = current
        .anchor
        .as_ref()
        .filter(|id| in_order.contains(*id))
        .cloned();
    let focus = current
        .focus
        .as_ref()
        .filter(|id| in_order.contains(*id))
        .cloned();

    Selection::from_parts(ids, anchor, focus)
}

fn slice(order: &[SessionId], left: usize, right: usize) -> Vec<SessionId> {
    let (start, end) = if left <= right {
        (left, right)
    } else {
        (right, left)
    };
    order[start..=end].to_vec()
}

fn replace_with(id: &SessionId) -> Selection {
    Selection::from_parts([id.clone()], Some(id.clone()), Some(id.clone()))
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

    #[test]
    fn from_parts_allows_an_unselected_anchor_and_focus() {
        let selection = Selection::from_parts(
            [SessionId::new("e1")],
            Some(SessionId::new("e2")),
            Some(SessionId::new("e3")),
        );

        assert_eq!(selection.ids().len(), 1);
        assert!(!selection.contains(&SessionId::new("e2")));
        assert!(!selection.contains(&SessionId::new("e3")));
        assert_eq!(selection.anchor(), Some(&SessionId::new("e2")));
        assert_eq!(selection.focus(), Some(&SessionId::new("e3")));
    }

    #[test]
    fn retain_still_drops_an_unselected_anchor_and_focus() {
        let mut selection = Selection::from_parts(
            [SessionId::new("e1")],
            Some(SessionId::new("e2")),
            Some(SessionId::new("e3")),
        );

        selection.retain(|_| true);

        assert_eq!(selection.ids().len(), 1);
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

                // The narrowed invariant no longer requires the anchor or the focus to
                // be selected (Requirement 7.8, R2).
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

    fn ids(values: &[&str]) -> Vec<SessionId> {
        values.iter().map(|value| SessionId::new(*value)).collect()
    }

    fn selection(values: &[&str], anchor: Option<&str>, focus: Option<&str>) -> Selection {
        Selection::from_parts(
            values.iter().map(|value| SessionId::new(*value)),
            anchor.map(SessionId::new),
            focus.map(SessionId::new),
        )
    }

    #[test]
    fn pointer_gestures_follow_the_selection_table() {
        let order = ids(&["a", "b", "c", "d"]);

        assert_eq!(
            apply(
                &selection(&["a", "b"], Some("b"), Some("b")),
                &order,
                Gesture::Select {
                    id: SessionId::new("c"),
                    mode: SelectMode::Replace,
                },
            ),
            selection(&["c"], Some("c"), Some("c"))
        );

        assert_eq!(
            apply(
                &selection(&["a", "b"], Some("b"), Some("b")),
                &order,
                Gesture::Select {
                    id: SessionId::new("b"),
                    mode: SelectMode::Toggle,
                },
            ),
            selection(&["a"], Some("b"), Some("b"))
        );

        assert_eq!(
            apply(
                &selection(&["b"], Some("b"), Some("b")),
                &order,
                Gesture::Select {
                    id: SessionId::new("d"),
                    mode: SelectMode::Range,
                },
            ),
            selection(&["b", "c", "d"], Some("b"), Some("d"))
        );

        assert_eq!(
            apply(
                &selection(&["d"], Some("d"), Some("d")),
                &order,
                Gesture::Select {
                    id: SessionId::new("b"),
                    mode: SelectMode::Range,
                },
            ),
            selection(&["b", "c", "d"], Some("d"), Some("b"))
        );

        assert_eq!(
            apply(
                &selection(&["c"], Some("a"), Some("c")),
                &order,
                Gesture::Select {
                    id: SessionId::new("d"),
                    mode: SelectMode::AddRange,
                },
            ),
            selection(&["a", "b", "c", "d"], Some("a"), Some("d"))
        );

        assert_eq!(
            apply(
                &selection(&["c"], None, Some("c")),
                &order,
                Gesture::Select {
                    id: SessionId::new("b"),
                    mode: SelectMode::AddRange,
                },
            ),
            selection(&["b", "c"], Some("b"), Some("b"))
        );

        assert_eq!(
            apply(
                &selection(&["a"], Some("missing"), Some("b")),
                &order,
                Gesture::Select {
                    id: SessionId::new("d"),
                    mode: SelectMode::Range,
                },
            ),
            selection(&["d"], Some("d"), Some("d"))
        );

        assert_eq!(
            apply(
                &selection(&["a"], Some("b"), Some("b")),
                &order,
                Gesture::Select {
                    id: SessionId::new("missing"),
                    mode: SelectMode::Replace,
                },
            ),
            selection(&["a"], Some("b"), Some("b"))
        );

        assert_eq!(
            apply(
                &selection(&["a"], Some("a"), Some("a")),
                &order,
                Gesture::Clear
            ),
            Selection::default()
        );
    }

    #[test]
    fn keyboard_modes_follow_their_branch_rules() {
        let order = ids(&["a", "b", "c", "d"]);

        assert_eq!(
            apply(
                &selection(&["b"], Some("b"), Some("b")),
                &order,
                Gesture::Select {
                    id: SessionId::new("d"),
                    mode: SelectMode::KeyRange,
                },
            ),
            selection(&["b", "c", "d"], Some("b"), Some("d"))
        );

        assert_eq!(
            apply(
                &selection(&["c"], None, Some("c")),
                &order,
                Gesture::Select {
                    id: SessionId::new("d"),
                    mode: SelectMode::KeyRange,
                },
            ),
            selection(&["c", "d"], Some("c"), Some("d"))
        );

        assert_eq!(
            apply(
                &selection(&["a"], Some("a"), None),
                &order,
                Gesture::Select {
                    id: SessionId::new("c"),
                    mode: SelectMode::KeyRange,
                },
            ),
            selection(&["c"], Some("c"), Some("c"))
        );

        assert_eq!(
            apply(
                &selection(&["a"], Some("a"), Some("b")),
                &order,
                Gesture::Select {
                    id: SessionId::new("d"),
                    mode: SelectMode::FocusOnly,
                },
            ),
            selection(&["a"], Some("a"), Some("d"))
        );

        assert_eq!(
            apply(
                &selection(&["a"], Some("a"), None),
                &order,
                Gesture::Select {
                    id: SessionId::new("c"),
                    mode: SelectMode::FocusOnly,
                },
            ),
            selection(&["c"], Some("c"), Some("c"))
        );

        assert_eq!(
            apply(
                &selection(&["a"], Some("a"), Some("a")),
                &order,
                Gesture::ToggleFocus,
            ),
            selection(&[], Some("a"), Some("a"))
        );
    }

    #[test]
    fn select_all_covers_the_order_examples() {
        let order = ids(&["a", "b", "c"]);
        assert_eq!(
            select_all(&selection(&["b"], Some("b"), Some("b")), &order),
            selection(&["a", "b", "c"], Some("a"), Some("b"))
        );
        assert_eq!(
            select_all(&selection(&[], None, Some("missing")), &order),
            selection(&["a", "b", "c"], Some("a"), Some("a"))
        );
        assert_eq!(select_all(&Selection::default(), &[]), Selection::default());
    }

    fn selection_from_indices(
        order: &[SessionId],
        selected: &[usize],
        anchor: Option<usize>,
        focus: Option<usize>,
    ) -> Selection {
        Selection::from_parts(
            selected
                .iter()
                .filter_map(|index| order.get(*index).cloned()),
            anchor.and_then(|index| order.get(index).cloned()),
            focus.and_then(|index| order.get(index).cloned()),
        )
    }

    fn order_from_indices(mut indices: Vec<u8>) -> Vec<SessionId> {
        indices.sort_unstable();
        indices.dedup();
        indices
            .into_iter()
            .map(|index| SessionId::new(index.to_string()))
            .collect()
    }

    fn pointer_mode_strategy() -> impl Strategy<Value = SelectMode> {
        prop_oneof![
            Just(SelectMode::Replace),
            Just(SelectMode::Toggle),
            Just(SelectMode::Range),
            Just(SelectMode::AddRange),
        ]
    }

    fn any_mode_strategy() -> impl Strategy<Value = SelectMode> {
        prop_oneof![
            Just(SelectMode::Replace),
            Just(SelectMode::Toggle),
            Just(SelectMode::Range),
            Just(SelectMode::AddRange),
            Just(SelectMode::KeyRange),
            Just(SelectMode::FocusOnly),
        ]
    }

    // Feature: view-templates, Property 5: The selection stays within the Display_Order
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn every_gesture_keeps_the_selection_within_the_order(
            order_indices in proptest::collection::vec(0u8..8, 0..8),
            selected in proptest::collection::vec(0usize..8, 0..8),
            anchor in proptest::option::of(0usize..8),
            focus in proptest::option::of(0usize..8),
            id_index in 0usize..=8,
            mode in any_mode_strategy(),
            kind in 0u8..3,
        ) {
            let order = order_from_indices(order_indices);
            let selected: Vec<usize> = selected
                .into_iter()
                .filter(|index| *index < order.len())
                .collect();
            let anchor = anchor.filter(|index| *index < order.len());
            let focus = focus.filter(|index| *index < order.len());
            let current = selection_from_indices(&order, &selected, anchor, focus);
            let gesture = match kind {
                0 => Gesture::Select {
                    id: order.get(id_index).cloned().unwrap_or_else(|| SessionId::new("missing")),
                    mode,
                },
                1 => Gesture::Clear,
                _ => Gesture::ToggleFocus,
            };

            let next = apply(&current, &order, gesture);
            for id in next.ids() {
                prop_assert!(order.contains(id));
            }
            for id in [next.anchor(), next.focus()].into_iter().flatten() {
                prop_assert!(order.contains(id));
            }
        }
    }

    #[derive(Debug, Clone)]
    struct ReferenceSelection {
        ids: BTreeSet<SessionId>,
        anchor: Option<SessionId>,
        focus: Option<SessionId>,
    }

    impl ReferenceSelection {
        fn from_selection(selection: &Selection) -> Self {
            Self {
                ids: selection.ids.clone(),
                anchor: selection.anchor.clone(),
                focus: selection.focus.clone(),
            }
        }

        fn into_selection(self) -> Selection {
            Selection::from_parts(self.ids, self.anchor, self.focus)
        }
    }

    fn reference_apply(
        mut current: ReferenceSelection,
        order: &[SessionId],
        id: Option<&SessionId>,
        mode: SelectMode,
        clear: bool,
    ) -> ReferenceSelection {
        if clear {
            return ReferenceSelection {
                ids: BTreeSet::new(),
                anchor: None,
                focus: None,
            };
        }

        let Some(id) = id else {
            return current;
        };
        let Some(index) = order.iter().position(|candidate| candidate == id) else {
            return current;
        };
        let anchor_index = current
            .anchor
            .as_ref()
            .and_then(|anchor| order.iter().position(|candidate| candidate == anchor));

        match mode {
            SelectMode::Replace => ReferenceSelection {
                ids: BTreeSet::from([id.clone()]),
                anchor: Some(id.clone()),
                focus: Some(id.clone()),
            },
            SelectMode::Toggle => {
                if !current.ids.remove(id) {
                    current.ids.insert(id.clone());
                }
                current.anchor = Some(id.clone());
                current.focus = Some(id.clone());
                current
            }
            SelectMode::Range => {
                let Some(anchor) = anchor_index else {
                    return ReferenceSelection {
                        ids: BTreeSet::from([id.clone()]),
                        anchor: Some(id.clone()),
                        focus: Some(id.clone()),
                    };
                };
                ReferenceSelection {
                    ids: slice(order, anchor, index).into_iter().collect(),
                    anchor: current.anchor,
                    focus: Some(id.clone()),
                }
            }
            SelectMode::AddRange => {
                if let Some(anchor) = anchor_index {
                    current.ids.extend(slice(order, anchor, index));
                    current.focus = Some(id.clone());
                    current
                } else {
                    current.ids.insert(id.clone());
                    current.anchor = Some(id.clone());
                    current.focus = Some(id.clone());
                    current
                }
            }
            SelectMode::KeyRange | SelectMode::FocusOnly => {
                unreachable!("the pointer reference model has pointer modes only")
            }
        }
    }

    // Feature: view-templates, Property 6: The Selection_Model matches the reference model
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn pointer_selection_matches_the_reference_model(
            order_indices in proptest::collection::vec(0u8..8, 0..8),
            selected in proptest::collection::vec(0usize..8, 0..8),
            anchor in proptest::option::of(0usize..=8),
            focus in proptest::option::of(0usize..=8),
            gestures in proptest::collection::vec(
                (0usize..=8, pointer_mode_strategy(), any::<bool>()),
                0..8,
            ),
        ) {
            let order = order_from_indices(order_indices);
            let selected: Vec<usize> = selected
                .into_iter()
                .filter(|index| *index < order.len())
                .collect();
            let anchor = anchor.and_then(|index| order.get(index).cloned());
            let focus = focus.and_then(|index| order.get(index).cloned());
            let mut actual = Selection::from_parts(
                selected.iter().filter_map(|index| order.get(*index).cloned()),
                anchor.clone(),
                focus.clone(),
            );
            let mut reference = ReferenceSelection::from_selection(&actual);

            for (id_index, mode, clear) in gestures {
                let id = order.get(id_index).cloned();
                actual = apply(
                    &actual,
                    &order,
                    if clear {
                        Gesture::Clear
                    } else {
                        Gesture::Select {
                            id: id.clone().unwrap_or_else(|| SessionId::new("missing")),
                            mode,
                        }
                    },
                );
                reference = reference_apply(reference, &order, id.as_ref(), mode, clear);
                prop_assert_eq!(actual.clone(), reference.clone().into_selection());
            }
        }
    }

    // Feature: view-templates, Property 7: Select-all covers the Display_Order
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn select_all_covers_the_order(
            order_indices in proptest::collection::vec(0u8..8, 0..8),
            selected in proptest::collection::vec(0usize..8, 0..8),
            focus in proptest::option::of(0usize..=8),
        ) {
            let order = order_from_indices(order_indices);
            let selected: Vec<usize> = selected
                .into_iter()
                .filter(|index| *index < order.len())
                .collect();
            let focus = focus.and_then(|index| order.get(index).cloned());
            let current = Selection::from_parts(
                selected.iter().filter_map(|index| order.get(*index).cloned()),
                None,
                focus,
            );

            let all = select_all(&current, &order);
            let expected_ids: BTreeSet<SessionId> = order.iter().cloned().collect();
            prop_assert_eq!(all.ids(), &expected_ids);
            prop_assert_eq!(all.anchor().cloned(), order.first().cloned());
            let expected_focus = current
                .focus()
                .filter(|focus| order.contains(focus))
                .cloned()
                .or_else(|| order.first().cloned());
            prop_assert_eq!(all.focus().cloned(), expected_focus);
        }
    }

    #[test]
    fn prune_keeps_an_unselected_in_order_anchor_and_focus() {
        let order = ids(&["a", "b", "c"]);
        let current = selection(&["a", "c"], Some("b"), Some("b"));

        assert_eq!(
            prune(&current, &order),
            selection(&["a", "c"], Some("b"), Some("b"))
        );
    }

    #[test]
    fn prune_drops_out_of_order_ids_anchor_and_focus() {
        let order = ids(&["a", "b", "c"]);
        let current = selection(&["a", "b", "missing"], Some("missing"), Some("b"));

        let pruned = prune(&current, &order);
        assert_eq!(pruned, selection(&["a", "b"], None, Some("b")));
        assert_eq!(prune(&pruned, &order), pruned);
    }

    // Feature: view-templates, Property 8: Prune keeps exactly what is still shown
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn prune_keeps_exactly_what_is_still_shown(
            order_indices in proptest::collection::vec(0u8..8, 0..8),
            selected in proptest::collection::vec(0usize..8, 0..8),
            anchor in proptest::option::of(0usize..=8),
            focus in proptest::option::of(0usize..=8),
        ) {
            let order = order_from_indices(order_indices);
            let missing = || SessionId::new("missing");
            let current = Selection::from_parts(
                selected.iter().map(|index| {
                    order.get(*index).cloned().unwrap_or_else(missing)
                }),
                anchor.map(|index| order.get(index).cloned().unwrap_or_else(missing)),
                focus.map(|index| order.get(index).cloned().unwrap_or_else(missing)),
            );

            let pruned = prune(&current, &order);
            let expected_ids: BTreeSet<SessionId> = current
                .ids()
                .iter()
                .filter(|id| order.contains(id))
                .cloned()
                .collect();
            prop_assert_eq!(pruned.ids(), &expected_ids);
            prop_assert_eq!(
                pruned.anchor().cloned(),
                current.anchor().filter(|id| order.contains(id)).cloned()
            );
            prop_assert_eq!(
                pruned.focus().cloned(),
                current.focus().filter(|id| order.contains(id)).cloned()
            );
            prop_assert_eq!(prune(&pruned, &order), pruned);
        }
    }
}
