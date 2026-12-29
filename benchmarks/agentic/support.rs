// Shared by every acceptance test: the scorer puts this in front of the task's `accept.rs`.
#![allow(dead_code, reason = "each task uses only some of the helpers")]

use app::build_app;
use scion::prelude::*;

struct App(Runtime);

impl App {
    fn at(width: f32, height: f32) -> Self {
        let mut rt = Runtime::with_viewport(Viewport { width, height, ..Viewport::default() });
        build_app(&mut rt);
        let mut app = Self(rt);
        app.settle();
        app
    }

    fn phone() -> Self {
        Self::at(375.0, 812.0)
    }

    fn settle(&mut self) {
        self.0.flush_mutations();
        LayoutEngine::new().compute(&mut self.0, &mut MockTextMeasurer::new());
    }

    /// The node and its ancestors, nearest first.
    fn chain(&self, id: NodeId) -> Vec<&UiNode> {
        std::iter::successors(self.0.get_node(id), |node| node.parent.and_then(|p| self.0.get_node(p))).collect()
    }

    fn visible(&self, id: NodeId) -> bool {
        self.chain(id).iter().all(|n| !n.visibility.hidden && n.visibility.opacity > 0.0)
    }

    fn by_id(&self, test_id: &str) -> NodeId {
        let mut found = self.0.nodes().filter(|(id, n)| n.test_id.as_deref() == Some(test_id) && self.visible(*id));
        let first = found.next().unwrap_or_else(|| panic!("no visible node with test_id `{test_id}`")).0;
        assert!(found.next().is_none(), "more than one visible node with test_id `{test_id}`");
        first
    }

    fn shows(&self, text: &str) -> bool {
        self.0.nodes().any(|(id, n)| n.text.as_deref() == Some(text) && self.visible(id))
    }

    fn send(&mut self, from: NodeId, event: EventKind, payload: EventPayload) {
        let handler = self.chain(from).iter().find_map(|n| n.event_handlers.get(&event).copied());
        let handler = handler.unwrap_or_else(|| panic!("nothing there handles {event:?}"));
        assert!(self.0.dispatch_event(handler, payload));
        self.settle();
    }

    fn tap(&mut self, test_id: &str) {
        self.send(self.by_id(test_id), EventKind::Tap, EventPayload::Click);
    }

    /// Taps the visible node with this text or accessibility label, or the container around it.
    fn tap_label(&mut self, label: &str) {
        let tappable = |id: NodeId| self.chain(id).iter().any(|n| n.event_handlers.contains_key(&EventKind::Tap));
        let named = |n: &UiNode| n.text.as_deref() == Some(label) || n.a11y_label.as_deref() == Some(label);
        let node = self.0.nodes().find(|(id, n)| named(n) && self.visible(*id) && tappable(*id)).map(|(id, _)| id);
        let node = node.unwrap_or_else(|| panic!("nothing visible and tappable is labelled `{label}`"));
        self.send(node, EventKind::Tap, EventPayload::Click);
    }

    fn type_into(&mut self, test_id: &str, text: &str) {
        self.send(self.by_id(test_id), EventKind::TextChanged, EventPayload::Text(text.to_string()));
    }

    fn text_of(&self, test_id: &str) -> String {
        self.0.get_node(self.by_id(test_id)).and_then(|n| n.text.clone()).unwrap_or_default()
    }

    /// Left and top edge on the screen, and width.
    fn rect(&self, test_id: &str) -> (f32, f32, f32) {
        let frame = self.0.get_node(self.by_id(test_id)).and_then(|n| n.frame);
        let frame = frame.unwrap_or_else(|| panic!("`{test_id}` was not laid out"));
        (frame.x, frame.y, frame.width)
    }
}
