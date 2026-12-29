//! iOS geolocation via `CLLocationManager` + a `CLLocationManagerDelegate`. The manager is created
//! once on the main thread; fixes are delivered to the portable one-shot / watch callbacks.

use std::cell::RefCell;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, define_class, msg_send};
use objc2_core_location::{
    CLAuthorizationStatus, CLLocation, CLLocationManager, CLLocationManagerDelegate, kCLLocationAccuracyBest,
    kCLLocationAccuracyHundredMeters,
};
use objc2_foundation::{NSArray, NSError};
use scion_platform::sdk::location::{
    Location, LocationAccess, LocationOptions, LocationProvider, PositionCallback, SdkError, WatchCallback,
};
use scion_platform::sdk::PermissionStatus;

struct LocState {
    one_shot: Option<PositionCallback>,
    /// Token, whether the watcher asked for the best accuracy, and whom to tell.
    watchers: Vec<(u64, bool, WatchCallback)>,
    next_token: u64,
    watching: bool,
}

fn state() -> &'static Mutex<LocState> {
    static S: OnceLock<Mutex<LocState>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(LocState { one_shot: None, watchers: Vec::new(), next_token: 1, watching: false }))
}

thread_local! {
    static MANAGER: RefCell<Option<Retained<CLLocationManager>>> = const { RefCell::new(None) };
    static DELEGATE: RefCell<Option<Retained<ScionLocationDelegate>>> = const { RefCell::new(None) };
}

fn location_from(cl: &CLLocation) -> Location {
    // SAFETY: CLLocation property accessors are read-only and valid for a live location object.
    unsafe {
        let coord = cl.coordinate();
        let timestamp = cl.timestamp();
        let secs: f64 = msg_send![&*timestamp, timeIntervalSince1970];
        Location {
            latitude: coord.latitude,
            longitude: coord.longitude,
            accuracy_m: cl.horizontalAccuracy(),
            altitude_m: cl.altitude(),
            speed_mps: cl.speed(),
            heading_deg: cl.course(),
            timestamp_ms: (secs * 1000.0) as i64,
        }
    }
}

/// One manager serves everybody, so it is as precise as the most demanding of them asked.
fn set_accuracy(manager: &CLLocationManager, precise: bool) {
    // SAFETY: a property of the live manager, set to one of the framework's own constants.
    unsafe {
        manager.setDesiredAccuracy(if precise { kCLLocationAccuracyBest } else { kCLLocationAccuracyHundredMeters });
    }
}

fn deliver(location: Location) {
    let (one_shot, watchers) = {
        let mut st = state().lock().unwrap_or_else(PoisonError::into_inner);
        (st.one_shot.take(), st.watchers.iter().map(|(_, _, cb)| Arc::clone(cb)).collect::<Vec<_>>())
    };
    if let Some(cb) = one_shot {
        cb(Ok(location));
    }
    for cb in watchers {
        cb(location);
    }
}

fn deliver_error(message: String) {
    let one_shot = state().lock().unwrap_or_else(PoisonError::into_inner).one_shot.take();
    if let Some(cb) = one_shot {
        cb(Err(SdkError::Failed(message)));
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "ScionLocationDelegate"]
    struct ScionLocationDelegate;

    unsafe impl NSObjectProtocol for ScionLocationDelegate {}

    unsafe impl CLLocationManagerDelegate for ScionLocationDelegate {
        #[unsafe(method(locationManager:didUpdateLocations:))]
        fn did_update(&self, _manager: &CLLocationManager, locations: &NSArray<CLLocation>) {
            if let Some(last) = locations.lastObject() {
                deliver(location_from(&last));
            }
        }

        #[unsafe(method(locationManager:didFailWithError:))]
        fn did_fail(&self, _manager: &CLLocationManager, error: &NSError) {
            deliver_error(error.localizedDescription().to_string());
        }

        #[unsafe(method(locationManagerDidChangeAuthorization:))]
        fn did_change_auth(&self, _manager: &CLLocationManager) {}
    }
);

fn manager() -> Option<Retained<CLLocationManager>> {
    MANAGER.with(|cell| cell.borrow().clone())
}

/// The iOS location backend.
pub struct IosLocation;

impl LocationProvider for IosLocation {
    fn request_permission(&self, access: LocationAccess) {
        if let Some(m) = manager() {
            // SAFETY: standard authorization request on the shared manager.
            unsafe {
                match access {
                    LocationAccess::WhenInUse => m.requestWhenInUseAuthorization(),
                    LocationAccess::Always => m.requestAlwaysAuthorization(),
                }
            }
        }
    }

    fn permission_status(&self) -> PermissionStatus {
        let Some(m) = manager() else { return PermissionStatus::NotDetermined };
        // SAFETY: reads the manager's current authorization status.
        match unsafe { m.authorizationStatus() } {
            CLAuthorizationStatus::AuthorizedAlways | CLAuthorizationStatus::AuthorizedWhenInUse => {
                PermissionStatus::Granted
            }
            CLAuthorizationStatus::Denied => PermissionStatus::Denied,
            CLAuthorizationStatus::Restricted => PermissionStatus::Restricted,
            _ => PermissionStatus::NotDetermined,
        }
    }

    fn current_position(&self, options: LocationOptions, callback: PositionCallback) {
        let Some(m) = manager() else {
            callback(Err(SdkError::Unavailable("location manager unavailable (main thread only)".into())));
            return;
        };
        let mut st = state().lock().unwrap_or_else(PoisonError::into_inner);
        st.one_shot = Some(callback);
        set_accuracy(&m, options.high_accuracy || st.watchers.iter().any(|(_, precise, _)| *precise));
        drop(st);
        // SAFETY: one-shot request; the delegate delivers exactly one fix or an error.
        unsafe { m.requestLocation() };
    }

    fn watch_position(&self, options: LocationOptions, callback: WatchCallback) -> u64 {
        let Some(m) = manager() else { return 0 };
        let mut st = state().lock().unwrap_or_else(PoisonError::into_inner);
        let token = st.next_token;
        st.next_token += 1;
        st.watchers.push((token, options.high_accuracy, callback));
        set_accuracy(&m, st.watchers.iter().any(|(_, precise, _)| *precise));
        if !st.watching {
            st.watching = true;
            // SAFETY: begins continuous updates on the shared manager.
            unsafe { m.startUpdatingLocation() };
        }
        token
    }

    fn stop(&self, token: u64) {
        let Some(m) = manager() else { return };
        let mut st = state().lock().unwrap_or_else(PoisonError::into_inner);
        st.watchers.retain(|(t, ..)| *t != token);
        if !st.watchers.is_empty() {
            set_accuracy(&m, st.watchers.iter().any(|(_, precise, _)| *precise));
        }
        if st.watchers.is_empty() && st.watching {
            st.watching = false;
            // SAFETY: stops continuous updates.
            unsafe { m.stopUpdatingLocation() };
        }
    }
}

/// Creates the shared manager + delegate on the main thread and installs the provider.
pub fn install() {
    // A scene that connects again keeps the manager that running watches and requests belong to.
    if let Some(mtm) = MainThreadMarker::new()
        && MANAGER.with(|c| c.borrow().is_none())
    {
        // SAFETY: CLLocationManager/delegate creation on the main thread; both are retained for
        // the process lifetime in thread-locals.
        unsafe {
            let delegate: Retained<ScionLocationDelegate> = msg_send![mtm.alloc::<ScionLocationDelegate>(), init];
            let m = CLLocationManager::new();
            let proto = ProtocolObject::from_ref(&*delegate);
            m.setDelegate(Some(proto));
            MANAGER.with(|c| *c.borrow_mut() = Some(m));
            DELEGATE.with(|c| *c.borrow_mut() = Some(delegate));
        }
    }
    scion_platform::sdk::location::install(IosLocation);
}
