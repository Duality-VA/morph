//! Score normalisation, the score board, and the pure view-choice policy.
//!
//! Why this file exists: scoring and choosing must be deterministic and testable without Lua, and this is the only place that decides them.

use std::collections::{BTreeMap, BTreeSet};

use crate::manifest::PluginId;
use crate::runtime::LoadStatus;
use crate::session::LocationSessionId;
use crate::view::{LostReason, LostView, OfferedView, ViewAddress, ViewChoice, ViewInfo};

/// What `matches` returned, reduced to what normalisation needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ScoreInput {
    /// A Lua boolean.
    Bool(bool),
    /// A Lua number, integer or float.
    Number(f64),
    /// Any other Lua type, named for the diagnostic.
    Other(&'static str),
}

/// The bounded score and the diagnostic a value earned.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Normalised {
    /// A score already inside 0–100.
    Score(f64),
    /// A score that was clamped, with the original value.
    Clamped { score: f64, value: f64 },
    /// A value that cannot be a score.
    Invalid { reason: String },
}

/// Maps a `matches` result to a score in 0–100 (B-21).
pub(crate) fn normalise(input: &ScoreInput) -> Normalised {
    match input {
        ScoreInput::Bool(true) => Normalised::Score(1.0),
        ScoreInput::Bool(false) => Normalised::Score(0.0),
        ScoreInput::Number(value) => {
            if value.is_nan() {
                Normalised::Invalid {
                    reason: "returned NaN".to_owned(),
                }
            } else if !(0.0..=100.0).contains(value) {
                Normalised::Clamped {
                    score: value.clamp(0.0, 100.0),
                    value: *value,
                }
            } else {
                Normalised::Score(*value)
            }
        }
        ScoreInput::Other(kind) => Normalised::Invalid {
            reason: format!("returned a {kind}, which is neither a boolean nor a number"),
        },
    }
}

/// Outstanding and recorded scores for one Location_Session.
#[derive(Clone, Debug)]
pub(crate) struct ScoreBoard {
    session: LocationSessionId,
    pending: BTreeSet<PluginId>,
    scores: BTreeMap<ViewAddress, f64>,
}

impl ScoreBoard {
    pub(crate) fn new(
        session: LocationSessionId,
        pending: impl IntoIterator<Item = PluginId>,
    ) -> Self {
        Self {
            session,
            pending: pending.into_iter().collect(),
            scores: BTreeMap::new(),
        }
    }

    pub(crate) fn session(&self) -> LocationSessionId {
        self.session
    }

    pub(crate) fn is_pending(&self, plugin: &PluginId) -> bool {
        self.pending.contains(plugin)
    }

    /// Adds a plugin whose answer is still outstanding.
    pub(crate) fn expect(&mut self, plugin: PluginId) {
        self.pending.insert(plugin);
    }

    /// Replaces one plugin's scores and marks its answer received.
    pub(crate) fn record(&mut self, plugin: &PluginId, scores: Vec<(ViewAddress, f64)>) {
        self.scores.retain(|address, _| address.plugin() != plugin);
        for (address, score) in scores {
            self.scores.insert(address, score);
        }
        self.pending.remove(plugin);
    }

    /// Scores one plugin's views 0 after an error or a dead worker.
    pub(crate) fn fail(&mut self, plugin: &PluginId) {
        self.scores.retain(|address, _| address.plugin() != plugin);
        self.pending.remove(plugin);
    }

    pub(crate) fn is_complete(&self) -> bool {
        self.pending.is_empty()
    }

    pub(crate) fn scores(&self) -> &BTreeMap<ViewAddress, f64> {
        &self.scores
    }
}

/// One input for the test-hook score normaliser. Only with `test-hooks`.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TestScore {
    /// A boolean.
    Bool(bool),
    /// A number.
    Number(f64),
    /// Any other Lua type.
    Other,
}

/// Normalises one test score and returns it with an optional diagnostic. Only with `test-hooks`.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
pub fn test_normalise(input: TestScore) -> (f64, Option<String>) {
    let input = match input {
        TestScore::Bool(value) => ScoreInput::Bool(value),
        TestScore::Number(value) => ScoreInput::Number(value),
        TestScore::Other => ScoreInput::Other("table"),
    };
    match normalise(&input) {
        Normalised::Score(score) => (score, None),
        Normalised::Clamped { score, value } => (score, Some(format!("clamped {value}"))),
        Normalised::Invalid { reason } => (0.0, Some(reason)),
    }
}

/// The pure choice function, for the property test. Only with `test-hooks`.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
pub fn test_choose(
    registry: &[ViewInfo],
    statuses: &BTreeMap<PluginId, LoadStatus>,
    scores: &BTreeMap<ViewAddress, f64>,
    remembered: Option<&ViewAddress>,
    session: u64,
) -> ViewChoice {
    choose(
        registry,
        statuses,
        scores,
        remembered,
        LocationSessionId::new(session),
    )
}

/// The offered views and the active view for one Location_Session.
///
/// Pure and total: `scores` may omit any registry view, in which case it counts
/// as 0.
pub(crate) fn choose(
    registry: &[ViewInfo],
    statuses: &BTreeMap<PluginId, LoadStatus>,
    scores: &BTreeMap<ViewAddress, f64>,
    remembered: Option<&ViewAddress>,
    session: LocationSessionId,
) -> ViewChoice {
    let mut offered: Vec<OfferedView> = registry
        .iter()
        .filter_map(|info| {
            let score = scores.get(&info.address).copied().unwrap_or(0.0);
            (score > 0.0 || info.draft).then(|| OfferedView {
                address: info.address.clone(),
                score,
            })
        })
        .collect();
    offered.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.address.cmp(&right.address))
    });

    let active = remembered
        .filter(|address| offered.iter().any(|view| &view.address == *address))
        .cloned()
        .or_else(|| offered.first().map(|view| view.address.clone()));

    let lost = remembered.and_then(|address| {
        if active.as_ref() == Some(address) {
            return None;
        }
        let status = statuses.get(address.plugin());
        let reason = if matches!(
            status,
            Some(LoadStatus::Failed { .. } | LoadStatus::Stopped)
        ) {
            LostReason::PluginFailed
        } else if !registry.iter().any(|info| &info.address == address) {
            LostReason::Missing
        } else {
            LostReason::NotOffered
        };
        Some(LostView {
            address: address.clone(),
            reason,
        })
    });

    ViewChoice {
        session,
        active,
        offered,
        lost,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::manifest::PluginId;
    use crate::view::{ViewId, ViewInfo};

    fn address(plugin: &str, view: &str) -> ViewAddress {
        ViewAddress::new(
            PluginId::from_validated(plugin.to_owned()),
            ViewId::parse(view).expect("valid view id"),
        )
    }

    fn info(address: ViewAddress) -> ViewInfo {
        ViewInfo {
            address,
            title: "T".to_owned(),
            icon: view_model::icon::ViewIcon::Host(view_model::icon::IconName::Views),
            draft: false,
        }
    }

    fn session() -> LocationSessionId {
        LocationSessionId::new(1)
    }

    #[test]
    fn normalise_maps_booleans_numbers_and_other_values() {
        assert_eq!(normalise(&ScoreInput::Bool(true)), Normalised::Score(1.0));
        assert_eq!(normalise(&ScoreInput::Bool(false)), Normalised::Score(0.0));
        assert_eq!(
            normalise(&ScoreInput::Number(42.0)),
            Normalised::Score(42.0)
        );
        assert_eq!(
            normalise(&ScoreInput::Number(-3.0)),
            Normalised::Clamped {
                score: 0.0,
                value: -3.0
            }
        );
        assert_eq!(
            normalise(&ScoreInput::Number(140.0)),
            Normalised::Clamped {
                score: 100.0,
                value: 140.0
            }
        );
        assert!(matches!(
            normalise(&ScoreInput::Number(f64::NAN)),
            Normalised::Invalid { .. }
        ));
        assert!(matches!(
            normalise(&ScoreInput::Other("table")),
            Normalised::Invalid { .. }
        ));
    }

    #[test]
    fn ties_resolve_by_address_whatever_the_score_order() {
        let registry = vec![info(address("zeta", "tie")), info(address("alpha", "tie"))];
        let mut scores = BTreeMap::new();
        scores.insert(address("zeta", "tie"), 50.0);
        scores.insert(address("alpha", "tie"), 50.0);
        let choice = choose(&registry, &BTreeMap::new(), &scores, None, session());
        assert_eq!(choice.active, Some(address("alpha", "tie")));
        assert_eq!(
            choice
                .offered
                .iter()
                .map(|view| view.address.clone())
                .collect::<Vec<_>>(),
            vec![address("alpha", "tie"), address("zeta", "tie")]
        );
    }

    #[test]
    fn remembered_wins_when_offered_and_is_reported_when_lost() {
        let registry = vec![
            info(address("notes", "cards")),
            info(address("explorer", "list")),
        ];
        let mut scores = BTreeMap::new();
        scores.insert(address("notes", "cards"), 90.0);
        scores.insert(address("explorer", "list"), 10.0);
        let remembered = address("explorer", "list");
        let choice = choose(
            &registry,
            &BTreeMap::new(),
            &scores,
            Some(&remembered),
            session(),
        );
        assert_eq!(choice.active, Some(remembered.clone()));
        assert!(choice.lost.is_none());

        scores.remove(&remembered);
        let choice = choose(
            &registry,
            &BTreeMap::new(),
            &scores,
            Some(&remembered),
            session(),
        );
        assert_eq!(choice.active, Some(address("notes", "cards")));
        assert_eq!(
            choice.lost.as_ref().map(|lost| lost.reason),
            Some(LostReason::NotOffered)
        );

        let missing = address("gone", "view");
        let choice = choose(
            &registry,
            &BTreeMap::new(),
            &scores,
            Some(&missing),
            session(),
        );
        assert_eq!(
            choice.lost.as_ref().map(|lost| lost.reason),
            Some(LostReason::Missing)
        );
    }

    #[test]
    fn a_failed_plugin_reports_plugin_failed() {
        let remembered = address("notes", "cards");
        let mut statuses = BTreeMap::new();
        statuses.insert(
            PluginId::from_validated("notes".to_owned()),
            LoadStatus::Failed {
                reason: "boom".to_owned(),
            },
        );
        let choice = choose(
            &[],
            &statuses,
            &BTreeMap::new(),
            Some(&remembered),
            session(),
        );
        assert_eq!(
            choice.lost.as_ref().map(|lost| lost.reason),
            Some(LostReason::PluginFailed)
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

        // Feature: plugin-data-bridge, Property 7: Score normalisation is total and bounded
        #[test]
        fn normalisation_is_total_and_bounded(
            value in any::<f64>(),
            boolean in any::<bool>(),
        ) {
            for input in [ScoreInput::Number(value), ScoreInput::Bool(boolean)] {
                match normalise(&input) {
                    Normalised::Score(score) => {
                        prop_assert!((0.0..=100.0).contains(&score));
                    }
                    Normalised::Clamped { score, .. } => {
                        prop_assert!((0.0..=100.0).contains(&score));
                    }
                    Normalised::Invalid { .. } => {
                        prop_assert!(value.is_nan() || matches!(input, ScoreInput::Other(_)));
                    }
                }
            }
        }

        // Feature: plugin-data-bridge, Property 8: View choice is deterministic and respects memory
        #[test]
        fn choice_is_deterministic_and_respects_memory(
            raw_scores in proptest::collection::vec((-50.0_f64..150.0, 0_usize..4), 0..6),
            remembered_index in proptest::option::of(0_usize..4),
        ) {
            let views = ["alpha.one", "alpha.two", "zeta.one", "zeta.two"];
            let registry: Vec<ViewInfo> = views
                .iter()
                .map(|text| {
                    let (plugin, view) = text.split_once('.').expect("fixture has a dot");
                    info(address(plugin, view))
                })
                .collect();
            let mut scores = BTreeMap::new();
            for (score, index) in raw_scores {
                scores.insert(registry[index].address.clone(), score);
            }
            let remembered = remembered_index.map(|index| registry[index].address.clone());

            let first = choose(&registry, &BTreeMap::new(), &scores, remembered.as_ref(), session());
            let mut reversed_registry = registry.clone();
            reversed_registry.reverse();
            let second = choose(
                &reversed_registry,
                &BTreeMap::new(),
                &scores,
                remembered.as_ref(),
                session(),
            );
            prop_assert_eq!(&first, &second);

            if let Some(remembered) = &remembered
                && first.offered.iter().any(|view| &view.address == remembered)
            {
                prop_assert_eq!(first.active.as_ref(), Some(remembered));
            }
            for pair in first.offered.windows(2) {
                prop_assert!(
                    pair[0].score > pair[1].score
                        || (pair[0].score == pair[1].score && pair[0].address < pair[1].address)
                );
            }
        }
    }
}
