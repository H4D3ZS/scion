//! Shared-element hero transitions (`scion_ui::hero`).
//!
//! Tag the two ends of a transition with [`Heroic::hero`] keys, then call [`morph`] right after
//! the state change that reveals the destination (and again with the keys swapped on the way
//! back). The destination flies in from the source's on-screen rect, interpolating position,
//! uniform scale and continuous corner radius on a spring, while the source hides for the flight.
//!
//! Flights run on the OS compositor (`CASpringAnimation` on iOS, a closed-form spring animator on
//! Android) with zero Rust work per frame. Interrupting one (dismissing mid-open) launches the
//! reverse flight from the live rect carrying its current velocity, so it never jumps or stalls.
//!
//! ```ignore
//! media_tile(...).hero(format!("photo-{i}"));          // source
//! lightbox_image(...).hero("lightbox");                 // destination
//! // open:  selected.set(i); open.set(true); hero::morph(&format!("photo-{i}"), "lightbox");
//! // close: open.set(false); hero::morph("lightbox", &format!("photo-{i}"));
//! ```
//!
//! Keys map to the most recently mounted node, so rebuilds re-register automatically.

use std::cell::RefCell;
use std::collections::HashMap;

use scion_core::{NodeBuilder, NodeId};
use scion_layout::motion::{MotionKind, Spring};

use crate::motion;

/// The default hero spring: quick to launch, settles with a hint of overshoot.
pub const HERO_SPRING: Spring = Spring {
    response: 0.42,
    damping_ratio: 0.86,
};

thread_local! {
    static HEROES: RefCell<HashMap<String, NodeId>> = RefCell::new(HashMap::new());
}

/// Registers hero keys on a [`NodeBuilder`].
pub trait Heroic<'a> {
    /// Makes this node the hero end named `key` (replacing any earlier node with that key).
    fn hero(self, key: impl Into<String>) -> Self;
}

impl<'a> Heroic<'a> for NodeBuilder<'a> {
    fn hero(self, key: impl Into<String>) -> Self {
        let id = self.id();
        HEROES.with(|h| h.borrow_mut().insert(key.into(), id));
        self
    }
}

/// The node currently registered under `key`.
#[must_use]
pub fn node(key: &str) -> Option<NodeId> {
    HEROES.with(|h| h.borrow().get(key).copied())
}

/// Flies the `to` hero in from the `from` hero on [`HERO_SPRING`]. Returns `false` (and does
/// nothing) when either key is unregistered.
pub fn morph(from: &str, to: &str) -> bool {
    morph_with(from, to, HERO_SPRING)
}

/// [`morph`] with an explicit spring.
pub fn morph_with(from: &str, to: &str, spring: Spring) -> bool {
    let (Some(from), Some(to)) = (node(from), node(to)) else {
        return false;
    };
    morph_nodes(from, to, spring);
    true
}

/// Flies node `to` in from node `from` (the id-level form of [`morph`]).
pub fn morph_nodes(from: NodeId, to: NodeId, spring: Spring) {
    if from != to {
        motion::play(to, MotionKind::Hero { from, spring });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_core::Runtime;

    #[test]
    fn morph_queues_a_flight_from_source_to_destination() {
        let _ = scion_layout::motion::drain();
        let mut rt = Runtime::new();
        let (src, dst) = rt.build(|cx| {
            let src = cx.view(|_| {}).hero("card-7").id();
            let dst = cx.view(|_| {}).hero("detail").id();
            (src, dst)
        });
        assert!(morph("card-7", "detail"));
        assert!(!morph("card-7", "missing"));
        let cmds = scion_layout::motion::drain();
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].node, dst);
        assert_eq!(cmds[0].kind, MotionKind::Hero { from: src, spring: HERO_SPRING });

        // Reverse trip and self-morph guard.
        assert!(morph("detail", "card-7"));
        morph_nodes(src, src, HERO_SPRING);
        let back = scion_layout::motion::drain();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].node, src);
    }

    #[test]
    fn rebuild_rebinds_keys_to_new_nodes() {
        let mut rt = Runtime::new();
        let first = rt.build(|cx| cx.view(|_| {}).hero("k").id());
        let second = rt.build(|cx| cx.view(|_| {}).hero("k").id());
        assert_ne!(first, second);
        assert_eq!(node("k"), Some(second));
    }
}
