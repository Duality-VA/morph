//! `set_manifest` and the Starter identity rewrite (Requirements 3.9, 3.10).
//!
//! Only the named keys change: every other key and every comment stays as it
//! was written. The result is parsed by the Plugin_Host's manifest rules, and a
//! manifest that would not load is never returned as text to write.

use std::path::Path;

use ai_host::tools::project::args::SetManifestArgs;

/// Rewrites `name`, `version` and `description`, keeping everything else.
pub fn set_manifest(text: &str, args: &SetManifestArgs) -> Result<String, String> {
    let mut document: toml_edit::DocumentMut = text
        .parse()
        .map_err(|error| format!("the manifest is not valid TOML: {error}"))?;
    if let Some(name) = &args.name {
        document["name"] = toml_edit::value(name.as_str());
    }
    if let Some(version) = &args.version {
        document["version"] = toml_edit::value(version.as_str());
    }
    if let Some(description) = &args.description {
        document["description"] = toml_edit::value(description.as_str());
    }
    if let Some(permissions) = &args.permissions {
        let mut array = toml_edit::Array::new();
        for permission in permissions {
            array.push(permission.as_str());
        }
        document["permissions"] = toml_edit::value(array);
    }
    let text = document.to_string();
    validate(&text)?;
    Ok(text)
}

/// Sets the manifest `id` and `name` for a new Starter or fork.
pub fn rewrite_identity(text: &str, id: &str, name: &str) -> Result<String, String> {
    let mut document: toml_edit::DocumentMut = text
        .parse()
        .map_err(|error| format!("the manifest is not valid TOML: {error}"))?;
    document["id"] = toml_edit::value(id);
    document["name"] = toml_edit::value(name);
    let text = document.to_string();
    validate(&text)?;
    Ok(text)
}

fn validate(text: &str) -> Result<(), String> {
    plugin_host::manifest::parse_manifest(Path::new("plugin.toml"), text)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn base() -> String {
        "# the manifest\nid = \"demo\"\nname = \"Demo\"\nversion = \"0.1.0\"\napi_version = \"1\"\nentry = \"init.lua\"\n\n# a table the editor must keep\n[permissions]\nhidden_entries = \"Ask\"\n".to_owned()
    }

    fn args(
        name: Option<&str>,
        version: Option<&str>,
        description: Option<&str>,
    ) -> SetManifestArgs {
        SetManifestArgs {
            name: name.map(str::to_owned),
            version: version.map(str::to_owned),
            description: description.map(str::to_owned),
            permissions: None,
        }
    }

    #[test]
    fn only_the_named_keys_change_and_comments_stay() {
        let text = set_manifest(
            &base(),
            &args(Some("Bills"), Some("0.2.0"), Some("One row per bill.")),
        )
        .expect("a valid manifest");
        assert!(text.contains("# the manifest"));
        assert!(text.contains("# a table the editor must keep"));
        assert!(text.contains("name = \"Bills\""));
        assert!(text.contains("version = \"0.2.0\""));
        assert!(text.contains("description = \"One row per bill.\""));
        assert!(text.contains("hidden_entries = \"Ask\""));
        assert!(text.contains("id = \"demo\""));
    }

    #[test]
    fn permissions_replace_the_list_and_keep_every_other_key() {
        let args = SetManifestArgs {
            name: None,
            version: None,
            description: None,
            permissions: Some(vec!["hidden_entries".to_owned()]),
        };
        let text = set_manifest(&base(), &args).expect("a valid manifest");
        assert!(text.contains("permissions"), "{text}");
        assert!(text.contains("hidden_entries"), "{text}");
        assert!(text.contains("# the manifest"));
        assert!(text.contains("id = \"demo\""));
        let parsed =
            plugin_host::manifest::parse_manifest(std::path::Path::new("plugin.toml"), &text)
                .expect("parse");
        assert_eq!(parsed.manifest.permissions().len(), 1);
    }

    #[test]
    fn an_invalid_result_is_never_returned() {
        assert!(set_manifest(&base(), &args(Some(""), None, None)).is_err());
    }

    #[test]
    fn the_identity_rewrite_sets_the_id_and_name() {
        let text = rewrite_identity(&base(), "copy", "Demo (copy)").expect("a valid manifest");
        assert!(text.contains("id = \"copy\""));
        assert!(text.contains("name = \"Demo (copy)\""));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        // Feature: plugin-mode, Property 31: `set_manifest` keeps everything it does not change
        #[test]
        fn extra_keys_and_comments_survive(
            comment in "[A-Za-z0-9 ._-]{1,40}",
            key in "[a-z][a-z0-9_]{1,12}",
            value in "[A-Za-z0-9 ._-]{0,24}",
            name in "[A-Za-z0-9 ._-]{1,40}",
        ) {
            let text = format!(
                "# {comment}\nid = \"demo\"\nname = \"Demo\"\nversion = \"0.1.0\"\napi_version = \"1\"\nentry = \"init.lua\"\n{key} = \"{value}\"\n"
            );
            let result = set_manifest(&text, &args(Some(&name), None, None));
            if let Ok(result) = result {
                let comment_line = format!("# {comment}");
                let key_line = format!("{key} = \"{value}\"");
                let name_line = format!("name = \"{name}\"");
                prop_assert!(result.contains(&comment_line));
                prop_assert!(result.contains(&key_line));
                prop_assert!(result.contains(&name_line));
            }
        }
    }
}
