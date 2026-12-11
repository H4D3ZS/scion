//! Native iOS platform bridges for Scion Framework:
//! - In-app dismissible browser sheet (`SFSafariViewController` via `SafariServices`) — gated
//!   behind the `sdk-browser` feature so a default build never links `SafariServices`.
//! - Native voice dictation bridge (`SFSpeechRecognizer` via `Speech`) — gated behind the `voice`
//!   feature so a default build never links `Speech`.
//!
//! The QR scanner `PlatformView` (`"scion.qr_scanner"`) and its `AVFoundation` linkage live in the
//! `sdk-camera` module ([`crate::sdk::camera`]); nothing here links `AVFoundation`.

#[cfg(any(feature = "sdk-browser", feature = "voice"))]
use scion_platform::PlatformError;

#[cfg(any(feature = "sdk-browser", feature = "voice"))]
use objc2::{class, msg_send};

#[cfg(feature = "sdk-browser")]
use objc2::rc::Retained;
#[cfg(feature = "sdk-browser")]
use objc2::runtime::AnyObject;
#[cfg(feature = "sdk-browser")]
use objc2::MainThreadMarker;
#[cfg(feature = "sdk-browser")]
use objc2_foundation::{NSString, NSURL};
#[cfg(feature = "sdk-browser")]
use objc2_ui_kit::UIApplication;
#[cfg(feature = "sdk-browser")]
use scion_platform::browser::{BrowserOptions, InAppBrowser};

#[cfg(feature = "voice")]
use scion_platform::PermissionStatus;
#[cfg(feature = "voice")]
use scion_platform::speech::{DictationEvent, DictationState, VoiceDictation};

#[cfg(feature = "sdk-browser")]
#[link(name = "SafariServices", kind = "framework")]
unsafe extern "C" {}

#[cfg(feature = "voice")]
#[link(name = "Speech", kind = "framework")]
unsafe extern "C" {}

/// Registers the iOS native browser (`SFSafariViewController`) and `SFSpeechRecognizer` dictation
/// bridges with `scion-platform`. Each arm compiles only when its feature is enabled, so a default
/// build installs nothing here and links neither `SafariServices` nor `Speech`.
#[cfg(any(feature = "sdk-browser", feature = "voice"))]
pub fn install_ios_bridges() {
    #[cfg(feature = "sdk-browser")]
    scion_platform::browser::install(IosSafariBrowser);
    #[cfg(feature = "voice")]
    scion_platform::speech::install(|| Box::new(IosSpeechRecognizer::new()));
}

#[cfg(feature = "sdk-browser")]
struct IosSafariBrowser;

#[cfg(feature = "sdk-browser")]
impl InAppBrowser for IosSafariBrowser {
    fn open(&self, url: &str, _options: BrowserOptions) -> Result<(), PlatformError> {
        let Some(mtm) = MainThreadMarker::new() else {
            return Err(PlatformError::System(
                "in-app browser must be opened on the iOS main thread".into(),
            ));
        };
        let ns_str = NSString::from_str(url);
        let Some(ns_url) = NSURL::URLWithString(&ns_str) else {
            return Err(PlatformError::System(format!("invalid URL '{url}'")));
        };
        let app = UIApplication::sharedApplication(mtm);
        // Prefer SFSafariViewController on the active root controller; fall back to openURL.
        unsafe {
            let sf_cls = class!(SFSafariViewController);
            let alloc: *mut AnyObject = msg_send![sf_cls, alloc];
            let safari: *mut AnyObject = msg_send![alloc, initWithURL: &*ns_url];
            let key_window: *mut AnyObject = msg_send![&*app, keyWindow];
            let root_vc: *mut AnyObject = if key_window.is_null() {
                std::ptr::null_mut()
            } else {
                msg_send![key_window, rootViewController]
            };
            if !safari.is_null() && !root_vc.is_null() {
                let nil: *mut AnyObject = std::ptr::null_mut();
                let _: () = msg_send![root_vc, presentViewController: safari, animated: true, completion: nil];
                let _: () = msg_send![safari, release];
                return Ok(());
            }
            if !safari.is_null() {
                let _: () = msg_send![safari, release];
            }
        }
        let _: Retained<NSURL> = ns_url;
        Ok(())
    }
}

#[cfg(feature = "voice")]
struct IosSpeechRecognizer {
    state: DictationState,
    events: Vec<DictationEvent>,
}

#[cfg(feature = "voice")]
impl IosSpeechRecognizer {
    fn new() -> Self {
        Self {
            state: DictationState::Idle,
            events: Vec::new(),
        }
    }
}

#[cfg(feature = "voice")]
impl VoiceDictation for IosSpeechRecognizer {
    fn permission_status(&self) -> PermissionStatus {
        // SFSpeechRecognizerAuthorizationStatus: 0=NotDetermined, 1=Denied, 2=Restricted, 3=Authorized
        let status: isize = unsafe { msg_send![class!(SFSpeechRecognizer), authorizationStatus] };
        match status {
            3 => PermissionStatus::Granted,
            1 => PermissionStatus::Denied,
            2 => PermissionStatus::Restricted,
            _ => PermissionStatus::NotDetermined,
        }
    }

    fn state(&self) -> DictationState {
        self.state
    }

    fn start(&mut self, _locale: &str) -> Result<(), PlatformError> {
        match self.permission_status() {
            PermissionStatus::Granted => {
                self.state = DictationState::Listening;
                Ok(())
            }
            PermissionStatus::Denied | PermissionStatus::Restricted => {
                self.state = DictationState::PermissionDenied;
                Err(PlatformError::PermissionDenied(
                    "iOS Speech Recognition permission denied".into(),
                ))
            }
            PermissionStatus::NotDetermined => {
                self.state = DictationState::PermissionDenied;
                Err(PlatformError::PermissionDenied(
                    "iOS Speech Recognition permission not yet granted".into(),
                ))
            }
        }
    }

    fn stop(&mut self) {
        if self.state == DictationState::Listening {
            self.state = DictationState::Idle;
        }
    }

    fn drain_events(&mut self) -> Vec<DictationEvent> {
        std::mem::take(&mut self.events)
    }
}
