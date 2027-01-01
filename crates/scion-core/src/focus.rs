//! Form focus management: an ordered [`FocusManager`] tracking the focused [`NodeId`] and the
//! tab/next traversal order of focusable inputs, plus pure keyboard-avoidance geometry helpers
//! consumed by `scion-layout` and `scion verify`.

use crate::id::{NodeId, NodeMap};

/// Small breathing margin (in logical points) kept between a focused field's bottom edge and the
/// top of the software keyboard when computing scroll avoidance.
pub const KEYBOARD_AVOIDANCE_MARGIN: f32 = 12.0;

/// Tracks native first-responder / input focus and the ordered traversal of focusable nodes.
///
/// Registered on [`crate::Runtime`]; `focus`, `blur`, and `focus_next` each return the node that
/// ends up focused so the runtime can emit [`crate::MutationOp::SetFocus`].
#[derive(Debug, Default)]
pub struct FocusManager {
    focused: Option<NodeId>,
    order: Vec<NodeId>,
    /// The nodes of `order`, so that a form of ten thousand fields does not walk all of them for each.
    known: NodeMap<()>,
}

impl FocusManager {
    /// Creates an empty focus manager.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the currently focused node, if any.
    #[inline]
    pub fn focused(&self) -> Option<NodeId> {
        self.focused
    }

    /// Returns the registered focus traversal order.
    #[inline]
    pub fn order(&self) -> &[NodeId] {
        &self.order
    }

    /// Clears the traversal order (called at the start of each build pass before re-registering).
    pub fn clear_order(&mut self) {
        self.order.clear();
        self.known.clear();
    }

    /// Appends `node` to the focus traversal order if not already present.
    pub fn register(&mut self, node: NodeId) {
        if self.known.insert(node, ()).is_none() {
            self.order.push(node);
        }
    }

    /// Takes over the order of `old` (same node ids), and its focused node unless this manager
    /// already has one.
    pub(crate) fn adopt(&mut self, old: &Self) {
        self.order.clone_from(&old.order);
        self.known.clone_from(&old.known);
        self.focused = self.focused.or(old.focused);
    }

    /// Focuses `node`, returning it.
    pub fn focus(&mut self, node: NodeId) -> Option<NodeId> {
        self.focused = Some(node);
        self.focused
    }

    /// Clears focus (blur), returning `None`.
    pub fn blur(&mut self) -> Option<NodeId> {
        self.focused = None;
        None
    }

    /// Advances focus to the next node in traversal order, wrapping around. Focuses the first
    /// registered node when nothing is focused yet. Returns the newly focused node (if any).
    pub fn focus_next(&mut self) -> Option<NodeId> {
        if self.order.is_empty() {
            return self.focused;
        }
        let next_index = match self.focused {
            Some(current) => match self.order.iter().position(|n| *n == current) {
                Some(pos) => (pos + 1) % self.order.len(),
                None => 0,
            },
            None => 0,
        };
        self.focused = Some(self.order[next_index]);
        self.focused
    }

    /// Drops `node` from the traversal order and clears focus if it was focused.
    pub fn remove(&mut self, node: NodeId) {
        if self.known.remove(&node).is_some() {
            self.order.retain(|n| *n != node);
        }
        if self.focused == Some(node) {
            self.focused = None;
        }
    }
}

/// Computes how far (in logical points) a scroll container must scroll its content up so a focused
/// field's bottom edge — plus `margin` breathing room — clears the top of the software keyboard.
///
/// Returns `0.0` when the keyboard is hidden (`keyboard_height <= 0`) or the field already sits
/// fully above the keyboard. The keyboard's top edge is `viewport_height - keyboard_height`.
pub fn keyboard_avoidance_offset(
    field_bottom: f32,
    viewport_height: f32,
    keyboard_height: f32,
    margin: f32,
) -> f32 {
    if keyboard_height <= 0.0 {
        return 0.0;
    }
    let keyboard_top = viewport_height - keyboard_height;
    let required_clear = field_bottom + margin;
    (required_clear - keyboard_top).max(0.0)
}

#[cfg(test)]
mod order_tests {
    use super::*;

    #[test]
    fn a_field_is_in_the_order_once_and_not_after_it_is_removed() {
        let mut nodes = slotmap::SlotMap::<NodeId, ()>::with_key();
        let [a, b, c] = [nodes.insert(()), nodes.insert(()), nodes.insert(())];
        let mut focus = FocusManager::new();
        [a, b, a, c, b].into_iter().for_each(|node| focus.register(node));
        assert_eq!(focus.order(), [a, b, c]);
        focus.remove(b);
        focus.remove(b);
        assert_eq!(focus.order(), [a, c]);
        focus.register(b);
        assert_eq!(focus.order(), [a, c, b]);
        let mut next = FocusManager::new();
        next.adopt(&focus);
        next.register(a);
        assert_eq!(next.order(), [a, c, b], "it knows what it has taken over");
        next.clear_order();
        next.register(a);
        assert_eq!(next.order(), [a]);
    }
}
