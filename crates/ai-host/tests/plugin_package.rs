//! Property 33: plugin packages accept only the approved bounded shape.
//!
//! Feature: ai-panel, Property 33: Plugin packages accept only the approved
//! bounded shape
//! **Validates: Requirements 24.2, 24.3, 24.4**

use ai_host::tools::plugin::{
    MAX_PLUGIN_BYTES, MAX_PLUGIN_FILES, PluginFileArgs, PluginProposalError, PluginViewArgs,
    ProposePluginArgs, validate,
};
use engine_core::{ProviderId, VfsPath};
use proptest::prelude::*;

fn root() -> VfsPath {
    VfsPath::new(
        ProviderId::new("local"),
        std::env::temp_dir().join("morph-ai-plugins"),
    )
    .expect("absolute")
}

fn package() -> impl Strategy<Value = ProposePluginArgs> {
    (
        prop_oneof![Just("notes".to_owned()), "[a-z0-9-]{1,64}"],
        prop::collection::vec("[a-z0-9-]{1,10}", 1..4),
        prop::collection::vec(0usize..10_000, 0..4),
    )
        .prop_map(|(id, view_ids, sizes)| {
            let mut files = vec![
                PluginFileArgs {
                    path: "plugin.toml".to_owned(),
                    content: "id = \"x\"".to_owned(),
                },
                PluginFileArgs {
                    path: "init.lua".to_owned(),
                    content: "return { views = {} }".to_owned(),
                },
            ];
            for (index, size) in sizes.iter().enumerate() {
                files.push(PluginFileArgs {
                    path: format!("views/v{index}.lua"),
                    content: "x".repeat((*size).min(10_000)),
                });
            }
            let views = view_ids
                .into_iter()
                .map(|id| PluginViewArgs {
                    id,
                    title: "View".to_owned(),
                })
                .collect();
            ProposePluginArgs {
                id,
                files,
                views,
                label: None,
            }
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn acceptance_follows_the_bounded_shape(package in package()) {
        let count = package.files.len();
        let bytes: usize = package.files.iter().map(|file| file.content.len()).sum();
        let result = validate(package, root(), &[]);

        if count > MAX_PLUGIN_FILES || bytes > MAX_PLUGIN_BYTES {
            prop_assert!(matches!(result, Err(PluginProposalError::TooLarge)));
        } else {
            prop_assert!(result.is_ok(), "{result:?}");
        }
    }

    #[test]
    fn an_unknown_path_is_refused(path in "\\PC{0,40}") {
        let package = ProposePluginArgs {
            id: "notes".to_owned(),
            files: vec![
                PluginFileArgs { path: "plugin.toml".to_owned(), content: String::new() },
                PluginFileArgs { path: "init.lua".to_owned(), content: String::new() },
                PluginFileArgs { path: path.clone(), content: String::new() },
            ],
            views: vec![PluginViewArgs { id: "v".to_owned(), title: "V".to_owned() }],
            label: None,
        };
        let allowed = path == "README.md" || path == "plugin.toml" || path == "init.lua";
        let result = validate(package, root(), &[]);
        if !allowed {
            prop_assert!(matches!(result, Err(PluginProposalError::InvalidPath(_))));
        }
    }
}
