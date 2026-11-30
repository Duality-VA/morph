//! Every host API name in the Plugin_Skills is registered by the host.
//!
//! Required by Requirements 14.5 and the plan's task 18.2. The list is read
//! through `plugin_host::HOST_API_NAMES`; `ai-host` gains no plugin-host
//! dependency because this test lives in the Shell's crate.

use std::collections::BTreeSet;

/// The Plugin_Skills text, compiled into `ai-host`.
fn skills() -> &'static str {
    include_str!("../../ai-host/instructions/plugin-api.md")
}

/// Every backticked `namespace.name` token in the host-functions section.
fn documented_names() -> BTreeSet<String> {
    let text = skills();
    let section = text
        .split("## Host functions")
        .nth(1)
        .expect("the host-functions section");
    let section = section.split("\n## ").next().unwrap_or(section);
    let mut names = BTreeSet::new();
    let mut rest = section;
    while let Some(start) = rest.find('`') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('`') else {
            break;
        };
        let token = &rest[..end];
        rest = &rest[end + 1..];
        let token = token.split('(').next().unwrap_or(token);
        if let Some((namespace, name)) = token.split_once('.')
            && matches!(namespace, "fs" | "ui" | "action" | "fmt" | "log" | "host")
            && !name.is_empty()
            && !name.contains('<')
        {
            names.insert(token.to_owned());
        }
    }
    names
}

#[test]
fn every_documented_host_function_is_registered() {
    let registered: BTreeSet<&str> = plugin_host::HOST_API_NAMES.iter().copied().collect();
    let documented = documented_names();
    assert!(!documented.is_empty(), "no host names were documented");

    for name in &documented {
        assert!(
            registered.contains(name.as_str()),
            "`{name}` is documented in Plugin_Skills but not registered by the host"
        );
    }
}

#[test]
fn every_registered_host_function_is_documented() {
    let documented = documented_names();
    for name in plugin_host::HOST_API_NAMES {
        assert!(
            documented.contains(*name),
            "`{name}` is registered but missing from Plugin_Skills"
        );
    }
}
