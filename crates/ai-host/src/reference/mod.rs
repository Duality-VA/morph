//! The API_Reference the model fetches topic by topic.
//!
//! Each topic is a Markdown section compiled into the binary. The workflow and
//! summary that travel with every Plugin-mode request stay small; the model
//! asks for the one topic it needs through `api_reference`.
//!
//! The tests in `crates/app/tests/` keep the sections true: one compares the
//! backtick-quoted `ns.name(` headings with the functions the Plugin_Host
//! registers, one compares the `<!-- limit: key -->value` markers with
//! `plugin_host::limits`, and one loads every tagged example.

/// The topics, in the order the topic list shows them.
pub const TOPICS: [&str; 18] = [
    "package",
    "manifest",
    "view",
    "diagnostics",
    "ctx-data",
    "templates",
    "primitives",
    "actions",
    "fs",
    "doc",
    "git",
    "hash",
    "zlib",
    "scrape",
    "fmt",
    "budgets",
    "permissions",
    "examples",
];

/// The Markdown of one topic, or `None` for an unknown name.
pub fn topic(name: &str) -> Option<&'static str> {
    Some(match name {
        "package" => include_str!("../../instructions/reference/package.md"),
        "manifest" => include_str!("../../instructions/reference/manifest.md"),
        "view" => include_str!("../../instructions/reference/view.md"),
        "diagnostics" => include_str!("../../instructions/reference/diagnostics.md"),
        "ctx-data" => include_str!("../../instructions/reference/ctx-data.md"),
        "templates" => include_str!("../../instructions/reference/templates.md"),
        "primitives" => include_str!("../../instructions/reference/primitives.md"),
        "actions" => include_str!("../../instructions/reference/actions.md"),
        "fs" => include_str!("../../instructions/reference/fs.md"),
        "doc" => include_str!("../../instructions/reference/doc.md"),
        "git" => include_str!("../../instructions/reference/git.md"),
        "hash" => include_str!("../../instructions/reference/hash.md"),
        "zlib" => include_str!("../../instructions/reference/zlib.md"),
        "scrape" => include_str!("../../instructions/reference/scrape.md"),
        "fmt" => include_str!("../../instructions/reference/fmt.md"),
        "budgets" => include_str!("../../instructions/reference/budgets.md"),
        "permissions" => include_str!("../../instructions/reference/permissions.md"),
        "examples" => include_str!("../../instructions/reference/examples.md"),
        _ => return None,
    })
}

/// The topic names, in display order.
pub fn topics() -> &'static [&'static str] {
    &TOPICS
}

/// Every function the reference documents, from the backtick-quoted
/// `ns.name(` headings.
pub fn functions() -> std::collections::BTreeSet<String> {
    let mut functions = std::collections::BTreeSet::new();
    for name in TOPICS {
        let Some(section) = topic(name) else { continue };
        for function in section.lines().flat_map(functions_in_line) {
            functions.insert(function);
        }
    }
    functions
}

/// The `ns.name` spans a line documents, from its backtick-quoted code.
fn functions_in_line(line: &str) -> Vec<String> {
    const NAMESPACES: [&str; 10] = [
        "fs", "ui", "action", "fmt", "log", "doc", "git", "hash", "zlib", "host",
    ];
    let mut found = Vec::new();
    let mut rest = line;
    while let Some(open) = rest.find('`') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('`') else { break };
        let candidate = &after[..close];
        let name: String = candidate
            .chars()
            .take_while(|character| {
                character.is_ascii_lowercase()
                    || character.is_ascii_digit()
                    || *character == '.'
                    || *character == '_'
            })
            .collect();
        if let Some((namespace, function)) = name.split_once('.') {
            let valid =
                NAMESPACES.contains(&namespace) && !function.is_empty() && !function.contains('.');
            if valid {
                found.push(name);
            }
        }
        rest = &after[close + 1..];
    }
    found
}

/// Every `<!-- limit: key -->value` marker, keyed by its dotted name.
pub fn limits() -> std::collections::BTreeMap<String, String> {
    let mut limits = std::collections::BTreeMap::new();
    for name in TOPICS {
        let Some(section) = topic(name) else { continue };
        for line in section.lines() {
            if let Some(limit) = limit_in_line(line) {
                limits.insert(limit.0, limit.1);
            }
        }
    }
    limits
}

/// The `(key, value)` of one marker line.
fn limit_in_line(line: &str) -> Option<(String, String)> {
    let start = line.find("<!--")?;
    let rest = &line[start + 4..];
    let rest = rest.trim_start();
    let rest = rest.strip_prefix("limit:")?;
    let end = rest.find("-->")?;
    let key = rest[..end].trim();
    let value = rest[end + 3..].trim();
    if key.is_empty() || value.is_empty() {
        return None;
    }
    Some((key.to_owned(), value.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_topic_has_a_section() {
        for name in topics() {
            assert!(topic(name).is_some(), "{name} has no section");
            assert!(
                !topic(name).expect("section").trim().is_empty(),
                "{name} is empty"
            );
        }
    }

    #[test]
    fn an_unknown_topic_has_no_section() {
        assert!(topic("nope").is_none());
    }

    #[test]
    fn functions_are_read_from_the_headings() {
        let functions = functions();
        assert!(functions.contains("fs.list"));
        assert!(functions.contains("ui.table"));
    }

    #[test]
    fn limits_are_read_from_the_markers() {
        let limits = limits();
        assert_eq!(
            limits.get("fs.list.max_limit").map(String::as_str),
            Some("1000")
        );
    }
}
