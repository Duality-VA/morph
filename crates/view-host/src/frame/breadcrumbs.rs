//! Breadcrumb construction, width estimation and collapsing.

use std::ops::Range;

use crate::frame::state::LocationPath;

/// One breadcrumb.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crumb {
    /// The visible label.
    pub label: String,
    /// What kind of crumb this is.
    pub kind: CrumbKind,
    /// The number of segments in the crumb's target.
    pub depth: usize,
}

/// The kind of a breadcrumb.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrumbKind {
    /// The home folder.
    Home,
    /// A filesystem or drive root.
    Root,
    /// A folder below the root.
    Folder,
}

/// Home-relative crumbs from the root to the location itself.
pub fn breadcrumbs(location: &LocationPath, home: Option<&LocationPath>) -> Vec<Crumb> {
    if let Some(home) = home
        && location.starts_with(home)
    {
        let mut crumbs = vec![Crumb {
            label: "Home".to_owned(),
            kind: CrumbKind::Home,
            depth: home.depth(),
        }];

        for (index, segment) in location.segments.iter().enumerate().skip(home.depth()) {
            crumbs.push(Crumb {
                label: segment.clone(),
                kind: CrumbKind::Folder,
                depth: index + 1,
            });
        }

        return crumbs;
    }

    let mut crumbs = vec![Crumb {
        label: location.root.clone(),
        kind: CrumbKind::Root,
        depth: 0,
    }];

    for (index, segment) in location.segments.iter().enumerate() {
        crumbs.push(Crumb {
            label: segment.clone(),
            kind: CrumbKind::Folder,
            depth: index + 1,
        });
    }

    crumbs
}

/// The extra widths a collapsed breadcrumb row needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrumbMetrics {
    /// One separator's width.
    pub separator: f32,
    /// The `…` control's width.
    pub ellipsis: f32,
}

/// Which crumbs to hide behind the `…` control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collapse {
    /// The hidden index range; empty when everything fits.
    pub hidden: Range<usize>,
}

/// Chooses the smallest leftmost middle range to hide.
pub fn collapse(widths: &[f32], available: f32, metrics: CrumbMetrics) -> Collapse {
    let count = widths.len();
    if count <= 3 {
        return Collapse { hidden: 0..0 };
    }

    let full = widths.iter().sum::<f32>() + metrics.separator * (count - 1) as f32;
    if full <= available {
        return Collapse { hidden: 0..0 };
    }

    for hidden_count in 1..=count - 3 {
        let hidden_end = 1 + hidden_count;
        let hidden_width: f32 = widths[1..hidden_end].iter().sum();
        let shown = full - hidden_width - metrics.separator * hidden_count as f32
            + metrics.ellipsis
            + metrics.separator;

        if shown <= available {
            return Collapse {
                hidden: 1..hidden_end,
            };
        }
    }

    Collapse {
        hidden: 1..count - 2,
    }
}

/// A conservative width estimate for one crumb.
pub fn estimate_crumb_width(crumb: &Crumb, text_px: u16) -> f32 {
    let characters = crumb.label.chars().count() as f32;
    let icon = if matches!(crumb.kind, CrumbKind::Home | CrumbKind::Root) {
        20.0
    } else {
        0.0
    };

    characters * 0.58 * f32::from(text_px) + 16.0 + icon
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::state::PathStyle;
    use proptest::prelude::*;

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

    fn labels(crumbs: &[Crumb]) -> Vec<&str> {
        crumbs.iter().map(|crumb| crumb.label.as_str()).collect()
    }

    #[test]
    fn breadcrumb_table_matches_the_design() {
        let unix_home = location(PathStyle::Unix, "/", &["home", "ana"]);
        let windows_home = location(PathStyle::Windows, "C:", &["Users", "ana"]);

        let cases: Vec<(LocationPath, Option<LocationPath>, Vec<&str>)> = vec![
            (
                location(PathStyle::Unix, "/", &["home", "ana", "projects", "morph"]),
                Some(unix_home.clone()),
                vec!["Home", "projects", "morph"],
            ),
            (
                location(PathStyle::Unix, "/", &["home", "ana"]),
                Some(unix_home.clone()),
                vec!["Home"],
            ),
            (
                location(PathStyle::Unix, "/", &["etc", "ssh"]),
                Some(unix_home.clone()),
                vec!["/", "etc", "ssh"],
            ),
            (
                location(PathStyle::Windows, "C:", &["Users", "ana", "docs"]),
                Some(windows_home.clone()),
                vec!["Home", "docs"],
            ),
            (
                location(PathStyle::Windows, "c:", &["users", "ANA", "docs"]),
                Some(windows_home.clone()),
                vec!["Home", "docs"],
            ),
            (
                location(PathStyle::Windows, "D:", &["photos"]),
                None,
                vec!["D:", "photos"],
            ),
            (location(PathStyle::Windows, "C:", &[]), None, vec!["C:"]),
            (
                location(PathStyle::Windows, "\\\\nas\\media", &["films"]),
                None,
                vec!["\\\\nas\\media", "films"],
            ),
            (
                location(PathStyle::Windows, "C:", &["long", "path"]),
                None,
                vec!["C:", "long", "path"],
            ),
        ];

        for (location, home, expected) in cases {
            assert_eq!(
                labels(&breadcrumbs(&location, home.as_ref())),
                expected,
                "{}",
                location.display_string()
            );
        }
    }

    #[test]
    fn breadcrumb_depths_are_segment_depths() {
        let home = location(PathStyle::Unix, "/", &["home", "ana"]);
        let location = location(PathStyle::Unix, "/", &["home", "ana", "docs"]);
        let crumbs = breadcrumbs(&location, Some(&home));

        assert_eq!(
            crumbs.iter().map(|crumb| crumb.depth).collect::<Vec<_>>(),
            vec![2, 3]
        );
        assert_eq!(crumbs[0].kind, CrumbKind::Home);
        assert_eq!(crumbs[1].kind, CrumbKind::Folder);
    }

    #[test]
    fn collapse_keeps_the_first_and_last_two() {
        let metrics = CrumbMetrics {
            separator: 10.0,
            ellipsis: 20.0,
        };

        assert_eq!(collapse(&[10.0, 10.0, 10.0], 0.0, metrics).hidden, 0..0);
        assert_eq!(
            collapse(&[10.0, 10.0, 10.0, 10.0], 1000.0, metrics).hidden,
            0..0
        );

        let collapsed = collapse(&[100.0, 100.0, 100.0, 100.0, 100.0], 100.0, metrics);
        assert_eq!(collapsed.hidden, 1..3);
        assert!(!collapsed.hidden.contains(&0));
        assert!(!collapsed.hidden.contains(&3));
        assert!(!collapsed.hidden.contains(&4));

        let all_middle = collapse(&[100.0; 8], 0.0, metrics);
        assert_eq!(all_middle.hidden, 1..6);
    }

    #[test]
    fn estimate_includes_padding_and_root_icons() {
        let home = Crumb {
            label: "Home".to_owned(),
            kind: CrumbKind::Home,
            depth: 2,
        };
        let folder = Crumb {
            label: "docs".to_owned(),
            kind: CrumbKind::Folder,
            depth: 3,
        };

        assert!((estimate_crumb_width(&home, 13) - (4.0 * 0.58 * 13.0 + 36.0)).abs() < 0.01);
        assert!((estimate_crumb_width(&folder, 13) - (4.0 * 0.58 * 13.0 + 16.0)).abs() < 0.01);
    }

    // Feature: view-frame, Property 15: Breadcrumb collapse keeps the ends and loses nothing
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn collapse_hides_only_the_middle(
            widths in proptest::collection::vec(0.0f32..500.0, 0..12),
            available in 0.0f32..2_000.0,
            separator in 0.0f32..30.0,
            ellipsis in 0.0f32..60.0,
        ) {
            let result = collapse(
                &widths,
                available,
                CrumbMetrics { separator, ellipsis },
            );
            let count = widths.len();

            if count <= 3 {
                prop_assert!(result.hidden.is_empty());
            }
            if !result.hidden.is_empty() {
                prop_assert!(result.hidden.start >= 1);
                prop_assert!(result.hidden.end <= count.saturating_sub(2));
                prop_assert!(result.hidden.start <= result.hidden.end);
            }
        }
    }
}
