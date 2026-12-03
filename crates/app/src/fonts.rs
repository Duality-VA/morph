//! Installed font families and applying the chosen one.
//!
//! Iced's text system already loads every system font, so the list is free;
//! choosing one only changes the sans-serif family and bumps the font-system
//! version so cached paragraphs re-shape with it.

use std::borrow::Cow;
use std::collections::BTreeMap;

use iced::advanced::graphics::text::font_system;

/// The family the interface falls back to.
pub const DEFAULT: &str = "Inter";

/// Every installed proportional family, sorted and deduplicated, always
/// including [`DEFAULT`]. Monospaced families are left for code and paths.
pub fn families() -> Vec<String> {
    let Ok(mut system) = font_system().write() else {
        return vec![DEFAULT.to_owned()];
    };
    let mut names: BTreeMap<String, bool> = BTreeMap::new();
    for face in system.raw().db().faces() {
        for (name, _) in &face.families {
            if !name.trim().is_empty() {
                *names.entry(name.clone()).or_insert(false) |= !face.monospaced;
            }
        }
    }
    names.insert(DEFAULT.to_owned(), true);
    names
        .into_iter()
        .filter_map(|(name, proportional)| proportional.then_some(name))
        .collect()
}

/// Whether `family` is an installed proportional face suitable for the UI.
pub fn is_ui_family(family: &str) -> bool {
    let Ok(mut system) = font_system().write() else {
        return true;
    };
    system.raw().db().faces().any(|face| {
        !face.monospaced
            && face
                .families
                .iter()
                .any(|(name, _)| name == family)
    })
}

/// Makes `family` the interface's sans-serif face and forces text to re-shape.
/// A monospaced or unknown family falls back to [`DEFAULT`].
pub fn apply(family: &str) {
    let family = if is_ui_family(family) {
        family
    } else {
        DEFAULT
    };
    let Ok(mut system) = font_system().write() else {
        return;
    };
    system.raw().db_mut().set_sans_serif_family(family);
    // Paragraphs cache by the font-system version; loading a face bumps it,
    // so every existing text buffer re-shapes with the new family.
    system.load_font(Cow::Owned(view_host::INTER_REGULAR.to_vec()));
}
