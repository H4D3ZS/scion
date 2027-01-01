//! Writing down what the user left, and putting it back ([`crate::restore`]).

use std::collections::BTreeMap;
use std::rc::Rc;

use super::{PersistedStore, Runtime, UiContext};
use crate::id::NodeId;
use crate::lifecycle::StateSnapshot;
use crate::restore::{self, LeftOut, Restore, SavedScope, ScrollBacks};
use crate::scope::Scope;
use crate::signal::{Signal, say};
use crate::store::{Bloc, Store, replace_state_on_registry, with_state_on_registry};

impl Runtime {
    /// Has the state of `store` survive the end of the process: it is in [`Self::snapshot_state`] under `key`, and
    /// one that was saved is there as soon as this returns. `decode` answers `None` for a text it cannot read, such
    /// as one of an older version of the app; the store keeps what it has then.
    ///
    /// A store of a [`UiContext::keyed`] child, such as a routed screen, is in the snapshot for as
    /// long as the child is there.
    ///
    /// This is for where the user was, not for what they would miss: the system drops it when the user closes the
    /// app. Keep a document in a file, and tokens and passwords in `SecureStorage`.
    pub fn persist_store<B: Bloc>(
        &self,
        key: impl Into<String>,
        store: Store<B>,
        encode: impl Fn(&B::State) -> String + 'static,
        decode: impl Fn(&str) -> Option<B::State> + 'static,
    ) {
        let key = key.into();
        let save_registry = Rc::clone(&self.stores);
        let load_registry = Rc::clone(&self.stores);
        let entry = PersistedStore {
            key,
            store: store.id(),
            encode: Box::new(move || {
                with_state_on_registry::<B, _>(&save_registry, store.id(), &encode)
            }),
            restore: Box::new(move |raw| {
                decode(raw).is_some_and(|state| {
                    replace_state_on_registry::<B>(&load_registry, store.id(), state)
                })
            }),
        };
        let saved = self.saved_stores.borrow_mut().remove(&entry.key);
        if let Some(saved) = saved {
            self.enter(|| (entry.restore)(&saved));
        }
        let mut persisted = self.persisted_stores.borrow_mut();
        persisted.retain(|other| other.key != entry.key);
        persisted.push(entry);
    }

    /// `key`, or with a number behind it when a store has it already.
    #[doc(hidden)]
    #[must_use]
    pub fn free_key(&self, key: &str) -> String {
        let persisted = self.persisted_stores.borrow();
        let is_free = |key: &String| !persisted.iter().any(|entry| entry.key == *key);
        let numbered = (2_u32..).map(|n| format!("{key}#{n}"));
        std::iter::once(key.to_owned()).chain(numbered).find(is_free).unwrap_or_default()
    }

    /// Everything that brings the app back to where it is: the [`Self::persist_store`] stores, the router's stacks
    /// among them, and what the user put into the controls of each screen. `scrolled` says how far a scroller is
    /// scrolled, in points; a test has none and answers `None`.
    ///
    /// The platform host saves it each time the app leaves the screen. No secret is in it, and nothing encrypts it. It
    /// is 200 KiB at most: of what is more, the largest stores and screens are left out, one by one. A debug build
    /// says which, and the next process can ask [`Self::left_out`].
    #[must_use]
    pub fn snapshot_state(&self, scrolled: impl Fn(NodeId) -> Option<(f32, f32)>) -> StateSnapshot {
        let mut snapshot = StateSnapshot::new();
        // Somebody signed out, and the app has not started over yet.
        if self.signals.borrow().is_forgotten {
            return snapshot;
        }
        // What no store has asked for yet is as good as it was.
        let mut stores = self.saved_stores.borrow().clone();
        for entry in &*self.persisted_stores.borrow() {
            stores.insert(entry.key.clone(), (entry.encode)());
        }
        let root = self.signals.borrow().root_scope();
        let (mut screens, is_whole) = self.enter(|| self.save_scope(&root, &scrolled));
        // Without a router the app is one screen.
        if !is_whole && !screens.has_screens() {
            screens = SavedScope::afresh(false);
        }
        screens.tidy(!screens.has_screens());
        if screens.has_screens() {
            // What is around the screens is no form: nothing has to be compared there.
            screens.values.retain(|_, value| value.text.is_some());
            screens.lists.clear();
        }
        let mut lost = root.lost_screens();
        let left_out = restore::fit(&mut stores, &mut screens, &mut lost);
        for (key, text) in stores {
            snapshot.insert(key, text);
        }
        if !screens.is_empty() {
            snapshot.insert(restore::SCREENS, screens.save());
            snapshot.insert(restore::BUILD, restore::this_build());
        }
        if !lost.is_empty() {
            snapshot.insert(restore::LOST, lost.into_iter().collect::<Vec<u64>>().save());
        }
        if !left_out.is_empty() {
            #[cfg(debug_assertions)]
            eprintln!("[scion] too much to keep while the app does not run, so this does not come back: {left_out:?}");
            snapshot.insert(restore::LEFT_OUT, left_out.save());
        }
        snapshot
    }

    /// What the last process could not keep because it was too much. Empty when everything was kept. It is known before
    /// the app is built, and stays the same until the process ends. A screen that is among it says so itself, with
    /// [`UiContext::started_afresh`], so an app that asks there has to look for stores here only.
    #[must_use]
    pub fn left_out(&self) -> &[LeftOut] {
        &self.left_out
    }

    /// Whether something was left on this app that did not come back: see [`UiContext::started_afresh`], which asks for
    /// one screen. This is for what is outside of the screens, once it is built.
    #[must_use]
    pub fn started_afresh(&self) -> bool {
        self.signals.borrow().root_scope().started_afresh()
    }

    /// Gives the app back what [`Self::snapshot_state`] wrote down. The platform host calls it before the app is
    /// built, and each store and screen finds its own when it is made. A store that is there already has it at once.
    ///
    /// Called in the app's builder it does nothing when the tree is built over the state of another
    /// ([`Self::successor`]), which is newer than any snapshot.
    pub fn restore_state(&mut self, snapshot: &StateSnapshot) {
        if self.is_restyling() {
            return;
        }
        let mut saved: BTreeMap<String, String> =
            snapshot.entries().map(|(key, value)| (key.to_owned(), value.to_owned())).collect();
        let (screens, build) = (saved.remove(restore::SCREENS), saved.remove(restore::BUILD));
        // For the host, which has compared it.
        saved.remove(restore::PERSON);
        self.left_out = saved.remove(restore::LEFT_OUT).and_then(|names| Restore::restore(&names)).unwrap_or_default();
        let lost = saved.remove(restore::LOST).and_then(|lost| <Vec<u64>>::restore(&lost)).unwrap_or_default();
        self.signals.borrow().root_scope().lose(lost.into_iter().collect());
        for entry in &*self.persisted_stores.borrow() {
            if let Some(raw) = saved.remove(&entry.key) {
                self.enter(|| (entry.restore)(&raw));
            }
        }
        self.saved_stores.replace(saved);
        let is_this_build = build.is_some_and(|build| !build.is_empty() && build == restore::this_build());
        let Some(screens) = screens.and_then(|screens| SavedScope::restore(&screens)) else { return };
        let root = self.signals.borrow().root_scope();
        if is_this_build {
            root.expect(screens);
        } else {
            // Its lines are others. What was typed is gone, and each screen that held something says so.
            root.expect_nothing(&screens);
        }
    }

    /// Where the scrollers of screens that came back were. The layout asks once they have their content.
    #[doc(hidden)]
    pub fn take_scroll_backs(&mut self) -> ScrollBacks {
        let mut scrolls = std::mem::take(&mut self.scroll_backs);
        // One of a screen that was built once more is gone.
        scrolls.retain(|(id, _, _)| self.nodes.contains_key(*id));
        scrolls
    }

    /// What there is to keep of `scope`, and whether that is all of it. A screen that is not whole is kept as one that
    /// starts afresh.
    fn save_scope(&self, scope: &Scope, scrolled: &impl Fn(NodeId) -> Option<(f32, f32)>) -> (SavedScope, bool) {
        // What nobody has asked for yet is as good as it was.
        let mut saved = scope.still_saved();
        saved.is_screen = scope.is_screen();
        if !saved.children.values().any(SavedScope::is_touched) {
            saved.lists.clear();
        }
        let mut is_whole = true;
        for (list, key_type, child) in scope.all_children() {
            let Some(name) = child.name() else {
                if self.signals.borrow().is_touched(&child) {
                    say(&format!("something was typed under a key of type {key_type}, which has no text, so its screen does not come back. Key it by a number or a text"));
                    is_whole = false;
                }
                continue;
            };
            let place = (list.place, name);
            saved.children.remove(&place);
            saved.is_around |= child.is_screen();
            if !child.is_written() {
                continue;
            }
            let (mut kept, all) = self.save_scope(&child, scrolled);
            if child.is_screen() {
                if !all {
                    kept = SavedScope::afresh(true);
                }
                kept.tidy(true);
            }
            saved.is_around |= kept.is_around;
            is_whole &= all || child.is_screen();
            if kept.is_touched() {
                saved.lists.insert(list.line, scope.list_count(list.line));
            }
            if !kept.is_empty() {
                saved.children.insert(place, kept);
            }
        }
        let store = self.signals.borrow();
        for id in scope.hook_signals() {
            let Some((line, place, value)) = store.saved_value(id) else { continue };
            if scope.is_repeated(line) && value.text.is_some() {
                if value.is_touched() {
                    if let Some(at) = store.made_at(id) {
                        say(&format!("{at} makes a signal for each of several rows, so none comes back. Build the rows with cx.keyed"));
                    }
                    is_whole = false;
                }
            } else {
                saved.values.insert(place, value);
            }
        }
        for (number, id) in (0..).zip(scope.scrollers()) {
            if let Some(at) = scrolled(id).filter(|(x, y)| *x > 0.0 || *y > 0.0) {
                saved.scrolls.insert(number, at);
            }
        }
        (saved, is_whole)
    }

    /// A signal whose field takes a secret is one from then on, and stays it: after the field is closed, in a tab that
    /// waits, and in a tree that is built again.
    pub(super) fn note_secret(&self, id: NodeId) {
        if let Some(binding) = self.text_bindings.get(&id)
            && self.nodes.get(id).is_some_and(|node| node.is_secret)
        {
            self.signals.borrow_mut().hide(binding.id());
            #[cfg(any(debug_assertions, feature = "devtools"))]
            crate::devtools::frame::note_secret(id);
        }
    }

    /// Binds the text field `id`. In a box that is marked private it is a secret from the start.
    pub(super) fn bind_text(&mut self, id: NodeId, binding: Signal<String>) {
        self.text_bindings.insert(id, binding);
        let parent = self.nodes.get(id).and_then(|node| node.parent);
        if self.is_in_private(parent)
            && let Some(node) = self.nodes.get_mut(id)
        {
            node.is_secret = true;
            self.note_secret(id);
        }
    }

    /// Whether what is built under `parent` is in a box that is marked private.
    pub(super) fn is_in_private(&self, parent: Option<NodeId>) -> bool {
        let mut at = parent;
        while let Some(node) = at.and_then(|id| self.nodes.get(id)) {
            if node.is_private {
                return true;
            }
            at = node.parent;
        }
        false
    }

    /// The first flush of a tree: what its hooks were given is certain now, or the whole app starts afresh.
    pub(super) fn settle_root(&mut self) {
        if !self.signals.borrow().is_building_all() {
            return;
        }
        let root = self.signals.borrow().root_scope();
        let mut signals = self.signals.borrow_mut();
        signals.settle(&root);
        let is_refused = root.take_was_refused();
        if is_refused {
            signals.take_all_back();
        }
        signals.set_building(false);
        let over = signals.settled(None);
        drop(signals);
        drop(over);
        if std::mem::take(&mut self.takes_over) {
            self.dispose_leftovers(&root);
        }
        // What waits for a tab that is not open yet is nobody's either.
        for child in if is_refused { root.take_waiting() } else { Vec::new() } {
            self.end_scope(&child);
        }
    }
}

impl UiContext<'_> {
    /// [`Runtime::persist_store`] from inside a build.
    pub fn persist_store<B: Bloc>(
        &self,
        key: impl Into<String>,
        store: Store<B>,
        encode: impl Fn(&B::State) -> String + 'static,
        decode: impl Fn(&str) -> Option<B::State> + 'static,
    ) {
        self.runtime.persist_store(key, store, encode, decode);
    }

    /// [`Runtime::free_key`] from inside a build.
    #[doc(hidden)]
    #[must_use]
    pub fn free_key(&self, key: &str) -> String {
        self.runtime.free_key(key)
    }
}
