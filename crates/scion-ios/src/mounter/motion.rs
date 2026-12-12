//! Native motion player for `scion_ui::motion` (Core Animation + `UIViewPropertyAnimator`).
//!
//! Drains [`scion_layout::motion`] after every frame's ops and plays each command on the
//! render server: keyframed pops and shakes, odometer text rolls (`CATransition` push), repeating
//! pulses, spring transforms, staggered entrances, a native swipe-to-reveal pan controller, and
//! parallax headers (driven from [`ScionScrollDelegate`]).

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::{CGAffineTransform, CGFloat, CGPoint, CGRect};
use objc2_foundation::{NSArray, NSNumber, NSObject, NSObjectProtocol, NSString};
use objc2_quartz_core::{
    CABasicAnimation, CACurrentMediaTime, CAGradientLayer, CAMetalLayer, CAKeyframeAnimation,
    CAMediaTiming, CAMediaTimingFunction, CAShapeLayer, CATransaction, CATransition,
    kCAAnimationCubic, kCAFillModeBackwards, kCALineCapRound, kCALineJoinRound,
    kCAMediaTimingFunctionEaseOut, kCATransitionFromBottom, kCATransitionFromTop, kCATransitionPush,
};
use objc2_ui_kit::{
    UIBezierPath, UIControlEvents, UIGestureRecognizer, UIGestureRecognizerDelegate, UIGestureRecognizerState,
    UIImpactFeedbackGenerator, UIImpactFeedbackStyle, UIPanGestureRecognizer, UIRefreshControl,
    UIScrollView, UIView, UIViewAnimating, UIViewPropertyAnimator,
};
use scion_core::{HandlerId, NodeId, Runtime};
use scion_layout::motion::{MotionCommand, MotionKind, MotionTransform, Spring};

use super::{
    IosMounter, ScionActionTarget, ScionScrollDelegate, any_ref, number_array, uicolor_from_rgba,
};

/// A native decoration layer kept fitted to its view's bounds.
pub(super) enum Decoration {
    /// Linear gradient behind the content.
    Gradient {
        layer: Retained<CAGradientLayer>,
        angle_deg: f32,
    },
    /// Vector polyline with optional area fill.
    Path {
        line: Retained<CAShapeLayer>,
        area: Option<Retained<CAShapeLayer>>,
        points: Vec<(f32, f32)>,
        width: f32,
    },
    /// Live GPU shader layer (see [`super::shader`]).
    Shader { layer: Retained<CAMetalLayer> },
    /// Circular progress arc.
    Arc {
        track: Retained<CAShapeLayer>,
        bar: Retained<CAShapeLayer>,
        width: f32,
        progress: f32,
    },
}

fn shape_layer(stroke: Option<u32>, fill: Option<u32>, width: f32) -> Retained<CAShapeLayer> {
    let layer = CAShapeLayer::new();
    let stroke_color = stroke.map(uicolor_from_rgba);
    let fill_color = fill.map(uicolor_from_rgba);
    // SAFETY: CGColors are borrowed from retained UIColors for the duration of each call.
    unsafe {
        layer.setStrokeColor(stroke_color.as_ref().map(|c| c.CGColor()).as_deref());
        layer.setFillColor(fill_color.as_ref().map(|c| c.CGColor()).as_deref());
        layer.setLineCap(kCALineCapRound);
        layer.setLineJoin(kCALineJoinRound);
    }
    layer.setLineWidth(CGFloat::from(width));
    layer
}

/// Builds a smooth path through `pts` (already in view coordinates) using midpoint quadratic
/// smoothing expressed as cubic segments.
fn smooth_path(pts: &[CGPoint]) -> Retained<UIBezierPath> {
    let path = UIBezierPath::bezierPath();
    let Some(first) = pts.first() else {
        return path;
    };
    path.moveToPoint(*first);
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mid_x = (a.x + b.x) / 2.0;
        path.addCurveToPoint_controlPoint1_controlPoint2(
            b,
            CGPoint::new(mid_x, a.y),
            CGPoint::new(mid_x, b.y),
        );
    }
    path
}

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
    crate::pacing::pace_animation(&anim);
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
        let ids: Vec<NodeId> = self.decorations.keys().copied().collect();
        for id in ids {
            self.fit_decoration(id);
        }
        self.fit_anchors();
    }

    /// Re-fits a decoration's layers to its view's current bounds (no implicit animation).
    pub(super) fn fit_decoration(&self, id: NodeId) {
        let (Some(view), Some(deco)) = (self.views.get(&id), self.decorations.get(&id)) else {
            return;
        };
        let bounds: CGRect = view.bounds();
        let (w, h) = (bounds.size.width, bounds.size.height);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        match deco {
            Decoration::Gradient { layer, angle_deg } => {
                layer.setFrame(bounds);
                layer.setCornerRadius(view.layer().cornerRadius());
                let (sin, cos) = f64::from(*angle_deg).to_radians().sin_cos();
                layer.setStartPoint(CGPoint::new(0.5 - cos * 0.5, 0.5 - sin * 0.5));
                layer.setEndPoint(CGPoint::new(0.5 + cos * 0.5, 0.5 + sin * 0.5));
            }
            Decoration::Path { line, area, points, width } => {
                let inset = CGFloat::from(*width);
                let pts: Vec<CGPoint> = points
                    .iter()
                    .map(|(x, y)| {
                        CGPoint::new(
                            inset + CGFloat::from(x.clamp(0.0, 1.0)) * (w - 2.0 * inset),
                            inset + CGFloat::from(y.clamp(0.0, 1.0)) * (h - 2.0 * inset),
                        )
                    })
                    .collect();
                let path = smooth_path(&pts);
                line.setFrame(bounds);
                line.setPath(Some(&path.CGPath()));
                if let Some(a) = area {
                    let fill_path = smooth_path(&pts);
                    if let (Some(first), Some(last)) = (pts.first(), pts.last()) {
                        fill_path.addLineToPoint(CGPoint::new(last.x, h));
                        fill_path.addLineToPoint(CGPoint::new(first.x, h));
                        fill_path.closePath();
                    }
                    a.setFrame(bounds);
                    a.setPath(Some(&fill_path.CGPath()));
                }
            }
            Decoration::Shader { layer } => {
                super::shader::fit(layer, bounds, &view.layer());
            }
            Decoration::Arc { track, bar, width, .. } => {
                let center = CGPoint::new(w / 2.0, h / 2.0);
                let radius = (w.min(h) - CGFloat::from(*width)) / 2.0;
                let start = -std::f64::consts::FRAC_PI_2;
                let path = UIBezierPath::bezierPathWithArcCenter_radius_startAngle_endAngle_clockwise(
                    center,
                    radius.max(1.0),
                    start,
                    start + std::f64::consts::TAU,
                    true,
                );
                for layer in [track, bar] {
                    layer.setFrame(bounds);
                    layer.setPath(Some(&path.CGPath()));
                }
            }
        }
        CATransaction::commit();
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
                    crate::pacing::pace_animation(&transition);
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
                        crate::pacing::pace_ambient_animation(&anim);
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
            MotionKind::GradientFill { start, end, angle_deg } => {
                let Some(view) = self.views.get(&id) else {
                    return;
                };
                if let Some(Decoration::Gradient { layer, .. }) = self.decorations.remove(&id) {
                    layer.removeFromSuperlayer();
                }
                let layer = CAGradientLayer::new();
                let (c0, c1) = (uicolor_from_rgba(start), uicolor_from_rgba(end));
                // SAFETY: both CGColors outlive the array construction, which retains them.
                unsafe {
                    let (g0, g1) = (c0.CGColor(), c1.CGColor());
                    let ptrs: [*const AnyObject; 2] = [
                        (&*g0 as *const _ as *const AnyObject),
                        (&*g1 as *const _ as *const AnyObject),
                    ];
                    let colors: Retained<NSArray<AnyObject>> = msg_send![
                        <NSArray<AnyObject>>::class(),
                        arrayWithObjects: ptrs.as_ptr(),
                        count: 2usize
                    ];
                    layer.setColors(Some(&colors));
                }
                view.layer().insertSublayer_atIndex(&layer, 0);
                self.decorations.insert(id, Decoration::Gradient { layer, angle_deg });
                self.fit_decoration(id);
            }
            MotionKind::VectorPath { points, stroke, width, fill } => {
                let Some(view) = self.views.get(&id) else {
                    return;
                };
                if let Some(Decoration::Path { line, area, .. }) = self.decorations.remove(&id) {
                    line.removeFromSuperlayer();
                    if let Some(a) = area {
                        a.removeFromSuperlayer();
                    }
                }
                let area = fill.map(|c| shape_layer(None, Some(c), 0.0));
                let line = shape_layer(Some(stroke), None, width);
                if let Some(a) = &area {
                    view.layer().addSublayer(a);
                }
                view.layer().addSublayer(&line);
                self.decorations.insert(id, Decoration::Path { line, area, points, width });
                self.fit_decoration(id);
            }
            MotionKind::Arc { progress, track, color, width } => {
                let progress = progress.clamp(0.0, 1.0);
                if let Some(Decoration::Arc { bar, progress: old, .. }) = self.decorations.get_mut(&id) {
                    // Re-issued: animate the arc end from its previous value.
                    let anim = CABasicAnimation::animationWithKeyPath(Some(&NSString::from_str("strokeEnd")));
                    let (f, t) = (NSNumber::numberWithDouble(f64::from(*old)), NSNumber::numberWithDouble(f64::from(progress)));
                    // SAFETY: NSNumber values for the scalar `strokeEnd` key path.
                    unsafe {
                        anim.setFromValue(Some(any_ref(&*f)));
                        anim.setToValue(Some(any_ref(&*t)));
                        anim.setTimingFunction(Some(&CAMediaTimingFunction::functionWithName(
                            kCAMediaTimingFunctionEaseOut,
                        )));
                    }
                    anim.setDuration(0.6);
                    crate::pacing::pace_animation(&anim);
                    bar.setStrokeEnd(CGFloat::from(progress));
                    bar.addAnimation_forKey(&anim, Some(&NSString::from_str("scion.arc")));
                    *old = progress;
                    return;
                }
                let Some(view) = self.views.get(&id) else {
                    return;
                };
                let track_layer = shape_layer(Some(track), None, width);
                let bar = shape_layer(Some(color), None, width);
                bar.setStrokeEnd(0.0);
                view.layer().addSublayer(&track_layer);
                view.layer().addSublayer(&bar);
                self.decorations.insert(id, Decoration::Arc { track: track_layer, bar: bar.clone(), width, progress: 0.0 });
                self.fit_decoration(id);
                // First appearance: sweep in from zero.
                self.play(MotionCommand {
                    node: id,
                    kind: MotionKind::Arc { progress, track, color, width },
                    haptic: None,
                });
            }
            MotionKind::Shader { preset, colors, speed, intensity } => {
                let Some(view) = self.views.get(&id).cloned() else {
                    return;
                };
                if let Some(Decoration::Shader { layer }) = self.decorations.remove(&id) {
                    layer.removeFromSuperlayer();
                }
                match super::shader::attach(id, &view, preset, colors, speed, intensity, self.mtm) {
                    Some(layer) => {
                        self.decorations.insert(id, Decoration::Shader { layer });
                        self.fit_decoration(id);
                    }
                    // No usable Metal device: a static two-stop wash keeps the design intact.
                    None => self.play(MotionCommand {
                        node: id,
                        kind: MotionKind::GradientFill { start: colors[0], end: colors[1], angle_deg: 35.0 },
                        haptic: None,
                    }),
                }
            }
            MotionKind::Hero { from, spring } => self.hero(id, from, spring),
            MotionKind::TouchFeedback { style, color } => self.attach_feedback(id, style, color),
            MotionKind::RubberBand { horizontal, limit, spring } => {
                if let Some(view) = self.views.get(&id).cloned() {
                    let controller =
                        super::feedback::ScionRubberBandController::attach(&view, horizontal, limit, spring, self.mtm);
                    self.rubber_bands.insert(id, controller);
                }
            }
            MotionKind::PredictiveBack => {
                if let Some(view) = self.views.get(&id).cloned() {
                    let handler = self.swipe_handlers.get(&id).copied();
                    let controller = super::feedback::ScionPredictiveBackController::attach(&view, handler, self.mtm);
                    self.back_controllers.insert(id, controller);
                }
            }
            MotionKind::Anchor { anchor, gap } => {
                self.anchors.insert(id, (anchor, gap));
            }
            MotionKind::ScrollTo { y, animated } => {
                if let Some(scroll) = self.views.get(&id).and_then(|v| v.downcast_ref::<UIScrollView>()) {
                    let max = (scroll.contentSize().height - scroll.bounds().size.height).max(0.0);
                    let offset = CGPoint { x: scroll.contentOffset().x, y: CGFloat::from(y).clamp(0.0, max) };
                    scroll.setContentOffset_animated(offset, animated);
                }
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
                super::velocity::install(&row, self.mtm);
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

    /// The shared asymptotic rubber band ([`scion_layout::motion::rubber_band`]).
    fn rubber(over: CGFloat) -> CGFloat {
        CGFloat::from(scion_layout::motion::rubber_band(over as f32, 120.0))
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
                // Coalesced-touch velocity (every digitizer sample), else UIKit's estimate.
                let vx = row
                    .as_deref()
                    .and_then(super::velocity::release_velocity)
                    .map_or_else(|| pan.velocityInView(row.as_deref()).x, |v| v.x);
                let open = (x < -reveal * 0.5 && vx < 400.0) || vx < -500.0;
                ivars.open.set(open);
                let target = if open { -reveal } else { 0.0 };
                // The finger's speed carries into the spring, in distances-to-target per second.
                let distance = target - x;
                let launch = if distance.abs() > 1.0 { vx / distance } else { 0.0 };
                super::feedback::spring_with_velocity(Spring::snappy(), launch, mtm, move || {
                    content.setTransform(CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: target, ty: 0.0 });
                });
            }
            _ => {}
        }
    }
}

impl IosMounter {
    /// Applies one frame of the Rust-driven [`scion_core::MotionEngine`] directly to native layers.
    ///
    /// The physics already ran in Rust, so each changed property is written inside a
    /// `CATransaction` with implicit animations disabled: the composed affine transform (when any
    /// translate/scale/rotate channel changed), opacity, corner radius, and background color. Nodes
    /// without a mounted view (detached/exiting) are skipped. No tree re-diff or layout runs here.
    pub(crate) fn apply_motion_batch(&self, batch: &scion_core::MotionBatch) {
        if batch.is_empty() {
            return;
        }
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        for frame in batch.frames() {
            // Live node, or a ghost still playing its exit (moved out of `views` into `ghosts`).
            let Some(view) = self
                .views
                .get(&frame.node)
                .or_else(|| self.ghosts.get(&scion_core::GhostId(frame.node)))
            else {
                continue;
            };
            if frame.has_transform() {
                let t = frame.transform();
                let (sin, cos) = (f64::from(t.rotate_deg.to_radians()) as CGFloat).sin_cos();
                let sx = f64::from(t.scale_x) as CGFloat;
                let sy = f64::from(t.scale_y) as CGFloat;
                view.setTransform(CGAffineTransform {
                    a: sx * cos,
                    b: sx * sin,
                    c: -sy * sin,
                    d: sy * cos,
                    tx: f64::from(t.translate_x) as CGFloat,
                    ty: f64::from(t.translate_y) as CGFloat,
                });
            }
            if frame.has(scion_core::Channel::Opacity) {
                view.setAlpha(f64::from(frame.opacity.clamp(0.0, 1.0)) as CGFloat);
            }
            if frame.has(scion_core::Channel::CornerRadius) {
                let layer = view.layer();
                layer.setCornerRadius(f64::from(frame.corner_radius.max(0.0)) as CGFloat);
                layer.setMasksToBounds(true);
            }
            if frame.has_color() {
                view.setBackgroundColor(Some(&uicolor_from_rgba(frame.color_rgba)));
            }
        }
        CATransaction::commit();
    }
}

// ===== UI-thread scroll & pan motion drivers (Phase 4A) =========================================
//
// Gesture callbacks push plain-data samples into thread-local queues (the same safe deferred shape
// as `DEFERRED_EVENTS` / `MotionRequest`); the app drains them on the `CADisplayLink` tick and
// drives the `MotionEngine`. The recognizer target stores only a `NodeId` as a `u64` ivar — never a
// view or mounter pointer — so there is no retain cycle.

/// Phase of a pan sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanPhase {
    /// Touch-down past slop: interrupt any in-flight spring/decay and capture the start offset.
    Began,
    /// Active drag: apply the live offset to the layer.
    Changed,
    /// Lift / cancel: hand off to spring or decay with the release velocity.
    Ended,
}

/// A pan gesture sample (translation + velocity in the superview's point coordinate space).
#[derive(Clone, Copy, Debug)]
pub(crate) struct PanSample {
    /// Target node (`node_id_to_u64`).
    pub node: u64,
    /// Gesture phase.
    pub phase: PanPhase,
    /// Cumulative X translation in points.
    pub tx: f32,
    /// Cumulative Y translation in points.
    pub ty: f32,
    /// X velocity in points/second.
    pub vx: f32,
    /// Y velocity in points/second.
    pub vy: f32,
}

/// A scroll offset sample from a scroll container bound via `.on_scroll_motion`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScrollSample {
    /// The scroll container node (`node_id_to_u64`).
    pub node: u64,
    /// `contentOffset.x` in points.
    pub x: f32,
    /// `contentOffset.y` in points.
    pub y: f32,
}

thread_local! {
    static PAN_SAMPLES: RefCell<Vec<PanSample>> = const { RefCell::new(Vec::new()) };
    static SCROLL_SAMPLES: RefCell<Vec<ScrollSample>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn push_pan_sample(sample: PanSample) {
    PAN_SAMPLES.with(|q| q.borrow_mut().push(sample));
}

/// Takes the pan samples queued since the last tick (called by the app on the display link).
pub(crate) fn drain_pan_samples() -> Vec<PanSample> {
    PAN_SAMPLES.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

pub(crate) fn push_scroll_sample(sample: ScrollSample) {
    SCROLL_SAMPLES.with(|q| q.borrow_mut().push(sample));
}

/// Takes the scroll-motion samples queued since the last tick.
pub(crate) fn drain_scroll_samples() -> Vec<ScrollSample> {
    SCROLL_SAMPLES.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

/// Ivars of [`ScionPanMotionTarget`]: just the target node id (a `u64`, never a pointer).
pub struct PanMotionIvars {
    node: Cell<u64>,
}

define_class!(
    /// Action target for a `.on_pan_motion` node's [`UIPanGestureRecognizer`]. Reads translation /
    /// velocity in the superview's point space and pushes a [`PanSample`] into the deferred queue;
    /// it holds only the node id, so it captures no view or mounter.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionPanMotionTarget"]
    #[ivars = PanMotionIvars]
    pub struct ScionPanMotionTarget;

    unsafe impl NSObjectProtocol for ScionPanMotionTarget {}

    impl ScionPanMotionTarget {
        #[unsafe(method(handlePanMotion:))]
        fn handle_pan_motion(&self, sender: Option<&AnyObject>) {
            let Some(pan) = sender.and_then(|s| s.downcast_ref::<UIPanGestureRecognizer>()) else {
                return;
            };
            let phase = match pan.state() {
                UIGestureRecognizerState::Began => PanPhase::Began,
                UIGestureRecognizerState::Changed => PanPhase::Changed,
                UIGestureRecognizerState::Ended
                | UIGestureRecognizerState::Cancelled
                | UIGestureRecognizerState::Failed => PanPhase::Ended,
                _ => return,
            };
            // Translation / velocity in the superview's coordinate space (points, points/sec) to
            // match the engine's point units.
            let space = pan.view().and_then(|v| v.superview());
            let t = pan.translationInView(space.as_deref());
            let v = pan.velocityInView(space.as_deref());
            push_pan_sample(PanSample {
                node: self.ivars().node.get(),
                phase,
                tx: t.x as f32,
                ty: t.y as f32,
                vx: v.x as f32,
                vy: v.y as f32,
            });
        }
    }
);

impl ScionPanMotionTarget {
    pub(crate) fn new(node: u64, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(PanMotionIvars { node: Cell::new(node) });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }
}
