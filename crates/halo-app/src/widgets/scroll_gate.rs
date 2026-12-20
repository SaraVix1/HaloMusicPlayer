//! `ScrollGate` — keeps scroll events from rebuilding the whole UI.
//!
//! iced rebuilds every window's view after *any* message, and a
//! `scrollable`'s `on_scroll` sends one per wheel tick / drag step. For a
//! virtualised list that is a full `view` (and a rebuild of its visible
//! rows) per event, which is what made scrolling lag with the software
//! renderer. The gate wraps a widget, runs its `update` with a local shell,
//! keeps the shell's redraw / layout / capture / IME requests, and forwards
//! only the messages `keep` accepts. Lists keep a `Scrolled` message only
//! when the rows they draw would change ([`crate::pages::common::vlist`]);
//! the exact offset is recorded without a message for scroll memory.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{overlay, renderer, Clipboard, Shell};
use iced::{mouse, Element, Event, Length, Rectangle, Size, Vector};

pub struct ScrollGate<'a, Message> {
    content: Element<'a, Message>,
    keep: Box<dyn Fn(&Message) -> bool + 'a>,
}

/// Wrap `content`; of the messages it publishes, only those `keep` accepts
/// reach the app.
pub fn scroll_gate<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    keep: impl Fn(&Message) -> bool + 'a,
) -> ScrollGate<'a, Message> {
    ScrollGate { content: content.into(), keep: Box::new(keep) }
}

impl<'a, Message> Widget<Message, iced::Theme, iced::Renderer> for ScrollGate<'a, Message> {
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let mut messages = Vec::new();
        {
            let mut local = Shell::new(&mut messages);
            self.content
                .as_widget_mut()
                .update(tree, event, layout, cursor, renderer, clipboard, &mut local, viewport);
            // Everything but the messages goes through unchanged.
            if local.is_event_captured() {
                shell.capture_event();
            }
            shell.request_redraw_at(local.redraw_request());
            shell.request_input_method(local.input_method());
            if local.is_layout_invalid() {
                shell.invalidate_layout();
            }
            if local.are_widgets_invalid() {
                shell.invalidate_widgets();
            }
        }
        for m in messages {
            if (self.keep)(&m) {
                shell.publish(m);
            }
        }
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
        self.content.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        // Overlays (menus, tooltips) of the rows talk to the app directly.
        self.content.as_widget_mut().overlay(tree, layout, renderer, viewport, translation)
    }
}

impl<'a, Message: 'a> From<ScrollGate<'a, Message>> for Element<'a, Message> {
    fn from(g: ScrollGate<'a, Message>) -> Self {
        Element::new(g)
    }
}
