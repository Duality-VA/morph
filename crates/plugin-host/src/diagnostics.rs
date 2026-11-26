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
}

impl Diagnostic {
    /// Builds a diagnostic for a plugin event.
    pub(crate) fn for_plugin(
        plugin: &PluginId,
        phase: Option<Phase>,
        severity: Severity,
        message: impl Into<String>,
    ) -> Self {
        let (message, truncated) = cap(message.into());
        Self {
            time: SystemTime::now(),
            plugin: Some(plugin.clone()),
            view: None,
            phase,
            severity,
            message,
            truncated,
            traceback: None,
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
        }
    }

    /// Names the view the event belongs to.
    pub(crate) fn with_view(mut self, view: impl Into<String>) -> Self {
        self.view = Some(view.into());
        self
    }

    /// Attaches a Lua traceback, capped like the message.
    pub(crate) fn with_traceback(mut self, traceback: Option<String>) -> Self {
        if let Some(traceback) = traceback {
            let (traceback, truncated) = cap(traceback);
            self.traceback = Some(traceback);
            self.truncated |= truncated;
        }
        self
    }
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

    fn diagnostic(index: usize) -> Diagnostic {
        Diagnostic::runtime(Severity::Info, format!("event {index}"))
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
}
