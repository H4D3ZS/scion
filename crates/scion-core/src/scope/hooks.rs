//! Which hook made what in a [`Scope`], so that a tree that is built again over the state of the one
//! before it finds that state ([`Runtime::successor`](crate::Runtime::successor)).
//!
//! A builder that runs twice calls the same hooks in the same order. The first `use_state::<bool>`
//! of a screen is therefore the same signal both times, and so is the second. What the new tree does
//! not ask for again has nobody left who could read it, and is disposed.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::Location;

use super::Scope;
use crate::id::{SignalId, StoreId};

/// What a signal is to the hook that made it. A kept one is only given to a hook of its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum HookKind {
    /// The app wrote it, so it stays as it is.
    State,
    /// Computed from other signals, so it is computed again.
    Derived,
    /// Selected from a store, so it is selected again.
    Slice,
}

#[derive(Default)]
pub(super) struct Hooks {
    signals: Vec<(HookKind, TypeId, SignalId)>,
    stores: Vec<(TypeId, StoreId)>,
    /// How many signals each place made. See [`Scope::made_signal`].
    places: HashMap<u64, u32>,
    /// How many keyed containers were made.
    containers: u32,
    children: Vec<KeyedScope>,
}

/// The scope of one child of a keyed container.
struct KeyedScope {
    /// Which keyed container of the scope around it, counted from the first one made.
    container: u32,
    key: Box<dyn Any>,
    scope: Scope,
}

/// Takes the first of `items` that is of the wanted type, which is the one its hook made.
fn take_first<I, K>(items: &mut Vec<I>, matches: impl Fn(&I) -> bool, id: impl Fn(I) -> K) -> Option<K> {
    let at = items.iter().position(matches)?;
    Some(id(items.remove(at)))
}

impl Scope {
    /// Remembers the signal a hook made. The answer stands for the place of the hook: the line of the app that called
    /// it, and what it makes. It is the same in another process of this build, whatever was made before it. A line that
    /// makes another signal in the same scope is a loop, and then [`Self::is_repeated`].
    pub(crate) fn made_signal(&self, kind: HookKind, of: TypeId, id: SignalId, at: &Location<'_>) -> u64 {
        let mut hasher = DefaultHasher::new();
        (kind, of, at.file(), at.line(), at.column()).hash(&mut hasher);
        let place = hasher.finish();
        let mut hooks = self.0.hooks.borrow_mut();
        hooks.signals.push((kind, of, id));
        *hooks.places.entry(place).or_default() += 1;
        place
    }

    /// Whether `place` made more than one signal here. Nobody can say which row of a loop is which in another process:
    /// one may have gone and another come.
    pub(crate) fn is_repeated(&self, place: u64) -> bool {
        self.0.hooks.borrow().places.get(&place).is_some_and(|times| *times > 1)
    }

    pub(crate) fn made_store(&self, of: TypeId, id: StoreId) {
        self.0.hooks.borrow_mut().stores.push((of, id));
    }

    /// The signal this hook made in the tree before.
    pub(crate) fn kept_signal(&self, kind: HookKind, of: TypeId) -> Option<SignalId> {
        let mut before = self.0.before.borrow_mut();
        take_first(&mut before.signals, |(k, t, _)| *k == kind && *t == of, |(_, _, id)| id)
    }

    /// The store this hook made in the tree before.
    pub(crate) fn kept_store(&self, of: TypeId) -> Option<StoreId> {
        take_first(&mut self.0.before.borrow_mut().stores, |(t, _)| *t == of, |(_, id)| id)
    }

    /// Counts a keyed container, and returns its number.
    pub(crate) fn made_container(&self) -> u32 {
        let mut hooks = self.0.hooks.borrow_mut();
        hooks.containers += 1;
        hooks.containers
    }

    pub(crate) fn made_child(&self, container: u32, key: Box<dyn Any>, scope: Scope) {
        let children = &mut self.0.hooks.borrow_mut().children;
        children.retain(|child| child.scope.is_live());
        children.push(KeyedScope { container, key, scope });
    }

    /// The scope of the child that `container` had under this key in the tree before.
    pub(crate) fn kept_child(&self, container: u32, is_key: impl Fn(&dyn Any) -> bool) -> Option<Scope> {
        let mut before = self.0.before.borrow_mut();
        let matches = |child: &KeyedScope| child.container == container && child.scope.is_live() && is_key(&*child.key);
        take_first(&mut before.children, matches, |child| child.scope)
    }

    /// Gets ready for the builder to run again: what the hooks made is offered to them once more.
    pub(crate) fn begin_again(&self) {
        let made = self.0.hooks.take();
        let mut before = self.0.before.borrow_mut();
        // A child nobody asked for in between, such as a tab that was not opened, keeps waiting.
        let waiting = std::mem::replace(&mut *before, made).children;
        before.children.extend(waiting);
        self.0.signals.borrow_mut().clear();
        self.0.stores.borrow_mut().clear();
        self.0.scrollers.borrow_mut().clear();
    }

    /// The signals the hooks made, in order.
    pub(crate) fn hook_signals(&self) -> Vec<SignalId> {
        self.0.hooks.borrow().signals.iter().map(|(_, _, id)| *id).collect()
    }

    /// The children that have a name, with the container each is in.
    pub(crate) fn named_children(&self) -> Vec<(u32, String, Self)> {
        let named = |child: &KeyedScope| Some((child.container, child.scope.name()?, child.scope.clone()));
        let mut found = Vec::new();
        // One that waits to be asked for again, such as a tab after a switch to dark, is as open as the others.
        for hooks in [&self.0.before, &self.0.hooks] {
            found.extend(hooks.borrow().children.iter().filter(|child| child.scope.is_live()).filter_map(named));
        }
        found
    }

    /// What no hook asked for again, once the builder has run. The children stay: a tab is built
    /// when the user opens it, and finds its state then.
    pub(crate) fn leftovers(&self) -> (Vec<SignalId>, Vec<StoreId>) {
        let mut before = self.0.before.borrow_mut();
        let signals = std::mem::take(&mut before.signals).into_iter().map(|(_, _, id)| id).collect();
        let stores = std::mem::take(&mut before.stores).into_iter().map(|(_, id)| id).collect();
        (signals, stores)
    }

    /// Takes the children that have not ended. A tab that waits has its own open screens among those it
    /// made, not among those of the tree before.
    pub(crate) fn remaining_children(&self) -> Vec<Scope> {
        let (made, waiting) = (self.0.hooks.take().children, self.0.before.take().children);
        made.into_iter().chain(waiting).map(|child| child.scope).filter(Scope::is_live).collect()
    }

    /// Takes what this scope and every child in it was given to keep.
    pub(crate) fn take_kept(&self) -> Vec<Box<dyn Any>> {
        let mut kept = self.0.kept.take();
        for hooks in [&self.0.hooks, &self.0.before] {
            for child in &hooks.borrow().children {
                kept.extend(child.scope.take_kept());
            }
        }
        kept
    }
}
