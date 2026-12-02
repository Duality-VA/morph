//! Shared helpers for the notes plugin tests.

#![allow(dead_code)] // Each test binary uses a different subset.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, ProviderId, Timestamp, VfsPath};
use engine_fs_local::testing::FakePlatform;
use plugin_host::location::RenderedView;
use plugin_host::{
    Diagnostic, LocationEvent, PluginId, Responses, Runtime, RuntimeConfig, TestValue, ViewChoice,
};

#[path = "../support/mod.rs"]
mod support;

use support::Harness;

/// The repository `plugins/` directory.
pub fn repo_plugins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins")
}

pub fn start() -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![repo_plugins()],
        ..RuntimeConfig::default()
    })
}

fn base() -> PathBuf {
    std::env::temp_dir().join("morph-notes-tests")
}

fn location() -> VfsPath {
    VfsPath::new(ProviderId::new("test"), base()).expect("an absolute location")
}

/// A page whose entries are named in the order given.
fn page(names: &[&str]) -> DirectoryPage {
    DirectoryPage {
        path: location(),
        entries: names
            .iter()
            .enumerate()
            .map(|(index, name)| Entry {
                id: EntryId::new(format!("{index}-{name}")),
                path: VfsPath::new(ProviderId::new("test"), base().join(name))
                    .expect("an absolute entry path"),
                display_name: (*name).to_owned(),
                kind: EntryKind::File,
                size: Some(1),
                modified_at: Some(Timestamp(1_700_000_000_000)),
                created_at: None,
                accessed_at: None,
                readonly: false,
                hidden: false,
                symlink_target: None,
                details: Default::default(),
            })
            .collect(),
        next_cursor: None,
    }
}

fn next_response(responses: &mut Responses, deadline: Instant) -> plugin_host::Response {
    loop {
        if let Ok(response) = responses.try_recv() {
            return response;
        }
        assert!(Instant::now() < deadline, "no response before the deadline");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Opens the location with a page of `names` and returns the view choice.
pub fn open_and_score(
    runtime: &mut Runtime,
    responses: &mut Responses,
    names: &[&str],
) -> ViewChoice {
    runtime.open_location(location());
    let _ = runtime.add_page(page(names)).expect("page");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let response = next_response(responses, deadline);
        for event in runtime.observe(&response) {
            if let LocationEvent::ViewChosen(choice) = event {
                return choice;
            }
        }
    }
}

/// The score of `text` in the choice, when the view is offered.
pub fn offered(choice: &ViewChoice, text: &str) -> Option<f64> {
    choice
        .offered
        .iter()
        .find(|offered| offered.address.as_str() == text)
        .map(|offered| offered.score)
}

/// The `notes.cards` score for a sample where `true` means a `.md` entry.
pub fn score(sample: &[bool]) -> Option<f64> {
    let names: Vec<String> = sample
        .iter()
        .enumerate()
        .map(|(index, markdown)| {
            if *markdown {
                format!("{index}.md")
            } else {
                format!("{index}.txt")
            }
        })
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let (mut runtime, mut responses) = start();
    let choice = open_and_score(&mut runtime, &mut responses, &names);
    let plugin = runtime
        .plugins()
        .into_iter()
        .find(|plugin| plugin.id.as_str() == "notes")
        .expect("the notes plugin is loaded")
        .id;
    let errors = runtime
        .diagnostics(&plugin)
        .expect("the notes diagnostics")
        .into_iter()
        .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Error)
        .count();
    assert_eq!(errors, 0, "`matches` must not raise");
    offered(&choice, "notes.cards")
}

/// A fake Vfs that serves `files` (name, bytes) from `root/` to `fs.read`.
pub fn platform(files: &[(&str, &[u8])]) -> FakePlatform {
    let mut builder = FakePlatform::builder().dir("root");
    for (name, bytes) in files {
        builder = builder.file(format!("root/{name}"), bytes);
    }
    builder.build()
}

/// One notes page driven through the real plugin over a fake Vfs.
pub struct Page {
    pub runtime: Runtime,
    pub responses: Responses,
    pub harness: Harness,
    pub plugin: PluginId,
    pub choice: ViewChoice,
    pub rendered: RenderedView,
}

/// Starts the notes plugin over `files` and opens one page of `entries`.
///
/// `files` names the bytes the Fake_Vfs serves under `root/`; `entries` lists
/// the page's names and kinds, so an entry may name a file that is absent (a
/// read error) or a directory that looks like Markdown.
pub fn open(files: &[(&str, &[u8])], entries: &[(&str, EntryKind)]) -> Page {
    let harness = Harness::fake(platform(files));
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![repo_plugins()],
        fs: Some(harness.access.clone()),
        test_hooks: true,
        test_render_spacing: Some(Duration::ZERO),
        ..RuntimeConfig::default()
    });
    let plugin = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == "notes")
        .expect("the notes plugin loads")
        .id;
    runtime.open_location(location());
    let entries: Vec<Entry> = entries
        .iter()
        .enumerate()
        .map(|(index, (name, kind))| Entry {
            id: EntryId::new(format!("{index}-{name}")),
            path: harness.path(format!("root/{name}")),
            display_name: (*name).to_owned(),
            kind: *kind,
            size: Some(1),
            modified_at: Some(Timestamp::from_millis(1_700_000_000_000)),
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        })
        .collect();
    let _ = runtime
        .add_page(DirectoryPage {
            path: location(),
            entries,
            next_cursor: None,
        })
        .expect("page");

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut choice = None;
    let mut rendered = None;
    while choice.is_none() || rendered.is_none() {
        let response = next_response(&mut responses, deadline);
        for event in runtime.observe(&response) {
            match event {
                LocationEvent::ViewChosen(chosen) => {
                    if choice.is_none() {
                        choice = Some(chosen);
                    }
                }
                LocationEvent::Rendered(view)
                    if view.address.as_str() == "notes.cards" && rendered.is_none() =>
                {
                    rendered = Some(view);
                }
                _ => {}
            }
        }
    }
    Page {
        runtime,
        responses,
        harness,
        plugin,
        choice: choice.expect("a view was chosen"),
        rendered: rendered.expect("a cards view rendered"),
    }
}

/// Opens a page where every entry is a file served from `files`.
pub fn scrape(files: &[(&str, &[u8])]) -> Page {
    let entries: Vec<(&str, EntryKind)> = files
        .iter()
        .map(|(name, _)| (*name, EntryKind::File))
        .collect();
    open(files, &entries)
}

impl Page {
    /// Waits for the scrape job to settle and returns the cards node that
    /// follows it.
    pub fn settle(&mut self) -> RenderedView {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut done = false;
        loop {
            let response = next_response(&mut self.responses, deadline);
            for event in self.runtime.observe(&response) {
                match event {
                    LocationEvent::ScrapeProgress { progress, .. }
                        if progress.total > 0 && progress.done == progress.total =>
                    {
                        done = true;
                    }
                    LocationEvent::Rendered(view)
                        if view.address.as_str() == "notes.cards" && done =>
                    {
                        return view;
                    }
                    _ => {}
                }
            }
        }
    }

    /// Waits for a render of the cards view newer than `after`.
    pub fn next_render(&mut self, after: plugin_host::Seq) -> RenderedView {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let response = next_response(&mut self.responses, deadline);
            for event in self.runtime.observe(&response) {
                if let LocationEvent::Rendered(view) = event
                    && view.address.as_str() == "notes.cards"
                    && view.render_id > after
                {
                    return view;
                }
            }
        }
    }

    /// The settled fields of every displayed entry, keyed by display name.
    pub fn fields(&self) -> BTreeMap<String, BTreeMap<String, TestValue>> {
        let data = self.runtime.test_data(&self.plugin).expect("data");
        let mut fields = BTreeMap::new();
        let Some(entries) = field(&data, "entries") else {
            return fields;
        };
        for (_, entry) in pairs(entries) {
            let Some(name) = field(entry, "name").and_then(string_of) else {
                continue;
            };
            let Some(table) = field(entry, "fields") else {
                continue;
            };
            let mut values = BTreeMap::new();
            for (key, value) in pairs(table) {
                if let Some(key) = string_of(key) {
                    values.insert(key, value.clone());
                }
            }
            fields.insert(name, values);
        }
        fields
    }

    /// The settled fields of the entry called `name`.
    pub fn fields_of(&self, name: &str) -> BTreeMap<String, TestValue> {
        self.fields().remove(name).unwrap_or_default()
    }

    /// The Session_Id of every displayed entry, keyed by display name.
    pub fn entry_ids(&self) -> BTreeMap<String, plugin_host::SessionId> {
        let data = self.runtime.test_data(&self.plugin).expect("data");
        let mut ids = BTreeMap::new();
        let Some(entries) = field(&data, "entries") else {
            return ids;
        };
        for (_, entry) in pairs(entries) {
            let Some(name) = field(entry, "name").and_then(string_of) else {
                continue;
            };
            let Some(id) = field(entry, "id").and_then(string_of) else {
                continue;
            };
            ids.insert(name, plugin_host::SessionId::new(id));
        }
        ids
    }

    /// Every diagnostic the notes plugin recorded.
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        self.runtime.diagnostics(&self.plugin).expect("diagnostics")
    }

    /// The warning messages the notes plugin recorded.
    pub fn warnings(&self) -> Vec<String> {
        self.diagnostics()
            .into_iter()
            .filter(|diagnostic| diagnostic.severity == plugin_host::Severity::Warning)
            .map(|diagnostic| diagnostic.message)
            .collect()
    }
}

/// The value of a string key in a `TestValue::Table`.
pub fn field<'a>(value: &'a TestValue, name: &str) -> Option<&'a TestValue> {
    pairs(value).iter().find_map(|(key, value)| match key {
        TestValue::String(key) if key == name.as_bytes() => Some(value),
        _ => None,
    })
}

/// The `(key, value)` list of a `TestValue::Table`, or an empty slice.
pub fn pairs(value: &TestValue) -> &[(TestValue, TestValue)] {
    match value {
        TestValue::Table(pairs) => pairs,
        _ => &[],
    }
}

/// The text of a `TestValue::String`, when it is valid UTF-8.
pub fn string_of(value: &TestValue) -> Option<String> {
    match value {
        TestValue::String(bytes) => String::from_utf8(bytes.clone()).ok(),
        _ => None,
    }
}

/// The items of a list field, in order.
pub fn list_of(value: &TestValue) -> Vec<String> {
    let mut items: Vec<(i64, String)> = Vec::new();
    for (key, value) in pairs(value) {
        if let (TestValue::Integer(index), Some(text)) = (key, string_of(value)) {
            items.push((*index, text));
        }
    }
    items.sort_by_key(|(index, _)| *index);
    items.into_iter().map(|(_, text)| text).collect()
}
