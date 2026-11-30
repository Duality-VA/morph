//! Property 35: plugin repair attempts are bounded.
//!
//! Feature: ai-panel, Property 35: Plugin repair attempts are bounded
//! **Validates: Requirements 24.12**

use ai_host::tools::plugin::{
    MAX_REPAIRS, PluginFileArgs, PluginInstallPermit, PluginViewArgs, ProposePluginArgs, validate,
};
use engine_core::{ProviderId, VfsPath};
use proptest::prelude::*;
use view_model::assistant::{ConversationId, InstallId};

fn root() -> VfsPath {
    VfsPath::new(
        ProviderId::new("local"),
        std::env::temp_dir().join("morph-ai-plugins"),
    )
    .expect("absolute")
}

fn permit() -> PluginInstallPermit {
    let proposal = validate(
        ProposePluginArgs {
            id: "notes".to_owned(),
            files: vec![
                PluginFileArgs {
                    path: "plugin.toml".to_owned(),
                    content: String::new(),
                },
                PluginFileArgs {
                    path: "init.lua".to_owned(),
                    content: String::new(),
                },
            ],
            views: vec![PluginViewArgs {
                id: "v".to_owned(),
                title: "V".to_owned(),
            }],
            label: None,
        },
        root(),
        &[],
    )
    .expect("a valid package");
    PluginInstallPermit::approved(
        &proposal,
        InstallId::from_bytes([1; 16]),
        ConversationId::from_bytes([2; 16]),
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn no_more_than_three_repairs_ever_succeed(attempts in 0usize..20) {
        let mut permit = permit();
        let mut accepted = 0u8;
        for _ in 0..attempts {
            if permit.repair().is_ok() {
                accepted += 1;
            }
            prop_assert!(permit.repairs() <= MAX_REPAIRS);
        }
        prop_assert_eq!(accepted, attempts.min(usize::from(MAX_REPAIRS)) as u8);
    }
}
