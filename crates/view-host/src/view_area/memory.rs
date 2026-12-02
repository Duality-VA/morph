//! Pure id memory: the last scroll offsets, the focused input and the restore
//! operations a new Definition needs.

use std::collections::HashMap;

use view_model::field::ElementId;

use crate::view_area::analysis::{Analysis, IdKind};

/// One restore operation the frame runs after a re-render.
#[derive(Debug, Clone, PartialEq)]
pub enum RestoreOp {
    /// Focus the input and move its cursor to the end.
    Focus {
        /// The input's element id.
        id: ElementId,
    },
    /// Scroll the scrollable to a recorded offset.
    ScrollTo {
        /// The scrollable's element id.
        id: ElementId,
        /// The horizontal offset.
        x: f32,
        /// The vertical offset.
        y: f32,
    },
}

/// The id state remembered across Definitions.
#[derive(Debug, Clone, Default)]
pub struct IdMemory {
    paths: HashMap<ElementId, (IdKind, Box<[u16]>)>,
    seen: std::collections::HashSet<ElementId>,
    offsets: HashMap<ElementId, (f32, f32)>,
    focused: Option<ElementId>,
}

impl IdMemory {
    /// Records the latest offset of a scrollable.
    pub fn scrolled(&mut self, id: &ElementId, x: f32, y: f32) {
        if x.is_finite() && y.is_finite() {
            self.offsets.insert(id.clone(), (x, y));
        }
    }

    /// Records the focused input.
    pub fn edited(&mut self, id: &ElementId) {
        self.focused = Some(id.clone());
    }

    /// Drops the focused input, so a later Definition does not refocus it.
    ///
    /// The frame blurs every field when a dialog opens or the focus region
    /// changes; the id memory must follow, or a moved input would steal the
    /// focus back through a `RestoreOp::Focus`.
    pub fn blurred(&mut self) {
        self.focused = None;
    }

    /// The id of the input the user last edited or submitted.
    #[cfg(test)]
    pub(crate) fn focused(&self) -> Option<&ElementId> {
        self.focused.as_ref()
    }

    /// Produces the restore operations for a new Definition.
    pub fn next_definition(&mut self, analysis: &Analysis) -> Vec<RestoreOp> {
        let mut restore = Vec::new();
        let mut current = HashMap::new();

        for info in &analysis.nodes {
            let Some(id) = info.id.as_ref() else {
                continue;
            };
            let Some(entry) = analysis.ids.get(id) else {
                continue;
            };

            let previous = self.paths.get(id);
            let same = previous.is_some_and(|(kind, path)| {
                *kind == entry.kind && path.as_ref() == entry.path.as_ref()
            });
            let moved = previous.is_some() && !same;
            let reappeared = previous.is_none() && self.seen.contains(id);

            if moved || reappeared {
                match entry.kind {
                    // A reappearing input is not focused: its focus was dropped
                    // when the id left the Definition.
                    IdKind::Input if moved && self.focused.as_ref() == Some(id) => {
                        restore.push(RestoreOp::Focus { id: id.clone() });
                    }
                    IdKind::Scrollable => {
                        if let Some((x, y)) = self.offsets.get(id) {
                            restore.push(RestoreOp::ScrollTo {
                                id: id.clone(),
                                x: *x,
                                y: *y,
                            });
                        }
                    }
                    _ => {}
                }
            }

            current.insert(id.clone(), (entry.kind, entry.path.clone()));
            self.seen.insert(id.clone());
        }

        self.paths = current;

        let focused_is_live = self.focused.as_ref().is_some_and(|id| {
            analysis
                .ids
                .get(id)
                .is_some_and(|entry| entry.kind == IdKind::Input)
        });
        if !focused_is_live {
            self.focused = None;
        }

        restore
    }

    /// Forgets every path, offset and the focused input.
    pub fn clear(&mut self) {
        self.paths.clear();
        self.seen.clear();
        self.offsets.clear();
        self.focused = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use view_model::node::{Align, Layout, ViewNode};
    use view_model::tokens::{TextSize, Tone, Weight};

    fn id(name: &str) -> ElementId {
        ElementId::new(name).expect("valid id")
    }

    fn input(name: &str) -> ViewNode {
        ViewNode::Input {
            id: id(name),
            value: String::new(),
            placeholder: None,
            on_change: None,
            on_submit: None,
        }
    }

    fn scrollable(id: Option<ElementId>, child: ViewNode) -> ViewNode {
        ViewNode::Scrollable {
            id,
            direction: view_model::node::ScrollDirection::Vertical,
            child: Box::new(child),
            size: Default::default(),
        }
    }

    fn column(children: Vec<ViewNode>) -> ViewNode {
        ViewNode::Column(Layout {
            gap: None,
            align: Align::Start,
            padding: None,
            children,
            ..Layout::default()
        })
    }

    fn text() -> ViewNode {
        ViewNode::Text {
            value: "x".to_owned(),
            size: TextSize::Md,
            tone: Tone::Default,
            weight: Weight::Regular,
            wrap: false,
            sizing: Default::default(),
        }
    }

    fn analyse(node: &ViewNode) -> Analysis {
        crate::view_area::analysis::analyze(node, 1).expect("within limits")
    }

    #[test]
    fn same_path_and_kind_restores_nothing() {
        let tree = column(vec![input("search"), scrollable(Some(id("list")), text())]);
        let mut memory = IdMemory::default();

        let first = memory.next_definition(&analyse(&tree));
        assert!(first.is_empty());
        memory.edited(&id("search"));
        memory.scrolled(&id("list"), 0.0, 42.0);

        let second = memory.next_definition(&analyse(&tree));
        assert!(second.is_empty());
    }

    #[test]
    fn a_moved_input_is_focused() {
        let first = column(vec![input("search"), text()]);
        let second = column(vec![text(), input("search")]);
        let mut memory = IdMemory::default();

        assert!(memory.next_definition(&analyse(&first)).is_empty());
        memory.edited(&id("search"));
        assert_eq!(
            memory.next_definition(&analyse(&second)),
            vec![RestoreOp::Focus { id: id("search") }]
        );
    }

    #[test]
    fn only_the_focused_input_is_restored() {
        let first = column(vec![input("a"), input("b")]);
        let second = column(vec![input("b"), input("a")]);
        let mut memory = IdMemory::default();
        memory.edited(&id("a"));

        memory.next_definition(&analyse(&first));
        assert_eq!(
            memory.next_definition(&analyse(&second)),
            vec![RestoreOp::Focus { id: id("a") }]
        );
    }

    #[test]
    fn a_moved_scrollable_is_scrolled_back() {
        let first = column(vec![scrollable(Some(id("list")), text()), text()]);
        let second = column(vec![text(), scrollable(Some(id("list")), text())]);
        let mut memory = IdMemory::default();
        memory.scrolled(&id("list"), 3.0, 42.0);

        memory.next_definition(&analyse(&first));
        assert_eq!(
            memory.next_definition(&analyse(&second)),
            vec![RestoreOp::ScrollTo {
                id: id("list"),
                x: 3.0,
                y: 42.0
            }]
        );
    }

    #[test]
    fn a_reappearing_scrollable_is_scrolled_back() {
        let with = column(vec![scrollable(Some(id("list")), text())]);
        let without = column(vec![text()]);
        let mut memory = IdMemory::default();
        memory.scrolled(&id("list"), 0.0, 12.0);

        memory.next_definition(&analyse(&with));
        memory.next_definition(&analyse(&without));
        assert_eq!(
            memory.next_definition(&analyse(&with)),
            vec![RestoreOp::ScrollTo {
                id: id("list"),
                x: 0.0,
                y: 12.0
            }]
        );
    }

    #[test]
    fn focus_is_dropped_when_its_id_leaves() {
        let with = column(vec![input("search")]);
        let without = column(vec![text()]);
        let mut memory = IdMemory::default();
        memory.edited(&id("search"));
        memory.next_definition(&analyse(&with));
        memory.next_definition(&analyse(&without));
        assert_eq!(memory.focused(), None);
    }

    #[test]
    fn blur_drops_focus_so_a_moved_input_is_not_refocused() {
        let first = column(vec![input("search"), text()]);
        let second = column(vec![text(), input("search")]);
        let mut memory = IdMemory::default();

        assert!(memory.next_definition(&analyse(&first)).is_empty());
        memory.edited(&id("search"));
        memory.blurred();

        assert_eq!(
            memory.next_definition(&analyse(&second)),
            Vec::<RestoreOp>::new()
        );
        assert_eq!(memory.focused(), None);
    }

    // Feature: view-primitives, Property 12: Restore only what moved
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        #[test]
        fn restore_only_what_moved(
            first in 0usize..2,
            second in 0usize..2,
            blur in proptest::option::of(0usize..2),
            edits in proptest::collection::vec(proptest::arbitrary::any::<bool>(), 0..3),
        ) {
            // The first tree lays `input` before `scrollable`, the second after.
            let a = column(vec![input("search"), scrollable(Some(id("list")), text())]);
            let b = column(vec![scrollable(Some(id("list")), text()), input("search")]);
            let trees = [a, b];
            let mut memory = IdMemory::default();

            // Some prefix of the ids gets used before the switch.
            let mut used_inputs = false;
            let mut used_scroll = false;
            for (index, use_it) in edits.iter().enumerate() {
                if *use_it {
                    if index % 2 == 0 && !used_inputs {
                        memory.edited(&id("search"));
                        used_inputs = true;
                    } else if !used_scroll {
                        memory.scrolled(&id("list"), 0.0, 7.0);
                        used_scroll = true;
                    }
                }
            }
            if blur.is_some() {
                memory.blurred();
            }

            memory.next_definition(&analyse(&trees[first]));
            let ops = memory.next_definition(&analyse(&trees[second]));

            if first == second {
                // Nothing moved, so nothing is restored.
                proptest::prop_assert!(ops.is_empty());
            } else if blur.is_some() {
                // A blur drops the focus; only the scroll offset can return.
                let scrolls_back = RestoreOp::ScrollTo {
                    id: id("list"),
                    x: 0.0,
                    y: 7.0,
                };
                let only_scroll = ops
                    .iter()
                    .all(|op| matches!(op, RestoreOp::ScrollTo { .. }));
                proptest::prop_assert!(only_scroll);
                proptest::prop_assert_eq!(ops.len(), usize::from(used_scroll));
                if used_scroll {
                    proptest::prop_assert!(ops.contains(&scrolls_back));
                }
            } else {
                // A moved input is focused and a moved scrollable is
                // scrolled back, each only when it was used.
                let focus = RestoreOp::Focus { id: id("search") };
                let scrolls_back = RestoreOp::ScrollTo {
                    id: id("list"),
                    x: 0.0,
                    y: 7.0,
                };
                proptest::prop_assert_eq!(
                    ops.len(),
                    usize::from(used_inputs) + usize::from(used_scroll)
                );
                if used_inputs {
                    proptest::prop_assert!(ops.contains(&focus));
                }
                if used_scroll {
                    proptest::prop_assert!(ops.contains(&scrolls_back));
                }
            }
        }
    }
}
