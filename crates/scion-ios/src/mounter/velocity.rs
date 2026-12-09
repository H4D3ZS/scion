//! Release velocity from coalesced touches (`UIEvent.coalescedTouches(for:)`).
//!
//! UIKit delivers one `touchesMoved` per display frame, but 120Hz-240Hz digitizers sample
//! several positions in between; those arrive as coalesced touches, each with its own hardware
//! timestamp. [`ScionVelocityObserver`] feeds every one of them into a
//! [`VelocityTracker`] (a least-squares fit over the last 100ms), so a flick's release velocity
//! is just as smooth on a 60Hz iPad as on a 120Hz ProMotion iPhone. It never recognizes,
//! cancels or delays anything; pan handlers read [`release_velocity`] when their gesture ends.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSObjectProtocol, NSSet};
use objc2_ui_kit::{
    UIEvent, UIGestureRecognizer, UIGestureRecognizerDelegate, UIGestureRecognizerState, UITouch, UIView,
};
use scion_layout::motion::VelocityTracker;

pub(crate) struct VelocityIvars {
    tracker: RefCell<VelocityTracker>,
}

define_class!(
    /// Samples every coalesced touch on its view into a velocity tracker. Never recognizes.
    #[unsafe(super(UIGestureRecognizer))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionVelocityObserver"]
    #[ivars = VelocityIvars]
    pub(crate) struct ScionVelocityObserver;

    unsafe impl NSObjectProtocol for ScionVelocityObserver {}

    unsafe impl UIGestureRecognizerDelegate for ScionVelocityObserver {
        #[unsafe(method(gestureRecognizer:shouldRecognizeSimultaneouslyWithGestureRecognizer:))]
        fn simultaneous(&self, _a: &UIGestureRecognizer, _b: &UIGestureRecognizer) -> Bool {
            Bool::YES
        }
    }

    impl ScionVelocityObserver {
        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: forwarding the override to `UIGestureRecognizer`.
            let _: () = unsafe { msg_send![super(self), touchesBegan: touches, withEvent: event] };
            self.ivars().tracker.borrow_mut().reset();
            self.sample(touches, event);
        }

        #[unsafe(method(touchesMoved:withEvent:))]
        fn touches_moved(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: forwarding the override to `UIGestureRecognizer`.
            let _: () = unsafe { msg_send![super(self), touchesMoved: touches, withEvent: event] };
            self.sample(touches, event);
        }

        #[unsafe(method(touchesEnded:withEvent:))]
        fn touches_ended(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: forwarding the override to `UIGestureRecognizer`.
            let _: () = unsafe { msg_send![super(self), touchesEnded: touches, withEvent: event] };
            self.sample(touches, event);
            self.setState(UIGestureRecognizerState::Failed);
        }

        #[unsafe(method(touchesCancelled:withEvent:))]
        fn touches_cancelled(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: forwarding the override to `UIGestureRecognizer`.
            let _: () = unsafe { msg_send![super(self), touchesCancelled: touches, withEvent: event] };
            self.setState(UIGestureRecognizerState::Failed);
        }
    }
);

impl ScionVelocityObserver {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(VelocityIvars { tracker: RefCell::new(VelocityTracker::new()) });
        // SAFETY: `init` is `UIGestureRecognizer`'s plain initializer (no target/action).
        let observer: Retained<Self> = unsafe { msg_send![super(this), init] };
        observer.setCancelsTouchesInView(false);
        observer.setDelaysTouchesEnded(false);
        observer.setDelegate(Some(ProtocolObject::from_ref(&*observer)));
        observer
    }

    /// Adds every coalesced sample of the first touch, in window coordinates.
    fn sample(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
        let Some(touch) = touches.anyObject() else { return };
        let coalesced = event.coalescedTouchesForTouch(&touch);
        let mut tracker = self.ivars().tracker.borrow_mut();
        let mut add = |t: &UITouch| {
            let p = t.locationInView(None);
            tracker.add(t.timestamp(), p.x as f32, p.y as f32);
        };
        match coalesced {
            Some(all) if !all.is_empty() => all.iter().for_each(|t| add(&t)),
            _ => add(&touch),
        }
    }
}

/// Installs the observer on `view` once.
pub(super) fn install(view: &UIView, mtm: MainThreadMarker) {
    if observer(view).is_none() {
        view.addGestureRecognizer(&ScionVelocityObserver::new(mtm));
    }
}

fn observer(view: &UIView) -> Option<Retained<ScionVelocityObserver>> {
    view.gestureRecognizers()?
        .iter()
        .find_map(|g| g.downcast::<ScionVelocityObserver>().ok())
}

/// Release velocity (points per second, window axes) measured on `view`, if it has an observer
/// with at least two samples.
pub(super) fn release_velocity(view: &UIView) -> Option<CGPoint> {
    let observer = observer(view)?;
    let tracker = observer.ivars().tracker.borrow();
    (tracker.len() >= 2).then(|| {
        let (x, y) = tracker.velocity();
        CGPoint { x: f64::from(x), y: f64::from(y) }
    })
}
