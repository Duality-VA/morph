//! View identity and selection results.
//!
//! Why this file exists: the shell talks about views by a stable address, and the runtime reports one choice plus every offered or lost view as owned values.

use std::cmp::Ordering;
use std::fmt;

use crate::manifest::PluginId;
use crate::session::LocationSessionId;

/// A validated View_Id: 1–64 characters of `[a-z0-9-]` (B-2).
///
/// There is no public constructor. A `ViewId` comes from a validated View_Table,
/// so holding one is proof that the address rules held.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewId(String);

impl ViewId {
    /// Validates `text` as a View_Id.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        if text.is_empty() || text.len() > 64 {
            return None;
        }
        if !text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return None;
        }
        Some(Self(text.to_owned()))
    }

    /// The id as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ViewId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The Runtime-wide name of a View: `<plugin-id>.<view-id>`.
///
/// Ordering is the byte order of [`ViewAddress::as_str`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ViewAddress {
    plugin: PluginId,
    view: ViewId,
    text: String,
}

impl ViewAddress {
    pub(crate) fn new(plugin: PluginId, view: ViewId) -> Self {
        let text = format!("{plugin}.{view}");
        Self { plugin, view, text }
    }

    /// The plugin that owns the view.
    pub fn plugin(&self) -> &PluginId {
        &self.plugin
    }

    /// The view's id inside its plugin.
    pub fn view(&self) -> &ViewId {
        &self.view
    }

    /// The address as `<plugin-id>.<view-id>`.
    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for ViewAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl PartialOrd for ViewAddress {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ViewAddress {
    fn cmp(&self, other: &Self) -> Ordering {
        self.text.cmp(&other.text)
    }
}

/// One registered View as the Caller sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewInfo {
    /// The Runtime-wide address.
    pub address: ViewAddress,
    /// The label for the view switcher.
    pub title: String,
    /// The host icon or the plugin's own SVG.
    pub icon: view_model::icon::ViewIcon,
    /// Whether this view belongs to the Draft_Plugin.
    pub draft: bool,
}

/// One View that scored above zero for the open Location_Session.
#[derive(Clone, Debug, PartialEq)]
pub struct OfferedView {
    /// The offered view.
    pub address: ViewAddress,
    /// Its normalised score in 0–100.
    pub score: f64,
}

/// Why a remembered View was not used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LostReason {
    /// The address is not in the View_Registry.
    Missing,
    /// The owning plugin is failed or stopped.
    PluginFailed,
    /// The view scored zero for this location.
    NotOffered,
}

/// A remembered View that the Runtime did not use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostView {
    /// The remembered address.
    pub address: ViewAddress,
    /// Why it was not used.
    pub reason: LostReason,
}

/// The result of choosing a view for one Location_Session.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewChoice {
    /// The Location_Session this choice belongs to.
    pub session: LocationSessionId,
    /// The Active_View, or `None` for "no views available".
    pub active: Option<ViewAddress>,
    /// Every offered view, score descending then address ascending.
    pub offered: Vec<OfferedView>,
    /// The remembered view that was not used, when one exists.
    pub lost: Option<LostView>,
}

/// Builds a View_Address from raw test parts. Only with `test-hooks`.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
pub fn test_view_address(plugin: &str, view: &str) -> Option<ViewAddress> {
    let view = ViewId::parse(view)?;
    Some(ViewAddress::new(
        PluginId::from_validated(plugin.to_owned()),
        view,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(name: &str) -> PluginId {
        PluginId::from_validated(name.to_owned())
    }

    #[test]
    fn view_ids_accept_the_documented_charset() {
        for good in ["a", "cards", "a-b-c", "0123456789", &"a".repeat(64)] {
            assert!(ViewId::parse(good).is_some(), "{good}");
        }
    }

    #[test]
    fn view_ids_reject_empty_long_or_uppercase_text() {
        for bad in ["", "Cards", "a_b", "a.b", "a b", "é", &"a".repeat(65)] {
            assert!(ViewId::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn addresses_format_and_order_by_their_text() {
        let notes = plugin("notes");
        let alpha = plugin("alpha");
        let cards = ViewId::parse("cards").expect("valid");
        let grid = ViewId::parse("grid").expect("valid");
        let a = ViewAddress::new(notes.clone(), cards);
        let b = ViewAddress::new(notes, grid);
        let c = ViewAddress::new(alpha, ViewId::parse("z").expect("valid"));
        assert_eq!(a.as_str(), "notes.cards");
        assert_eq!(a.plugin(), &plugin("notes"));
        assert_eq!(a.view().as_str(), "cards");
        assert!(a < b);
        assert!(c < a);
    }
}
