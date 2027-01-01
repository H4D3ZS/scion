//! A sign-out that is not finished. A push or a background task can sign somebody out in a process that has built no screen, and
//! what the app names with `cx.forgets` cannot be cleared there. So a note on the disk says that it is owed, and the first start
//! that builds the app does it, before anybody can type ([`scion_core::finish_sign_out`]).
//!
//! **Once, and never later.** The next person can have signed in by then, and it would be their session that is deleted. So the
//! note is taken away first, and where that fails nothing is cleared. What stays then is a mark: [`may_hold_former_data`].

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use scion_core::{Failure, SCREENS, SignedOut};

use super::disk::{self, Disk};
#[cfg(feature = "sdk-notifications")]
use crate::sdk::push::{is_anybody, nobody};

/// The note. Its text is [`TOLD`] once whoever signed out has been told of everything but this.
const OWED: &str = "scion-sign-out-owed";
/// The mark that a sign-out was not finished, and that nobody will try again.
const TRIED: &str = "scion-sign-out-tried";
const BEGUN: &str = "begun";
const TOLD: &str = "told of the rest";

/// Whether the disk has to be asked at the next [`finish`]: once in a process, and after each sign-out that owes something.
static LOOK: AtomicBool = AtomicBool::new(true);
/// How many sign-outs are at work. The app does not start over in the middle of one.
static AT_WORK: AtomicUsize = AtomicUsize::new(0);
/// Whether somebody was signed in before the app's builder ran. What the builder says may come from what is still there.
static WAS_ANYBODY: Mutex<Option<bool>> = Mutex::new(None);

/// Whether this phone may still hold something of somebody who has signed out. Ask at any time, also before the app is built.
///
/// A sign-out clears what the app has named and answers what it could not. One that a push or a background task asks for has no
/// screen, so what is named with `cx.forgets` goes at the next start of the app. That is tried **once**: later somebody else may be
/// signed in, and nobody could tell whose it is. This is `true` from such a sign-out until that start has cleared it all, and if
/// that did not work until a later sign-out leaves nothing.
///
/// - It says *may* and never *is*: what was left may be gone by another way, or be written over by the next person.
/// - It does not say what. The log of that start does. What a sign-out could tell you itself is in [`SignedOut::left`], and not here.
/// - It is for the app and its support: offer to delete everything, or look at what you keep. The person who holds the phone is
///   not the one it is about, so do not tell them.
///
/// It is `true` too where the disk does not answer.
#[must_use]
pub fn may_hold_former_data() -> bool {
    Owed::of_this_app().is_anything_left()
}

/// An app without notifications names nobody, so nobody is known to be there.
#[cfg(not(feature = "sdk-notifications"))]
fn is_anybody() -> bool {
    false
}

#[cfg(not(feature = "sdk-notifications"))]
fn nobody() -> Result<(), Failure> {
    Ok(())
}

/// What [`super::person::signed_out`] does.
pub(super) fn sign_out() -> SignedOut {
    Owed::of_this_app().sign_out(true)
}

/// The same where another person is there already: what this one cannot clear is not owed, because it may be theirs by now.
#[cfg(feature = "sdk-notifications")]
pub(crate) fn sign_out_for_another() -> SignedOut {
    super::person::install_of_this_app();
    Owed::of_this_app().sign_out(false)
}

/// Host only: right before the builder of the app runs for the first time in an activity or a scene.
#[doc(hidden)]
pub fn app_is_about_to_be_built() {
    *WAS_ANYBODY.lock().unwrap_or_else(PoisonError::into_inner) = Some(is_anybody());
}

/// Host only: at the beginning of each frame, on the thread of the app, **before the events of that frame** and before the host asks
/// whether the app starts over. Clears what an earlier sign-out owes, if there is one. It costs one look at a flag.
#[doc(hidden)]
pub fn finish() {
    if !LOOK.load(Ordering::Acquire) || AT_WORK.load(Ordering::Acquire) > 0 || !scion_core::has_app() {
        return;
    }
    LOOK.store(false, Ordering::Release);
    let was_anybody = WAS_ANYBODY.lock().unwrap_or_else(PoisonError::into_inner).take();
    Owed::of_this_app().finish(was_anybody.unwrap_or_else(is_anybody));
}

fn is_none(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::NotFound | ErrorKind::Unsupported)
}

struct Owed {
    disk: Arc<dyn Disk>,
    owed: PathBuf,
    tried: PathBuf,
}

impl Owed {
    fn of_this_app() -> Self {
        Self { disk: disk::installed(), owed: super::app_data_path(OWED), tried: super::app_data_path(TRIED) }
    }

    fn is_anything_left(&self) -> bool {
        !self.is_absent(&self.owed) || !self.is_absent(&self.tried)
    }

    fn sign_out(&self, owes: bool) -> SignedOut {
        struct AtWork;
        impl Drop for AtWork {
            fn drop(&mut self) {
                AT_WORK.fetch_sub(1, Ordering::AcqRel);
            }
        }
        AT_WORK.fetch_add(1, Ordering::AcqRel);
        let _at_work = AtWork;

        if scion_core::has_app() {
            let done = scion_core::signed_out();
            if done.left.is_empty() {
                self.nothing_is_left();
            } else if !self.is_absent(&self.owed) {
                // What it owed has been tried now, and is in `left` if it is still there.
                self.only_tried();
            }
            return done;
        }
        // First of all: this process can end in the middle, and nobody else knows of it.
        let noted = if owes {
            self.disk.replace(&self.owed, BEGUN.as_bytes())
        } else {
            self.only_tried();
            Ok(())
        };
        let mut done = scion_core::signed_out();
        if owes && noted.is_ok() {
            // If this fails the mark stays when the rest is done, which says too much and not too little.
            let _ = self.disk.replace(&self.owed, TOLD.as_bytes());
        }
        for part in done.left.iter_mut().filter(|part| part.what == SCREENS) {
            let what_then = match &noted {
                Ok(()) if owes => "it is done when the app is next built".to_owned(),
                Ok(()) => "somebody else may be signed in, so it is not made up for".to_owned(),
                Err(e) => format!("and it could not be noted for the next start: {e}"),
            };
            part.why = Failure::NotExecuted(format!("there is no app on this thread to start over; {what_then}"));
        }
        if owes {
            // What was so when the app on another thread was built is long over.
            *WAS_ANYBODY.lock().unwrap_or_else(PoisonError::into_inner) = None;
            LOOK.store(true, Ordering::Release);
        }
        done
    }

    fn finish(&self, was_anybody: bool) {
        let text = match self.disk.read(&self.owed) {
            Ok(text) => text,
            Err(e) => {
                if !is_none(&e) {
                    eprintln!("[scion] whether a sign-out is owed could not be read, and nothing is cleared: {e}");
                }
                return;
            }
        };
        if !self.only_tried() {
            eprintln!("[scion] a sign-out is owed and its note cannot be taken away. NOTHING IS CLEARED: it could be done again later, to somebody else");
            return;
        }
        if was_anybody {
            eprintln!("[scion] a sign-out is owed, and somebody else is signed in. What the last person left with `cx.forgets` stays");
            return;
        }
        let Some(done) = scion_core::finish_sign_out() else {
            eprintln!("[scion] a second sign-out of this process is owed. What `cx.forgets` named stays");
            return;
        };
        // The builder has read what was still there, and may have said who that is.
        if let Err(why) = nobody() {
            eprintln!("[scion] who is signed in is still on disk: {}", why.message());
        }
        for part in &done.left {
            eprintln!("[scion] of the last person, {} is still on this phone, and is not tried again: {}", part.what, part.why.message());
        }
        if done.left.is_empty() && text == TOLD.as_bytes() {
            self.nothing_is_left();
        }
    }

    /// Makes the mark of the note, or a mark where there is no note. `false` when a note is still there.
    fn only_tried(&self) -> bool {
        match self.disk.rename(&self.owed, &self.tried) {
            Ok(()) => true,
            Err(_) => {
                if let Err(e) = self.disk.replace(&self.tried, b"") {
                    eprintln!("[scion] that a sign-out was not finished could not be noted: {e}");
                }
                self.is_gone(&self.owed)
            }
        }
    }

    /// The note first: it is the one that has something deleted.
    fn nothing_is_left(&self) {
        if !self.is_gone(&self.owed) {
            self.only_tried();
        }
        if !self.is_gone(&self.tried) {
            eprintln!("[scion] a finished sign-out is still noted as one that was not");
        }
    }

    fn is_gone(&self, file: &Path) -> bool {
        self.disk.remove(file).is_ok() || self.is_absent(file)
    }

    /// A page that may keep nothing has nothing.
    fn is_absent(&self, file: &Path) -> bool {
        matches!(self.disk.read(file), Err(e) if is_none(&e))
    }
}
