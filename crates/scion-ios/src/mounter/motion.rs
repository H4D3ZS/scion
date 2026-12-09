//! Native motion player for `scion_ui::motion` (Core Animation + `UIViewPropertyAnimator`).
//!
//! Drains [`scion_layout::motion`] after every frame's ops and plays each command on the
//! render server: keyframed pops and shakes, odometer text rolls (`CATransition` push), repeating
//! pulses, spring transforms, staggered entrances, a native swipe-to-reveal pan controller, and
//! parallax headers (driven from [`ScionScrollDelegate`]).

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::{CGAffineTransform, CGFloat};
use objc2_foundation::{NSArray, NSNumber, NSObject, NSObjectProtocol, NSString};
use objc2_quartz_core::{
    CABasicAnimation, CACurrentMediaTime, CAKeyframeAnimation, CAMediaTiming,
    CAMediaTimingFunction, CATransition, kCAAnimationCubic, kCAFillModeBackwards,
    kCAMediaTimingFunctionEaseOut, kCATransitionFromBottom, kCATransitionFromTop, kCATransitionPush,
};
use objc2_ui_kit::{
    UIControlEvents, UIGestureRecognizer, UIGestureRecognizerDelegate, UIGestureRecognizerState,
    UIImpactFeedbackGenerator, UIImpactFeedbackStyle, UIPanGestureRecognizer, UIRefreshControl,
    UIScrollView, UIView, UIViewAnimating, UIViewPropertyAnimator,
};
use scion_core::{HandlerId, NodeId, Runtime};
use scion_layout::motion::{MotionCommand, MotionKind, MotionTransform, Spring};

use super::{IosMounter, ScionActionTarget, ScionScrollDelegate, any_ref, number_array};

/// Vertical rise of a staggered entrance (matches `scion_ui::motion::ENTRANCE_OFFSET`).
const ENTRANCE_OFFSET: CGFloat = 12.0;
/// Starting scale of a staggered entrance (matches `scion_ui::motion::ENTRANCE_SCALE`).
const ENTRANCE_SCALE: CGFloat = 0.97;

fn affine(t: MotionTransform) -> CGAffineTransform {
    let (sin, cos) = (t.rotation_rad as CGFloat).sin_cos();
    let s = t.scale as CGFloat;
    CGAffineTransform {
        a: s * cos,
        b: s * sin,
        c: -s * sin,
        d: s * cos,
        tx: t.translate_x as CGFloat,
        ty: t.translate_y as CGFloat,
    }
}

fn identity() -> CGAffineTransform {
    CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 }
}

/// Runs `body` inside a spring `UIViewPropertyAnimator` after `delay` seconds.
fn spring_animate(
    spring: Spring,
    delay: f64,
    mtm: MainThreadMarker,
    body: impl Fn() + 'static,
) {
    let block = block2::RcBlock::new(body);
    let animator = UIViewPropertyAnimator::initWithDuration_dampingRatio_animations(
        mtm.alloc(),
        f64::from(spring.response.max(0.05)),
        CGFloat::from(spring.damping_ratio.clamp(0.1, 1.0)),
        Some(&block),
    );
    animator.setUserInteractionEnabled(true);
    if delay > 0.0 {
        animator.startAnimationAfterDelay(delay);
    } else {
        animator.startAnimation();
    }
}

fn keyframes(key_path: &str, values: &[f64], key_times: &[f64], duration: f64) -> Retained<CAKeyframeAnimation> {
    let anim = CAKeyframeAnimation::animationWithKeyPath(Some(&NSString::from_str(key_path)));
    let vals = number_array(values);
    // SAFETY: `values` is an NSArray of NSNumber, valid for scalar key paths.
    unsafe {
        anim.setValues(Some(&*(Retained::as_ptr(&vals) as *const NSArray)));
    }
    anim.setKeyTimes(Some(&number_array(key_times)));
    // SAFETY: `kCAAnimationCubic` is a valid calculation-mode constant.
    anim.setCalculationMode(unsafe { kCAAnimationCubic });
    anim.setDuration(duration);
    anim
}

#[allow(deprecated)]
fn impact(style: UIImpactFeedbackStyle, mtm: MainThreadMarker) {
    let generator = UIImpactFeedbackGenerator::initWithStyle(mtm.alloc(), style);
    generator.impactOccurred();
}

impl IosMounter {
    /// Returns (creating and installing on first use) the delegate of scroll view `id`.
    pub(super) fn scroll_delegate(&mut self, id: NodeId) -> Option<Retained<ScionScrollDelegate>> {
        if let Some(existing) = self.scroll_delegates.get(&id) {
            return Some(existing.clone());
        }
        let scroll = self.views.get(&id)?.downcast_ref::<UIScrollView>()?.retain();
        let delegate = ScionScrollDelegate::new(self.mtm);
        // SAFETY: the delegate is retained in `self.scroll_delegates` for the view's lifetime.
        unsafe {
            scroll.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        }
        self.scroll_delegates.insert(id, delegate.clone());
        Some(delegate)
    }

    /// Wires a scroll view's native pull-to-refresh control to `handler_id`.
    pub(super) fn bind_refresh(&mut self, id: NodeId, handler_id: HandlerId) {
        let Some(scroll) = self.views.get(&id).and_then(|v| v.downcast_ref::<UIScrollView>()) else {
            return;
        };
        let control = scroll.refreshControl().unwrap_or_else(|| {
            let created = UIRefreshControl::init(self.mtm.alloc());
            scroll.setRefreshControl(Some(&created));
            created
        });
        let target = ScionActionTarget::new(handler_id, None, self.mtm);
        // SAFETY: `target` is retained in `self.targets` and implements `handleRefresh:`.
        unsafe {
            control.addTarget_action_forControlEvents(
                Some(target.as_ref()),
                sel!(handleRefresh:),
                UIControlEvents::ValueChanged,
            );
        }
        self.targets.insert(handler_id, target);
    }

    /// Queues `id` for a staggered entrance if its node asked for one and it has not played yet.
    pub(super) fn note_entrance(&mut self, id: NodeId, runtime: &Runtime) {
        if !self.entered.contains(&id)
            && runtime.get_node(id).is_some_and(|n| n.entrance_stagger.is_some())
        {
            self.entered.insert(id);
            self.pending_entrances.push(id);
        }
    }

    /// Forgets that `id` entered, so revealing it again (e.g. after a filter) replays the cascade.
    pub(super) fn reset_entrance(&mut self, id: NodeId) {
        self.entered.remove(&id);
    }

    /// Plays every pending entrance and queued motion command. Call after `apply_ops`.
    pub fn apply_motions(&mut self, runtime: &Runtime) {
        for id in std::mem::take(&mut self.pending_entrances) {
            if let Some((index, delay)) = runtime.get_node(id).and_then(|n| n.entrance_stagger) {
                let delay_ms = (index as u32).min(24) * delay;
                self.entrance(id, delay_ms, ENTRANCE_OFFSET, ENTRANCE_SCALE, Spring::gentle());
            }
        }
        for command in scion_layout::motion::drain() {
            self.play(command);
        }
    }

    fn entrance(&self, id: NodeId, delay_ms: u32, offset: CGFloat, from_scale: CGFloat, spring: Spring) {
        let Some(view) = self.views.get(&id).cloned() else {
            return;
        };
        let target_alpha = view.alpha().max(0.0);
        view.setAlpha(0.0);
        view.setTransform(CGAffineTransform {
            a: from_scale,
            b: 0.0,
            c: 0.0,
            d: from_scale,
            tx: 0.0,
            ty: offset,
        });
        let v = view.clone();
        spring_animate(spring, f64::from(delay_ms) / 1000.0, self.mtm, move || {
            v.setAlpha(if target_alpha > 0.0 { target_alpha } else { 1.0 });
            v.setTransform(identity());
        });
    }

    fn play(&mut self, command: MotionCommand) {
        if let Some(style) = command.haptic {
            self.perform_haptic(style);
        }
        let id = command.node;
        match command.kind {
            MotionKind::Pop { peak } => {
                if let Some(view) = self.views.get(&id) {
                    let anim = keyframes(
                        "transform.scale",
                        &[1.0, f64::from(peak), 0.96, 1.0],
                        &[0.0, 0.32, 0.7, 1.0],
                        0.42,
                    );
                    view.layer().addAnimation_forKey(&anim, Some(&NSString::from_str("scion.pop")));
                }
            }
            MotionKind::Shake => {
                if let Some(view) = self.views.get(&id) {
                    let anim = keyframes(
                        "transform.translation.x",
                        &[0.0, -9.0, 8.0, -6.0, 5.0, -2.0, 0.0],
                        &[0.0, 0.15, 0.32, 0.5, 0.68, 0.85, 1.0],
                        0.42,
                    );
                    view.layer().addAnimation_forKey(&anim, Some(&NSString::from_str("scion.shake")));
                }
            }
            MotionKind::RollText { up } => {
                if let Some(view) = self.views.get(&id) {
                    let transition = CATransition::animation();
                    // SAFETY: valid CATransition type / subtype / timing constants.
                    unsafe {
                        transition.setType(kCATransitionPush);
                        transition.setSubtype(Some(if up { kCATransitionFromTop } else { kCATransitionFromBottom }));
                        transition.setTimingFunction(Some(&CAMediaTimingFunction::functionWithName(
                            kCAMediaTimingFunctionEaseOut,
                        )));
                    }
                    transition.setDuration(0.28);
                    view.setClipsToBounds(true);
                    view.layer().addAnimation_forKey(&transition, Some(&NSString::from_str("scion.roll")));
                }
            }
            MotionKind::Pulse { period_ms, delay_ms, min_opacity } => {
                if let Some(view) = self.views.get(&id) {
                    let layer = view.layer();
                    let half = (f64::from(period_ms.max(120)) / 2000.0).max(0.06);
                    let begin = CACurrentMediaTime() + f64::from(delay_ms) / 1000.0;
                    for (key, path, from, to) in [
                        ("scion.pulse.o", "opacity", 1.0, f64::from(min_opacity.clamp(0.0, 1.0))),
                        ("scion.pulse.s", "transform.scale", 1.0, 0.82),
                    ] {
                        let anim = CABasicAnimation::animationWithKeyPath(Some(&NSString::from_str(path)));
                        let (f, t) = (NSNumber::numberWithDouble(from), NSNumber::numberWithDouble(to));
                        // SAFETY: NSNumber values for scalar key paths; valid fill-mode constant.
                        unsafe {
                            anim.setFromValue(Some(any_ref(&*f)));
                            anim.setToValue(Some(any_ref(&*t)));
                            anim.setFillMode(kCAFillModeBackwards);
                        }
                        anim.setDuration(half);
                        anim.setAutoreverses(true);
                        anim.setRepeatCount(f32::INFINITY);
                        anim.setBeginTime(begin);
                        anim.setRemovedOnCompletion(false);
                        layer.addAnimation_forKey(&anim, Some(&NSString::from_str(key)));
                    }
                }
            }
            MotionKind::StopPulse => {
                if let Some(view) = self.views.get(&id) {
                    view.layer().removeAnimationForKey(&NSString::from_str("scion.pulse.o"));
                    view.layer().removeAnimationForKey(&NSString::from_str("scion.pulse.s"));
                }
            }
            MotionKind::Animate { to, spring } => {
                if let Some(view) = self.views.get(&id).cloned() {
                    spring_animate(spring, 0.0, self.mtm, move || {
                        view.setTransform(affine(to));
                        view.setAlpha(CGFloat::from(to.opacity.clamp(0.0, 1.0)));
                    });
                }
            }
            MotionKind::Entrance { delay_ms, offset_y, from_scale, spring } => {
                self.entrance(id, delay_ms, CGFloat::from(offset_y), CGFloat::from(from_scale), spring);
            }
            MotionKind::AttachSwipeRow { content, actions_width } => {
                let (Some(row), Some(content_view)) =
                    (self.views.get(&id).cloned(), self.views.get(&content).cloned())
                else {
                    return;
                };
                let controller =
                    ScionSwipeController::new(content_view, CGFloat::from(actions_width), self.mtm);
                // SAFETY: `controller` is retained in `self.swipe_rows` and implements `handlePan:`.
                let pan = unsafe {
                    UIPanGestureRecognizer::initWithTarget_action(
                        self.mtm.alloc(),
                        Some(controller.as_ref()),
                        Some(sel!(handlePan:)),
                    )
                };
                // The delegate (the controller itself) is retained in `self.swipe_rows`.
                pan.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
                row.setClipsToBounds(true);
                row.setUserInteractionEnabled(true);
                row.addGestureRecognizer(&pan);
                self.swipe_rows.insert(id, controller);
            }
            MotionKind::AttachParallax { header, title, header_height } => {
                let header_view = self.views.get(&header).cloned();
                let title_view = title.and_then(|t| self.views.get(&t).cloned());
                if let (Some(h), Some(delegate)) = (header_view, self.scroll_delegate(id)) {
                    delegate.set_parallax(h, title_view, header_height);
                }
            }
        }
    }
}

/// Instance variables of [`ScionSwipeController`].
pub struct SwipeIvars {
    content: RefCell<Retained<UIView>>,
    reveal: Cell<CGFloat>,
    offset_at_start: Cell<CGFloat>,
    open: Cell<bool>,
    past_detent: Cell<bool>,
}

define_class!(
    /// Native swipe-to-reveal: a horizontal pan slides the row's content view over its action
    /// pills with rubber-band resistance beyond the reveal width, ticks a haptic detent when the
    /// reveal crosses it, and springs open or closed on release. Vertical pans fall through to
    /// the enclosing scroll view.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionSwipeController"]
    #[ivars = SwipeIvars]
    pub struct ScionSwipeController;

    unsafe impl NSObjectProtocol for ScionSwipeController {}

    unsafe impl UIGestureRecognizerDelegate for ScionSwipeController {
        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn should_begin(&self, recognizer: &UIGestureRecognizer) -> Bool {
            let Some(pan) = recognizer.downcast_ref::<UIPanGestureRecognizer>() else {
                return Bool::YES;
            };
            let v = pan.velocityInView(recognizer.view().as_deref());
            Bool::new(v.x.abs() > v.y.abs())
        }
    }

    impl ScionSwipeController {
        #[unsafe(method(handlePan:))]
        fn handle_pan(&self, sender: Option<&AnyObject>) {
            let Some(pan) = sender.and_then(|s| s.downcast_ref::<UIPanGestureRecognizer>()) else {
                return;
            };
            self.on_pan(pan);
        }
    }
);

impl ScionSwipeController {
    fn new(content: Retained<UIView>, reveal: CGFloat, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(SwipeIvars {
            content: RefCell::new(content),
            reveal: Cell::new(reveal.max(1.0)),
            offset_at_start: Cell::new(0.0),
            open: Cell::new(false),
            past_detent: Cell::new(false),
        });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }

    /// Rubber-band: resistance grows with distance past the limit (`d * 0.55 / (1 + d / 180)`).
    fn rubber(over: CGFloat) -> CGFloat {
        over * 0.55 / (1.0 + over / 180.0)
    }

    fn on_pan(&self, pan: &UIPanGestureRecognizer) {
        let mtm = MainThreadMarker::from(self);
        let ivars = self.ivars();
        let content = ivars.content.borrow().clone();
        let reveal = ivars.reveal.get();
        let row = pan.view();
        match pan.state() {
            UIGestureRecognizerState::Began => {
                ivars.offset_at_start.set(if ivars.open.get() { -reveal } else { 0.0 });
                ivars.past_detent.set(ivars.open.get());
            }
            UIGestureRecognizerState::Changed => {
                let raw = ivars.offset_at_start.get() + pan.translationInView(row.as_deref()).x;
                let x = if raw > 0.0 {
                    Self::rubber(raw)
                } else if raw < -reveal {
                    -reveal - Self::rubber(-reveal - raw)
                } else {
                    raw
                };
                content.setTransform(CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: x, ty: 0.0 });
                let past = x <= -reveal;
                if past != ivars.past_detent.get() {
                    ivars.past_detent.set(past);
                    if past {
                        impact(UIImpactFeedbackStyle::Medium, mtm);
                    }
                }
            }
            UIGestureRecognizerState::Ended | UIGestureRecognizerState::Cancelled => {
                let x = content.transform().tx;
                let vx = pan.velocityInView(row.as_deref()).x;
                let open = (x < -reveal * 0.5 && vx < 400.0) || vx < -500.0;
                ivars.open.set(open);
                let target = if open { -reveal } else { 0.0 };
                spring_animate(Spring::snappy(), 0.0, mtm, move || {
                    content.setTransform(CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: target, ty: 0.0 });
                });
            }
            _ => {}
        }
    }
}
