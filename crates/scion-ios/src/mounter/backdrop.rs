//! Backdrop-only dismissal for overlay scrims.
//!
//! An overlay's dismiss tap is a `UITapGestureRecognizer` on the full-screen overlay view, so on
//! its own it fires for taps anywhere in the subtree, including blank areas of the sheet or card
//! it presents. [`ScionBackdropDelegate`] restricts it to the backdrop: a touch counts only when
//! every view between the touched view and the overlay is see-through (no visible background),
//! i.e. the finger landed on the scrim. Full-screen transparent layout containers (a lightbox
//! column) still dismiss; an opaque sheet surface does not.

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_core_graphics::CGColor;
use objc2_foundation::NSObject;
use objc2_ui_kit::{UIGestureRecognizer, UIGestureRecognizerDelegate, UITapGestureRecognizer, UITouch, UIView};

/// Whether `view` paints a visible background (the touch landed on content, not the scrim).
fn paints_background(view: &UIView) -> bool {
    view.backgroundColor().is_some_and(|c| {
        // SAFETY: the CGColor is borrowed from the retained UIColor for this read only.
        let cg = unsafe { c.CGColor() };
        CGColor::alpha(Some(&cg)) > 0.01
    })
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
