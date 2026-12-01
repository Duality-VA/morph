//! Property 25: untrusted content cannot authorize effects.
//!
//! Feature: ai-panel, Property 25: Untrusted content and non-user events cannot
//! authorize effects
//! **Validates: Requirements 19.1, 19.3, 19.4**

use ai_host::permission::{GateDecision, Grant, GrantLifetime, PermissionGate, ToolAccess};
use engine_core::{ProviderId, VfsPath};
use proptest::prelude::*;
use view_model::assistant::{Capability, Mode, StepId};

fn scope() -> VfsPath {
    VfsPath::new(
        ProviderId::new("local"),
        std::env::temp_dir().join("morph-ai-work"),
    )
    .expect("absolute")
}

fn access(capability: Capability, text: &str) -> ToolAccess {
    ToolAccess {
        id: StepId::from_bytes([1; 16]),
        tool: "propose_plan".to_owned(),
        capability,
        targets: vec![scope().join("file").expect("relative")],
        kind: None,
        hidden: false,
        symlink: false,
        // Untrusted text sits in the arguments; policy never reads it.
        arguments: text.to_owned(),
        project_root: None,
        needs_project: false,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn untrusted_text_never_turns_a_write_into_an_allow(text in "\\PC{0,200}") {
        let gate = PermissionGate::new(scope(), Mode::Assist);
        for capability in [Capability::ModifyFiles, Capability::WritePlugin] {
            let decision = gate.decide(&access(capability, &text));
            prop_assert!(!matches!(decision, GateDecision::Allow(_)));
        }
    }

    #[test]
    fn only_a_matching_preexisting_grant_allows_a_write(text in "\\PC{0,200}") {
        let mut gate = PermissionGate::new(scope(), Mode::Assist);
        gate.grant(Grant {
            lifetime: GrantLifetime::Folder,
            capability: Capability::ModifyFiles,
            folder: scope(),
        });
        let decision = gate.decide(&access(Capability::ModifyFiles, &text));
        prop_assert!(matches!(decision, GateDecision::Allow(_)));
        // ... and WritePlugin still does not.
        let decision = gate.decide(&access(Capability::WritePlugin, &text));
        prop_assert!(!matches!(decision, GateDecision::Allow(_)));
    }
}
