//! What one [`keyed`](crate::UiContext::keyed) child owns: the signals, stores, tasks, timers, frame
//! loops, subscriptions and lifecycle handlers created while it is built or while its own handlers
//! run. They end with the child, so a screen that is closed leaves nothing behind.

mod hooks;

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub(crate) use hooks::HookKind;
use hooks::Hooks;

use crate::id::{NodeId, SignalId, StoreId, TimerId};

/// A shared handle: the runtime keeps one per child, and everything registered inside the child
/// keeps one to run in it again.
#[derive(Clone, Default)]
pub(crate) struct Scope(Rc<Owned>);

#[derive(Default)]
struct Owned {
    ended: Cell<bool>,
    /// The keyed container the child is in, which outlives it.
    container: Cell<Option<NodeId>>,
    signals: RefCell<Vec<SignalId>>,
    stores: RefCell<Vec<StoreId>>,
    timers: RefCell<Vec<TimerId>>,
    kept: RefCell<Vec<Box<dyn Any>>>,
    /// What each hook made, in order.
    hooks: RefCell<Hooks>,
    /// What each hook made in the tree before this one, until it asks for it again.
    before: RefCell<Hooks>,
}

/// What an ended scope hands over to be disposed.
pub(crate) struct Ended {
    pub(crate) signals: Vec<SignalId>,
    pub(crate) stores: Vec<StoreId>,
    pub(crate) timers: Vec<TimerId>,
    pub(crate) kept: Vec<Box<dyn Any>>,
}

impl Scope {
    /// Says which keyed container the child is built in.
    pub(crate) fn put_in(&self, container: NodeId) {
        self.0.container.set(Some(container));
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
