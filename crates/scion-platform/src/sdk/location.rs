//! `scion::sdk::location` — one-shot and continuous geolocation (iOS `CLLocationManager`, Android
//! `LocationManager`). Fixes arrive asynchronously via callbacks; `watch_position` returns a
//! [`Subscription`] that stops updates on drop.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

pub use super::SdkError;

/// Requested location authorization level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocationAccess {
    /// Only while the app is in use.
    WhenInUse,
    /// Also in the background.
    Always,
}

/// A geographic fix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Location {
    /// Latitude in degrees.
    pub latitude: f64,
    /// Longitude in degrees.
    pub longitude: f64,
    /// Horizontal accuracy in meters (negative when invalid).
    pub accuracy_m: f64,
    /// Altitude in meters.
    pub altitude_m: f64,
    /// Ground speed in meters/second (negative when unknown).
    pub speed_mps: f64,
    /// Heading in degrees from true north (negative when unknown).
    pub heading_deg: f64,
    /// Fix timestamp, milliseconds since the Unix epoch.
    pub timestamp_ms: i64,
}

/// Options controlling a location request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocationOptions {
    /// Prefer the best available accuracy (more power).
    pub high_accuracy: bool,
    /// Minimum distance in meters between continuous updates (`0` = every fix).
    pub distance_filter_m: u32,
}

impl Default for LocationOptions {
    fn default() -> Self {
        Self { high_accuracy: true, distance_filter_m: 0 }
    }
}

/// A one-shot position callback.
pub type PositionCallback = Box<dyn FnOnce(Result<Location, SdkError>) + Send>;
/// A continuous position callback.
pub type WatchCallback = Arc<dyn Fn(Location) + Send + Sync>;

/// The native location backend.
pub trait LocationProvider: Send + Sync {
    /// Requests authorization at the given level (prompts if undetermined).
    fn request_permission(&self, access: LocationAccess);
    /// Current authorization as a coarse [`super::PermissionStatus`].
    fn permission_status(&self) -> super::PermissionStatus;
    /// Delivers a single fix to `callback`.
    fn current_position(&self, options: LocationOptions, callback: PositionCallback);
    /// Starts continuous updates; returns a token for [`LocationProvider::stop`].
    fn watch_position(&self, options: LocationOptions, callback: WatchCallback) -> u64;
    /// Stops the watch identified by `token`.
    fn stop(&self, token: u64);
}

type Provider = Box<dyn LocationProvider>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

/// Installs the native location backend (host only).
pub fn install(provider: impl LocationProvider + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(provider));
}

/// The current location authorization, for the `permissions` module to surface.
#[must_use]
pub fn permission_status() -> super::PermissionStatus {
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        Some(p) => p.permission_status(),
        None => super::PermissionStatus::NotDetermined,
    }
}

/// Requests location authorization.
pub fn request_permission(access: LocationAccess) {
    if let Some(p) = registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        p.request_permission(access);
    }
}

/// Requests a single position fix.
pub fn current_position(options: LocationOptions, callback: PositionCallback) {
    let guard = registry().lock().unwrap_or_else(PoisonError::into_inner);
    match guard.as_ref() {
        Some(p) => p.current_position(options, callback),
        None => callback(Err(SdkError::Unavailable("no location backend installed".to_string()))),
    }
}

/// A continuous-updates subscription; dropping it stops updates.
#[must_use = "dropping the Subscription stops location updates"]
pub struct Subscription {
    token: u64,
    active: Arc<Mutex<bool>>,
}

impl Subscription {
    /// Stops updates now (also on drop).
    pub fn cancel(self) {
        drop(self);
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        if *active {
            *active = false;
            if let Some(p) = registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
                p.stop(self.token);
            }
        }
    }
}

static HOST_TOKEN: AtomicU64 = AtomicU64::new(1);

/// Starts continuous position updates, returning a [`Subscription`]. Without a backend, no updates
/// are delivered and the subscription is inert.
pub fn watch_position(options: LocationOptions, callback: impl Fn(Location) + Send + Sync + 'static) -> Subscription {
    if let Some(p) = registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        let token = p.watch_position(options, Arc::new(callback));
        return Subscription { token, active: Arc::new(Mutex::new(true)) };
    }
    Subscription {
        token: HOST_TOKEN.fetch_add(1, Ordering::Relaxed),
        active: Arc::new(Mutex::new(false)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn no_backend_errors_and_watch_is_inert() {
        assert_eq!(permission_status(), super::super::PermissionStatus::NotDetermined);
        let (tx, rx) = mpsc::channel();
        current_position(LocationOptions::default(), Box::new(move |r| tx.send(r).unwrap()));
        assert!(matches!(rx.recv().unwrap(), Err(SdkError::Unavailable(_))));
        let sub = watch_position(LocationOptions::default(), |_| panic!("no backend must not fire"));
        sub.cancel();
    }
}
