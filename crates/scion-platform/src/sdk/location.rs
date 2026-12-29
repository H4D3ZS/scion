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

type Provider = Arc<dyn LocationProvider>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

/// The installed backend. The lock is released before it is called, because a backend may run a
/// callback at once and that callback may use this module again.
fn backend() -> Option<Provider> {
    registry()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Installs the native location backend (host only).
pub fn install(provider: impl LocationProvider + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(provider));
}

/// The current location authorization, for the `permissions` module to surface.
#[must_use]
pub fn permission_status() -> super::PermissionStatus {
    match backend() {
        Some(p) => p.permission_status(),
        None => super::PermissionStatus::NotDetermined,
    }
}

/// Requests location authorization.
pub fn request_permission(access: LocationAccess) {
    if let Some(p) = backend() {
        p.request_permission(access);
    }
}

/// Requests a single position fix.
pub fn current_position(options: LocationOptions, callback: PositionCallback) {
    match backend() {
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
            if let Some(p) = backend() {
                p.stop(self.token);
            }
        }
    }
}

static HOST_TOKEN: AtomicU64 = AtomicU64::new(1);

/// Metres between two fixes, over the great circle.
fn distance_m(a: &Location, b: &Location) -> f64 {
    const EARTH_RADIUS_M: f64 = 6_371_000.0;
    let (from, to) = (a.latitude.to_radians(), b.latitude.to_radians());
    let half = |from: f64, to: f64| ((to - from) / 2.0).sin().powi(2);
    let h = half(from, to) + from.cos() * to.cos() * half(a.longitude.to_radians(), b.longitude.to_radians());
    2.0 * EARTH_RADIUS_M * h.sqrt().min(1.0).asin()
}

/// `callback`, told of a fix only once it is `metres` away from the last one it was told of. A backend
/// may filter as well, and measure a little differently, hence the hundredth.
fn filtered(metres: u32, callback: impl Fn(Location) + Send + Sync + 'static) -> WatchCallback {
    if metres == 0 {
        return Arc::new(callback);
    }
    let last = Mutex::new(None);
    Arc::new(move |fix| {
        {
            let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
            if last.as_ref().is_some_and(|last| distance_m(last, &fix) < f64::from(metres) * 0.99) {
                return;
            }
            *last = Some(fix);
        }
        callback(fix);
    })
}

/// Starts continuous position updates, returning a [`Subscription`]. Without a backend, no updates
/// are delivered and the subscription is inert.
pub fn watch_position(
    options: LocationOptions,
    callback: impl Fn(Location) + Send + Sync + 'static,
) -> Subscription {
    if let Some(p) = backend() {
        let token = p.watch_position(options, filtered(options.distance_filter_m, callback));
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
