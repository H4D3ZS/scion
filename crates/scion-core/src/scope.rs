//! What one [`keyed`](crate::UiContext::keyed) child owns: the signals, stores, tasks, timers, frame
//! loops, subscriptions and lifecycle handlers created while it is built or while its own handlers
//! run. They end with the child, so a screen that is closed leaves nothing behind.

mod hooks;

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

pub(crate) use hooks::HookKind;
use hooks::Hooks;

use crate::id::{NodeId, SignalId, StoreId, TimerId};
use crate::restore::{SavedScope, SavedValue};

/// A shared handle: the runtime keeps one per child, and everything registered inside the child
/// keeps one to run in it again.
#[derive(Clone, Default)]
pub(crate) struct Scope(Rc<Owned>);

#[derive(Default)]
struct Owned {
    ended: Cell<bool>,
    /// The keyed container the child is in, which outlives it.
    container: Cell<Option<NodeId>>,
    /// The scope around it, and which of its keyed containers the child is in.
    around: RefCell<(Weak<Owned>, u32)>,
    signals: RefCell<Vec<SignalId>>,
    stores: RefCell<Vec<StoreId>>,
    timers: RefCell<Vec<TimerId>>,
    kept: RefCell<Vec<Box<dyn Any>>>,
    /// What each hook made, in order.
    hooks: RefCell<Hooks>,
    /// What each hook made in the tree before this one, until it asks for it again.
    before: RefCell<Hooks>,
    /// Its scrollers, in the order they were made.
    scrollers: RefCell<Vec<NodeId>>,
    /// What it is called in saved state, where its key has a text.
    name: RefCell<Option<String>>,
    /// What was kept of it by an earlier process, until its hooks and its children ask.
    saved: RefCell<Option<SavedScope>>,
}

/// What an ended scope hands over to be disposed.
pub(crate) struct Ended {
    pub(crate) signals: Vec<SignalId>,
    pub(crate) stores: Vec<StoreId>,
    pub(crate) timers: Vec<TimerId>,
    pub(crate) kept: Vec<Box<dyn Any>>,
}

impl Scope {
    /// Says which keyed container the child is built in, and which one of the scope `around` that is.
    pub(crate) fn put_in(&self, container: NodeId, around: &Self, number: u32) {
        self.0.container.set(Some(container));
        self.0.around.replace((Rc::downgrade(&around.0), number));
    }

    pub(crate) fn container(&self) -> Option<NodeId> {
        self.0.container.get()
    }

    /// Whether the child is still there. What runs later (a frame loop, a task) asks first.
    pub(crate) fn is_live(&self) -> bool {
        !self.0.ended.get()
    }

    pub(crate) fn own_signal(&self, id: SignalId) {
        self.0.signals.borrow_mut().push(id);
    }

    pub(crate) fn own_store(&self, id: StoreId) {
        self.0.stores.borrow_mut().push(id);
    }

    /// Owns the one-shot timer `id`, and forgets the earlier ones that `pending` says are over.
    pub(crate) fn own_timer(&self, id: TimerId, pending: impl Fn(TimerId) -> bool) {
        let mut timers = self.0.timers.borrow_mut();
        timers.retain(|timer| pending(*timer));
        timers.push(id);
    }

    /// Keeps `value` until the scope ends.
    pub(crate) fn keep(&self, value: Box<dyn Any>) {
        self.0.kept.borrow_mut().push(value);
    }

    /// Owns a scroller, and says how far it was scrolled in an earlier process.
    pub(crate) fn own_scroller(&self, id: NodeId) -> Option<(f32, f32)> {
        let mut scrollers = self.0.scrollers.borrow_mut();
        let number = u32::try_from(scrollers.len()).ok()?;
        scrollers.push(id);
        self.0.saved.borrow_mut().as_mut()?.scrolls.remove(&number)
    }

    pub(crate) fn scrollers(&self) -> Vec<NodeId> {
        self.0.scrollers.borrow().clone()
    }

    /// Names the child in saved state. What was saved under the name is for it.
    pub(crate) fn set_name(&self, name: String) {
        let (around, number) = &*self.0.around.borrow();
        let saved = around.upgrade().and_then(|around| Self(around).take_saved_child(*number, &name));
        if let Some(saved) = saved {
            self.expect(saved);
        }
        self.0.name.replace(Some(name));
    }

    pub(crate) fn name(&self) -> Option<String> {
        self.0.name.borrow().clone()
    }

    /// Leaves what was saved of this scope for it and its children to find.
    pub(crate) fn expect(&self, saved: SavedScope) {
        self.0.saved.replace(Some(saved));
    }

    /// Takes what was saved of the signal that the hook at `place` made.
    pub(crate) fn take_saved_value(&self, place: u64) -> Option<SavedValue> {
        self.0.saved.borrow_mut().as_mut()?.values.remove(&place)
    }

    /// What was saved and nobody has asked for yet: a screen that is not open, a sheet that builds its form later.
    pub(crate) fn still_saved(&self) -> SavedScope {
        self.0.saved.borrow().clone().unwrap_or_default()
    }

    /// Takes what was saved of the child that `container` has under `name`.
    fn take_saved_child(&self, container: u32, name: &str) -> Option<SavedScope> {
        self.0.saved.borrow_mut().as_mut()?.children.remove(&(container, name.to_owned()))
    }

    /// Ends the scope and hands over what has to be disposed.
    pub(crate) fn end(&self) -> Ended {
        self.0.ended.set(true);
        Ended {
            signals: self.0.signals.take(),
            stores: self.0.stores.take(),
            timers: self.0.timers.take(),
            kept: self.0.kept.take(),
        }
    }
}
