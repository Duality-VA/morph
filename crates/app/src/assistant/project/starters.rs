//! The Starter packages a new Plugin_Project begins from (Requirement 2.4).
//!
//! Each Starter is a small package embedded in the binary. `create_plugin`
//! writes it with the manifest's `id` and `name` rewritten, then the ordinary
//! Draft_Reload proves that it loads.

use ai_host::tools::project::args::StarterArg;

/// The files of one Starter, as `(path, text)`.
pub fn files(starter: StarterArg) -> Option<Vec<(String, String)>> {
    let (manifest, entry) = match starter {
        StarterArg::Table => (
            include_str!("../../../starters/table/plugin.toml"),
            include_str!("../../../starters/table/init.lua"),
        ),
        StarterArg::Tree => (
            include_str!("../../../starters/tree/plugin.toml"),
            include_str!("../../../starters/tree/init.lua"),
        ),
        StarterArg::Grid => (
            include_str!("../../../starters/grid/plugin.toml"),
            include_str!("../../../starters/grid/init.lua"),
        ),
        StarterArg::Cards => (
            include_str!("../../../starters/cards/plugin.toml"),
            include_str!("../../../starters/cards/init.lua"),
        ),
        StarterArg::Blank => (
            include_str!("../../../starters/blank/plugin.toml"),
            include_str!("../../../starters/blank/init.lua"),
        ),
        StarterArg::Projects => (
            include_str!("../../../starters/projects/plugin.toml"),
            include_str!("../../../starters/projects/init.lua"),
        ),
    };
    let mut files = vec![
        ("plugin.toml".to_owned(), manifest.to_owned()),
        ("init.lua".to_owned(), entry.to_owned()),
    ];
    if starter == StarterArg::Projects {
        files.push((
            "views/projects.lua".to_owned(),
            include_str!("../../../starters/projects/views/projects.lua").to_owned(),
        ));
    }
    Some(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_starter_has_a_manifest_and_an_entry() {
        for starter in [
            StarterArg::Table,
            StarterArg::Tree,
            StarterArg::Grid,
            StarterArg::Cards,
            StarterArg::Blank,
            StarterArg::Projects,
        ] {
            let files = files(starter).expect("a starter");
            assert_eq!(files[0].0, "plugin.toml");
            assert_eq!(files[1].0, "init.lua");
            assert_eq!(
                files.len(),
                if starter == StarterArg::Projects {
                    3
                } else {
                    2
                }
            );
        }
    }
}
