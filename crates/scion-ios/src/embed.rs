//! Embedded native content: `PlatformView` factories, the sandboxed `WKWebView`, and the
//! `UITextView` behind `RichTextInput`.
//!
//! `objc2-web-kit` binds `WKWebView` for macOS only, so WebKit is messaged directly here.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use block2::Block;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, class, define_class, msg_send};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSError, NSObject, NSObjectProtocol, NSString, NSURL, NSURLRequest};
use objc2_ui_kit::{UIScrollViewDelegate, UITextView, UITextViewDelegate, UIView, UIViewAutoresizing};
use scion_core::{
    EventPayload, HandlerId, NavigationDecision, NavigationEvent, NavigationPhase, NativeViewSlot,
    WebViewConfig, WebViewPolicy,
};

use crate::app::enqueue_event_and_flush;

#[link(name = "WebKit", kind = "framework")]
unsafe extern "C" {}

type PlatformViewFactory = Rc<dyn Fn(MainThreadMarker) -> Retained<UIView>>;

thread_local! {
    static PLATFORM_VIEWS: RefCell<HashMap<String, PlatformViewFactory>> =
        RefCell::new(HashMap::new());
}

/// Registers the view that `cx.platform_view(slot)` mounts. Call it before the app builds its UI.
///
/// `factory` runs each time the slot is mounted. The view it returns fills the bounds `taffy`
/// computes, and is released when the node is removed.
pub fn register_platform_view(
    slot: impl Into<NativeViewSlot>,
    _mtm: MainThreadMarker,
    factory: impl Fn(MainThreadMarker) -> Retained<UIView> + 'static,
) {
    PLATFORM_VIEWS.with(|views| {
        views
            .borrow_mut()
            .insert(slot.into().name().to_string(), Rc::new(factory));
    });
}

/// Fills `container` with the view registered for `slot`, if there is one.
pub(crate) fn mount_platform_view(container: &UIView, slot: &NativeViewSlot, mtm: MainThreadMarker) {
    let factory = PLATFORM_VIEWS.with(|views| views.borrow().get(slot.name()).cloned());
    if let Some(factory) = factory {
        let view = factory(mtm);
        view.setFrame(container.bounds());
        view.setAutoresizingMask(
            UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
        );
        container.addSubview(&view);
    }
}

/// Creates a `WKWebView` that keeps no cookies or cache after it is released.
pub(crate) fn new_web_view(_mtm: MainThreadMarker) -> Retained<UIView> {
    // SAFETY: on the main thread. `WKWebView` is a `UIView` subclass and
    // `initWithFrame:configuration:` is its designated initializer.
    unsafe {
        let config: Retained<AnyObject> = msg_send![class!(WKWebViewConfiguration), new];
        let store: Retained<AnyObject> = msg_send![class!(WKWebsiteDataStore), nonPersistentDataStore];
        let _: () = msg_send![&*config, setWebsiteDataStore: &*store];
        let view: Allocated<UIView> = msg_send![class!(WKWebView), alloc];
        msg_send![view, initWithFrame: CGRect::ZERO, configuration: &*config]
    }
}

/// Instance variables stored inside [`ScionWebViewDelegate`].
pub struct WebViewDelegateIvars {
    policy: RefCell<Option<WebViewPolicy>>,
    handler_id: Cell<Option<HandlerId>>,
}

define_class!(
    /// `WKNavigationDelegate` that applies a [`WebViewPolicy`] to every navigation and reports
    /// them to Rust.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionWebViewDelegate"]
    #[ivars = WebViewDelegateIvars]
    pub struct ScionWebViewDelegate;

    unsafe impl NSObjectProtocol for ScionWebViewDelegate {}

    impl ScionWebViewDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_policy(
            &self,
            web_view: &AnyObject,
            action: &AnyObject,
            decision_handler: &Block<dyn Fn(isize)>,
        ) {
            const CANCEL: isize = 0;
            const ALLOW: isize = 1;

            // SAFETY: `action` is a `WKNavigationAction`, whose `request` is never nil.
            let request: Retained<NSURLRequest> = unsafe { msg_send![action, request] };
            let url = request
                .URL()
                .and_then(|url| url.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default();

            // SAFETY: `targetFrame` is nil for `target="_blank"`, and otherwise a `WKFrameInfo`.
            let (new_window, main_frame) = unsafe {
                let frame: Option<Retained<AnyObject>> = msg_send![action, targetFrame];
                match frame {
                    Some(frame) => (false, msg_send![&*frame, isMainFrame]),
                    None => (true, true),
                }
            };
            // The allowlist governs where the page itself can go. Frames inside an allowed page
            // only need a secure scheme.
            if !main_frame {
                let secure = ["https:", "about:"].iter().any(|s| url.starts_with(s));
                decision_handler.call((if secure { ALLOW } else { CANCEL },));
                return;
            }

            match self.decide(&url) {
                NavigationDecision::Allow if new_window => {
                    decision_handler.call((CANCEL,));
                    // SAFETY: `web_view` is the `WKWebView` this delegate is attached to.
                    let _: Option<Retained<AnyObject>> =
                        unsafe { msg_send![web_view, loadRequest: &*request] };
                }
                NavigationDecision::Allow => decision_handler.call((ALLOW,)),
                NavigationDecision::Callback => {
                    decision_handler.call((CANCEL,));
                    self.emit(NavigationPhase::Callback, url);
                }
                NavigationDecision::Block(_) => {
                    decision_handler.call((CANCEL,));
                    self.emit(NavigationPhase::Blocked, url);
                }
            }
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn did_start(&self, web_view: &AnyObject, _navigation: Option<&AnyObject>) {
            self.emit(NavigationPhase::Started, current_url(web_view));
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, web_view: &AnyObject, _navigation: Option<&AnyObject>) {
            self.emit(NavigationPhase::Finished, current_url(web_view));
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(
            &self,
            web_view: &AnyObject,
            _navigation: Option<&AnyObject>,
            error: &NSError,
        ) {
            self.emit_failure(web_view, error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, web_view: &AnyObject, _navigation: Option<&AnyObject>, error: &NSError) {
            self.emit_failure(web_view, error);
        }
    }
);

impl ScionWebViewDelegate {
    /// Creates a delegate that refuses every navigation until [`Self::load`].
    pub(crate) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(WebViewDelegateIvars {
            policy: RefCell::new(None),
            handler_id: Cell::new(None),
        });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }

    pub(crate) fn set_handler(&self, handler_id: HandlerId) {
        self.ivars().handler_id.set(Some(handler_id));
    }

    /// Attaches to `web_view` and loads `config`.
    pub(crate) fn load(&self, web_view: &UIView, config: &WebViewConfig) {
        *self.ivars().policy.borrow_mut() = Some(config.policy().clone());
        let Some(url) = NSURL::URLWithString(&NSString::from_str(config.url())) else {
            self.emit(NavigationPhase::Failed, config.url().to_string());
            return;
        };
        let request = NSURLRequest::requestWithURL(&url);
        // SAFETY: `web_view` was created by `new_web_view`. WebKit holds its delegate weakly, so
        // the mounter keeps `self` alive as long as the view.
        unsafe {
            let _: () = msg_send![web_view, setNavigationDelegate: self];
            let _: Option<Retained<AnyObject>> = msg_send![web_view, loadRequest: &*request];
        }
    }

    fn decide(&self, url: &str) -> NavigationDecision {
        self.ivars().policy.borrow().as_ref().map_or(
            NavigationDecision::Block(scion_core::WebViewError::NotHttps),
            |policy| policy.decide(url),
        )
    }

    fn emit(&self, phase: NavigationPhase, url: String) {
        if let Some(handler_id) = self.ivars().handler_id.get() {
            enqueue_event_and_flush(
                handler_id,
                EventPayload::Navigation(NavigationEvent { phase, url }),
            );
        }
    }

    /// Reports a load failure, ignoring the ones caused by [`Self::decide`] cancelling it.
    fn emit_failure(&self, web_view: &AnyObject, error: &NSError) {
        const URL_ERROR_CANCELLED: isize = -999;
        const FRAME_LOAD_INTERRUPTED: isize = 102;
        if !matches!(error.code(), URL_ERROR_CANCELLED | FRAME_LOAD_INTERRUPTED) {
            self.emit(NavigationPhase::Failed, current_url(web_view));
        }
    }
}

fn current_url(web_view: &AnyObject) -> String {
    // SAFETY: `web_view` is a `WKWebView`, whose `URL` is nil before the first load.
    let url: Option<Retained<NSURL>> = unsafe { msg_send![web_view, URL] };
    url.and_then(|url| url.absoluteString())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// Instance variables stored inside [`ScionTextViewDelegate`].
pub struct TextViewDelegateIvars {
    handler_id: HandlerId,
}

define_class!(
    /// `UITextViewDelegate` forwarding edits to Rust.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionTextViewDelegate"]
    #[ivars = TextViewDelegateIvars]
    pub struct ScionTextViewDelegate;

    unsafe impl NSObjectProtocol for ScionTextViewDelegate {}
    unsafe impl UIScrollViewDelegate for ScionTextViewDelegate {}

    unsafe impl UITextViewDelegate for ScionTextViewDelegate {
        #[unsafe(method(textViewDidChange:))]
        fn text_view_did_change(&self, text_view: &UITextView) {
            let text = text_view.text().to_string();
            enqueue_event_and_flush(self.ivars().handler_id, EventPayload::Text(text));
        }
    }
);

impl ScionTextViewDelegate {
    pub(crate) fn new(handler_id: HandlerId, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(TextViewDelegateIvars { handler_id });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }
}
