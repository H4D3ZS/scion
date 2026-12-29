//! Native iOS platform bridges for Scion Framework:
//! - In-app dismissible browser sheet (`SFSafariViewController` via `SafariServices`) — gated
//!   behind the `sdk-browser` feature so a default build never links `SafariServices`.
//! - Voice dictation bridge: speech permission status only, starting reports unavailable — gated
//!   behind the `voice` feature so a default build never links `Speech`.
//!
//! The QR scanner `PlatformView` (`"scion.qr_scanner"`) and its `AVFoundation` linkage live in the
//! `sdk-camera` module ([`crate::sdk::camera`]); nothing here links `AVFoundation`.

#[cfg(any(feature = "sdk-browser", feature = "voice"))]
use scion_platform::PlatformError;

#[cfg(any(feature = "sdk-browser", feature = "voice"))]
use objc2::{class, msg_send};

#[cfg(feature = "sdk-browser")]
use objc2::{rc::Retained, runtime::AnyObject};
#[cfg(feature = "sdk-browser")]
use objc2::{MainThreadMarker, rc::Weak};
#[cfg(feature = "sdk-browser")]
use objc2_foundation::{NSString, NSURL};
#[cfg(feature = "sdk-browser")]
use objc2_ui_kit::{UIApplication, UIModalPresentationStyle, UIViewController};
#[cfg(feature = "sdk-browser")]
use scion_platform::browser::{BrowserOptions, DismissButtonStyle, InAppBrowser, Presentation};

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

/// Registers the iOS native browser (`SFSafariViewController`) and dictation (unavailable)
/// bridges with `scion-platform`. Each arm compiles only when its feature is enabled, so a default
/// build installs nothing here and links neither `SafariServices` nor `Speech`.
#[cfg(any(feature = "sdk-browser", feature = "voice"))]
pub fn install_ios_bridges() {
    #[cfg(feature = "sdk-browser")]
    scion_platform::browser::install(IosSafariBrowser);
    #[cfg(feature = "voice")]
    scion_platform::speech::install(|| Box::new(IosSpeechRecognizer));
}

#[cfg(feature = "sdk-browser")]
thread_local! {
    /// The browser last presented, for [`InAppBrowser::dismiss`]. Weak: UIKit owns it while it
    /// shows, and the user can close it.
    static PRESENTED: std::cell::RefCell<Option<Weak<UIViewController>>> = const { std::cell::RefCell::new(None) };
}

/// Closes the browser if it is still showing. Main thread only: elsewhere nothing was presented.
#[cfg(feature = "sdk-browser")]
fn dismiss_presented() {
    let browser = PRESENTED
        .with(|cell| cell.borrow_mut().take())
        .and_then(|weak| weak.load());
    if let Some(presenter) = browser.and_then(|browser| browser.presentingViewController()) {
        presenter.dismissViewControllerAnimated_completion(true, None);
    }
}

#[cfg(feature = "sdk-browser")]
struct IosSafariBrowser;

#[cfg(feature = "sdk-browser")]
impl InAppBrowser for IosSafariBrowser {
    fn open(&self, url: &str, options: BrowserOptions) -> Result<(), PlatformError> {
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
        // SAFETY: plain UIKit messages on the main thread; `safari` is released once the presenting
        // controller retains it.
        unsafe {
            let key_window: *mut AnyObject = msg_send![&*app, keyWindow];
            let mut presenter: *mut AnyObject = if key_window.is_null() {
                std::ptr::null_mut()
            } else {
                msg_send![key_window, rootViewController]
            };
            if presenter.is_null() {
                return Err(PlatformError::Unavailable(
                    "no view controller to present the in-app browser on".into(),
                ));
            }
            // A controller that already presents one refuses a second: use the topmost.
            loop {
                let presented: *mut AnyObject = msg_send![presenter, presentedViewController];
                if presented.is_null() {
                    break;
                }
                presenter = presented;
            }
            let alloc: *mut AnyObject = msg_send![class!(SFSafariViewController), alloc];
            let config: Retained<AnyObject> = msg_send![class!(SFSafariViewControllerConfiguration), new];
            let _: () = msg_send![&*config, setEntersReaderIfAvailable: options.prefers_reader];
            let safari: *mut AnyObject = msg_send![alloc, initWithURL: &*ns_url, configuration: &*config];
            if safari.is_null() {
                return Err(PlatformError::System(format!(
                    "cannot open '{url}' in the in-app browser"
                )));
            }
            if let Some(rgba) = options.accent_rgba {
                let _: () = msg_send![safari, setPreferredControlTintColor: &*crate::mounter::uicolor_from_rgba(rgba)];
            }
            // SFSafariViewControllerDismissButtonStyle: Done = 0, Close = 1, Cancel = 2.
            let button = match options.dismiss_button_style {
                DismissButtonStyle::Done => 0isize,
                DismissButtonStyle::Close => 1,
                DismissButtonStyle::Cancel => 2,
            };
            let _: () = msg_send![safari, setDismissButtonStyle: button];
            let style = match options.presentation {
                Presentation::Sheet => UIModalPresentationStyle::PageSheet,
                Presentation::FullScreen => UIModalPresentationStyle::FullScreen,
            };
            let _: () = msg_send![safari, setModalPresentationStyle: style];
            let nil: *mut AnyObject = std::ptr::null_mut();
            let _: () = msg_send![presenter, presentViewController: safari, animated: true, completion: nil];
            let browser = Weak::new(&*safari.cast::<UIViewController>());
            PRESENTED.with(|cell| *cell.borrow_mut() = Some(browser));
            let _: () = msg_send![safari, release];
        }
        Ok(())
    }

    fn dismiss(&self) {
        if MainThreadMarker::new().is_some() {
            dismiss_presented();
        } else {
            dispatch2::DispatchQueue::main().exec_async(dismiss_presented);
        }
    }
}

/// Dictation backend: reads the speech permission, but has no recognizer behind it yet, so
/// [`VoiceDictation::start`] always fails.
#[cfg(feature = "voice")]
struct IosSpeechRecognizer;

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
        DictationState::Unavailable
    }

    fn start(&mut self, _locale: &str) -> Result<(), PlatformError> {
        Err(PlatformError::Unavailable(
            "voice dictation is not implemented on iOS".into(),
        ))
    }

    fn stop(&mut self) {}

    fn drain_events(&mut self) -> Vec<DictationEvent> {
        Vec::new()
    }
}
