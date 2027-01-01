//! One person signs out, and the next one finds nothing of theirs.
//!
//! Call [`signed_out`] in the one place where the app signs somebody out, **after** it has deleted what it keeps itself:
//! the token, the documents of that account. Then:
//!
//! - **The app starts over.** The runtime is ended with everything in it: signals, stores, the router with its stacks,
//!   its waiting link and what is open over its gate, queries, running tasks, and what was saved for screens that nobody
//!   has opened yet. The app's builder runs again in the next frame, in an empty one. An app has nothing to register
//!   for that, so it cannot forget a store.
//! - **What the system keeps of the screens is worth nothing any more**, also when the app is ended before it leaves the
//!   screen again.
//! - **Each part that keeps something outside the runtime forgets it**: those of the framework (reminders, shared items,
//!   transfers) and those an app names with [`forgets`] or [`Runtime::forgets`].
//!
//! ```
//! use scion_core::{Failure, Runtime, signed_out};
//! let mut rt = Runtime::new();
//! rt.build(|cx| {
//!     cx.forgets("the draft of the letter", || Ok(())); // deletes a file
//!     cx.forgets("the badge", || Err(Failure::Blocked("the system did not answer".into())));
//!     cx.button("Sign out").on_tap(|| {
//!         // First what is the app's own: the token, the documents.
//!         for left in signed_out().left {
//!             eprintln!("{} is still there: {}", left.what, left.why.message());
//!         }
//!     });
//! });
//! # let button = rt.nodes().find(|(_, node)| node.text.is_some()).unwrap().0;
//! # rt.tap(button);
//! # assert!(rt.snapshot_state(|_| None).is_empty());
//! ```

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::failure::Failure;
use crate::runtime::{Runtime, UiContext};
use crate::scope::Scope;

/// What is still there after a sign-out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StillThere {
    /// The part, by the name it was registered with.
    pub what: String,
    /// Why it could not be cleared.
    pub why: Failure,
}

/// The answer of [`signed_out`]. It is no success by itself: look at what is [`Self::left`], and say so or try again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[must_use = "something of the person may still be on this phone: look at `left`"]
pub struct SignedOut {
    /// What could not be cleared. Empty when everything that was named is gone.
    pub left: Vec<StillThere>,
}

/// The part without which a sign-out leaves the last person's screens good: iOS and Android hold them, and only a part
/// that outlives the process can say that they are nobody's. `scion_platform` has it, and its own `signed_out` brings it.
pub const SCREENS_OF_THE_SYSTEM: &str = "the screens the system keeps";

type Forget = Arc<dyn Fn() -> Result<(), Failure> + Send + Sync>;

/// The parts of the process. A runtime has its own.
static PARTS: Mutex<Vec<(&'static str, Forget)>> = Mutex::new(Vec::new());

/// Names something that a part of the process keeps for a person, and how it is cleared at a sign-out. The same name
/// again takes the place of the one before. `forget` runs on the UI thread, and has to be done when it returns.
pub fn forgets(name: &'static str, forget: impl Fn() -> Result<(), Failure> + Send + Sync + 'static) {
    let mut parts = PARTS.lock().unwrap_or_else(PoisonError::into_inner);
    parts.retain(|(known, _)| *known != name);
    parts.push((name, Arc::new(forget)));
}

/// A part that lives in a runtime, with the screen it was named in.
#[derive(Clone)]
pub(crate) struct Part {
    name: String,
    scope: Option<Scope>,
    forget: Rc<dyn Fn() -> Result<(), Failure>>,
}

/// Clears everything that belongs to the person who used the app, and starts it over. See the [module](self).
///
/// **An app calls `scion::signed_out`, or the one of the prelude.** This one is the half of it that knows no platform. It
/// is no sign-out by itself, and says so in [`SignedOut::left`]: a process that was started by a push or a background
/// task has built no screen, and nothing in it may have named the screens that the system keeps.
///
/// Call it on the UI thread, once the app has deleted what it keeps itself: the builder that runs afterwards reads it
/// again. A request that tells the server has to be over before, because running tasks end here.
pub fn signed_out() -> SignedOut {
    // Copied, so that a part may name another one while it runs.
    let parts = PARTS.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let mut left: Vec<StillThere> = parts.iter().filter_map(|(name, forget)| run(name, &**forget)).collect();
    if !parts.iter().any(|(name, _)| *name == SCREENS_OF_THE_SYSTEM) {
        left.push(StillThere {
            what: SCREENS_OF_THE_SYSTEM.to_owned(),
            why: Failure::NotExecuted("nothing in this process can make them worthless: call `scion::signed_out`".to_owned()),
        });
    }
    left.extend(start_over());
    SignedOut { left }
}

/// What [`SignedOut::left`] names when no app was there to start over. What the app's builder names
/// ([`UiContext::forgets`]) was not cleared then, and is owed.
pub const SCREENS: &str = "the screens";

/// Whether there is an app on this thread, for a platform host: without one a sign-out here cannot clear [`SCREENS`].
#[doc(hidden)]
#[must_use]
pub fn has_app() -> bool {
    crate::signal::is_active()
}

/// Clears what the app's builder has named, and starts the app over, for a sign-out in a process that had built no screen. For a
/// platform host: it noted then that a sign-out is owed, and calls this once the builder has run and before anybody can type.
///
/// **Only in the first process that builds the app after that sign-out.** Somebody can have signed in without a screen, so a host
/// asks that first and does not call this then. Later somebody may have, nobody here can tell, and it would be their session that
/// is cleared. So a host takes its note away first, calls
/// this only when that worked, and does not ask again for what is [`SignedOut::left`]: it says it.
///
/// What belongs to the process is not cleared again: a push token or a notification may be the next person's by now. The app
/// is started over because its builder may have read what is cleared here, such as the draft of a letter. It happens once
/// in a process, whoever asks: the second call answers `None` and does nothing.
#[doc(hidden)]
pub fn finish_sign_out() -> Option<SignedOut> {
    static IS_DONE: AtomicBool = AtomicBool::new(false);
    if !crate::signal::is_active() || IS_DONE.swap(true, Ordering::Relaxed) {
        return None;
    }
    Some(SignedOut { left: start_over() })
}

/// Clears the parts of the app on this thread, and starts it over.
fn start_over() -> Vec<StillThere> {
    let Some(parts) = crate::signal::forget_active() else {
        return vec![StillThere {
            what: SCREENS.to_owned(),
            why: Failure::NotExecuted("there is no app on this thread to start over".to_owned()),
        }];
    };
    crate::runtime::drop_requested();
    let open = parts.iter().filter(|part| part.scope.as_ref().is_none_or(Scope::is_live));
    let left = open.filter_map(|part| run(&part.name, &*part.forget)).collect();
    crate::lifecycle::request_rebuild();
    crate::store::wake_main();
    left
}

/// Runs one part. One that panics must not keep the others from running.
fn run(name: &str, forget: &dyn Fn() -> Result<(), Failure>) -> Option<StillThere> {
    let answer = catch_unwind(AssertUnwindSafe(forget))
        .unwrap_or_else(|_| Err(Failure::Inconclusive("it panicked".to_owned())));
    answer.err().map(|why| StillThere { what: name.to_owned(), why })
}

impl Runtime {
    /// Names something outside the runtime that this app keeps for a person, and how it is cleared at a sign-out
    /// ([`signed_out`]). What is in the runtime, such as a signal, a store or a query, goes by itself.
    ///
    /// The same name again takes the place of the one before, so a builder that runs twice names it once. Named in a
    /// screen, it ends with the screen.
    pub fn forgets(&self, name: impl Into<String>, forget: impl Fn() -> Result<(), Failure> + 'static) {
        let mut signals = self.signals().borrow_mut();
        let scope = signals.scope();
        Part { name: name.into(), scope, forget: Rc::new(forget) }.put_into(&mut signals.parts);
    }
}

impl UiContext<'_> {
    /// [`Runtime::forgets`] from inside a build.
    pub fn forgets(&self, name: impl Into<String>, forget: impl Fn() -> Result<(), Failure> + 'static) {
        self.runtime().forgets(name, forget);
    }
}

impl Part {
    /// Adds `self` to `parts`, in the place of one with its name and without those whose screen is closed.
    fn put_into(self, parts: &mut Vec<Self>) {
        parts.retain(|part| part.name != self.name && part.scope.as_ref().is_none_or(Scope::is_live));
        parts.push(self);
    }
}
