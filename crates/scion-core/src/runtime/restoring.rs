//! Writing down what the user left, and putting it back ([`crate::restore`]).

use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use super::{PersistedStore, Runtime, UiContext};
use crate::id::{NodeId, SignalId};
use crate::lifecycle::StateSnapshot;
use crate::restore::{self, Restore, SavedScope, ScrollBacks};
use crate::scope::Scope;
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

    /// Everything that brings the app back to where it is: the [`Self::persist_store`] stores, the router's stacks
    /// among them, and what the user put into the controls of each screen. `scrolled` says how far a scroller is
    /// scrolled, in points; a test has none and answers `None`.
    ///
    /// The platform host saves it each time the app leaves the screen. No secret is in it, and nothing encrypts it.
    #[must_use]
    pub fn snapshot_state(&self, scrolled: impl Fn(NodeId) -> Option<(f32, f32)>) -> StateSnapshot {
        let mut snapshot = StateSnapshot::new();
        // Somebody signed out, and the app has not started over yet.
        if self.signals.borrow().is_forgotten {
            return snapshot;
        }
        // What no screen or store has asked for yet is as good as it was.
        for (key, saved) in &*self.saved_stores.borrow() {
            snapshot.insert(key.clone(), saved.clone());
        }
        for entry in &*self.persisted_stores.borrow() {
            snapshot.insert(entry.key.clone(), (entry.encode)());
        }
        let secrets: HashSet<SignalId> = self
            .text_bindings
            .iter()
            .filter(|(id, _)| self.nodes.get(**id).is_some_and(|node| node.is_secret))
            .map(|(_, binding)| binding.id())
            .collect();
        let root = self.signals.borrow().root_scope();
        if let Some(screens) = self.save_scope(&root, &secrets, &scrolled).to_text() {
            snapshot.insert(restore::SCREENS, screens);
            snapshot.insert(restore::BUILD, restore::this_build());
        }
        snapshot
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
        for entry in &*self.persisted_stores.borrow() {
            if let Some(raw) = saved.remove(&entry.key) {
                self.enter(|| (entry.restore)(&raw));
            }
        }
        self.saved_stores.replace(saved);
        let build = build.filter(|build| !build.is_empty() && *build == restore::this_build());
        if let Some(screens) = build.and(screens).and_then(|screens| SavedScope::restore(&screens)) {
            self.signals.borrow().root_scope().expect(screens);
        }
    }

    /// Where the scrollers of screens that came back were. The layout asks once they have their content.
    #[doc(hidden)]
    pub fn take_scroll_backs(&mut self) -> ScrollBacks {
        std::mem::take(&mut self.scroll_backs)
    }

    fn save_scope(
        &self,
        scope: &Scope,
        secrets: &HashSet<SignalId>,
        scrolled: &impl Fn(NodeId) -> Option<(f32, f32)>,
    ) -> SavedScope {
        // What nobody has asked for yet is as good as it was.
        let mut saved = scope.still_saved();
        for (container, name, child) in scope.named_children() {
            let child = self.save_scope(&child, secrets, scrolled);
            if !child.is_empty() {
                saved.children.insert((container, name), child);
            }
        }
        let store = self.signals.borrow();
        let signals = scope.hook_signals();
        saved.values.extend(signals.iter().filter(|id| !secrets.contains(id)).filter_map(|id| store.saved_value(*id)));
        for (number, id) in (0..).zip(scope.scrollers()) {
            if let Some(at) = scrolled(id).filter(|(x, y)| *x > 0.0 || *y > 0.0) {
                saved.scrolls.insert(number, at);
            }
        }
        saved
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
}
