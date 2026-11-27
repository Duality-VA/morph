//! The OverflowGuard: detects content that leaves the view area during layout.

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
        let node = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);

        let state = tree.state.downcast_mut::<GuardState>();
        state.overflowed = exceeds(&node);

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

/// Whether the union of the layout node's descendants exceeds its own bounds.
fn exceeds(root: &layout::Node) -> bool {
    let own = root.bounds();
    let mut stack = vec![(root, 0.0f32, 0.0f32)];
    let mut max_x = 0.0f32;
    let mut max_y = 0.0f32;
    let mut min_x = 0.0f32;
    let mut min_y = 0.0f32;

    while let Some((node, offset_x, offset_y)) = stack.pop() {
        let bounds = node.bounds();
        let x = offset_x + bounds.x;
        let y = offset_y + bounds.y;
        max_x = max_x.max(x + bounds.width);
        max_y = max_y.max(y + bounds.height);
        min_x = min_x.min(x);
        min_y = min_y.min(y);

        for child in node.children() {
            stack.push((child, x, y));
        }
    }

    const EPSILON: f32 = 0.5;
    max_x > own.width + EPSILON
        || max_y > own.height + EPSILON
        || min_x < -EPSILON
        || min_y < -EPSILON
}
