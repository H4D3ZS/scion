//! What the user allows, for `sdk-permissions` (the `Notifications` permission) and `sdk-push`. iOS
//! answers later and on a thread of its own, and the functions here answer at once, so the last answer
//! is kept. It is asked for while the app launches and each time it comes to the front again, where the
//! user may have changed it. The first reader waits for the first answer, which takes a moment and
//! never the main thread: saying "not asked yet" to a user who has refused would be wrong.

use std::ptr::NonNull;
use std::sync::{Condvar, Mutex, MutexGuard, Once, PoisonError};
use std::time::Duration;

use block2::RcBlock;
use objc2_foundation::NSError;
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNNotificationSettings, UNUserNotificationCenter,
};
use scion_platform::sdk::PermissionStatus;

/// iOS's last answer. `None` until there is one, and from the moment it may be out of date.
static KNOWN: Mutex<Option<UNAuthorizationStatus>> = Mutex::new(None);
static CAME: Condvar = Condvar::new();

/// How long a reader waits for an answer that is not there. iOS takes a few milliseconds.
const PATIENCE: Duration = Duration::from_secs(1);

fn known() -> MutexGuard<'static, Option<UNAuthorizationStatus>> {
    KNOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Asks before anybody needs the answer, and again whenever the app comes back.
pub fn watch() {
    static WATCH: Once = Once::new();
    WATCH.call_once(|| {
        refresh();
        crate::hook_bus::register(crate::hook_bus::DID_BECOME_ACTIVE, |_| {
            *known() = None;
            refresh();
        });
    });
}

/// What the user allows.
pub fn status() -> PermissionStatus {
    let waits = known().is_none();
    refresh();
    let mut answer = known();
    if waits {
        answer = CAME.wait_timeout_while(answer, PATIENCE, |answer| answer.is_none()).unwrap_or_else(PoisonError::into_inner).0;
    }
    match *answer {
        Some(UNAuthorizationStatus::Denied) => PermissionStatus::Denied,
        None | Some(UNAuthorizationStatus::NotDetermined) => PermissionStatus::NotDetermined,
        Some(_) => PermissionStatus::Granted,
    }
}

/// Asks iOS for the current settings, and keeps the answer.
pub fn refresh() {
    settings(|_| {});
}

/// Asks iOS for the current settings. `then` gets them on a thread of the system's.
pub(super) fn settings(then: impl Fn(&UNNotificationSettings) + 'static) {
    let handler = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        // SAFETY: the settings object that the center passes to its handler, alive for this call.
        let settings = unsafe { settings.as_ref() };
        *known() = Some(settings.authorizationStatus());
        CAME.notify_all();
        then(settings);
    });
    UNUserNotificationCenter::currentNotificationCenter().getNotificationSettingsWithCompletionHandler(&handler);
}

/// Asks the user for `options`, once in the life of an install. `then` gets iOS's error, if any, on a
/// thread of the system's.
pub(super) fn ask(options: UNAuthorizationOptions, then: impl Fn(Option<&NSError>) + 'static) {
    let handler = RcBlock::new(move |_granted: objc2::runtime::Bool, error: *mut NSError| {
        // The answer itself is in the settings, which also tell a silent yes from a loud one.
        refresh();
        // SAFETY: null, or an error that is alive for this call.
        then(unsafe { error.as_ref() });
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(options, &handler);
}

/// Asks the user for alerts, sound and the badge, and returns what was known before the answer.
pub fn request() -> PermissionStatus {
    let before = status();
    ask(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound | UNAuthorizationOptions::Badge, |_| {});
    before
}
