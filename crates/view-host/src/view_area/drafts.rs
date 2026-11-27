//! The pure draft store that keeps typed values visible before the plugin
//! catches up.

use std::collections::{HashMap, VecDeque};

use view_model::field::ElementId;

/// The most emitted values a draft remembers.
pub(crate) const HISTORY_LIMIT: usize = 32;

/// A value shown by an input, toggle or select.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftValue {
    /// A text input's value.
    Text(String),
    /// A toggle's value.
    Bool(bool),
    /// A select's chosen option value.
    Choice(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Draft {
    shown: DraftValue,
    sent: VecDeque<DraftValue>,
    base: Option<DraftValue>,
}

/// The drafts of one Definition, keyed by element id.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Drafts {
    by_id: HashMap<ElementId, Draft>,
}

impl Drafts {
    /// Records a user edit and returns nothing; the caller emits the action.
    ///
    /// `definition_value` is the value the last Definition gave this id, or
    /// `None` for a select whose value is absent.
    pub fn edit(
        &mut self,
        id: &ElementId,
        value: DraftValue,
        definition_value: Option<DraftValue>,
    ) {
        match self.by_id.get_mut(id) {
            Some(draft) => {
                draft.shown = value.clone();
                push_capped(&mut draft.sent, value);
            }
            None => {
                let mut sent = VecDeque::new();
                sent.push_back(value.clone());
                self.by_id.insert(
                    id.clone(),
                    Draft {
                        shown: value,
                        sent,
                        base: definition_value,
                    },
                );
            }
        }
    }

    /// Reconciles a draft with the value in a new Definition.
    pub fn reconcile(&mut self, id: &ElementId, definition_value: Option<DraftValue>) {
        let Some(draft) = self.by_id.get_mut(id) else {
            return;
        };

        let same_as_shown = definition_value.as_ref() == Some(&draft.shown);
        if same_as_shown {
            self.by_id.remove(id);
            return;
        }

        let keep = match definition_value.as_ref() {
            Some(value) => {
                if let Some(position) = draft.sent.iter().position(|sent| sent == value) {
                    draft.sent.drain(..=position);
                    true
                } else {
                    Some(value) == draft.base.as_ref()
                }
            }
            // A select cleared by the plugin never equals a Choice.
            None => draft.base.is_none(),
        };

        if !keep {
            self.by_id.remove(id);
            return;
        }

        draft.base = definition_value;
    }

    /// Drops every draft whose id is not live.
    pub fn retain(&mut self, live: impl Fn(&ElementId) -> bool) {
        self.by_id.retain(|id, _| live(id));
    }

    /// The value to show instead of the Definition's value.
    pub fn shown(&self, id: &ElementId) -> Option<&DraftValue> {
        self.by_id.get(id).map(|draft| &draft.shown)
    }

    /// Drops every draft.
    pub fn clear(&mut self) {
        self.by_id.clear();
    }
}

fn push_capped(sent: &mut VecDeque<DraftValue>, value: DraftValue) {
    sent.push_back(value);
    while sent.len() > HISTORY_LIMIT {
        sent.pop_front();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> ElementId {
        ElementId::new(name).expect("valid id")
    }

    fn text(value: &str) -> Option<DraftValue> {
        Some(DraftValue::Text(value.to_owned()))
    }

    #[test]
    fn typing_main_flow_keeps_the_latest_displayed_value() {
        let mut drafts = Drafts::default();
        let search = id("search");

        drafts.edit(&search, DraftValue::Text("a".to_owned()), text(""));
        assert_eq!(
            drafts.shown(&search),
            Some(&DraftValue::Text("a".to_owned()))
        );

        drafts.edit(&search, DraftValue::Text("ab".to_owned()), text(""));
        // A stale echo of "a" keeps the draft and trims the history.
        drafts.reconcile(&search, text("a"));
        assert_eq!(
            drafts.shown(&search),
            Some(&DraftValue::Text("ab".to_owned()))
        );

        // The plugin catches up.
        drafts.reconcile(&search, text("ab"));
        assert_eq!(drafts.shown(&search), None);
    }

    #[test]
    fn a_plugin_that_ignores_input_keeps_the_draft() {
        let mut drafts = Drafts::default();
        let search = id("search");

        drafts.edit(&search, DraftValue::Text("x".to_owned()), text(""));
        // The Definition still has the previous value.
        drafts.reconcile(&search, text(""));
        assert_eq!(
            drafts.shown(&search),
            Some(&DraftValue::Text("x".to_owned()))
        );
    }

    #[test]
    fn a_plugin_set_value_wins() {
        let mut drafts = Drafts::default();
        let search = id("search");

        drafts.edit(&search, DraftValue::Text("x".to_owned()), text(""));
        drafts.reconcile(&search, text("plugin"));
        assert_eq!(drafts.shown(&search), None);
    }

    #[test]
    fn a_cleared_select_wins_over_a_choice() {
        let mut drafts = Drafts::default();
        let select = id("select");

        drafts.edit(
            &select,
            DraftValue::Choice("a".to_owned()),
            Some(DraftValue::Choice("a".to_owned())),
        );
        drafts.reconcile(&select, None);
        assert_eq!(drafts.shown(&select), None);
    }

    #[test]
    fn retain_drops_ids_that_left_the_definition() {
        let mut drafts = Drafts::default();
        let kept = id("kept");
        let gone = id("gone");

        drafts.edit(&kept, DraftValue::Bool(true), Some(DraftValue::Bool(false)));
        drafts.edit(&gone, DraftValue::Bool(true), Some(DraftValue::Bool(false)));
        drafts.retain(|id| id == &kept);

        assert!(drafts.shown(&kept).is_some());
        assert!(drafts.shown(&gone).is_none());
    }

    #[test]
    fn history_is_capped_at_32_from_the_oldest() {
        let mut drafts = Drafts::default();
        let search = id("search");

        for index in 0..40 {
            drafts.edit(&search, DraftValue::Text(index.to_string()), text(""));
        }
        let draft = drafts.by_id.get(&search).expect("draft");
        assert_eq!(draft.sent.len(), HISTORY_LIMIT);
        assert_eq!(draft.sent.back(), Some(&DraftValue::Text("39".to_owned())));
        assert_eq!(draft.sent.front(), Some(&DraftValue::Text("8".to_owned())));
    }

    // Feature: view-primitives, Property 2: Drafts never lose input
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        #[test]
        fn drafts_never_lose_input(
            edits in proptest::collection::vec(0usize..40, 1..30),
            echo_lag in 0usize..8,
        ) {
            let search = id("search");
            let mut drafts = Drafts::default();
            let mut emitted: Vec<String> = Vec::new();

            for (step, _edit) in edits.iter().enumerate() {
                let value = format!("v{step}");
                drafts.edit(
                    &search,
                    DraftValue::Text(value.clone()),
                    text(emitted.last().map_or("", String::as_str)),
                );
                emitted.push(value.clone());

                let index = emitted.len().saturating_sub(1 + echo_lag);
                let echo = emitted.get(index).cloned();
                if let Some(echo) = &echo {
                    drafts.reconcile(&search, text(echo));
                }

                match drafts.shown(&search) {
                    Some(shown) => proptest::prop_assert_eq!(
                        shown,
                        &DraftValue::Text(value.clone())
                    ),
                    None => proptest::prop_assert_eq!(echo, Some(value.clone())),
                }
            }

            let latest = emitted.last().expect("at least one edit").clone();
            drafts.reconcile(&search, text(&latest));
            proptest::prop_assert_eq!(drafts.shown(&search), None);
        }
    }

    // Feature: view-primitives, Property 3: Plugin-set values win
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        #[test]
        fn plugin_set_values_win(
            user in "[a-z]{1,8}",
            previous in "[a-z]{1,8}",
            plugin in "[A-Z]{1,8}",
        ) {
            let search = id("search");
            let mut drafts = Drafts::default();
            drafts.edit(
                &search,
                DraftValue::Text(user.clone()),
                Some(DraftValue::Text(previous)),
            );
            drafts.reconcile(&search, Some(DraftValue::Text(plugin.clone())));
            proptest::prop_assert_eq!(drafts.shown(&search), None);
        }
    }

    // Feature: view-primitives, Property 4: Draft history is bounded
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        #[test]
        fn history_is_bounded(count in 1usize..100) {
            let search = id("search");
            let mut drafts = Drafts::default();
            let mut last = String::new();
            for index in 0..count {
                last = format!("v{index}");
                drafts.edit(&search, DraftValue::Text(last.clone()), text(""));
            }
            let draft = drafts.by_id.get(&search).expect("draft");
            proptest::prop_assert!(draft.sent.len() <= HISTORY_LIMIT);
            proptest::prop_assert_eq!(draft.sent.back(), Some(&DraftValue::Text(last)));
        }
    }
}
