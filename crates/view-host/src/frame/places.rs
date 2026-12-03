//! Sidebar place labels, sections and the current-place highlight.

use engine_core::dto::Root;

use crate::frame::state::{LocationPath, PathStyle};

pub use crate::frame::state::{Place, PlaceKind};

impl Place {
    /// Builds a place from its parts.
    ///
    /// Every drive reads the same way: its label (or a generic name by kind
    /// when it has none) as the name, and the drive id such as `C:` as the
    /// muted detail. The engine passes the path as `display_name` when a
    /// volume has no label, so that case gets the fallback name.
    pub fn from_parts(kind: PlaceKind, path: LocationPath, display_name: &str) -> Self {
        if kind == PlaceKind::Home {
            return Self {
                kind,
                path,
                primary: "Home".to_owned(),
                secondary: None,
            };
        }
        if !path.segments.is_empty() {
            return Self {
                kind,
                primary: display_name.to_owned(),
                path,
                secondary: None,
            };
        }
        let label = display_name.trim();
        let unlabelled = label.is_empty()
            || label == path.display_string()
            || label == path.root
            || label.trim_end_matches(['\\', '/']) == path.root.trim_end_matches(['\\', '/']);
        let primary = if unlabelled {
            fallback_name(kind).to_owned()
        } else {
            label.to_owned()
        };
        let id = path.root.trim_end_matches('\\').to_owned();
        let secondary = (!id.is_empty()).then_some(id);
        Self {
            kind,
            path,
            primary,
            secondary,
        }
    }
    /// Builds a place from an engine root.
    pub fn from_root(root: &Root, style: PathStyle) -> Self {
        Self::from_parts(
            PlaceKind::from_root_kind(root.kind),
            LocationPath::from_vfs(&root.path, style),
            &root.display_name,
        )
    }
}

/// The name of a volume that has no label, as Windows Explorer words it.
fn fallback_name(kind: PlaceKind) -> &'static str {
    match kind {
        PlaceKind::Home => "Home",
        PlaceKind::Filesystem => "File System",
        PlaceKind::Drive => "Local Disk",
        PlaceKind::Removable => "Removable Disk",
        PlaceKind::Network => "Network Drive",
        PlaceKind::QuickAccess(_) => "Folder",
        PlaceKind::Trash => "Trash",
    }
}
/// The PLACES and DEVICES section indices, preserving engine order.
pub fn sections(places: &[Place]) -> (Vec<usize>, Vec<usize>) {
    let mut homes = Vec::new();
    let mut devices = Vec::new();

    for (index, place) in places.iter().enumerate() {
        if matches!(
            place.kind,
            PlaceKind::Home | PlaceKind::QuickAccess(_) | PlaceKind::Trash
        ) {
            homes.push(index);
        } else {
            devices.push(index);
        }
    }

    (homes, devices)
}

/// The index of the place whose path is the longest prefix of `location`.
pub fn current_place(location: &LocationPath, places: &[Place]) -> Option<usize> {
    let mut current: Option<(usize, usize)> = None;

    for (index, place) in places.iter().enumerate() {
        if location.starts_with(&place.path) {
            let depth = place.path.depth();
            if current.is_none_or(|(_, best)| depth > best) {
                current = Some((index, depth));
            }
        }
    }

    current.map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::state::PathStyle;

    fn location(style: PathStyle, root: &str, segments: &[&str]) -> LocationPath {
        LocationPath {
            style,
            root: root.to_owned(),
            segments: segments
                .iter()
                .map(|segment| (*segment).to_owned())
                .collect(),
        }
    }

    #[test]
    fn place_table_matches_the_design() {
        let cases = [
            (
                PlaceKind::Home,
                location(PathStyle::Unix, "/", &["home", "ana"]),
                "Home",
                "Home",
                None,
            ),
            (
                PlaceKind::Filesystem,
                location(PathStyle::Unix, "/", &[]),
                "/",
                "File System",
                Some("/"),
            ),
            (
                PlaceKind::Drive,
                location(PathStyle::Windows, "C:", &[]),
                "Data",
                "Data",
                Some("C:"),
            ),
            (
                PlaceKind::Drive,
                location(PathStyle::Windows, "E:", &[]),
                "E:\\",
                "Local Disk",
                Some("E:"),
            ),
            (
                PlaceKind::Removable,
                location(PathStyle::Windows, "F:", &[]),
                "USB",
                "USB",
                Some("F:"),
            ),
            (
                PlaceKind::Network,
                location(PathStyle::Windows, "Z:", &[]),
                "Z:\\",
                "Network Drive",
                Some("Z:"),
            ),
        ];

        for (kind, path, display_name, primary, secondary) in cases {
            let place = Place::from_parts(kind, path, display_name);
            assert_eq!(place.primary, primary, "{kind:?}");
            assert_eq!(place.secondary.as_deref(), secondary, "{kind:?}");
        }
    }

    #[test]
    fn sections_keep_home_first_and_engine_order() {
        let places = [
            Place::from_parts(
                PlaceKind::Filesystem,
                location(PathStyle::Unix, "/", &[]),
                "/",
            ),
            Place::from_parts(
                PlaceKind::Home,
                location(PathStyle::Unix, "/", &["home", "ana"]),
                "Home",
            ),
            Place::from_parts(
                PlaceKind::Drive,
                location(PathStyle::Windows, "C:", &[]),
                "Data",
            ),
        ];

        assert_eq!(sections(&places), (vec![1], vec![0, 2]));
    }

    #[test]
    fn current_place_uses_the_longest_prefix() {
        let places = [
            Place::from_parts(
                PlaceKind::Home,
                location(PathStyle::Unix, "/", &["home", "ana"]),
                "Home",
            ),
            Place::from_parts(
                PlaceKind::Filesystem,
                location(PathStyle::Unix, "/", &[]),
                "/",
            ),
            Place::from_parts(
                PlaceKind::Drive,
                location(PathStyle::Windows, "C:", &[]),
                "Data",
            ),
        ];

        assert_eq!(
            current_place(
                &location(PathStyle::Unix, "/", &["home", "ana", "docs"]),
                &places
            ),
            Some(0)
        );
        assert_eq!(
            current_place(&location(PathStyle::Unix, "/", &["etc"]), &places),
            Some(1)
        );
        assert_eq!(
            current_place(&location(PathStyle::Windows, "C:", &["Users"]), &places),
            Some(2)
        );
        assert_eq!(
            current_place(&location(PathStyle::Unix, "/", &["etc"]), &[]),
            None
        );
    }
}
