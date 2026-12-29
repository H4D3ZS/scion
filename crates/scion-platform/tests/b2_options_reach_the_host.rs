//! What an app asks a device module for has to get past the module. A process has one backend of each
//! kind, so these run apart from the modules' own tests.
#![cfg(all(feature = "sdk-browser", feature = "sdk-location"))]

use std::sync::{Arc, Mutex};

use scion_platform::PlatformError;
use scion_platform::browser::{self, BrowserOptions as HostOptions, InAppBrowser};
use scion_platform::sdk::browser::{BrowserOptions, DismissButtonStyle, Presentation, open};
use scion_platform::sdk::location::{
    self, Location, LocationAccess, LocationOptions, LocationProvider, PositionCallback, WatchCallback,
};

struct Browser(Arc<Mutex<Vec<HostOptions>>>);

impl InAppBrowser for Browser {
    fn open(&self, _: &str, options: HostOptions) -> Result<(), PlatformError> {
        self.0.lock().unwrap().push(options);
        Ok(())
    }

    fn dismiss(&self) {}
}

/// A host cannot honour what it is never told: two of the four options stopped in `sdk::browser`.
#[test]
fn every_browser_option_reaches_the_host() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    browser::install(Browser(Arc::clone(&seen)));
    let options = BrowserOptions {
        toolbar_color: Some(0x1122_33FF),
        dismiss_button_style: DismissButtonStyle::Cancel,
        presentation: Presentation::FullScreen,
        prefers_reader: true,
    };
    open("https://example.com", options).unwrap();
    let told = seen.lock().unwrap().pop().unwrap();
    let expected = HostOptions {
        prefers_reader: true,
        accent_rgba: Some(0x1122_33FF),
        dismiss_button_style: DismissButtonStyle::Cancel,
        presentation: Presentation::FullScreen,
    };
    assert_eq!(told, expected);
}

#[derive(Clone, Default)]
struct Walker(Arc<Mutex<Option<WatchCallback>>>);

impl LocationProvider for Walker {
    fn request_permission(&self, _: LocationAccess) {}

    fn permission_status(&self) -> scion_platform::sdk::PermissionStatus {
        scion_platform::sdk::PermissionStatus::Granted
    }

    fn current_position(&self, _: LocationOptions, _: PositionCallback) {}

    fn watch_position(&self, _: LocationOptions, callback: WatchCallback) -> u64 {
        *self.0.lock().unwrap() = Some(callback);
        7
    }

    fn stop(&self, _: u64) {}
}

/// iOS reports every fix whatever the options say, because one manager serves every watcher.
#[test]
fn a_watcher_hears_of_a_fix_once_it_has_moved_as_far_as_it_asked() {
    let walker = Walker::default();
    location::install(walker.clone());
    // A thousandth of a degree of latitude is about 111 metres.
    let walk = |distance_filter_m| {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let options = LocationOptions { distance_filter_m, ..LocationOptions::default() };
        let watch = location::watch_position(options, move |fix| log.lock().unwrap().push(fix.timestamp_ms));
        let report = walker.0.lock().unwrap().clone().unwrap();
        for (timestamp_ms, latitude) in [48.0, 48.0005, 48.0008, 48.0010, 48.0015, 48.0021].into_iter().enumerate() {
            report(Location {
                latitude,
                longitude: 2.0,
                accuracy_m: 5.0,
                altitude_m: 0.0,
                speed_mps: -1.0,
                heading_deg: -1.0,
                timestamp_ms: timestamp_ms as i64,
            });
        }
        watch.cancel();
        Arc::try_unwrap(seen).map_or_else(|seen| seen.lock().unwrap().clone(), |seen| seen.into_inner().unwrap())
    };
    assert_eq!(walk(100), [0, 3, 5], "0, 111 and 233 metres on");
    assert_eq!(walk(0), [0, 1, 2, 3, 4, 5], "none asks for every fix");
}
