//! Property 24: `fs.find` stays inside its folder and its bounds.
//!
//! The reference matcher and the reference walk below are written separately
//! from `fs_api.rs`, so a shared mistake cannot hide a wrong result.

mod support;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::DirectoryPage;
use engine_fs_local::testing::FakePlatform;
use plugin_host::{
    LocationEvent, Phase, PluginId, Responses, Runtime, RuntimeConfig, SessionId, TestValue,
};
use proptest::prelude::*;

use support::Harness;

fn fs_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fs")
}

fn start(fs: plugin_host::FsAccess) -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![fs_fixtures()],
        fs: Some(fs),
        ..RuntimeConfig::default()
    })
}

fn choose(runtime: &mut Runtime, responses: &mut Responses) -> PluginId {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewChosen(_) = event {
                    return runtime
                        .plugins()
                        .into_iter()
                        .find(|info| info.id.as_str() == "fs-probe")
                        .expect("known plugin")
                        .id;
                }
            }
        }
        assert!(
            Instant::now() < deadline,
            "no view choice before the deadline"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn field<'a>(value: &'a TestValue, name: &str) -> Option<&'a TestValue> {
    let TestValue::Table(pairs) = value else {
        return None;
    };
    pairs.iter().find_map(|(key, value)| match key {
        TestValue::String(key) if key == name.as_bytes() => Some(value),
        _ => None,
    })
}

fn text(value: &TestValue) -> String {
    match value {
        TestValue::String(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        other => panic!("not a string: {other:?}"),
    }
}

fn string_arg(value: &str) -> TestValue {
    TestValue::String(value.as_bytes().to_vec())
}

fn options(pairs: &[(&str, TestValue)]) -> TestValue {
    TestValue::Table(
        pairs
            .iter()
            .map(|(key, value)| (string_arg(key), value.clone()))
            .collect(),
    )
}

fn location_id(runtime: &Runtime, plugin: &PluginId) -> SessionId {
    let data = runtime.test_data(plugin).expect("test data");
    let location = field(&data, "location").expect("location");
    SessionId::new(text(field(location, "id").expect("location id")))
}

fn error_code(value: &TestValue) -> Option<String> {
    field(value, "code").map(text)
}

/// The independent case-insensitive glob/substring matcher.
fn reference_matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let name: Vec<char> = name.to_lowercase().chars().collect();
    if !pattern.contains(&'*') && !pattern.contains(&'?') {
        if pattern.is_empty() {
            return true;
        }
        return name
            .windows(pattern.len())
            .any(|window| window == pattern.as_slice());
    }
    // Full dynamic-programming glob: reach[i][j] means pattern[..i] matches name[..j].
    let mut reach = vec![vec![false; name.len() + 1]; pattern.len() + 1];
    reach[0][0] = true;
    for i in 1..=pattern.len() {
        if pattern[i - 1] == '*' {
            reach[i][0] = reach[i - 1][0];
        }
        for j in 1..=name.len() {
            reach[i][j] = match pattern[i - 1] {
                '*' => reach[i - 1][j] || reach[i][j - 1],
                '?' => reach[i - 1][j - 1],
                character => reach[i - 1][j - 1] && character == name[j - 1],
            };
        }
    }
    reach[pattern.len()][name.len()]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Dir,
    File,
    Link,
}

/// One generated tree: every path below `root`, keyed by its "/"-joined form.
#[derive(Clone, Debug, Default)]
struct Tree {
    entries: BTreeMap<String, Kind>,
    hidden: BTreeSet<String>,
}

impl Tree {
    fn add(&mut self, path: Vec<String>, kind: Kind, hidden: bool) {
        if path.is_empty() {
            return;
        }
        for depth in 1..path.len() {
            let key = path[..depth].join("/");
            match self.entries.get(&key) {
                Some(Kind::Dir) => {}
                Some(_) => return,
                None => {
                    self.entries.insert(key, Kind::Dir);
                }
            }
        }
        let key = path.join("/");
        match self.entries.get(&key) {
            Some(Kind::Dir) if kind == Kind::Dir => {}
            Some(_) => return,
            None => {
                self.entries.insert(key.clone(), kind);
            }
        }
        if hidden {
            self.hidden.insert(key);
        }
    }

    /// What a `fs.read` of the match would show: the file's bytes are its path,
    /// while a directory or link is unreadable and falls back to its name.
    fn observable(&self, path: &str) -> String {
        match self.entries.get(path) {
            Some(Kind::File) => path.to_owned(),
            _ => last(path).to_owned(),
        }
    }

    /// The expected matches, already sorted by path and cut to `limit`.
    fn expected(&self, pattern: &str, max_depth: i64, limit: usize) -> (Vec<String>, bool) {
        let mut queue = VecDeque::from([(String::new(), 0_i64)]);
        let mut found = Vec::new();
        while let Some((dir, depth)) = queue.pop_front() {
            for (path, kind) in &self.entries {
                if parent(path) != dir || self.hidden.contains(path) {
                    continue;
                }
                let name = last(path);
                if reference_matches(pattern, name) {
                    found.push(path.clone());
                }
                if *kind == Kind::Dir && depth + 1 < max_depth {
                    queue.push_back((path.clone(), depth + 1));
                }
            }
        }
        found.sort_by(|a, b| compare_paths(a, b));
        let partial = found.len() > limit;
        found.truncate(limit);
        let observable = found.iter().map(|path| self.observable(path)).collect();
        (observable, partial)
    }
}

fn parent(path: &str) -> String {
    match path.rfind('/') {
        Some(index) => path[..index].to_owned(),
        None => String::new(),
    }
}

fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn compare_paths(a: &str, b: &str) -> std::cmp::Ordering {
    let a: Vec<&str> = a.split('/').collect();
    let b: Vec<&str> = b.split('/').collect();
    for (left, right) in a.iter().zip(b.iter()) {
        let order = view_model::natural::cmp(left, right);
        if order != std::cmp::Ordering::Equal {
            return order;
        }
    }
    a.len().cmp(&b.len())
}

fn build(tree: &Tree) -> Harness {
    let mut builder = FakePlatform::builder().dir("root");
    for (path, kind) in &tree.entries {
        let full = format!("root/{path}");
        builder = match kind {
            Kind::Dir => builder.dir(&full),
            Kind::File => builder.file(&full, path.as_bytes()),
            Kind::Link => builder.symlink(&full, "root"),
        };
    }
    for path in &tree.hidden {
        builder = builder.hidden(format!("root/{path}"));
    }
    Harness::fake(builder.build())
}

fn run_find(tree: &Tree, pattern: &str, max_depth: i64, limit: i64) -> Option<(Vec<String>, bool)> {
    let harness = build(tree);
    let (mut runtime, mut responses) = start(harness.access.clone());
    let location = harness.path("root");
    runtime.open_location(location.clone());
    runtime
        .add_page(DirectoryPage {
            path: location,
            entries: Vec::new(),
            next_cursor: None,
        })
        .expect("page");
    let plugin = choose(&mut runtime, &mut responses);
    let root = location_id(&runtime, &plugin);
    let result = runtime
        .test_call_with(
            &plugin,
            Phase::Update,
            "find",
            &[
                string_arg(root.as_str()),
                string_arg(pattern),
                options(&[
                    ("max_depth", TestValue::Integer(max_depth)),
                    ("limit", TestValue::Integer(limit)),
                ]),
            ],
        )
        .expect("find call");
    if error_code(&result).is_some() {
        return None;
    }
    let value = field(&result, "value").expect("find value");
    let partial = match field(value, "partial") {
        Some(TestValue::Bool(partial)) => *partial,
        other => panic!("not a boolean: {other:?}"),
    };
    let TestValue::Table(pairs) = field(value, "entries").expect("entries") else {
        panic!("entries is not a table");
    };
    let mut observable = Vec::new();
    for (_, entry) in pairs {
        let id = SessionId::new(text(field(entry, "id").expect("id")));
        let read = runtime
            .test_call_with(&plugin, Phase::Update, "read", &[string_arg(id.as_str())])
            .expect("read call");
        if error_code(&read).is_some() {
            observable.push(text(field(entry, "name").expect("name")));
        } else {
            observable.push(text(field(&read, "bytes").expect("bytes")));
        }
    }
    Some((observable, partial))
}

fn name_pool() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "a",
        "b",
        "2",
        "10",
        "a.txt",
        "poster.png",
        "Poster.PNG",
        "[x]",
        "b?t",
        "note.md",
    ])
}

fn kind_strategy() -> impl Strategy<Value = Kind> {
    prop::sample::select(vec![Kind::Dir, Kind::File, Kind::Link])
}

fn tree_strategy() -> impl Strategy<Value = Tree> {
    prop::collection::vec(
        (
            prop::collection::vec(name_pool(), 1..4),
            kind_strategy(),
            any::<bool>(),
        ),
        1..14,
    )
    .prop_map(|entries| {
        let mut tree = Tree::default();
        for (path, kind, hidden) in entries {
            tree.add(path.into_iter().map(str::to_owned).collect(), kind, hidden);
        }
        tree
    })
}

fn pattern_strategy() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "a", "a*", "*a*", "?", "*.png", "poster.*", "[a]", "2", "10", "b?t", "Poster*", "*",
    ])
}

// Feature: plugin-mode, Property 24: `fs.find` stays inside its folder and its bounds
proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn find_matches_the_reference_walk(
        tree in tree_strategy(),
        pattern in pattern_strategy(),
        max_depth in 1_i64..=3,
        limit in 1_i64..=5,
    ) {
        let (expected, expected_partial) = tree.expected(pattern, max_depth, limit as usize);
        let Some((actual, partial)) = run_find(&tree, pattern, max_depth, limit) else {
            panic!("fs.find refused a valid call");
        };
        prop_assert_eq!(&actual, &expected, "pattern {:?} depth {} limit {}", pattern, max_depth, limit);
        prop_assert_eq!(partial, expected_partial);
        prop_assert!(actual.len() <= limit as usize);
    }
}
