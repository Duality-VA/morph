//! The OverflowGuard: detects content that leaves the view area during layout.
//!
//! Bounded limits do not reveal overflow: Iced resolves every widget inside
//! the limits it receives, so an over-tall column is compressed into the view
//! area — its later children shrink to zero height — and no descendant bound
//! ever crosses the root. The guard therefore measures the content twice in
//! [`Widget::layout`]:
//!
//! * the **record pass** lays the content out with the limits the parent gave
//!   the guard, and its node is the layout every widget keeps: a nested
//!   `scrollable` gets its bounded share and scrolls inside it, a growing
//!   spacer fills its share, and the parent positions the node as usual;
//! * the **measurement pass** lays the same content out with the main axis
//!   unbounded, which reveals the natural size the record pass compresses
//!   away.
//!
//! A subtree that is fluid on the unbounded axis (a `scrollable`, a growing
//! spacer) resolves to an infinite extent there, and content that follows it
//! is positioned after that infinite extent; both are skipped by the
//! comparison, because the record pass is what sizes them and positions their
//! siblings. Overflow is non-fluid content whose bottom passes the guard's
//! own height.
//!
//! The cross axis stays bounded in the measurement pass, because an unbounded
//! width would lay wrapped text out on one line and report the text's natural
//! single-line width as horizontal overflow.

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Event, Length, Rectangle, Size, Vector, window};

use crate::view_area::ViewAreaMessage;

/// The state the guard keeps in the widget tree.
#[derive(Debug, Default)]
struct GuardState {
    overflowed: bool,
    published: Option<bool>,
}

/// Wraps plugin content and publishes one overflow message per change.
pub(crate) struct OverflowGuard<'a, M> {
    content: iced::Element<'a, M>,
    generation: u64,
    map: &'a dyn Fn(ViewAreaMessage) -> M,
}

impl<'a, M> OverflowGuard<'a, M> {
    /// Wraps `content` for `generation`.
    pub(crate) fn new(
        content: iced::Element<'a, M>,
        generation: u64,
        map: &'a dyn Fn(ViewAreaMessage) -> M,
    ) -> Self {
        Self {
            content,
            generation,
            map,
        }
    }
}

impl<M> Widget<M, iced::Theme, iced::Renderer> for OverflowGuard<'_, M> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<GuardState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(GuardState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.content.as_widget()]);
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        // The measurement pass: the main axis unbounded, the cross axis as
        // narrow as the parent allows, no compression, so every non-fluid
        // descendant keeps its natural size.
        let measure = layout::Limits::new(
            Size::new(limits.min().width, 0.0),
            Size::new(limits.max().width, f32::INFINITY),
        );
        let measured =
            self.content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, &measure);

        // The record pass: the layout the parent positions and the widgets
        // keep. It runs last so it is the pass whose node is returned.
        let node = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);

        let state = tree.state.downcast_mut::<GuardState>();
        state.overflowed = overflows(&measured, node.size().height);

        node
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );

        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            let state = tree.state.downcast_mut::<GuardState>();
            let overflowed = state.overflowed;
            if state.published != Some(overflowed) {
                state.published = Some(overflowed);
                shell.publish((self.map)(ViewAreaMessage::Overflowed {
                    generation: self.generation,
                    overflowed,
                }));
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// Whether non-fluid content, measured on an unbounded main axis, passes
/// `own_height`.
///
/// Subtrees with an infinite extent — fluid children, and content positioned
/// after them — are skipped; see the module documentation.
fn overflows(root: &layout::Node, own_height: f32) -> bool {
    let mut max_bottom = 0.0f32;
    let mut stack = vec![(root, 0.0f32)];

    while let Some((node, offset_y)) = stack.pop() {
        let bounds = node.bounds();
        if !bounds.height.is_finite() {
            // Fluid on the unbounded axis: this subtree fills whatever space
            // the record pass allocates it, so it cannot clip.
            continue;
        }

        let y = offset_y + bounds.y;
        if !y.is_finite() {
            // Positioned after a fluid sibling: the record pass decides where
            // this subtree sits, so the measurement cannot judge it.
            continue;
        }

        max_bottom = max_bottom.max(y + bounds.height);

        for child in node.children() {
            stack.push((child, y));
        }
    }

    const EPSILON: f32 = 0.5;
    max_bottom > own_height + EPSILON
}

#[cfg(test)]
mod tests {
    use iced::advanced::layout::Node;
    use iced::{Point, Size};

    fn node(height: f32) -> Node {
        Node::new(Size::new(100.0, height))
    }

    fn stacked(bottom: f32, heights: &[f32]) -> Node {
        let children: Vec<Node> = heights
            .iter()
            .scan(0.0f32, |y, height| {
                let child = node(*height).move_to(Point::new(0.0, *y));
                *y += height;
                Some(child)
            })
            .collect();
        Node::with_children(Size::new(100.0, bottom), children)
    }

    #[test]
    fn natural_content_past_the_own_height_overflows() {
        assert!(super::overflows(&stacked(560.0, &[560.0, 272.0]), 560.0));
        assert!(!super::overflows(&stacked(400.0, &[400.0]), 560.0));
    }

    #[test]
    fn fluid_subtrees_are_skipped_not_reported() {
        // A column whose only excess is a fluid child does not overflow.
        let fluid = Node::with_children(Size::new(100.0, f32::INFINITY), vec![node(1600.0)]);
        let column = Node::with_children(Size::new(100.0, 560.0), vec![fluid.clone()]);
        assert!(!super::overflows(&column, 560.0));

        // Non-fluid content before a fluid child still counts.
        let tall = stacked(700.0, &[700.0]);
        let mixed = Node::with_children(Size::new(100.0, 560.0), vec![tall, fluid]);
        assert!(super::overflows(&mixed, 560.0));
    }

    #[test]
    fn the_epsilon_tolerates_rounding() {
        let root = stacked(560.0, &[280.25, 279.75]);
        assert!(!super::overflows(&root, 560.0));
    }

    #[test]
    fn content_positioned_after_a_fluid_sibling_is_skipped() {
        // The footer sits after a fluid child, so the measurement pass cannot
        // know where it lands; the guard must not report it.
        let fluid = Node::with_children(Size::new(100.0, f32::INFINITY), vec![]);
        let footer = node(30.0).move_to(Point::new(0.0, f32::INFINITY));
        let column = Node::with_children(Size::new(100.0, 560.0), vec![node(21.0), fluid, footer]);
        assert!(!super::overflows(&column, 560.0));
    }
}
