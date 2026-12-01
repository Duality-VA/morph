//! Property 11: mode selects the exact allowed tool set before grants.
//!
//! Feature: ai-panel, Property 11: Mode selects the exact allowed tool set
//! before grants
//! **Validates: Requirements 10.6, 10.7, 10.9**

use ai_host::permission::{GateDecision, Grant, GrantLifetime, PermissionGate, ToolAccess};
use ai_host::tools::tool_specs;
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

fn access(capability: Capability) -> ToolAccess {
    ToolAccess {
        id: StepId::from_bytes([1; 16]),
        tool: "tool".to_owned(),
        capability,
        targets: vec![scope()],
        kind: None,
        hidden: false,
        symlink: false,
        arguments: "{}".to_owned(),
        project_root: None,
        needs_project: false,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn assist_never_offers_or_allows_write_plugin(granted in any::<bool>()) {
        let tools = tool_specs(Mode::Assist);
        prop_assert!(tools.iter().all(|tool| tool.capability != Capability::WritePlugin));

        let mut gate = PermissionGate::new(scope(), Mode::Assist);
        if granted {
            gate.grant(Grant {
                lifetime: GrantLifetime::Session,
                capability: Capability::WritePlugin,
                folder: scope(),
            });
        }
        prop_assert!(matches!(
            gate.decide(&access(Capability::WritePlugin)),
            GateDecision::Refuse(_)
        ));
    }

    #[test]
    fn plugin_never_offers_or_allows_modify_files(granted in any::<bool>()) {
        let tools = tool_specs(Mode::Plugin);
        prop_assert!(tools.iter().all(|tool| tool.capability != Capability::ModifyFiles));

        let mut gate = PermissionGate::new(scope(), Mode::Plugin);
        if granted {
            gate.grant(Grant {
                lifetime: GrantLifetime::Session,
                capability: Capability::ModifyFiles,
                folder: scope(),
            });
        }
        prop_assert!(matches!(
            gate.decide(&access(Capability::ModifyFiles)),
            GateDecision::Refuse(_)
        ));
    }

    #[test]
    fn the_read_tools_are_offered_in_both_modes(_seed in any::<u8>()) {
        for mode in [Mode::Assist, Mode::Plugin] {
            let tools = tool_specs(mode);
            for name in ["list_folder", "stat", "read_file", "find", "summarize", "disk_space", "search_text"] {
                prop_assert!(tools.iter().any(|tool| tool.name == name));
            }
        }
    }
}
