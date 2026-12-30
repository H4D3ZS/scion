//! What is in a box keeps its shape while the box changes size.
//!
//! A layout transition grows a view by scaling it, and everything in it with it: text comes out squeezed and gets right only at
//! the end. So whatever is in the box is moved against that. A text has the size of its type all the way, a picture keeps its
//! proportions, and a box in the box goes from the size it had to the one it gets, with the same done to what is in it.
//!
//! It all follows from how far the outer box has come, so there is no motion of its own that could drift away, and a transition
//! that turns round takes everything back with it.

use super::{Channel, MotionEngine};
use crate::id::NodeId;
use crate::mutation::WidgetKind;
use crate::node::Frame;
use crate::runtime::Runtime;
use crate::id::NodeMap;

/// A view in a box that changes size: where it was and where it is laid out now, in the coordinates of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeItem {
    /// The view.
    pub node: NodeId,
    /// Which of the items it is in; `None` for the box itself. The outer one comes before the inner one.
    pub inside: Option<usize>,
    /// What it is.
    pub kind: WidgetKind,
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
            let before = runtime.frame_before(child).unwrap_or(after);
            open.push((child, Some(items.len())));
            items.push(ShapeItem { node: child, inside, kind: node.kind, before, after });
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
            items.push(ShapeItem { node: child, inside, kind, before, after });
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

#[derive(Clone, Copy, Debug)]
struct Item {
    node: NodeId,
    inside: Option<usize>,
    kind: WidgetKind,
    before: [Span; 2],
    after: [Span; 2],
    /// What was shown last.
    shown: [Span; 2],
}

/// A box on its way, and what is in it.
#[derive(Clone, Debug)]
pub(super) struct Shape {
    root: NodeId,
    /// The scale the box set out at.
    from: [f32; 2],
    /// Its size as laid out.
    size: [f32; 2],
    items: Vec<Item>,
}

const SCALES: [Channel; 2] = [Channel::ScaleX, Channel::ScaleY];
const MOVES: [Channel; 2] = [Channel::TranslateX, Channel::TranslateY];
/// A box that differs from its new size by less than this is not growing.
const SAME: f32 = 0.002;

impl Shape {
    pub(super) fn names(&self, node: NodeId) -> bool {
        self.root == node
    }

    /// Where every item belongs when the box is at `scale`, as its offset and its scale on both axes.
    fn place(&mut self, scale: [f32; 2]) -> impl Iterator<Item = (NodeId, [f32; 2], [f32; 2])> + '_ {
        let part = |axis: usize| {
            let way = 1.0 - self.from[axis];
            (way.abs() > SAME).then(|| (scale[axis] - self.from[axis]) / way)
        };
        let (x, y) = (part(0), part(1));
        let parts = [x.or(y).unwrap_or(1.0), y.or(x).unwrap_or(1.0)];
        for index in 0..self.items.len() {
            let item = self.items[index];
            let mut shown = [0, 1].map(|axis| item.before[axis].towards(item.after[axis], parts[axis]));
            match item.kind {
                WidgetKind::Text | WidgetKind::Button | WidgetKind::TextInput => {
                    for (shown, after) in shown.iter_mut().zip(&item.after) {
                        shown.long = after.long;
                    }
                }
                WidgetKind::Image => {
                    // One factor for both sides, and it still fills its place.
                    let factor = |axis: usize| shown[axis].long / item.after[axis].long.max(1.0);
                    let factor = factor(0).max(factor(1));
                    for (shown, after) in shown.iter_mut().zip(&item.after) {
                        let long = after.long * factor;
                        *shown = Span { at: shown.middle() - long / 2.0, long };
                    }
                }
                _ => {}
            }
            self.items[index].shown = shown;
        }
        let (items, size) = (&self.items, self.size);
        items.iter().map(move |item| {
            let (mut offset, mut own) = ([0.0; 2], [1.0; 2]);
            for axis in 0..2 {
                let (laid_out, shown, outer) = match item.inside.map(|index| &items[index]) {
                    Some(outer) => {
                        (outer.after[axis], outer.shown[axis], outer.shown[axis].long / outer.after[axis].long.max(0.01))
                    }
                    None => {
                        let whole = Span { at: 0.0, long: size[axis] };
                        (whole, Span { at: 0.0, long: size[axis] * scale[axis] }, scale[axis])
                    }
                };
                let outer = if outer.abs() < 0.01 { 0.01 } else { outer };
                let rests = item.after[axis].middle() - laid_out.middle();
                offset[axis] = (item.shown[axis].middle() - shown.middle()) / outer - rests;
                own[axis] = item.shown[axis].long / item.after[axis].long.max(0.01) / outer;
            }
            (item.node, offset, own)
        })
    }
}

impl MotionEngine {
    /// Keeps the shape of what is in `root` for as long as `root` is on its way to another size. Call it after
    /// [`start_flip`](Self::start_flip) with the frames of the box and with [`shape_items`]. Does nothing for a box that only moves.
    pub fn keep_shapes(&mut self, root: NodeId, before: Frame, after: Frame, items: &[ShapeItem]) {
        let known = self.shapes.iter().position(|shape| shape.root == root).map(|index| self.shapes.swap_remove(index));
        let from = SCALES.map(|channel| self.driving(root, channel).map_or(1.0, |track| track.from));
        if from.iter().all(|scale| (1.0 - scale).abs() <= SAME) || items.is_empty() {
            if let Some(known) = known {
                self.rest_shape(&known);
            }
            return;
        }
        let spans = |frame: Frame, of: Frame| {
            [Span { at: frame.x - of.x, long: frame.width }, Span { at: frame.y - of.y, long: frame.height }]
        };
        let was = |node: NodeId| known.as_ref()?.items.iter().find(|item| item.node == node).map(|item| item.shown);
        let items = items.iter().map(|item| {
            // Caught on its way, it goes on from where it is seen.
            let before = was(item.node).unwrap_or_else(|| spans(item.before, before));
            Item { node: item.node, inside: item.inside, kind: item.kind, before, after: spans(item.after, after), shown: before }
        });
        self.shapes.push(Shape { root, from, size: [after.width, after.height], items: items.collect() });
    }

    /// Writes where the items of every box belong whose scale changed in this step.
    pub(super) fn move_shapes(&mut self) {
        if self.shapes.is_empty() {
            return;
        }
        let mut shapes = std::mem::take(&mut self.shapes);
        shapes.retain_mut(|shape| {
            // Also when something else stopped the box half way: nothing would put its content right after that.
            let is_there = SCALES.iter().all(|&channel| self.driving(shape.root, channel).is_none());
            let scale = self.batch.frame(shape.root).map(|frame| [frame.scale_x, frame.scale_y]);
            let Some(scale) = scale.or(is_there.then_some([1.0; 2])) else { return true };
            for (node, offset, own) in shape.place(if is_there { [1.0; 2] } else { scale }) {
                for axis in 0..2 {
                    let (offset, own) = if is_there { (0.0, 1.0) } else { (offset[axis], own[axis]) };
                    self.write_unless_taken(node, MOVES[axis], offset);
                    self.write_unless_taken(node, SCALES[axis], own);
                }
            }
            !is_there
        });
        shapes.append(&mut self.shapes);
        self.shapes = shapes;
    }

    fn write_unless_taken(&mut self, node: NodeId, channel: Channel, value: f32) {
        if !self.is_held(node, channel) && self.driving(node, channel).is_none() {
            self.batch.frame_mut(node, &self.poses, &self.declared).write(channel, value);
        }
    }

    /// Puts what was in a box back as it is laid out.
    fn rest_shape(&mut self, shape: &Shape) {
        for item in &shape.items {
            for (channel, rest) in MOVES.map(|channel| (channel, 0.0)).into_iter().chain(SCALES.map(|channel| (channel, 1.0))) {
                if !self.is_held(item.node, channel) && self.driving(item.node, channel).is_none() {
                    self.set_channel_immediate(item.node, channel, rest);
                }
            }
        }
    }

    /// Forgets a node that is gone: the box, with everything in it put back, or something in one.
    pub(super) fn forget_shape(&mut self, node: NodeId) {
        if let Some(index) = self.shapes.iter().position(|shape| shape.names(node)) {
            self.shapes.swap_remove(index);
        }
        for shape in &mut self.shapes {
            if let Some(index) = shape.items.iter().position(|item| item.node == node) {
                // What was in it goes with it. Nothing else may point to another place in the list.
                let mut gone = vec![false; shape.items.len()];
                gone[index] = true;
                for at in index + 1..shape.items.len() {
                    gone[at] = shape.items[at].inside.is_some_and(|outer| gone[outer]);
                }
                let mut places = Vec::with_capacity(gone.len());
                let mut kept = 0;
                for &gone in &gone {
                    places.push(kept);
                    kept += usize::from(!gone);
                }
                let mut at = 0;
                shape.items.retain_mut(|item| {
                    item.inside = item.inside.map(|outer| places[outer]);
                    at += 1;
                    !gone[at - 1]
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::node_id_from_i32_pair;
    use crate::motion::{MotionTransform, SpringConfig, flip_delta_centered};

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
            let item = |n, inside, kind, before, after| ShapeItem { node: node(n), inside, kind, before, after };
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
    fn text_keeps_its_size_and_a_picture_its_proportions_all_the_way() {
        let mut card = Card::new();
        card.grow();
        card.engine.step(0.0);
        let start = card.seen(2);
        assert!((start.x - 10.0).abs() < 0.05 && (start.y - 10.0).abs() < 0.05, "it sets out where it was: {start:?}");
        let label = card.seen(5);
        assert!((label.x - 20.0).abs() < 0.05 && (label.y - 45.0).abs() < 0.05, "{label:?}");
        let mut frames = 0;
        while !card.engine.is_idle() {
            for n in [2, 5] {
                let (seen, laid_out) = (card.seen(n), card.items.iter().find(|item| item.node == node(n)).unwrap().after);
                let same = (seen.width - laid_out.width).abs() < 0.05 && (seen.height - laid_out.height).abs() < 0.05;
                assert!(same, "text {n} is {seen:?} in frame {frames}");
            }
            let picture = card.seen(3);
            assert!((picture.width / picture.height - 2.0).abs() < 0.01, "{picture:?}");
            card.engine.step(1.0 / 60.0);
            frames += 1;
        }
        assert!(frames > 10);
        for item in &card.items {
            let pose = card.engine.pose(item.node).unwrap().transform();
            assert_eq!(pose, MotionTransform::default(), "nothing is left of it");
        }
        assert!(card.engine.shapes.is_empty());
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
        assert_eq!(card.engine.shapes[0].items.len(), 2);
        card.engine.stop_node(node(1));
        assert!(card.engine.shapes.is_empty());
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
}
