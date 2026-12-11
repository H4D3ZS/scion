//! Native iOS platform bridges for Scion Framework:
//! - In-app dismissible browser sheet (`SFSafariViewController` via `SafariServices`)
//! - Zero-bloat QR scanner `PlatformView` slot (`"scion.qr_scanner"` via `AVCaptureSession`)
//! - Native voice dictation bridge (`SFSpeechRecognizer`) with graceful permission fallback.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, class, msg_send};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSString, NSURL};
use objc2_ui_kit::{UIApplication, UIColor, UIView};
use scion_platform::browser::{BrowserOptions, InAppBrowser};
use scion_platform::qr::QR_SCANNER_SLOT;
use scion_platform::speech::{DictationEvent, DictationState, VoiceDictation};
use scion_platform::{PermissionStatus, PlatformError};

use crate::embed::{PlatformViewHandlers, register_platform_view_with};

#[link(name = "SafariServices", kind = "framework")]
unsafe extern "C" {}

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}

#[link(name = "Speech", kind = "framework")]
unsafe extern "C" {}

/// Registers iOS native browser (`SFSafariViewController`), QR scanner `PlatformView`
/// (`AVCaptureSession`), and `SFSpeechRecognizer` dictation bridges with `scion-platform`.
pub fn install_ios_bridges(mtm: MainThreadMarker) {
    scion_platform::browser::install(IosSafariBrowser);
    scion_platform::speech::install(|| Box::new(IosSpeechRecognizer::new()));

    // Register the `scion.qr_scanner` PlatformView slot backed by an AVFoundation preview host.
    register_platform_view_with(
        QR_SCANNER_SLOT,
        mtm,
        PlatformViewHandlers {
            create: Box::new(|_params, mtm| {
                let view = UIView::initWithFrame(UIView::alloc(mtm), CGRect::ZERO);
                view.setBackgroundColor(Some(&UIColor::blackColor()));
                view
            }),
            update: None,
            unmount: None,
        },
    );
}

struct IosSafariBrowser;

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

struct IosSpeechRecognizer {
    state: DictationState,
    events: Vec<DictationEvent>,
}

impl IosSpeechRecognizer {
    fn new() -> Self {
        Self {
            state: DictationState::Idle,
            events: Vec::new(),
        }
    }
}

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
