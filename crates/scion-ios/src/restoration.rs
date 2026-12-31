//! What the user left, in the hands of iOS while the app does not run ([`scion_core::Runtime::snapshot_state`]).
//!
//! UIKit asks a scene that leaves the screen for an activity, keeps it with the scene's session, and gives it back
//! when the scene connects again: after the system ended the app, and after a restart of the phone. It drops it
//! with the session when the user closes the app in the app switcher, who then wants to start afresh. So nothing here
//! decides how old is too old, and nothing is left in the app's own files.

use std::cell::RefCell;

use objc2::{AnyThread, MainThreadMarker};
use objc2::rc::Retained;
use objc2_foundation::{NSData, NSDictionary, NSString, NSUserActivity};
use objc2_ui_kit::{UIApplication, UISceneSession};
use scion_core::{Failure, Runtime, StateSnapshot};
use scion_platform::storage::person::Person;

const ACTIVITY: &str = "dev.scion.restoration";
const STATE: &str = "state";

thread_local! {
    /// What a scene that is connecting was left with, until its app is built.
    static LEFT: RefCell<Option<StateSnapshot>> = const { RefCell::new(None) };
}

/// Has a sign-out make what UIKit keeps worthless ([`scion_core::signed_out`]), and asks UIKit to drop it. Before the
/// app is built.
pub(crate) fn install() {
    Person::of_this_app().install();
    scion_core::forgets("the scenes of iOS", || {
        let Some(mtm) = MainThreadMarker::new() else {
            return Err(Failure::NotExecuted("a sign-out belongs on the main thread".to_owned()));
        };
        for session in UIApplication::sharedApplication(mtm).openSessions().to_vec() {
            session.setStateRestorationActivity(None);
        }
        Ok(())
    });
}

/// The activity that UIKit keeps for the scene, or `None` when there is no app to ask.
pub(crate) fn activity() -> Option<Retained<NSUserActivity>> {
    let mut state = crate::app::saved_state()?;
    if !Person::of_this_app().mark(&mut state) {
        return None;
    }
    let data = NSData::with_bytes(&state.to_bytes());
    let info = NSDictionary::from_slices(&[&*NSString::from_str(STATE)], &[&*data]);
    let activity = NSUserActivity::initWithActivityType(NSUserActivity::alloc(), &NSString::from_str(ACTIVITY));
    // SAFETY: a string and data, both of which a property list can hold, as `userInfo` asks.
    unsafe { activity.setUserInfo(Some(info.cast_unchecked())) };
    Some(activity)
}

/// Takes what `session` was left with, for [`give`]. Returns the activity it was in.
///
/// The session has none while the app is being built, and gets it back with [`UISceneSession::setStateRestorationActivity`]
/// once it is: an app that cannot be built from it starts afresh the next time, not into the same crash.
pub(crate) fn take(session: &UISceneSession) -> Option<Retained<NSUserActivity>> {
    let activity = session.stateRestorationActivity()?;
    if activity.activityType().to_string() != ACTIVITY || starts_on_purpose() {
        return None;
    }
    let data = activity.userInfo()?.objectForKey(&NSString::from_str(STATE))?.downcast::<NSData>().ok()?;
    // Cut short or from another version of the framework, it is no state.
    let state = StateSnapshot::from_bytes(&data.to_vec()).ok()?;
    // Somebody signed out since, and the app was ended before it left the screen again.
    if !Person::of_this_app().left(&state) {
        session.setStateRestorationActivity(None);
        return None;
    }
    LEFT.with(|left| left.replace(Some(state)));
    session.setStateRestorationActivity(None);
    Some(activity)
}

/// Whether the scene that is connecting was brought back.
pub(crate) fn waits() -> bool {
    LEFT.with(|left| left.borrow().is_some())
}

/// Gives the app what it was left with. Called before it is built.
pub(crate) fn give(runtime: &mut Runtime) {
    if let Some(state) = LEFT.with(RefCell::take) {
        runtime.restore_state(&state);
    }
}

/// Whether a tool started the app to look at one screen, which has to be the same each time.
fn starts_on_purpose() -> bool {
    #[cfg(scion_mac)]
    if crate::app::capture::is_running() {
        return true;
    }
    cfg!(debug_assertions) && std::env::var_os("SCION_INITIAL_SCREEN").is_some()
}
