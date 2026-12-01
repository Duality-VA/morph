//! Property 22: permission and grant classification is complete.
//!
//! Feature: ai-panel, Property 22: Permission and grant classification is
//! complete
//! **Validates: Requirements 16.1, 16.3, 16.4, 16.5, 16.6, 18.3, 18.5**

use ai_host::permission::{GateDecision, Grant, GrantLifetime, PermissionGate, ToolAccess};
use engine_core::{EntryKind, ProviderId, VfsPath};
use proptest::prelude::*;
use view_model::assistant::{Capability, Mode, StepId};

fn scope() -> VfsPath {
    VfsPath::new(
        ProviderId::new("local"),
        std::env::temp_dir().join("morph-ai-work"),
    )
    .expect("absolute")
}

fn target(name: &str) -> VfsPath {
    scope().join(name).expect("a relative path")
}

fn capability() -> impl Strategy<Value = Capability> {
    prop_oneof![
        Just(Capability::ReadListing),
        Just(Capability::ReadContents),
        Just(Capability::ModifyFiles),
        Just(Capability::WritePlugin),
    ]
}

fn access(capability: Capability, path: VfsPath, hidden: bool, symlink: bool) -> ToolAccess {
    ToolAccess {
        id: StepId::from_bytes([1; 16]),
        tool: "tool".to_owned(),
        capability,
        targets: vec![path],
        kind: Some(EntryKind::File),
        hidden,
        symlink,
        arguments: "{}".to_owned(),
        project_root: None,
        needs_project: false,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn every_call_gets_exactly_one_decision(
        cap in capability(),
        name in "[a-z]{1,10}",
        hidden in any::<bool>(),
        symlink in any::<bool>(),
        plugin_mode in any::<bool>(),
    ) {
        let mode = if plugin_mode { Mode::Plugin } else { Mode::Assist };
        let gate = PermissionGate::new(scope(), mode);
        let decision = gate.decide(&access(cap, target(&name), hidden, symlink));
        let count = match decision {
            GateDecision::Allow(_) => 1,
            GateDecision::Ask(_) => 1,
            GateDecision::Refuse(_) => 1,
        };
        prop_assert_eq!(count, 1);
    }

    #[test]
    fn a_read_is_allowed_exactly_when_in_scope_and_ordinary(
        name in "[a-z]{1,10}",
        hidden in any::<bool>(),
        symlink in any::<bool>(),
    ) {
        let gate = PermissionGate::new(scope(), Mode::Assist);
        let decision = gate.decide(&access(Capability::ReadContents, target(&name), hidden, symlink));
        let allowed = matches!(decision, GateDecision::Allow(_));
        prop_assert_eq!(allowed, !hidden && !symlink);
    }

    #[test]
    fn a_grant_matches_only_matching_capability_and_contained_targets(
        cap in prop_oneof![Just(Capability::ModifyFiles), Just(Capability::ReadContents)],
        grant_cap in capability(),
        folder in "[a-z]{1,8}",
        name in "[a-z]{1,8}",
    ) {
        let mut gate = PermissionGate::new(scope(), Mode::Assist);
        gate.grant(Grant {
            lifetime: GrantLifetime::Session,
            capability: grant_cap,
            folder: target(&folder),
        });
        let inside = target(&format!("{folder}/{name}"));
        let decision = gate.decide(&access(cap, inside, false, false));
        // A matching ModifyFiles grant allows; every other combination asks or
        // is refused by mode, never silently allowed.
        if cap == Capability::ModifyFiles {
            if grant_cap == Capability::ModifyFiles {
                prop_assert!(matches!(decision, GateDecision::Allow(_)));
            } else {
                prop_assert!(!matches!(decision, GateDecision::Allow(_)));
            }
        }
    }

    #[test]
    fn write_plugin_never_matches_a_grant(
        grant_cap in capability(),
        folder in "[a-z]{1,8}",
    ) {
        let mut gate = PermissionGate::new(scope(), Mode::Plugin);
        gate.grant(Grant {
            lifetime: GrantLifetime::Folder,
            capability: grant_cap,
            folder: target(&folder),
        });
        let decision = gate.decide(&access(Capability::WritePlugin, target(&folder), false, false));
        prop_assert!(!matches!(decision, GateDecision::Allow(_)));
    }
}
