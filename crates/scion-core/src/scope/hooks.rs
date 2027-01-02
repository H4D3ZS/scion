//! Which hook made what in a [`Scope`], so that a tree that is built again over the state of the one
//! before it finds that state ([`Runtime::successor`](crate::Runtime::successor)).
//!
//! Nothing is guessed. A signal, a store or a list belongs to the line of the app that made it, and when a line made
//! several, to the first, the second and so on, as long as it makes as many again. What a line made that is gone, or
//! that makes another number now, belongs to nobody: see [`SignalStore::settle`](crate::signal::SignalStore::settle).

use std::any::Any;
use std::collections::{HashMap, HashSet, VecDeque};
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

/// Stands for a line of the app and what it makes there. It is the same in another process of this build.
pub(crate) fn line_of(what: impl Hash, at: &Location<'_>) -> u64 {
    let mut hasher = DefaultHasher::new();
    (what, at.file(), at.line(), at.column()).hash(&mut hasher);
    hasher.finish()
}

/// Stands for the thing number `n` that a line made, from 0. The first has the number of the line.
fn place(line: u64, n: u32) -> u64 {
    if n == 0 {
        return line;
    }
    let mut hasher = DefaultHasher::new();
    (line, n).hash(&mut hasher);
    hasher.finish()
}

#[derive(Default)]
pub(super) struct Hooks {
    signals: Vec<(u64, SignalId)>,
    stores: Vec<(u64, StoreId)>,
    /// How many signals or stores each line made.
    lines: HashMap<u64, u32>,
    /// How many keyed containers each line made.
    lists: HashMap<u64, u32>,
    /// The places of all of them.
    places: HashSet<u64>,
    children: Vec<KeyedScope>,
    /// With so many children those that have ended are cleared out.
    clears_at: usize,
    /// How many of them have ended and are still there, as far as somebody said so. A screen that is refused and built once more
    /// is not counted, and goes when the others are cleared out.
    ended: usize,
}

/// What the tree before made, by its line, until it is asked for again.
#[derive(Default)]
pub(super) struct Before {
    signals: HashMap<u64, VecDeque<SignalId>>,
    stores: HashMap<u64, VecDeque<StoreId>>,
    lines: HashMap<u64, u32>,
    lists: HashMap<u64, u32>,
    /// By their container. A list asks for them in the order it has.
    children: HashMap<u64, VecDeque<KeyedScope>>,
}

/// The scope of one child of a keyed container.
struct KeyedScope {
    /// The place of the container.
    container: u64,
    /// The line that made the container.
    line: u64,
    key: Box<dyn Any>,
    key_type: &'static str,
    scope: Scope,
}

/// A keyed container in its scope: its line, and its place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ListPlace {
    pub(crate) line: u64,
    pub(crate) place: u64,
}

impl Hooks {
    /// Takes out the children that have ended. The caller drops them once the hooks are free: a key is a value of the app, and what
    /// it does when it goes may make a hook here.
    #[must_use]
    fn take_ended(&mut self) -> Vec<KeyedScope> {
        let ended = self.children.extract_if(.., |child| !child.scope.is_live()).collect();
        self.clears_at = (self.children.len() * 2).max(16);
        self.ended = 0;
        ended
    }
}

fn count(lines: &mut HashMap<u64, u32>, line: u64) -> u32 {
    let times = lines.entry(line).or_default();
    *times += 1;
    *times - 1
}

impl Scope {
    /// Remembers the signal that the hook at `line` made, and answers with its place.
    pub(crate) fn made_signal(&self, line: u64, id: SignalId) -> u64 {
        let mut hooks = self.0.hooks.borrow_mut();
        hooks.signals.push((line, id));
        let at = place(line, count(&mut hooks.lines, line));
        hooks.places.insert(at);
        at
    }

    /// Whether `line` made more than one signal here. In another process nobody can say which row of a loop is which:
    /// one may have gone and another come, and there are as many as before.
    pub(crate) fn is_repeated(&self, line: u64) -> bool {
        self.0.hooks.borrow().lines.get(&line).is_some_and(|times| *times > 1)
    }

    /// Whether the signal that `line` has just made is its second.
    pub(crate) fn is_second(&self, line: u64) -> bool {
        self.0.hooks.borrow().lines.get(&line) == Some(&2)
    }

    pub(crate) fn made_store(&self, line: u64, id: StoreId) {
        let mut hooks = self.0.hooks.borrow_mut();
        hooks.stores.push((line, id));
        count(&mut hooks.lines, line);
    }

    /// The next signal that `line` made in the tree before.
    pub(crate) fn kept_signal(&self, line: u64) -> Option<SignalId> {
        self.0.before.borrow_mut().as_mut()?.signals.get_mut(&line)?.pop_front()
    }

    /// The next store that `line` made in the tree before.
    pub(crate) fn kept_store(&self, line: u64) -> Option<StoreId> {
        self.0.before.borrow_mut().as_mut()?.stores.get_mut(&line)?.pop_front()
    }

    /// Counts a keyed container, and answers with its place.
    pub(crate) fn made_list(&self, line: u64) -> ListPlace {
        let mut hooks = self.0.hooks.borrow_mut();
        let place = place(line, count(&mut hooks.lists, line));
        hooks.places.insert(place);
        ListPlace { line, place }
    }

    pub(crate) fn made_child<K: Any>(&self, list: ListPlace, key: K, scope: Scope) {
        let key_type = std::any::type_name::<K>();
        let child = KeyedScope { container: list.place, line: list.line, key: Box::new(key), key_type, scope };
        let mut hooks = self.0.hooks.borrow_mut();
        let over = if hooks.children.len() >= hooks.clears_at { hooks.take_ended() } else { Vec::new() };
        hooks.children.push(child);
        drop(hooks);
        drop(over);
    }

    /// Says that `count` children have ended. Their scopes go when they are more than those that are open, so that a screen that
    /// was left is not held by what is around it, and a list that loses one row after the other does not look at all of them each
    /// time.
    pub(crate) fn children_ended(&self, count: usize) {
        let mut hooks = self.0.hooks.borrow_mut();
        hooks.ended += count;
        let mut over = Vec::new();
        if hooks.ended > 16 && hooks.ended * 2 > hooks.children.len() {
            over = hooks.take_ended();
            let room = hooks.clears_at;
            hooks.children.shrink_to(room);
        }
        drop(hooks);
        drop(over);
    }

    /// The scope of the child that `list` had under this key in the tree before.
    pub(crate) fn kept_child(&self, list: ListPlace, is_key: impl Fn(&dyn Any) -> bool) -> Option<Scope> {
        let mut before = self.0.before.borrow_mut();
        let children = before.as_mut()?.children.get_mut(&list.place)?;
        let at = children.iter().position(|child| child.scope.is_live() && is_key(&*child.key))?;
        children.remove(at).map(|child| child.scope)
    }

    /// Gets ready for the builder to run again: what the hooks made is offered to them once more.
    pub(crate) fn begin_again(&self) {
        let made = self.0.hooks.take();
        self.0.is_around_screens.set(made.children.iter().any(|child| child.scope.is_live() && child.scope.is_screen()));
        let mut before = self.0.before.borrow_mut();
        let mut next = Before { lines: made.lines, lists: made.lists, ..Before::default() };
        for (line, id) in made.signals {
            next.signals.entry(line).or_default().push_back(id);
        }
        for (line, id) in made.stores {
            next.stores.entry(line).or_default().push_back(id);
        }
        // A child nobody asked for in between, such as a tab that was not opened, keeps waiting.
        let waiting = before.take().map(|before| before.children).unwrap_or_default().into_values().flatten();
        for child in made.children.into_iter().chain(waiting).filter(|child| child.scope.is_live()) {
            next.children.entry(child.container).or_default().push_back(child);
        }
        *before = Some(Box::new(next));
        self.0.signals.borrow_mut().clear();
        self.0.stores.borrow_mut().clear();
        self.0.scrollers.borrow_mut().clear();
    }

    /// The signals the hooks made, in order.
    pub(crate) fn hook_signals(&self) -> Vec<SignalId> {
        self.0.hooks.borrow().signals.iter().map(|(_, id)| *id).collect()
    }

    /// The children that are open and those that wait, with the container each is in and the type of its key.
    pub(crate) fn all_children(&self) -> Vec<(ListPlace, &'static str, Self)> {
        let of = |child: &KeyedScope| {
            (ListPlace { line: child.line, place: child.container }, child.key_type, child.scope.clone())
        };
        let hooks = self.0.hooks.borrow();
        let before = self.0.before.borrow();
        // One that waits to be asked for again, such as a tab after a switch to dark, is as open as the others.
        let all = before.iter().flat_map(|before| before.children.values()).flatten().chain(&hooks.children);
        all.filter(|child| child.scope.is_live()).map(of).collect()
    }

    pub(crate) fn list_count(&self, line: u64) -> u32 {
        self.0.hooks.borrow().lists.get(&line).copied().unwrap_or_default()
    }

    /// Whether a hook made something at `place`.
    pub(crate) fn has_place(&self, place: u64) -> bool {
        self.0.hooks.borrow().places.contains(&place)
    }

    /// The lines that made another number of signals or stores than in the tree before: what each made then and now, and
    /// the signals of it that are left over or were given to somebody.
    pub(crate) fn changed_lines(&self) -> Vec<ChangedLine> {
        let (before, hooks) = (self.0.before.borrow(), self.0.hooks.borrow());
        let mut changed = Vec::new();
        let Some(before) = before.as_ref() else { return Vec::new() };
        for (&line, &was) in &before.lines {
            let now = hooks.lines.get(&line).copied().unwrap_or_default();
            if now != was {
                let left = before.signals.get(&line).into_iter().flatten().copied();
                let made = hooks.signals.iter().filter(|(other, _)| *other == line).map(|(_, id)| *id);
                let is_store = before.stores.contains_key(&line);
                changed.push(ChangedLine { was, now, is_store, signals: left.chain(made).collect() });
            }
        }
        changed
    }

    /// The children of the lists whose line made another number of lists in the tree before.
    pub(crate) fn children_of_changed_lists(&self) -> Vec<Self> {
        let (before, hooks) = (self.0.before.borrow(), self.0.hooks.borrow());
        let Some(before) = before.as_ref() else { return Vec::new() };
        let is_changed =
            |line: &u64| before.lists.get(line).is_some_and(|was| hooks.lists.get(line).copied().unwrap_or_default() != *was);
        let all = before.children.values().flatten().chain(&hooks.children);
        all.filter(|child| child.scope.is_live() && is_changed(&child.line)).map(|child| child.scope.clone()).collect()
    }

    /// What no hook asked for again, once the builder has run. The children stay: a tab is built
    /// when the user opens it, and finds its state then.
    pub(crate) fn leftovers(&self) -> (Vec<SignalId>, Vec<StoreId>) {
        let mut kept = self.0.before.borrow_mut();
        let Some(before) = kept.as_mut() else { return (Vec::new(), Vec::new()) };
        let signals = std::mem::take(&mut before.signals).into_values().flatten().collect();
        let stores = std::mem::take(&mut before.stores).into_values().flatten().collect();
        before.lines.clear();
        before.lists.clear();
        // Where no child waits there is nothing left to ask for, as in every row.
        if before.children.values().all(VecDeque::is_empty) {
            *kept = None;
        }
        (signals, stores)
    }

    /// Takes the children that wait, for a tree that starts afresh.
    pub(crate) fn take_waiting(&self) -> Vec<Self> {
        let waiting = self.0.before.borrow_mut().as_mut().map(|before| std::mem::take(&mut before.children)).unwrap_or_default();
        waiting.into_values().flatten().map(|child| child.scope).filter(Self::is_live).collect()
    }

    /// Takes the children that have not ended. A tab that waits has its own open screens among those it
    /// made, not among those of the tree before.
    pub(crate) fn remaining_children(&self) -> Vec<Self> {
        let made = self.0.hooks.take().children.into_iter().map(|child| child.scope).filter(Self::is_live);
        made.chain(self.take_waiting()).collect()
    }

    /// Takes what this scope and every child in it was given to keep.
    pub(crate) fn take_kept(&self) -> Vec<Box<dyn Any>> {
        let mut kept = self.0.kept.take();
        for (_, _, child) in self.all_children() {
            kept.extend(child.take_kept());
        }
        kept
    }
}

/// See [`Scope::changed_lines`].
pub(crate) struct ChangedLine {
    pub(crate) was: u32,
    pub(crate) now: u32,
    pub(crate) is_store: bool,
    pub(crate) signals: Vec<SignalId>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen with many rows is left. What was around it held the scope of each of them, until there were twice as many.
    #[test]
    fn children_that_have_ended_are_let_go() {
        let (around, list) = (Scope::default(), ListPlace::default());
        let rows: Vec<Scope> = (0..2_000).map(|_| Scope::default()).collect();
        for (key, row) in rows.iter().enumerate() {
            around.made_child(list, key, row.clone());
        }
        let held = || rows.iter().filter(|row| std::rc::Rc::strong_count(&row.0) > 1).count();
        for (gone, row) in rows[5..].iter().enumerate() {
            row.end();
            around.children_ended(1);
            let (open, ended) = (rows.len() - gone - 1, held() + gone + 1 - rows.len());
            assert!(ended <= open.max(16), "{ended} that have ended are held, and {open} are open");
        }
        assert_eq!(around.all_children().len(), 5, "those that are open are there");
    }

    /// The key of a row is a value of the app. What it does when it goes may ask the scope for something, which is not busy then.
    #[test]
    fn a_key_that_makes_a_hook_when_it_goes_finds_the_scope_free() {
        struct Key(Scope);
        impl Drop for Key {
            fn drop(&mut self) {
                self.0.made_signal(9, SignalId::default());
            }
        }
        let (around, list) = (Scope::default(), ListPlace::default());
        let row = |number: usize| {
            let row = Scope::default();
            around.made_child(list, Key(around.clone()), row.clone());
            row.end();
            number
        };
        // The note is full before anybody says that a row has ended, and then somebody says it.
        let made = (0..40).map(row).count();
        around.children_ended(made);
        assert!(around.is_repeated(9), "the keys are gone, and nothing was busy");
        assert!(around.0.hooks.borrow().children.is_empty());
    }

    /// Every row of a list has a scope for as long as it is there. What it needs only while it is built again, or after a restart, is
    /// made then.
    #[test]
    fn a_scope_is_as_large_as_what_a_row_needs() {
        let size = size_of::<super::super::Owned>();
        eprintln!("a scope has {size} bytes, and {} more while it is built again", size_of::<Before>());
        assert!(size <= 576, "{size} bytes for each row that is open");

        let scope = Scope::default();
        scope.made_signal(7, SignalId::default());
        scope.begin_again();
        assert!(scope.0.before.borrow().is_some(), "it is built again");
        assert!(scope.kept_signal(7).is_some() && scope.kept_signal(7).is_none());
        scope.made_signal(7, SignalId::default());
        assert!(scope.changed_lines().is_empty());
        scope.leftovers();
        assert!(scope.0.before.borrow().is_none(), "it was built again, and nobody waits");
    }

    /// A loop over ten thousand rows asks for the second one whether the first was given something, and for no other.
    #[test]
    fn a_line_that_makes_many_rows_is_looked_through_once() {
        let scope = Scope::default();
        let asked = (0..10_000).filter(|_| {
            scope.made_signal(7, SignalId::default());
            scope.is_second(7)
        });
        assert_eq!(asked.count(), 1);
        scope.made_signal(8, SignalId::default());
        assert!(!scope.is_second(8) && scope.is_repeated(7) && !scope.is_repeated(8));
    }
}
