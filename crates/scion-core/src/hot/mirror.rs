//! A host-side mirror of the native view tree, and the reconciler that turns a reloaded guest's
//! first frame into the minimal ops that patch the existing views in place.
//!
//! A fresh guest build replays its whole tree (`CreateView`, `AttachChild`, every property). The
//! mounters already hold that tree from the previous build, keyed by the same `NodeId`s when the
//! builder creates nodes in the same order. [`reconcile`] keeps every view whose id and kind
//! survive, re-parents only what moved, re-sends only properties whose values changed, and
//! destroys what disappeared, so a reload never flashes the screen. Native state that lives in a
//! reused view (scroll offsets, text selection, focus) is untouched.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::id::NodeId;
use crate::mutation::{MutationOp, WidgetKind};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum PropKey {
    Frame,
    ContentSize,
    Text,
    TextStyle,
    Background,
    Visibility,
    Event(String),
    Image,
    Accessibility,
    ListTemplate,
    ListItem(usize),
    Placeholder,
    PlaceholderText,
    TextInsets,
    Surface,
    Control,
    A11yState,
    A11yTree,
    ReturnKey,
    Refreshing,
    Transform,
    Progress,
    ScrollAxis,
    WebView,
    PlatformView,
}

#[derive(Clone, Debug)]
struct MirrorNode {
    kind: WidgetKind,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    props: BTreeMap<PropKey, MutationOp>,
    seq: u64,
}

/// What the native mounter currently shows, rebuilt from the ops applied to it.
#[derive(Clone, Debug, Default)]
pub struct ViewMirror {
    nodes: HashMap<NodeId, MirrorNode>,
    routes: Vec<MutationOp>,
    sheet: Option<MutationOp>,
    overlays: BTreeMap<NodeId, MutationOp>,
    fonts: BTreeMap<String, MutationOp>,
    seq: u64,
}

/// Counts from one [`reconcile`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReconcileStats {
    /// Views kept (same id and kind).
    pub reused: u32,
    /// Views created.
    pub created: u32,
    /// Views destroyed.
    pub destroyed: u32,
    /// Property ops re-sent to reused views.
    pub patched: u32,
    /// Scroll containers that had to be recreated, as `(old, new)`, matched by their position in
    /// the tree, so the host can carry the scroll offset across.
    pub scroll_moves: Vec<(NodeId, NodeId)>,
}

fn prop_key(op: &MutationOp) -> Option<(NodeId, PropKey)> {
    Some(match op {
        MutationOp::SetFrame { id, .. } => (*id, PropKey::Frame),
        MutationOp::SetContentSize { id, .. } => (*id, PropKey::ContentSize),
        MutationOp::SetText { id, .. } => (*id, PropKey::Text),
        MutationOp::SetTextStyle { id, .. } => (*id, PropKey::TextStyle),
        MutationOp::SetBackground { id, .. } => (*id, PropKey::Background),
        MutationOp::SetVisibility { id, .. } => (*id, PropKey::Visibility),
        MutationOp::BindEvent { id, event, .. } => (*id, PropKey::Event(format!("{event:?}"))),
        MutationOp::SetImage { id, .. } => (*id, PropKey::Image),
        MutationOp::SetAccessibility { id, .. } => (*id, PropKey::Accessibility),
        MutationOp::BindListTemplate { id, .. } => (*id, PropKey::ListTemplate),
        MutationOp::UpdateListItem { id, slot_index, .. } => (*id, PropKey::ListItem(*slot_index)),
        MutationOp::SetImagePlaceholder { id, .. } => (*id, PropKey::Placeholder),
        MutationOp::SetPlaceholder { id, .. } => (*id, PropKey::PlaceholderText),
        MutationOp::SetTextInsets { id, .. } => (*id, PropKey::TextInsets),
        MutationOp::SetSurface { id, .. } => (*id, PropKey::Surface),
        MutationOp::SetControl { id, .. } => (*id, PropKey::Control),
        MutationOp::SetA11yState { id, .. } => (*id, PropKey::A11yState),
        MutationOp::SetA11yTree { id, .. } => (*id, PropKey::A11yTree),
        MutationOp::SetReturnKeyType { id, .. } => (*id, PropKey::ReturnKey),
        MutationOp::SetRefreshing { id, .. } => (*id, PropKey::Refreshing),
        MutationOp::SetTransform { id, .. } => (*id, PropKey::Transform),
        MutationOp::SetProgress { id, .. } => (*id, PropKey::Progress),
        MutationOp::SetScrollAxis { id, .. } => (*id, PropKey::ScrollAxis),
        MutationOp::LoadWebView { id, .. } => (*id, PropKey::WebView),
        MutationOp::BindPlatformView { id, .. } | MutationOp::UpdatePlatformView { id, .. } => (*id, PropKey::PlatformView),
        _ => return None,
    })
}

/// The op as a hot reload re-sends it: no animated transition.
fn still(op: &MutationOp) -> MutationOp {
    let mut op = op.clone();
    match &mut op {
        MutationOp::SetFrame { transition, .. } | MutationOp::SetVisibility { transition, .. } => *transition = None,
        _ => {}
    }
    op
}

/// The op that puts property `key` of `id` back to the value a fresh build leaves implicit.
/// Builds omit default properties, so a kept view whose old value is no longer sent must be
/// reset explicitly (a page hidden under the old state, shown by a restart).
fn reset(id: NodeId, key: &PropKey) -> Option<MutationOp> {
    use crate::node::{BackgroundStyle, Transform, VisibilityStyle};
    Some(match key {
        PropKey::Visibility => {
            let v = VisibilityStyle::default();
            MutationOp::SetVisibility { id, hidden: v.hidden, opacity: v.opacity, transition: None }
        }
        PropKey::Transform => {
            let t = Transform::IDENTITY;
            MutationOp::SetTransform {
                id,
                translate_x: t.translate_x,
                translate_y: t.translate_y,
                scale_x: t.scale_x,
                scale_y: t.scale_y,
                rotation_rad: t.rotation_rad,
                opacity: t.opacity,
            }
        }
        PropKey::Background => {
            let b = BackgroundStyle::default();
            MutationOp::SetBackground { id, color_rgba: b.color_rgba, corner_radius: b.corner_radius, border_width: b.border_width, border_rgba: b.border_rgba }
        }
        PropKey::Surface => MutationOp::SetSurface { id, surface: Box::default() },
        PropKey::A11yState => MutationOp::SetA11yState { id, state: crate::control::A11yState::default() },
        PropKey::A11yTree => MutationOp::SetA11yTree { id, tree: crate::control::A11yTree::Auto },
        PropKey::Text => MutationOp::SetText { id, text: String::new() },
        PropKey::Refreshing => MutationOp::SetRefreshing { id, refreshing: false },
        PropKey::ScrollAxis => MutationOp::SetScrollAxis { id, axis: crate::node::ScrollAxis::Vertical },
        _ => return None,
    })
}

fn route_key(op: &MutationOp) -> Option<(&str, Option<&str>)> {
    match op {
        MutationOp::PushRoute { route_id, title, .. } => Some((route_id, title.as_deref())),
        _ => None,
    }
}

impl ViewMirror {
    /// An empty mirror (nothing mounted).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one frame's ops, as the mounter applies them.
    pub fn apply(&mut self, ops: &[MutationOp]) {
        for op in ops {
            self.apply_one(op);
        }
    }

    /// Number of mirrored views.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether nothing is mounted.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The text last sent to `id`.
    #[must_use]
    pub fn text(&self, id: NodeId) -> Option<&str> {
        match self.nodes.get(&id)?.props.get(&PropKey::Text)? {
            MutationOp::SetText { text, .. } => Some(text),
            _ => None,
        }
    }

    /// Every mirrored text, in creation order (tests, `DevTools`).
    #[must_use]
    pub fn texts(&self) -> Vec<String> {
        let mut nodes: Vec<(&NodeId, &MirrorNode)> = self.nodes.iter().collect();
        nodes.sort_by_key(|(_, n)| n.seq);
        nodes.into_iter().filter_map(|(id, _)| self.text(*id).map(str::to_string)).collect()
    }

    /// Route ids on the native navigation stack, bottom first.
    #[must_use]
    pub fn route_stack(&self) -> Vec<String> {
        self.routes.iter().filter_map(route_key).map(|(id, _)| id.to_string()).collect()
    }

    /// Every mirrored view id (tests).
    #[must_use]
    pub fn ids(&self) -> HashSet<NodeId> {
        self.nodes.keys().copied().collect()
    }

    /// The `(kind, child index)` path from the root to `id`, matching recreated scroll containers.
    fn path(&self, id: NodeId) -> Vec<(WidgetKind, usize)> {
        let mut path = Vec::new();
        let mut cur = Some(id);
        while let Some(node_id) = cur {
            let Some(node) = self.nodes.get(&node_id) else { break };
            let index = node.parent.and_then(|p| self.nodes.get(&p)).and_then(|p| p.children.iter().position(|&c| c == node_id)).unwrap_or(0);
            path.push((node.kind, index));
            cur = node.parent;
        }
        path.reverse();
        path
    }

    fn detach(&mut self, child: NodeId) {
        let parent = self.nodes.get_mut(&child).and_then(|c| c.parent.take());
        if let Some(parent) = parent.and_then(|p| self.nodes.get_mut(&p)) {
            parent.children.retain(|&c| c != child);
        }
    }

    fn apply_one(&mut self, op: &MutationOp) {
        if let Some((id, key)) = prop_key(op) {
            if let Some(node) = self.nodes.get_mut(&id) {
                node.props.insert(key, op.clone());
            }
            return;
        }
        match op {
            MutationOp::CreateView { id, kind } => {
                self.seq += 1;
                self.detach(*id);
                self.nodes.insert(*id, MirrorNode { kind: *kind, parent: None, children: Vec::new(), props: BTreeMap::new(), seq: self.seq });
            }
            // An exiting view has left the tree: nothing may be reconciled onto it.
            MutationOp::DestroyView { id } | MutationOp::RetainGhost { id, .. } => {
                self.detach(*id);
                if let Some(node) = self.nodes.remove(id) {
                    for child in node.children {
                        if let Some(c) = self.nodes.get_mut(&child) {
                            c.parent = None;
                        }
                    }
                }
                self.overlays.remove(id);
            }
            MutationOp::AttachChild { parent, child, index } => {
                if !self.nodes.contains_key(parent) || !self.nodes.contains_key(child) {
                    return;
                }
                self.detach(*child);
                if let Some(p) = self.nodes.get_mut(parent) {
                    let at = (*index).min(p.children.len());
                    p.children.insert(at, *child);
                }
                if let Some(c) = self.nodes.get_mut(child) {
                    c.parent = Some(*parent);
                }
            }
            MutationOp::DetachChild { child, .. } => self.detach(*child),
            MutationOp::PushRoute { .. } => self.routes.push(op.clone()),
            MutationOp::PopRoute { .. } => {
                self.routes.pop();
            }
            MutationOp::PresentSheet { .. } => self.sheet = Some(op.clone()),
            MutationOp::DismissSheet { .. } => self.sheet = None,
            MutationOp::PresentOverlay { id, .. } => {
                self.overlays.insert(*id, op.clone());
            }
            MutationOp::DismissOverlay { id } => {
                self.overlays.remove(id);
            }
            MutationOp::RegisterFont { family, weight, .. } => {
                self.fonts.insert(format!("{family}/{weight:?}"), op.clone());
            }
            _ => {}
        }
    }

    fn ordered(&self) -> Vec<NodeId> {
        let mut ids: Vec<(u64, NodeId)> = self.nodes.iter().map(|(id, n)| (n.seq, *id)).collect();
        ids.sort_unstable_by_key(|(seq, _)| *seq);
        ids.into_iter().map(|(_, id)| id).collect()
    }

    fn depth(&self, id: NodeId) -> usize {
        let mut depth = 0;
        let mut cur = self.nodes.get(&id).and_then(|n| n.parent);
        while let Some(p) = cur {
            depth += 1;
            cur = self.nodes.get(&p).and_then(|n| n.parent);
        }
        depth
    }
}

/// Diffs `new_ops` (a complete first frame from a fresh build) against `old` (what is mounted)
/// and returns the ops that turn the mounted views into the new tree without recreating the
/// views that survive, the mirror of the result, and counts.
#[must_use]
pub fn reconcile(old: &ViewMirror, new_ops: &[MutationOp]) -> (Vec<MutationOp>, ViewMirror, ReconcileStats) {
    let mut new = ViewMirror::new();
    new.apply(new_ops);
    let mut stats = ReconcileStats::default();
    let mut ops = Vec::new();
    let reused = |id: &NodeId| old.nodes.get(id).zip(new.nodes.get(id)).is_some_and(|(o, n)| o.kind == n.kind);
    let order = new.ordered();

    // 1. Views whose kind changed lose their old view first (same id, so it must go before the
    //    create).
    for id in &order {
        if let (Some(o), Some(n)) = (old.nodes.get(id), new.nodes.get(id))
            && o.kind != n.kind
        {
            if let Some(parent) = o.parent {
                ops.push(MutationOp::DetachChild { parent, child: *id });
            }
            ops.push(MutationOp::DestroyView { id: *id });
            stats.destroyed += 1;
        }
    }
    // 2. Create what is new.
    let created: Vec<NodeId> = order.iter().copied().filter(|id| !reused(id)).collect();
    for id in &created {
        ops.push(MutationOp::CreateView { id: *id, kind: new.nodes[id].kind });
        stats.created += 1;
    }
    // 3. Structure: a reused parent whose child list changed detaches its old children and
    //    attaches the new list in order (moved views are reused, not recreated).
    for id in &order {
        let n = &new.nodes[id];
        let same = reused(id) && old.nodes.get(id).is_some_and(|o| o.children == n.children);
        if same {
            continue;
        }
        if reused(id) {
            for child in &old.nodes[id].children {
                ops.push(MutationOp::DetachChild { parent: *id, child: *child });
            }
        }
        for (index, child) in n.children.iter().enumerate() {
            ops.push(MutationOp::AttachChild { parent: *id, child: *child, index });
        }
    }
    // 4. Properties: everything for new views, only changed values for reused ones.
    for id in &order {
        let n = &new.nodes[id];
        let old_props = reused(id).then(|| &old.nodes[id].props);
        if old_props.is_some() {
            stats.reused += 1;
        }
        for (key, op) in &n.props {
            let op = still(op);
            let unchanged = old_props.and_then(|p| p.get(key)).is_some_and(|o| still(o) == op);
            if !unchanged {
                if old_props.is_some() {
                    stats.patched += 1;
                }
                ops.push(op);
            }
        }
        for key in old_props.into_iter().flat_map(|p| p.keys()).filter(|k| !n.props.contains_key(*k)) {
            if let Some(op) = reset(*id, key) {
                stats.patched += 1;
                ops.push(op);
            }
        }
    }
    // 5. Navigation, sheets, overlays and fonts.
    let common = old.routes.iter().zip(&new.routes).take_while(|(a, b)| route_key(a) == route_key(b)).count();
    for _ in common..old.routes.len() {
        ops.push(MutationOp::PopRoute { animated: false });
    }
    for op in &new.routes[common..] {
        if let MutationOp::PushRoute { route_id, title, .. } = op {
            ops.push(MutationOp::PushRoute { route_id: route_id.clone(), title: title.clone(), animated: false });
        }
    }
    let sheet_id = |s: &Option<MutationOp>| match s {
        Some(MutationOp::PresentSheet { sheet_id, detents, .. }) => Some((sheet_id.clone(), format!("{detents:?}"))),
        _ => None,
    };
    if sheet_id(&old.sheet) != sheet_id(&new.sheet) {
        if old.sheet.is_some() {
            ops.push(MutationOp::DismissSheet { animated: false });
        }
        if let Some(MutationOp::PresentSheet { sheet_id, detents, .. }) = &new.sheet {
            ops.push(MutationOp::PresentSheet { sheet_id: sheet_id.clone(), detents: detents.clone(), animated: false });
        }
    }
    for (id, op) in &new.overlays {
        if !(reused(id) && old.overlays.get(id) == Some(op)) {
            ops.push(op.clone());
        }
    }
    for id in old.overlays.keys() {
        if reused(id) && !new.overlays.contains_key(id) {
            ops.push(MutationOp::DismissOverlay { id: *id });
        }
    }
    for (key, op) in &new.fonts {
        if !old.fonts.contains_key(key) {
            ops.push(op.clone());
        }
    }
    // 6. Destroy what disappeared, deepest first, after its surviving children moved out.
    let mut gone: Vec<NodeId> = old.nodes.keys().copied().filter(|id| !new.nodes.contains_key(id)).collect();
    gone.sort_by_key(|id| std::cmp::Reverse(old.depth(*id)));
    for id in &gone {
        if old.overlays.contains_key(id) {
            ops.push(MutationOp::DismissOverlay { id: *id });
        }
        ops.push(MutationOp::DestroyView { id: *id });
        stats.destroyed += 1;
    }
    // Scroll containers that were recreated keep their offset when they sit at the same place.
    let is_scroll = |k: WidgetKind| matches!(k, WidgetKind::ScrollView | WidgetKind::LazyList);
    let old_scrolls: HashMap<Vec<(WidgetKind, usize)>, NodeId> = old
        .nodes
        .iter()
        .filter(|(id, n)| is_scroll(n.kind) && !reused(id))
        .map(|(id, _)| (old.path(*id), *id))
        .collect();
    for id in &created {
        if is_scroll(new.nodes[id].kind)
            && let Some(old_id) = old_scrolls.get(&new.path(*id))
        {
            stats.scroll_moves.push((*old_id, *id));
        }
    }
    (ops, new, stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Runtime;

    fn mount(build: impl FnOnce(&mut Runtime)) -> Vec<MutationOp> {
        let mut rt = Runtime::new();
        build(&mut rt);
        rt.flush_mutations()
    }

    fn screen(label: &str, extra: bool) -> impl FnOnce(&mut Runtime) + '_ {
        move |rt: &mut Runtime| {
            rt.build(|cx| {
                cx.screen(|cx| {
                    cx.text("Title");
                    cx.button(label).on_tap(|| {});
                    if extra {
                        cx.text("New row");
                    }
                });
            });
        }
    }

    #[test]
    fn identical_rebuild_emits_nothing() {
        let mut mirror = ViewMirror::new();
        mirror.apply(&mount(screen("Go", false)));
        let (ops, next, stats) = reconcile(&mirror, &mount(screen("Go", false)));
        assert!(ops.is_empty(), "{ops:?}");
        assert_eq!(stats.created, 0);
        assert_eq!(next.len(), mirror.len());
    }

    #[test]
    fn changed_text_patches_only_that_view() {
        let mut mirror = ViewMirror::new();
        mirror.apply(&mount(screen("Go", false)));
        let (ops, next, stats) = reconcile(&mirror, &mount(screen("Continue", false)));
        assert_eq!(stats.created, 0);
        assert_eq!(stats.destroyed, 0);
        assert!(ops.iter().all(|op| !matches!(op, MutationOp::CreateView { .. } | MutationOp::DestroyView { .. })));
        assert!(ops.iter().any(|op| matches!(op, MutationOp::SetText { text, .. } if text == "Continue")), "{ops:?}");
        assert!(next.texts().contains(&"Continue".to_string()));
    }

    #[test]
    fn added_and_removed_views_are_created_and_destroyed() {
        let mut mirror = ViewMirror::new();
        mirror.apply(&mount(screen("Go", false)));
        let (ops, grown, stats) = reconcile(&mirror, &mount(screen("Go", true)));
        assert_eq!(stats.created, 1, "{ops:?}");
        assert!(stats.reused >= 3);
        let mut applied = mirror.clone();
        applied.apply(&ops);
        assert_eq!(applied.texts(), grown.texts());

        let (ops, shrunk, stats) = reconcile(&grown, &mount(screen("Go", false)));
        assert_eq!(stats.destroyed, 1, "{ops:?}");
        let mut applied = grown.clone();
        applied.apply(&ops);
        assert_eq!(applied.texts(), shrunk.texts());
        assert_eq!(applied.ids(), shrunk.ids());
    }

    #[test]
    fn properties_a_fresh_build_leaves_implicit_are_reset() {
        let build = |hidden: bool, offset: bool| {
            mount(move |rt: &mut Runtime| {
                rt.build(|cx| {
                    cx.screen(|cx| {
                        let _ = cx.vstack(|cx| {
                            cx.text("Feed");
                        })
                        .hidden(hidden);
                        if offset {
                            cx.text("x").transform(crate::Transform { translate_x: 375.0, ..crate::Transform::IDENTITY });
                        } else {
                            cx.text("x");
                        }
                    });
                });
            })
        };
        let mut mirror = ViewMirror::new();
        mirror.apply(&build(true, true));
        let (ops, _, stats) = reconcile(&mirror, &build(false, false));
        assert_eq!(stats.created, 0);
        assert!(ops.iter().any(|op| matches!(op, MutationOp::SetVisibility { hidden: false, .. })), "{ops:?}");
        assert!(ops.iter().any(|op| matches!(op, MutationOp::SetTransform { translate_x, .. } if *translate_x == 0.0)), "{ops:?}");
    }

    #[test]
    fn route_stacks_are_diffed_without_animation() {
        let push = |id: &str| MutationOp::PushRoute { route_id: id.into(), title: None, animated: true };
        let mut mirror = ViewMirror::new();
        mirror.apply(&[push("home"), push("cart"), push("item")]);
        let (ops, next, _) = reconcile(&mirror, &[push("home"), push("settings")]);
        assert_eq!(ops, vec![
            MutationOp::PopRoute { animated: false },
            MutationOp::PopRoute { animated: false },
            MutationOp::PushRoute { route_id: "settings".into(), title: None, animated: false },
        ]);
        assert_eq!(next.route_stack(), ["home", "settings"]);
    }
}
