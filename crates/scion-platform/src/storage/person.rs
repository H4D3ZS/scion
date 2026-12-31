//! Whose screens the system keeps. While an app does not run, iOS and Android hold what its user left on the screens
//! ([`Runtime::snapshot_state`](scion_core::Runtime::snapshot_state)). After a sign-out they go on holding it until the
//! app leaves the screen again, and no call takes it back for certain. So each state carries a mark, a sign-out makes a
//! new one ([`scion_core::signed_out`]), and a state with another mark is not used.
//!
//! For a platform host.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::Arc;

use scion_core::{Failure, StateSnapshot};

use super::disk::{self, Disk};

const FILE: &str = "scion-person";
const KEY: &str = "scion:person";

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
        scion_core::forgets("the screens the system keeps", move || person.another());
    }

    /// Puts the mark into `state`. `false` when it cannot be read: such a state could be anybody's, so do not keep it.
    #[must_use]
    pub fn mark(&self, state: &mut StateSnapshot) -> bool {
        self.read().map(|mark| state.insert(KEY, mark)).is_some()
    }

    /// Whether `state` was left by the person who uses the app now.
    #[must_use]
    pub fn left(&self, state: &StateSnapshot) -> bool {
        self.read().is_some_and(|mark| state.get(KEY) == Some(mark.as_str()))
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
