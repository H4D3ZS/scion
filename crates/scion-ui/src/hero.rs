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
//! # A page that opens out of a card
//!
//! Between two screens of a router, [`push`] does both ends: the page grows out of the card that was touched, a finger from
//! the leading edge takes it back as a card that follows it, and letting go lays it on the place it came from. The page only
//! says which of its pictures is the card's:
//!
//! ```ignore
//! poster.hero(format!("place-{id}")).on_tap(move || { hero::push(router, &format!("place-{id}"), Route::Place(id)); });
//! // and at the top of the page
//! cx.image(photo).height(Dimension::Px(420.0)).hero_of_page();
//! ```
//!
//! Keys map to the most recently mounted node, so rebuilds re-register automatically.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use scion_core::{NodeBuilder, NodeId};
use scion_layout::motion::{MotionKind, Spring};
use scion_router::{Route, Router};

use crate::motion;

/// The default hero spring: quick to launch, settles with a hint of overshoot.
pub const HERO_SPRING: Spring = Spring {
    response: 0.42,
    damping_ratio: 0.86,
};

thread_local! {
    static HEROES: RefCell<HashMap<String, NodeId>> = RefCell::new(HashMap::new());
    /// The card that the push under way opens its page from.
    static OPENS_FROM: Cell<Option<NodeId>> = const { Cell::new(None) };
    /// The picture that the page being built shares with its card.
    static PICTURE: Cell<Option<NodeId>> = const { Cell::new(None) };
}

/// Registers hero keys on a [`NodeBuilder`].
pub trait Heroic<'a> {
    /// Makes this node the hero end named `key` (replacing any earlier node with that key).
    fn hero(self, key: impl Into<String>) -> Self;

    /// Makes this node the picture of the page that a card opened with [`push`] shows too. The first one a page has counts.
    fn hero_of_page(self) -> Self;
}

impl<'a> Heroic<'a> for NodeBuilder<'a> {
    fn hero(self, key: impl Into<String>) -> Self {
        let id = self.id();
        HEROES.with(|h| h.borrow_mut().insert(key.into(), id));
        self
    }

    fn hero_of_page(self) -> Self {
        let id = self.id();
        PICTURE.with(|picture| picture.set(picture.get().or(Some(id))));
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

/// Pushes `route`, whose page grows out of the card named `card` and goes back into it.
///
/// Returns `false` when no such card is mounted. The page is pushed all the same, the way every other is. So it is where the
/// host plays no motion or the user asked for less.
pub fn push<R: Route>(router: Router<R>, card: &str, route: R) -> bool {
    let card = node(card);
    OPENS_FROM.with(|from| from.set(card));
    router.push(route);
    card.is_some()
}

/// The card of the push under way, for the host of the router.
pub(crate) fn take_card() -> Option<NodeId> {
    OPENS_FROM.with(Cell::take)
}

/// The picture of the page that was built since the last call, for the host of the router.
pub(crate) fn take_picture() -> Option<NodeId> {
    PICTURE.with(Cell::take)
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
