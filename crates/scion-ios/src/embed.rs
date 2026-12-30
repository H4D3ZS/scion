//! Embedded native content: `PlatformView` factories, the sandboxed `WKWebView`, and the
//! `UITextView` behind `RichTextInput`.
//!
//! The plugins' native halves, which can make such views too, are in [`plugins`].
//!
//! `objc2-web-kit` binds `WKWebView` for macOS only, so WebKit is messaged directly here.

pub(crate) mod plugins;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use block2::Block;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, class, define_class, msg_send};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSError, NSObject, NSObjectProtocol, NSString, NSURL, NSURLRequest};
use objc2_ui_kit::{
    UIButton, UIScrollView, UIScrollViewDelegate, UITextField, UITextView, UITextViewDelegate, UIView,
    UIViewAutoresizing,
};
use scion_core::{
    EventKind, EventPayload, GestureOwnership, HandlerId, NativeViewSlot, NavigationDecision,
    NavigationEvent, NavigationPhase, WebViewConfig, WebViewPolicy,
};

use crate::app::enqueue_event_and_flush;

#[link(name = "WebKit", kind = "framework")]
unsafe extern "C" {}

/// Builds the `UIView` for a slot from the node's parameters.
pub type PlatformViewCreate = Box<dyn Fn(&str, MainThreadMarker) -> Retained<UIView>>;
/// Applies new parameters to a mounted view.
pub type PlatformViewUpdate = Box<dyn Fn(&UIView, &str, MainThreadMarker)>;
/// Runs before a mounted view is released.
pub type PlatformViewUnmount = Box<dyn Fn(&UIView, MainThreadMarker)>;

/// What a host registers for one platform-view slot: how to create the `UIView` from the node's
/// creation parameters, how to apply new parameters, and what to do before it is released.
pub struct PlatformViewHandlers {
    /// Builds the view for the node's parameters (JSON by convention; empty when none).
    pub create: PlatformViewCreate,
    /// Applies new parameters to a mounted view (`patch.set_platform_params`). `None` ignores
    /// updates.
    pub update: Option<PlatformViewUpdate>,
    /// Runs when the node is removed, before the view leaves the hierarchy (stop a map's
    /// location updates, tear down a player). `None` for plain views.
    pub unmount: Option<PlatformViewUnmount>,
}

thread_local! {
    static PLATFORM_VIEWS: RefCell<HashMap<String, Rc<PlatformViewHandlers>>> =
        RefCell::new(HashMap::new());
}

/// Registers the view that `cx.platform_view(slot)` mounts. Call it before the app builds its UI.
///
/// `factory` runs each time the slot is mounted. The view it returns fills the bounds `taffy`
/// computes, and is released when the node is removed. For creation / update parameters and an
/// unmount callback use [`register_platform_view_with`].
pub fn register_platform_view(
    slot: impl Into<NativeViewSlot>,
    mtm: MainThreadMarker,
    factory: impl Fn(MainThreadMarker) -> Retained<UIView> + 'static,
) {
    register_platform_view_with(
        slot,
        mtm,
        PlatformViewHandlers {
            create: Box::new(move |_, mtm| factory(mtm)),
            update: None,
            unmount: None,
        },
    );
}

/// Registers the full lifecycle of a platform-view slot: creation from parameters, parameter
/// updates and unmount.
pub fn register_platform_view_with(
    slot: impl Into<NativeViewSlot>,
    _mtm: MainThreadMarker,
    handlers: PlatformViewHandlers,
) {
    PLATFORM_VIEWS.with(|views| {
        views
            .borrow_mut()
            .insert(slot.into().name().to_string(), Rc::new(handlers));
    });
}

/// A mounted platform view: the host view inside its Scion container, and the slot it came from.
pub(crate) struct MountedPlatformView {
    pub(crate) slot: String,
    pub(crate) view: Retained<UIView>,
}

/// Fills `container` with the view registered for `slot`, if there is one. The view fills the
/// container (which clips to its frame and sits in z-order where the node sits), and with
/// [`GestureOwnership::HostFirst`] the enclosing scroll views leave it the touches that begin on it,
/// so a pan on the view never scrolls the page.
pub(crate) fn mount_platform_view(
    container: &UIView,
    slot: &NativeViewSlot,
    params: &str,
    gestures: GestureOwnership,
    mtm: MainThreadMarker,
) -> Option<MountedPlatformView> {
    let handlers = PLATFORM_VIEWS.with(|views| views.borrow().get(slot.name()).cloned())?;
    let view = (handlers.create)(params, mtm);
    view.setFrame(container.bounds());
    view.setAutoresizingMask(UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight);
    container.addSubview(&view);
    if gestures == GestureOwnership::HostFirst {
        // Read by `ScionScrollView` for each touch.
        container.setExclusiveTouch(true);
    }
    Some(MountedPlatformView { slot: slot.name().to_string(), view })
}

define_class!(
    /// The scroll container. Content gets its touches at once, so this decides which of them a drag
    /// takes back to scroll with.
    #[unsafe(super(UIScrollView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionScrollView"]
    pub struct ScionScrollView;

    impl ScionScrollView {
        /// UIKit keeps every touch that begins on a `UIControl`, so a drag from a button or a text
        /// field would not scroll. A slider still keeps its touch, and so does a host-first view.
        #[unsafe(method(touchesShouldCancelInContentView:))]
        fn touches_should_cancel(&self, view: &UIView) -> bool {
            let host_first = std::iter::successors(Some(view.retain()), |v| v.superview())
                .any(|v| v.isExclusiveTouch());
            let tappable = view.downcast_ref::<UIButton>().is_some()
                || view.downcast_ref::<UITextField>().is_some();
            // SAFETY: `UIScrollView` implements this method with this signature.
            !host_first
                && (tappable || unsafe { msg_send![super(self), touchesShouldCancelInContentView: view] })
        }
    }
);

impl ScionScrollView {
    /// Allocates a scroll view with an empty frame.
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `initWithFrame:` is `UIScrollView`'s designated initializer; this subclass has
        // `()` ivars.
        unsafe { msg_send![mtm.alloc::<Self>(), initWithFrame: CGRect::ZERO] }
    }
}

/// Hands `params` to the update handler of the slot `mounted` came from.
pub(crate) fn update_platform_view(mounted: &MountedPlatformView, params: &str, mtm: MainThreadMarker) {
    let handlers = PLATFORM_VIEWS.with(|views| views.borrow().get(&mounted.slot).cloned());
    if let Some(update) = handlers.as_ref().and_then(|h| h.update.as_ref()) {
        update(&mounted.view, params, mtm);
    }
}

/// Runs the slot's unmount handler and detaches the view.
pub(crate) fn unmount_platform_view(mounted: MountedPlatformView, mtm: MainThreadMarker) {
    // When the process ends, the thread may have given up the list before the views. Then nobody is left to tell.
    let handlers = PLATFORM_VIEWS.try_with(|views| views.borrow().get(&mounted.slot).cloned()).ok().flatten();
    if let Some(unmount) = handlers.as_ref().and_then(|h| h.unmount.as_ref()) {
        unmount(&mounted.view, mtm);
    }
    mounted.view.removeFromSuperview();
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
    text_handler: Cell<Option<HandlerId>>,
    focus_handler: Cell<Option<HandlerId>>,
}

define_class!(
    /// `UITextViewDelegate` forwarding edits and focus to Rust.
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
            if let Some(handler) = self.ivars().text_handler.get() {
                enqueue_event_and_flush(handler, EventPayload::Text(text_view.text().to_string()));
            }
        }

        #[unsafe(method(textViewDidBeginEditing:))]
        fn text_view_did_begin_editing(&self, _text_view: &UITextView) {
            self.focus_changed(true);
        }

        #[unsafe(method(textViewDidEndEditing:))]
        fn text_view_did_end_editing(&self, _text_view: &UITextView) {
            self.focus_changed(false);
        }
    }
);

impl ScionTextViewDelegate {
    pub(crate) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TextViewDelegateIvars {
            text_handler: Cell::new(None),
            focus_handler: Cell::new(None),
        });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }

    /// Sends `event` (`TextChanged` or `FocusChanged`) to `handler_id`.
    pub(crate) fn set_handler(&self, event: EventKind, handler_id: HandlerId) {
        match event {
            EventKind::TextChanged => self.ivars().text_handler.set(Some(handler_id)),
            EventKind::FocusChanged => self.ivars().focus_handler.set(Some(handler_id)),
            _ => {}
        }
    }

    fn focus_changed(&self, focused: bool) {
        if let Some(handler) = self.ivars().focus_handler.get() {
            enqueue_event_and_flush(handler, EventPayload::Focus(focused));
        }
    }
}
