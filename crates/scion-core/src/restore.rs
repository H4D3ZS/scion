//! What the user left on a screen, kept while the app is not running.
//!
//! The system ends an app in the background without a word, and the user comes back expecting it as it was. A
//! host saves [`Runtime::snapshot_state`](crate::Runtime::snapshot_state) when the app leaves the screen and gives
//! it to [`Runtime::restore_state`](crate::Runtime::restore_state) before the app is built again.
//!
//! **What is kept is what the user put there**: the text of a field, a switch, a choice, an open sheet, how far a
//! page is scrolled, and the router's stacks. What the app worked out itself is worked out again. A value has the
//! line of the app that made its signal for a name, and is only put back when:
//!
//! - the app is the same build,
//! - that line makes one signal of its screen, and not one for each row of a loop: rows have no name without a key,
//! - the signal starts from the same value. A form about a record that has changed since starts from the record.
//!
//! **A screen comes back whole or not at all.** When one of its values is refused, the screen is built once more as if
//! nothing had been left, and [`UiContext::started_afresh`](crate::UiContext::started_afresh) says so. A screen is what
//! the router opens; without a router it is the whole app.
//!
//! A value is put back as soon as its control is made, so what the builder computes from it afterwards is right. A
//! screen that is not open yet, such as one in another tab or behind a lock, finds its state when it is built.
//!
//! **A secret is never in it**: a field that masks its text or takes a password, a code or a card, and any other marked
//! [`NodeBuilder::private`](crate::NodeBuilder::private). The signal is one from the moment its field is, and for life.

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use crate::id::NodeId;

/// The key of the screens in a [`StateSnapshot`](crate::StateSnapshot).
pub(crate) const SCREENS: &str = "scion:screens";
/// The key of the build that wrote it.
pub(crate) const BUILD: &str = "scion:build";

/// The key of the mark a host puts in, of the person who used the app. See [`crate::account`].
pub(crate) const PERSON: &str = "scion:person";

/// The key of the names of what was too much.
pub(crate) const LEFT_OUT: &str = "scion:left-out";
/// The key of the screens that held something and are not in [`SCREENS`], so that each can say it: a number for the name of
/// each, because the names can be what is too much.
pub(crate) const LOST: &str = "scion:lost";
/// More screens than this are lost without a word.
const MOST_LOST: usize = 1000;

/// How much a state may come to in all. Android passes the state of an app through a buffer of one megabyte that all
/// of its processes share, and ends an app that sends more.
pub(crate) const MOST_BYTES: usize = 200 * 1024;

/// A value that can be written down as text and read again: what [`UiContext::restores`](crate::UiContext::restores)
/// asks of a signal. Numbers, `bool`, `char`, `String`, and an `Option`, `Vec` or pair of them have it.
///
/// ```
/// use scion_core::Restore;
/// #[derive(Clone, Copy, Debug, PartialEq)]
/// enum Shown { List, Map }
/// impl Restore for Shown {
///     fn save(&self) -> String { if *self == Self::Map { "map" } else { "list" }.to_owned() }
///     fn restore(saved: &str) -> Option<Self> {
///         match saved { "map" => Some(Self::Map), "list" => Some(Self::List), _ => None }
///     }
/// }
/// assert_eq!(Option::<Shown>::restore(&Some(Shown::Map).save()), Some(Some(Shown::Map)));
/// ```
pub trait Restore: Sized + 'static {
    /// The value as text.
    fn save(&self) -> String;
    /// The value `saved` stands for, or `None` for a text that [`Self::save`] does not write.
    fn restore(saved: &str) -> Option<Self>;
}

macro_rules! as_printed {
    ($($t:ty),*) => {$(
        impl Restore for $t {
            fn save(&self) -> String { self.to_string() }
            fn restore(saved: &str) -> Option<Self> { saved.parse().ok() }
        }
    )*};
}
as_printed!(bool, char, i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64, String);

impl<T: Restore> Restore for Option<T> {
    fn save(&self) -> String {
        self.as_ref().map_or_else(|| "-".to_string(), |v| format!("+{}", v.save()))
    }
    fn restore(saved: &str) -> Option<Self> {
        match saved.as_bytes().first() {
            Some(b'-') if saved.len() == 1 => Some(None),
            Some(b'+') => T::restore(&saved[1..]).map(Some),
            _ => None,
        }
    }
}

impl<T: Restore> Restore for Vec<T> {
    /// Each item as `<byte length>:<text>`, so items may contain any character.
    fn save(&self) -> String {
        let mut out = String::new();
        for item in self {
            put(&mut out, &item.save());
        }
        out
    }
    fn restore(mut saved: &str) -> Option<Self> {
        let mut out = Self::new();
        while !saved.is_empty() {
            out.push(T::restore(take(&mut saved)?)?);
        }
        Some(out)
    }
}

impl<A: Restore, B: Restore> Restore for (A, B) {
    fn save(&self) -> String {
        vec![self.0.save(), self.1.save()].save()
    }
    fn restore(mut saved: &str) -> Option<Self> {
        let pair = (A::restore(take(&mut saved)?)?, B::restore(take(&mut saved)?)?);
        saved.is_empty().then_some(pair)
    }
}

fn put(out: &mut String, text: &str) {
    out.push_str(&text.len().to_string());
    out.push(':');
    out.push_str(text);
}

fn take<'a>(saved: &mut &'a str) -> Option<&'a str> {
    let (len, rest) = saved.split_once(':')?;
    let len: usize = len.parse().ok()?;
    let item = rest.get(..len)?;
    *saved = &rest[len..];
    Some(item)
}

/// Gives the text of a value, or `None` for one of another type.
type Write = dyn Fn(&dyn Any) -> Option<String>;

/// How somebody asks for a signal to come back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    /// The screen does not come back without it.
    Needed,
    /// Nobody would miss it, such as the month a calendar was turned to: when it does not fit it is left out, and the
    /// screen comes back all the same.
    Light,
    /// It starts from a suggestion that moves by itself, such as today. What counts is whether somebody chose.
    OverSuggestion,
}

/// How one signal is written down.
#[derive(Clone)]
pub(crate) struct Kept {
    write: Rc<Write>,
    /// Stands for what the hook made it with, which is what the screen starts from.
    pub(crate) initial: u64,
    /// The tree in which it was asked for last. The first who asks in a tree says how it is written.
    pub(crate) tree: u32,
    pub(crate) is_light: bool,
    is_over: bool,
}

pub(crate) fn stands_for(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl Kept {
    pub(crate) fn new<T: 'static>(starts_as: &T, tree: u32, save: impl Fn(&T) -> String + 'static, way: Way) -> Self {
        let initial = stands_for(&save(starts_as));
        let write: Rc<Write> = Rc::new(move |value| value.downcast_ref::<T>().map(&save));
        Self { write, initial, tree, is_light: way == Way::Light, is_over: way == Way::OverSuggestion }
    }

    pub(crate) fn text(&self, value: &dyn Any) -> Option<String> {
        (self.write)(value)
    }

    /// Whether `value` is something else than the screen starts from.
    pub(crate) fn is_touched(&self, value: &dyn Any, is_written: bool) -> bool {
        if self.is_over { is_written } else { self.text(value).is_some_and(|text| stands_for(&text) != self.initial) }
    }

    /// The value as it has to be saved. One that nobody touched is saved as what it starts from.
    pub(crate) fn saved(&self, value: &dyn Any, is_written: bool) -> Option<SavedValue> {
        let text = self.text(value)?;
        let text = if self.is_over { is_written.then_some(text) } else { Some(text).filter(|text| stands_for(text) != self.initial) };
        Some(SavedValue { initial: self.initial, text, is_light: self.is_light })
    }
}

/// What a signal held if somebody had touched it, and what it had started from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SavedValue {
    pub(crate) initial: u64,
    pub(crate) text: Option<String>,
    is_light: bool,
}

impl SavedValue {
    /// Whether somebody would miss it.
    pub(crate) fn is_touched(&self) -> bool {
        self.text.is_some() && !self.is_light
    }

    fn size(&self) -> usize {
        self.text.as_ref().map_or(0, String::len) + 50
    }
}

/// Of so many children of one list, those that nobody touched are written down too, so that the screen can tell that one
/// of them starts from something else. Of a longer list only those that hold something.
const MOST_UNTOUCHED: usize = 100;

/// What was kept of one scope: a screen, or what is around the screens.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SavedScope {
    /// Whether it is a screen, which comes back whole or not at all.
    pub(crate) is_screen: bool,
    /// It could not be kept whole, so it starts afresh and says so.
    pub(crate) starts_afresh: bool,
    /// It is what is around the screens of a router, whether or not one of them has anything to keep.
    pub(crate) is_around: bool,
    /// By the place of the hook that made the signal ([`Scope::made_signal`](crate::scope::Scope::made_signal)).
    pub(crate) values: BTreeMap<u64, SavedValue>,
    /// How far its scrollers are scrolled, by the order they were made in.
    pub(crate) scrolls: BTreeMap<u32, (f32, f32)>,
    /// By the container they are in and their key there.
    pub(crate) children: BTreeMap<(u64, String), SavedScope>,
    /// How many lists each line made that has something in one of them.
    pub(crate) lists: BTreeMap<u64, u32>,
}

impl SavedScope {
    /// In the place of one that cannot be kept whole.
    pub(crate) fn afresh(is_screen: bool) -> Self {
        Self { is_screen, starts_afresh: true, ..Self::default() }
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.starts_afresh && self.values.is_empty() && self.scrolls.is_empty() && self.children.is_empty()
    }

    /// Whether somebody would miss something of it.
    pub(crate) fn is_touched(&self) -> bool {
        self.starts_afresh || self.values.values().any(SavedValue::is_touched) || self.children.values().any(Self::is_touched)
    }

    /// Leaves out what is only there to compare with, where there is nothing that it could spoil.
    pub(crate) fn tidy(&mut self, is_whole: bool) {
        if is_whole && !self.is_touched() {
            self.values.retain(|_, value| value.text.is_some());
            self.children.retain(|_, child| { child.tidy(true); !child.is_empty() });
            self.lists.clear();
            return;
        }
        let mut untouched = BTreeMap::<u64, usize>::new();
        for ((list, _), _) in self.children.iter().filter(|(_, child)| !child.is_touched()) {
            *untouched.entry(*list).or_default() += 1;
        }
        self.children.retain(|(list, _), child| {
            if !child.is_touched() && untouched[list] > MOST_UNTOUCHED {
                child.tidy(true);
            }
            !child.is_empty()
        });
    }

    /// The screens in it that hold something, by what [`stands_for`] their names.
    pub(crate) fn touched_screens(&self, into: &mut BTreeSet<u64>) {
        for ((_, name), child) in &self.children {
            if child.is_screen && child.is_touched() && into.len() < MOST_LOST {
                into.insert(stands_for(name));
            }
            child.touched_screens(into);
        }
    }

    /// Whether its children are screens. Then it is what is around them, and its own values are independent.
    pub(crate) fn has_screens(&self) -> bool {
        self.is_around || self.children.values().any(|child| child.is_screen || child.has_screens())
    }

    /// How much it takes, about.
    fn size(&self) -> usize {
        let values: usize = self.values.values().map(SavedValue::size).sum();
        let children: usize = self.children.iter().map(|((_, key), child)| key.len() + 30 + child.size()).sum();
        values + children + self.scrolls.len() * 40 + 20
    }

    /// What can be left out, each with its size. What somebody typed on a screen is one part, and without a router the
    /// app is one screen. What is around the screens of a router is no form: there the values and each list go alone.
    fn parts(&self) -> Vec<(usize, Part)> {
        if !self.has_screens() {
            return if self.starts_afresh { Vec::new() } else { vec![(self.size(), Part::All)] };
        }
        let mut parts = Vec::new();
        let own: usize = self.values.values().map(SavedValue::size).sum();
        if own > 0 {
            parts.push((own, Part::Values));
        }
        let mut groups = BTreeMap::<u64, usize>::new();
        for ((container, key), child) in &self.children {
            if child.is_screen {
                // One that is left out already has nothing more to give.
                if !child.starts_afresh {
                    parts.push((key.len() + child.size(), Part::Screen(*container, key.clone())));
                }
            } else if child.has_screens() {
                let inside = child.parts().into_iter();
                parts.extend(inside.map(|(size, part)| (size, Part::Inside(*container, key.clone(), Box::new(part)))));
            } else {
                *groups.entry(*container).or_default() += child.size();
            }
        }
        parts.extend(groups.into_iter().map(|(container, size)| (size, Part::Children(container))));
        parts
    }

    fn leave_out(&mut self, part: &Part) {
        match part {
            Part::All => *self = Self::afresh(self.is_screen),
            Part::Values => self.values.clear(),
            Part::Children(container) => self.children.retain(|(at, _), child| at != container || child.has_screens()),
            Part::Screen(container, key) => {
                self.children.insert((*container, key.clone()), Self::afresh(true));
            }
            Part::Inside(container, key, part) => {
                if let Some(child) = self.children.get_mut(&(*container, key.clone())) {
                    child.leave_out(part);
                }
            }
        }
        self.starts_afresh |= matches!(part, Part::Values | Part::Children(_));
    }

    /// What stays when every part is left out: the names of the screens that held something.
    fn names_only(&self) -> Self {
        let children = self.children.iter().filter_map(|(at, child)| {
            let names = if child.is_screen { Self::afresh(true) } else { child.names_only() };
            (child.is_screen || child.has_screens()).then(|| (at.clone(), names))
        });
        Self { is_screen: self.is_screen, is_around: self.is_around, children: children.collect(), ..Self::default() }
    }

    /// Leaves out what nobody would miss: what a component keeps for itself, and how far something is scrolled. What
    /// somebody typed stays, and so does what it is compared with. Whether there was anything.
    fn leave_light(&mut self) -> bool {
        let before = self.values.len() + self.scrolls.len();
        self.values.retain(|_, value| !value.is_light);
        let mut is_less = self.values.len() < before;
        self.scrolls.clear();
        self.children.retain(|_, child| {
            is_less |= child.leave_light();
            !child.is_empty()
        });
        is_less
    }
}

/// What was too much to keep while the app did not run: see [`Runtime::left_out`](crate::Runtime::left_out). The names are
/// for whoever writes the app, and not for who uses it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LeftOut {
    /// The store that is persisted under this key.
    Store(String),
    /// All of a screen: the one of this name, or `None` for the only one of an app without a router, and for every
    /// screen of an app when their names alone are too much. The screen says so itself, with
    /// [`started_afresh`](crate::UiContext::started_afresh).
    Screen(Option<String>),
    /// What is on no screen, or what nobody would miss, such as how far a list was scrolled.
    Other(String),
}

impl Restore for LeftOut {
    fn save(&self) -> String {
        match self {
            Self::Store(key) => format!("s{key}"),
            Self::Screen(name) => format!("c{}", name.save()),
            Self::Other(what) => format!("o{what}"),
        }
    }
    fn restore(saved: &str) -> Option<Self> {
        let text = saved.get(1..)?;
        match saved.as_bytes()[0] {
            b's' => Some(Self::Store(text.to_owned())),
            b'c' => Restore::restore(text).map(Self::Screen),
            b'o' => Some(Self::Other(text.to_owned())),
            _ => None,
        }
    }
}

/// A part of a [`SavedScope`] that can be left out.
enum Part {
    All,
    Values,
    Children(u64),
    Screen(u64, String),
    Inside(u64, String, Box<Part>),
}

impl Part {
    fn what(&self) -> LeftOut {
        match self {
            Self::All => LeftOut::Screen(None),
            Self::Values => LeftOut::Other("values outside of the screens".to_owned()),
            Self::Children(_) => LeftOut::Other("a list outside of the screens".to_owned()),
            Self::Screen(_, name) => LeftOut::Screen(Some(name.clone())),
            Self::Inside(_, _, part) => part.what(),
        }
    }
}

/// Leaves out of `stores` and `screens` what is too much. The answer names it. What nobody would miss goes first, where
/// that is enough; then the largest store or screen, one by one. What somebody typed on a screen goes together. A screen that
/// leaves nothing behind in `screens` that could say so is added to `lost`.
pub(crate) fn fit(stores: &mut BTreeMap<String, String>, screens: &mut SavedScope, lost: &mut BTreeSet<u64>) -> Vec<LeftOut> {
    let length = |gone: &[LeftOut]| gone.iter().map(|what| what.save().len() + 8).sum::<usize>();
    let (mut gone_stores, mut gone_screens) = (Vec::new(), Vec::new());
    loop {
        let written = screens.save().len();
        let kept: usize = stores.iter().map(|(key, text)| key.len() + text.len() + 8).sum();
        let too_much =
            (written + kept + lost.len() * 24 + length(&gone_stores) + length(&gone_screens)).saturating_sub(MOST_BYTES);
        if too_much == 0 {
            break;
        }
        // The names stay, and are in the answer once more. Where that is too much no screen is kept, which is no fault of the
        // stores.
        if 2 * screens.names_only().save().len() > MOST_BYTES {
            screens.touched_screens(lost);
            *screens = SavedScope { is_around: true, ..SavedScope::afresh(false) };
            gone_screens = vec![LeftOut::Screen(None)];
            continue;
        }
        let mut needed = screens.clone();
        let light = if needed.leave_light() { written - needed.save().len() } else { 0 };
        if light >= too_much {
            *screens = needed;
            gone_screens.push(LeftOut::Other("what nobody would miss".to_owned()));
            break;
        }
        // The sizes are estimates, and so large that the loop comes back here before it leaves out one too many.
        let mut may_be = too_much;
        // At least one each time, so that this comes to an end whatever the sizes say.
        loop {
            let store = stores.iter().max_by_key(|(_, text)| text.len()).map(|(key, text)| (text.len(), key.clone()));
            match (store, screens.parts().into_iter().max_by_key(|(size, _)| *size)) {
                (Some((size, key)), part) if part.as_ref().is_none_or(|(other, _)| *other <= size) => {
                    stores.remove(&key);
                    gone_stores.push(LeftOut::Store(key));
                    may_be = may_be.saturating_sub(2 * size + 100);
                }
                (_, Some((size, part))) => {
                    screens.leave_out(&part);
                    gone_screens.push(part.what());
                    may_be = may_be.saturating_sub(2 * size);
                }
                // The names of the stores alone. The app has written them down itself.
                _ => return gone_stores.into_iter().chain(gone_screens).collect(),
            }
            if may_be <= light {
                break;
            }
        }
    }
    gone_stores.append(&mut gone_screens);
    gone_stores
}

impl Restore for SavedValue {
    fn save(&self) -> String {
        vec![self.initial.save(), self.is_light.save(), self.text.save()].save()
    }
    fn restore(saved: &str) -> Option<Self> {
        let parts = Vec::<String>::restore(saved)?;
        let [initial, is_light, text] = parts.as_slice() else { return None };
        Some(Self { initial: u64::restore(initial)?, is_light: bool::restore(is_light)?, text: Restore::restore(text)? })
    }
}

fn save_map<K: Restore + Clone, V: Restore + Clone>(map: &BTreeMap<K, V>) -> String {
    let mut out = String::new();
    for (key, value) in map {
        put(&mut out, &vec![key.save(), value.save()].save());
    }
    out
}

fn restore_map<K: Restore + Ord, V: Restore>(saved: &str) -> Option<BTreeMap<K, V>> {
    Some(Vec::<(K, V)>::restore(saved)?.into_iter().collect())
}

impl Restore for SavedScope {
    fn save(&self) -> String {
        let what = ((self.is_screen, self.starts_afresh), self.is_around).save();
        vec![what, save_map(&self.values), save_map(&self.scrolls), save_map(&self.children), save_map(&self.lists)].save()
    }
    fn restore(mut saved: &str) -> Option<Self> {
        let saved = &mut saved;
        let ((is_screen, starts_afresh), is_around) = Restore::restore(take(saved)?)?;
        Some(Self {
            is_screen,
            starts_afresh,
            is_around,
            values: restore_map(take(saved)?)?,
            scrolls: restore_map(take(saved)?)?,
            children: restore_map(take(saved)?)?,
            lists: restore_map(take(saved)?)?,
        })
    }
}

/// Scrollers to move once their content is laid out: which, and where to.
pub(crate) type ScrollBacks = Vec<(NodeId, f32, f32)>;

/// The text of a key of [`UiContext::keyed`](crate::UiContext::keyed), when it is of a type that has one. What is under
/// another key is not kept, unless it says what it is ([`UiContext::restore_screen`](crate::UiContext::restore_screen)).
pub(crate) fn key_text(key: &dyn Any) -> Option<String> {
    macro_rules! first_of {
        ($($t:ty),*) => { None$(.or_else(|| key.downcast_ref::<$t>().map(Restore::save)))* };
    }
    let text = key.downcast_ref::<&'static str>().map(|key| (*key).to_owned());
    text.or_else(|| first_of!(String, u32, usize, u64, i32, i64, u8, u16, bool, (u32, u32), Option<u32>))
}

/// Tells one build of the app from the next: the hooks of a screen are counted, and another build may count others.
/// Where the program lies and when it was written, which an update changes. Empty when that cannot be told, and then
/// nothing on a screen is put back.
pub(crate) fn this_build() -> String {
    #[cfg(target_os = "android")]
    let program = library_with(this_build as fn() -> String as usize);
    #[cfg(not(target_os = "android"))]
    let program = if cfg!(target_family = "wasm") { None } else { std::env::current_exe().ok() };
    let written = |path: &std::path::PathBuf| {
        let file = std::fs::metadata(path).ok()?;
        let since = file.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
        // Not the path: iOS moves the container of an app.
        Some(format!("{}-{}", file.len(), since.as_nanos()))
    };
    program.as_ref().and_then(written).unwrap_or_default()
}

/// The file that is mapped at `address`: the app's library, or the package it is in. The program itself is Android's.
#[cfg(target_os = "android")]
fn library_with(address: usize) -> Option<std::path::PathBuf> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    maps.lines().find_map(|line| {
        let (start, rest) = line.split_once('-')?;
        let (end, _) = rest.split_once(' ')?;
        let (start, end) = (usize::from_str_radix(start, 16).ok()?, usize::from_str_radix(end, 16).ok()?);
        (start..end).contains(&address).then(|| line.find('/').map(|at| line[at..].into())).flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T: Restore + PartialEq + std::fmt::Debug>(value: T) {
        assert_eq!(T::restore(&value.save()), Some(value));
    }

    #[test]
    fn what_is_written_down_is_read_again() {
        round_trip(-7_i64);
        round_trip(0.1_f32);
        round_trip('λ');
        round_trip(String::from("multi:line\nand 12:colons"));
        round_trip(Some(String::from("-")));
        round_trip(None::<u8>);
        round_trip(vec![String::from("a:b"), String::new(), String::from("ünï")]);
        round_trip((3_u32, vec![(1_u8, true)]));
        for damaged in ["", "9:short", "1:a", "1:11:21:3", "é:1"] {
            assert_eq!(<(u8, u8)>::restore(damaged), None, "{damaged}");
        }
    }

    fn page(text: &str) -> SavedScope {
        SavedScope {
            values: BTreeMap::from([(7, SavedValue { initial: 1, text: Some(text.to_owned()), is_light: false })]),
            scrolls: BTreeMap::from([(0, (0.0, 120.5))]),
            ..SavedScope::default()
        }
    }

    #[test]
    fn a_tree_of_screens_is_written_down_and_read_again() {
        let mut root = page("root");
        root.children.insert((1, "a:b".into()), page("wörd"));
        root.children.insert((2, String::new()), page(""));
        round_trip(root);
    }

    fn screen_of(name: &str) -> LeftOut {
        LeftOut::Screen(Some(name.to_owned()))
    }

    #[test]
    fn what_was_left_out_is_read_again() {
        let all = [LeftOut::Store("screen 1".into()), screen_of("-"), LeftOut::Screen(None), LeftOut::Other(String::new())].to_vec();
        assert_eq!(Restore::restore(&all.save()), Some(all));
        assert_eq!((LeftOut::restore(""), LeftOut::restore("x1")), (None, None));
    }

    /// Three screens with this much text each, and one store.
    fn app(screens: [usize; 3], store: usize) -> (BTreeMap<String, String>, SavedScope) {
        let mut root = page("root");
        for (n, size) in screens.into_iter().enumerate() {
            root.children.insert((1, n.to_string()), SavedScope { is_screen: true, ..page(&"x".repeat(size)) });
        }
        (BTreeMap::from([("cart".to_owned(), "x".repeat(store))]), root)
    }

    #[test]
    fn what_is_largest_goes_first_and_nothing_else() {
        let (mut stores, mut screens) = app([10, MOST_BYTES, 20], 30);
        assert_eq!(fit(&mut stores, &mut screens, &mut BTreeSet::new()), [screen_of("1")]);
        assert_eq!(screens.children[&(1, "1".to_owned())], SavedScope::afresh(true), "it says that it was there");
        assert_eq!((stores.len(), screens.children[&(1, "2".to_owned())].values.len()), (1, 1));

        let (mut stores, mut screens) = app([10, 20, 30], 2_000_000);
        assert_eq!(fit(&mut stores, &mut screens, &mut BTreeSet::new()), [LeftOut::Store("cart".into())]);
        assert!(!screens.starts_afresh && screens.children.values().all(|screen| !screen.starts_afresh));

        let (mut stores, mut screens) = app([10, 20, 30], 40);
        let before = screens.clone();
        assert!(fit(&mut stores, &mut screens, &mut BTreeSet::new()).is_empty() && screens == before, "it fits");
    }

    /// Ten thousand rows beside a field that somebody typed in.
    fn rows(is_light: bool) -> SavedScope {
        let mut root = page("typed");
        for row in 0..10_000 {
            let mut kept = page("true");
            kept.values.values_mut().for_each(|value| value.is_light = is_light);
            root.children.insert((1, row.to_string()), kept);
        }
        root
    }

    #[test]
    fn ten_thousand_rows_that_nobody_would_miss_do_not_cost_the_fields_beside_them() {
        let mut root = rows(true);
        assert_eq!(fit(&mut BTreeMap::new(), &mut root, &mut BTreeSet::new()), [LeftOut::Other("what nobody would miss".into())]);
        assert_eq!((root.values.len(), root.children.len()), (1, 0));
        assert!(!root.starts_afresh, "all that somebody typed is there");
    }

    #[test]
    fn what_somebody_typed_on_a_screen_goes_together() {
        // Without a router the app is one screen.
        let mut root = rows(false);
        let mut stores = BTreeMap::from([("cart".to_owned(), "x".repeat(100))]);
        assert_eq!(fit(&mut stores, &mut root, &mut BTreeSet::new()), [LeftOut::Screen(None)]);
        assert_eq!((root, stores.len()), (SavedScope::afresh(false), 1));

        let mut around = page("around");
        around.children.insert((2, "form".to_owned()), SavedScope { is_screen: true, ..rows(false) });
        around.children.insert((2, "other".to_owned()), SavedScope { is_screen: true, ..page("typed") });
        assert_eq!(fit(&mut BTreeMap::new(), &mut around, &mut BTreeSet::new()), [screen_of("form")]);
        assert_eq!(around.children[&(2, "form".to_owned())], SavedScope::afresh(true));
        assert!(around.children[&(2, "other".to_owned())].is_touched() && !around.starts_afresh);
    }

    #[test]
    fn what_nobody_would_miss_stays_when_it_would_not_help() {
        let (mut stores, mut screens) = app([10, 20, 30], 2_000_000);
        let before = screens.clone();
        assert_eq!(fit(&mut stores, &mut screens, &mut BTreeSet::new()), [LeftOut::Store("cart".into())]);
        assert!(screens == before, "how far each is scrolled is still there");
    }

    /// Screens of these names, each with something in it, and a small store beside them.
    fn too_many_names(names: impl Iterator<Item = String> + Clone) {
        let told: BTreeSet<u64> = names.clone().map(|name| stands_for(&name)).take(MOST_LOST).collect();
        let screen = || SavedScope { is_screen: true, ..page("typed") };
        let children = names.map(|name| ((1, name), screen())).collect();
        let mut root = SavedScope { is_around: true, children, ..SavedScope::default() };
        let mut stores = BTreeMap::from([("cart".to_owned(), "x".repeat(1000))]);
        let mut lost = BTreeSet::new();
        assert_eq!(fit(&mut stores, &mut root, &mut lost), [LeftOut::Screen(None)]);
        assert_eq!((root, stores.len()), (SavedScope { is_around: true, ..SavedScope::afresh(false) }, 1));
        assert_eq!(lost, told, "each of them can say it");
    }

    /// A screen that is left out keeps its name. That was the largest thing there, and was left out again, for ever.
    #[test]
    fn a_screen_that_is_left_out_is_not_left_out_again() {
        let mut root = SavedScope { is_around: true, ..SavedScope::default() };
        root.children.insert((1, "n".repeat(400)), SavedScope { is_screen: true, ..page("typed") });
        let mut stores: BTreeMap<_, _> = (0..1000).map(|n| (format!("store {n}"), "x".repeat(300))).collect();
        let gone = fit(&mut stores, &mut root, &mut BTreeSet::new());
        assert_eq!(gone.len(), 1001 - stores.len(), "{gone:?}");
        assert_eq!(gone.iter().filter(|what| matches!(what, LeftOut::Screen(_))).count(), 1);
        assert!((600..=640).contains(&stores.len()), "{} of the stores fit", stores.len());
    }

    #[test]
    fn many_names_that_are_too_much_come_to_an_end() {
        too_many_names((0..1500).map(|n| format!("{n:0>200}")));
    }

    #[test]
    fn one_name_that_is_too_much_comes_to_an_end() {
        too_many_names(std::iter::once("n".repeat(MOST_BYTES + 1)));
    }

    #[test]
    fn a_build_knows_itself() {
        assert!(!this_build().is_empty());
        assert_eq!(this_build(), this_build());
    }
}
