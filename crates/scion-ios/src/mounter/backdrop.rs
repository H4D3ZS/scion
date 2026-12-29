//! Backdrop-only dismissal for overlay scrims.
//!
//! An overlay's dismiss tap is a `UITapGestureRecognizer` on the full-screen overlay view, so on
//! its own it fires for taps anywhere in the subtree, including blank areas of the sheet or card
//! it presents. [`ScionBackdropDelegate`] restricts it to the backdrop: a touch counts only when
//! every view between the touched view and the overlay is see-through (no visible background),
//! i.e. the finger landed on the scrim. Full-screen transparent layout containers (a lightbox
//! column) still dismiss; an opaque sheet surface does not.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_core_foundation::CGRect;
use objc2_core_graphics::CGColor;
use objc2_foundation::NSObject;
use objc2_ui_kit::{
    UIGestureRecognizer, UIGestureRecognizerDelegate, UINavigationBar, UITabBar, UITapGestureRecognizer, UIToolbar,
    UITouch, UIView, UIVisualEffectView,
};
use scion_core::{EventPayload, HandlerId};

use crate::navigation::stops_backdrop_tap;

/// How opaque the background colour of `view` is; 0 for a view without one.
pub(super) fn background_alpha(view: &UIView) -> f64 {
    view.backgroundColor().map_or(0.0, |c| {
        // SAFETY: the CGColor is borrowed from the retained UIColor for this read only.
        let cg = unsafe { c.CGColor() };
        CGColor::alpha(Some(&cg))
    })
}

/// Whether `view` paints something (the touch landed on content, not the scrim). A material is not a
/// background colour: a panel of Liquid Glass has none.
fn paints_background(view: &UIView) -> bool {
    let alpha = background_alpha(view);
    let material = view.downcast_ref::<UIVisualEffectView>().is_some_and(|view| view.effect().is_some());
    let bar = view.downcast_ref::<UITabBar>().is_some()
        || view.downcast_ref::<UINavigationBar>().is_some()
        || view.downcast_ref::<UIToolbar>().is_some();
    stops_backdrop_tap(alpha, material, bar)
}

/// Whether a touch on `hit` reaches `overlay`'s backdrop.
pub(super) fn is_backdrop(hit: &UIView, overlay: &UIView) -> bool {
    let mut current = Some(hit.retain());
    while let Some(view) = current {
        if &*view == overlay {
            return true;
        }
        if paints_background(&view) {
            return false;
        }
        current = view.superview();
    }
    false
}

define_class!(
    /// Shared `UIGestureRecognizerDelegate` for overlay dismiss taps (see the module docs).
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionBackdropDelegate"]
    pub(super) struct ScionBackdropDelegate;

    unsafe impl NSObjectProtocol for ScionBackdropDelegate {}

    unsafe impl UIGestureRecognizerDelegate for ScionBackdropDelegate {
        #[unsafe(method(gestureRecognizer:shouldReceiveTouch:))]
        fn should_receive(&self, recognizer: &UIGestureRecognizer, touch: &UITouch) -> bool {
            match (touch.view(), recognizer.view()) {
                (Some(hit), Some(overlay)) => is_backdrop(&hit, &overlay),
                _ => true,
            }
        }
    }
);

impl ScionBackdropDelegate {
    pub(super) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(());
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }

    /// Restricts every tap recognizer on `overlay` to backdrop touches.
    pub(super) fn install(&self, overlay: &UIView) {
        let Some(recognizers) = overlay.gestureRecognizers() else {
            return;
        };
        for recognizer in recognizers.iter() {
            if recognizer.downcast_ref::<UITapGestureRecognizer>().is_some() {
                recognizer.setDelegate(Some(ProtocolObject::from_ref(self)));
            }
        }
    }
}

pub(super) struct OverlayViewIvars {
    escape_handler: Cell<Option<HandlerId>>,
}

define_class!(
    /// Container view backing `cx.overlay(..)` portals. Overrides `accessibilityPerformEscape`
    /// so a VoiceOver two-finger Z scrub dismisses a dismissible sheet or dialog.
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionOverlayView"]
    #[ivars = OverlayViewIvars]
    pub(super) struct ScionOverlayView;

    impl ScionOverlayView {
        #[unsafe(method(accessibilityPerformEscape))]
        fn accessibility_perform_escape(&self) -> bool {
            if let Some(handler_id) = self.ivars().escape_handler.get() {
                crate::app::enqueue_event_and_flush(handler_id, EventPayload::Click);
                true
            } else {
                false
            }
        }
    }
);

impl ScionOverlayView {
    pub(super) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(OverlayViewIvars {
            escape_handler: Cell::new(None),
        });
        // SAFETY: `initWithFrame:` is `UIView`'s designated initializer after `set_ivars`.
        unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] }
    }

    pub(super) fn set_escape_handler(&self, handler: HandlerId) {
        self.ivars().escape_handler.set(Some(handler));
    }
}
