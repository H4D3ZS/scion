//! What the user left, in the hands of iOS while the app does not run ([`scion_core::Runtime::snapshot_state`]).
//!
//! UIKit asks a scene that leaves the screen for an activity, keeps it with the scene's session, and gives it back
//! when the scene connects again: after the system ended the app, and after a restart of the phone. It drops it
//! with the session when the user closes the app in the app switcher, who then wants to start afresh. So nothing here
//! decides how old is too old. iOS keeps it in the app's container, in `Library/Saved Application State`, protected as
//! the files of an app are and not encrypted beyond that: no secret may be in it.

use std::cell::{Cell, RefCell};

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
    /// Whether the start before came back and never left the front, for the app that is built next.
    static STAYED: Cell<bool> = const { Cell::new(false) };
    /// Whether this start was given a state and has been in front since.
    static IS_IN_FRONT: Cell<bool> = const { Cell::new(false) };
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

/// Takes what `session` was left with, for [`give`].
///
/// The session has none from then on, until UIKit asks for [`activity`] when the app next leaves the screen. An app
/// that ends itself while it is built from it, or by what the user does next, starts afresh the time after, and not
/// into the same crash for ever.
pub(crate) fn take(session: &UISceneSession) {
    // Asked first, and also without a state: UIKit has none after such an end.
    STAYED.set(!starts_on_purpose() && Person::of_this_app().last_start_did_not_leave());
    let Some(activity) = session.stateRestorationActivity() else { return };
    if activity.activityType().to_string() != ACTIVITY || starts_on_purpose() {
        return;
    }
    session.setStateRestorationActivity(None);
    // Somebody may have signed out since, and the app was ended before it left the screen again. Or a start before this
    // one has used it and crashed: UIKit writes the line above down when it finds the time.
    let left = state_in(&activity).and_then(|state| Person::of_this_app().take(state));
    IS_IN_FRONT.set(left.is_some());
    LEFT.with(|cell| cell.replace(left));
}

/// The scene stops being in front. The user can close the app from here on, and that is no end to speak of.
pub(crate) fn left_the_front() {
    if IS_IN_FRONT.take() {
        Person::of_this_app().left_the_front();
    }
}

/// The state in `activity`. Cut short or from another version of the framework, it is none.
fn state_in(activity: &NSUserActivity) -> Option<StateSnapshot> {
    let data = activity.userInfo()?.objectForKey(&NSString::from_str(STATE))?.downcast::<NSData>().ok()?;
    StateSnapshot::from_bytes(&data.to_vec()).ok()
}

/// Whether the scene that is connecting was brought back.
pub(crate) fn waits() -> bool {
    LEFT.with(|left| left.borrow().is_some())
}

/// Gives the app what it was left with. Called before it is built.
pub(crate) fn give(runtime: &mut Runtime) {
    runtime.set_last_start_did_not_leave(STAYED.take());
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
