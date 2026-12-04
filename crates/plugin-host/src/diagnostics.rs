//! Bounded per-plugin diagnostics.
//!
//! Why this file exists: a broken or slow plugin must be debuggable from the window, with a bounded amount of memory.
//!
//! Each plugin has a ring buffer of the newest 200 [`Diagnostic`]s, and the
//! runtime keeps one more for events that cannot be attributed to a plugin
//! (`plugin.md` §15, requirement R11). Messages and tracebacks are capped at
//! 4 KiB on a UTF-8 character boundary.

use std::collections::{BTreeMap, VecDeque};
use std::time::SystemTime;

use crate::budget::Phase;
use crate::manifest::PluginId;

/// The capacity of every diagnostic ring.
pub const RING_CAPACITY: usize = 200;

/// The largest stored message or traceback, in bytes (`plugin.md` §15).
pub const MAX_TEXT_BYTES: usize = 4 * 1024;

/// How serious a diagnostic is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Severity {
    /// Ordinary information.
    Info,
    /// Something the author should look at.
    Warning,
    /// A call or plugin failed.
    Error,
}

/// One recorded event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// When the event happened.
    pub time: SystemTime,
    /// The plugin, or `None` for runtime diagnostics.
    pub plugin: Option<PluginId>,
    /// The view id when one applies. Always `None` in MOR-19.
    pub view: Option<String>,
    /// The phase in flight, when one applies.
    pub phase: Option<Phase>,
    /// The severity.
    pub severity: Severity,
    /// The message, capped at [`MAX_TEXT_BYTES`].
    pub message: String,
    /// Whether the message was cut.
    pub truncated: bool,
    /// The Lua traceback, capped at [`MAX_TEXT_BYTES`].
    pub traceback: Option<String>,
    /// The plugin-relative file, when the error named one.
    pub file: Option<String>,
    /// The 1-based line, when the error named one.
    pub line: Option<u32>,
}

impl Diagnostic {
    /// Builds a diagnostic for a plugin event.
    pub(crate) fn for_plugin(
        plugin: &PluginId,
        phase: Option<Phase>,
        severity: Severity,
        message: impl Into<String>,
    ) -> Self {
        let (file, line, message) = locate(&message.into());
        let (message, truncated) = cap(message);
        Self {
            time: SystemTime::now(),
            plugin: Some(plugin.clone()),
            view: None,
            phase,
            severity,
            message,
            truncated,
            traceback: None,
            file,
            line,
        }
    }

    /// Builds a diagnostic that cannot be attributed to a plugin.
    pub(crate) fn runtime(severity: Severity, message: impl Into<String>) -> Self {
        let (message, truncated) = cap(message.into());
        Self {
            time: SystemTime::now(),
            plugin: None,
            view: None,
            phase: None,
            severity,
            message,
            truncated,
            traceback: None,
            file: None,
            line: None,
        }
    }

    /// Names the view the event belongs to.
    pub(crate) fn with_view(mut self, view: impl Into<String>) -> Self {
        self.view = Some(view.into());
        self
    }

    /// Attaches a Lua traceback, capped like the message, keeping only frames
    /// whose source is a plugin chunk.
    pub(crate) fn with_traceback(mut self, traceback: Option<String>) -> Self {
        if let Some(traceback) = traceback {
            let traceback = clean_traceback(&traceback);
            let (traceback, truncated) = cap(traceback);
            self.traceback = Some(traceback);
            self.truncated |= truncated;
        }
        self
    }
}

/// Parses a leading `<plugin-relative file>:<line>: ` from `message`.
///
/// Returns the file, the line and the rest of the message. A message without
/// that prefix, such as a budget error, yields no file and no line.
pub fn locate(message: &str) -> (Option<String>, Option<u32>, String) {
    let Some((path, rest)) = message.split_once(':') else {
        return (None, None, message.to_owned());
    };
    let path = path.strip_prefix('@').unwrap_or(path);
    if !is_package_path(path) {
        return (None, None, message.to_owned());
    }
    let Some((line, message)) = rest.split_once(':') else {
        return (None, None, message.to_owned());
    };
    let line = line.trim();
    let Ok(line) = line.parse::<u32>() else {
        return (None, None, message.to_owned());
    };
    (
        Some(path.to_owned()),
        Some(line),
        message.trim_start().to_owned(),
    )
}

/// Whether `path` has a plugin package shape.
fn is_package_path(path: &str) -> bool {
    if matches!(path, "plugin.toml" | "init.lua" | "README.md") {
        return true;
    }
    let Some(name) = path.strip_prefix("views/") else {
        return false;
    };
    let Some(stem) = name.strip_suffix(".lua") else {
        return false;
    };
    let count = stem.chars().count();
    (1..=64).contains(&count)
        && stem.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
}

/// Keeps only the plugin-chunk frames of a Lua traceback.
fn clean_traceback(traceback: &str) -> String {
    let mut kept = Vec::new();
    for (index, line) in traceback.lines().enumerate() {
        let trimmed = line.trim_start();
        let plugin_frame = trimmed
            .split_once(':')
            .is_some_and(|(path, _)| is_package_path(path.strip_prefix('@').unwrap_or(path)));
        if index == 0 || trimmed.starts_with("stack traceback") || plugin_frame {
            kept.push(line.to_owned());
        }
    }
    kept.join("\n")
}

fn cap(mut text: String) -> (String, bool) {
    if text.len() <= MAX_TEXT_BYTES {
        return (text, false);
    }
    let mut end = MAX_TEXT_BYTES;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    (text, true)
}

/// A fixed-capacity FIFO of diagnostics.
#[derive(Debug)]
pub(crate) struct Ring {
    items: VecDeque<Diagnostic>,
}

impl Ring {
    pub(crate) fn new() -> Self {
        Self {
            items: VecDeque::with_capacity(RING_CAPACITY),
        }
    }

    pub(crate) fn push(&mut self, diagnostic: Diagnostic) {
        if self.items.len() == RING_CAPACITY {
            self.items.pop_front();
        }
        self.items.push_back(diagnostic);
    }

    pub(crate) fn snapshot(&self) -> Vec<Diagnostic> {
        self.items.iter().cloned().collect()
    }
}

/// Every diagnostic buffer in one place.
#[derive(Debug)]
pub(crate) struct DiagnosticStore {
    per_plugin: BTreeMap<PluginId, Ring>,
    runtime: Ring,
}

impl DiagnosticStore {
    pub(crate) fn new() -> Self {
        Self {
            per_plugin: BTreeMap::new(),
            runtime: Ring::new(),
        }
    }

    pub(crate) fn register(&mut self, plugin: &PluginId) {
        self.per_plugin
            .entry(plugin.clone())
            .or_insert_with(Ring::new);
    }

    pub(crate) fn record(&mut self, plugin: &PluginId, diagnostic: Diagnostic) {
        self.per_plugin
            .entry(plugin.clone())
            .or_insert_with(Ring::new)
            .push(diagnostic);
    }

    /// Forgets everything recorded for `plugin`.
    ///
    /// A new draft load is a fresh attempt: keeping the old warnings made a
    /// fixed plugin look broken and sent the model back to the same edit.
    pub(crate) fn clear(&mut self, plugin: &PluginId) {
        self.per_plugin.remove(plugin);
    }

    /// Forgets every recorded diagnostic, without dropping registrations.
    pub(crate) fn clear_all(&mut self) {
        for ring in self.per_plugin.values_mut() {
            ring.items.clear();
        }
        self.runtime.items.clear();
    }

    pub(crate) fn record_runtime(&mut self, diagnostic: Diagnostic) {
        self.runtime.push(diagnostic);
    }

    pub(crate) fn snapshot(&self, plugin: &PluginId) -> Option<Vec<Diagnostic>> {
        self.per_plugin.get(plugin).map(Ring::snapshot)
    }

    pub(crate) fn runtime_snapshot(&self) -> Vec<Diagnostic> {
        self.runtime.snapshot()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn diagnostic(index: usize) -> Diagnostic {
        Diagnostic::runtime(Severity::Info, format!("event {index}"))
    }

    #[test]
    fn clear_all_empties_every_ring() {
        let mut store = DiagnosticStore::new();
        let plugin = PluginId::parse("p").expect("id");
        store.register(&plugin);
        store.record(&plugin, diagnostic(0));
        store.record_runtime(diagnostic(1));
        store.clear_all();
        assert!(store.snapshot(&plugin).expect("plugin").is_empty());
        assert!(store.runtime_snapshot().is_empty());
    }

    #[test]
    fn ring_keeps_the_newest_200() {
        let mut ring = Ring::new();
        for index in 0..250 {
            ring.push(diagnostic(index));
        }
        let snapshot = ring.snapshot();
        assert_eq!(snapshot.len(), RING_CAPACITY);
        assert_eq!(snapshot[0].message, "event 50");
        assert_eq!(snapshot[199].message, "event 249");
    }

    #[test]
    fn long_messages_are_cut_on_a_character_boundary() {
        let text = format!("{}é", "a".repeat(MAX_TEXT_BYTES - 1));
        let diagnostic = Diagnostic::runtime(Severity::Info, text);
        assert!(diagnostic.truncated);
        assert_eq!(diagnostic.message.len(), MAX_TEXT_BYTES - 1);
        assert!(diagnostic.message.ends_with('a'));
    }

    #[test]
    fn short_messages_are_not_marked_truncated() {
        let diagnostic = Diagnostic::runtime(Severity::Info, "short");
        assert!(!diagnostic.truncated);
        assert_eq!(diagnostic.message, "short");
    }

    #[test]
    fn tracebacks_are_capped_the_same_way() {
        let diagnostic = Diagnostic::runtime(Severity::Error, "boom")
            .with_traceback(Some("x".repeat(MAX_TEXT_BYTES + 10)));
        assert_eq!(
            diagnostic.traceback.as_deref().map(str::len),
            Some(MAX_TEXT_BYTES)
        );
        assert!(diagnostic.truncated);
    }

    #[test]
    fn store_keeps_a_separate_runtime_ring() {
        let mut store = DiagnosticStore::new();
        let plugin = PluginId::from_validated("notes".to_owned());
        store.register(&plugin);
        store.record(&plugin, diagnostic(1));
        store.record_runtime(diagnostic(2));
        assert_eq!(store.snapshot(&plugin).expect("plugin ring").len(), 1);
        assert_eq!(store.runtime_snapshot().len(), 1);
        assert_eq!(store.runtime_snapshot()[0].message, "event 2");
    }

    #[test]
    fn a_chunk_name_gives_the_file_and_line() {
        assert_eq!(
            locate("views/table.lua:42: attempt to index a nil value"),
            (
                Some("views/table.lua".to_owned()),
                Some(42),
                "attempt to index a nil value".to_owned()
            )
        );
        assert_eq!(
            locate("init.lua:3: unexpected symbol"),
            (
                Some("init.lua".to_owned()),
                Some(3),
                "unexpected symbol".to_owned()
            )
        );
    }

    #[test]
    fn a_message_without_a_chunk_prefix_has_no_location() {
        for message in [
            "budget exceeded",
            "views/table.lua: not a line",
            "C:\\plugins\\demo\\init.lua:3: boom",
            "notview.lua:3: boom",
        ] {
            let (file, line, _) = locate(message);
            assert_eq!(file, None, "{message:?}");
            assert_eq!(line, None, "{message:?}");
        }
    }

    #[test]
    fn tracebacks_keep_only_plugin_frames() {
        let diagnostic = Diagnostic::runtime(Severity::Error, "boom").with_traceback(Some(
            "stack traceback:\n\tviews/table.lua:5: in function 'render'\n\t[C]: in function 'error'\n\t[string \"return {}\"]:1: in main chunk\n\tinit.lua:9: in function 'run'".to_owned(),
        ));
        let traceback = diagnostic.traceback.expect("a traceback");
        assert!(traceback.contains("views/table.lua:5"));
        assert!(traceback.contains("init.lua:9"));
        assert!(!traceback.contains("[C]"));
        assert!(!traceback.contains("[string"));
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        // Feature: plugin-mode, Property 11: Structured diagnostics locate plugin errors and never leak native paths
        #[test]
        fn a_plugin_prefix_is_located_and_other_text_is_not(
            name in "[a-z0-9-]{1,12}",
            line in 1u32..10_000,
            message in ".{0,60}",
        ) {
            use proptest::prelude::*;
            let text = format!("views/{name}.lua:{line}: {message}");
            let (file, found, rest) = locate(&text);
            let expected = format!("views/{name}.lua");
            prop_assert_eq!(file.as_deref(), Some(expected.as_str()));
            prop_assert_eq!(found, Some(line));
            prop_assert_eq!(rest, message.trim_start());
        }

        // Feature: plugin-mode, Property 11: Structured diagnostics locate plugin errors and never leak native paths
        #[test]
        fn a_diagnostic_never_keeps_the_plugin_directory(
            leaf in "[a-z0-9-]{1,12}",
            line in 1u32..10_000,
            message in ".{0,60}",
        ) {
            use proptest::prelude::*;
            let dir = std::env::temp_dir().join("morph-ai-scrub").join("demo");
            let native = format!("{}/views/{leaf}.lua:{line}: {message}", dir.display());
            let mut diagnostic = Diagnostic::for_plugin(
                &PluginId::from_validated("demo".to_owned()),
                Some(Phase::Render),
                Severity::Error,
                native,
            );
            diagnostic.message = format!("{} at {}", diagnostic.message, dir.display());
            crate::runtime::scrub_diagnostic(&mut diagnostic, &dir);
            let expected = format!("views/{leaf}.lua");
            prop_assert!(!diagnostic.message.contains(&dir.display().to_string()));
            prop_assert_eq!(diagnostic.file.as_deref(), Some(expected.as_str()));
        }
    }
}
