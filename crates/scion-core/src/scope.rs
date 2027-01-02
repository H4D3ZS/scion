//! What one [`keyed`](crate::UiContext::keyed) child owns: the signals, stores, tasks, timers, frame
//! loops, subscriptions and lifecycle handlers created while it is built or while its own handlers
//! run. They end with the child, so a screen that is closed leaves nothing behind.

mod hooks;

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::{Rc, Weak};

pub(crate) use hooks::{HookKind, ListPlace, line_of};
use hooks::{Before, Hooks};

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
    around: RefCell<(Weak<Owned>, ListPlace)>,
    signals: RefCell<Vec<SignalId>>,
    stores: RefCell<Vec<StoreId>>,
    timers: RefCell<Vec<TimerId>>,
    kept: RefCell<Vec<Box<dyn Any>>>,
    /// What each hook made, in order.
    hooks: RefCell<Hooks>,
    /// What each hook made in the tree before this one, until it asks for it again. Only there while somebody may ask.
    before: RefCell<Option<Box<Before>>>,
    /// Its scrollers, in the order they were made.
    scrollers: RefCell<Vec<NodeId>>,
    /// What it is called in saved state, where its key has a text.
    name: RefCell<Option<String>>,
    /// What was kept of it by an earlier process, until its hooks and its children ask.
    saved: RefCell<Option<Box<SavedScope>>>,
    /// A screen comes back whole or not at all.
    is_screen: Cell<bool>,
    /// Its builder is running.
    is_building: Cell<bool>,
    /// Something of it could not be given back.
    is_refused: Cell<bool>,
    /// It was refused, and started afresh in place.
    was_refused: Cell<bool>,
    /// A value nobody had touched starts from something else than in the tree before.
    is_moved: Cell<bool>,
    /// The names of screens that were left by another build of the app, which start afresh and say so.
    lost_screens: RefCell<BTreeSet<u64>>,
    /// It was left with something that did not come back.
    starts_afresh: Cell<bool>,
    /// What was saved of it had screens in it.
    is_around_screens: Cell<bool>,
    /// Whether it may be written down, asked each time.
    is_written: RefCell<Option<Rc<dyn Fn() -> bool>>>,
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
    pub(crate) fn put_in(&self, container: NodeId, around: &Self, list: ListPlace) {
        self.0.container.set(Some(container));
        self.0.around.replace((Rc::downgrade(&around.0), list));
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
        let (around, list) = &*self.0.around.borrow();
        let saved = around.upgrade().and_then(|around| Self(around).take_saved_child(list.place, &name));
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
        self.0.starts_afresh.set(saved.starts_afresh);
        self.0.is_around_screens.set(saved.has_screens());
        self.0.saved.replace(Some(Box::new(saved)));
    }

    /// Makes it a screen, which is written down only while `is_written` says so.
    pub(crate) fn set_screen(&self, is_written: Rc<dyn Fn() -> bool>) {
        self.0.is_screen.set(true);
        self.0.is_written.replace(Some(is_written));
    }

    pub(crate) fn is_screen(&self) -> bool {
        self.0.is_screen.get()
    }

    pub(crate) fn is_written(&self) -> bool {
        let is_written = self.0.is_written.borrow().clone();
        is_written.is_none_or(|is_written| is_written())
    }

    pub(crate) fn is_building(&self) -> bool {
        self.0.is_building.get()
    }

    pub(crate) fn set_building(&self, is_building: bool) {
        self.0.is_building.set(is_building);
    }

    /// The part around it that comes back whole or not at all: the screen while that is being built, and in an app
    /// without screens all of it, which is `root`. What is built later, such as the form in a sheet, is one by itself.
    pub(crate) fn whole(&self, root: &Self) -> Self {
        let mut at = Some(self.clone());
        while let Some(scope) = at.filter(|scope| scope.0.is_building.get()) {
            if scope.is_screen() || scope.is(root) && !root.is_around_screens() {
                return scope;
            }
            at = scope.0.around.borrow().0.upgrade().map(Self);
        }
        self.clone()
    }

    pub(crate) fn is(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn set_refused(&self) {
        self.0.is_refused.set(true);
    }

    pub(crate) fn note_moved(&self) {
        self.0.is_moved.set(true);
    }

    pub(crate) fn take_moved(&self) -> bool {
        self.0.is_moved.take()
    }

    pub(crate) fn is_refused(&self) -> bool {
        self.0.is_refused.get()
    }

    /// Forgets everything that was saved of it, and says that there was something.
    pub(crate) fn start_afresh(&self) {
        self.0.saved.take();
        self.0.is_moved.set(false);
        self.0.is_refused.set(false);
        self.0.starts_afresh.set(true);
        self.0.was_refused.set(true);
    }

    /// Whether it was given something in this tree that it had to give back.
    pub(crate) fn take_was_refused(&self) -> bool {
        self.0.was_refused.take()
    }

    /// Whether it, or a scope around it up to its screen, started afresh.
    pub(crate) fn started_afresh(&self) -> bool {
        let mut at = Some(self.clone());
        while let Some(scope) = at {
            if scope.0.starts_afresh.get() || scope.is_screen() {
                return scope.0.starts_afresh.get();
            }
            at = scope.0.around.borrow().0.upgrade().map(Self);
        }
        false
    }

    /// Whether what was saved of it had screens: then its own values are independent of each other.
    pub(crate) fn is_around_screens(&self) -> bool {
        self.0.is_around_screens.get()
    }

    /// Takes what was saved of the signal that the hook at `place` made.
    pub(crate) fn take_saved_value(&self, place: u64) -> Option<SavedValue> {
        self.0.saved.borrow_mut().as_mut()?.values.remove(&place)
    }

    /// Whether something is saved here that somebody would miss, and nobody has asked for it yet.
    pub(crate) fn waits_for_something(&self) -> bool {
        self.0.saved.borrow().as_ref().is_some_and(|saved| saved.is_touched())
    }

    /// Why something that was saved here belongs to nobody now that the builder has run, if anything does. A signal that
    /// is there and not bound yet, and a row that has not come yet, are waited for.
    pub(crate) fn homeless(&self) -> Option<String> {
        let saved = self.0.saved.borrow();
        let saved = saved.as_ref()?;
        if saved.values.iter().any(|(place, value)| value.is_touched() && !self.has_place(*place)) {
            return Some("a field that held something is gone".to_owned());
        }
        if saved.children.iter().any(|((list, _), child)| child.is_touched() && !self.has_place(*list)) {
            return Some("a list or a part that held something is gone".to_owned());
        }
        let is_other = |(line, was): &(&u64, &u32)| self.list_count(**line) != **was;
        saved.lists.iter().find(is_other).map(|(_, was)| format!("a line that made {was} lists makes another number now"))
    }

    /// Screens that another build of the app left: they are not given back, and say so.
    pub(crate) fn expect_nothing(&self, screens: &SavedScope) {
        self.0.starts_afresh.set(screens.is_touched() && !screens.has_screens());
        screens.touched_screens(&mut self.0.lost_screens.borrow_mut());
    }

    /// Screens that held something of which nothing is kept, each by what stands for its name.
    pub(crate) fn lose(&self, screens: BTreeSet<u64>) {
        self.0.lost_screens.replace(screens);
    }

    /// Those that have not been opened since. They are written down again, or a second end of the process would silence them.
    pub(crate) fn lost_screens(&self) -> BTreeSet<u64> {
        self.0.lost_screens.borrow().clone()
    }

    pub(crate) fn take_lost(&self, screen: &str) -> bool {
        self.0.lost_screens.borrow_mut().remove(&crate::restore::stands_for(screen))
    }

    pub(crate) fn say_afresh(&self) {
        self.0.starts_afresh.set(true);
    }

    /// What was saved and nobody has asked for yet: a screen that is not open, a sheet that builds its form later.
    pub(crate) fn still_saved(&self) -> SavedScope {
        self.0.saved.borrow().as_deref().cloned().unwrap_or_default()
    }

    /// Takes what was saved of the child that `container` has under `name`.
    fn take_saved_child(&self, container: u64, name: &str) -> Option<SavedScope> {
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
