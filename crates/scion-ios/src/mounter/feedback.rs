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
//!   `1.0 -> 0.90` and rounds its corners with progress, and commits past the threshold. The top
//!   screen of a stack follows the finger instead, and the one beneath slides in under it.
//!   A page that grew out of a card follows it as a card ([`super::page`]).
//! - Anchored overlays are positioned against the anchor's live window rect every frame.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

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
    UIPanGestureRecognizer, UIScrollView,
    UISpringTimingParameters, UITouch, UIView, UIViewAnimating, UIViewPropertyAnimator,
};
use scion_core::{EventPayload, HandlerId, NodeId, PanEvent, SwipeDirection};
use scion_layout::motion::{
    FeedbackStyle, MODAL_BEHIND_SCALE, PREDICTIVE_BACK_COMMIT, PRESS_SCALE, Spring, place_anchored,
    predictive_back, rubber_band, sheet_dismiss, sheet_dismiss_commits, stack_back,
    stack_back_commits,
};

use super::{IosMounter, any_ref, number_array, pose, uicolor_from_rgba};
use crate::app::enqueue_event_and_flush;
use crate::common::Pose;

const IDENTITY: CGAffineTransform = CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 };

fn affine([a, b, c, d, tx, ty]: [f64; 6]) -> CGAffineTransform {
    CGAffineTransform { a, b, c, d, tx, ty }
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
    /// Pose of the view before it was compressed, while it is.
    resting: Cell<Option<Pose>>,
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
            resting: Cell::new(None),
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
        crate::images::prepare_in(view);
        let ivars = self.ivars();
        let (style, color) = (ivars.style.get(), ivars.color.get());
        let bounds = view.bounds();
        let host = view.layer();
        let clip = CALayer::new();
        clip.setFrame(bounds);
        clip.setMasksToBounds(true);
        clip.setCornerRadius(host.cornerRadius());
        clip.setMaskedCorners(host.maskedCorners());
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
                    let rest = pose(view);
                    let pressed = affine(rest.scaled(f64::from(PRESS_SCALE)).matrix);
                    spring_with_velocity(
                        Spring::brisk(),
                        0.0,
                        MainThreadMarker::from(self),
                        move || {
                            target.setTransform(pressed);
                        },
                    );
                    ivars.resting.set(Some(rest));
                }
            }
        }
        CATransaction::commit();
        *ivars.active.borrow_mut() = Some(clip);
    }

    fn release(&self) {
        let ivars = self.ivars();
        if let Some(rest) = ivars.resting.take()
            && let Some(view) = self.view()
            && let Some(matrix) = rest.unscaled(f64::from(PRESS_SCALE), pose(&view))
        {
            spring_with_velocity(
                Spring::spatial(),
                0.0,
                MainThreadMarker::from(self),
                move || {
                    view.setTransform(affine(matrix));
                },
            );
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
    /// The view's own offset along the axis, from before the drag.
    resting: Cell<CGFloat>,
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
            // The drag moves the view along its axis and leaves the rest of its transform alone.
            let mut tf = view.transform();
            if pan.state() == UIGestureRecognizerState::Began {
                // Re-grabbing a settling rubber band catches its live presentation offset.
                let layer = view.layer();
                if layer.animationKeys().is_some_and(|keys| keys.count() > 0) {
                    // SAFETY: `presentationLayer` is read on the main thread.
                    let live = unsafe { layer.presentationLayer() }
                        .map_or(tf, |p| p.affineTransform());
                    layer.removeAllAnimations();
                    tf = live;
                    view.setTransform(tf);
                } else {
                    ivars.resting.set(if horizontal { tf.tx } else { tf.ty });
                }
            }
            let offset = if horizontal { &mut tf.tx } else { &mut tf.ty };
            let rest = ivars.resting.get();
            match pan.state() {
                UIGestureRecognizerState::Began | UIGestureRecognizerState::Changed => {
                    let base = if pan.state() == UIGestureRecognizerState::Began { *offset - rest } else { 0.0 };
                    let combined = raw + base;
                    let d = if combined.abs() <= limit {
                        combined
                    } else {
                        (limit + CGFloat::from(rubber_band((combined.abs() - limit) as f32, limit as f32))).copysign(combined)
                    };
                    *offset = rest + d;
                    view.setTransform(tf);
                }
                UIGestureRecognizerState::Ended | UIGestureRecognizerState::Cancelled => {
                    let cancelled = pan.state() == UIGestureRecognizerState::Cancelled;
                    let current = *offset - rest;
                    *offset = rest;
                    // Coalesced-touch velocity (every digitizer sample), else UIKit's estimate.
                    let speed = if cancelled {
                        0.0
                    } else {
                        let v = super::velocity::release_velocity(&view)
                            .unwrap_or_else(|| pan.velocityInView(view.superview().as_deref()));
                        if horizontal { v.x } else { v.y }
                    };
                    // Velocity toward home, in path-lengths per second.
                    let launch = if current.abs() > 1.0 { -speed / current } else { 0.0 };
                    let mtm = MainThreadMarker::from(self);
                    spring_with_velocity(ivars.spring.get(), launch, mtm, move || view.setTransform(tf));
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
            resting: Cell::new(0.0),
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

/// How far from the edge a finger may come down to take the screen back, in points. An ordinary pan with this rule, and not
/// UIKit's screen edge recognizer: on iOS 26.3 that one heard nothing of a swipe that a test or an assistive tool makes.
const EDGE: CGFloat = 20.0;

/// Predictive-back state.
pub(super) struct BackIvars {
    handler: Cell<Option<HandlerId>>,
    /// Pose of the screen before the gesture, during one.
    resting: Cell<Option<Pose>>,
    edge: RefCell<Option<Retained<UIPanGestureRecognizer>>>,
    /// Whether the screen is the top of a stack, and the screen it would go back to.
    stacked: Cell<bool>,
    beneath: RefCell<Option<Retained<UIView>>>,
    /// The card the screen grew out of, if it did: then it is held as a card and goes back into it.
    way: RefCell<Option<Rc<super::page::Way>>>,
    /// How fast the finger that let the screen go was moving, until an animation takes it over.
    release: Cell<Option<CGFloat>>,
    /// Which way a screen leaves: 1 to the right, and -1 to the left where one reads from right to left.
    side: CGFloat,
}

define_class!(
    /// Leading-edge predictive back for a screen (see module docs).
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionPredictiveBackController"]
    #[ivars = BackIvars]
    pub(super) struct ScionPredictiveBackController;

    unsafe impl NSObjectProtocol for ScionPredictiveBackController {}

    unsafe impl UIGestureRecognizerDelegate for ScionPredictiveBackController {
        /// Only a finger that comes down at the edge the screen came from. Every other one is not even looked at, so that
        /// nothing on the page waits for this.
        #[unsafe(method(gestureRecognizer:shouldReceiveTouch:))]
        fn starts_at_the_edge(&self, edge: &UIGestureRecognizer, touch: &UITouch) -> Bool {
            let Some(window) = edge.view().and_then(|view| view.window()) else { return Bool::NO };
            let (x, width) = (touch.locationInView(Some(&window)).x, window.bounds().size.width);
            Bool::new(if self.ivars().side > 0.0 { x <= EDGE } else { x >= width - EDGE })
        }

        /// And only if it goes inwards. One that goes up or down scrolls the page.
        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn goes_inwards(&self, edge: &UIGestureRecognizer) -> Bool {
            let Some(pan) = edge.downcast_ref::<UIPanGestureRecognizer>() else { return Bool::YES };
            let speed = pan.velocityInView(pan.view().as_deref());
            Bool::new(self.ivars().side * speed.x > speed.y.abs())
        }

        /// What else a finger drags waits for this one: the page that scrolls, and the back gesture of a navigation controller
        /// around Scion, which in an embedded app is the host's. Otherwise one swipe could leave the app's screen instead of the
        /// router's. At the root this recognizer is off, and the host's goes ahead.
        #[unsafe(method(gestureRecognizer:shouldBeRequiredToFailByGestureRecognizer:))]
        fn goes_first(&self, _edge: &UIGestureRecognizer, other: &UIGestureRecognizer) -> Bool {
            Bool::new(other.downcast_ref::<UIPanGestureRecognizer>().is_some())
        }
    }

    impl ScionPredictiveBackController {
        #[unsafe(method(handleEdge:))]
        fn handle_edge(&self, pan: &UIPanGestureRecognizer) {
            let Some(view) = pan.view() else {
                return;
            };
            if let Some(way) = self.way() {
                self.carry(pan, &view, &way);
                return;
            }
            if self.ivars().stacked.get() {
                self.slide(pan, &view);
                return;
            }
            let width = view.bounds().size.width.max(1.0);
            let side = self.ivars().side;
            let tx = (side * pan.translationInView(view.superview().as_deref()).x).max(0.0);
            // Full progress at 45% of the width, as on Android.
            let progress = (tx / (width * 0.45)).min(1.0) as f32;
            let ivars = self.ivars();
            match pan.state() {
                UIGestureRecognizerState::Began | UIGestureRecognizerState::Changed => {
                    let rest = ivars.resting.get().unwrap_or_else(|| {
                        view.setClipsToBounds(true);
                        pose(&view)
                    });
                    ivars.resting.set(Some(rest));
                    let (scale, radius) = predictive_back(progress);
                    let mut tf = affine(rest.scaled(f64::from(scale)).matrix);
                    tf.tx += side * CGFloat::from(progress) * 16.0;
                    view.setTransform(tf);
                    view.layer().setCornerRadius(CGFloat::from(radius));
                    // SAFETY: immutable QuartzCore constant.
                    view.layer().setCornerCurve(unsafe { kCACornerCurveContinuous });
                }
                UIGestureRecognizerState::Ended | UIGestureRecognizerState::Cancelled => {
                    let vx = super::velocity::release_velocity(&view)
                        .map_or_else(|| pan.velocityInView(view.superview().as_deref()).x, |v| v.x);
                    let flung = side * vx > 700.0;
                    let commit = pan.state() == UIGestureRecognizerState::Ended
                        && (progress >= PREDICTIVE_BACK_COMMIT || flung);
                    let rest = affine(ivars.resting.take().unwrap_or_else(|| pose(&view)).matrix);
                    let target = view.clone();
                    let spring = if commit { Spring::effects() } else { Spring::spatial() };
                    spring_with_velocity(spring, 0.0, MainThreadMarker::from(self), move || {
                        target.setTransform(rest);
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
    pub(super) fn attach(
        view: &UIView,
        handler: Option<HandlerId>,
        mtm: MainThreadMarker,
        rtl: bool,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(BackIvars {
            side: if rtl { -1.0 } else { 1.0 },
            handler: Cell::new(handler),
            resting: Cell::new(None),
            edge: RefCell::new(None),
            stacked: Cell::new(false),
            beneath: RefCell::new(None),
            way: RefCell::new(None),
            release: Cell::new(None),
        });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        let controller: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: `controller` implements `handleEdge:` and is retained by the mounter.
        let edge = unsafe {
            UIPanGestureRecognizer::initWithTarget_action(
                mtm.alloc(),
                Some(controller.as_ref()),
                Some(sel!(handleEdge:)),
            )
        };
        edge.setMaximumNumberOfTouches(1);
        edge.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
        view.setUserInteractionEnabled(true);
        view.addGestureRecognizer(&edge);
        super::velocity::install(view, mtm);
        controller.ivars().edge.replace(Some(edge));
        controller
    }

    pub(super) fn set_handler(&self, handler: HandlerId) {
        self.ivars().handler.set(Some(handler));
    }

    /// Makes the screen the top of a stack that goes back to `beneath`.
    pub(super) fn stack_over(&self, beneath: Option<Retained<UIView>>) {
        self.ivars().stacked.set(true);
        self.ivars().beneath.replace(beneath);
    }

    /// Switches the gesture off or on. Switching it off cancels one that is running.
    pub(super) fn set_enabled(&self, enabled: bool) {
        // Not under the borrow: a cancelled recognizer may call back at once.
        let edge = self.ivars().edge.borrow().clone();
        if let Some(edge) = edge {
            edge.setEnabled(enabled);
        }
    }

    /// Takes the recognizer off its view: it does not keep its target alive.
    pub(super) fn detach(&self) {
        let edge = self.ivars().edge.take();
        if let Some(edge) = edge
            && let Some(view) = edge.view()
        {
            view.removeGestureRecognizer(&edge);
        }
        self.ivars().beneath.take();
        if let Some(way) = self.ivars().way.take() {
            way.detach();
        }
    }

    /// Makes the screen one that grew out of a card.
    pub(super) fn set_way(&self, way: Rc<super::page::Way>) {
        if let Some(before) = self.ivars().way.replace(Some(way)) {
            before.detach();
        }
    }

    /// The way to the card the screen grew out of, if it did.
    pub(super) fn way(&self) -> Option<Rc<super::page::Way>> {
        self.ivars().way.borrow().clone()
    }

    /// The speed the finger let the screen go with, for the animation that moves it on.
    pub(super) fn take_release(&self) -> Option<CGFloat> {
        self.ivars().release.take()
    }

    fn tell(&self, payload: EventPayload) {
        if let Some(handler) = self.ivars().handler.get() {
            enqueue_event_and_flush(handler, payload);
        }
    }

    /// The gesture on a page that grew out of a card: the page goes where the finger goes, smaller the further it is, over the
    /// screen it came from. What the handler does at the end sends it into the card; if it does nothing, it goes back to its
    /// place.
    fn carry(&self, pan: &UIPanGestureRecognizer, view: &UIView, way: &Rc<super::page::Way>) {
        let mtm = MainThreadMarker::from(self);
        let around = view.superview();
        let moved = pan.translationInView(around.as_deref());
        match pan.state() {
            UIGestureRecognizerState::Began | UIGestureRecognizerState::Changed => {
                if !way.is_held() {
                    let (at, middle, size) = (pan.locationInView(around.as_deref()), view.center(), view.bounds().size);
                    let from = |at: CGFloat, moved: CGFloat, middle: CGFloat, length: CGFloat| {
                        (at - moved - (middle - length / 2.0)) as f32
                    };
                    let at = (from(at.x, moved.x, middle.x, size.width), from(at.y, moved.y, middle.y, size.height));
                    way.take(view, at, mtm);
                    self.tell(EventPayload::Pan(PanEvent::Began));
                }
                way.drag(view, (moved.x as f32, moved.y as f32), mtm);
            }
            // A recognizer that was switched off reports once more.
            UIGestureRecognizerState::Ended | UIGestureRecognizerState::Cancelled if way.is_held() => {
                let velocity = super::velocity::release_velocity(view)
                    .unwrap_or_else(|| pan.velocityInView(around.as_deref()));
                let side = self.ivars().side;
                let width = view.bounds().size.width.max(1.0) as f32;
                let back = pan.state() == UIGestureRecognizerState::Ended
                    && stack_back_commits((side * moved.x) as f32, (side * velocity.x) as f32, width);
                way.let_go((velocity.x as f32, velocity.y as f32));
                self.tell(if back {
                    EventPayload::Swipe(SwipeDirection::Right)
                } else {
                    EventPayload::Pan(PanEvent::Ended { vx: 0.0, vy: 0.0 })
                });
                if !way.is_flying() {
                    way.settle(view, mtm);
                }
            }
            _ => {}
        }
    }

    /// The gesture on the top screen of a stack. The handler shows the screen beneath when the
    /// gesture starts, and what it does at the end moves both on; if it does nothing (the app
    /// stayed, or the gesture was given up) they spring back.
    fn slide(&self, pan: &UIPanGestureRecognizer, view: &UIView) {
        let ivars = self.ivars();
        let width = view.bounds().size.width.max(1.0) as f32;
        let side = ivars.side;
        let dx = (side * pan.translationInView(view.superview().as_deref()).x) as f32;
        let (top, under) = stack_back(dx, width);
        let at = move |x: f32| CGAffineTransform { tx: side * CGFloat::from(x), ..IDENTITY };
        match pan.state() {
            UIGestureRecognizerState::Began | UIGestureRecognizerState::Changed => {
                if ivars.resting.get().is_none() {
                    ivars.resting.set(Some(pose(view)));
                    self.tell(EventPayload::Pan(PanEvent::Began));
                }
                view.setTransform(at(top));
                if let Some(beneath) = &*ivars.beneath.borrow() {
                    beneath.setTransform(at(under));
                }
            }
            // A recognizer that was switched off reports once more.
            UIGestureRecognizerState::Ended | UIGestureRecognizerState::Cancelled if ivars.resting.take().is_some() => {
                let velocity = super::velocity::release_velocity(view)
                    .map_or_else(|| pan.velocityInView(view.superview().as_deref()).x, |v| v.x);
                let back = pan.state() == UIGestureRecognizerState::Ended
                    && stack_back_commits(top, (side * velocity) as f32, width);
                ivars.release.set(back.then_some(velocity));
                self.tell(if back {
                    EventPayload::Swipe(SwipeDirection::Right)
                } else {
                    EventPayload::Pan(PanEvent::Ended { vx: 0.0, vy: 0.0 })
                });
                ivars.release.set(None);
                if pose(view).matrix == [1.0, 0.0, 0.0, 1.0, side * f64::from(top), 0.0] {
                    let (view, beneath) = (view.retain(), ivars.beneath.borrow().clone());
                    let (_, covered) = stack_back(0.0, width);
                    spring_with_velocity(Spring::effects(), 0.0, MainThreadMarker::from(self), move || {
                        view.setTransform(IDENTITY);
                        if let Some(beneath) = &beneath {
                            beneath.setTransform(at(covered));
                        }
                    });
                }
            }
            _ => {}
        }
    }
}

/// Card-modal dismiss state.
pub(super) struct DismissIvars {
    handler: Cell<Option<HandlerId>>,
    /// Whether a drag is running, so the end of one is told apart from a stray report.
    dragging: Cell<bool>,
    pan: RefCell<Option<Retained<UIPanGestureRecognizer>>>,
    /// The screen the card was presented over.
    beneath: RefCell<Option<Retained<UIView>>>,
}

/// Whether the content under `point` can still be scrolled up, in which case the finger scrolls it
/// instead of taking the card with it — what a sheet does in UIKit.
fn scrolled_away_from_top(card: &UIView, point: CGPoint) -> bool {
    let mut node = card.hitTest_withEvent(point, None);
    while let Some(view) = node {
        if let Some(scroll) = view.downcast_ref::<UIScrollView>() {
            let top = -scroll.adjustedContentInset().top;
            if scroll.contentOffset().y > top + 0.5 {
                return true;
            }
        }
        if std::ptr::eq(Retained::as_ptr(&view), card) {
            return false;
        }
        node = view.superview();
    }
    false
}

define_class!(
    /// Drag-down dismissal for a card modal (see module docs).
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionDismissController"]
    #[ivars = DismissIvars]
    pub(super) struct ScionDismissController;

    unsafe impl NSObjectProtocol for ScionDismissController {}

    unsafe impl UIGestureRecognizerDelegate for ScionDismissController {
        /// Only a downward drag that no scroll view under the finger wants takes the card.
        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn should_begin(&self, recognizer: &UIGestureRecognizer) -> Bool {
            let (Some(pan), Some(view)) = (recognizer.downcast_ref::<UIPanGestureRecognizer>(), recognizer.view())
            else {
                return Bool::NO;
            };
            let moved = pan.translationInView(Some(&view));
            let down = moved.y > 0.0 && moved.y.abs() > moved.x.abs();
            Bool::new(down && !scrolled_away_from_top(&view, pan.locationInView(Some(&view))))
        }

        /// The card's own content keeps working while the card is being pulled down.
        #[unsafe(method(gestureRecognizer:shouldRecognizeSimultaneouslyWithGestureRecognizer:))]
        fn simultaneous(&self, _a: &UIGestureRecognizer, _b: &UIGestureRecognizer) -> Bool {
            Bool::YES
        }
    }

    impl ScionDismissController {
        #[unsafe(method(handleCard:))]
        fn handle_card(&self, pan: &UIPanGestureRecognizer) {
            let Some(view) = pan.view() else {
                return;
            };
            let ivars = self.ivars();
            let height = view.bounds().size.height.max(1.0) as f32;
            let dy = pan.translationInView(view.superview().as_deref()).y as f32;
            let (offset, behind) = sheet_dismiss(dy, height);
            let down = |y: f32| CGAffineTransform { ty: CGFloat::from(y), ..IDENTITY };
            let smaller = |s: f32| CGAffineTransform { a: CGFloat::from(s), d: CGFloat::from(s), ..IDENTITY };
            match pan.state() {
                UIGestureRecognizerState::Began | UIGestureRecognizerState::Changed => {
                    if !ivars.dragging.replace(true) {
                        self.tell(EventPayload::Pan(PanEvent::Began));
                    }
                    view.setTransform(down(offset));
                    if let Some(beneath) = &*ivars.beneath.borrow() {
                        beneath.setTransform(smaller(behind));
                    }
                }
                // A recognizer that was switched off reports once more.
                UIGestureRecognizerState::Ended | UIGestureRecognizerState::Cancelled if ivars.dragging.replace(false) => {
                    let velocity = super::velocity::release_velocity(&view)
                        .map_or_else(|| pan.velocityInView(view.superview().as_deref()).y, |v| v.y);
                    let gone = pan.state() == UIGestureRecognizerState::Ended
                        && sheet_dismiss_commits(offset, velocity as f32, height);
                    self.tell(if gone {
                        EventPayload::Swipe(SwipeDirection::Down)
                    } else {
                        EventPayload::Pan(PanEvent::Ended { vx: 0.0, vy: 0.0 })
                    });
                    // Nothing moved the card on: it goes home, and the screen behind is covered again.
                    if pose(&view).matrix == [1.0, 0.0, 0.0, 1.0, 0.0, f64::from(offset)] {
                        let (card, beneath) = (view.retain(), ivars.beneath.borrow().clone());
                        spring_with_velocity(Spring::effects(), 0.0, MainThreadMarker::from(self), move || {
                            card.setTransform(IDENTITY);
                            if let Some(beneath) = &beneath {
                                beneath.setTransform(smaller(MODAL_BEHIND_SCALE));
                            }
                        });
                    }
                }
                _ => {}
            }
        }
    }
);

impl ScionDismissController {
    pub(super) fn attach(view: &UIView, handler: Option<HandlerId>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(DismissIvars {
            handler: Cell::new(handler),
            dragging: Cell::new(false),
            pan: RefCell::new(None),
            beneath: RefCell::new(None),
        });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        let controller: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: `controller` implements `handleCard:` and is retained by the mounter.
        let pan = unsafe {
            UIPanGestureRecognizer::initWithTarget_action(mtm.alloc(), Some(controller.as_ref()), Some(sel!(handleCard:)))
        };
        pan.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
        view.setUserInteractionEnabled(true);
        view.addGestureRecognizer(&pan);
        super::velocity::install(view, mtm);
        controller.ivars().pan.replace(Some(pan));
        controller
    }

    pub(super) fn set_handler(&self, handler: HandlerId) {
        self.ivars().handler.set(Some(handler));
    }

    /// Names the screen the card was presented over, which grows back as the card leaves.
    pub(super) fn over(&self, beneath: Option<Retained<UIView>>) {
        self.ivars().beneath.replace(beneath);
    }

    /// Switches the gesture off or on. Switching it off cancels one that is running.
    pub(super) fn set_enabled(&self, enabled: bool) {
        // Not under the borrow: a cancelled recognizer may call back at once.
        let pan = self.ivars().pan.borrow().clone();
        if let Some(pan) = pan {
            pan.setEnabled(enabled);
        }
    }

    /// Takes the recognizer off its view: it does not keep its target alive.
    pub(super) fn detach(&self) {
        let pan = self.ivars().pan.take();
        if let Some(pan) = pan
            && let Some(view) = pan.view()
        {
            view.removeGestureRecognizer(&pan);
        }
        self.ivars().beneath.take();
    }

    fn tell(&self, payload: EventPayload) {
        if let Some(handler) = self.ivars().handler.get() {
            enqueue_event_and_flush(handler, payload);
        }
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
