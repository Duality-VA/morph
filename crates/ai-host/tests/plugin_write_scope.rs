//! Property 34: plugin writes are confined to one approved install.
//!
//! Feature: ai-panel, Property 34: Plugin writes are confined to one approved
//! install
//! **Validates: Requirements 24.6, 24.16, 25.7**

use ai_host::tools::plugin::{
    PluginFileArgs, PluginInstallPermit, PluginViewArgs, ProposePluginArgs, validate,
};
use engine_core::{ProviderId, VfsPath, WriteMode};
use proptest::prelude::*;
use view_model::assistant::{ConversationId, InstallId};

fn root() -> VfsPath {
    VfsPath::new(
        ProviderId::new("local"),
        std::env::temp_dir().join("morph-ai-plugins"),
    )
    .expect("absolute")
}

fn proposal() -> impl Strategy<Value = ProposePluginArgs> {
    "[a-z0-9-]{1,20}".prop_map(|id| ProposePluginArgs {
        id: id.clone(),
        files: vec![
            PluginFileArgs {
                path: "plugin.toml".to_owned(),
                content: "id = \"x\"".to_owned(),
            },
            PluginFileArgs {
                path: "init.lua".to_owned(),
                content: "return {}".to_owned(),
            },
        ],
        views: vec![PluginViewArgs {
            id: "v".to_owned(),
            title: "V".to_owned(),
        }],
        label: None,
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn only_the_owning_conversation_and_allowed_files_may_be_written(package in proposal()) {
        let proposal = validate(package, root(), &[]).expect("a valid package");
        let owner = ConversationId::from_bytes([1; 16]);
        let other = ConversationId::from_bytes([2; 16]);
        let permit = PluginInstallPermit::approved(&proposal, InstallId::from_bytes([3; 16]), owner);

        prop_assert!(permit.may_write(owner, "plugin.toml"));
        prop_assert!(permit.may_write(owner, "init.lua"));
        prop_assert!(!permit.may_write(other, "init.lua"));
        prop_assert!(!permit.may_write(owner, "views/other.lua"));
        prop_assert_eq!(permit.write_mode(), WriteMode::CreateNew);
    }

    #[test]
    fn the_first_write_is_create_new_and_repairs_replace(package in proposal()) {
        let proposal = validate(package, root(), &[]).expect("a valid package");
        let mut permit = PluginInstallPermit::approved(
            &proposal,
            InstallId::from_bytes([4; 16]),
            ConversationId::from_bytes([5; 16]),
        );
        prop_assert_eq!(permit.write_mode(), WriteMode::CreateNew);
        permit.repair().expect("the first repair");
        prop_assert_eq!(permit.write_mode(), WriteMode::Replace);
    }
}
