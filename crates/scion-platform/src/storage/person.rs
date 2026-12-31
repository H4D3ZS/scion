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
/// Beside the mark: which state a start has used, until the app has left the screen again.
const USED: &str = "scion-used";

/// Clears everything that belongs to the person who used the app, and starts it over. Call it in the one place where the
/// app signs somebody out, after it has deleted what it keeps itself. See [`scion_core::account`].
///
/// It is good in every process, also in one that a push or a background task has started and that never builds a screen:
/// what iOS and Android still hold of the last person's screens is nobody's from here on. `left` names "the screens" there,
/// because there is no app on that thread to start over.
///
/// ```
/// for left in scion_platform::signed_out().left {
///     eprintln!("{} is still on this phone: {}", left.what, left.why.message());
/// }
/// ```
pub fn signed_out() -> scion_core::SignedOut {
    // Here and not where a host starts: there are several ways to start a process, and there will be more.
    Person::of_this_app().install();
    scion_core::signed_out()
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
        // The app is well, so what it was built from may come again, should it be the same.
        let _ = self.disk.remove(&self.used());
        self.read().map(|mark| state.insert(KEY, mark)).is_some()
    }

    /// Whether `state` was left by the person who uses the app now. It says nothing about whether a start has used it,
    /// so a host takes [`Self::take`]; this is for whoever only asks whose it is.
    #[must_use]
    pub fn is_theirs(&self, state: &StateSnapshot) -> bool {
        self.read().is_some_and(|mark| state.get(KEY) == Some(mark.as_str()))
    }

    /// `state`, if it was left by the person who uses the app now and no start has used it. From here on one has.
    #[must_use]
    pub fn take(&self, state: StateSnapshot) -> Option<StateSnapshot> {
        self.is_theirs(&state).then_some(())?;
        let mut hasher = DefaultHasher::new();
        hasher.write(&state.to_bytes());
        let name = format!("{:016x}", hasher.finish());
        if self.disk.read(&self.used()).is_ok_and(|used| used == name.as_bytes()) {
            return None;
        }
        // On a full disk the user has their screens all the same.
        let _ = self.disk.replace(&self.used(), name.as_bytes());
        Some(state)
    }

    fn used(&self) -> PathBuf {
        self.file.with_file_name(USED)
    }

    /// Empty while nobody has ever signed out. `None` when the file is there and cannot be read.
    fn read(&self) -> Option<String> {
        match self.disk.read(&self.file) {
            Ok(mark) => String::from_utf8(mark).ok(),
            Err(e) if e.kind() == ErrorKind::NotFound => Some(String::new()),
            Err(_) => None,
        }
    }

    fn another(&self) -> Result<(), Failure> {
        // The standard library's only source of randomness: each `RandomState` hashes differently.
        let mark = format!("{:016x}", RandomState::new().build_hasher().finish());
        self.disk.replace(&self.file, mark.as_bytes()).map_err(|e| {
            Failure::Failed(format!("the last person's screens could come back: {e}"))
        })
    }
}
