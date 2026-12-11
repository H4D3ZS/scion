//! Shared `UserNotifications` authorization plumbing used by both `sdk-permissions` (the
//! `Notifications` permission) and `sdk-push`. Authorization is inherently asynchronous on iOS, so
//! the last-known status is cached in an atomic: `status()` returns the cache and refreshes it in
//! the background, and `request()` prompts and updates the cache from the completion block. No
//! main-thread blocking, no semaphores.

use std::ptr::NonNull;
use std::sync::atomic::{AtomicU8, Ordering};

use block2::RcBlock;
use objc2_foundation::NSError;
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNNotificationSettings, UNUserNotificationCenter,
};
use scion_platform::sdk::PermissionStatus;

const UNKNOWN: u8 = 0;
const GRANTED: u8 = 1;
const DENIED: u8 = 2;
const NOT_DETERMINED: u8 = 3;

static STATUS: AtomicU8 = AtomicU8::new(UNKNOWN);

fn to_status(code: u8) -> PermissionStatus {
    match code {
        GRANTED => PermissionStatus::Granted,
        DENIED => PermissionStatus::Denied,
        _ => PermissionStatus::NotDetermined,
    }
}

fn from_authorization(status: UNAuthorizationStatus) -> u8 {
    match status {
        UNAuthorizationStatus::Authorized
        | UNAuthorizationStatus::Provisional
        | UNAuthorizationStatus::Ephemeral => GRANTED,
        UNAuthorizationStatus::Denied => DENIED,
        _ => NOT_DETERMINED,
    }
}

/// Current notification authorization: the cached value, with a background refresh kicked off so
/// the next read is fresh.
pub fn status() -> PermissionStatus {
    refresh();
    to_status(STATUS.load(Ordering::SeqCst))
}

/// Asks `UNUserNotificationCenter` for the current settings and updates the cache asynchronously.
pub fn refresh() {
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let handler = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        // SAFETY: `settings` is the non-null settings object UNUserNotificationCenter passes to
        // its completion handler; valid for the duration of this call.
        let settings = unsafe { settings.as_ref() };
        STATUS.store(from_authorization(settings.authorizationStatus()), Ordering::SeqCst);
    });
    center.getNotificationSettingsWithCompletionHandler(&handler);
}

/// Prompts for alert+sound+badge authorization and updates the cache from the result. Returns the
/// status known so far (authorization resolves asynchronously once the user answers the prompt).
pub fn request() -> PermissionStatus {
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let options =
        UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound | UNAuthorizationOptions::Badge;
    let handler = RcBlock::new(move |granted: objc2::runtime::Bool, _error: *mut NSError| {
        STATUS.store(if granted.as_bool() { GRANTED } else { DENIED }, Ordering::SeqCst);
    });
    center.requestAuthorizationWithOptions_completionHandler(options, &handler);
    to_status(STATUS.load(Ordering::SeqCst))
}
