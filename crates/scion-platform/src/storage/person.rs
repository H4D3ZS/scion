//! Whose screens the system keeps. While an app does not run, iOS and Android hold what its user left on the screens
//! ([`Runtime::snapshot_state`](scion_core::Runtime::snapshot_state)). After a sign-out they go on holding it until the
//! app leaves the screen again, and no call takes it back for certain. So each state carries a mark, a sign-out makes a
//! new one ([`scion_core::signed_out`]), and a state with another mark is not used.
//!
//! A state is also used once only. An app that ends itself while it is built from one, or right after, would be given the
//! same one by the next start: iOS writes down that a scene has none any more when the app is up, which it never is.
//!
//! For a platform host.

use std::hash::{BuildHasher, DefaultHasher, Hasher, RandomState};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::Arc;

use scion_core::{Failure, StateSnapshot};

use super::disk::{self, Disk};

const FILE: &str = "scion-person";
const KEY: &str = "scion:person";

/// What is in the file: the mark in the first line, and a line for each thing that is noted beside it. All of it is written at
/// once, so that no end of the process leaves one without the other.
#[derive(Clone, Default, PartialEq)]
struct Notes {
    /// Empty while nobody has ever signed out.
    mark: String,
    /// Which state a start has used, until the app has left the screen again.
    used: Option<String>,
    /// That start was not in front any more when it ended.
    ///
    /// It stands beside `used` and does not take its place. Android hands the same state over again after a crash, and `used`
    /// is all that keeps an app which crashes on it from doing so at every start.
    has_left_the_front: bool,
    /// Lines of another version of the framework, which stay.
    others: Vec<String>,
}

impl Notes {
    const USED: &str = "used ";
    const LEFT: &str = "left the front";

    fn read(text: &str) -> Self {
        let mut lines = text.lines();
        let mut notes = Self { mark: lines.next().unwrap_or_default().to_owned(), ..Self::default() };
        for line in lines {
            match line.strip_prefix(Self::USED) {
                Some(used) => notes.used = Some(used.to_owned()),
                None if line == Self::LEFT => notes.has_left_the_front = true,
                None => notes.others.push(line.to_owned()),
            }
        }
        notes
    }

    fn text(&self) -> String {
        let used = self.used.iter().map(|used| format!("{}{used}", Self::USED));
        let left = self.has_left_the_front.then(|| Self::LEFT.to_owned());
        [self.mark.clone()].into_iter().chain(used).chain(left).chain(self.others.iter().cloned()).collect::<Vec<_>>().join("\n")
    }
}

/// Clears everything that belongs to the person who used the app, and starts it over. Call it in the one place where the
/// app signs somebody out, after it has deleted what it keeps itself. See [`scion_core::account`].
///
/// It is good in every process, also in one that a push or a background task has started and that never builds a screen:
/// what iOS and Android still hold of the last person's screens is nobody's from here on. `left` names "the screens" there,
/// because there is no app on that thread to start over: what the app names with `cx.forgets` is cleared when it is next built,
/// before anybody can type. [`may_hold_former_data`](crate::may_hold_former_data) says whether that is still to come, or did not
/// work.
///
/// ```
/// for left in scion_platform::signed_out().left {
///     eprintln!("{} is still on this phone: {}", left.what, left.why.message());
/// }
/// ```
pub fn signed_out() -> scion_core::SignedOut {
    install_of_this_app();
    super::owed::sign_out()
}

/// Here and not where a host starts: there are several ways to start a process, and there will be more.
pub(super) fn install_of_this_app() {
    Person::of_this_app().install();
}

/// The mark of the person who uses the app now, in a file of its own.
#[derive(Clone)]
pub struct Person {
    disk: Arc<dyn Disk>,
    file: PathBuf,
}

impl Person {
    /// The one of this app.
    #[must_use]
    pub fn of_this_app() -> Self {
        Self::on(disk::installed(), super::app_data_path(FILE))
    }

    /// One in `file` on a disk of your own, for a test.
    #[must_use]
    pub fn on(disk: Arc<dyn Disk>, file: impl Into<PathBuf>) -> Self {
        Self { disk, file: file.into() }
    }

    /// Has a sign-out make a new mark. Before the app is built.
    pub fn install(&self) {
        let person = self.clone();
        scion_core::forgets(scion_core::SCREENS_OF_THE_SYSTEM, move || person.another());
    }

    /// Puts the mark into `state`. `false` when it cannot be read: such a state could be anybody's, so do not keep it.
    #[must_use]
    pub fn mark(&self, state: &mut StateSnapshot) -> bool {
        let Some(mut notes) = self.read() else { return false };
        state.insert(KEY, notes.mark.clone());
        // The app is well, so what it was built from may come again, should it be the same.
        if notes.used.take().is_some() {
            notes.has_left_the_front = false;
            let _ = self.write(&notes);
        }
        true
    }

    /// Whether `state` was left by the person who uses the app now. It says nothing about whether a start has used it,
    /// so a host takes [`Self::take`]; this is for whoever only asks whose it is.
    #[must_use]
    pub fn is_theirs(&self, state: &StateSnapshot) -> bool {
        self.read().is_some_and(|notes| state.get(KEY) == Some(notes.mark.as_str()))
    }

    /// `state`, if it was left by the person who uses the app now and no start has used it. From here on one has.
    #[must_use]
    pub fn take(&self, state: StateSnapshot) -> Option<StateSnapshot> {
        let mut notes = self.read().filter(|notes| state.get(KEY) == Some(notes.mark.as_str()))?;
        let mut hasher = DefaultHasher::new();
        hasher.write(&state.to_bytes());
        let name = Some(format!("{:016x}", hasher.finish()));
        if notes.used == name {
            return None;
        }
        (notes.used, notes.has_left_the_front) = (name, false);
        // On a full disk the user has their screens all the same.
        let _ = self.write(&notes);
        Some(state)
    }

    /// Notes that the app is not in front any more. A host calls it in a start that was given a state, the first time
    /// that happens: it is the last moment before the user can close the app.
    pub fn left_the_front(&self) {
        let _ = self.note_that_it_left();
    }

    /// Whether the last start was given a state and ended while it was in front: see
    /// [`Runtime::last_start_did_not_leave`](scion_core::Runtime::last_start_did_not_leave). It answers `true` once. A
    /// host asks before [`Self::take`].
    #[must_use]
    pub fn last_start_did_not_leave(&self) -> bool {
        self.note_that_it_left()
    }

    /// Whether that is news.
    fn note_that_it_left(&self) -> bool {
        let Some(mut notes) = self.read().filter(|notes| notes.used.is_some() && !notes.has_left_the_front) else { return false };
        notes.has_left_the_front = true;
        // Where it cannot be written, a later start may say too much. There is no better place to note it.
        let _ = self.write(&notes);
        true
    }

    /// `None` when the file is there and cannot be read.
    fn read(&self) -> Option<Notes> {
        match self.disk.read(&self.file) {
            Ok(text) => String::from_utf8(text).ok().map(|text| Notes::read(&text)),
            Err(e) if e.kind() == ErrorKind::NotFound => Some(Notes::default()),
            Err(_) => None,
        }
    }

    fn write(&self, notes: &Notes) -> std::io::Result<()> {
        self.disk.replace(&self.file, notes.text().as_bytes())
    }

    fn another(&self) -> Result<(), Failure> {
        // The standard library's only source of randomness: each `RandomState` hashes differently.
        let mark = format!("{:016x}", RandomState::new().build_hasher().finish());
        // How the last person's app ended is nothing for the next one, so that goes in the same write.
        let others = self.read().map(|notes| notes.others).unwrap_or_default();
        self.write(&Notes { mark, others, ..Notes::default() }).map_err(|e| {
            Failure::Failed(format!("the last person's screens could come back: {e}"))
        })
    }
}
