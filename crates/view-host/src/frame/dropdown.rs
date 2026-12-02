//! A toolbar control with a menu card anchored under it.
//!
//! The card is drawn as an overlay directly below the control that opened it,
//! right-aligned to the control and kept inside the window. A press outside
//! both the card and the control dismisses the card and is consumed, as a
//! native menu does; a press on the control itself reaches the control, so it
//! can toggle the menu closed.

use iced::advanced::layout::{self, Layout, Node};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector};

type Renderer = iced::Renderer;

/// An anchor element with an optional card shown under it.
pub struct Dropdown<'a, M> {
    anchor: Element<'a, M>,
    card: Option<Element<'a, M>>,
    on_dismiss: M,
    gap: f32,
    above: bool,
}

impl<'a, M> Dropdown<'a, M> {
    /// Wraps `anchor`; `card`, when present, is shown `gap` pixels below it.
    pub fn new(
        anchor: impl Into<Element<'a, M>>,
        card: Option<Element<'a, M>>,
        on_dismiss: M,
        gap: f32,
    ) -> Self {
        Self {
            anchor: anchor.into(),
            card,
            on_dismiss,
            gap,
            above: false,
        }
    }

    /// Opens the card above the anchor instead, for a control at the bottom
    /// of the window such as the status bar's.
    #[must_use]
    pub fn above(mut self) -> Self {
        self.above = true;
        self
    }
}

impl<'a, M: Clone + 'a> Widget<M, Theme, Renderer> for Dropdown<'a, M> {
    fn size(&self) -> Size<Length> {
        self.anchor.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.anchor.as_widget().size_hint()
    }

    // Always two child trees, the second empty while the card is closed, so
    // opening and closing never rebuilds the anchor's state.
    fn children(&self) -> Vec<Tree> {
        vec![
            Tree::new(self.anchor.as_widget()),
            self.card
                .as_ref()
                .map_or_else(Tree::empty, |card| Tree::new(card.as_widget())),
        ]
    }

    fn diff(&self, tree: &mut Tree) {
        if tree.children.len() != 2 {
            tree.children = self.children();
            return;
        }
        tree.children[0].diff(self.anchor.as_widget());
        match &self.card {
            Some(card) => tree.children[1].diff(card.as_widget()),
            None => tree.children[1] = Tree::empty(),
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> Node {
        self.anchor
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.anchor.as_widget().draw(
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
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.anchor
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.anchor.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.anchor.as_widget().mouse_interaction(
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
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let anchor_bounds = layout.bounds() + translation;
        let (anchor_tree, card_tree) = tree.children.split_at_mut(1);
        // The anchor's own overlay (its tooltip) still shows.
        let base = self.anchor.as_widget_mut().overlay(
            &mut anchor_tree[0],
            layout,
            renderer,
            viewport,
            translation,
        );
        let Some(card) = self.card.as_mut() else {
            return base;
        };
        let menu = overlay::Element::new(Box::new(Menu {
            card,
            tree: &mut card_tree[0],
            anchor: anchor_bounds,
            gap: self.gap,
            above: self.above,
            on_dismiss: self.on_dismiss.clone(),
        }));
        Some(match base {
            Some(base) => overlay::Group::with_children(vec![base, menu]).overlay(),
            None => menu,
        })
    }
}

impl<'a, M: Clone + 'a> From<Dropdown<'a, M>> for Element<'a, M> {
    fn from(dropdown: Dropdown<'a, M>) -> Self {
        Element::new(dropdown)
    }
}

/// The open card, positioned under the anchor.
struct Menu<'a, 'b, M> {
    card: &'b mut Element<'a, M>,
    tree: &'b mut Tree,
    anchor: Rectangle,
    gap: f32,
    above: bool,
    on_dismiss: M,
}

impl<M: Clone> overlay::Overlay<M, Theme, Renderer> for Menu<'_, '_, M> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> Node {
        let limits = layout::Limits::new(Size::ZERO, bounds);
        let node = self
            .card
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let size = node.size();
        // Right edges meet, so the card hangs from the control like a menu,
        // and the card is pulled back inside the window when it would spill.
        let x = (self.anchor.x + self.anchor.width - size.width)
            .min(bounds.width - size.width)
            .max(0.0);
        let y = if self.above {
            (self.anchor.y - self.gap - size.height).max(0.0)
        } else {
            self.anchor.y + self.anchor.height + self.gap
        };
        node.move_to(Point::new(x, y))
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.card.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            &layout.bounds(),
        );
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.card
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        let bounds = layout.bounds();
        if let Event::Mouse(mouse::Event::ButtonPressed(_)) = event
            && !cursor.is_over(bounds)
            && !cursor.is_over(self.anchor)
        {
            shell.publish(self.on_dismiss.clone());
            shell.capture_event();
            return;
        }
        self.card.as_widget_mut().update(
            self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
        );
        // A press on the card's background must not reach the UI under it.
        if matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_))) && cursor.is_over(bounds) {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.card.as_widget().mouse_interaction(
            self.tree,
            layout,
            cursor,
            &layout.bounds(),
            renderer,
        )
    }

    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'c, M, Theme, Renderer>> {
        let bounds = layout.bounds();
        self.card
            .as_widget_mut()
            .overlay(self.tree, layout, renderer, &bounds, Vector::ZERO)
    }
}
