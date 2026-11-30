//! Property 21: scope containment uses normalized components.
//!
//! Feature: ai-panel, Property 21: Scope containment uses normalized
//! components, never string prefixes
//! **Validates: Requirements 16.2, 16.7**

use engine_core::{ProviderId, VfsPath};
use proptest::prelude::*;

fn component() -> impl Strategy<Value = String> {
    "[a-z][a-z0-9]{0,8}"
}

fn components() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(component(), 0..5)
}

fn root() -> &'static str {
    if cfg!(windows) { "C:\\" } else { "/" }
}

fn path(parts: &[String]) -> VfsPath {
    let mut text = root().to_owned();
    text.push_str(&parts.join(if cfg!(windows) { "\\" } else { "/" }));
    VfsPath::new(ProviderId::new("local"), text).expect("an absolute path")
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn containment_is_a_component_prefix(
        scope_parts in components(),
        target_extra in components(),
    ) {
        let scope = path(&scope_parts);
        let inside = path(&[scope_parts.clone(), target_extra.clone()].concat());
        prop_assert!(inside.is_within(&scope));

        // A sibling that shares the textual prefix is not inside.
        let mut sibling_parts = scope_parts.clone();
        if let Some(last) = sibling_parts.last_mut() {
            last.push('x');
        } else {
            sibling_parts.push("x".to_owned());
        }
        let sibling = path(&sibling_parts);
        if !scope_parts.is_empty() {
            prop_assert!(!sibling.is_within(&scope));
        }
    }

    #[test]
    fn a_different_provider_is_never_inside(scope_parts in components()) {
        let path_here = path(&scope_parts);
        // Rebuild the same native path under another provider.
        let foreign =
            VfsPath::new(ProviderId::new("other"), path_here.as_path()).expect("absolute");
        prop_assert!(!foreign.is_within(&path_here));
    }

    #[test]
    fn parent_components_are_normalised_before_the_comparison(
        scope_parts in components(),
        depth in 0usize..4,
    ) {
        let scope = path(&scope_parts);
        let mut raw = scope.display();
        for _ in 0..depth {
            raw.push_str(if cfg!(windows) { "\\" } else { "/" });
            raw.push_str("..");
        }
        if let Ok(normalized) = VfsPath::new(ProviderId::new("local"), raw) {
            // The normalised result is either still inside, or an ancestor of
            // the scope; a `..` never produces a sibling that claims to be in.
            if normalized.is_within(&scope) {
                prop_assert!(normalized.as_path().starts_with(scope.as_path()));
            }
        }
    }
}
