//! What the user left on a screen, kept while the app is not running.
//!
//! The system ends an app in the background without a word, and the user comes back expecting it as it was. A
//! host saves [`Runtime::snapshot_state`](crate::Runtime::snapshot_state) when the app leaves the screen and gives
//! it to [`Runtime::restore_state`](crate::Runtime::restore_state) before the app is built again.
//!
//! **What is kept is what the user put there**: the text of a field, a switch, a choice, an open sheet, how far a
//! page is scrolled, and the router's stacks. What the app worked out itself is worked out again. A value has its
//! place in the tree for a name (which screen, and which of its hooks), as in
//! [`Runtime::successor`](crate::Runtime::successor), and is only put back when that place is what it was:
//!
//! - the app is the same build,
//! - the screen called the same hooks before it, in the same order,
//! - the signal starts from the same value. A form about a record that has changed since starts from the record.
//!
//! It is put back as soon as its control is made, so what the builder computes from it afterwards is right. A screen
//! that is not open yet, such as one in another tab or behind a lock, finds its state when it is built.
//!
//! **A secret is never in it**: a field that masks its text or takes a password or a code, and any other marked
//! [`NodeBuilder::private`](crate::NodeBuilder::private).

use std::any::Any;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::id::NodeId;

/// The key of the screens in a [`StateSnapshot`](crate::StateSnapshot).
pub(crate) const SCREENS: &str = "scion:screens";
/// The key of the build that wrote it.
pub(crate) const BUILD: &str = "scion:build";

/// The key of the mark a host puts in, of the person who used the app. See [`crate::account`].
pub(crate) const PERSON: &str = "scion:person";

/// How much the screens may come to. Android passes the state of an app through a buffer of one megabyte that all of
/// its processes share, and ends an app that sends more.
const MOST_BYTES: usize = 200 * 1024;
/// What a single value may have when all of them are too much together.
const LONG_VALUE: usize = 8 * 1024;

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

/// How one signal is written down.
#[derive(Clone)]
pub(crate) struct Kept {
    write: Rc<Write>,
    /// What it held when it was first asked for, which is what the screen starts from.
    initial: String,
}

impl Kept {
    pub(crate) fn new<T: 'static>(starts_as: &T, save: impl Fn(&T) -> String + 'static) -> Self {
        Self { initial: save(starts_as), write: Rc::new(move |value| value.downcast_ref::<T>().map(&save)) }
    }

    /// The value as it has to be saved, or `None` when it is still what the screen starts from.
    pub(crate) fn saved(&self, value: &dyn Any) -> Option<SavedValue> {
        let text = (self.write)(value).filter(|text| *text != self.initial)?;
        Some(SavedValue { initial: self.initial.clone(), text })
    }

    /// The text to put back, if the screen starts from where it started then.
    pub(crate) fn restored(&self, saved: SavedValue) -> Option<String> {
        (saved.initial == self.initial).then_some(saved.text)
    }
}

/// What a signal held, and what it had started from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SavedValue {
    initial: String,
    text: String,
}

/// What was kept of one scope: a screen, or what is around the screens.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SavedScope {
    /// By the place of the hook that made the signal ([`Scope::made_signal`](crate::scope::Scope::made_signal)).
    pub(crate) values: BTreeMap<u64, SavedValue>,
    /// How far its scrollers are scrolled, by the order they were made in.
    pub(crate) scrolls: BTreeMap<u32, (f32, f32)>,
    /// By the container they are in and their key there.
    pub(crate) children: BTreeMap<(u32, String), SavedScope>,
}

impl SavedScope {
    pub(crate) fn is_empty(&self) -> bool {
        self.values.is_empty() && self.scrolls.is_empty() && self.children.is_empty()
    }

    fn drop_long_values(&mut self) {
        self.values.retain(|_, value| value.text.len() <= LONG_VALUE);
        self.children.values_mut().for_each(Self::drop_long_values);
    }

    /// As text, without the longest values when it would be too much. `None` when it still is.
    pub(crate) fn to_text(&self) -> Option<String> {
        let text = self.save();
        if text.len() <= MOST_BYTES {
            return Some(text);
        }
        let mut short = self.clone();
        short.drop_long_values();
        Some(short.save()).filter(|text| text.len() <= MOST_BYTES)
    }
}

impl Restore for SavedValue {
    fn save(&self) -> String {
        vec![self.initial.clone(), self.text.clone()].save()
    }
    fn restore(saved: &str) -> Option<Self> {
        let (initial, text) = Restore::restore(saved)?;
        Some(Self { initial, text })
    }
}

fn save_map<K: Restore + Clone, V: Restore + Clone>(map: &BTreeMap<K, V>) -> String {
    map.iter().map(|(key, value)| (key.clone(), value.clone())).collect::<Vec<_>>().save()
}

fn restore_map<K: Restore + Ord, V: Restore>(saved: &str) -> Option<BTreeMap<K, V>> {
    Some(Vec::<(K, V)>::restore(saved)?.into_iter().collect())
}

impl Restore for SavedScope {
    fn save(&self) -> String {
        vec![save_map(&self.values), save_map(&self.scrolls), save_map(&self.children)].save()
    }
    fn restore(mut saved: &str) -> Option<Self> {
        let saved = &mut saved;
        Some(Self {
            values: restore_map(take(saved)?)?,
            scrolls: restore_map(take(saved)?)?,
            children: restore_map(take(saved)?)?,
        })
    }
}

/// Scrollers to move once their content is laid out: which, and where to.
pub(crate) type ScrollBacks = Vec<(NodeId, f32, f32)>;

/// The text of a key of [`UiContext::keyed`](crate::UiContext::keyed), when it is of a type that has one. What is under
/// another key is not kept, unless it says what it is ([`UiContext::restore_key`](crate::UiContext::restore_key)).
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
            values: BTreeMap::from([(7, SavedValue { initial: String::new(), text: text.to_owned() })]),
            scrolls: BTreeMap::from([(0, (0.0, 120.5))]),
            children: BTreeMap::new(),
        }
    }

    #[test]
    fn a_tree_of_screens_is_written_down_and_read_again() {
        let mut root = page("root");
        root.children.insert((1, "a:b".into()), page("wörd"));
        root.children.insert((2, String::new()), page(""));
        round_trip(root);
    }

    #[test]
    fn a_novel_in_one_field_does_not_cost_the_others() {
        let mut root = page("kept");
        root.children.insert((1, "novel".into()), page(&"x".repeat(MOST_BYTES)));
        let saved = SavedScope::restore(&root.to_text().unwrap()).unwrap();
        assert_eq!(saved.values, root.values);
        assert!(saved.children[&(1, "novel".to_owned())].values.is_empty());

        for n in 0..100 {
            root.children.insert((2, n.to_string()), page(&"x".repeat(LONG_VALUE)));
        }
        assert_eq!(root.to_text(), None);
    }

    #[test]
    fn a_build_knows_itself() {
        assert!(!this_build().is_empty());
        assert_eq!(this_build(), this_build());
    }
}
