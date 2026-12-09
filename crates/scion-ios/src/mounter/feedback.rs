//! Touch-origin feedback, rubber-band drags, predictive back and anchored surfaces.
//!
//! - [`ScionFeedbackRecognizer`] observes touches on a control without ever recognizing, so it
//!   never delays or steals taps, scrolls or swipes. On touch-down it plays the theme's
//!   [`FeedbackStyle`] from the finger's exact local point: a radial ink ripple (Material 3), an
//!   active ring plus `0.97` compression (shadcn / editorial), or a specular bloom (glass). It
//!   releases in `reset`, which UIKit calls on lift-off *and* when a scroll claims the touch, so
//!   ink never lingers on a row that started scrolling.
//! - [`ScionRubberBandController`] drags a view along one axis with the shared
//!   [`rubber_band`] resistance and springs it home carrying the real release velocity.
//! - [`ScionPredictiveBackController`] drives the leading-edge back gesture: the screen scales
//!   `1.0 -> 0.90` and rounds its corners with progress, and commits past the threshold.
//! - Anchored overlays are positioned against the anchor's live window rect every frame.

use std::cell::{Cell, RefCell};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::{CGAffineTransform, CGFloat, CGPoint, CGRect, CGSize, CGVector};
use objc2_foundation::{NSNumber, NSObject, NSObjectProtocol, NSSet, NSString};
use objc2_quartz_core::{
    CABasicAnimation, CAGradientLayer, CALayer, CAMediaTiming, CAMediaTimingFunction, CATransaction,
    kCACornerCurveContinuous, kCAGradientLayerRadial, kCAMediaTimingFunctionEaseOut,
};
use objc2_ui_kit::{
    UIControl, UIEvent, UIGestureRecognizer, UIGestureRecognizerDelegate, UIGestureRecognizerState,
    UIPanGestureRecognizer, UIRectEdge, UIScreenEdgePanGestureRecognizer, UISpringTimingParameters,
    UITouch, UIView, UIViewAnimating, UIViewPropertyAnimator,
};
use scion_core::{EventPayload, HandlerId, NodeId, SwipeDirection};
use scion_layout::motion::{
    FeedbackStyle, PREDICTIVE_BACK_COMMIT, PRESS_SCALE, Spring, place_anchored, predictive_back,
    rubber_band,
};

use super::{IosMounter, any_ref, number_array, uicolor_from_rgba};
use crate::app::enqueue_event_and_flush;

const IDENTITY: CGAffineTransform = CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 };

fn scaled(s: CGFloat) -> CGAffineTransform {
    CGAffineTransform { a: s, b: 0.0, c: 0.0, d: s, tx: 0.0, ty: 0.0 }
}

/// Springs `body` on `spring`, launching with `velocity` (path-lengths per second).
pub(super) fn spring_with_velocity(spring: Spring, velocity: CGFloat, mtm: MainThreadMarker, body: impl Fn() + 'static) {
    let params = UISpringTimingParameters::initWithDampingRatio_initialVelocity(
        mtm.alloc(),
        CGFloat::from(spring.damping_ratio.clamp(0.1, 1.0)),
        CGVector { dx: velocity, dy: velocity },
    );
    let animator = UIViewPropertyAnimator::initWithDuration_timingParameters(
        mtm.alloc(),
        f64::from(spring.response.max(0.05)) * 1.6,
        ProtocolObject::from_ref(&*params),
    );
    let block = RcBlock::new(body);
    animator.addAnimations(&block);
    animator.setUserInteractionEnabled(true);
    animator.startAnimation();
}

fn basic(key: &str, from: f64, to: f64, seconds: f64) -> Retained<CABasicAnimation> {
    let anim = CABasicAnimation::animationWithKeyPath(Some(&NSString::from_str(key)));
    let (f, t) = (NSNumber::numberWithDouble(from), NSNumber::numberWithDouble(to));
    // SAFETY: NSNumber values for scalar key paths; a static timing-function name.
    unsafe {
        anim.setFromValue(Some(any_ref(&*f)));
        anim.setToValue(Some(any_ref(&*t)));
        anim.setTimingFunction(Some(&CAMediaTimingFunction::functionWithName(kCAMediaTimingFunctionEaseOut)));
    }
    anim.setDuration(seconds);
    crate::pacing::pace_animation(&anim);
    anim
}

/// A radial gradient disc of `color` with a soft outer edge, `radius` around `center`.
fn radial_disc(center: CGPoint, radius: CGFloat, color: u32, soft_from: f64) -> Retained<CAGradientLayer> {
    let disc = CAGradientLayer::new();
    // SAFETY: static gradient type constant.
    disc.setType(unsafe { kCAGradientLayerRadial });
    disc.setFrame(CGRect::new(
        CGPoint::new(center.x - radius, center.y - radius),
        CGSize::new(radius * 2.0, radius * 2.0),
    ));
    disc.setStartPoint(CGPoint::new(0.5, 0.5));
    disc.setEndPoint(CGPoint::new(1.0, 1.0));
    let (solid, clear) = (uicolor_from_rgba(color), uicolor_from_rgba(color & 0xFFFF_FF00));
    // SAFETY: CGColors are borrowed from retained UIColors while the array retains them.
    unsafe {
        let (a, b) = (solid.CGColor(), clear.CGColor());
        let ptrs: [*const AnyObject; 3] = [
            (&*a as *const _ as *const AnyObject),
            (&*a as *const _ as *const AnyObject),
            (&*b as *const _ as *const AnyObject),
        ];
        let colors: Retained<objc2_foundation::NSArray<AnyObject>> = msg_send![
            <objc2_foundation::NSArray<AnyObject> as objc2::ClassType>::class(),
            arrayWithObjects: ptrs.as_ptr(),
            count: 3usize
        ];
        disc.setColors(Some(&colors));
    }
    disc.setLocations(Some(&number_array(&[0.0, soft_from, 1.0])));
    disc
}

/// Live feedback state for one press.
pub(super) struct FeedbackIvars {
    style: Cell<FeedbackStyle>,
    color: Cell<u32>,
    active: RefCell<Option<Retained<CALayer>>>,
    pressed: Cell<bool>,
}

define_class!(
    /// Touch observer playing touch-origin feedback (see the module docs). Never recognizes.
    #[unsafe(super(UIGestureRecognizer))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionFeedbackRecognizer"]
    #[ivars = FeedbackIvars]
    pub(super) struct ScionFeedbackRecognizer;

    unsafe impl NSObjectProtocol for ScionFeedbackRecognizer {}

    unsafe impl UIGestureRecognizerDelegate for ScionFeedbackRecognizer {
        #[unsafe(method(gestureRecognizer:shouldRecognizeSimultaneouslyWithGestureRecognizer:))]
        fn simultaneous(&self, _a: &UIGestureRecognizer, _b: &UIGestureRecognizer) -> Bool {
            Bool::YES
        }
    }

    impl ScionFeedbackRecognizer {
        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: forwarding the override to `UIGestureRecognizer`.
            let _: () = unsafe { msg_send![super(self), touchesBegan: touches, withEvent: event] };
            if let Some(view) = self.view() {
                let point = self.locationInView(Some(&view));
                self.press(&view, point);
            }
        }

        #[unsafe(method(touchesEnded:withEvent:))]
        fn touches_ended(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: forwarding the override to `UIGestureRecognizer`.
            let _: () = unsafe { msg_send![super(self), touchesEnded: touches, withEvent: event] };
            self.setState(UIGestureRecognizerState::Failed);
        }

        #[unsafe(method(touchesCancelled:withEvent:))]
        fn touches_cancelled(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: forwarding the override to `UIGestureRecognizer`.
            let _: () = unsafe { msg_send![super(self), touchesCancelled: touches, withEvent: event] };
            self.setState(UIGestureRecognizerState::Failed);
        }

        #[unsafe(method(reset))]
        fn reset_press(&self) {
            // SAFETY: forwarding the override to `UIGestureRecognizer`.
            let _: () = unsafe { msg_send![super(self), reset] };
            self.release();
        }
    }
);

impl ScionFeedbackRecognizer {
    pub(super) fn new(style: FeedbackStyle, color: u32, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(FeedbackIvars {
            style: Cell::new(style),
            color: Cell::new(color),
            active: RefCell::new(None),
            pressed: Cell::new(false),
        });
        // SAFETY: `init` is `UIGestureRecognizer`'s plain initializer (no target/action).
        let recognizer: Retained<Self> = unsafe { msg_send![super(this), init] };
        recognizer.setCancelsTouchesInView(false);
        recognizer.setDelaysTouchesEnded(false);
        recognizer.setDelegate(Some(ProtocolObject::from_ref(&*recognizer)));
        recognizer
    }

    pub(super) fn restyle(&self, style: FeedbackStyle, color: u32) {
        self.ivars().style.set(style);
        self.ivars().color.set(color);
    }

    fn press(&self, view: &UIView, point: CGPoint) {
        self.release();
        let ivars = self.ivars();
        let (style, color) = (ivars.style.get(), ivars.color.get());
        let bounds = view.bounds();
        let host = view.layer();
        let clip = CALayer::new();
        clip.setFrame(bounds);
        clip.setMasksToBounds(true);
        clip.setCornerRadius(host.cornerRadius());
        // SAFETY: immutable QuartzCore constant.
        clip.setCornerCurve(unsafe { kCACornerCurveContinuous });
        let (w, h) = (bounds.size.width, bounds.size.height);
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        match style {
            FeedbackStyle::Ripple => {
                // Reach the farthest corner so the ink always covers the whole control.
                let reach = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)]
                    .iter()
                    .map(|(x, y)| ((point.x - x).powi(2) + (point.y - y).powi(2)).sqrt())
                    .fold(0.0, CGFloat::max);
                let disc = radial_disc(point, reach.max(8.0), color, 0.78);
                disc.addAnimation_forKey(&basic("transform.scale", 0.08, 1.0, 0.42), None);
                disc.addAnimation_forKey(&basic("opacity", 0.0, 1.0, 0.08), None);
                clip.addSublayer(&disc);
                host.insertSublayer_atIndex(&clip, 0);
            }
            FeedbackStyle::Bloom => {
                let radius = w.min(h).max(24.0) * 0.75;
                let disc = radial_disc(point, radius, color, 0.0);
                disc.addAnimation_forKey(&basic("transform.scale", 0.5, 1.0, 0.24), None);
                disc.addAnimation_forKey(&basic("opacity", 0.0, 1.0, 0.12), None);
                clip.addSublayer(&disc);
                host.addSublayer(&clip);
            }
            FeedbackStyle::Compress => {
                let ring = uicolor_from_rgba(color);
                clip.setBorderWidth(1.0);
                // SAFETY: the CGColor is borrowed from a retained UIColor for this call.
                unsafe { clip.setBorderColor(Some(&ring.CGColor())) };
                clip.addAnimation_forKey(&basic("opacity", 0.0, 1.0, 0.1), None);
                host.addSublayer(&clip);
                // Controls run their own press animation; plain tappable views compress here.
                if view.downcast_ref::<UIControl>().is_none() {
                    let target = view.retain();
                    spring_with_velocity(Spring::snappy(), 0.0, MainThreadMarker::from(self), move || {
                        target.setTransform(scaled(CGFloat::from(PRESS_SCALE)));
                    });
                    self.ivars().pressed.set(true);
                }
            }
        }
        CATransaction::commit();
        *ivars.active.borrow_mut() = Some(clip);
    }

    fn release(&self) {
        let ivars = self.ivars();
        if ivars.pressed.replace(false)
            && let Some(view) = self.view()
        {
            spring_with_velocity(Spring::spatial(), 0.0, MainThreadMarker::from(self), move || {
                view.setTransform(IDENTITY);
            });
        }
        let Some(layer) = ivars.active.borrow_mut().take() else {
            return;
        };
        let seconds = if ivars.style.get() == FeedbackStyle::Ripple { 0.32 } else { 0.22 };
        CATransaction::begin();
        let done = layer.clone();
        let remove = RcBlock::new(move || done.removeFromSuperlayer());
        // SAFETY: the block only touches a retained layer on the main thread.
        unsafe { CATransaction::setCompletionBlock(Some(&remove)) };
        layer.setOpacity(0.0);
        layer.addAnimation_forKey(&basic("opacity", 1.0, 0.0, seconds), Some(&NSString::from_str("fade")));
        CATransaction::commit();
    }
}

/// Rubber-band drag state.
pub(super) struct RubberIvars {
    horizontal: Cell<bool>,
    limit: Cell<CGFloat>,
    spring: Cell<Spring>,
}

define_class!(
    /// One-axis drag with asymptotic resistance past a free-travel limit (see module docs).
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionRubberBandController"]
    #[ivars = RubberIvars]
    pub(super) struct ScionRubberBandController;

    unsafe impl NSObjectProtocol for ScionRubberBandController {}

    unsafe impl UIGestureRecognizerDelegate for ScionRubberBandController {
        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn should_begin(&self, recognizer: &UIGestureRecognizer) -> Bool {
            let Some(pan) = recognizer.downcast_ref::<UIPanGestureRecognizer>() else {
                return Bool::YES;
            };
            let v = pan.velocityInView(recognizer.view().as_deref());
            Bool::new((v.x.abs() > v.y.abs()) == self.ivars().horizontal.get())
        }
    }

    impl ScionRubberBandController {
        #[unsafe(method(handlePan:))]
        fn handle_pan(&self, pan: &UIPanGestureRecognizer) {
            let Some(view) = pan.view() else {
                return;
            };
            let ivars = self.ivars();
            let horizontal = ivars.horizontal.get();
            let limit = ivars.limit.get().max(1.0);
            let t = pan.translationInView(view.superview().as_deref());
            let raw = if horizontal { t.x } else { t.y };
            match pan.state() {
                UIGestureRecognizerState::Began | UIGestureRecognizerState::Changed => {
                    let d = if raw.abs() <= limit {
                        raw
                    } else {
                        (limit + CGFloat::from(rubber_band((raw.abs() - limit) as f32, limit as f32))).copysign(raw)
                    };
                    let mut tf = IDENTITY;
                    if horizontal { tf.tx = d } else { tf.ty = d }
                    view.setTransform(tf);
                }
                UIGestureRecognizerState::Ended | UIGestureRecognizerState::Cancelled => {
                    let current = if horizontal { view.transform().tx } else { view.transform().ty };
                    // Coalesced-touch velocity (every digitizer sample), else UIKit's estimate.
                    let v = super::velocity::release_velocity(&view)
                        .unwrap_or_else(|| pan.velocityInView(view.superview().as_deref()));
                    let speed = if horizontal { v.x } else { v.y };
                    // Velocity toward home, in path-lengths per second.
                    let launch = if current.abs() > 1.0 { -speed / current } else { 0.0 };
                    let mtm = MainThreadMarker::from(self);
                    spring_with_velocity(ivars.spring.get(), launch, mtm, move || view.setTransform(IDENTITY));
                }
                _ => {}
            }
        }
    }
);

impl ScionRubberBandController {
    pub(super) fn attach(view: &UIView, horizontal: bool, limit: f32, spring: Spring, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(RubberIvars {
            horizontal: Cell::new(horizontal),
            limit: Cell::new(CGFloat::from(limit)),
            spring: Cell::new(spring),
        });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        let controller: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: `controller` implements `handlePan:` and is retained by the mounter.
        let pan = unsafe {
            UIPanGestureRecognizer::initWithTarget_action(mtm.alloc(), Some(controller.as_ref()), Some(sel!(handlePan:)))
        };
        pan.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
        view.setUserInteractionEnabled(true);
        view.addGestureRecognizer(&pan);
        super::velocity::install(view, mtm);
        controller
    }
}

/// Predictive-back state.
pub(super) struct BackIvars {
    handler: Cell<Option<HandlerId>>,
    clipped: Cell<bool>,
}

define_class!(
    /// Leading-edge predictive back for a screen (see module docs).
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionPredictiveBackController"]
    #[ivars = BackIvars]
    pub(super) struct ScionPredictiveBackController;

    unsafe impl NSObjectProtocol for ScionPredictiveBackController {}

    impl ScionPredictiveBackController {
        #[unsafe(method(handleEdge:))]
        fn handle_edge(&self, pan: &UIScreenEdgePanGestureRecognizer) {
            let Some(view) = pan.view() else {
                return;
            };
            let width = view.bounds().size.width.max(1.0);
            let tx = pan.translationInView(view.superview().as_deref()).x.max(0.0);
            // Full progress at 45% of the width, as on Android.
            let progress = (tx / (width * 0.45)).min(1.0) as f32;
            let ivars = self.ivars();
            match pan.state() {
                UIGestureRecognizerState::Began | UIGestureRecognizerState::Changed => {
                    if !ivars.clipped.replace(true) {
                        view.setClipsToBounds(true);
                    }
                    let (scale, radius) = predictive_back(progress);
                    let mut tf = scaled(CGFloat::from(scale));
                    tf.tx = CGFloat::from(progress) * 16.0;
                    view.setTransform(tf);
                    view.layer().setCornerRadius(CGFloat::from(radius));
                    // SAFETY: immutable QuartzCore constant.
                    view.layer().setCornerCurve(unsafe { kCACornerCurveContinuous });
                }
                UIGestureRecognizerState::Ended | UIGestureRecognizerState::Cancelled => {
                    let vx = super::velocity::release_velocity(&view)
                        .map_or_else(|| pan.velocityInView(view.superview().as_deref()).x, |v| v.x);
                    let flung = vx > 700.0;
                    let commit = pan.state() == UIGestureRecognizerState::Ended
                        && (progress >= PREDICTIVE_BACK_COMMIT || flung);
                    ivars.clipped.set(false);
                    let target = view.clone();
                    let spring = if commit { Spring::effects() } else { Spring::spatial() };
                    spring_with_velocity(spring, 0.0, MainThreadMarker::from(self), move || {
                        target.setTransform(IDENTITY);
                        target.layer().setCornerRadius(0.0);
                    });
                    view.setClipsToBounds(false);
                    if commit && let Some(handler) = ivars.handler.get() {
                        enqueue_event_and_flush(handler, EventPayload::Swipe(SwipeDirection::Right));
                    }
                }
                _ => {}
            }
        }
    }
);

impl ScionPredictiveBackController {
    pub(super) fn attach(view: &UIView, handler: Option<HandlerId>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(BackIvars { handler: Cell::new(handler), clipped: Cell::new(false) });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        let controller: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: `controller` implements `handleEdge:` and is retained by the mounter.
        let edge = unsafe {
            UIScreenEdgePanGestureRecognizer::initWithTarget_action(
                mtm.alloc(),
                Some(controller.as_ref()),
                Some(sel!(handleEdge:)),
            )
        };
        edge.setEdges(UIRectEdge::Left);
        view.setUserInteractionEnabled(true);
        view.addGestureRecognizer(&edge);
        super::velocity::install(view, mtm);
        controller
    }

    pub(super) fn set_handler(&self, handler: HandlerId) {
        self.ivars().handler.set(Some(handler));
    }
}

impl IosMounter {
    /// Attaches (or restyles) touch-origin feedback on `id`.
    pub(super) fn attach_feedback(&mut self, id: NodeId, style: FeedbackStyle, color: u32) {
        if let Some(existing) = self.feedback.get(&id) {
            existing.restyle(style, color);
            return;
        }
        let Some(view) = self.views.get(&id).cloned() else {
            return;
        };
        let recognizer = ScionFeedbackRecognizer::new(style, color, self.mtm);
        view.setUserInteractionEnabled(true);
        view.addGestureRecognizer(&recognizer);
        self.feedback.insert(id, recognizer);
    }

    /// Re-positions every anchored overlay surface against its anchor's live window rect.
    pub(super) fn fit_anchors(&self) {
        for (&id, &(anchor, gap)) in &self.anchors {
            let (Some(surface), Some(anchor_view)) = (self.views.get(&id), self.views.get(&anchor)) else {
                continue;
            };
            if surface.isHidden() || surface.window().is_none() {
                continue;
            }
            let Some(window) = surface.window() else {
                continue;
            };
            surface.setTransform(IDENTITY);
            let a = anchor_view.convertRect_toView(anchor_view.bounds(), Some(&window));
            let home = surface.convertRect_toView(surface.bounds(), Some(&window));
            let insets = window.safeAreaInsets();
            let wb = window.bounds();
            let margin = 8.0;
            let bounds = (
                (wb.origin.x + insets.left + margin) as f32,
                (wb.origin.y + insets.top + margin) as f32,
                (wb.size.width - insets.left - insets.right - 2.0 * margin) as f32,
                (wb.size.height - insets.top - insets.bottom - 2.0 * margin) as f32,
            );
            let (x, y, _) = place_anchored(
                (a.origin.x as f32, a.origin.y as f32, a.size.width as f32, a.size.height as f32),
                (home.size.width as f32, home.size.height as f32),
                bounds,
                gap,
            );
            let mut tf = IDENTITY;
            tf.tx = CGFloat::from(x) - home.origin.x;
            tf.ty = CGFloat::from(y) - home.origin.y;
            surface.setTransform(tf);
        }
    }
}
