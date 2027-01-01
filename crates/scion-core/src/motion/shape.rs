//! What is in a box keeps its shape while the box changes size.
//!
//! A layout transition grows a view by scaling it, and everything in it with it: text comes out squeezed and gets right only at
//! the end. So whatever is in the box is moved against that. A text has the size of its type all the way, and a box in the box
//! goes from the size it had to the one it gets, with the same done to what is in it. So does a picture that covers its place,
//! and the host, who knows the picture, shows the part of it that has the proportions of the place in that moment.
//!
//! It all follows from how far the outer box has come, so there is no motion of its own that could drift away, and a transition
//! that turns round takes everything back with it.
//!
//! How a view looks at rest is not the box's to say. The app may have declared an offset, a thumb may stand where an animation
//! left it, a row may be swiped open. That is remembered, everything is on top of it, and it is what the view ends at.

use super::{Channel, MotionEngine};
use crate::id::{NodeId, NodeMap};
use crate::mutation::{ContentMode, WidgetKind};
use crate::node::Frame;
use crate::runtime::Runtime;

/// A view in a box that changes size: where it was and where it is laid out now, in the coordinates of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeItem {
    /// The view.
    pub node: NodeId,
    /// Which of the items it is in; `None` for the box itself. The outer one comes before the inner one.
    pub inside: Option<usize>,
    /// What it is.
    pub kind: WidgetKind,
    /// How a picture fills its frame. `None` for what is no picture, and from a host that cannot show a part of one: there it keeps
    /// the proportions of its frame.
    pub fit: Option<ContentMode>,
    /// Its frame before the change.
    pub before: Frame,
    /// Its frame now.
    pub after: Frame,
}

/// The most views that are looked after in one box. What is beyond it is scaled with the box, as all of it once was.
const MOST_ITEMS: usize = 128;

/// What is in `root`, for [`MotionEngine::keep_shapes`]. A view that `has_own` transition looks after itself.
#[must_use]
pub fn shape_items(runtime: &Runtime, root: NodeId, has_own: impl Fn(NodeId) -> bool) -> Vec<ShapeItem> {
    shape_items_from(runtime, root, has_own, |node| runtime.frame_before(node))
}

/// [`shape_items`] for a tree that took the place of another, which knows where everything was.
pub(crate) fn shape_items_from(
    runtime: &Runtime,
    root: NodeId,
    has_own: impl Fn(NodeId) -> bool,
    before: impl Fn(NodeId) -> Option<Frame>,
) -> Vec<ShapeItem> {
    let mut items: Vec<ShapeItem> = Vec::new();
    let mut open = vec![(root, None)];
    while let Some((id, inside)) = open.pop() {
        let Some(node) = runtime.get_node(id) else { continue };
        // What is scrolled is somewhere else than its frame says.
        if matches!(node.kind, WidgetKind::ScrollView | WidgetKind::LazyList) {
            continue;
        }
        for &child in &node.children {
            let Some(node) = runtime.get_node(child) else { continue };
            let Some(after) = node.frame.filter(|_| !node.visibility.hidden && !has_own(child)) else { continue };
            if items.len() == MOST_ITEMS {
                return items;
            }
            let before = before(child).unwrap_or(after);
            open.push((child, Some(items.len())));
            let fit = node.image.as_ref().map(|(_, fit)| *fit);
            items.push(ShapeItem { node: child, inside, kind: node.kind, fit, before, after });
        }
    }
    items
}

/// [`shape_items`] for a host that keeps frames and parents itself. `children` and `kinds` are of the tree as it is now.
pub(crate) fn shape_items_of(
    root: NodeId,
    children: &NodeMap<Vec<NodeId>>,
    look: impl Fn(NodeId) -> Option<(WidgetKind, Frame, Frame)>,
) -> Vec<ShapeItem> {
    let mut items: Vec<ShapeItem> = Vec::new();
    let mut open = vec![(root, None)];
    while let Some((id, inside)) = open.pop() {
        for &child in children.get(&id).into_iter().flatten() {
            let Some((kind, before, after)) = look(child) else { continue };
            if items.len() == MOST_ITEMS {
                return items;
            }
            if !matches!(kind, WidgetKind::ScrollView | WidgetKind::LazyList) {
                open.push((child, Some(items.len())));
            }
            items.push(ShapeItem { node: child, inside, kind, fit: None, before, after });
        }
    }
    items
}

/// A span on one axis: where it begins, from the edge of the box, and how long it is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    at: f32,
    long: f32,
}

impl Span {
    fn towards(self, to: Self, part: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * part;
        Self { at: mix(self.at, to.at), long: mix(self.long, to.long) }
    }

    fn middle(self) -> f32 {
        self.at + self.long / 2.0
    }
}

/// What becomes of a view in a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stay {
    /// It is moved against the box.
    In,
    /// It is no longer looked after, and has to be written once more as it rests.
    Out,
    /// Its view went away, or something else looks after it.
    Gone,
}

#[derive(Clone, Copy, Debug)]
struct Item {
    node: NodeId,
    inside: Option<usize>,
    kind: WidgetKind,
    fit: Option<ContentMode>,
    before: [Span; 2],
    after: [Span; 2],
    /// What was shown last.
    shown: [Span; 2],
    /// How it looks when the box does not move it, by [`KEPT`]: what the app declared, or what another motion left it at.
    rest: [f32; 4],
    stay: Stay,
}

/// A box on its way, and what is in it.
#[derive(Clone, Debug)]
pub(super) struct Shape {
    /// The scale the box set out at, and the one it rests at.
    from: [f32; 2],
    to: [f32; 2],
    /// Its size as laid out.
    size: [f32; 2],
    items: Vec<Item>,
}

/// Where a view is looked after: the box, and its place among the items of that.
pub(super) type Place = (NodeId, usize);

const SCALES: [Channel; 2] = [Channel::ScaleX, Channel::ScaleY];
/// The channels by which a view in a box is moved against it.
const KEPT: [Channel; 4] = [Channel::TranslateX, Channel::TranslateY, Channel::ScaleX, Channel::ScaleY];
/// How a view is that nothing ever moved.
const STILL: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
/// A box that differs from its new size by less than this is not growing.
const SAME: f32 = 0.002;

fn not_nothing(scale: f32) -> f32 {
    if scale.abs() < 0.01 { 0.01 } else { scale }
}

impl Shape {
    /// Works out what every item covers when the box is at `scale`.
    fn place(&mut self, scale: [f32; 2]) {
        let part = |axis: usize| {
            let way = self.to[axis] - self.from[axis];
            (way.abs() > SAME).then(|| (scale[axis] - self.from[axis]) / way)
        };
        let (x, y) = (part(0), part(1));
        let parts = [x.or(y).unwrap_or(1.0), y.or(x).unwrap_or(1.0)];
        for item in &mut self.items {
            let mut shown = [0, 1].map(|axis| item.before[axis].towards(item.after[axis], parts[axis]));
            match item.kind {
                WidgetKind::Text | WidgetKind::Button | WidgetKind::TextInput => {
                    for (shown, after) in shown.iter_mut().zip(&item.after) {
                        shown.long = after.long;
                    }
                }
                WidgetKind::Image if !matches!(item.fit, Some(ContentMode::Cover | ContentMode::Fill)) => {
                    // One factor for both sides. A picture that is shown whole stays in its place, and any other fills it.
                    let factor = |axis: usize| shown[axis].long / item.after[axis].long.max(1.0);
                    let factor = if item.fit.is_some() { factor(0).min(factor(1)) } else { factor(0).max(factor(1)) };
                    for (shown, after) in shown.iter_mut().zip(&item.after) {
                        let long = after.long * factor;
                        *shown = Span { at: shown.middle() - long / 2.0, long };
                    }
                }
                _ => {}
            }
            item.shown = shown;
        }
    }

    /// What to write to an item for that, by [`KEPT`], with the box at `scale`. What the item rests at is on top of it: moved as
    /// far on the screen as it is at rest, and as much larger.
    fn values(&self, item: &Item, scale: [f32; 2]) -> [f32; 4] {
        let mut values = item.rest;
        for axis in 0..2 {
            let (laid_out, shown, outer) = match item.inside.map(|index| &self.items[index]) {
                Some(outer) => (outer.after[axis], outer.shown[axis], outer.shown[axis].long / outer.after[axis].long.max(0.01)),
                None => {
                    // Without the scale that the box itself rests at: that is the same for all of it.
                    let scale = scale[axis] / not_nothing(self.to[axis]);
                    let whole = Span { at: 0.0, long: self.size[axis] };
                    (whole, Span { at: 0.0, long: self.size[axis] * scale }, scale)
                }
            };
            let outer = not_nothing(outer);
            let rests = item.after[axis].middle() - laid_out.middle();
            values[axis] = (item.shown[axis].middle() - shown.middle() + item.rest[axis]) / outer - rests;
            values[axis + 2] = item.rest[axis + 2] * item.shown[axis].long / item.after[axis].long.max(0.01) / outer;
        }
        values
    }
}

impl MotionEngine {
    /// Keeps the shape of what is in `root` for as long as `root` is on its way to another size. Call it after
    /// [`start_flip`](Self::start_flip) with the frames of the box and with [`shape_items`]. Does nothing for a box that only moves.
    pub fn keep_shapes(&mut self, root: NodeId, before: Frame, after: Frame, items: &[ShapeItem]) {
        let mut known = self.shapes.remove(&root);
        let still = |engine: &Self, channel| engine.shown(root, channel).unwrap_or(1.0);
        let way = SCALES.map(|channel| match self.driving(root, channel) {
            Some(track) => (track.from, track.to),
            None => (still(self, channel), still(self, channel)),
        });
        if way.iter().all(|(from, to)| (to - from).abs() <= SAME) || items.is_empty() {
            if let Some(mut known) = known {
                known.items.iter_mut().filter(|item| item.stay == Stay::In).for_each(|item| item.stay = Stay::Out);
                self.shapes.insert(root, known);
            }
            return;
        }
        let spans = |frame: Frame, of: Frame| {
            [Span { at: frame.x - of.x, long: frame.width }, Span { at: frame.y - of.y, long: frame.height }]
        };
        let mut kept: Vec<Item> = Vec::with_capacity(items.len());
        for item in items {
            let mut was = spans(item.before, before);
            let mut rest = None;
            if let Some(&(box_of_it, index)) = self.in_shape.get(&item.node) {
                if box_of_it != root {
                    rest = self.shapes.get(&box_of_it).map(|shape| shape.items[index].rest);
                    self.forget_shape(item.node);
                } else if let Some(known) = known.as_mut().map(|known| &mut known.items[index]) {
                    // Caught on its way, it goes on from where it is seen.
                    if known.stay == Stay::In {
                        was = known.shown;
                    }
                    rest = Some(known.rest);
                    known.stay = Stay::Gone;
                }
            }
            let rest = rest.unwrap_or_else(|| self.rest_of(item.node));
            let ShapeItem { node, inside, kind, fit, .. } = *item;
            kept.push(Item { node, inside, kind, fit, before: was, after: spans(item.after, after), shown: was, rest, stay: Stay::In });
        }
        // What was in the box and is not any more would stay as it was drawn last.
        let left = known.into_iter().flat_map(|known| known.items).filter(|item| item.stay != Stay::Gone);
        kept.extend(left.map(|item| Item { inside: None, stay: Stay::Out, ..item }));
        for (index, item) in kept.iter().enumerate() {
            self.in_shape.insert(item.node, (root, index));
        }
        let [(x, to_x), (y, to_y)] = way;
        self.shapes.insert(root, Shape { from: [x, y], to: [to_x, to_y], size: [after.width, after.height], items: kept });
    }

    /// How `node` looks when nothing moves it, by [`KEPT`].
    fn rest_of(&self, node: NodeId) -> [f32; 4] {
        if self.immediates.is_empty() && self.on_node(node).next().is_none() {
            let look = self.pose(node).or_else(|| super::owner::look(&self.declared, node));
            return look.map_or(STILL, |look| KEPT.map(|channel| look.value(channel)));
        }
        let mut rest = STILL;
        for (rest, channel) in rest.iter_mut().zip(KEPT) {
            *rest = self.resting(node, channel).unwrap_or(*rest);
        }
        rest
    }

    /// What `node` rests at in a box that is on its way, where its pose is not that.
    pub(super) fn rest_in_shape(&self, node: NodeId, channel: Channel) -> Option<f32> {
        let kept = KEPT.iter().position(|kept| *kept == channel)?;
        let (root, index) = *self.in_shape.get(&node)?;
        Some(self.shapes.get(&root)?.items[index].rest[kept])
    }

    /// Notes that something else than its box has put `node`'s `channel` at `value`, which is what it rests at from now on.
    pub(super) fn note_rest(&mut self, node: NodeId, channel: Channel, value: f32) {
        if self.in_shape.is_empty() {
            return;
        }
        let Some(kept) = KEPT.iter().position(|kept| *kept == channel) else { return };
        let Some(&(root, index)) = self.in_shape.get(&node) else { return };
        if let Some(shape) = self.shapes.get_mut(&root) {
            shape.items[index].rest[kept] = value;
        }
    }

    /// Writes where the items of every box belong whose scale changed in this step.
    pub(super) fn move_shapes(&mut self) {
        if self.shapes.is_empty() {
            return;
        }
        let mut shapes = std::mem::take(&mut self.shapes);
        shapes.retain(|&root, shape| {
            let mut is_there = true;
            for (channel, to) in SCALES.into_iter().zip(&mut shape.to) {
                if let Some(track) = self.driving(root, channel) {
                    is_there = false;
                    // The app may have given the box another scale on the way.
                    if !matches!(track.driver, super::Driver::Decay(_)) {
                        *to = super::lands_at(&track.driver, track.from, track.to);
                    }
                }
            }
            let scale = self.batch.frame(root).map(|frame| [frame.scale_x, frame.scale_y]);
            if let Some(scale) = scale.filter(|_| !is_there) {
                shape.place(scale);
                for item in shape.items.iter().filter(|item| item.stay == Stay::In) {
                    self.write_kept(item.node, shape.values(item, scale));
                    if item.fit == Some(ContentMode::Cover) {
                        self.batch.crops.push((item.node, Some(item.shown.map(|span| span.long))));
                    }
                }
            }
            for item in &mut shape.items {
                // Also when something else stopped the box half way: nothing would put its content right after that.
                if item.stay == Stay::Out || (is_there && item.stay == Stay::In) {
                    self.write_kept(item.node, item.rest);
                    if item.fit == Some(ContentMode::Cover) {
                        self.batch.crops.push((item.node, None));
                    }
                    self.in_shape.remove(&item.node);
                    item.stay = Stay::Gone;
                }
            }
            !is_there
        });
        self.shapes = shapes;
    }

    /// Writes the channels of `node` that no finger, no motion of its own and no link has.
    fn write_kept(&mut self, node: NodeId, values: [f32; 4]) {
        let alone = self.held.is_empty() && self.links.is_empty() && self.on_node(node).next().is_none();
        for (channel, value) in KEPT.into_iter().zip(values) {
            if alone || !(self.is_held(node, channel) || self.driving(node, channel).is_some() || self.is_linked(node, channel)) {
                self.batch.frame_mut(node, &self.poses, &self.declared).write(channel, value);
            }
        }
    }

    /// Forgets a node in a box, because it is gone or something else looks after it. What is in it is put back.
    ///
    /// A box that is gone needs nothing here: it is on its way no more, so the next step puts back what is left of it.
    pub(super) fn forget_shape(&mut self, node: NodeId) {
        let Some((root, index)) = self.in_shape.remove(&node) else { return };
        let Some(shape) = self.shapes.get_mut(&root) else { return };
        shape.items[index].stay = Stay::Gone;
        if shape.items[index].fit == Some(ContentMode::Cover) {
            self.uncropped.push(node);
        }
        for at in index + 1..shape.items.len() {
            let outer = shape.items[at].inside.map(|outer| shape.items[outer].stay);
            if shape.items[at].stay == Stay::In && outer.is_some_and(|outer| outer != Stay::In) {
                shape.items[at].stay = Stay::Out;
            }
        }
        if shape.items.iter().all(|item| item.stay == Stay::Gone) {
            self.shapes.remove(&root);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::node_id_from_i32_pair;
    use crate::motion::{
        Curve, Driver, MotionLink, MotionPriority, MotionTransform, ScrollStop, SpringConfig, Timing, flip_delta_centered,
    };
    use crate::mutation::MutationOp;

    fn node(n: i32) -> NodeId {
        node_id_from_i32_pair(0, n)
    }

    fn frame(x: f32, y: f32, width: f32, height: f32) -> Frame {
        Frame { x, y, width, height }
    }

    fn rect(f: Frame) -> (f32, f32, f32, f32) {
        (f.x, f.y, f.width, f.height)
    }

    /// What `item` covers of the screen, through the boxes it is in.
    fn seen(engine: &MotionEngine, chain: &[(NodeId, Frame)]) -> Frame {
        let ((root, laid_out), inner) = chain.split_first().unwrap();
        let pose = |id: NodeId| engine.pose(id).map_or_else(MotionTransform::default, |pose| pose.transform());
        let middle = |f: Frame| (f.x + f.width / 2.0, f.y + f.height / 2.0);
        let (mut own, mut outer) = (pose(*root), *laid_out);
        let mut at = (middle(outer).0 + own.translate_x, middle(outer).1 + own.translate_y);
        let mut scale = (own.scale_x, own.scale_y);
        for (id, laid_out) in inner {
            own = pose(*id);
            let (from, to) = (middle(outer), middle(*laid_out));
            at = (at.0 + (to.0 - from.0 + own.translate_x) * scale.0, at.1 + (to.1 - from.1 + own.translate_y) * scale.1);
            scale = (scale.0 * own.scale_x, scale.1 * own.scale_y);
            outer = *laid_out;
        }
        let (width, height) = (outer.width * scale.0, outer.height * scale.1);
        frame(at.0 - width / 2.0, at.1 - height / 2.0, width, height)
    }

    const CARD: [Frame; 2] = [Frame { x: 0.0, y: 0.0, width: 200.0, height: 80.0 }, Frame { x: 20.0, y: 10.0, width: 300.0, height: 240.0 }];

    struct Card {
        engine: MotionEngine,
        items: Vec<ShapeItem>,
    }

    impl Card {
        /// A card with a title, a picture, and a box that has a label in it.
        fn new() -> Self {
            let fit = |kind| (kind == WidgetKind::Image).then_some(ContentMode::Cover);
            let item = |n, inside, kind, before, after| ShapeItem { node: node(n), inside, kind, fit: fit(kind), before, after };
            let items = vec![
                item(2, None, WidgetKind::Text, frame(10.0, 10.0, 90.0, 20.0), frame(30.0, 20.0, 90.0, 20.0)),
                item(3, None, WidgetKind::Image, frame(150.0, 10.0, 40.0, 40.0), frame(30.0, 50.0, 280.0, 140.0)),
                item(4, None, WidgetKind::View, frame(10.0, 40.0, 100.0, 30.0), frame(30.0, 200.0, 280.0, 40.0)),
                item(5, Some(2), WidgetKind::Text, frame(20.0, 45.0, 50.0, 20.0), frame(40.0, 210.0, 50.0, 20.0)),
            ];
            Self { engine: MotionEngine::new(), items }
        }

        fn grow(&mut self) {
            let inverted = flip_delta_centered(rect(CARD[0]), rect(CARD[1]));
            self.engine.start_flip(node(1), inverted, SpringConfig::gentle());
            self.engine.keep_shapes(node(1), CARD[0], CARD[1], &self.items);
        }

        fn seen(&self, n: i32) -> Frame {
            let mut chain = vec![(node(1), CARD[1])];
            let item = |n| self.items.iter().find(|item| item.node == node(n)).unwrap();
            if let Some(outer) = item(n).inside {
                chain.push((self.items[outer].node, self.items[outer].after));
            }
            chain.push((node(n), item(n).after));
            seen(&self.engine, &chain)
        }
    }

    #[test]
    fn text_keeps_its_size_and_a_picture_covers_its_place_all_the_way() {
        let mut card = Card::new();
        card.grow();
        let shown = |batch: &crate::motion::MotionBatch| batch.crops().iter().find(|(id, _)| *id == node(3)).and_then(|(_, shown)| *shown);
        let mut part = shown(card.engine.step(0.0));
        let start = card.seen(2);
        assert!((start.x - 10.0).abs() < 0.05 && (start.y - 10.0).abs() < 0.05, "it sets out where it was: {start:?}");
        let label = card.seen(5);
        assert!((label.x - 20.0).abs() < 0.05 && (label.y - 45.0).abs() < 0.05, "{label:?}");
        let was = card.seen(3);
        assert!((was.width - 40.0).abs() < 0.05 && (was.height - 40.0).abs() < 0.05, "no closer than it was: {was:?}");
        let mut frames = 0;
        while !card.engine.is_idle() {
            for n in [2, 5] {
                let (seen, laid_out) = (card.seen(n), card.items.iter().find(|item| item.node == node(n)).unwrap().after);
                let same = (seen.width - laid_out.width).abs() < 0.05 && (seen.height - laid_out.height).abs() < 0.05;
                assert!(same, "text {n} is {seen:?} in frame {frames}");
            }
            // The host is told the size of the place, so that it can show the part of the picture that belongs there.
            let picture = card.seen(3);
            let is_there = (picture.width - 280.0).abs() < 0.5 && (picture.height - 140.0).abs() < 0.5;
            assert!(part.is_some() || is_there, "{picture:?} is stretched in frame {frames}");
            let [width, height] = part.unwrap_or([280.0, 140.0]);
            assert!((width - picture.width).abs() < 0.5 && (height - picture.height).abs() < 0.5, "{width} by {height}, and {picture:?} is seen");
            part = shown(card.engine.step(1.0 / 60.0));
            frames += 1;
        }
        assert!(frames > 10 && part.is_none(), "{frames} frames, and whole at the end");
        for item in &card.items {
            let pose = card.engine.pose(item.node).unwrap().transform();
            assert_eq!(pose, MotionTransform::default(), "nothing is left of it");
        }
        assert!(card.engine.shapes.is_empty());
    }

    /// Forty by forty at first, and twice as wide as high at the end.
    #[test]
    fn a_picture_that_is_shown_whole_stays_whole_and_a_stretched_one_is_stretched() {
        for (fit, start) in [(Some(ContentMode::Contain), (40.0, 20.0)), (None, (80.0, 40.0)), (Some(ContentMode::Fill), (40.0, 40.0))] {
            let mut card = Card::new();
            card.items[1].fit = fit;
            card.grow();
            assert!(card.engine.step(0.0).crops().is_empty(), "{fit:?}: the host has nothing to choose");
            let seen = card.seen(3);
            assert!((seen.width - start.0).abs() < 0.05 && (seen.height - start.1).abs() < 0.05, "{fit:?}: {seen:?}");
            assert!((seen.x + seen.width / 2.0 - 170.0).abs() < 0.05 && (seen.y + seen.height / 2.0 - 30.0).abs() < 0.05, "in the middle: {seen:?}");
        }
    }

    #[test]
    fn a_transition_that_turns_round_goes_on_from_where_everything_is() {
        let mut card = Card::new();
        card.grow();
        for _ in 0..8 {
            card.engine.step(1.0 / 60.0);
        }
        let before = [2, 3, 4, 5].map(|n| card.seen(n));
        // The same place again, from where the card is seen now.
        let inverted = card.engine.pose(node(1)).unwrap().transform();
        card.engine.start_flip(node(1), inverted, SpringConfig::gentle());
        card.engine.keep_shapes(node(1), CARD[0], CARD[1], &card.items);
        card.engine.step(0.0);
        for (n, was) in [2, 3, 4, 5].into_iter().zip(before) {
            let is = card.seen(n);
            assert!((is.x - was.x).abs() < 0.1 && (is.y - was.y).abs() < 0.1, "{n} was at {was:?} and is at {is:?}");
        }
    }

    #[test]
    fn a_view_that_goes_away_on_the_way_takes_what_is_in_it() {
        let mut card = Card::new();
        card.grow();
        card.engine.step(1.0 / 60.0);
        card.engine.stop_node(node(4));
        card.engine.step(1.0 / 60.0);
        let left = card.engine.shapes[&node(1)].items.iter().filter(|item| item.stay == Stay::In).count();
        assert_eq!(left, 2);
        card.engine.stop_node(node(1));
        card.engine.step(1.0 / 60.0);
        assert!(card.engine.shapes.is_empty() && card.engine.in_shape.is_empty());
        assert_eq!(card.engine.pose(node(2)).unwrap().transform(), MotionTransform::default(), "the box went and it stayed");
    }

    #[test]
    fn a_box_that_only_moves_leaves_its_content_alone() {
        let mut card = Card::new();
        let to = Frame { x: 90.0, ..CARD[0] };
        card.engine.start_flip(node(1), flip_delta_centered(rect(CARD[0]), rect(to)), SpringConfig::gentle());
        card.engine.keep_shapes(node(1), CARD[0], to, &card.items);
        card.engine.step(1.0 / 60.0);
        assert!(card.engine.pose(node(2)).is_none());
    }

    fn rest(engine: &mut MotionEngine) {
        for _ in 0..600 {
            engine.step(1.0 / 60.0);
        }
        assert!(engine.is_idle());
    }

    fn put(engine: &mut MotionEngine, n: i32, channel: Channel, to: f32) {
        engine.start_scalar(node(n), channel, 0.0, 0.0, to, Driver::Timing(Timing::new(0.1, Curve::linear())), MotionPriority::Standard);
        rest(engine);
    }

    fn declare(engine: &mut MotionEngine, n: i32, translate_x: f32, scale: f32) {
        engine.reconcile(&mut [MutationOp::SetTransform {
            id: node(n),
            translate_x,
            translate_y: 0.0,
            scale_x: scale,
            scale_y: scale,
            rotation_rad: 0.0,
            opacity: 1.0,
        }]);
    }

    /// The thumb of a switch went back to "off" while the state said "on".
    #[test]
    fn what_rests_somewhere_in_a_box_that_grows_ends_where_it_was() {
        let mut card = Card::new();
        put(&mut card.engine, 2, Channel::TranslateX, 120.0);
        declare(&mut card.engine, 4, 30.0, 0.5);
        let look = |engine: &MotionEngine, n| engine.pose(node(n)).map(|pose| (pose.translate_x, pose.scale_x, pose.scale_y));
        card.grow();
        card.engine.step(0.0);
        // It sets out where it was seen, 120 points beside its place in the small card.
        assert!((card.seen(2).x - 130.0).abs() < 0.05, "{:?}", card.seen(2));
        rest(&mut card.engine);
        assert_eq!(look(&card.engine, 2), Some((120.0, 1.0, 1.0)));
        assert_eq!(look(&card.engine, 4), Some((30.0, 0.5, 0.5)));
    }

    #[test]
    fn what_is_moved_or_declared_anew_on_the_way_ends_there() {
        let mut card = Card::new();
        card.grow();
        card.engine.step(1.0 / 60.0);
        card.engine.start_scalar(node(2), Channel::TranslateX, 0.0, 0.0, 44.0, Driver::Timing(Timing::new(0.05, Curve::linear())), MotionPriority::Standard);
        declare(&mut card.engine, 3, 7.0, 2.0);
        card.engine.set_channel_immediate(node(4), Channel::TranslateY, -9.0);
        rest(&mut card.engine);
        assert_eq!(card.engine.pose(node(2)).unwrap().translate_x, 44.0);
        let picture = card.engine.pose(node(3)).unwrap();
        assert_eq!((picture.translate_x, picture.scale_x), (7.0, 2.0));
        assert_eq!(card.engine.pose(node(4)).unwrap().translate_y, -9.0);
    }

    #[test]
    fn what_follows_something_else_is_left_alone() {
        let mut card = Card::new();
        let stops = vec![ScrollStop::new(Channel::TranslateX, vec![0.0, 100.0], vec![0.0, 50.0])];
        card.engine.link(MotionLink::new(node(3), Channel::TranslateX, node(2), stops));
        put(&mut card.engine, 3, Channel::TranslateX, 100.0);
        assert_eq!(card.engine.pose(node(2)).unwrap().translate_x, 50.0);
        card.grow();
        for _ in 0..600 {
            card.engine.step(1.0 / 60.0);
        }
        let poses = [2, 3].map(|n| card.engine.pose(node(n)).unwrap().translate_x);
        assert_eq!(poses, [50.0, 100.0]);
    }

    /// Whatever the list of the second change leaves out was drawn 1.6 times as wide from then on.
    #[test]
    fn what_is_no_longer_in_the_box_when_it_changes_again_is_put_back() {
        for own_transition in [false, true] {
            let mut card = Card::new();
            declare(&mut card.engine, 2, 5.0, 1.0);
            card.grow();
            for _ in 0..4 {
                card.engine.step(1.0 / 60.0);
            }
            if own_transition {
                let to = Frame { x: 60.0, ..card.items[0].after };
                let inverted = card.engine.flip_from_pose(node(2), rect(card.items[0].after), rect(to));
                card.engine.start_flip(node(2), inverted, SpringConfig::snappy());
            }
            let back = card.engine.flip_from_pose(node(1), rect(CARD[1]), rect(CARD[0]));
            card.engine.start_flip(node(1), back, SpringConfig::gentle());
            // The title is hidden, and so is the box with the label.
            card.engine.keep_shapes(node(1), CARD[1], CARD[0], &[ShapeItem { before: card.items[1].after, after: card.items[1].before, ..card.items[1] }]);
            rest(&mut card.engine);
            assert!(card.engine.in_shape.is_empty());
            for n in [2, 4, 5] {
                let pose = card.engine.pose(node(n)).unwrap();
                let x = if n == 2 { 5.0 } else { 0.0 };
                assert_eq!((pose.translate_x, pose.translate_y, pose.scale_x, pose.scale_y), (x, 0.0, 1.0, 1.0), "{n}, {own_transition}");
            }
        }
    }

    #[test]
    fn a_box_that_rests_larger_keeps_the_shape_of_what_is_in_it() {
        let mut card = Card::new();
        declare(&mut card.engine, 1, 0.0, 1.5);
        let inverted = card.engine.flip_from_pose(node(1), rect(CARD[0]), rect(CARD[1]));
        card.engine.start_flip(node(1), inverted, SpringConfig::gentle());
        card.engine.keep_shapes(node(1), CARD[0], CARD[1], &card.items);
        while !card.engine.is_idle() {
            card.engine.step(1.0 / 60.0);
            let (title, laid_out) = (card.seen(2), card.items[0].after);
            assert!((title.width - 1.5 * laid_out.width).abs() < 0.1, "{title:?}");
        }
        assert_eq!(card.engine.pose(node(2)).unwrap().transform(), MotionTransform::default());
    }
}
