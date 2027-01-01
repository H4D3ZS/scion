//! Children that follow a list while the app runs ([`UiContext::keyed`]).

use std::any::Any;
use std::collections::HashMap;

use super::{NodeBuilder, Runtime, UiContext};
use crate::id::NodeId;
use crate::mutation::{MutationOp, WidgetKind};
use crate::node::ContainerKind;
use crate::scope::{ListPlace, Scope, line_of};
use crate::signal::{SignalStoreExt, enter_scope};

/// The children of one keyed container, whatever its keys are.
pub(super) trait KeyedChildren {
    /// Reads the keys, tracked for `container`, and brings its children in line with them.
    fn sync(&mut self, rt: &mut Runtime, container: NodeId);

    /// What the children own, for a container that is removed with them.
    fn scopes(&self) -> Vec<Scope>;
}

struct Keyed<K, F, B> {
    keys: F,
    build: B,
    live: Vec<Child<K>>,
    /// The scope around the container, and which of its keyed containers this one is.
    place: (Scope, ListPlace),
}

/// The keys a list wants, each once, and where each of them goes. Ten thousand rows are found by their text; keys without
/// one are compared with each other.
struct Wanted<K> {
    keys: Vec<K>,
    by_text: HashMap<String, usize>,
}

impl<K: PartialEq + 'static> Wanted<K> {
    fn new(all: Vec<K>) -> Self {
        let mut wanted = Self { keys: Vec::with_capacity(all.len()), by_text: HashMap::new() };
        for key in all {
            if wanted.place(&key).is_none() {
                if let Some(text) = crate::restore::key_text(&key) {
                    wanted.by_text.insert(text, wanted.keys.len());
                }
                wanted.keys.push(key);
            }
        }
        wanted
    }

    fn place(&self, key: &K) -> Option<usize> {
        match crate::restore::key_text(key) {
            Some(text) => self.by_text.get(&text).copied(),
            None => self.keys.iter().position(|other| other == key),
        }
    }
}

struct Child<K> {
    key: K,
    /// The node the builder returned and the hidden nodes of the hooks it called.
    nodes: Vec<NodeId>,
    scope: Scope,
}

impl<K, F, B> KeyedChildren for Keyed<K, F, B>
where
    K: Clone + PartialEq + 'static,
    F: Fn() -> Vec<K>,
    B: for<'b> Fn(&'b mut UiContext<'_>, &K) -> NodeBuilder<'b>,
{
    fn sync(&mut self, rt: &mut Runtime, container: NodeId) {
        let keys = {
            let _tracking = rt.signals.push_tracking(container);
            (self.keys)()
        };
        let wanted = Wanted::new(keys);
        if wanted.keys.iter().eq(self.live.iter().map(|child| &child.key)) {
            return;
        }

        let (mut live, gone): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.live).into_iter().partition(|child| wanted.place(&child.key).is_some());
        let ended = gone.len();
        for child in gone {
            for id in child.nodes {
                rt.remove_node(id);
            }
            rt.end_scope(&child.scope);
        }
        self.place.0.children_ended(ended);

        live.sort_by_cached_key(|child| wanted.place(&child.key));
        rt.reorder_children(container, live.iter().flat_map(|child| child.nodes.iter().copied()).collect());

        let mut kept = live.into_iter().peekable();
        for key in &wanted.keys {
            let child = match kept.next_if(|child| child.key == *key) {
                Some(child) => child,
                None => self.build_child(rt, container, key),
            };
            self.live.push(child);
        }
        if let Some(node) = rt.nodes.get_mut(container) {
            node.children = self.live.iter().flat_map(|child| child.nodes.iter().copied()).collect();
        }
        rt.layout_dirty = true;
    }

    fn scopes(&self) -> Vec<Scope> {
        self.live.iter().map(|child| child.scope.clone()).collect()
    }
}

impl<K, F, B> Keyed<K, F, B>
where
    K: Clone + PartialEq + 'static,
    B: for<'b> Fn(&'b mut UiContext<'_>, &K) -> NodeBuilder<'b>,
{
    fn build_child(&self, rt: &mut Runtime, container: NodeId, key: &K) -> Child<K> {
        let before = rt.nodes.get(container).map_or(0, |node| node.children.len());
        let (around, list) = &self.place;
        let kept = around.kept_child(*list, |k: &dyn Any| k.downcast_ref::<K>() == Some(key));
        let is_kept = kept.is_some();
        let mut scope = kept.unwrap_or_default();
        if is_kept {
            scope.begin_again();
        }
        let mut nodes = self.build_in(rt, container, key, &scope, !is_kept, before);
        rt.signals.borrow_mut().settle(&scope);
        // What was saved of it does not fit any more. Half of a form is worse than none.
        if scope.is_refused() {
            for id in nodes {
                rt.remove_node(id);
            }
            rt.end_scope(&scope);
            scope = Scope::default();
            scope.start_afresh();
            nodes = self.build_in(rt, container, key, &scope, true, before);
        }
        if is_kept {
            rt.dispose_leftovers(&scope);
        }
        // With the root it is certain once everything is built.
        if !rt.signals.borrow().is_building_all() {
            let over = rt.signals.borrow_mut().settled(Some(&scope));
            drop(over);
        }
        rt.children_added = true;
        Child { key: key.clone(), nodes, scope }
    }

    /// Runs the builder in `scope` and answers with the nodes it made.
    fn build_in(&self, rt: &mut Runtime, container: NodeId, key: &K, scope: &Scope, is_new: bool, before: usize) -> Vec<NodeId> {
        let (around, list) = &self.place;
        // A kept one was in the container of the tree before, whose id means something else in this one.
        scope.put_in(container, around, *list);
        if is_new && let Some(name) = crate::restore::key_text(key) {
            scope.set_name(name);
        }
        around.made_child(*list, key.clone(), scope.clone());
        scope.set_building(true);
        {
            let _scope = enter_scope(scope);
            (self.build)(&mut UiContext { runtime: rt, current_parent: Some(container) }, key);
        }
        scope.set_building(false);
        rt.nodes.get(container).map(|node| node.children[before..].to_vec()).unwrap_or_default()
    }
}

impl Runtime {
    /// Puts the children of `parent` in `order`, moving the native views that are out of place.
    fn reorder_children(&mut self, parent: NodeId, order: Vec<NodeId>) {
        let Some(node) = self.nodes.get_mut(parent) else { return };
        let mut placed = std::mem::replace(&mut node.children, order.clone());
        // The view of an overlay is not among those of its siblings.
        let mut overlays = 0;
        for (index, id) in order.into_iter().enumerate() {
            let is_overlay = self.is_overlay(id);
            overlays += usize::from(is_overlay);
            if placed.get(index) == Some(&id) {
                continue;
            }
            placed.retain(|other| *other != id);
            placed.insert(index.min(placed.len()), id);
            if self.mounted.contains_key(&id) && !is_overlay {
                self.pending_structural_ops.push(MutationOp::DetachChild { parent, child: id });
                self.pending_structural_ops.push(MutationOp::AttachChild { parent, child: id, index: index - overlays });
            }
        }
    }
}

impl UiContext<'_> {
    /// A container whose children follow a list while the app runs: one child per key, in the
    /// order `keys` returns them. `keys` runs again when a signal it reads changes. `build` runs
    /// once for a key that is new; a key that is gone takes its child with it, and everything the
    /// child created: signals, stores, tasks, timers, frame loops, what it gave to
    /// [`own`](Self::own), `on_lifecycle` and `on_launch` handlers. A repeated key counts once.
    ///
    /// Use it for a handful of children that come and go, such as open screens, chips or uploads.
    /// Rows of a long list belong in a `VirtualList`, which builds only what is on screen.
    ///
    /// ```
    /// use scion_core::{ContainerKind, Runtime};
    /// let mut rt = Runtime::new();
    /// let (open, stack) = rt.build(|cx| {
    ///     let open = cx.use_state(vec![1, 2]);
    ///     let stack = cx
    ///         .keyed(ContainerKind::VStack, move || open.get(), |cx, id: &u32| {
    ///             let taps = cx.use_state(0);
    ///             cx.button(format!("Upload {id}")).on_tap(move || taps.update(|n| *n += 1))
    ///         })
    ///         .gap(8.0)
    ///         .id();
    ///     (open, stack)
    /// });
    /// rt.flush_mutations();
    /// assert_eq!(rt.get_node(stack).unwrap().children.len(), 2);
    ///
    /// open.update(|open| open.retain(|id| *id != 1));
    /// rt.flush_mutations();
    /// assert_eq!(rt.get_node(stack).unwrap().children.len(), 1);
    /// assert_eq!(rt.signal_count(), 2, "the list and the counter of upload 2");
    /// ```
    #[track_caller]
    pub fn keyed<K: Clone + PartialEq + 'static>(
        &mut self,
        container: ContainerKind,
        keys: impl Fn() -> Vec<K> + 'static,
        build: impl for<'b> Fn(&'b mut UiContext<'_>, &K) -> NodeBuilder<'b> + 'static,
    ) -> NodeBuilder<'_> {
        let id = self.runtime.alloc_node(WidgetKind::View, self.current_parent);
        if let Some(node) = self.runtime.nodes.get_mut(id) {
            node.layout.container = container;
        }
        let around = self.runtime.signals.borrow().hook_scope();
        let list = around.made_list(line_of("list", std::panic::Location::caller()));
        self.runtime.keyed.insert(id, Box::new(Keyed { keys, build, live: Vec::new(), place: (around, list) }));
        self.runtime.re_evaluate_reactive_node(id);
        NodeBuilder { runtime: self.runtime, id }
    }

    /// A container holding one child, **built again whenever `key` changes**: what a part of a
    /// screen needs when it is computed from data rather than bound to it.
    ///
    /// `.reactive(..)` patches properties of one node, and [`Self::keyed`] follows a list. This is
    /// the one between them: a section whose whole shape comes out of the current data — rows,
    /// totals, headings, empty state — and has to be worked out again when that data changes. A
    /// plain `cx.vstack(..)` reads its data once, when the screen is built, and keeps showing it.
    ///
    /// `key` runs again when a signal it reads changes. When it gives a different value the child
    /// and everything it created are disposed and `build` runs again, so anything that must
    /// survive — a form's fields, a scroll position — belongs outside, not in here.
    ///
    /// ```
    /// use scion_core::{ContainerKind, Runtime};
    /// let mut rt = Runtime::new();
    /// let (items, list) = rt.build(|cx| {
    ///     let items = cx.use_state(vec!["one".to_string()]);
    ///     let list = cx
    ///         .dynamic(ContainerKind::VStack, move || items.with(Vec::len), move |cx, _| {
    ///             cx.vstack(move |cx| {
    ///                 items.with(|all| {
    ///                     for item in all {
    ///                         cx.text(item.clone());
    ///                     }
    ///                 });
    ///             })
    ///         })
    ///         .id();
    ///     (items, list)
    /// });
    /// rt.flush_mutations();
    /// let shown = |rt: &Runtime| rt.nodes().filter(|(_, n)| n.text.is_some()).count();
    /// assert_eq!(shown(&rt), 1);
    ///
    /// items.update(|all| all.push("two".to_string()));
    /// rt.flush_mutations();
    /// assert_eq!(shown(&rt), 2, "the section was worked out again");
    /// assert_eq!(rt.get_node(list).unwrap().children.len(), 1, "still one child, rebuilt");
    /// ```
    #[track_caller]
    pub fn dynamic<K: Clone + PartialEq + 'static>(
        &mut self,
        container: ContainerKind,
        key: impl Fn() -> K + 'static,
        build: impl for<'b> Fn(&'b mut UiContext<'_>, &K) -> NodeBuilder<'b> + 'static,
    ) -> NodeBuilder<'_> {
        self.keyed(container, move || vec![key()], build)
    }
}
