//! Native `UIView` registry, `ScionActionTarget` UIControl trampoline, `ScionMetalView`,
//! 120fps `UIViewPropertyAnimator` transitions, accessibility traits,
//! native `UISheetPresentationController` sheets, and `MutationOp` execution on the UIKit main thread.

use std::cell::{Cell, RefCell};

mod async_text;
mod backdrop;
mod button;
mod chrome;
mod control;
mod dialogs;
mod edges;
mod entry;
mod feedback;
mod gestures;
mod glass;
mod hero;
mod menus;
pub(crate) mod motion;
mod native;
mod page;
mod pickers;
mod progress;
pub(crate) mod shader;
mod surface;
mod velocity;
mod textview;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use block2::StackBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel,
};
use objc2_core_foundation::{CGAffineTransform, CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSArray, NSData, NSNumber, NSObject, NSObjectNSKeyValueCoding, NSObjectProtocol, NSString,
};
use objc2_quartz_core::{
    CABasicAnimation, CAGradientLayer, CALayer, CAMediaTiming, CAMetalLayer, CATransaction,
    kCACornerCurveContinuous,
};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIAccessibilityAnnouncementNotification,
    UIAccessibilityIdentification, UIAccessibilityIsReduceMotionEnabled, UIAccessibilityPostNotification,
    UIAccessibilityScreenChangedNotification, UIActivityIndicatorView,
    UIColor, UIControl, UIControlEvents, UIDevice, UIEdgeInsets, UIPointerInteraction, UIUserInterfaceIdiom, UIGestureRecognizerState, UIImage,
    UIImageView, UIImpactFeedbackGenerator, UIImpactFeedbackStyle, UILabel,
    UILongPressGestureRecognizer, UINavigationController,
    UINotificationFeedbackGenerator, UINotificationFeedbackType, UIRefreshControl, UIReturnKeyType, UIScrollEdgeElementContainerInteraction,
    UIScrollView, UIScrollViewContentInsetAdjustmentBehavior, UIScrollViewDecelerationRateFast, UIScrollViewDecelerationRateNormal, UIScrollViewDelegate,
    UIScrollViewKeyboardDismissMode,
    UISelectionFeedbackGenerator, UISemanticContentAttribute, UISwitch, UITraitCollection, UITraitEnvironment,
    UITextField, UITextView, UIUserInterfaceStyle, UIView, UIViewAnimating,
    UIViewAnimatingPosition, UIViewAnimationCurve, UIViewAnimationOptions, UIViewContentMode,
    UIViewPropertyAnimator,
};
use scion_core::{
    A11yRole, ContentMode, EventKind, EventPayload, Frame, HandlerId, HapticStyle,
    ImageSource, MutationOp, NodeId, ProgressValue, ROUTE_TAG, ResolvedTextStyle, ReturnKeyType, Runtime, ScrollAxis,
    TextEntry, TransitionSpec, WebViewConfig, WidgetKind,
};

use crate::app::{enqueue_event_and_flush, log_unsupported_once};
use crate::common::{
    FlipTracker, FrameResolver, Pose, rgba_u32_to_components,
};
use crate::embed::{
    ScionScrollView, ScionTextViewDelegate, ScionWebViewDelegate, mount_platform_view, new_web_view,
};
use crate::fonts::FontRegistry;
use crate::glass::{GlassMaterial, clamp_corner_radius, is_chrome};
use crate::navigation::Sheet;

define_class!(
    /// `UIView` subclass backed directly by `CAMetalLayer` for explicit `WidgetKind::MetalSurface`
    /// leaf nodes (isolated for `wgpu` rendering).
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionMetalView"]
    pub struct ScionMetalView;

    impl ScionMetalView {
        #[unsafe(method(layerClass))]
        fn layer_class() -> &'static AnyClass {
            CAMetalLayer::class()
        }
    }
);

impl ScionMetalView {
    /// Allocates a new `ScionMetalView` backed by `CAMetalLayer`.
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `initWithFrame:` is `UIView`'s designated initializer; `ScionMetalView` has `()` ivars.
        unsafe { msg_send![mtm.alloc::<Self>(), initWithFrame: CGRect::ZERO] }
    }
}

define_class!(
    /// `UIView` whose backing layer is a `CAGradientLayer`, used for [`WidgetKind::Shimmer`]
    /// skeleton placeholders. A repeating GPU `locations` animation sweeps the highlight band
    /// across the gradient with zero per-frame Rust CPU work.
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionShimmerView"]
    pub struct ScionShimmerView;

    impl ScionShimmerView {
        #[unsafe(method(layerClass))]
        fn layer_class() -> &'static AnyClass {
            CAGradientLayer::class()
        }

        /// The app went dark or light, or the view came into an app that is.
        #[unsafe(method(traitCollectionDidChange:))]
        fn traits_changed(&self, before: Option<&UITraitCollection>) {
            // SAFETY: `traitCollectionDidChange:` of the superclass.
            let _: () = unsafe { msg_send![super(self), traitCollectionDidChange: before] };
            self.paint();
        }
    }
);

impl ScionShimmerView {
    /// Allocates a new shimmer view and starts its looping highlight sweep.
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `initWithFrame:` is `UIView`'s designated initializer; this subclass has `()` ivars.
        let this: Retained<Self> =
            unsafe { msg_send![mtm.alloc::<Self>(), initWithFrame: CGRect::ZERO] };
        this.paint();
        this.start_shimmer();
        this
    }

    /// Two greys next to each other: light ones on a light page, dark ones on a dark one.
    fn paint(&self) {
        let layer = self.layer();
        let Some(gradient) = layer.downcast_ref::<CAGradientLayer>() else {
            return;
        };
        // SAFETY: a plain read on the main thread.
        let dark = unsafe { self.traitCollection().userInterfaceStyle() } == UIUserInterfaceStyle::Dark;
        let (base, highlight) = if dark { (0.17, 0.26) } else { (0.85, 0.95) };
        let base = UIColor::colorWithWhite_alpha(base, 1.0);
        let highlight = UIColor::colorWithWhite_alpha(highlight, 1.0);
        // SAFETY: the three `CGColor`s outlive the `arrayWithObjects:count:` call that retains them,
        // and `setColors:` expects an `NSArray` of `CGColorRef`.
        unsafe {
            let c_base = base.CGColor();
            let c_hi = highlight.CGColor();
            let c_base2 = base.CGColor();
            let ptrs: [*const AnyObject; 3] = [
                (&*c_base as *const _ as *const AnyObject),
                (&*c_hi as *const _ as *const AnyObject),
                (&*c_base2 as *const _ as *const AnyObject),
            ];
            let array_cls = <NSArray<AnyObject>>::class();
            let colors: Retained<NSArray<AnyObject>> =
                msg_send![array_cls, arrayWithObjects: ptrs.as_ptr(), count: 3usize];
            gradient.setColors(Some(&colors));
        }
    }

    /// Configures a horizontal 3-stop (base → highlight → base) gradient and attaches a repeating
    /// `locations` animation producing the classic left-to-right shimmer sweep.
    fn start_shimmer(&self) {
        let layer = self.layer();
        let Some(gradient) = layer.downcast_ref::<CAGradientLayer>() else {
            return;
        };

        gradient.setStartPoint(CGPoint::new(0.0, 0.5));
        gradient.setEndPoint(CGPoint::new(1.0, 0.5));

        // A sweep that never ends is what Reduce Motion asks to be spared. The skeleton stays.
        if UIAccessibilityIsReduceMotionEnabled() {
            return;
        }
        let from = number_array(&[-1.0, -0.5, 0.0]);
        let to = number_array(&[1.0, 1.5, 2.0]);
        let key = NSString::from_str("locations");
        let anim = CABasicAnimation::animationWithKeyPath(Some(&key));
        // SAFETY: `from`/`to` are valid `NSArray<NSNumber>` objects matching the `locations` type.
        unsafe {
            anim.setFromValue(Some(any_ref(&*from)));
            anim.setToValue(Some(any_ref(&*to)));
        }
        anim.setDuration(1.2);
        anim.setRepeatCount(f32::INFINITY);
        anim.setRemovedOnCompletion(false);
        let anim_key = NSString::from_str("scion.shimmer");
        crate::pacing::pace_ambient_animation(&anim);
        gradient.addAnimation_forKey(&anim, Some(&anim_key));
    }
}

/// Reinterprets any Objective-C object reference as `&AnyObject` for untyped UIKit/CoreAnimation
/// sinks (e.g. `CAPropertyAnimation` `from`/`to` values).
#[inline]
fn any_ref<T: Message>(obj: &T) -> &AnyObject {
    // SAFETY: every Objective-C object is a valid `AnyObject`.
    unsafe { &*(obj as *const T as *const AnyObject) }
}

/// Builds an `NSArray<NSNumber>` of `f64` values for CoreAnimation keyframe/locations payloads.
fn number_array(values: &[f64]) -> Retained<NSArray<NSNumber>> {
    let numbers: Vec<Retained<NSNumber>> = values
        .iter()
        .map(|v| NSNumber::numberWithDouble(*v))
        .collect();
    NSArray::from_retained_slice(&numbers)
}

/// Instance variables stored inside [`ScionActionTarget`].
pub struct ActionTargetIvars {
    handler_id: Cell<HandlerId>,
    /// Micro-haptic fired on tap (`.haptic(style)` on the node), if any.
    haptic: Cell<Option<HapticStyle>>,
    /// Pose of the pressed control before the touch, while one is down.
    resting: Cell<Option<Pose>>,
}

/// The transform and opacity `view` was last given.
fn pose(view: &UIView) -> Pose {
    let t = view.transform();
    Pose {
        matrix: [t.a, t.b, t.c, t.d, t.tx, t.ty],
        alpha: view.alpha(),
    }
}

/// Tactile press feedback: a subtle scale (0.96) + opacity (0.85) on top of the `rest` pose on
/// touch-down, back to it on release. Applied to `UIControl`s via touch events and pulsed on
/// gesture-tapped views.
///
/// Someone who asked for less motion sees it fade and not shrink, as the system's own buttons do.
fn animate_press(view: &UIView, rest: Pose, down: bool, mtm: MainThreadMarker) {
    let still = UIAccessibilityIsReduceMotionEnabled();
    let (matrix, alpha) = if down {
        let pressed = rest.pressed();
        ((!still).then_some(pressed.matrix), Some(pressed.alpha))
    } else {
        rest.release(pose(view))
    };
    let target = view.retain();
    let block = StackBlock::new(move || {
        if let Some([a, b, c, d, tx, ty]) = matrix {
            target.setTransform(CGAffineTransform { a, b, c, d, tx, ty });
        }
        if let Some(alpha) = alpha {
            target.setAlpha(alpha);
        }
    });
    if down {
        UIView::animateWithDuration_animations(0.1, &block, mtm);
    } else {
        // Release springs back with a hint of overshoot (snappy spring, damping 0.62).
        let animator = UIViewPropertyAnimator::initWithDuration_dampingRatio_animations(
            mtm.alloc(),
            0.34,
            0.62,
            Some(&block),
        );
        animator.setUserInteractionEnabled(true);
        animator.startAnimation();
    }
}

/// Plays `style` with the system's own feedback generator for it.
// The `init*` feedback-generator constructors are marked deprecated in recent SDKs in favor of
// `UIFeedbackGenerator(view:)`, which requires a hosting view; the parameterless/style
// constructors remain the correct choice for app-wide feedback.
#[allow(deprecated)]
fn play_haptic(style: HapticStyle, mtm: MainThreadMarker) {
    let impact = |style| UIImpactFeedbackGenerator::initWithStyle(mtm.alloc(), style).impactOccurred();
    let notify = |kind| UINotificationFeedbackGenerator::init(mtm.alloc()).notificationOccurred(kind);
    match style {
        HapticStyle::Light => impact(UIImpactFeedbackStyle::Light),
        HapticStyle::Medium => impact(UIImpactFeedbackStyle::Medium),
        HapticStyle::Heavy => impact(UIImpactFeedbackStyle::Heavy),
        HapticStyle::Selection => UISelectionFeedbackGenerator::init(mtm.alloc()).selectionChanged(),
        HapticStyle::Success => notify(UINotificationFeedbackType::Success),
        HapticStyle::Warning => notify(UINotificationFeedbackType::Warning),
    }
}

define_class!(
    /// Objective-C target-action trampoline forwarding `UIControl` events (`TouchUpInside`,
    /// `EditingChanged`) into Rust's `EventQueue` with zero Swift/Obj-C source files.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionActionTarget"]
    #[ivars = ActionTargetIvars]
    pub struct ScionActionTarget;

    unsafe impl NSObjectProtocol for ScionActionTarget {}

    impl ScionActionTarget {
        #[unsafe(method(handleTap:))]
        fn handle_tap(&self, sender: Option<&AnyObject>) {
            // Gesture-tapped plain views get a quick press pulse (controls animate on touch-down).
            if let Some(recognizer) = sender.and_then(|s| s.downcast_ref::<objc2_ui_kit::UIGestureRecognizer>())
                && let Some(view) = recognizer.view()
            {
                let mtm = MainThreadMarker::from(self);
                let rest = pose(&view);
                animate_press(&view, rest, true, mtm);
                animate_press(&view, rest, false, mtm);
            }
            if let Some(style) = self.ivars().haptic.get() {
                play_haptic(style, MainThreadMarker::from(self));
            }
            let handler_id = self.ivars().handler_id.get();
            enqueue_event_and_flush(handler_id, EventPayload::Click);
        }

        #[unsafe(method(handleTouchDown:))]
        fn handle_touch_down(&self, sender: Option<&AnyObject>) {
            if let Some(view) = sender.and_then(|s| s.downcast_ref::<UIView>()) {
                let rest = self.ivars().resting.get().unwrap_or_else(|| pose(view));
                self.ivars().resting.set(Some(rest));
                animate_press(view, rest, true, MainThreadMarker::from(self));
            }
        }

        #[unsafe(method(handleTouchUp:))]
        fn handle_touch_up(&self, sender: Option<&AnyObject>) {
            if let Some(view) = sender.and_then(|s| s.downcast_ref::<UIView>())
                && let Some(rest) = self.ivars().resting.take()
            {
                animate_press(view, rest, false, MainThreadMarker::from(self));
            }
        }

        #[unsafe(method(handleRefresh:))]
        fn handle_refresh(&self, _sender: Option<&AnyObject>) {
            if let Some(style) = self.ivars().haptic.get() {
                play_haptic(style, MainThreadMarker::from(self));
            }
            enqueue_event_and_flush(self.ivars().handler_id.get(), EventPayload::Empty);
        }

        /// Return on a `UITextField` (`EditingDidEndOnExit`). UIKit closes the keyboard itself.
        #[unsafe(method(handleSubmit:))]
        fn handle_submit(&self, _sender: Option<&AnyObject>) {
            enqueue_event_and_flush(self.ivars().handler_id.get(), EventPayload::Empty);
        }

        #[unsafe(method(handleFocusGained:))]
        fn handle_focus_gained(&self, _sender: Option<&AnyObject>) {
            enqueue_event_and_flush(self.ivars().handler_id.get(), EventPayload::Focus(true));
        }

        #[unsafe(method(handleFocusLost:))]
        fn handle_focus_lost(&self, _sender: Option<&AnyObject>) {
            enqueue_event_and_flush(self.ivars().handler_id.get(), EventPayload::Focus(false));
        }

        #[unsafe(method(handleLongPress:))]
        fn handle_long_press(&self, sender: Option<&AnyObject>) {
            // The recognizer also reports every move and the lift; the press is its first call.
            let began = sender
                .and_then(|s| s.downcast_ref::<UILongPressGestureRecognizer>())
                .is_some_and(|press| press.state() == UIGestureRecognizerState::Began);
            if began {
                enqueue_event_and_flush(self.ivars().handler_id.get(), EventPayload::Empty);
            }
        }

        #[unsafe(method(handleTextChanged:))]
        fn handle_text_changed(&self, sender: Option<&AnyObject>) {
            let handler_id = self.ivars().handler_id.get();
            let text = sender
                .and_then(|obj| obj.downcast_ref::<UITextField>())
                .and_then(|tf| tf.text())
                .map(|ns| ns.to_string())
                .unwrap_or_default();
            enqueue_event_and_flush(handler_id, EventPayload::Text(text));
        }
    }
);

impl ScionActionTarget {
    /// Allocates a new target-action trampoline bound to `handler_id`.
    pub fn new(
        handler_id: HandlerId,
        haptic: Option<HapticStyle>,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ActionTargetIvars {
            handler_id: Cell::new(handler_id),
            haptic: Cell::new(haptic),
            resting: Cell::new(None),
        });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }
}

/// Instance variables stored inside [`ScionScrollDelegate`].
pub struct ScrollDelegateIvars {
    /// Settled-scroll event handler, when the node bound `on_event(Scroll)`.
    handler_id: Cell<Option<HandlerId>>,
    /// Parallax header view driven by the scroll offset, if attached.
    header: RefCell<Option<Retained<UIView>>>,
    /// Collapsed bar faded in as the header scrolls away, if attached.
    title: RefCell<Option<Retained<UIView>>>,
    /// Parallax header height in points.
    header_h: Cell<CGFloat>,
    /// Report every scroll tick, not just settled offsets (`scion:live-scroll` recyclers).
    live: Cell<bool>,
    /// Scroll container node id for `.on_scroll_motion` sample forwarding (`0` = not armed).
    motion_node: Cell<u64>,
    /// Where a paged scroller stops, and the offset the drag began at.
    stops: RefCell<Vec<f32>>,
    dragged_from: Cell<CGFloat>,
}

define_class!(
    /// `UIScrollViewDelegate` for one scroll view: forwards settled offsets (after a drag or
    /// deceleration ends) into Rust as [`EventPayload::Scroll`] for carousels, and drives an
    /// attached parallax header natively on every scroll tick (stretch on pull-down, half-speed
    /// parallax and bar fade on scroll up) with zero Rust round-trips.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionScrollDelegate"]
    #[ivars = ScrollDelegateIvars]
    pub struct ScionScrollDelegate;

    unsafe impl NSObjectProtocol for ScionScrollDelegate {}

    unsafe impl UIScrollViewDelegate for ScionScrollDelegate {
        #[unsafe(method(scrollViewDidScroll:))]
        fn did_scroll(&self, scroll_view: &UIScrollView) {
            self.apply_parallax(scroll_view.contentOffset().y);
            // `.on_scroll_motion`: forward the live offset to the deferred queue (UI thread, no
            // Rust re-render); the app drains it on the display link and drives derived channels.
            let motion_node = self.ivars().motion_node.get();
            if motion_node != 0 {
                let offset = scroll_view.contentOffset();
                crate::mounter::motion::push_scroll_sample(crate::mounter::motion::ScrollSample {
                    node: motion_node,
                    x: offset.x as f32,
                    y: offset.y as f32,
                });
            }
            if self.ivars().live.get() {
                self.emit(scroll_view);
            }
        }

        #[unsafe(method(scrollViewWillBeginDragging:))]
        fn will_begin_dragging(&self, scroll_view: &UIScrollView) {
            self.ivars().dragged_from.set(scroll_view.contentOffset().x);
        }

        #[unsafe(method(scrollViewWillEndDragging:withVelocity:targetContentOffset:))]
        fn will_end_dragging(&self, scroll_view: &UIScrollView, velocity: CGPoint, target: std::ptr::NonNull<CGPoint>) {
            let stops = self.ivars().stops.borrow();
            if !stops.is_empty() {
                let (from, at) = (self.ivars().dragged_from.get() as f32, scroll_view.contentOffset().x as f32);
                let rest = crate::paging::rest(&stops, from, at, velocity.x as f32);
                // SAFETY: UIKit passes a point that it reads again when this returns.
                unsafe { (*target.as_ptr()).x = rest.into() };
            }
        }

        #[unsafe(method(scrollViewDidEndDecelerating:))]
        fn did_end_decelerating(&self, scroll_view: &UIScrollView) {
            self.emit(scroll_view);
        }

        #[unsafe(method(scrollViewDidEndDragging:willDecelerate:))]
        fn did_end_dragging(&self, scroll_view: &UIScrollView, decelerate: bool) {
            if !decelerate {
                self.emit(scroll_view);
            }
        }

        /// A `scroll_to(.., animated: true)` from code has settled: as settled as a finger's scroll.
        #[unsafe(method(scrollViewDidEndScrollingAnimation:))]
        fn did_end_scrolling_animation(&self, scroll_view: &UIScrollView) {
            self.emit(scroll_view);
        }
    }
);

impl ScionScrollDelegate {
    /// Allocates an idle scroll delegate (no handler, no parallax).
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ScrollDelegateIvars {
            handler_id: Cell::new(None),
            header: RefCell::new(None),
            title: RefCell::new(None),
            header_h: Cell::new(0.0),
            live: Cell::new(false),
            motion_node: Cell::new(0),
            stops: RefCell::default(),
            dragged_from: Cell::new(0.0),
        });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }

    fn set_handler(&self, handler_id: HandlerId) {
        self.ivars().handler_id.set(Some(handler_id));
    }

    /// Arms `.on_scroll_motion` forwarding with the scroll container's node id (`0` disarms).
    pub(crate) fn set_motion_node(&self, node: u64) {
        self.ivars().motion_node.set(node);
    }

    fn set_live(&self, live: bool) {
        self.ivars().live.set(live);
    }

    fn set_parallax(&self, header: Retained<UIView>, title: Option<Retained<UIView>>, height: f32) {
        *self.ivars().header.borrow_mut() = Some(header);
        *self.ivars().title.borrow_mut() = title;
        self.ivars().header_h.set(CGFloat::from(height.max(1.0)));
    }

    /// Tells the handler where the scroll view has settled.
    pub(crate) fn emit(&self, scroll_view: &UIScrollView) {
        let Some(handler) = self.ivars().handler_id.get() else {
            return;
        };
        let offset = scroll_view.contentOffset();
        enqueue_event_and_flush(
            handler,
            EventPayload::Scroll {
                x: offset.x as f32,
                y: offset.y as f32,
            },
        );
    }

    /// Stretchy / parallax header math. Pulled down (`y < 0`): scale `(h - y) / h` anchored at the
    /// visible top edge (translate `y / 2`). Scrolled up: translate `y * 0.45` and fade the bar in
    /// across the header's last 45%.
    fn apply_parallax(&self, y: CGFloat) {
        let h = self.ivars().header_h.get();
        if let Some(header) = self.ivars().header.borrow().as_ref() {
            let t = if y < 0.0 {
                let s = (h - y) / h;
                CGAffineTransform {
                    a: s,
                    b: 0.0,
                    c: 0.0,
                    d: s,
                    tx: 0.0,
                    ty: y / 2.0,
                }
            } else {
                CGAffineTransform {
                    a: 1.0,
                    b: 0.0,
                    c: 0.0,
                    d: 1.0,
                    tx: 0.0,
                    ty: y * 0.45,
                }
            };
            header.setTransform(t);
        }
        if let Some(title) = self.ivars().title.borrow().as_ref() {
            let alpha = ((y - h * 0.55) / (h * 0.3)).clamp(0.0, 1.0);
            title.setAlpha(alpha);
        }
    }
}

/// Direct UIKit view registry and [`MutationOp`] executor running on the iOS main thread.
///
/// Forces `setTranslatesAutoresizingMaskIntoConstraints(true)` on every view so `scion-layout`
/// (`taffy 0.16.1`) remains the sole geometry authority.
pub struct IosMounter {
    mtm: MainThreadMarker,
    /// Authored corner radius per node, re-clamped to a true capsule on every frame change.
    corner_radii: HashMap<NodeId, f32>,
    /// Corner radius and card shadow geometry already on each layer, so a frame that keeps them
    /// does not touch Core Animation again.
    applied_corners: RefCell<HashMap<NodeId, (f32, f32, f32)>>,
    /// `SetBackground` already applied per node (color, radius, border width, border color, card).
    applied_backgrounds: HashMap<NodeId, (u32, u32, u32, u32)>,
    /// Parent-relative frame last set on each view, so a node that moved with its parent (same
    /// local frame) is not re-framed.
    applied_frames: RefCell<HashMap<NodeId, Frame>>,
    /// Nodes whose own `SetFrame` is still ahead in the pass being applied: a parent's move does
    /// not re-frame them first with a stale rect.
    frames_ahead: HashSet<NodeId>,
    /// Nodes whose view was created during the pass being applied, drained by the host so an
    /// `.entering(..)` entrance plays exactly once on (re-)mount rather than every rebuild.
    newly_created: RefCell<Vec<NodeId>>,
    /// Exit presets registered by `.exiting(..)`, consulted when the node is destroyed.
    exit_registry: HashMap<NodeId, scion_core::Preset>,
    /// Departed `.exiting(..)` views kept mounted (interaction disabled) while their exit plays;
    /// ownership lives strictly in this Rust map — never captured by an ObjC completion closure.
    ghosts: HashMap<scion_core::GhostId, Retained<UIView>>,
    /// Ghosts awaiting their exit tracks to be started on the engine (drained by the host).
    pending_ghost_exits: Vec<GhostExit>,
    /// Opacity each node was last given, for the exit of a node already gone from the arena.
    opacities: HashMap<NodeId, f32>,
    /// `.layout_transition(..)` nodes and their last real (pre-transform) frames, consulted on
    /// `SetFrame`.
    flips: FlipTracker,
    /// Pending FLIP inversions to launch on the engine: `(node, inverted transform)`.
    pending_flips: Vec<(NodeId, scion_core::MotionTransform, scion_core::SpringConfig)>,
    /// `.on_pan_motion` nodes: the retained recognizer + its node-only target (kept alive here).
    pan_motion: HashMap<NodeId, PanMotion>,
    /// `.on_pan_motion` configs consulted when draining pan samples (axes/bounds/snap/release).
    pan_configs: HashMap<NodeId, scion_core::PanMotionConfig>,
    /// `.on_pan_motion(..)` nodes whose drag starts with a long press: their recognizer.
    lifts: HashMap<NodeId, gestures::Attached>,
    /// `.on_zoom_motion(..)` nodes: their recognizers, and what they may do.
    zooms: HashMap<NodeId, gestures::Zoom>,
    /// `.on_scroll_motion` bindings consulted when draining scroll samples (target/axis/maps).
    scroll_bindings: HashMap<NodeId, scion_core::ScrollMotionBinding>,
    /// Nodes built with [`TAG_CLIP`].
    clipped: HashSet<NodeId>,
    surfaces: HashMap<NodeId, surface::Surface>,
    root_container: Retained<UIView>,
    nav_controller: Option<Retained<UINavigationController>>,
    views: HashMap<NodeId, Retained<UIView>>,
    kinds: HashMap<NodeId, WidgetKind>,
    /// Mirror of every op applied here, for `scion dev` in-place reloads.
    #[cfg(scion_hot)]
    pub(crate) hot: scion_ota::hot::HotSwap,
    targets: HashMap<(NodeId, EventKind), Retained<ScionActionTarget>>,
    /// `Submit` and `FocusChanged` targets of each `UITextField` (controls do not retain them).
    field_targets: HashMap<(NodeId, EventKind), Retained<ScionActionTarget>>,
    /// The state of each slider and switch, and the receiver of its moves.
    controls: HashMap<NodeId, Retained<control::ScionControlTarget>>,
    /// Switches the app turned in the batch being applied, and whether to on.
    pending_switches: Vec<(Retained<UISwitch>, bool)>,
    /// What the app says about a node to VoiceOver.
    spoken: HashMap<NodeId, control::Spoken>,
    /// Long press recognizers and their targets, by node.
    long_presses: HashMap<NodeId, LongPress>,
    /// Retained scroll delegates per scroll view (UIScrollView's `delegate` is weak).
    scroll_delegates: HashMap<NodeId, Retained<ScionScrollDelegate>>,
    /// Retained native swipe-row controllers per row node.
    swipe_rows: HashMap<NodeId, Retained<motion::ScionSwipeController>>,
    /// Nodes whose staggered entrance has already played (replays on hidden -> visible).
    entered: std::collections::HashSet<NodeId>,
    /// Multi-line `TextInput` views: their delegate and placeholder label.
    multiline_views: HashMap<
        NodeId,
        (
            Retained<textview::ScionMultilineDelegate>,
            Retained<UILabel>,
        ),
    >,
    /// Native decoration layers (gradients, vector paths, arcs) per node.
    decorations: HashMap<NodeId, motion::Decoration>,
    /// Nodes whose entrance plays after the current frame's ops.
    pending_entrances: Vec<NodeId>,
    /// Nodes tagged [`TAG_GLASS`].
    glass: HashMap<NodeId, Rc<glass::Glass>>,
    /// What tells a scroll view which chrome lies over its edges.
    edges: HashMap<NodeId, Retained<UIScrollEdgeElementContainerInteraction>>,
    /// Those of [`Self::ghosts`], which still fade and change colour.
    ghost_glass: HashMap<scion_core::GhostId, Rc<glass::Glass>>,
    /// In-flight shared-element morphs keyed by the flying (destination) node.
    hero_flights: HashMap<NodeId, hero::HeroFlight>,
    /// Overlay (scrim) nodes whose dismiss tap only fires on the backdrop.
    overlays: HashSet<NodeId>,
    /// Shared delegate restricting overlay taps to the backdrop (gesture delegates are weak).
    backdrop: Retained<backdrop::ScionBackdropDelegate>,
    /// Last applied text style per `Text` node: the base rich spans inherit.
    text_styles: HashMap<NodeId, crate::rich::BaseStyle>,
    /// `Text` nodes' views (text rendered off the main thread).
    texts: async_text::TextViews,
    /// Encoded rich-text content per `Text` node (`scion_layout::rich`).
    rich_texts: HashMap<NodeId, String>,
    /// Link-tap targets on rich labels (gesture targets are unretained).
    link_targets: HashMap<NodeId, Retained<crate::rich::ScionLinkTarget>>,
    /// Scroll views tagged [`TAG_LIVE_SCROLL`] (report every tick to a recycler).
    live_scrolls: HashSet<NodeId>,
    /// Touch-origin feedback observers per node.
    feedback: HashMap<NodeId, Retained<feedback::ScionFeedbackRecognizer>>,
    /// Rubber-band drag controllers per node.
    rubber_bands: HashMap<NodeId, Retained<feedback::ScionRubberBandController>>,
    /// Predictive-back controllers per screen node.
    back_controllers: HashMap<NodeId, Retained<feedback::ScionPredictiveBackController>>,
    /// Drag-down dismiss controllers per card-modal node.
    dismiss_controllers: HashMap<NodeId, Retained<feedback::ScionDismissController>>,
    /// `Swipe` handlers (delivered by predictive back).
    swipe_handlers: HashMap<NodeId, HandlerId>,
    /// Anchored overlay surfaces: surface -> (anchor, gap).
    anchors: HashMap<NodeId, (NodeId, f32)>,
    /// Last-applied `hidden` state per node, used to fire a one-shot scroll-offset reset
    /// when a route/tab subtree transitions from hidden to visible.
    last_hidden: HashMap<NodeId, bool>,
    /// Last-applied `secureTextEntry` state per `TextInput` node (tracks changes in Rust because
    /// `UITextField` forwards `isSecureTextEntry` dynamically, which fails `objc2`'s debug check).
    last_secure: HashMap<NodeId, bool>,
    /// The colours of the hints of text fields.
    hints: HashMap<NodeId, textview::Hint>,
    /// What each text field is for, as its view was last told.
    entries: HashMap<NodeId, TextEntry>,
    /// `scion:native:*` bars and sheets, and the router's sheet.
    native: native::Natives,
    web_views: HashMap<NodeId, Retained<ScionWebViewDelegate>>,
    /// Host views mounted into `PlatformView` containers, by node, for updates and unmount.
    platform_views: HashMap<NodeId, crate::embed::MountedPlatformView>,
    text_views: HashMap<NodeId, Retained<ScionTextViewDelegate>>,
    scroll_axes: HashMap<NodeId, ScrollAxis>,
    /// Alerts with no label of their own, which announce their text.
    text_alerts: HashSet<NodeId>,
    /// Modal focus change queued during `apply_ops` (`Some(Some(id))` = focus modal, `Some(None)` = dismissed).
    pending_modal_announcement: Option<Option<NodeId>>,
    /// Whether the app was dark when the top views were last told.
    dark: Option<bool>,
    /// Whether the app reads from right to left.
    rtl: bool,
    /// How the system moves the keyboard that the next batch of frames makes room for.
    keyboard_move: Cell<Option<(f64, usize)>>,
    frames: FrameResolver,
    fonts: FontRegistry,
}

/// Semantic `tag` convention marking a container that should mount as a frosted-glass
/// `UIVisualEffectView` (floating dock / translucent chrome) instead of a plain `UIView`.
pub const TAG_GLASS: &str = "scion:glass";

/// Semantic `tag` convention marking the subtree hosted inside a native detented sheet
/// when [`MutationOp::PresentSheet`] fires (drag-to-dismiss product detail).
pub const TAG_SHEET: &str = "scion:sheet";

/// Semantic `tag` convention marking a horizontally paged scroll container (hero carousels):
/// mounts with `pagingEnabled` so each swipe settles exactly on one page.
pub const TAG_PAGED: &str = "scion:paged";

/// Semantic `tag` convention marking a scroll container whose offset resets to `(0, 0)` every
/// time it receives a visible `SetVisibility` (emitted by `scion_ui::PageScaffold` when its
/// reset key — root tab or active filter — changes).
pub const TAG_SCROLL_RESET: &str = "scion:scroll-reset";

/// Semantic `tag` convention marking a scroll view that reports its offset on every scroll tick
/// (virtual list / grid recyclers), not only when it settles.
pub const TAG_LIVE_SCROLL: &str = "scion:live-scroll";

/// Semantic `tag` convention marking a container that clips its children to its bounds
/// (height-animating accordion bodies reveal their content instead of spilling it).
pub const TAG_CLIP: &str = "scion:clip";

/// Applies a corner radius with Apple's continuous ("squircle") curvature, so rounded cards,
/// buttons and capsules match the system's own corner shape instead of a plain circular arc.
fn set_continuous_corner(layer: &CALayer, radius: f32) {
    layer.setCornerRadius(radius as CGFloat);
    // SAFETY: `kCACornerCurveContinuous` is an immutable QuartzCore constant (iOS 13+).
    layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
}

/// Gives `view` the untransformed frame `rect`. `UIView.frame` is undefined while a transform is
/// applied, so a view that is mid-motion is placed by bounds and centre instead.
fn place(view: &UIView, rect: CGRect) {
    // A switch keeps its own size, whatever frame it is given.
    if view.downcast_ref::<UISwitch>().is_some() {
        view.setCenter(CGPoint::new(
            rect.origin.x + rect.size.width / 2.0,
            rect.origin.y + rect.size.height / 2.0,
        ));
        return;
    }
    if let Some(bar) = view.downcast_ref::<progress::ScionProgressView>() {
        bar.set_height(rect.size.height);
    }
    let t = view.transform();
    if (t.a, t.b, t.c, t.d, t.tx, t.ty) == (1.0, 0.0, 0.0, 1.0, 0.0, 0.0) {
        view.setFrame(rect);
        return;
    }
    let anchor = view.layer().anchorPoint();
    // A scroll view's bounds origin is its content offset.
    view.setBounds(CGRect::new(view.bounds().origin, rect.size));
    view.setCenter(CGPoint::new(
        rect.origin.x + rect.size.width * anchor.x,
        rect.origin.y + rect.size.height * anchor.y,
    ));
}

/// An exit to start: `(ghost, exit preset, view size, node opacity)`.
type GhostExit = (scion_core::GhostId, scion_core::Preset, (f32, f32), f32);

/// A node's pan recognizer and its target.
type PanMotion = (
    Retained<motion::ScionPanMotionTarget>,
    Retained<objc2_ui_kit::UIPanGestureRecognizer>,
);

/// Takes the recognizer off its view before the target goes: recognizers do not retain their
/// targets, and an exiting view outlives its node.
fn detach_pan((target, pan): PanMotion) {
    if let Some(view) = pan.view() {
        view.removeGestureRecognizer(&pan);
    }
    drop(target);
}

/// A node's long press recognizer and its target.
type LongPress = (
    Retained<ScionActionTarget>,
    Retained<UILongPressGestureRecognizer>,
);

/// Takes the recognizer off its view before the target goes, as [`detach_pan`] does.
fn detach_long_press((target, press): LongPress) {
    if let Some(view) = press.view() {
        view.removeGestureRecognizer(&press);
    }
    drop(target);
}

impl Drop for IosMounter {
    fn drop(&mut self) {
        // Free any ghost still mid-exit so no detached view outlives the mounter.
        self.drop_all_ghosts();
        self.drop_natives();
        for (_, entry) in self.pan_motion.drain() {
            detach_pan(entry);
        }
        for (_, entry) in self.long_presses.drain() {
            detach_long_press(entry);
        }
        let bound = self.targets.keys().chain(self.field_targets.keys()).map(|(id, _)| *id);
        let bound: HashSet<NodeId> = bound.chain(self.controls.keys().copied()).collect();
        for id in bound {
            self.release_targets(id);
        }
        for (_, mounted) in self.platform_views.drain() {
            crate::embed::unmount_platform_view(mounted, self.mtm);
        }
    }
}

impl IosMounter {
    /// Mounts an interpreted frame using its viewport and an isolated runtime with no native hooks.
    pub fn apply_guest_frame(&mut self, ops: &[MutationOp], viewport: scion_core::Viewport) {
        let runtime = Runtime::with_viewport(viewport);
        self.apply_ops(ops, &runtime);
        self.settle_native(&runtime);
    }

    /// Creates an [`IosMounter`] targeting `root_container` (typically `ScionRootViewController.view`).
    pub fn new(root_container: Retained<UIView>, mtm: MainThreadMarker) -> Self {
        scion_layout::motion::set_played(true);
        // `scion_ui` asks while the app builds, on this thread, so a mounter is made first.
        scion_core::native::declare(&crate::native::DECLARED);
        forget_previous_mount();
        Self {
            mtm,
            root_container,
            nav_controller: None,
            views: HashMap::new(),
            kinds: HashMap::new(),
            #[cfg(scion_hot)]
            hot: scion_ota::hot::HotSwap::new(),
            targets: HashMap::new(),
            field_targets: HashMap::new(),
            controls: HashMap::new(),
            pending_switches: Vec::new(),
            spoken: HashMap::new(),
            long_presses: HashMap::new(),
            scroll_delegates: HashMap::new(),
            swipe_rows: HashMap::new(),
            entered: std::collections::HashSet::new(),
            pending_entrances: Vec::new(),
            decorations: HashMap::new(),
            text_views: HashMap::new(),
            corner_radii: HashMap::new(),
            applied_corners: RefCell::new(HashMap::new()),
            applied_backgrounds: HashMap::new(),
            applied_frames: RefCell::new(HashMap::new()),
            frames_ahead: HashSet::new(),
            newly_created: RefCell::new(Vec::new()),
            exit_registry: HashMap::new(),
            ghosts: HashMap::new(),
            pending_ghost_exits: Vec::new(),
            opacities: HashMap::new(),
            flips: FlipTracker::default(),
            pending_flips: Vec::new(),
            pan_motion: HashMap::new(),
            lifts: HashMap::new(),
            zooms: HashMap::new(),
            pan_configs: HashMap::new(),
            scroll_bindings: HashMap::new(),
            clipped: HashSet::new(),
            surfaces: HashMap::new(),
            glass: HashMap::new(),
            edges: HashMap::new(),
            ghost_glass: HashMap::new(),
            hero_flights: HashMap::new(),
            overlays: HashSet::new(),
            backdrop: backdrop::ScionBackdropDelegate::new(mtm),
            text_styles: HashMap::new(),
            texts: async_text::TextViews::default(),
            rich_texts: HashMap::new(),
            link_targets: HashMap::new(),
            live_scrolls: HashSet::new(),
            feedback: HashMap::new(),
            rubber_bands: HashMap::new(),
            back_controllers: HashMap::new(),
            dismiss_controllers: HashMap::new(),
            swipe_handlers: HashMap::new(),
            anchors: HashMap::new(),
            last_hidden: HashMap::new(),
            last_secure: HashMap::new(),
            hints: HashMap::new(),
            entries: HashMap::new(),
            native: native::Natives::default(),
            web_views: HashMap::new(),
            platform_views: HashMap::new(),
            multiline_views: HashMap::new(),
            scroll_axes: HashMap::new(),
            text_alerts: HashSet::new(),
            pending_modal_announcement: None,
            dark: None,
            rtl: false,
            keyboard_move: Cell::new(None),
            frames: FrameResolver::new(),
            fonts: FontRegistry::shared(),
        }
    }

    /// Attaches the `UINavigationController` that sheets are presented on when the window has no root
    /// controller. Nothing is ever pushed on it.
    pub fn set_navigation_controller(&mut self, nav: Retained<UINavigationController>) {
        self.nav_controller = Some(nav);
    }

    /// Content offset of the scroll container mounted for `id`. It is saved with the screen, and `scion dev` carries
    /// it across a reload that recreates the container.
    pub(crate) fn scroll_offset(&self, id: NodeId) -> Option<CGPoint> {
        if !matches!(self.kinds.get(&id), Some(WidgetKind::ScrollView | WidgetKind::LazyList)) {
            return None;
        }
        let view = self.views.get(&id)?;
        // SAFETY: scroll containers are mounted as `UIScrollView` (or its subclass
        // `UICollectionView`), which answers `contentOffset`.
        Some(unsafe { msg_send![&**view, contentOffset] })
    }

    /// Restores a content offset read by [`Self::scroll_offset`].
    #[cfg(scion_hot)]
    pub(crate) fn set_scroll_offset(&self, id: NodeId, offset: CGPoint) {
        if !matches!(self.kinds.get(&id), Some(WidgetKind::ScrollView | WidgetKind::LazyList)) {
            return;
        }
        if let Some(view) = self.views.get(&id) {
            // SAFETY: as in `scroll_offset`; `setContentOffset:` takes a `CGPoint`.
            let _: () = unsafe { msg_send![&**view, setContentOffset: offset] };
        }
    }

    /// Has the next batch, if it is made of frames alone, move for as long and on the curve as the keyboard does.
    pub(crate) fn move_with_keyboard(&self, (seconds, curve): (f64, usize)) {
        self.keyboard_move.set((seconds > 0.0).then_some((seconds, curve)));
    }

    /// Returns the number of live native `UIView`s currently mounted.
    #[inline]
    pub fn mounted_view_count(&self) -> usize {
        self.views.len()
    }

    /// Returns a reference to the mounted `UIView` for `id`, if present.
    #[inline]
    pub fn view_for(&self, id: NodeId) -> Option<&UIView> {
        self.views.get(&id).map(Retained::as_ref)
    }

    /// Every node with its view.
    #[cfg(scion_capture)]
    pub(crate) fn mounted_views(&self) -> impl Iterator<Item = (NodeId, &UIView)> {
        self.views.iter().map(|(id, view)| (*id, &**view))
    }

    /// Whether the children of `id` are a row and the actions that lie behind it until it is swiped.
    #[cfg(scion_capture)]
    pub(crate) fn is_swipe_row(&self, id: NodeId) -> bool {
        self.swipe_rows.contains_key(&id)
    }

    /// How the text of `id` sits in its view.
    #[cfg(scion_capture)]
    pub(crate) fn text_fit(&self, id: NodeId, mtm: MainThreadMarker) -> Option<async_text::Fit> {
        self.texts.fit(id, mtm)
    }

    /// The views of removed nodes that are still playing their exit.
    #[cfg(feature = "motion-acceptance")]
    pub(crate) fn ghost_views(&self) -> impl Iterator<Item = &UIView> {
        self.ghosts.values().map(Retained::as_ref)
    }

    /// What the text of `id` needs in the font its view draws with.
    #[cfg(feature = "motion-acceptance")]
    pub(crate) fn text_detail(&self, id: NodeId) -> Option<scion_core::motion_probe::TextDetail> {
        self.texts.detail(id, self.mtm)
    }

    /// The `NodeId` whose mounted view is `view` or its nearest ancestor (tap-to-inspect).
    pub fn node_for_view(&self, view: &UIView) -> Option<NodeId> {
        let mut cursor: Option<Retained<UIView>> = Some(view.retain());
        while let Some(v) = cursor {
            let ptr: *const UIView = &*v;
            if let Some((&id, _)) = self.views.iter().find(|(_, mounted)| std::ptr::eq(&***mounted, ptr)) {
                return Some(id);
            }
            if let Some((&id, _)) = self.glass.iter().find(|(_, glass)| std::ptr::eq(&*glass.content, ptr)) {
                return Some(id);
            }
            cursor = v.superview();
        }
        None
    }

    /// The Objective-C class backing `id` (`UILabel`, `UIVisualEffectView`, ...).
    pub fn native_class(&self, id: NodeId) -> String {
        self.views.get(&id).map_or_else(|| "unmounted".to_string(), |v| v.class().name().to_string_lossy().into_owned())
    }

    /// Clears per-node tracking after a full rebuild (node ids are reused by the new runtime).
    pub fn forget_tracking(&mut self) {
        self.last_hidden.clear();
        self.entered.clear();
        self.pending_entrances.clear();
        let _ = scion_layout::motion::drain();
    }

    /// Applies a flat frame-diff slice of [`MutationOp`]s directly to UIKit views.
    ///
    /// - Instant mutations run inside `CATransaction::setDisableActions(true)` +
    ///   `UIView::performWithoutAnimation` for zero 250ms implicit cross-fade lag.
    /// - Mutations carrying a [`TransitionSpec`] run on the OS render thread via
    ///   `UIViewPropertyAnimator` (120fps spring or cubic ease).
    pub fn apply_ops(&mut self, ops: &[MutationOp], runtime: &Runtime) {
        if ops.is_empty() {
            return;
        }
        #[cfg(scion_hot)]
        self.hot.observe(ops);
        let mut animated_frames: Vec<(NodeId, Frame, TransitionSpec)> = Vec::new();
        let mut animated_visibility: Vec<(NodeId, bool, f32, TransitionSpec)> = Vec::new();

        self.rtl = runtime.viewport().direction.is_rtl();
        // Only frames: what else a batch holds appears at once, and a view that was just made would fly in.
        let with_keyboard = self
            .keyboard_move
            .take()
            .filter(|(seconds, _)| *seconds > 0.0 && !UIAccessibilityIsReduceMotionEnabled())
            .filter(|_| ops.iter().all(|op| matches!(op, MutationOp::SetFrame { .. } | MutationOp::SetContentSize { .. })));
        CATransaction::begin();
        // The animation of the keyboard is made of the layers' own actions.
        CATransaction::setDisableActions(with_keyboard.is_none());
        let mtm = self.mtm;
        let this = RefCell::new(self);
        let this_ref = &this;
        let frames_cell = RefCell::new(&mut animated_frames);
        let vis_cell = RefCell::new(&mut animated_visibility);
        let frames_ref = &frames_cell;
        let vis_ref = &vis_cell;

        let block = StackBlock::new(move || {
            let mut mounter = this_ref.borrow_mut();
            mounter.apply_ops_inner(ops, runtime, &mut frames_ref.borrow_mut(), &mut vis_ref.borrow_mut());
            scion_core::ingress::set_applying("Flush");
            mounter.texts.flush(runtime.viewport().scale_factor);
        });
        match with_keyboard {
            Some((seconds, curve)) => {
                let block: &block2::DynBlock<dyn Fn() + '_> = &block;
                // SAFETY: only the lifetime changes. UIKit runs the animations before the call returns, and
                // keeps nothing of them.
                let block: &block2::DynBlock<dyn Fn()> = unsafe { std::mem::transmute(block) };
                UIView::animateWithDuration_delay_options_animations_completion(
                    seconds,
                    0.0,
                    // The curve of the keyboard has no name. Its number is in the bits for one all the same.
                    UIViewAnimationOptions(curve << 16) | UIViewAnimationOptions::BeginFromCurrentState,
                    block,
                    None,
                    mtm,
                );
            }
            None => UIView::performWithoutAnimation(&block, mtm),
        }
        CATransaction::commit();

        let mounter = this.into_inner();
        for (id, frame, spec) in animated_frames {
            mounter.animate_frame(id, frame, spec);
        }
        for (id, hidden, opacity, spec) in animated_visibility {
            mounter.animate_visibility(id, hidden, opacity, spec);
        }
        mounter.turn_switches();
        if let Some(target) = mounter.pending_modal_announcement.take() {
            let view = target.and_then(|id| mounter.views.get(&id).map(|v| &**v));
            screen_changed(view);
        }
    }

    fn apply_ops_inner(
        &mut self,
        ops: &[MutationOp],
        runtime: &Runtime,
        animated_frames: &mut Vec<(NodeId, Frame, TransitionSpec)>,
        animated_visibility: &mut Vec<(NodeId, bool, f32, TransitionSpec)>,
    ) {
        crate::images::set_screen_scale(runtime.viewport().scale_factor);
        self.frames_ahead.clear();
        self.frames_ahead.extend(ops.iter().filter_map(|op| match op {
            MutationOp::SetFrame { id, .. } => Some(*id),
            _ => None,
        }));
        let leaving = scion_core::exit::leaving(ops, |id| self.exit_registry.contains_key(&id));
        for op in ops {
            // What a callback that comes back in during this op will be reported against.
            scion_core::ingress::set_applying(op.name());
            match op {
                MutationOp::CreateView { id, kind } => {
                    self.create_view(*id, *kind, runtime);
                }
                MutationOp::DestroyView { id } => {
                    self.destroy_view(*id);
                }
                MutationOp::RetainGhost { id, ghost } => {
                    self.retain_ghost(*id, *ghost);
                }
                MutationOp::AttachChild {
                    parent,
                    child,
                    index,
                } => {
                    self.attach_child(*parent, *child, *index);
                }
                MutationOp::DetachChild { parent, child } if leaving.contains(child) => self.frames.detach(*parent, *child),
                MutationOp::DetachChild { parent, child } => {
                    self.detach_child(*parent, *child);
                }
                MutationOp::SetFrame {
                    id,
                    x,
                    y,
                    width,
                    height,
                    transition,
                } => {
                    self.note_entrance(*id, runtime);
                    self.set_frame(
                        *id,
                        Frame {
                            x: *x,
                            y: *y,
                            width: *width,
                            height: *height,
                        },
                        *transition,
                        animated_frames,
                    );
                }
                MutationOp::SetContentSize { id, width, height } => {
                    self.set_content_size(*id, *width, *height, runtime);
                }
                MutationOp::SetText { id, text } => {
                    self.set_text(*id, text);
                }
                MutationOp::SetTextStyle {
                    id,
                    font_size,
                    weight,
                    color_rgba,
                    font_family,
                } => {
                    self.set_text_style(
                        *id,
                        *font_size,
                        *weight,
                        *color_rgba,
                        font_family.as_deref(),
                        runtime,
                    );
                }
                MutationOp::SetBackground {
                    id,
                    color_rgba,
                    corner_radius,
                    border_width,
                    border_rgba,
                } => {
                    self.set_background(
                        *id,
                        *color_rgba,
                        *corner_radius,
                        *border_width,
                        *border_rgba,
                    );
                }
                MutationOp::SetVisibility {
                    id,
                    hidden,
                    opacity,
                    transition,
                } => {
                    // Reset scroll position to the top the moment a route/tab subtree is revealed
                    // (hidden -> visible), so switching tabs/filters always opens at (0, 0). A
                    // screen of a router host opens where it was left.
                    let was_hidden = self.last_hidden.insert(*id, *hidden);
                    self.opacities.insert(*id, *opacity);
                    let tag = runtime.get_node(*id).and_then(|n| n.tag.as_deref());
                    // A `scion:scroll-reset` container re-emits visibility whenever its owner's
                    // reset key changes (root tab / filter switch): scroll it back to (0, 0) too.
                    let keyed_reset = !*hidden && tag == Some(TAG_SCROLL_RESET);
                    let keeps_scroll = tag.is_some_and(|tag| tag.starts_with(ROUTE_TAG));
                    if !*hidden && was_hidden == Some(true) {
                        // Re-shown (e.g. a filter brought a tile back): replay its entrance.
                        self.reset_entrance(*id);
                        self.note_entrance(*id, runtime);
                    }
                    if keyed_reset || (!*hidden && was_hidden != Some(false) && !keeps_scroll) {
                        self.reset_scroll_offsets(*id, runtime);
                    }
                    if self.is_a11y_modal(*id) {
                        if !*hidden && was_hidden != Some(false) {
                            self.pending_modal_announcement = Some(Some(*id));
                        } else if *hidden && was_hidden == Some(false) {
                            self.pending_modal_announcement = Some(None);
                        }
                    }
                    if let Some(spec) = *transition {
                        animated_visibility.push((*id, *hidden, *opacity, spec));
                    } else {
                        self.set_visibility(*id, *hidden, *opacity);
                    }
                }
                MutationOp::BindEvent {
                    id,
                    event,
                    handler_id,
                } => {
                    let haptic = runtime.get_node(*id).and_then(|n| n.haptic);
                    self.bind_event(*id, *event, *handler_id, haptic);
                }
                MutationOp::SetImage {
                    id,
                    source,
                    content_mode,
                } => {
                    let (point_size, weight) = runtime
                        .get_node(*id)
                        .map(|n| (n.text_style.font_size, n.text_style.weight))
                        .unwrap_or((17.0, 400));
                    self.set_image(*id, source, *content_mode, point_size, weight);
                }
                MutationOp::SetAccessibility {
                    id,
                    label,
                    role,
                    hint,
                    disabled,
                    test_id,
                } => {
                    self.set_accessibility(
                        *id,
                        label.as_deref(),
                        *role,
                        hint.as_deref(),
                        *disabled,
                    );
                    // XCUITest / Maestro find the view by this; VoiceOver never reads it.
                    if let Some(view) = self.views.get(id) {
                        view.setAccessibilityIdentifier(test_id.as_deref().map(NSString::from_str).as_deref());
                    }
                }
                MutationOp::SetControl { id, control } => self.set_control(*id, *control),
                MutationOp::SetA11yState { id, state } => self.set_a11y_state(*id, state),
                MutationOp::SetA11yTree { id, tree } => self.set_a11y_tree(*id, *tree),
                // After the frame, with the view that is now on screen: VoiceOver starts there.
                MutationOp::AnnounceScreen { id } => {
                    self.pending_modal_announcement = Some(Some(*id));
                }
                MutationOp::SetScrollAxis { id, axis } => {
                    self.set_scroll_axis(*id, *axis);
                }
                MutationOp::LoadWebView { id, config } => {
                    self.load_web_view(*id, config);
                }
                MutationOp::BindPlatformView { id, slot, params, gestures } => {
                    if let Some(previous) = self.platform_views.remove(id) {
                        crate::embed::unmount_platform_view(previous, self.mtm);
                    }
                    if let Some(container) = self.views.get(id)
                        && let Some(mounted) = mount_platform_view(container, slot, params, *gestures, self.mtm)
                    {
                        self.platform_views.insert(*id, mounted);
                    }
                }
                MutationOp::UpdatePlatformView { id, params } => {
                    if let Some(mounted) = self.platform_views.get(id) {
                        crate::embed::update_platform_view(mounted, params, self.mtm);
                    }
                }
                // The rows are never in the arena, so there is nothing to mount: `cx.lazy_list` is an
                // empty scroll view here as on every host.
                MutationOp::BindListTemplate { .. } | MutationOp::UpdateListItem { .. } => {
                    log_unsupported_once("the rows of `cx.lazy_list`; use `scion_ui::virtual_list`");
                }
                // The router changes screens inside this view tree and gives these ops no view to
                // show: a controller pushed for them would cover the app with an empty screen, and
                // a pop could remove a screen of the app Scion is embedded in. `crate::navigation`
                // says why UIKit draws the bars and never keeps the stack.
                MutationOp::PushRoute { .. } | MutationOp::PopRoute { .. } => {
                    log_unsupported_once("native route transitions (`PushRoute` / `PopRoute`)");
                }
                MutationOp::PresentSheet {
                    sheet_id: _,
                    detents,
                    animated,
                } => {
                    self.open_router_sheet(detents, *animated);
                }
                MutationOp::DismissSheet { animated } => self.close_router_sheet(*animated),
                MutationOp::RegisterFont {
                    family,
                    weight,
                    bytes,
                } => {
                    self.fonts.register(family, *weight, bytes);
                }
                MutationOp::SetTransform {
                    id,
                    translate_x,
                    translate_y,
                    scale_x,
                    scale_y,
                    rotation_rad,
                    opacity,
                } => {
                    self.set_transform(
                        *id,
                        *translate_x,
                        *translate_y,
                        *scale_x,
                        *scale_y,
                        *rotation_rad,
                        *opacity,
                    );
                }
                MutationOp::SetProgress { id, value } => {
                    self.set_progress(*id, *value);
                }
                MutationOp::PerformHaptic { style } => {
                    play_haptic(*style, self.mtm);
                }
                MutationOp::SetFocus { id } => {
                    self.set_focus(*id);
                }
                MutationOp::SetReturnKeyType { id, kind } => {
                    self.set_return_key_type(*id, *kind);
                }
                MutationOp::SetRefreshing { id, refreshing } => {
                    self.set_refreshing(*id, *refreshing);
                }
                // In-tree overlays are laid out by taffy; here their dismiss tap is limited to
                // the backdrop (whether the tap is bound before or after this op).
                MutationOp::PresentOverlay { id, .. } => {
                    self.overlays.insert(*id);
                    if let Some(view) = self.views.get(id) {
                        self.backdrop.install(view);
                    }
                    self.apply_a11y_structure(*id);
                }
                MutationOp::SetPlaceholder { id, text } => self.set_placeholder_text(*id, text),
                MutationOp::SetTextInsets { id, insets } => self.texts.set_insets(*id, *insets),
                MutationOp::SetSurface { id, surface } => self.set_surface(*id, surface),
                MutationOp::SetImagePlaceholder { id, color_rgba } => {
                    self.set_placeholder_color(*id, *color_rgba);
                    if let Some(image) = self
                        .views
                        .get(id)
                        .and_then(|v| v.downcast_ref::<UIImageView>())
                    {
                        let color = uicolor_from_rgba(*color_rgba);
                        crate::images::set_placeholder(
                            image,
                            scion_core::node_id_to_u64(*id),
                            color,
                        );
                    }
                }
                // The overlay's own nodes are hidden or destroyed by the core.
                MutationOp::DismissOverlay { .. } => {}
            }
        }
        self.settle_glass(ops, runtime);
        self.settle_edges(ops, runtime);
    }

    fn create_view(&mut self, id: NodeId, kind: WidgetKind, runtime: &Runtime) {
        let mut material = runtime.get_node(id).and_then(|n| n.tag.as_deref()).and_then(GlassMaterial::parse);
        if material.is_some() && kind != WidgetKind::View {
            material = None;
            let why = "glass is the material of a plain container";
            if scion_core::native::refuse(TAG_GLASS, why) {
                log_unsupported_once(&format!("`{TAG_GLASS}` on a {kind:?}: {why}"));
            }
        }
        let view: Retained<UIView> = match kind {
            WidgetKind::View if let Some(material) = material => {
                let glass = glass::Glass::new(material, is_chrome(runtime, id), self.mtm);
                let view = glass.view.clone().into_super();
                self.glass.insert(id, Rc::new(glass));
                view
            }
            WidgetKind::View if runtime.get_node(id).is_some_and(|n| n.is_overlay) => {
                backdrop::ScionOverlayView::new(self.mtm).into_super()
            }
            WidgetKind::View if runtime.get_node(id).and_then(|n| n.tag.as_deref()).is_some_and(is_bar_tag) => {
                chrome::ScionChromeView::new(self.mtm).into_super()
            }
            WidgetKind::Screen | WidgetKind::View => {
                UIView::initWithFrame(self.mtm.alloc(), CGRect::ZERO)
            }
            WidgetKind::Text => self.texts.create(id, self.mtm),
            WidgetKind::Button => {
                let button = button::ScionButton::new(self.mtm);
                button.set_title_view(self.texts.create_title(id, &button, self.mtm));
                button.into_super().into_super().into_super()
            }
            WidgetKind::TextInput
                if scion_layout::TextTraits::parse(
                    runtime
                        .get_node(id)
                        .and_then(|n| n.text_style.font_family.as_deref()),
                )
                .multiline =>
            {
                self.create_text_view(id)
            }
            WidgetKind::TextInput if runtime.get_node(id).and_then(|n| n.tag.as_deref()) == Some(scion_core::native::SEARCH) => {
                entry::search_field(self.mtm)
            }
            WidgetKind::TextInput => {
                let field = UITextField::initWithFrame(self.mtm.alloc(), CGRect::ZERO);
                entry::pad(&field, self.mtm);
                field.into_super().into_super()
            }
            WidgetKind::ScrollView | WidgetKind::LazyList => {
                let scroll = ScionScrollView::new(self.mtm);
                // Carousels/chip strips never show a horizontal track; vertical lists keep theirs.
                scroll.setShowsHorizontalScrollIndicator(false);
                scroll.setScrollEnabled(true);
                scroll.setAlwaysBounceVertical(true);
                // Rust has made room for the status bar, the home indicator and the bars. UIKit would do it again
                // for a scroll view that reaches the edge of the window.
                scroll.setContentInsetAdjustmentBehavior(UIScrollViewContentInsetAdjustmentBehavior::Never);
                // The keyboard goes with the finger that pushes it down, as in the system's own lists.
                scroll.setKeyboardDismissMode(UIScrollViewKeyboardDismissMode::Interactive);
                scroll.setDelaysContentTouches(false);
                // Paged carousels snap one page per swipe (`scion:paged` tag convention).
                if runtime
                    .get_node(id)
                    .and_then(|n| n.tag.as_deref())
                    .is_some_and(|t| t == TAG_PAGED)
                {
                    scroll.setPagingEnabled(true);
                }
                // Commit a drag to one axis, as `scion_core::ScrollAxisLock` does.
                scroll.setDirectionalLockEnabled(true);
                if runtime
                    .get_node(id)
                    .and_then(|n| n.tag.as_deref())
                    .is_some_and(|t| t == TAG_LIVE_SCROLL)
                {
                    self.live_scrolls.insert(id);
                }
                scroll.into_super().into_super()
            }
            WidgetKind::MetalSurface => ScionMetalView::new(self.mtm).into_super(),
            WidgetKind::Image => {
                let image_view = UIImageView::initWithFrame(self.mtm.alloc(), CGRect::ZERO);
                image_view.setContentMode(UIViewContentMode::ScaleAspectFill);
                image_view.setClipsToBounds(true);
                image_view.into_super()
            }
            WidgetKind::ProgressBar => progress::ScionProgressView::new(self.mtm).into_super().into_super(),
            WidgetKind::Shimmer => ScionShimmerView::new(self.mtm).into_super(),
            WidgetKind::WebView => {
                self.web_views
                    .insert(id, ScionWebViewDelegate::new(self.mtm));
                new_web_view(self.mtm)
            }
            WidgetKind::RichTextInput => {
                let text_view = UITextView::initWithFrame(self.mtm.alloc(), CGRect::ZERO);
                // With UIKit's own 5pt line padding, an even 8pt on every side.
                text_view.setTextContainerInset(UIEdgeInsets {
                    top: 8.0,
                    left: 3.0,
                    bottom: 8.0,
                    right: 3.0,
                });
                text_view.into_super().into_super()
            }
            WidgetKind::PlatformView => {
                let container = UIView::initWithFrame(self.mtm.alloc(), CGRect::ZERO);
                container.setClipsToBounds(true);
                container
            }
            WidgetKind::Slider => self.create_slider(id),
            WidgetKind::Switch => self.create_switch(id),
            WidgetKind::Spinner => self.create_spinner(),
        };

        if runtime.get_node(id).and_then(|n| n.tag.as_deref()) == Some(TAG_CLIP) {
            view.setClipsToBounds(true);
            self.clipped.insert(id);
        }

        // Single geometry authority: disable Auto Layout constraint translation.
        view.setTranslatesAutoresizingMaskIntoConstraints(true);
        if runtime.viewport().direction.is_rtl() {
            // Aligns text and mirrors controls. Frames are set explicitly, so they do not move.
            view.setSemanticContentAttribute(UISemanticContentAttribute::ForceRightToLeft);
        }

        if runtime.root() == Some(id) || kind == WidgetKind::Screen {
            view.setOverrideUserInterfaceStyle(user_interface_style(runtime.viewport().dark_mode));
            self.root_container.addSubview(&view);
        }

        if runtime.has_native_view_hooks(id) {
            let mut handle: Retained<UIView> = view.clone();
            runtime.invoke_native_view_hooks(id, &mut handle);
        }

        self.note_request(id, runtime);
        self.applied_frames.borrow_mut().remove(&id);
        self.views.insert(id, view);
        self.kinds.insert(id, kind);
        self.newly_created.borrow_mut().push(id);
    }

    /// Takes the nodes whose views were created since the last call (so the host plays each
    /// `.entering(..)` entrance exactly once per mount).
    pub(crate) fn take_newly_created(&self) -> Vec<NodeId> {
        std::mem::take(&mut self.newly_created.borrow_mut())
    }

    /// The last-applied size (points) of `node`'s view, used to resolve entrance/exit presets
    /// (e.g. a slide offset defaulting to the node's own width).
    pub(crate) fn node_size(&self, node: NodeId) -> Option<(f32, f32)> {
        self.applied_frames.borrow().get(&node).map(|f| (f.width, f.height))
    }

    /// Registers `preset` as `node`'s exit animation (from a drained `.exiting(..)` request),
    /// consulted when the node is later destroyed. Idempotent across rebuilds.
    pub(crate) fn register_exit(&mut self, node: NodeId, preset: scion_core::Preset) {
        self.exit_registry.insert(node, preset);
    }

    /// Registers `spring` as `node`'s FLIP layout-transition (from a drained
    /// `.layout_transition(..)` request), consulted when the node's layout rect changes.
    pub(crate) fn register_layout_transition(&mut self, node: NodeId, spring: scion_core::SpringConfig) {
        self.flips.register(node, spring, self.frames.local_frame(node));
    }

    /// Whether `node` was asked to animate the moves of its layout.
    pub(crate) fn has_layout_transition(&self, node: NodeId) -> bool {
        self.flips.springs().contains_key(&node)
    }

    /// Moves of the layout show at once on `node` from now on, and so does the one that was just applied.
    pub(crate) fn drop_layout_transition(&mut self, node: NodeId) {
        self.flips.remove(node);
        self.pending_flips.retain(|(moved, ..)| *moved != node);
    }

    /// Attaches a native pan recognizer to `node`'s view (idempotent) and stores its config. The
    /// recognizer target holds only the node id and pushes samples to the deferred queue.
    pub(crate) fn attach_pan_motion(&mut self, node: NodeId, config: scion_core::PanMotionConfig) {
        let start = config.start;
        self.pan_configs.insert(node, config);
        let Some(view) = self.views.get(&node).cloned() else {
            return;
        };
        if start == scion_core::PanStart::LongPress {
            if let Some(entry) = self.pan_motion.remove(&node) {
                detach_pan(entry);
            }
            self.lifts.entry(node).or_insert_with(|| gestures::attach_lift(&view, node, self.mtm));
            return;
        }
        self.lifts.remove(&node);
        if self.pan_motion.contains_key(&node) {
            return;
        }
        let target = crate::mounter::motion::ScionPanMotionTarget::new(scion_core::node_id_to_u64(node), self.mtm);
        // SAFETY: `target` is retained in `self.pan_motion` for the recognizer's lifetime and
        // implements `handlePanMotion:`.
        let pan = unsafe {
            objc2_ui_kit::UIPanGestureRecognizer::initWithTarget_action(
                self.mtm.alloc(),
                Some(target.as_ref()),
                Some(objc2::sel!(handlePanMotion:)),
            )
        };
        view.setUserInteractionEnabled(true);
        view.addGestureRecognizer(&pan);
        self.pan_motion.insert(node, (target, pan));
    }

    /// Lets two fingers zoom `node`, or changes how far.
    pub(crate) fn attach_zoom_motion(&mut self, node: NodeId, config: scion_core::ZoomMotionConfig) {
        if let Some(known) = self.zooms.get_mut(&node).filter(|known| known.hears_the_same(&config)) {
            known.keep(config);
        } else if let Some(view) = self.views.get(&node) {
            // The old recognizers go before the new ones come.
            self.zooms.remove(&node);
            self.zooms.insert(node, gestures::attach_zoom(view, node, config, self.mtm));
        }
    }

    pub(crate) fn zoom_config(&self, node: NodeId) -> Option<&scion_core::ZoomMotionConfig> {
        self.zooms.get(&node).map(|zoom| &zoom.config)
    }

    /// Registers a scroll-motion binding on scroll container `node` and arms its delegate so
    /// `scrollViewDidScroll` pushes offset samples.
    pub(crate) fn register_scroll_motion(&mut self, node: NodeId, binding: scion_core::ScrollMotionBinding) {
        self.scroll_bindings.insert(node, binding);
        if let Some(delegate) = self.scroll_delegate(node) {
            delegate.set_motion_node(scion_core::node_id_to_u64(node));
        }
    }

    /// The pan config registered for `node`, if any (read by the host when draining samples).
    pub(crate) fn pan_config(&self, node: NodeId) -> Option<scion_core::PanMotionConfig> {
        self.pan_configs.get(&node).cloned()
    }

    /// The scroll-motion binding registered for scroll container `node`, if any.
    pub(crate) fn scroll_binding(&self, node: NodeId) -> Option<scion_core::ScrollMotionBinding> {
        self.scroll_bindings.get(&node).cloned()
    }

    /// Takes the ghost exits queued since the last call, so the host can start their exit tracks
    /// on the engine.
    pub(crate) fn take_pending_ghost_exits(&mut self) -> Vec<GhostExit> {
        std::mem::take(&mut self.pending_ghost_exits)
    }

    /// Takes the FLIP inversions queued this flush: `(node, inverted transform, spring)`.
    pub(crate) fn take_pending_flips(&mut self) -> Vec<(NodeId, scion_core::MotionTransform, scion_core::SpringConfig)> {
        std::mem::take(&mut self.pending_flips)
    }

    /// Removes and frees a finished ghost's native view (`removeFromSuperview` + drop). A no-op if
    /// the ghost was already removed (e.g. by [`Self::drop_all_ghosts`]).
    pub(crate) fn remove_ghost(&mut self, ghost: scion_core::GhostId) {
        self.ghost_glass.remove(&ghost);
        if let Some(view) = self.ghosts.remove(&ghost) {
            view.removeFromSuperview();
        } else {
            self.destroy_view(ghost.0);
        }
    }

    /// Hands the view of `id` to an exit that outlives the tree ([`MutationOp::RetainGhost`]):
    /// everything else known about `id` is dropped, because the next tree reissues it. The view
    /// stays where it is, deaf to touches and hidden from VoiceOver, until it is freed as `ghost`.
    fn retain_ghost(&mut self, id: NodeId, ghost: NodeId) {
        self.release_targets(id);
        let view = self.views.remove(&id);
        let platform_view = self.platform_views.remove(&id);
        let glass = self.glass.remove(&id);
        self.exit_registry.remove(&id);
        self.destroy_view(id);
        if let Some(view) = view {
            view.endEditing(true);
            view.setUserInteractionEnabled(false);
            view.setAccessibilityElementsHidden(true, self.mtm);
            self.views.insert(ghost, view);
        }
        if let Some(mounted) = platform_view {
            self.platform_views.insert(ghost, mounted);
        }
        if let Some(glass) = glass {
            self.glass.insert(ghost, glass);
        }
    }

    /// The exits and layout transitions registered for the mounted tree.
    pub(crate) fn motion_registrations(
        &self,
    ) -> (&HashMap<NodeId, scion_core::Preset>, &HashMap<NodeId, scion_core::SpringConfig>) {
        (&self.exit_registry, self.flips.springs())
    }

    /// Tears down every remaining ghost immediately (root teardown / `Drop`): no exit plays.
    pub(crate) fn drop_all_ghosts(&mut self) {
        self.ghost_glass.clear();
        for (_, view) in self.ghosts.drain() {
            view.removeFromSuperview();
        }
    }

    /// Resets the `contentOffset` of every scroll container inside `id`'s subtree to the top,
    /// fired once when a route/tab subtree transitions from hidden to visible so screens always
    /// open at `(0, 0)` instead of inheriting a previous scroll position.
    fn reset_scroll_offsets(&self, id: NodeId, runtime: &Runtime) {
        if let Some(view) = self.views.get(&id)
            && let Some(scroll) = view.downcast_ref::<UIScrollView>()
        {
            scroll.setContentOffset(CGPoint::new(0.0, 0.0));
        }
        if let Some(node) = runtime.get_node(id) {
            for &child in &node.children {
                self.reset_scroll_offsets(child, runtime);
            }
        }
    }

    /// Finds the first node carrying the given semantic `tag` (used to locate the subtree hosted
    /// inside a native sheet).
    fn find_tagged(&self, tag: &str, runtime: &Runtime) -> Option<NodeId> {
        runtime
            .nodes()
            .find(|(_, n)| n.tag.as_deref() == Some(tag))
            .map(|(id, _)| id)
    }

    /// Takes the targets of `id`'s control off it and lets go of them: a control does not retain
    /// its targets, and its view can outlive the node.
    fn release_targets(&mut self, id: NodeId) {
        let view = self.views.get(&id);
        for event in [EventKind::Submit, EventKind::FocusChanged] {
            if let Some(target) = self.field_targets.remove(&(id, event))
                && let Some(view) = view
            {
                unbind_control(view, &target);
            }
        }
        for event in [EventKind::Tap, EventKind::TextChanged, EventKind::Refresh] {
            if let Some(target) = self.targets.remove(&(id, event)) {
                if let Some(view) = view {
                    match view.downcast_ref::<UIScrollView>().and_then(UIScrollView::refreshControl) {
                        Some(refresh) if event == EventKind::Refresh => unbind_control(&refresh, &target),
                        _ => unbind_control(view, &target),
                    }
                }
                // The tap being handled may be what removes the node: let its action return first.
                let _ = Retained::autorelease_ptr(target);
            }
        }
        if let Some(target) = self.controls.remove(&id) {
            if let Some(view) = view {
                unbind_control(view, &target);
            }
            let _ = Retained::autorelease_ptr(target);
        }
    }

    fn destroy_view(&mut self, id: NodeId) {
        self.forget_request(id);
        let opacity = self.opacities.remove(&id).unwrap_or(1.0);
        self.flips.remove(id);
        if let Some(entry) = self.pan_motion.remove(&id) {
            detach_pan(entry);
        }
        if let Some(entry) = self.long_presses.remove(&id) {
            detach_long_press(entry);
        }
        self.lifts.remove(&id);
        self.zooms.remove(&id);
        self.release_targets(id);
        self.pan_configs.remove(&id);
        self.scroll_bindings.remove(&id);
        // Ghost-pool interception: a node with a registered `.exiting(..)` keeps its native view
        // mounted (interaction off, still in its superview so z-order / clipping stay intact) until
        // its exit animation settles. The view's ownership moves into `ghosts`, never into an ObjC
        // closure, so there is no retain cycle. All other logical bookkeeping is cleared below.
        match self.exit_registry.remove(&id) {
            Some(preset) => {
                if let Some(view) = self.views.remove(&id) {
                    view.setUserInteractionEnabled(false);
                    let size = self
                        .applied_frames
                        .borrow()
                        .get(&id)
                        .map_or((0.0, 0.0), |f| (f.width, f.height));
                    let ghost = scion_core::GhostId(id);
                    self.pending_ghost_exits
                        .push((ghost, preset, size, opacity));
                    self.ghosts.insert(ghost, view);
                    if let Some(glass) = self.glass.remove(&id) {
                        self.ghost_glass.insert(ghost, glass);
                    }
                }
            }
            None => {
                if let Some(view) = self.views.remove(&id) {
                    view.removeFromSuperview();
                }
            }
        }
        if let Some(mounted) = self.platform_views.remove(&id) {
            crate::embed::unmount_platform_view(mounted, self.mtm);
        }
        self.texts.remove(id);
        self.applied_corners.borrow_mut().remove(&id);
        self.corner_radii.remove(&id);
        self.clipped.remove(&id);
        self.surfaces.remove(&id);
        self.applied_backgrounds.remove(&id);
        self.applied_frames.borrow_mut().remove(&id);
        self.kinds.remove(&id);
        self.glass.remove(&id);
        self.release_edge(id);
        self.hero_flights.remove(&id);
        self.overlays.remove(&id);
        self.text_styles.remove(&id);
        self.rich_texts.remove(&id);
        self.link_targets.remove(&id);
        self.live_scrolls.remove(&id);
        self.feedback.remove(&id);
        self.rubber_bands.remove(&id);
        if let Some(back) = self.back_controllers.remove(&id) {
            back.detach();
        }
        if let Some(dismiss) = self.dismiss_controllers.remove(&id) {
            dismiss.detach();
        }
        self.swipe_handlers.remove(&id);
        self.anchors.remove(&id);
        crate::images::forget(scion_core::node_id_to_u64(id));
        self.last_hidden.remove(&id);
        self.last_secure.remove(&id);
        self.entries.remove(&id);
        self.hints.remove(&id);
        self.scroll_delegates.remove(&id);
        self.swipe_rows.remove(&id);
        self.entered.remove(&id);
        self.decorations.remove(&id);
        self.text_views.remove(&id);
        self.web_views.remove(&id);
        self.multiline_views.remove(&id);
        self.scroll_axes.remove(&id);
        self.text_alerts.remove(&id);
        self.spoken.remove(&id);
        self.frames.remove(id);
    }

    /// Clears all exit/FLIP bookkeeping and tears down every remaining ghost view — called on a
    /// live rebuild (theme switch) and on `Drop`, so no ghost outlives the view tree it belonged to.
    pub(crate) fn clear_motion_state(&mut self) {
        self.drop_all_ghosts();
        self.exit_registry.clear();
        self.pending_ghost_exits.clear();
        self.flips.clear();
        self.pending_flips.clear();
        for (_, entry) in self.pan_motion.drain() {
            detach_pan(entry);
        }
        self.lifts.clear();
        self.zooms.clear();
        self.pan_configs.clear();
        self.scroll_bindings.clear();
    }

    /// Forgets the exits, layout transitions, pans and scroll bindings registered on the mounted
    /// views, before a rebuild that keeps the views registers its own.
    pub(crate) fn clear_motion_registrations(&mut self) {
        self.exit_registry.clear();
        self.flips.clear();
        self.pan_configs.clear();
        self.zooms.values_mut().for_each(gestures::Zoom::forget);
        for (node, _) in self.scroll_bindings.drain() {
            if let Some(delegate) = self.scroll_delegates.get(&node) {
                delegate.set_motion_node(0);
            }
        }
    }

    /// Detaches the recognizers of nodes the rebuild did not register a pan on again.
    pub(crate) fn drop_unregistered_pans(&mut self) {
        let stale: Vec<NodeId> = self
            .pan_motion
            .keys()
            .filter(|node| !self.pan_configs.contains_key(*node))
            .copied()
            .collect();
        for node in stale {
            if let Some(entry) = self.pan_motion.remove(&node) {
                detach_pan(entry);
            }
        }
        let pans = &self.pan_configs;
        self.lifts.retain(|node, _| pans.contains_key(node));
        self.zooms.retain(|_, zoom| zoom.is_asked_for());
    }

    fn attach_child(&mut self, parent: NodeId, child: NodeId, index: usize) {
        // A view that is in a sheet goes back to its parent when the sheet has gone.
        if let Some(child_view) = self.views.get(&child).filter(|_| self.native.sheet_of(child).is_none()) {
            // Glass mounts its children inside the material's `contentView`, not over it.
            if let Some(glass) = self.glass.get(&parent) {
                glass.insert(child_view, index as isize);
            } else if let Some(parent_view) = self.views.get(&parent) {
                parent_view.insertSubview_atIndex(child_view, index as isize);
            }
        }
        if let Some(local_frame) = self.frames.attach(parent, child) {
            self.apply_cg_frame(child, local_frame);
        }
    }

    fn detach_child(&mut self, parent: NodeId, child: NodeId) {
        if let Some(child_view) = self.views.get(&child) {
            child_view.removeFromSuperview();
        }
        self.frames.detach(parent, child);
    }

    fn set_frame(
        &mut self,
        id: NodeId,
        abs_frame: Frame,
        transition: Option<TransitionSpec>,
        animated_frames: &mut Vec<(NodeId, Frame, TransitionSpec)>,
    ) {
        self.frames_ahead.remove(&id);
        self.texts.frame_changed(id, abs_frame.width, abs_frame.height);
        let (local, child_updates) = self.frames.set_abs_frame(id, abs_frame);
        if let Some(spec) = transition {
            animated_frames.push((id, local, spec));
        } else {
            self.apply_cg_frame(id, local);
        }
        for (child_id, child_local) in child_updates {
            if !self.frames_ahead.contains(&child_id) {
                self.apply_cg_frame(child_id, child_local);
            }
        }
        self.detect_flip(id, local);
    }

    /// FLIP (First-Last-Invert-Play) for a node opted into `.layout_transition(..)`: with the new
    /// real frame already applied, invert via a `CGAffineTransform` so the view still appears at its
    /// previous rect, queue the play-back for the engine to spring back to identity, and record the
    /// new rect.
    fn detect_flip(&mut self, id: NodeId, local: Frame) {
        let Some((old, spring)) = self.flips.moved(id, local) else {
            return;
        };
        // The view may still be playing the last transition: invert from where it shows.
        let old = (old.x, old.y, old.width, old.height);
        let shown = self.views.get(&id).map_or(old, |view| {
            let t = view.transform();
            scion_core::shown_rect(old, &scion_core::MotionTransform {
                translate_x: t.tx as f32,
                translate_y: t.ty as f32,
                scale_x: t.a.hypot(t.b) as f32,
                scale_y: t.c.hypot(t.d) as f32,
                ..scion_core::MotionTransform::default()
            })
        });
        let inv = scion_core::flip_delta_centered(shown, (local.x, local.y, local.width, local.height));
        if let Some(view) = self.views.get(&id) {
            view.setTransform(CGAffineTransform {
                a: inv.scale_x as CGFloat,
                b: 0.0,
                c: 0.0,
                d: inv.scale_y as CGFloat,
                tx: inv.translate_x as CGFloat,
                ty: inv.translate_y as CGFloat,
            });
        }
        self.pending_flips.push((id, inv, spring));
    }

    fn apply_cg_frame(&self, id: NodeId, frame: Frame) {
        // In a sheet the content is at the top left whatever the page does, and the router's fills it.
        let frame = match self.native.sheet_of(id) {
            Some(Sheet::Router) => return,
            Some(Sheet::Request(_)) => Frame { x: 0.0, y: 0.0, ..frame },
            None => frame,
        };
        if let Some(view) = self.views.get(&id) {
            // A node that moved with its parent keeps its local frame: nothing to set.
            if self.applied_frames.borrow_mut().insert(id, frame) != Some(frame) {
                let rect = CGRect::new(
                    CGPoint::new(frame.x as CGFloat, frame.y as CGFloat),
                    CGSize::new(frame.width as CGFloat, frame.height as CGFloat),
                );
                place(view, rect);
                self.layout_placeholder(id);
                if let Some(spinner) = view.downcast_ref::<UIActivityIndicatorView>() {
                    control::fit_spinner(spinner, rect.size.width.min(rect.size.height));
                }
                if let Some(image_view) = view.downcast_ref::<UIImageView>() {
                    crate::images::frame_changed(
                        image_view,
                        scion_core::node_id_to_u64(id),
                        frame.width as CGFloat,
                        frame.height as CGFloat,
                    );
                }
            }
            self.fit_corners(id, None);
        }
    }

    fn animate_frame(&self, id: NodeId, frame: Frame, spec: TransitionSpec) {
        let Some(view) = self.views.get(&id).cloned() else {
            return;
        };
        let rect = CGRect::new(
            CGPoint::new(frame.x as CGFloat, frame.y as CGFloat),
            CGSize::new(frame.width as CGFloat, frame.height as CGFloat),
        );
        self.applied_frames.borrow_mut().insert(id, frame);
        let duration = (spec.duration_ms as f64 / 1000.0).max(0.01);
        let glass = self.glass.get(&id).cloned();
        let anim_block = StackBlock::new(move || {
            place(&view, rect);
            if let Some(glass) = &glass {
                glass.fit(frame.width, frame.height);
            }
        });
        let animator = if let Some(damping) = spec.spring_damping {
            UIViewPropertyAnimator::initWithDuration_dampingRatio_animations(
                self.mtm.alloc(),
                duration,
                damping.clamp(0.1, 1.0) as CGFloat,
                Some(&anim_block),
            )
        } else {
            UIViewPropertyAnimator::initWithDuration_curve_animations(
                self.mtm.alloc(),
                duration,
                UIViewAnimationCurve::EaseInOut,
                Some(&anim_block),
            )
        };
        animator.startAnimation();
        self.fit_corners(id, Some(duration));
    }

    fn animate_visibility(&self, id: NodeId, hidden: bool, opacity: f32, spec: TransitionSpec) {
        if self.native.sheet_of(id).is_some() {
            return;
        }
        let Some(view) = self.views.get(&id).cloned() else {
            return;
        };
        if !hidden {
            view.setHidden(false);
        }
        let target_alpha = if hidden { 0.0 } else { opacity };
        let glass = self.glass.get(&id).cloned();
        let duration = (spec.duration_ms as f64 / 1000.0).max(0.01);
        let (anim_view, anim_glass) = (view.clone(), glass.clone());
        let anim_block = StackBlock::new(move || {
            glass::set_opacity(&anim_view, anim_glass.as_deref(), target_alpha);
        });
        let animator = if let Some(damping) = spec.spring_damping {
            UIViewPropertyAnimator::initWithDuration_dampingRatio_animations(
                self.mtm.alloc(),
                duration,
                damping.clamp(0.1, 1.0) as CGFloat,
                Some(&anim_block),
            )
        } else {
            UIViewPropertyAnimator::initWithDuration_curve_animations(
                self.mtm.alloc(),
                duration,
                UIViewAnimationCurve::EaseInOut,
                Some(&anim_block),
            )
        };
        if hidden {
            let done_view = view.clone();
            let completion = block2::RcBlock::new(move |pos: UIViewAnimatingPosition| {
                // Only hide if the fade reached its end and no later show raised alpha back up.
                let shown = glass.as_ref().map_or_else(|| done_view.alpha(), |glass| glass.opacity().into());
                if pos == UIViewAnimatingPosition::End && shown < 0.01 {
                    done_view.setHidden(true);
                }
            });
            animator.addCompletion(&completion);
        }
        animator.startAnimation();
    }

    /// Has a paged scroller stop at its cards, where those are not as wide as it is.
    fn fit_pages(&mut self, id: NodeId, runtime: &Runtime) {
        if runtime.get_node(id).and_then(|node| node.tag.as_deref()) != Some(TAG_PAGED) {
            return;
        }
        let stops = crate::paging::stops(runtime, id);
        let whole = stops.is_empty();
        if let Some(scroll) = self.views.get(&id).and_then(|view| view.downcast_ref::<UIScrollView>()) {
            scroll.setPagingEnabled(whole);
            // SAFETY: immutable constants of UIKit's.
            scroll.setDecelerationRate(unsafe {
                if whole { UIScrollViewDecelerationRateNormal } else { UIScrollViewDecelerationRateFast }
            });
        }
        if let Some(delegate) = self.scroll_delegate(id) {
            delegate.ivars().stops.replace(stops);
        }
    }

    fn set_content_size(&mut self, id: NodeId, width: f32, height: f32, runtime: &Runtime) {
        self.fit_pages(id, runtime);
        let Some(view) = self.views.get(&id) else {
            return;
        };
        if let Some(scroll) = view.downcast_ref::<UIScrollView>() {
            // A vertical scroller's content can never be wider than its bounds, so stray child
            // overflow cannot turn it into a sideways-panning page.
            // Strict 1D axis lock: a scroller's content never exceeds its bounds on the locked
            // axis, so stray child overflow can't turn a list into a 2D-panning page.
            let axis = runtime
                .get_node(id)
                .map(|n| n.layout.scroll_axis)
                .unwrap_or(ScrollAxis::Both);
            let bounds = scroll.bounds().size;
            let (bw, bh) = (bounds.width as f32, bounds.height as f32);
            let (w, h) = match axis {
                ScrollAxis::Vertical if bw > 0.0 => (width.min(bw), height),
                ScrollAxis::Horizontal if bh > 0.0 => (width, height.min(bh)),
                _ => (width, height),
            };
            scroll.setDirectionalLockEnabled(true);
            let size = CGSize::new(w as CGFloat, h as CGFloat);
            let offset = scroll.contentOffset();
            let previous_width = scroll.contentSize().width.max(scroll.bounds().size.width);
            scroll.setContentSize(size);
            // Right-to-left content starts at its right edge, so keep the distance from there.
            if runtime.viewport().direction.is_rtl() && self.scroll_axes.contains_key(&id) {
                scroll.setContentOffset(CGPoint::new(
                    (offset.x + size.width - previous_width).max(0.0),
                    offset.y,
                ));
            }
        }
    }

    fn set_scroll_axis(&mut self, id: NodeId, axis: ScrollAxis) {
        if let Some(scroll) = self
            .views
            .get(&id)
            .and_then(|view| view.downcast_ref::<UIScrollView>())
        {
            scroll.setAlwaysBounceVertical(axis != ScrollAxis::Horizontal);
            scroll.setAlwaysBounceHorizontal(axis != ScrollAxis::Vertical);
        }
        self.scroll_axes.insert(id, axis);
    }

    fn load_web_view(&self, id: NodeId, config: &WebViewConfig) {
        if let (Some(view), Some(delegate)) = (self.views.get(&id), self.web_views.get(&id)) {
            delegate.load(view, config);
        }
    }

    fn set_text(&mut self, id: NodeId, text: &str) {
        let Some(view) = self.views.get(&id).cloned() else {
            return;
        };
        if self.kinds.get(&id) == Some(&WidgetKind::Text) && scion_layout::rich::is_encoded(text) {
            self.rich_texts.insert(id, text.to_string());
            self.texts.set_rich(id, true, self.mtm);
            self.texts.set_rich_plain(id, scion_layout::rich::plain(text));
            self.apply_rich(id);
            if self.text_alerts.contains(&id) {
                announce(&NSString::from_str(&scion_layout::rich::plain(text)));
            }
            return;
        }
        self.rich_texts.remove(&id);
        let ns_text = NSString::from_str(text);
        match self.kinds.get(&id).copied() {
            Some(WidgetKind::Text) => {
                self.texts.set_rich(id, false, self.mtm);
                self.texts.set_text(id, text);
                if self.text_alerts.contains(&id) {
                    announce(&ns_text);
                }
            }
            Some(WidgetKind::Button) => {
                // The title view's text is also what VoiceOver reads (`ScionButton`).
                self.texts.set_text(id, text);
            }
            Some(WidgetKind::TextInput) => {
                if self.set_text_view_text(id, text) {
                    return;
                }
                if let Some(field) = view.downcast_ref::<UITextField>() {
                    let current = field.text().map(|s| s.to_string()).unwrap_or_default();
                    if current != text {
                        field.setText(Some(&ns_text));
                    }
                }
            }
            Some(WidgetKind::RichTextInput) => {
                if let Some(text_view) = view.downcast_ref::<UITextView>()
                    && text_view.text().to_string() != text
                {
                    text_view.setText(Some(&ns_text));
                }
            }
            _ => {}
        }
    }

    fn set_image(
        &self,
        id: NodeId,
        source: &ImageSource,
        content_mode: ContentMode,
        point_size: f32,
        weight: u16,
    ) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        let Some(img_view) = view.downcast_ref::<UIImageView>() else {
            return;
        };
        let ui_mode = match content_mode {
            ContentMode::Cover => UIViewContentMode::ScaleAspectFill,
            ContentMode::Contain => UIViewContentMode::ScaleAspectFit,
            ContentMode::Fill => UIViewContentMode::ScaleToFill,
        };
        img_view.setContentMode(ui_mode);

        // Remote and in-memory encoded images go through the off-main decode / downsample /
        // cache pipeline, sized to this node's frame.
        if crate::images::want(img_view, scion_core::node_id_to_u64(id), source, content_mode) {
            return;
        }

        let image = match source {
            ImageSource::Bytes(bytes) => {
                let data = NSData::with_bytes(bytes);
                UIImage::imageWithData(&data)
            }
            // `sf:<symbol>` assets resolve to SF Symbols rendered as templates (tinted by the
            // node's text color) with the node's font size / weight as the symbol configuration.
            ImageSource::Asset(name) if name.starts_with("sf:") => {
                let symbol = NSString::from_str(&name[3..]);
                let sym_weight = match weight {
                    0..=399 => objc2_ui_kit::UIImageSymbolWeight::Regular,
                    400..=549 => objc2_ui_kit::UIImageSymbolWeight::Medium,
                    550..=699 => objc2_ui_kit::UIImageSymbolWeight::Semibold,
                    _ => objc2_ui_kit::UIImageSymbolWeight::Bold,
                };
                let config =
                    objc2_ui_kit::UIImageSymbolConfiguration::configurationWithPointSize_weight(
                        point_size.max(1.0) as CGFloat,
                        sym_weight,
                    );
                UIImage::systemImageNamed_withConfiguration(&symbol, Some(&config)).map(|img| {
                    img.imageWithRenderingMode(objc2_ui_kit::UIImageRenderingMode::AlwaysTemplate)
                })
            }
            ImageSource::Asset(name) => {
                let ns_name = NSString::from_str(name);
                UIImage::imageNamed(&ns_name)
            }
            ImageSource::Url(_) => None,
        };
        img_view.setImage(image.as_deref());
        crate::images::refresh_placeholder(img_view, scion_core::node_id_to_u64(id));
    }

    fn set_accessibility(
        &mut self,
        id: NodeId,
        label: Option<&str>,
        role: A11yRole,
        hint: Option<&str>,
        disabled: bool,
    ) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        if let Some(text) = label {
            let ns_label = NSString::from_str(text);
            view.setAccessibilityLabel(Some(&ns_label), self.mtm);
            if role == A11yRole::Alert {
                announce(&ns_label);
            }
        } else {
            view.setAccessibilityLabel(None, self.mtm);
            if role == A11yRole::Alert {
                let text = self
                    .texts
                    .text(id)
                    .filter(|text| !text.is_empty())
                    .map(|text| NSString::from_str(&text));
                if let Some(text) = text.filter(|_| !self.text_alerts.contains(&id)) {
                    announce(&text);
                }
                self.text_alerts.insert(id);
            }
        }
        if label.is_some() || role != A11yRole::Alert {
            self.text_alerts.remove(&id);
        }
        view.setAccessibilityHint(hint.map(NSString::from_str).as_deref(), self.mtm);
        self.set_a11y_role(id, role, disabled, label.is_some());
    }

    /// Renders `id`'s encoded spans over its last text style as an attributed string.
    fn apply_rich(&self, id: NodeId) {
        let (Some(view), Some(encoded)) = (self.views.get(&id), self.rich_texts.get(&id)) else {
            return;
        };
        let _ = view;
        let Some(label) = self.texts.rich_label(id) else {
            return;
        };
        let base = self.text_styles.get(&id).copied().unwrap_or(crate::rich::BaseStyle {
            size: 17.0,
            weight: 400,
            color: 0x0000_00FF,
            traits: scion_layout::TextTraits::default(),
            rtl: false,
        });
        let spans = scion_layout::rich::decode(encoded);
        crate::rich::show(&label, &spans, base);
    }

    fn set_text_style(
        &mut self,
        id: NodeId,
        font_size: f32,
        weight: u16,
        color_rgba: u32,
        font_family: Option<&str>,
        runtime: &Runtime,
    ) {
        if matches!(self.kinds.get(&id), Some(WidgetKind::TextInput | WidgetKind::RichTextInput)) {
            self.set_entry(id, font_family);
        }
        let Some(view) = self.views.get(&id) else {
            return;
        };
        // The traits and the font are resolved as the layout engine's measurer resolves them, so
        // measurement and rendering always agree.
        let traits = scion_layout::TextTraits::parse(font_family);
        let font_scale = traits.effective_font_scale(runtime.viewport().font_scale);
        let scaled_size = (font_size * font_scale).max(1.0) as CGFloat;
        let font = crate::fonts::font(&traits, scaled_size, weight);
        let rtl = runtime.viewport().direction.is_rtl();
        let setting = crate::text_layout::Setting::new(&traits, scaled_size, rtl);
        let color = uicolor_from_rgba(color_rgba);
        match self.kinds.get(&id).copied() {
            Some(WidgetKind::Text) => {
                // Records the style; the text renders off the main thread (`async_text`).
                self.texts.set_style(id, &font, color_rgba, setting);
                self.text_styles.insert(
                    id,
                    crate::rich::BaseStyle {
                        size: scaled_size,
                        weight,
                        color: color_rgba,
                        traits,
                        rtl,
                    },
                );
                if self.rich_texts.contains_key(&id) {
                    self.apply_rich(id);
                }
            }
            Some(WidgetKind::Button) => {
                // Records the style; the title renders off the main thread (`ScionButton`).
                self.texts.set_style(id, &font, color_rgba, setting);
            }
            Some(WidgetKind::Image) => {
                // Template images (SF Symbol icons) take the text color as their tint.
                if let Some(img_view) = view.downcast_ref::<UIImageView>() {
                    // SAFETY: `color` is a valid retained `UIColor`; main thread.
                    unsafe {
                        img_view.setTintColor(Some(&color));
                    }
                }
            }
            Some(WidgetKind::TextInput) => {
                if self.style_text_view(id, &font, &color, setting.align) {
                    return;
                }
                if let Some(field) = view.downcast_ref::<UITextField>() {
                    field.setFont(Some(&font));
                    field.setTextColor(Some(&color));
                    field.setTextAlignment(setting.align);
                    let hint = self.hints.entry(id).or_default();
                    hint.ink = color_rgba;
                    hint.paint(field);
                    // Password masking rides the reactive traits channel, so a "show password"
                    // toggle flips it live without any new mutation op. Track state in Rust
                    // because `UITextField` forwards `isSecureTextEntry` dynamically.
                    let prev = self.last_secure.get(&id).copied().unwrap_or(false);
                    if prev != traits.secure {
                        self.last_secure.insert(id, traits.secure);
                        // The setter is forwarded too, so set it through key-value coding (which
                        // dispatches dynamically) rather than a verified direct message send.
                        let flag = NSNumber::numberWithBool(traits.secure);
                        // SAFETY: `secureTextEntry` is a KVC-compliant BOOL property of
                        // UITextField; `flag` is a valid NSNumber; main thread.
                        unsafe {
                            field.setValue_forKey(
                                Some(&flag),
                                &NSString::from_str("secureTextEntry"),
                            );
                        }
                    }
                }
            }
            Some(WidgetKind::ProgressBar) => {
                // As with a spinner, the text colour is the accent, and a bar without one has the system's.
                if let Some(bar) = view.downcast_ref::<progress::ScionProgressView>()
                    && color_rgba != ResolvedTextStyle::default().color_rgba
                {
                    bar.set_colors(Some(&color), None);
                }
            }
            Some(WidgetKind::RichTextInput) => {
                if let Some(text_view) = view.downcast_ref::<UITextView>() {
                    text_view.setFont(Some(&font));
                    text_view.setTextColor(Some(&color));
                    text_view.setTextAlignment(setting.align);
                }
            }
            _ => {}
        }
    }

    fn set_background(
        &mut self,
        id: NodeId,
        color_rgba: u32,
        corner_radius: f32,
        border_width: f32,
        border_rgba: u32,
    ) {
        let wanted = corner_radius.max(0.0);
        self.corner_radii.insert(id, wanted);
        // The material is tinted, never painted over.
        if let Some(glass) = self.glass.get(&id) {
            glass.set_fill(color_rgba);
            glass.set_radius(wanted);
            glass.set_border(border_width, border_rgba);
            self.fit_corners(id, None);
            return;
        }
        let Some(view) = self.views.get(&id) else {
            return;
        };
        let key = (color_rgba, wanted.to_bits(), border_width.to_bits(), border_rgba);
        let previous = self.applied_backgrounds.insert(id, key);
        if previous == Some(key) {
            return;
        }
        let bg_color = uicolor_from_rgba(color_rgba);
        if let Some(bar) = view.downcast_ref::<progress::ScionProgressView>() {
            // What is left of it, in the shape of the whole.
            bar.set_colors(None, Some(&bg_color));
            bar.setClipsToBounds(true);
        } else {
            // Sets the layer's background too.
            view.setBackgroundColor(Some(&bg_color));
        }
        if let Some(image) = view.downcast_ref::<UIImageView>() {
            crate::images::background_changed(image, scion_core::node_id_to_u64(id), &bg_color);
        }

        let layer = view.layer();
        let bounds = view.bounds().size;
        let radius = clamp_corner_radius(wanted, bounds.width as f32, bounds.height as f32);
        // The next frame re-applies the corner only if it differs from this.
        self.applied_corners.borrow_mut().remove(&id);
        // SAFETY: `border_color` is alive for the duration of the `CGColor()` borrow.
        unsafe {
            set_continuous_corner(&layer, radius);
            // Hairlines: 0.5pt renders crisp on 2x/3x displays.
            layer.setBorderWidth(border_width.max(0.0) as CGFloat);
            if border_width > 0.0 {
                let border_color = uicolor_from_rgba(border_rgba);
                layer.setBorderColor(Some(&border_color.CGColor()));
            } else {
                layer.setBorderColor(None);
            }
        }
        self.restyle_shadow(id);
        self.fit_corners(id, None);
    }

    fn set_visibility(&self, id: NodeId, hidden: bool, opacity: f32) {
        // It must not vanish before the sheet it is in has closed; it hears of this afterwards.
        if self.native.sheet_of(id).is_some() {
            return;
        }
        let Some(view) = self.views.get(&id) else {
            return;
        };
        view.setHidden(hidden);
        glass::set_opacity(view, self.glass.get(&id).map(|glass| &**glass), opacity);
    }

    fn bind_event(
        &mut self,
        id: NodeId,
        event: EventKind,
        handler_id: HandlerId,
        haptic: Option<HapticStyle>,
    ) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        if event == EventKind::Scroll {
            let live = self.live_scrolls.contains(&id);
            if let Some(delegate) = self.scroll_delegate(id) {
                delegate.set_handler(handler_id);
                delegate.set_live(live);
            }
            return;
        }
        if event == EventKind::Navigation {
            if let Some(delegate) = self.web_views.get(&id) {
                delegate.set_handler(handler_id);
            } else if self.texts.contains(id) {
                // Rich text links (`scion_layout::rich`): tapped spans navigate, on the hosted label.
                let label = match self.texts.rich_label(id) {
                    Some(label) => label,
                    None => match self.texts.set_rich(id, true, self.mtm) {
                        Some(label) => label,
                        None => return,
                    },
                };
                let target = crate::rich::ScionLinkTarget::attach(&label, handler_id, self.mtm);
                self.link_targets.insert(id, target);
            }
            return;
        }
        if event == EventKind::LongPress {
            self.bind_long_press(id, handler_id);
            return;
        }
        if event == EventKind::ValueChanged {
            match self.controls.get(&id) {
                Some(target) => target.bind(handler_id, haptic),
                None => log_unsupported_once("`ValueChanged` on anything but a slider or a switch"),
            }
            return;
        }
        if self.bind_text_view(id, event, handler_id) {
            return;
        }
        if event == EventKind::Swipe {
            // Delivered by predictive back (and future native swipe recognizers).
            self.swipe_handlers.insert(id, handler_id);
            if let Some(controller) = self.back_controllers.get(&id) {
                controller.set_handler(handler_id);
            }
            if let Some(controller) = self.dismiss_controllers.get(&id) {
                controller.set_handler(handler_id);
            }
            return;
        }
        if event == EventKind::Refresh {
            self.bind_refresh(id, handler_id);
            return;
        }
        if let Some(text_view) = view.downcast_ref::<UITextView>() {
            if matches!(event, EventKind::TextChanged | EventKind::FocusChanged) {
                let mtm = self.mtm;
                let delegate = self.text_views.entry(id).or_insert_with(|| {
                    let delegate = ScionTextViewDelegate::new(mtm);
                    // SAFETY: UIKit holds delegates weakly; `self.text_views` keeps this one alive
                    // as long as the view.
                    unsafe {
                        text_view.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
                    }
                    delegate
                });
                delegate.set_handler(event, handler_id);
            } else {
                // Return inserts a line break here, so `Submit` in particular never fires.
                log_unsupported_once(&format!("`{event:?}` on a multi-line text input"));
            }
            return;
        }
        if matches!(event, EventKind::Submit | EventKind::FocusChanged)
            && let Some(field) = view.downcast_ref::<UITextField>()
        {
            if let Some(target) = self.field_targets.get(&(id, event)) {
                target.ivars().handler_id.set(handler_id);
                return;
            }
            let target = ScionActionTarget::new(handler_id, None, self.mtm);
            // SAFETY: `target` implements these selectors and stays in `self.field_targets` until
            // `unbind_control` takes it off the field.
            unsafe {
                if event == EventKind::Submit {
                    field.addTarget_action_forControlEvents(
                        Some(target.as_ref()),
                        sel!(handleSubmit:),
                        UIControlEvents::EditingDidEndOnExit,
                    );
                } else {
                    field.addTarget_action_forControlEvents(
                        Some(target.as_ref()),
                        sel!(handleFocusGained:),
                        UIControlEvents::EditingDidBegin,
                    );
                    field.addTarget_action_forControlEvents(
                        Some(target.as_ref()),
                        sel!(handleFocusLost:),
                        UIControlEvents::EditingDidEnd,
                    );
                }
            }
            self.field_targets.insert((id, event), target);
            return;
        }
        if let Some(target) = self.targets.get(&(id, event)) {
            // The action is already on the view; a second one would deliver the event twice.
            target.ivars().handler_id.set(handler_id);
            target.ivars().haptic.set(haptic);
            return;
        }
        let Some(control) = view.downcast_ref::<UIControl>() else {
            // Plain views (cards, chips built from stacks, icon hit areas) get a tap gesture so
            // `.on_tap` works on any node — parity with RN `Touchable*` / Flutter
            // `GestureDetector`. It does not cancel touches, so scroll views keep panning.
            if event == EventKind::Tap {
                let target = ScionActionTarget::new(handler_id, haptic, self.mtm);
                // SAFETY: `target` is retained in `self.targets` for the view's lifetime and
                // implements `handleTap:`; all calls are on the main thread.
                let recognizer = unsafe {
                    objc2_ui_kit::UITapGestureRecognizer::initWithTarget_action(
                        self.mtm.alloc(),
                        Some(target.as_ref()),
                        Some(sel!(handleTap:)),
                    )
                };
                recognizer.setCancelsTouchesInView(false);
                if self.overlays.contains(&id) {
                    recognizer.setDelegate(Some(ProtocolObject::from_ref(&*self.backdrop)));
                    if let Some(overlay_view) = view.downcast_ref::<backdrop::ScionOverlayView>() {
                        overlay_view.set_escape_handler(handler_id);
                    }
                }
                view.setUserInteractionEnabled(true);
                view.addGestureRecognizer(&recognizer);
                // A trackpad finds a card as it finds a button. One for each card is wasted on a phone.
                if UIDevice::currentDevice(self.mtm).userInterfaceIdiom() == UIUserInterfaceIdiom::Pad
                    && !self.overlays.contains(&id)
                {
                    let pointer = UIPointerInteraction::initWithDelegate(self.mtm.alloc(), None);
                    view.addInteraction(ProtocolObject::from_ref(&*pointer));
                }
                self.targets.insert((id, event), target);
            } else {
                log_unsupported_once(&format!("`{event:?}` on a view"));
            }
            return;
        };

        let target = ScionActionTarget::new(handler_id, haptic, self.mtm);
        let (selector, events) = match event {
            EventKind::Tap => (sel!(handleTap:), UIControlEvents::TouchUpInside),
            EventKind::TextChanged => (sel!(handleTextChanged:), UIControlEvents::EditingChanged),
            _ => {
                log_unsupported_once(&format!("`{event:?}` on a control"));
                return;
            }
        };

        // SAFETY: `target` is retained in `self.targets` and implements `selector` on the main thread.
        unsafe {
            control.addTarget_action_forControlEvents(Some(target.as_ref()), selector, events);
            if event == EventKind::Tap {
                // Tactile press state on real controls: down on touch, restore on any release.
                control.addTarget_action_forControlEvents(
                    Some(target.as_ref()),
                    sel!(handleTouchDown:),
                    UIControlEvents::TouchDown,
                );
                control.addTarget_action_forControlEvents(
                    Some(target.as_ref()),
                    sel!(handleTouchUp:),
                    UIControlEvents::TouchUpInside
                        | UIControlEvents::TouchUpOutside
                        | UIControlEvents::TouchCancel,
                );
            }
        }
        self.targets.insert((id, event), target);
    }

    /// Delivers `LongPress` from `id`'s view, of any kind. Once the press is recognized UIKit
    /// cancels the touch in the view and fails its other recognizers, so lifting the finger is not
    /// also a tap. Moving first fails the press, and a pan on the same node takes the touch.
    fn bind_long_press(&mut self, id: NodeId, handler_id: HandlerId) {
        if let Some((target, _)) = self.long_presses.get(&id) {
            target.ivars().handler_id.set(handler_id);
            return;
        }
        let Some(view) = self.views.get(&id) else {
            return;
        };
        let target = ScionActionTarget::new(handler_id, None, self.mtm);
        // SAFETY: `target` implements `handleLongPress:` and stays in `self.long_presses` until
        // `detach_long_press` takes the recognizer off the view.
        let press = unsafe {
            UILongPressGestureRecognizer::initWithTarget_action(
                self.mtm.alloc(),
                Some(target.as_ref()),
                Some(sel!(handleLongPress:)),
            )
        };
        view.setUserInteractionEnabled(true);
        view.addGestureRecognizer(&press);
        self.long_presses.insert(id, (target, press));
    }

    /// GPU compositor fast path: applies a 2D affine transform (`CGAffineTransform`) + opacity to a
    /// view's layer with no layout pass. Composition order: scale, then rotate, then translate.
    #[allow(clippy::too_many_arguments)] // mirrors the `SetTransform` op fields 1:1
    fn set_transform(
        &self,
        id: NodeId,
        translate_x: f32,
        translate_y: f32,
        scale_x: f32,
        scale_y: f32,
        rotation_rad: f32,
        opacity: f32,
    ) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        let (sin, cos) = (rotation_rad as CGFloat).sin_cos();
        let (sx, sy) = (scale_x as CGFloat, scale_y as CGFloat);
        // a, b, c, d encode scale*rotation; tx, ty the translation.
        let transform = CGAffineTransform {
            a: sx * cos,
            b: sx * sin,
            c: -sy * sin,
            d: sy * cos,
            tx: translate_x as CGFloat,
            ty: translate_y as CGFloat,
        };
        view.setTransform(transform);
        match self.glass.get(&id) {
            Some(glass) => glass.fade_whole(opacity.clamp(0.0, 1.0)),
            None => view.setAlpha((opacity as CGFloat).clamp(0.0, 1.0)),
        }
    }

    /// Shows how far a progress bar is, or that nobody knows.
    fn set_progress(&self, id: NodeId, value: ProgressValue) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        if let Some(bar) = view.downcast_ref::<progress::ScionProgressView>() {
            bar.show(value);
        }
    }

    /// Moves native first-responder focus to `id`, or dismisses the keyboard when `None`.
    fn set_focus(&self, id: Option<NodeId>) {
        match id.and_then(|n| self.views.get(&n)) {
            Some(view) => {
                view.becomeFirstResponder();
            }
            None => {
                // Tap-outside / explicit blur: end editing on the whole view tree.
                self.root_container.endEditing(true);
            }
        }
    }

    /// Sets the native return-key action on a `UITextField`.
    fn set_return_key_type(&self, id: NodeId, kind: ReturnKeyType) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        if let Some(field) = view.downcast_ref::<UITextField>() {
            let ui_kind = match kind {
                ReturnKeyType::Done => UIReturnKeyType::Done,
                ReturnKeyType::Next => UIReturnKeyType::Next,
                ReturnKeyType::Search => UIReturnKeyType::Search,
                ReturnKeyType::Send => UIReturnKeyType::Send,
            };
            entry::set_trait(field, sel!(setReturnKeyType:), ui_kind.0);
        }
    }

    /// Toggles a `UIScrollView`'s pull-to-refresh spinner, lazily attaching a `UIRefreshControl`.
    fn set_refreshing(&self, id: NodeId, refreshing: bool) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        if let Some(scroll) = view.downcast_ref::<UIScrollView>() {
            let control = match scroll.refreshControl() {
                Some(existing) => existing,
                None => {
                    let created = UIRefreshControl::init(self.mtm.alloc());
                    scroll.setRefreshControl(Some(&created));
                    created
                }
            };
            if refreshing {
                control.beginRefreshing();
            } else {
                control.endRefreshing();
            }
        }
    }
}

/// Whether `tag` asks for one of the system's bars.
fn is_bar_tag(tag: &str) -> bool {
    matches!(crate::navigation::Request::of(tag, WidgetKind::View), Some(Ok(crate::navigation::Request::Bar(_))))
}

/// Drops what the views of an earlier runtime left on this thread. It is all kept by node, and the
/// runtime that is about to be mounted numbers its nodes from the start: an embedded screen that is opened
/// again would take the pictures of its first opening for its own, and hear the last touches on it.
fn forget_previous_mount() {
    crate::images::forget_all();
    async_text::forget_all();
    drop(motion::drain_pan_samples());
    drop(motion::drain_zoom_inputs());
    drop(motion::drain_scroll_samples());
    drop(scion_layout::motion::drain());
    drop(scion_core::drain_requests());
}

/// Takes every action of `target` off the control `view`, before the target is released.
fn unbind_control(view: &UIView, target: &AnyObject) {
    if let Some(control) = view.downcast_ref::<UIControl>() {
        // SAFETY: `target` is a live object; no action removes all of its actions.
        unsafe {
            control.removeTarget_action_forControlEvents(Some(target), None, UIControlEvents::AllEvents);
        }
    }
}

/// Has VoiceOver speak `text` now.
fn announce(text: &NSString) {
    // SAFETY: the argument of an announcement is an `NSString`.
    unsafe {
        UIAccessibilityPostNotification(
            UIAccessibilityAnnouncementNotification,
            Some(any_ref(text)),
        );
    }
}

/// Moves VoiceOver focus into a newly shown modal view, or resets it after dismissal.
fn screen_changed(target: Option<&UIView>) {
    // SAFETY: `UIAccessibilityScreenChangedNotification` accepts an optional target view.
    unsafe {
        UIAccessibilityPostNotification(
            UIAccessibilityScreenChangedNotification,
            target.map(any_ref),
        );
    }
}

/// The appearance an app that is `dark` has, whatever the system's is.
fn user_interface_style(dark: bool) -> UIUserInterfaceStyle {
    if dark { UIUserInterfaceStyle::Dark } else { UIUserInterfaceStyle::Light }
}

/// Converts a packed `0xRRGGBBAA` integer into a retained `UIColor`.
pub(crate) fn uicolor_from_rgba(rgba: u32) -> Retained<UIColor> {
    let c = rgba_u32_to_components(rgba);
    UIColor::colorWithRed_green_blue_alpha(
        c.r as CGFloat,
        c.g as CGFloat,
        c.b as CGFloat,
        c.a as CGFloat,
    )
}
