//! iOS system-UI control: idle timer (keep-awake), screen brightness, status bar appearance, and
//! a best-effort orientation request (`UIWindowScene.requestGeometryUpdate` on iOS 16+).

use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, msg_send};
use objc2_ui_kit::{UIApplication, UIScreen, UIStatusBarStyle};
use scion_platform::sdk::system_ui::{OrientationLock, StatusBarContent, StatusBarStyle, SystemUiProvider};

/// The iOS system-UI backend.
pub struct IosSystemUi;

impl SystemUiProvider for IosSystemUi {
    fn set_status_bar(&self, style: StatusBarStyle) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let app = UIApplication::sharedApplication(mtm);
        let bar_style = match style.content {
            StatusBarContent::LightContent => UIStatusBarStyle::LightContent,
            StatusBarContent::DarkContent => UIStatusBarStyle::DarkContent,
            StatusBarContent::Default => UIStatusBarStyle::Default,
        };
        // By default the view controllers decide; Scion's answer with this.
        crate::app::set_status_bar(bar_style, style.hidden);
        // An app that Scion is embedded in may have turned that off
        // (`UIViewControllerBasedStatusBarAppearance` = NO); these setters work only there.
        // SAFETY: deprecated `UIApplication` methods that still exist, called on the main thread
        // with the argument types they declare.
        unsafe {
            let _: () = msg_send![&*app, setStatusBarStyle: bar_style, animated: true];
            let _: () = msg_send![&*app, setStatusBarHidden: style.hidden, animated: true];
        }
    }

    fn set_orientation(&self, lock: OrientationLock) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        // UIInterfaceOrientationMask: portrait = 1<<1=2, landscapeLeft=1<<4, landscapeRight=1<<3,
        // all = 0b11110 (all four) ; we use portrait(2), landscape(left|right = 24), all(30).
        let mask: u64 = match lock {
            OrientationLock::Portrait => 2,
            OrientationLock::Landscape => 24,
            OrientationLock::All => 30,
        };
        let app = UIApplication::sharedApplication(mtm);
        // iOS 16+: request the geometry update on the active window scene.
        unsafe {
            let scenes: *mut AnyObject = msg_send![&*app, connectedScenes];
            if scenes.is_null() {
                return;
            }
            let all: *mut AnyObject = msg_send![scenes, allObjects];
            let count: usize = msg_send![all, count];
            for i in 0..count {
                let scene: *mut AnyObject = msg_send![all, objectAtIndex: i];
                let prefs_cls = objc2::runtime::AnyClass::get(c"UIWindowSceneGeometryPreferencesIOS");
                let responds: bool = msg_send![scene, respondsToSelector: objc2::sel!(requestGeometryUpdateWithPreferences:errorHandler:)];
                if let Some(prefs_cls) = prefs_cls
                    && responds
                {
                    let prefs: *mut AnyObject = msg_send![prefs_cls, alloc];
                    let prefs: *mut AnyObject = msg_send![prefs, initWithInterfaceOrientations: mask];
                    let nil: *mut AnyObject = std::ptr::null_mut();
                    let _: () = msg_send![scene, requestGeometryUpdateWithPreferences: prefs, errorHandler: nil];
                    let _: () = msg_send![prefs, release];
                }
            }
        }
    }

    fn set_keep_awake(&self, keep_awake: bool) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        UIApplication::sharedApplication(mtm).setIdleTimerDisabled(keep_awake);
    }

    #[allow(deprecated, reason = "UIScreen::mainScreen is the stable path for global screen brightness; the per-view-scene replacement is unnecessary here")]
    fn get_brightness(&self) -> f32 {
        match MainThreadMarker::new() {
            Some(mtm) => UIScreen::mainScreen(mtm).brightness() as f32,
            None => -1.0,
        }
    }

    #[allow(deprecated, reason = "UIScreen::mainScreen is the stable path for global screen brightness; the per-view-scene replacement is unnecessary here")]
    fn set_brightness(&self, brightness: Option<f32>) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        // iOS has no per-app "reset to system brightness" API; `None` is a no-op.
        if let Some(value) = brightness {
            UIScreen::mainScreen(mtm).setBrightness(f64::from(value));
        }
    }
}
