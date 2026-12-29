//! `scion::sdk::push` — local + remote notifications.
//!
//! The portable surface: the typed API, the `on_message` / `on_tap` / `on_token` callback
//! registries the native delegate/JNI code dispatches into, and the [`RemotePushProvider`] seam
//! Wave 2's zero-Gradle FCM AAR driver plugs into. The real `UserNotifications` /
//! `NotificationManager` work is in `scion-ios` / `scion-android` behind `sdk-push`.
//!
//! The APNs device token is delivered **asynchronously** on iOS: [`register`] asks the OS to register,
//! and the raw token arrives later through [`on_token`] (from the iOS hook bus) as lowercase hex.
//!
//! On Android only local notifications work. [`register`] returns an unavailable error until a
//! [`RemotePushProvider`] is installed, `set_badge` does nothing, and of the callbacks only
//! [`on_tap`] is called.
//!
//! ```
//! use scion_platform::sdk::push;
//! assert_eq!(push::apns_token_hex(&[0x0f, 0xa1, 0xff]), "0fa1ff");
//! ```

use std::sync::{Mutex, OnceLock, PoisonError};

use crate::PlatformError;

pub use super::PermissionStatus;

/// A remote-push registration token (APNs hex on iOS; an FCM token on Android in Wave 2). Its `Debug` leaves out
/// the token, which is what it takes to send this device a message.
#[derive(Clone, PartialEq, Eq)]
pub struct PushToken {
    /// `"ios"` or `"android"`.
    pub platform: &'static str,
    /// Lowercase hex APNs token, or the FCM registration id.
    pub token: String,
}

impl std::fmt::Debug for PushToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PushToken")
            .field("platform", &self.platform)
            .field("token", &scion_core::Redacted::new(&self.token))
            .finish()
    }
}

/// A notification scheduled on the device, shown after `delay_secs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalNotification {
    /// Stable id, used by [`cancel_local`].
    pub id: u32,
    /// Alert title.
    pub title: String,
    /// Alert body.
    pub body: String,
    /// Delay before presentation, in seconds (`0` fires as soon as the OS allows).
    pub delay_secs: u32,
    /// Optional app-icon badge to set when it fires.
    pub badge: Option<u32>,
}

/// A received or tapped notification payload (flattened `userInfo` / `data` as JSON).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushMessage {
    /// Title, when present.
    pub title: Option<String>,
    /// Body, when present.
    pub body: Option<String>,
    /// Raw JSON payload (`userInfo` on iOS, intent extras on Android).
    pub payload_json: String,
}

/// The key of a payload that says where the notification leads: a deep link of the app. Local and
/// remote notifications use the same one, on both platforms.
pub const LINK_KEY: &str = "link";

/// The native notification backend installed by the platform host.
pub trait PushProvider: Send + Sync {
    /// Prompts for notification authorization and returns the result.
    fn request_permission(&self) -> PermissionStatus;
    /// Current notification authorization without prompting.
    fn permission_status(&self) -> PermissionStatus;
    /// Begins remote-notification registration; the token arrives via [`on_token`].
    ///
    /// # Errors
    /// When the platform cannot start registration.
    fn register(&self) -> Result<(), PlatformError>;
    /// Schedules a local notification.
    ///
    /// # Errors
    /// When the OS rejects the request (e.g. not authorized).
    fn schedule_local(&self, notification: &LocalNotification) -> Result<(), PlatformError>;
    /// [`Self::schedule_local`] with the deep link a tap opens. A backend that cannot carry one
    /// refuses it, so that nothing is posted that leads nowhere.
    ///
    /// # Errors
    /// As [`Self::schedule_local`], and when there is a `link` the backend cannot carry.
    fn schedule_local_to(&self, notification: &LocalNotification, link: Option<&str>) -> Result<(), PlatformError> {
        match link {
            None => self.schedule_local(notification),
            Some(_) => Err(PlatformError::Unavailable("this backend's notifications carry no link".to_string())),
        }
    }
    /// Cancels one pending/delivered local notification by id.
    fn cancel_local(&self, id: u32);
    /// Cancels every pending and delivered notification.
    fn cancel_all(&self);
    /// Sets the app-icon badge count.
    fn set_badge(&self, count: u32);
}

/// The seam a remote-push transport (Wave 2 FCM, or a custom provider) implements. The default
/// iOS backend needs none (APNs is built into `UserNotifications`); Android uses it to obtain and
/// refresh a token.
pub trait RemotePushProvider: Send + Sync {
    /// Starts the transport and requests a registration token (delivered via [`on_token`]).
    ///
    /// # Errors
    /// When the transport cannot start.
    fn start(&self) -> Result<(), PlatformError>;
    /// The transport's name (`"apns"`, `"fcm"`, ...), for diagnostics.
    fn name(&self) -> &'static str;
}

type Provider = Box<dyn PushProvider>;
type MessageCb = Box<dyn Fn(PushMessage) + Send + Sync>;
type TokenCb = Box<dyn Fn(PushToken) + Send + Sync>;

struct Registry {
    provider: Option<Provider>,
    remote: Option<Box<dyn RemotePushProvider>>,
    on_message: Option<MessageCb>,
    /// Handler for a tapped notification; carries the same `PushMessage` as `on_message`.
    on_tap: Option<MessageCb>,
    on_token: Option<TokenCb>,
}

fn registry() -> &'static Mutex<Registry> {
    static REG: OnceLock<Mutex<Registry>> = OnceLock::new();
    REG.get_or_init(|| {
        Mutex::new(Registry {
            provider: None,
            remote: None,
            on_message: None,
            on_tap: None,
            on_token: None,
        })
    })
}

fn with_registry<T>(f: impl FnOnce(&mut Registry) -> T) -> T {
    f(&mut registry().lock().unwrap_or_else(PoisonError::into_inner))
}

/// Installs the native push backend (platform host only).
pub fn install(provider: impl PushProvider + 'static) {
    with_registry(|r| r.provider = Some(Box::new(provider)));
}

/// Installs a [`RemotePushProvider`] transport (e.g. the Wave 2 FCM driver).
pub fn install_remote(remote: impl RemotePushProvider + 'static) {
    with_registry(|r| r.remote = Some(Box::new(remote)));
}

/// The installed remote transport's name, if any.
#[must_use]
pub fn remote_transport() -> Option<&'static str> {
    with_registry(|r| r.remote.as_ref().map(|t| t.name()))
}

/// Registers a handler for foreground-received remote notifications.
pub fn on_message(callback: impl Fn(PushMessage) + Send + Sync + 'static) {
    with_registry(|r| r.on_message = Some(Box::new(callback)));
}

/// Registers a handler for a tapped notification (including the cold-launch tap, when it is
/// registered while the app is built). Where the tap leads is the router's business already; see
/// `Runtime::on_launch` for a handler that ends with the screen that registered it.
pub fn on_tap(callback: impl Fn(PushMessage) + Send + Sync + 'static) {
    with_registry(|r| r.on_tap = Some(Box::new(callback)));
}

/// Registers a handler for the async remote-registration token.
pub fn on_token(callback: impl Fn(PushToken) + Send + Sync + 'static) {
    with_registry(|r| r.on_token = Some(Box::new(callback)));
}

// The callbacks are invoked without the registry lock held (user code must not re-enter under it):
// each `dispatch_*` briefly takes the handler, runs it, then restores it if none was re-registered.

/// Native code calls this when a remote notification is received in the foreground.
pub fn dispatch_message(message: PushMessage) {
    let cb = with_registry(|r| r.on_message.take());
    if let Some(cb) = cb {
        cb(message);
        with_registry(|r| {
            if r.on_message.is_none() {
                r.on_message = Some(cb);
            }
        });
    }
}

/// Native code calls this when a notification is tapped (foreground, background, or cold launch).
pub fn dispatch_tap(message: PushMessage) {
    let cb = with_registry(|r| r.on_tap.take());
    if let Some(cb) = cb {
        cb(message);
        with_registry(|r| {
            if r.on_tap.is_none() {
                r.on_tap = Some(cb);
            }
        });
    }
}

/// Native code calls this when a remote-registration token arrives.
pub fn dispatch_token(token: PushToken) {
    let cb = with_registry(|r| r.on_token.take());
    if let Some(cb) = cb {
        cb(token);
        with_registry(|r| {
            if r.on_token.is_none() {
                r.on_token = Some(cb);
            }
        });
    }
}

/// Prompts for notification authorization. Returns [`PermissionStatus::NotDetermined`] with no
/// backend.
#[must_use]
pub fn request_permission() -> PermissionStatus {
    with_registry(|r| r.provider.as_ref().map(|p| p.request_permission()))
        .unwrap_or(PermissionStatus::NotDetermined)
}

/// Current notification authorization.
#[must_use]
pub fn permission_status() -> PermissionStatus {
    with_registry(|r| r.provider.as_ref().map(|p| p.permission_status()))
        .unwrap_or(PermissionStatus::NotDetermined)
}

/// Begins remote-notification registration; the token arrives via [`on_token`].
///
/// # Errors
/// [`PlatformError::Unavailable`] when no backend is installed.
pub fn register() -> Result<(), PlatformError> {
    with_registry(|r| match r.provider.as_ref() {
        Some(p) => p.register(),
        None => Err(PlatformError::Unavailable(
            "no push backend installed (scion-ios / scion-android install one at boot)".to_string(),
        )),
    })
}

/// Schedules a local notification.
///
/// # Errors
/// [`PlatformError::Unavailable`] when no backend is installed, or the backend's error.
pub fn schedule_local(notification: &LocalNotification) -> Result<(), PlatformError> {
    with_registry(|r| match r.provider.as_ref() {
        Some(p) => p.schedule_local(notification),
        None => Err(PlatformError::Unavailable("no push backend installed".to_string())),
    })
}

/// [`schedule_local`] for a notification that leads somewhere: a tap opens `link` in the app's router,
/// also when the tap starts the app, and behind the same sign-in gate as any other deep link.
///
/// # Errors
/// As [`schedule_local`].
pub fn schedule_local_link(notification: &LocalNotification, link: &str) -> Result<(), PlatformError> {
    with_registry(|r| match r.provider.as_ref() {
        Some(p) => p.schedule_local_to(notification, Some(link)),
        None => Err(PlatformError::Unavailable("no push backend installed".to_string())),
    })
}

/// Cancels one pending/delivered local notification.
pub fn cancel_local(id: u32) {
    with_registry(|r| {
        if let Some(p) = r.provider.as_ref() {
            p.cancel_local(id);
        }
    });
}

/// Cancels every pending and delivered notification.
pub fn cancel_all() {
    with_registry(|r| {
        if let Some(p) = r.provider.as_ref() {
            p.cancel_all();
        }
    });
}

/// Sets the app-icon badge count.
pub fn set_badge(count: u32) {
    with_registry(|r| {
        if let Some(p) = r.provider.as_ref() {
            p.set_badge(count);
        }
    });
}

/// Encodes a raw APNs device token as the lowercase hex string APNs servers expect.
#[must_use]
pub fn apns_token_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex as StdMutex};

    static GUARD: StdMutex<()> = StdMutex::new(());

    #[test]
    fn apns_token_hex_is_lowercase_and_zero_padded() {
        assert_eq!(apns_token_hex(&[]), "");
        assert_eq!(apns_token_hex(&[0x00, 0x0f, 0xa0, 0xff]), "000fa0ff");
        let token: Vec<u8> = (0u8..32).collect();
        let hex = apns_token_hex(&token);
        assert_eq!(hex.len(), 64);
        assert!(hex.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn register_without_backend_is_unavailable() {
        let _g = GUARD.lock().unwrap();
        with_registry(|r| r.provider = None);
        assert!(matches!(register(), Err(PlatformError::Unavailable(_))));
        assert_eq!(permission_status(), PermissionStatus::NotDetermined);
    }

    #[test]
    fn token_and_tap_callbacks_fire_and_persist() {
        let _g = GUARD.lock().unwrap();
        let tokens = Arc::new(StdMutex::new(Vec::new()));
        let t2 = Arc::clone(&tokens);
        on_token(move |t| t2.lock().unwrap().push(t.token));
        dispatch_token(PushToken { platform: "ios", token: "0fa1".to_string() });
        dispatch_token(PushToken { platform: "ios", token: "beef".to_string() });
        assert_eq!(*tokens.lock().unwrap(), ["0fa1", "beef"], "handler persists across dispatches");

        let taps = Arc::new(AtomicU32::new(0));
        let t3 = Arc::clone(&taps);
        on_tap(move |_| {
            t3.fetch_add(1, Ordering::SeqCst);
        });
        dispatch_tap(PushMessage { title: None, body: None, payload_json: "{}".to_string() });
        dispatch_tap(PushMessage { title: None, body: None, payload_json: "{}".to_string() });
        assert_eq!(taps.load(Ordering::SeqCst), 2);
        // Clean up shared registry for other tests.
        with_registry(|r| {
            r.on_token = None;
            r.on_tap = None;
        });
    }
}
