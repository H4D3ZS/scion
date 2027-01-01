//! Exit animations across a rebuild.
//!
//! A rebuild takes nodes away by replacing the whole tree: a fresh [`Runtime`] numbers its arena
//! from the start, so an old [`NodeId`] and a new one can be equal and mean unrelated nodes. Nothing
//! keyed by an old id may outlive that. (A child of a [`keyed`](crate::UiContext::keyed) container
//! leaves while the app runs, and its views go at once. Whoever wants to animate it keeps its key in
//! the list until the animation is over.)
//!
//! [`ExitPool`] carries motion across the boundary in three moves, the same on every host:
//!
//! * old content is matched to new, which says what left, what stayed, and what merely moved;
//! * the views of what left are handed over ([`MutationOp::RetainGhost`]) to ids no arena ever
//!   issues, and placed back into the new tree while their exit plays;
//! * tracks still running are moved to the id their content answers to now.
//!
//! A host calls [`ExitPool::begin`] once the fresh tree is built and [`ExitPool::finish`] once it
//! is laid out, then frees what [`ExitPool::release`] names as exits settle.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::BuildHasher;
use std::panic::Location;

use crate::id::{node_id_from_u64, node_id_to_u64, NodeId};
use crate::motion::{discard_entrances, has_queued_entrances, shape_items_from, GhostId, MotionEngine, Preset, SpringConfig};
use crate::mutation::{MutationOp, WidgetKind};
use crate::node::{Frame, UiNode};
use crate::runtime::Runtime;

/// Most exits in flight at once. Past this a departing node is destroyed without its exit, so
/// removing a very long list cannot double what is mounted.
pub const MAX_GHOSTS: usize = 64;

/// Slot bit no arena reaches: a [`NodeId`] with it set was reserved here, never issued.
const RESERVED_SLOT: u64 = 0x8000_0000;
/// The version half of a reserved id. Slot-map versions of occupied slots are odd.
const RESERVED_VERSION: u64 = 1 << 32;
/// Reserved slots available before they are reused (the last one is slot-map's null index).
const RESERVED_SLOTS: u64 = 0x7fff_ffff;

/// Whether `id` names a retained view instead of a node of any tree.
#[must_use]
pub fn is_ghost_id(id: NodeId) -> bool {
    node_id_to_u64(id) & RESERVED_SLOT != 0
}

/// A departed subtree whose native views are still mounted.
#[derive(Debug)]
struct Ghost {
    /// Every retained view, the one carrying the exit first.
    members: Vec<NodeId>,
    /// The live node the ghost sits in.
    parent: NodeId,
    /// Which of `parent`'s children it sits right below.
    slot: usize,
    /// Its position once the other ghosts in `parent` are counted too.
    index: usize,
    /// Its rectangle when it left, in the absolute coordinates of [`UiNode::frame`].
    frame: Frame,
}

/// Where a departed node belongs in the new tree. Ordered back to front within a parent.
struct Place {
    parent: NodeId,
    /// Position of the nearest sibling above it that stayed.
    slot: usize,
    /// Position it had among its old siblings, which orders ghosts sharing a slot.
    was: usize,
    /// Whether its own parent left too, so it moved up to an ancestor.
    climbed: bool,
}

/// A surviving node that animates its layout, and where it was.
#[derive(Debug)]
struct Flip {
    node: NodeId,
    was: Frame,
    spring: SpringConfig,
}

/// The views held back for their exit animation. See the [module docs](self).
#[derive(Debug, Default)]
pub struct ExitPool {
    issued: u64,
    ghosts: Vec<Ghost>,
    flips: Vec<Flip>,
    /// Where everything that stayed was in the old tree, by its new name.
    were: HashMap<NodeId, Frame>,
    /// Between [`Self::begin`] and [`Self::finish`]: the ghosts are not in the new tree yet.
    unplaced: bool,
}

impl ExitPool {
    /// Number of exits in flight.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ghosts.len()
    }

    /// Whether no exit is in flight.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ghosts.is_empty()
    }

    /// The outermost view of every exit still playing.
    #[cfg(feature = "motion-acceptance")]
    pub fn roots(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.ghosts.iter().map(|g| g.members[0])
    }

    /// How many native views those exits hold, descendants included.
    #[cfg(feature = "motion-acceptance")]
    #[must_use]
    pub fn view_count(&self) -> usize {
        self.ghosts.iter().map(|g| g.members.len()).sum()
    }

    /// Forgets every ghost, for a host that has dropped their views itself.
    pub fn clear(&mut self) {
        self.ghosts.clear();
        self.flips.clear();
        self.unplaced = false;
    }

    /// Replaces the teardown of `old` for a rebuild into `fresh`: returns the ops that hand
    /// exiting views over and destroy the rest. Apply them before anything `fresh` emits.
    ///
    /// `exits` and `transitions` are the registrations collected for `old`. Entrances `fresh`
    /// queued for content that was already there are dropped.
    pub fn begin<S: BuildHasher>(
        &mut self,
        old: &Runtime,
        fresh: &Runtime,
        exits: &HashMap<NodeId, Preset, S>,
        transitions: &HashMap<NodeId, SpringConfig, S>,
        engine: &mut MotionEngine,
    ) -> Vec<MutationOp> {
        self.flips.clear();
        let destroy = |id| MutationOp::DestroyView { id };
        if exits.is_empty()
            && transitions.is_empty()
            && self.ghosts.is_empty()
            && engine.is_idle()
            && !has_queued_entrances()
        {
            // Nothing carries over, and the new tree reissues the ids: a drag must not start from
            // where another view once rested.
            engine.clear();
            return old.nodes().map(|(id, _)| destroy(id)).collect();
        }

        let stayed = match_trees(old, fresh);
        let mut ops = Vec::new();

        // Exits already playing keep playing, wherever their parent went.
        let mut places: Vec<(Place, Ghost)> = Vec::new();
        for ghost in std::mem::take(&mut self.ghosts) {
            match locate(old, fresh, &stayed, ghost.parent, ghost.slot) {
                Some(place) => places.push((place, ghost)),
                None => ops.extend(ghost.members.into_iter().map(destroy)),
            }
        }
        let playing: HashSet<NodeId> = places.iter().flat_map(|(_, g)| g.members.iter().copied()).collect();

        let mut retained: HashMap<NodeId, NodeId> = HashMap::new();
        let mut started = Vec::new();
        let reduced = engine.reduce_motion_active();
        for (node, preset) in departing(old, &stayed, exits) {
            if places.len() >= MAX_GHOSTS {
                break;
            }
            let (Some(frame), Some(parent)) = (node.frame, node.parent) else {
                continue;
            };
            let opacity = node.resolved_visibility(&old.viewport()).opacity;
            let mut plan = preset.resolve(frame.width, frame.height).with_opacity(opacity);
            if reduced {
                plan = plan.in_place(opacity);
            }
            let slot = child_slot(old, parent, node.id);
            let Some(place) = locate(old, fresh, &stayed, parent, slot) else { continue };
            if plan.tracks.is_empty() {
                continue;
            }
            let mut members = Vec::new();
            for id in subtree(old, node.id) {
                let ghost = self.reserve();
                retained.insert(id, ghost);
                members.push(ghost);
                ops.push(MutationOp::RetainGhost { id, ghost });
            }
            started.push((GhostId(members[0]), plan));
            places.push((place, Ghost { members, parent, slot, index: slot, frame }));
        }
        ops.extend(old.nodes().filter(|(id, _)| !retained.contains_key(id)).map(|(id, _)| destroy(id)));

        let orphans = engine.rekey(|id| {
            if playing.contains(&id) { Some(id) } else { retained.get(&id).or_else(|| stayed.get(&id)).copied() }
        });
        // An exit started inside one tree still answers to that tree's id, so it ends here.
        ops.extend(orphans.into_iter().filter(|g| !is_ghost_id(g.0)).map(|g| destroy(g.0)));

        for (ghost, plan) in started {
            engine.start_exits(ghost, &plan);
        }

        places.sort_by_key(|(p, g)| {
            let level = if p.climbed { 2 } else { u8::from(!playing.contains(&g.members[0])) };
            (node_id_to_u64(p.parent), p.slot, p.was, level)
        });
        let mut above = (None, 0);
        for (place, mut ghost) in places {
            // Ghosts already placed in this parent push later ones up by one each.
            above = if above.0 == Some(place.parent) { (above.0, above.1 + 1) } else { (Some(place.parent), 0) };
            ghost.parent = place.parent;
            ghost.slot = place.slot;
            ghost.index = place.slot + above.1;
            self.ghosts.push(ghost);
        }
        self.unplaced = !self.ghosts.is_empty();

        for (id, spring) in transitions {
            if let (Some(node), Some(was)) = (stayed.get(id), old.get_node(*id).and_then(|n| n.frame)) {
                self.flips.push(Flip { node: *node, was, spring: *spring });
            }
        }
        // What is in a box that grows keeps its shape, and the new tree does not know where it was.
        self.were = if self.flips.is_empty() {
            HashMap::new()
        } else {
            stayed.iter().filter_map(|(was, is)| Some((*is, old.get_node(*was)?.frame?))).collect()
        };
        let arrived: HashSet<NodeId> = stayed.into_values().collect();
        discard_entrances(|id| arrived.contains(&id));
        ops
    }

    /// Completes [`Self::begin`] once `fresh` is laid out: returns the ops that put the ghosts into
    /// the new tree (apply them after everything `fresh` emitted), and starts the layout
    /// transitions of content that moved.
    ///
    /// `shows_parts`: whether the host can show a part of a picture, see [`MotionBatch::crops`](crate::MotionBatch::crops).
    pub fn finish(&mut self, fresh: &Runtime, engine: &mut MotionEngine, shows_parts: bool) -> Vec<MutationOp> {
        engine.bring_home();
        let were = std::mem::take(&mut self.were);
        let flips = std::mem::take(&mut self.flips);
        let has_own: HashSet<NodeId> = flips.iter().map(|flip| flip.node).collect();
        for (node, spring, was, now) in moved(fresh, flips) {
            // Still moving from an earlier change: go on from where the view is, to where it was
            // going.
            let rect = |f: Frame| (f.x, f.y, f.width, f.height);
            let inverted = engine.flip_from_pose(node, rect(was), rect(now));
            engine.start_flip(node, inverted, spring);
            if (was.width, was.height) == (now.width, now.height) {
                continue;
            }
            let (Some(was), Some(now)) = (were.get(&node), fresh.get_node(node).and_then(|node| node.frame)) else { continue };
            let mut items = shape_items_from(fresh, node, |id| has_own.contains(&id), |id| were.get(&id).copied());
            if !shows_parts {
                items.iter_mut().for_each(|item| item.fit = None);
            }
            engine.keep_shapes(node, *was, now, &items);
        }

        if !std::mem::take(&mut self.unplaced) {
            return Vec::new();
        }
        let mut ops = Vec::with_capacity(self.ghosts.len() * 2);
        for ghost in &self.ghosts {
            let Frame { x, y, width, height } = ghost.frame;
            ops.push(MutationOp::AttachChild { parent: ghost.parent, child: ghost.members[0], index: ghost.index });
            ops.push(MutationOp::SetFrame { id: ghost.members[0], x, y, width, height, transition: None });
        }
        ops
    }

    /// Expands exits that settled into every view to free, and forgets them.
    pub fn release(&mut self, settled: Vec<GhostId>, engine: &mut MotionEngine) -> Vec<GhostId> {
        let mut free = Vec::with_capacity(settled.len());
        for ghost in settled {
            let Some(i) = self.ghosts.iter().position(|g| g.members[0] == ghost.0) else {
                free.push(ghost);
                continue;
            };
            for id in self.ghosts.remove(i).members {
                engine.stop_node(id);
                free.push(GhostId(id));
            }
        }
        free
    }

    fn reserve(&mut self) -> NodeId {
        let slot = self.issued % RESERVED_SLOTS;
        self.issued += 1;
        node_id_from_u64(RESERVED_VERSION | RESERVED_SLOT | slot)
    }
}

/// The views among `ops` whose node is gone and that play an exit. The runtime takes each of them out of its parent first, and a
/// host has to leave that out: a view that is nowhere cannot be seen to leave.
#[must_use]
pub fn leaving(ops: &[MutationOp], has_exit: impl Fn(NodeId) -> bool) -> Vec<NodeId> {
    let gone = |op: &MutationOp| if let MutationOp::DestroyView { id } = op { Some(*id) } else { None };
    ops.iter().filter_map(gone).filter(|id| has_exit(*id)).collect()
}

/// Pairs each old node with the new node that is the same content.
///
/// Children of a paired parent pair in order among those that look alike: same kind, same tag, and
/// given their entrance or exit at the same place in the source.
fn match_trees(old: &Runtime, fresh: &Runtime) -> HashMap<NodeId, NodeId> {
    type Look<'a> = (WidgetKind, Option<&'a str>, Option<&'static Location<'static>>);
    fn look(node: &UiNode) -> Look<'_> {
        (node.kind, node.tag.as_deref(), node.motion_site)
    }

    let mut pairs = HashMap::new();
    let mut open = Vec::new();
    if let (Some(a), Some(b)) = (old.root(), fresh.root())
        && let (Some(a), Some(b)) = (old.get_node(a), fresh.get_node(b))
        && look(a) == look(b)
    {
        open.push((a, b));
    }
    while let Some((a, b)) = open.pop() {
        pairs.insert(a.id, b.id);
        let mut waiting: HashMap<Look<'_>, VecDeque<&UiNode>> = HashMap::new();
        for child in b.children.iter().filter_map(|id| fresh.get_node(*id)) {
            waiting.entry(look(child)).or_default().push_back(child);
        }
        for child in a.children.iter().filter_map(|id| old.get_node(*id)) {
            if let Some(twin) = waiting.get_mut(&look(child)).and_then(VecDeque::pop_front) {
                open.push((child, twin));
            }
        }
    }
    pairs
}

/// The outermost visible nodes that left and have an exit, back to front.
fn departing<'a, S: BuildHasher>(
    old: &'a Runtime,
    stayed: &HashMap<NodeId, NodeId>,
    exits: &HashMap<NodeId, Preset, S>,
) -> Vec<(&'a UiNode, Preset)> {
    let mut found = Vec::new();
    if exits.is_empty() {
        return found;
    }
    let mut open: Vec<NodeId> = old.root().into_iter().collect();
    while let Some(node) = open.pop().and_then(|id| old.get_node(id)) {
        if node.visibility.hidden {
            continue;
        }
        match exits.get(&node.id) {
            Some(preset) if !stayed.contains_key(&node.id) => found.push((node, *preset)),
            _ => open.extend(node.children.iter().rev()),
        }
    }
    found
}

/// `root` and everything under it, parents first.
fn subtree(tree: &Runtime, root: NodeId) -> Vec<NodeId> {
    let mut ids = vec![root];
    let mut next = 0;
    while let Some(node) = ids.get(next).copied() {
        next += 1;
        ids.extend(tree.get_node(node).into_iter().flat_map(|n| n.children.iter().copied()));
    }
    ids
}

fn child_slot(tree: &Runtime, parent: NodeId, child: NodeId) -> usize {
    tree.get_node(parent).and_then(|p| p.children.iter().position(|c| *c == child)).unwrap_or(0)
}

/// Finds the place in `fresh` for something that sat in `parent` before its child number `slot`:
/// inside the nearest ancestor that stayed, right below the nearest sibling above it that stayed.
/// Whatever takes its place is therefore covered by it, not the other way round.
fn locate(
    old: &Runtime,
    fresh: &Runtime,
    stayed: &HashMap<NodeId, NodeId>,
    mut parent: NodeId,
    mut slot: usize,
) -> Option<Place> {
    let mut climbed = false;
    loop {
        let node = old.get_node(parent)?;
        if let Some(&home) = stayed.get(&parent) {
            let at = match node.children.iter().skip(slot).find_map(|c| stayed.get(c)) {
                Some(above) => child_slot(fresh, home, *above),
                None => fresh.get_node(home)?.children.len(),
            };
            return Some(Place { parent: home, slot: at, was: slot, climbed });
        }
        climbed = true;
        let Some(up) = node.parent else {
            // Not even the screen is the same: play on top of the new one.
            let root = fresh.root()?;
            let top = fresh.get_node(root)?.children.len();
            return Some(Place { parent: root, slot: top, was: slot, climbed });
        };
        slot = child_slot(old, up, parent);
        parent = up;
    }
}

/// The survivors whose rectangle changed, with both rectangles measured from the nearest ancestor
/// that is animating too: content riding along inside a moving card does not move twice.
fn moved(fresh: &Runtime, flips: Vec<Flip>) -> Vec<(NodeId, SpringConfig, Frame, Frame)> {
    let was: HashMap<NodeId, Frame> = flips.iter().map(|f| (f.node, f.was)).collect();
    let mut found = Vec::new();
    for flip in flips {
        let Some(node) = fresh.get_node(flip.node) else { continue };
        let Some(mut now) = node.frame else { continue };
        let mut before = flip.was;
        let mut up = node.parent.and_then(|id| fresh.get_node(id));
        while let Some(ancestor) = up {
            if let (Some(a), Some(b)) = (was.get(&ancestor.id), ancestor.frame) {
                before.x -= a.x;
                before.y -= a.y;
                now.x -= b.x;
                now.y -= b.y;
                break;
            }
            up = ancestor.parent.and_then(|id| fresh.get_node(id));
        }
        let shifted = |a: f32, b: f32| (a - b).abs() > 0.01;
        if shifted(before.x, now.x)
            || shifted(before.y, now.y)
            || shifted(before.width, now.width)
            || shifted(before.height, now.height)
        {
            found.push((flip.node, flip.spring, before, now));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::{
        drain_requests, request, MotionRequest, PanMotionAxis, PanMotionConfig, PanPhase, PanSample,
    };
    use crate::motion_host::MotionHost;
    use crate::motion_wire::{decode_motion, WireMotionFrame, CH_OPACITY, CH_TRANSLATE_Y};
    use crate::node::Transform;
    use crate::runtime::UiContext;

    /// What the platform would have mounted, kept strictly: naming a view that is not there, or
    /// creating one that is, fails the test. That is the failure a reissued id causes.
    #[derive(Default)]
    struct Screen {
        children: HashMap<NodeId, Vec<NodeId>>,
        frames: HashMap<NodeId, (f32, f32)>,
        labels: HashMap<NodeId, String>,
    }

    impl Screen {
        fn apply(&mut self, ops: Vec<MutationOp>) {
            for op in ops {
                match op {
                    MutationOp::CreateView { id, .. } => {
                        assert!(self.children.insert(id, Vec::new()).is_none(), "{id:?} was already mounted");
                    }
                    MutationOp::DestroyView { id } => self.free(id),
                    MutationOp::RetainGhost { id, ghost } => {
                        let inner = self.children.remove(&id).expect("retained a mounted view");
                        assert!(self.children.insert(ghost, inner).is_none(), "{ghost:?} is in use");
                        for list in self.children.values_mut() {
                            list.iter_mut().filter(|c| **c == id).for_each(|c| *c = ghost);
                        }
                        if let Some(label) = self.labels.remove(&id) {
                            self.labels.insert(ghost, label);
                        }
                    }
                    MutationOp::AttachChild { parent, child, index } => {
                        assert!(self.children.contains_key(&child), "attached a missing view");
                        self.detach(child);
                        let list = self.children.get_mut(&parent).expect("attached to a mounted view");
                        list.insert(index.min(list.len()), child);
                    }
                    MutationOp::SetFrame { id, x, y, .. } => {
                        assert!(self.children.contains_key(&id), "framed a missing view");
                        self.frames.insert(id, (x, y));
                    }
                    MutationOp::SetText { id, text } => {
                        self.labels.insert(id, text);
                    }
                    _ => {}
                }
            }
        }

        fn detach(&mut self, id: NodeId) {
            self.children.values_mut().for_each(|list| list.retain(|c| *c != id));
        }

        fn free(&mut self, id: NodeId) {
            assert!(self.children.remove(&id).is_some(), "freed {id:?}, which is not mounted");
            self.detach(id);
            self.frames.remove(&id);
            self.labels.remove(&id);
        }

        /// The labels under `id`, back to front.
        fn read(&self, id: NodeId) -> Vec<String> {
            let own = self.labels.get(&id).cloned();
            own.into_iter().chain(self.children[&id].iter().flat_map(|c| self.read(*c))).collect()
        }
    }

    /// A host the way the web guest is one: rebuilds, flushes, lays out, steps.
    struct App {
        runtime: Runtime,
        host: MotionHost,
        screen: Screen,
        now: f64,
    }

    fn lay_out(runtime: &mut Runtime, id: NodeId, x: f32, y: f32) {
        runtime.sync_layout_frame(id, Frame { x, y, width: 100.0, height: 50.0 });
        let children = runtime.get_node(id).expect("a live node").children.clone();
        for (i, child) in children.into_iter().enumerate() {
            lay_out(runtime, child, x, y + 50.0 * i as f32);
        }
    }

    impl App {
        fn new(ui: impl FnOnce(&mut UiContext<'_>)) -> Self {
            let _ = drain_requests();
            let mut app =
                Self { runtime: Runtime::new(), host: MotionHost::new(), screen: Screen::default(), now: 0.0 };
            app.runtime.build(|cx| {
                cx.screen(ui);
            });
            app.flush(Vec::new());
            app.settle();
            app
        }

        fn flush(&mut self, mut ops: Vec<MutationOp>) {
            let mut fresh = self.runtime.flush_mutations();
            let root = self.runtime.root().expect("a root");
            lay_out(&mut self.runtime, root, 0.0, 0.0);
            for (id, node) in self.runtime.nodes() {
                let Frame { x, y, width, height } = node.frame.expect("laid out");
                fresh.push(MutationOp::SetFrame { id, x, y, width, height, transition: None });
            }
            self.host.observe(&mut fresh);
            ops.append(&mut fresh);
            ops.extend(self.host.finish_rebuild(&self.runtime));
            self.host.drain_requests();
            self.screen.apply(ops);
        }

        fn rebuild(&mut self, ui: impl FnOnce(&mut UiContext<'_>)) {
            let mut fresh = Runtime::new();
            fresh.build(|cx| {
                cx.screen(ui);
            });
            let ops = self.host.begin_rebuild(&self.runtime, &fresh);
            self.runtime = fresh;
            self.flush(ops);
        }

        /// One displayed frame; returns what it moved.
        fn step(&mut self) -> Vec<WireMotionFrame> {
            self.now += 1.0 / 60.0;
            let mut out = Vec::new();
            if !self.host.step(self.now, &mut out) {
                return Vec::new();
            }
            let decoded = decode_motion(&out).expect("a valid frame");
            for ghost in decoded.completed_ghosts {
                self.screen.free(ghost.0);
            }
            decoded.frames
        }

        fn settle(&mut self) {
            for _ in 0..600 {
                self.step();
                if self.host.is_idle() {
                    return;
                }
            }
            panic!("motion never settled");
        }

        fn labels(&self) -> Vec<String> {
            self.screen.read(self.runtime.root().expect("a root"))
        }

        /// Everything mounted belongs to the live tree again.
        fn assert_clean(&self) {
            assert_eq!(self.screen.children.len(), self.runtime.nodes().count(), "a view leaked");
            assert_eq!(self.host.exits_in_flight(), 0);
        }
    }

    fn row(cx: &mut UiContext<'_>, name: &str) {
        let id = cx
            .view(|cx| {
                cx.text(name);
            })
            .tag(name)
            .mark_motion_site()
            .id();
        request(MotionRequest::Enter { node: id, preset: Preset::FadeInUp(16.0) });
        request(MotionRequest::Exit { node: id, preset: Preset::FadeOutDown(24.0) });
        request(MotionRequest::LayoutTransition { node: id, spring: SpringConfig::snappy() });
    }

    fn rows<'a>(names: &'a [&'a str]) -> impl FnOnce(&mut UiContext<'_>) + 'a {
        move |cx| names.iter().for_each(|name| row(cx, name))
    }

    #[test]
    fn a_removed_row_plays_its_exit_in_place_and_is_then_freed() {
        let mut app = App::new(rows(&["a", "b", "c"]));
        let c = app.runtime.root().and_then(|r| app.runtime.get_node(r)).expect("a root").children[2];
        app.rebuild(rows(&["a", "c"]));

        assert_eq!(app.labels(), ["a", "b", "c"], "the departed row is still there, children and all");
        let root = app.runtime.root().expect("a root");
        let ghost = app.screen.children[&root][1];
        assert!(is_ghost_id(ghost));
        assert_eq!(app.screen.frames[&ghost], (0.0, 50.0), "where it was");

        let first = app.step();
        let fading = first.iter().find(|f| f.node == ghost).expect("the ghost is driven");
        assert!(fading.has(CH_OPACITY) && fading.opacity > 0.5);
        let mut last = fading.opacity;
        while app.host.exits_in_flight() > 0 {
            if let Some(f) = app.step().iter().find(|f| f.node == ghost && f.has(CH_OPACITY)) {
                assert!(f.opacity <= last, "the exit only fades out");
                last = f.opacity;
            }
        }
        assert!(last < 0.1);
        app.settle();
        assert_eq!(app.labels(), ["a", "c"]);
        assert!(app.runtime.get_node(c).is_none() || c != ghost);
        app.assert_clean();
    }

    #[test]
    fn content_that_stayed_does_not_enter_again_but_new_content_does() {
        let mut app = App::new(rows(&["a", "b"]));
        app.rebuild(rows(&["a", "b", "c"]));
        let root = app.runtime.root().expect("a root");
        let live = app.runtime.get_node(root).expect("a root").children.clone();
        let moving: Vec<NodeId> = app.step().iter().map(|f| f.node).collect();
        assert_eq!(moving, vec![live[2]], "only the new row enters");
    }

    #[test]
    fn rows_below_a_removed_one_slide_up_from_where_they_were() {
        let mut app = App::new(rows(&["a", "b", "c"]));
        app.rebuild(rows(&["a", "c"]));
        let root = app.runtime.root().expect("a root");
        let c = app.runtime.get_node(root).expect("a root").children[1];
        let frame = *app.step().iter().find(|f| f.node == c).expect("the row moves");
        assert!(frame.translate_y > 25.0 && frame.translate_y <= 50.0, "starts at its old place");
        assert!(!frame.has(CH_OPACITY), "it did not enter");
    }

    #[test]
    fn a_rebuild_while_a_view_is_resizing_keeps_its_speed() {
        const DT: f32 = 1.0 / 240.0;
        // The harness lays everything out at one size, so this drives the pool itself.
        fn screen(height: f32) -> (Runtime, NodeId) {
            let mut runtime = Runtime::new();
            let mut card = None;
            runtime.build(|cx| {
                cx.screen(|cx| card = Some(cx.view(|_| {}).tag("card").mark_motion_site().id()));
            });
            let _ = runtime.flush_mutations();
            let card = card.expect("a card");
            runtime.sync_layout_frame(card, Frame { x: 0.0, y: 0.0, width: 100.0, height });
            (runtime, card)
        }
        fn rebuild(engine: &mut MotionEngine, from: &(Runtime, NodeId), to: &(Runtime, NodeId)) {
            let mut pool = ExitPool::default();
            let transitions = HashMap::from([(from.1, SpringConfig::gentle())]);
            pool.begin(&from.0, &to.0, &HashMap::new(), &transitions, engine);
            pool.finish(&to.0, engine, true);
        }
        // The height on screen, and how fast it grows.
        fn growing(engine: &mut MotionEngine, card: NodeId, layout: f32) -> (f32, f32) {
            let mut shown = || {
                engine.step(DT);
                layout * engine.pose(card).expect("the card is moving").scale_y
            };
            let before = shown();
            let now = shown();
            (now, (now - before) / DT)
        }
        let _ = drain_requests();
        let mut engine = MotionEngine::new();
        let [small, large, larger] = [100.0, 200.0, 400.0].map(screen);
        rebuild(&mut engine, &small, &large);
        for _ in 0..20 {
            engine.step(DT);
        }
        let (was, speed) = growing(&mut engine, large.1, 200.0);
        assert!(was > 100.0 && speed > 100.0, "should be growing: {was} at {speed}");
        rebuild(&mut engine, &large, &larger);
        let (now, resumed) = growing(&mut engine, larger.1, 400.0);
        assert!((now - was).abs() < 5.0, "jumped from {was} to {now}");
        assert!((0.8 * speed..1.6 * speed).contains(&resumed), "the speed went from {speed} to {resumed}");
    }

    #[test]
    fn exits_survive_further_rebuilds_and_keep_their_place() {
        let mut app = App::new(rows(&["a", "b", "c", "d"]));
        app.rebuild(rows(&["a", "c", "d"]));
        app.step();
        app.rebuild(rows(&["a", "d"]));
        app.step();
        app.rebuild(rows(&["d"]));
        assert_eq!(app.labels(), ["a", "b", "c", "d"], "every ghost sits where it left");
        assert_eq!(app.host.exits_in_flight(), 3);
        app.settle();
        assert_eq!(app.labels(), ["d"]);
        app.assert_clean();
    }

    #[test]
    fn leaving_mid_entrance_starts_from_what_is_on_screen() {
        let mut app = App::new(rows(&["a"]));
        app.rebuild(rows(&["a", "b"]));
        for _ in 0..3 {
            app.step();
        }
        let seen = app.step().iter().find(|f| f.has(CH_OPACITY)).expect("entering").opacity;
        assert!(seen < 0.9);
        app.rebuild(rows(&["a"]));
        let next = app.step().iter().find(|f| f.has(CH_OPACITY)).expect("leaving").opacity;
        assert!((next - seen).abs() < 0.2, "jumped from {seen} to {next}");
        app.settle();
        app.assert_clean();
    }

    /// Drags `node` down by `y`, to the nearest detent, and returns what the next touch then shows.
    fn drag(app: &mut App, node: NodeId, y: f32) -> f32 {
        let config = PanMotionConfig::new(PanMotionAxis::Y).snap_y(vec![0.0, 120.0]);
        request(MotionRequest::PanMotion { node, config });
        app.host.drain_requests();
        let mut shown = 0.0;
        for (phase, ty) in [(PanPhase::Began, 0.0), (PanPhase::Changed, y), (PanPhase::Ended, y)] {
            app.host.push_pan_sample(PanSample { node, phase, tx: 0.0, ty, vx: 0.0, vy: 0.0 });
            if phase == PanPhase::Changed {
                shown = app.step()[0].translate_y;
            }
        }
        app.settle();
        shown
    }

    #[test]
    fn a_card_that_was_dragged_leaves_from_where_it_rests() {
        let mut app = App::new(rows(&["a", "b"]));
        let b = app.runtime.nodes().filter(|(_, n)| n.motion_site.is_some()).last().unwrap().0;
        assert!((drag(&mut app, b, 118.0) - 118.0).abs() < 0.01);
        app.rebuild(rows(&["a"]));
        let mut shown = 120.0;
        while app.host.exits_in_flight() > 0 {
            for next in app.step().iter().filter(|f| f.has(CH_TRANSLATE_Y)).map(|f| f.translate_y) {
                assert!(next >= shown && next < shown + 12.0, "jumped from {shown} to {next}");
                shown = next;
            }
        }
        assert!((shown - 144.0).abs() < 0.5, "dropped to {shown}, not 24 below where it was");
        app.settle();
        app.assert_clean();
    }

    #[test]
    fn a_drag_after_a_plain_rebuild_starts_where_the_new_view_is() {
        let card = |cx: &mut UiContext<'_>| {
            cx.text("card");
        };
        let mut app = App::new(card);
        let id = |app: &App| app.runtime.get_node(app.runtime.root().unwrap()).unwrap().children[0];
        let old = id(&app);
        drag(&mut app, old, 118.0);
        app.rebuild(card);
        let new = id(&app);
        assert_eq!(new, old, "the id was reissued, otherwise this proves nothing");
        let shown = drag(&mut app, new, 10.0);
        assert!((shown - 10.0).abs() < 0.01, "started from the old offset: {shown}");
    }

    #[test]
    fn a_whole_screen_can_leave() {
        let mut app = App::new(|cx| {
            cx.vstack(rows(&["a", "b"])).tag("home");
        });
        app.rebuild(|cx| {
            cx.vstack(rows(&["z"])).tag("detail");
        });
        assert_eq!(app.labels(), ["z", "a", "b"], "the old rows play over the new screen");
        app.settle();
        assert_eq!(app.labels(), ["z"]);
        app.assert_clean();
    }

    #[test]
    fn unrelated_content_of_the_same_shape_is_not_mistaken_for_the_old() {
        let leaves = |node| request(MotionRequest::Exit { node, preset: Preset::FadeOut });
        let mut app = App::new(|cx| leaves(cx.view(|_| {}).mark_motion_site().id()));
        app.rebuild(|cx| leaves(cx.view(|_| {}).mark_motion_site().id()));
        assert_eq!(app.host.exits_in_flight(), 1);
        app.settle();
        app.assert_clean();
    }

    /// What leaves fades out where it is, also what was leaving already when the setting came on.
    #[test]
    fn under_reduced_motion_what_leaves_fades_and_is_gone_soon() {
        let mut app = App::new(rows(&["a", "b", "c"]));
        app.rebuild(rows(&["a", "b"]));
        app.step();
        app.host.set_reduce_motion(true);
        app.rebuild(rows(&["a"]));
        assert_eq!(app.host.exits_in_flight(), 2);
        for _ in 0..12 {
            app.step();
        }
        assert_eq!(app.host.exits_in_flight(), 0, "150 ms");
        assert_eq!(app.labels(), ["a"]);
        app.settle();
        app.assert_clean();
    }

    #[test]
    fn churn_stays_bounded_and_returns_to_baseline() {
        let mut app = App::new(rows(&["a", "b"]));
        let names: Vec<String> = (0..200).map(|i| format!("n{i}")).collect();
        for name in &names {
            app.rebuild(rows(&["a", name, "b"]));
            app.rebuild(rows(&["a", "b"]));
            app.step();
            assert!(app.host.exits_in_flight() <= MAX_GHOSTS);
        }
        app.settle();
        assert_eq!(app.labels(), ["a", "b"]);
        app.assert_clean();
    }

    #[test]
    fn a_host_that_never_steps_keeps_no_ghosts() {
        let mut app = App::new(rows(&["a", "b"]));
        app.host = MotionHost::new();
        app.rebuild(rows(&["a"]));
        app.rebuild(rows(&[]));
        assert_eq!(app.labels(), [""; 0]);
        app.assert_clean();
    }

    #[test]
    fn a_tree_without_motion_is_simply_torn_down() {
        let plain = |cx: &mut UiContext<'_>| {
            cx.text("x");
        };
        let mut app = App::new(plain);
        let mut fresh = Runtime::new();
        fresh.build(|cx| {
            cx.screen(plain);
        });
        let ops = app.host.begin_rebuild(&app.runtime, &fresh);
        assert_eq!(ops.len(), app.runtime.nodes().count());
        assert!(ops.iter().all(|op| matches!(op, MutationOp::DestroyView { .. })));
    }

    #[test]
    fn a_half_transparent_row_leaves_from_its_own_opacity() {
        let faded = |cx: &mut UiContext<'_>| {
            let id = cx
                .view(|_| {})
                .tag("faded")
                .opacity(0.5)
                .mark_motion_site()
                .id();
            request(MotionRequest::Exit {
                node: id,
                preset: Preset::FadeOutDown(24.0),
            });
        };
        let mut app = App::new(faded);
        app.rebuild(|_| {});
        let first = app.step();
        let ghost = first
            .iter()
            .find(|f| is_ghost_id(f.node))
            .expect("the ghost is driven");
        assert!(
            ghost.has(CH_OPACITY) && ghost.opacity <= 0.5 && ghost.opacity > 0.2,
            "left from {}",
            ghost.opacity
        );
        app.settle();
        app.assert_clean();
    }

    #[test]
    fn a_view_the_tree_moved_leaves_from_there_across_a_rebuild() {
        let moved = |cx: &mut UiContext<'_>| {
            let id = cx
                .view(|_| {})
                .tag("moved")
                .transform(Transform { translate_y: 40.0, ..Transform::default() })
                .mark_motion_site()
                .id();
            request(MotionRequest::Exit { node: id, preset: Preset::FadeOutDown(24.0) });
        };
        let mut app = App::new(moved);
        app.rebuild(|_| {});
        let mut shown = 40.0;
        while app.host.exits_in_flight() > 0 {
            for next in app.step().iter().filter(|f| f.has(CH_TRANSLATE_Y)).map(|f| f.translate_y) {
                assert!(next >= shown && next < shown + 12.0, "jumped from {shown} to {next}");
                shown = next;
            }
        }
        assert!((shown - 64.0).abs() < 0.5, "dropped to {shown}, not 24 below where it was");
        app.settle();
        app.assert_clean();
    }

    #[test]
    fn a_layout_spring_given_as_an_entrance_or_exit_springs_the_layout() {
        for exit in [false, true] {
            let _ = drain_requests();
            let mut host = MotionHost::new();
            let card = crate::id::node_id_from_i32_pair(0, 1);
            let place = |y| MutationOp::SetFrame { id: card, x: 0.0, y, width: 100.0, height: 50.0, transition: None };
            host.observe(&mut vec![MutationOp::CreateView { id: card, kind: WidgetKind::View }, place(0.0)]);
            let preset = Preset::LayoutSpring(SpringConfig::snappy());
            request(if exit {
                MotionRequest::Exit { node: card, preset }
            } else {
                MotionRequest::Enter { node: card, preset }
            });
            host.drain_requests();
            assert!(host.is_idle(), "nothing has moved yet");
            host.observe(&mut vec![place(80.0)]);
            assert!(!host.is_idle(), "the move is not animated (exit: {exit})");

            let mut ops = vec![MutationOp::DestroyView { id: card }];
            host.observe(&mut ops);
            assert_eq!(ops.len(), 1, "a view with no exit to play was held back for one, and nothing ever frees it");
        }
    }
}
