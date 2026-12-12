//! Native `UIView` registry, `ScionActionTarget` UIControl trampoline, `ScionMetalView`,
//! 120fps `UIViewPropertyAnimator` transitions, accessibility traits, `LazyList` view pooling,
//! native `UINavigationController`/`UISheetPresentationController` navigation, and `MutationOp`
//! execution on the UIKit main thread.

use std::cell::{Cell, RefCell};

mod async_text;
mod backdrop;
mod button;
mod feedback;
mod hero;
pub(crate) mod motion;
pub(crate) mod shader;
mod velocity;
mod textview;
use std::collections::{HashMap, HashSet};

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
    UIAccessibilityPostNotification, UIAccessibilityTraitButton, UIAccessibilityTraitHeader,
    UIAccessibilityTraitImage, UIAccessibilityTraitLink, UIAccessibilityTraitNotEnabled,
    UIAccessibilityIdentification, UIAccessibilityTraitStaticText, UIBlurEffect, UIBlurEffectStyle,
    UIColor, UIControl, UIControlEvents, UICornerConfiguration, UICornerRadius,
    UIEdgeInsets, UIFont, UIGlassEffect, UIGlassEffectStyle, UIImage, UIImageView,
    UIImpactFeedbackGenerator, UIImpactFeedbackStyle, UILabel, UIModalPresentationStyle,
    UINavigationController, UINotificationFeedbackGenerator, UINotificationFeedbackType,
    UIProgressView, UIProgressViewStyle, UIRefreshControl, UIReturnKeyType, UIScrollView,
    UIScrollViewDelegate, UISelectionFeedbackGenerator, UISemanticContentAttribute,
    UISheetPresentationControllerDetent, UITextBorderStyle, UITextField, UITextFieldViewMode,
    UITextView, UIView, UIViewAnimating, UIViewAnimationCurve,
    UIViewAutoresizing, UIViewContentMode, UIViewController, UIViewPropertyAnimator,
    UIVisualEffectView,
};
use scion_core::{
    A11yRole, ContentMode, EventKind, EventPayload, FontWeight, Frame, HandlerId, HapticStyle,
    ImageSource, MutationOp, NodeId, ProgressValue, ReturnKeyType, Runtime, ScrollAxis,
    TransitionSpec, WebViewConfig, WidgetKind,
};

use crate::app::enqueue_event_and_flush;
use crate::common::{FrameResolver, css_weight_to_uikit_weight, rgba_u32_to_components};
use crate::embed::{
    ScionTextViewDelegate, ScionWebViewDelegate, mount_platform_view, new_web_view,
};
use crate::fonts::FontRegistry;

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
    }
);

impl ScionShimmerView {
    /// Allocates a new shimmer view and starts its looping highlight sweep.
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `initWithFrame:` is `UIView`'s designated initializer; this subclass has `()` ivars.
        let this: Retained<Self> =
            unsafe { msg_send![mtm.alloc::<Self>(), initWithFrame: CGRect::ZERO] };
        this.start_shimmer();
        this
    }

    /// Configures a horizontal 3-stop (base → highlight → base) gradient and attaches a repeating
    /// `locations` animation producing the classic left-to-right shimmer sweep.
    fn start_shimmer(&self) {
        let layer = self.layer();
        let Some(gradient) = layer.downcast_ref::<CAGradientLayer>() else {
            return;
        };

        // Neutral skeleton grays: base ~0.85 white, highlight ~0.95 white.
        let base = UIColor::colorWithWhite_alpha(0.85, 1.0);
        let highlight = UIColor::colorWithWhite_alpha(0.95, 1.0);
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
        gradient.setStartPoint(CGPoint::new(0.0, 0.5));
        gradient.setEndPoint(CGPoint::new(1.0, 0.5));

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
}

/// Tactile press feedback: a subtle scale (0.96) + opacity (0.85) on touch-down, restored on
/// release. Applied to `UIControl`s via touch events and pulsed on gesture-tapped views.
fn animate_press(view: &UIView, down: bool, mtm: MainThreadMarker) {
    let target = view.retain();
    let block = StackBlock::new(move || {
        if down {
            target.setTransform(CGAffineTransform {
                a: 0.96,
                b: 0.0,
                c: 0.0,
                d: 0.96,
                tx: 0.0,
                ty: 0.0,
            });
            target.setAlpha(0.85);
        } else {
            target.setTransform(CGAffineTransform {
                a: 1.0,
                b: 0.0,
                c: 0.0,
                d: 1.0,
                tx: 0.0,
                ty: 0.0,
            });
            target.setAlpha(1.0);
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

/// Fires an impact haptic for a tapped node that opted in with `.haptic(style)`.
#[allow(deprecated)]
fn fire_haptic(style: HapticStyle, mtm: MainThreadMarker) {
    let ui_style = match style {
        HapticStyle::Light => UIImpactFeedbackStyle::Light,
        HapticStyle::Medium => UIImpactFeedbackStyle::Medium,
        HapticStyle::Heavy => UIImpactFeedbackStyle::Heavy,
        _ => UIImpactFeedbackStyle::Light,
    };
    let generator = UIImpactFeedbackGenerator::initWithStyle(mtm.alloc(), ui_style);
    generator.impactOccurred();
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
                animate_press(&view, true, mtm);
                animate_press(&view, false, mtm);
            }
            if let Some(style) = self.ivars().haptic.get() {
                fire_haptic(style, MainThreadMarker::from(self));
            }
            let handler_id = self.ivars().handler_id.get();
            enqueue_event_and_flush(handler_id, EventPayload::Click);
        }

        #[unsafe(method(handleTouchDown:))]
        fn handle_touch_down(&self, sender: Option<&AnyObject>) {
            if let Some(view) = sender.and_then(|s| s.downcast_ref::<UIView>()) {
                animate_press(view, true, MainThreadMarker::from(self));
            }
        }

        #[unsafe(method(handleTouchUp:))]
        fn handle_touch_up(&self, sender: Option<&AnyObject>) {
            if let Some(view) = sender.and_then(|s| s.downcast_ref::<UIView>()) {
                animate_press(view, false, MainThreadMarker::from(self));
            }
        }

        #[unsafe(method(handleRefresh:))]
        fn handle_refresh(&self, _sender: Option<&AnyObject>) {
            if let Some(style) = self.ivars().haptic.get() {
                fire_haptic(style, MainThreadMarker::from(self));
            }
            enqueue_event_and_flush(self.ivars().handler_id.get(), EventPayload::Empty);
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

    fn emit(&self, scroll_view: &UIScrollView) {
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
    applied_backgrounds: HashMap<NodeId, (u32, u32, u32, u32, bool)>,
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
    pending_ghost_exits: Vec<(scion_core::GhostId, scion_core::Preset, (f32, f32))>,
    /// FLIP springs registered by `.layout_transition(..)`, consulted on `SetFrame`.
    layout_transitions: HashMap<NodeId, scion_core::SpringConfig>,
    /// Last real (pre-transform) frame applied to a `.layout_transition(..)` node, for FLIP deltas.
    prev_frames: HashMap<NodeId, Frame>,
    /// Pending FLIP inversions to launch on the engine: `(node, inverted transform)`.
    pending_flips: Vec<(NodeId, scion_core::MotionTransform, scion_core::SpringConfig)>,
    /// `.on_pan_motion` nodes: the retained recognizer + its node-only target (kept alive here).
    pan_motion: HashMap<NodeId, (objc2::rc::Retained<crate::mounter::motion::ScionPanMotionTarget>, objc2::rc::Retained<objc2_ui_kit::UIPanGestureRecognizer>)>,
    /// `.on_pan_motion` configs consulted when draining pan samples (axes/bounds/snap/release).
    pan_configs: HashMap<NodeId, scion_core::PanMotionConfig>,
    /// `.on_scroll_motion` bindings consulted when draining scroll samples (target/axis/maps).
    scroll_bindings: HashMap<NodeId, scion_core::ScrollMotionBinding>,
    /// Nodes rendered as soft-shadow cards (rounded + bordered containers); value = radius.
    cards: HashMap<NodeId, f32>,
    root_container: Retained<UIView>,
    nav_controller: Option<Retained<UINavigationController>>,
    views: HashMap<NodeId, Retained<UIView>>,
    kinds: HashMap<NodeId, WidgetKind>,
    /// Mirror of every op applied here, for `scion dev` in-place reloads.
    #[cfg(scion_hot)]
    pub(crate) hot: scion_ota::hot::HotSwap,
    targets: HashMap<HandlerId, Retained<ScionActionTarget>>,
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
    template_pools: HashMap<u32, Vec<Retained<UIView>>>,
    list_slots: HashMap<NodeId, HashMap<usize, Retained<UIView>>>,
    /// Frosted-glass dock nodes (tagged [`TAG_GLASS`]): maps the node to the `contentView`
    /// of its backing `UIVisualEffectView`, so children mount inside the blur, not over it.
    glass_content: HashMap<NodeId, Retained<UIView>>,
    /// Per-glass-node `0.5pt` hairline top-border layer, re-sized on every frame change.
    glass_hairlines: HashMap<NodeId, Retained<CALayer>>,
    /// Glass nodes backed by the iOS 26 `UIGlassEffect` material (corners via
    /// `UICornerConfiguration` rather than layer clipping).
    liquid_glass: HashMap<NodeId, UIGlassEffectStyle>,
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
    /// Active native sheet host: the content node reparented into the presented sheet, plus
    /// the original superview and child index to restore on dismissal.
    sheet_host: Option<SheetHost>,
    web_views: HashMap<NodeId, Retained<ScionWebViewDelegate>>,
    /// Host views mounted into `PlatformView` containers, by node, for updates and unmount.
    platform_views: HashMap<NodeId, crate::embed::MountedPlatformView>,
    text_views: HashMap<NodeId, Retained<ScionTextViewDelegate>>,
    scroll_axes: HashMap<NodeId, ScrollAxis>,
    /// Alerts with no label of their own, which announce their text.
    text_alerts: HashSet<NodeId>,
    frames: FrameResolver,
    fonts: FontRegistry,
}

/// Semantic `tag` convention marking a container that should mount as a frosted-glass
/// `UIVisualEffectView` (floating dock / translucent chrome) instead of a plain `UIView`.
pub const TAG_GLASS: &str = "scion:glass";

/// Glass material named by a `scion:glass[:clear|:thin|:thick]` tag (`GlassBlur` in `scion-ui`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GlassMaterial {
    Regular,
    Clear,
    Thin,
    Thick,
}

/// Parses a glass tag; `None` for every other tag.
pub(crate) fn glass_material(tag: &str) -> Option<GlassMaterial> {
    match tag.strip_prefix(TAG_GLASS)? {
        "" => Some(GlassMaterial::Regular),
        ":clear" => Some(GlassMaterial::Clear),
        ":thin" => Some(GlassMaterial::Thin),
        ":thick" => Some(GlassMaterial::Thick),
        _ => None,
    }
}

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

/// Records where a sheet-hosted content node came from so it can be reparented back into the
/// base view tree (and re-hidden) when the native sheet is dismissed.
struct SheetHost {
    node: NodeId,
    presenter: Retained<UIViewController>,
}

/// Clamps a corner radius so pills/capsules get true semicircular ends: a radius larger than half
/// the shorter side renders as a pinched "football" on `CALayer`, so cap it at `min(w, h) / 2`.
/// A zero-sized view (not yet laid out) keeps the authored radius; it is re-clamped on first frame.
fn clamp_corner_radius(wanted: f32, width: f32, height: f32) -> f32 {
    let shorter = width.min(height);
    if shorter <= 0.0 {
        return wanted;
    }
    wanted.min(shorter / 2.0)
}

/// Applies a corner radius with Apple's continuous ("squircle") curvature, so rounded cards,
/// buttons and capsules match the system's own corner shape instead of a plain circular arc.
fn set_continuous_corner(layer: &CALayer, radius: f32) {
    layer.setCornerRadius(radius as CGFloat);
    // SAFETY: `kCACornerCurveContinuous` is an immutable QuartzCore constant (iOS 13+).
    layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
}

/// Whether the iOS 26 Liquid Glass material (`UIGlassEffect`) exists at runtime. Older systems
/// fall back to the `systemChromeMaterial` blur.
fn liquid_glass_available() -> bool {
    AnyClass::get(c"UIGlassEffect").is_some()
}

impl Drop for IosMounter {
    fn drop(&mut self) {
        // Free any ghost still mid-exit so no detached view outlives the mounter.
        self.drop_all_ghosts();
    }
}

impl IosMounter {
    /// Mounts an interpreted frame using its viewport and an isolated runtime with no native hooks.
    pub fn apply_guest_frame(&mut self, ops: &[MutationOp], viewport: scion_core::Viewport) {
        self.apply_ops(ops, &Runtime::with_viewport(viewport));
    }

    /// Creates an [`IosMounter`] targeting `root_container` (typically `ScionRootViewController.view`).
    pub fn new(root_container: Retained<UIView>, mtm: MainThreadMarker) -> Self {
        Self {
            mtm,
            root_container,
            nav_controller: None,
            views: HashMap::new(),
            kinds: HashMap::new(),
            #[cfg(scion_hot)]
            hot: scion_ota::hot::HotSwap::new(),
            targets: HashMap::new(),
            scroll_delegates: HashMap::new(),
            swipe_rows: HashMap::new(),
            entered: std::collections::HashSet::new(),
            pending_entrances: Vec::new(),
            decorations: HashMap::new(),
            text_views: HashMap::new(),
            template_pools: HashMap::new(),
            list_slots: HashMap::new(),
            corner_radii: HashMap::new(),
            applied_corners: RefCell::new(HashMap::new()),
            applied_backgrounds: HashMap::new(),
            applied_frames: RefCell::new(HashMap::new()),
            frames_ahead: HashSet::new(),
            newly_created: RefCell::new(Vec::new()),
            exit_registry: HashMap::new(),
            ghosts: HashMap::new(),
            pending_ghost_exits: Vec::new(),
            layout_transitions: HashMap::new(),
            prev_frames: HashMap::new(),
            pending_flips: Vec::new(),
            pan_motion: HashMap::new(),
            pan_configs: HashMap::new(),
            scroll_bindings: HashMap::new(),
            cards: HashMap::new(),
            glass_content: HashMap::new(),
            glass_hairlines: HashMap::new(),
            liquid_glass: HashMap::new(),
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
            swipe_handlers: HashMap::new(),
            anchors: HashMap::new(),
            last_hidden: HashMap::new(),
            last_secure: HashMap::new(),
            sheet_host: None,
            web_views: HashMap::new(),
            platform_views: HashMap::new(),
            multiline_views: HashMap::new(),
            scroll_axes: HashMap::new(),
            text_alerts: HashSet::new(),
            frames: FrameResolver::new(),
            fonts: FontRegistry::new(),
        }
    }

    /// Attaches a `UINavigationController` so `PushRoute`, `PopRoute`, `PresentSheet`, and
    /// `DismissSheet` drive genuine native iOS swipe-back navigation and bottom sheets.
    pub fn set_navigation_controller(&mut self, nav: Retained<UINavigationController>) {
        self.nav_controller = Some(nav);
    }

    /// Content offset of the scroll container mounted for `id` (`scion dev` carries it across a
    /// reload that recreates the container).
    #[cfg(scion_hot)]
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

    /// The `NodeId` whose mounted view is `view` or its nearest ancestor (tap-to-inspect).
    pub fn node_for_view(&self, view: &UIView) -> Option<NodeId> {
        let mut cursor: Option<Retained<UIView>> = Some(view.retain());
        while let Some(v) = cursor {
            let ptr: *const UIView = &*v;
            if let Some((&id, _)) = self.views.iter().find(|(_, mounted)| std::ptr::eq(&***mounted, ptr)) {
                return Some(id);
            }
            if let Some((&id, _)) = self.glass_content.iter().find(|(_, content)| std::ptr::eq(&***content, ptr)) {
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

        CATransaction::begin();
        CATransaction::setDisableActions(true);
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
            mounter.texts.flush(runtime.viewport().scale_factor);
        });
        UIView::performWithoutAnimation(&block, mtm);
        CATransaction::commit();

        let mounter = this.into_inner();
        for (id, frame, spec) in animated_frames {
            mounter.animate_frame(id, frame, spec);
        }
        for (id, hidden, opacity, spec) in animated_visibility {
            mounter.animate_visibility(id, hidden, opacity, spec);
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
        for op in ops {
            match op {
                MutationOp::CreateView { id, kind } => {
                    self.create_view(*id, *kind, runtime);
                }
                MutationOp::DestroyView { id } => {
                    self.destroy_view(*id);
                }
                MutationOp::AttachChild {
                    parent,
                    child,
                    index,
                } => {
                    self.attach_child(*parent, *child, *index);
                }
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
                    // (hidden -> visible), so switching tabs/filters always opens at (0, 0).
                    let was_hidden = self.last_hidden.insert(*id, *hidden);
                    // A `scion:scroll-reset` container re-emits visibility whenever its owner's
                    // reset key changes (root tab / filter switch): scroll it back to (0, 0) too.
                    let keyed_reset = !*hidden
                        && runtime
                            .get_node(*id)
                            .is_some_and(|n| n.tag.as_deref() == Some(TAG_SCROLL_RESET));
                    if !*hidden && was_hidden == Some(true) {
                        // Re-shown (e.g. a filter brought a tile back): replay its entrance.
                        self.reset_entrance(*id);
                        self.note_entrance(*id, runtime);
                    }
                    if keyed_reset || (!*hidden && was_hidden != Some(false)) {
                        self.reset_scroll_offsets(*id, runtime);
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
                MutationOp::BindListTemplate {
                    id,
                    template_id,
                    item_count: _,
                } => {
                    self.template_pools.entry(*template_id).or_default();
                    self.list_slots.entry(*id).or_default();
                }
                MutationOp::UpdateListItem {
                    id,
                    template_id,
                    slot_index,
                    item_index: _,
                } => {
                    let pool = self.template_pools.entry(*template_id).or_default();
                    let slots = self.list_slots.entry(*id).or_default();
                    slots.entry(*slot_index).or_insert_with(|| {
                        pool.pop().unwrap_or_else(|| {
                            UIView::initWithFrame(self.mtm.alloc(), CGRect::ZERO)
                        })
                    });
                }
                MutationOp::PushRoute {
                    route_id: _,
                    title,
                    animated,
                } => {
                    self.push_route(title.as_deref(), *animated);
                }
                MutationOp::PopRoute { animated } => {
                    self.pop_route(*animated);
                }
                MutationOp::PresentSheet {
                    sheet_id: _,
                    detents,
                    animated,
                } => {
                    self.present_sheet(detents, *animated, runtime);
                }
                MutationOp::DismissSheet { animated } => {
                    self.dismiss_sheet(*animated);
                }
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
                    self.perform_haptic(*style);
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
                }
                // Image placeholders and native gesture recognizers (long-press / swipe / pan)
                // are compile-complete on Android; the iOS recognizer-trampoline wiring is
                // tracked as a follow-up and intentionally no-ops here.
                MutationOp::DismissOverlay { .. }
                | MutationOp::SetImagePlaceholder { .. } => {}
            }
        }
    }

    fn create_view(&mut self, id: NodeId, kind: WidgetKind, runtime: &Runtime) {
        let glass = if kind == WidgetKind::View {
            runtime.get_node(id).and_then(|n| n.tag.as_deref()).and_then(glass_material)
        } else {
            None
        };
        let view: Retained<UIView> = match kind {
            WidgetKind::View if glass.is_some() => {
                self.create_glass_view(id, glass.unwrap_or(GlassMaterial::Regular))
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
                self.create_text_view(id, runtime)
            }
            WidgetKind::TextInput => {
                let field = UITextField::initWithFrame(self.mtm.alloc(), CGRect::ZERO);
                field.setBorderStyle(UITextBorderStyle::RoundedRect);
                let left_pad = UIView::initWithFrame(
                    self.mtm.alloc(),
                    CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(10.0, 1.0)),
                );
                field.setLeftView(Some(&left_pad));
                field.setLeftViewMode(UITextFieldViewMode::Always);
                if let Some(placeholder) =
                    runtime.get_node(id).and_then(|n| n.placeholder.as_deref())
                {
                    let ns_placeholder = NSString::from_str(placeholder);
                    field.setPlaceholder(Some(&ns_placeholder));
                }
                field.into_super().into_super()
            }
            WidgetKind::ScrollView | WidgetKind::LazyList => {
                let scroll = UIScrollView::initWithFrame(self.mtm.alloc(), CGRect::ZERO);
                // Carousels/chip strips never show a horizontal track; vertical lists keep theirs.
                scroll.setShowsHorizontalScrollIndicator(false);
                scroll.setScrollEnabled(true);
                scroll.setAlwaysBounceVertical(true);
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
                scroll.into_super()
            }
            WidgetKind::MetalSurface => ScionMetalView::new(self.mtm).into_super(),
            WidgetKind::Image => {
                let image_view = UIImageView::initWithFrame(self.mtm.alloc(), CGRect::ZERO);
                image_view.setContentMode(UIViewContentMode::ScaleAspectFill);
                image_view.setClipsToBounds(true);
                image_view.into_super()
            }
            WidgetKind::ProgressBar => {
                let progress = UIProgressView::initWithProgressViewStyle(
                    self.mtm.alloc(),
                    UIProgressViewStyle::Default,
                );
                progress.into_super()
            }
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
        };

        if runtime.get_node(id).and_then(|n| n.tag.as_deref()) == Some(TAG_CLIP) {
            view.setClipsToBounds(true);
        }

        // Single geometry authority: disable Auto Layout constraint translation.
        view.setTranslatesAutoresizingMaskIntoConstraints(true);
        if runtime.viewport().direction.is_rtl() {
            // Aligns text and mirrors controls. Frames are set explicitly, so they do not move.
            view.setSemanticContentAttribute(UISemanticContentAttribute::ForceRightToLeft);
        }

        if runtime.root() == Some(id) || kind == WidgetKind::Screen {
            self.root_container.addSubview(&view);
        }

        if runtime.has_native_view_hooks(id) {
            let mut handle: Retained<UIView> = view.clone();
            runtime.invoke_native_view_hooks(id, &mut handle);
        }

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
        self.layout_transitions.insert(node, spring);
    }

    /// Attaches a native pan recognizer to `node`'s view (idempotent) and stores its config. The
    /// recognizer target holds only the node id and pushes samples to the deferred queue.
    pub(crate) fn attach_pan_motion(&mut self, node: NodeId, config: scion_core::PanMotionConfig) {
        self.pan_configs.insert(node, config);
        if self.pan_motion.contains_key(&node) {
            return;
        }
        let Some(view) = self.views.get(&node).cloned() else {
            return;
        };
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
    /// on the engine: `(ghost, exit preset, view size)`.
    pub(crate) fn take_pending_ghost_exits(&mut self) -> Vec<(scion_core::GhostId, scion_core::Preset, (f32, f32))> {
        std::mem::take(&mut self.pending_ghost_exits)
    }

    /// Takes the FLIP inversions queued this flush: `(node, inverted transform, spring)`.
    pub(crate) fn take_pending_flips(&mut self) -> Vec<(NodeId, scion_core::MotionTransform, scion_core::SpringConfig)> {
        std::mem::take(&mut self.pending_flips)
    }

    /// Removes and frees a finished ghost's native view (`removeFromSuperview` + drop). A no-op if
    /// the ghost was already removed (e.g. by [`Self::drop_all_ghosts`]).
    pub(crate) fn remove_ghost(&mut self, ghost: scion_core::GhostId) {
        if let Some(view) = self.ghosts.remove(&ghost) {
            view.removeFromSuperview();
        }
    }

    /// Tears down every remaining ghost immediately (root teardown / `Drop`): no exit plays.
    pub(crate) fn drop_all_ghosts(&mut self) {
        for (_, view) in self.ghosts.drain() {
            view.removeFromSuperview();
        }
    }

    /// Builds a frosted-glass `UIVisualEffectView` (floating dock / translucent chrome) backed by
    /// the live `systemChromeMaterial` blur, with a `0.5pt` hairline top border. Children attached
    /// to this node are routed into the effect view's `contentView` so they sit *in* the blur.
    fn create_glass_view(&mut self, id: NodeId, material: GlassMaterial) -> Retained<UIView> {
        if liquid_glass_available() {
            // iOS 26: the system Liquid Glass material draws its own edge highlight, so no
            // hairline. Interactive glass reacts to touches with the native shimmer/scale.
            let style = if material == GlassMaterial::Clear {
                UIGlassEffectStyle::Clear
            } else {
                UIGlassEffectStyle::Regular
            };
            let glass = UIGlassEffect::effectWithStyle(style, self.mtm);
            glass.setInteractive(true);
            let view = UIVisualEffectView::initWithEffect(self.mtm.alloc(), Some(&glass));
            self.glass_content.insert(id, view.contentView());
            self.liquid_glass.insert(id, style);
            return view.into_super();
        }
        let style = match material {
            GlassMaterial::Regular => UIBlurEffectStyle::SystemChromeMaterial,
            GlassMaterial::Clear => UIBlurEffectStyle::SystemUltraThinMaterial,
            GlassMaterial::Thin => UIBlurEffectStyle::SystemThinMaterial,
            GlassMaterial::Thick => UIBlurEffectStyle::SystemThickMaterial,
        };
        let effect = UIBlurEffect::effectWithStyle(style, self.mtm);
        let blur = UIVisualEffectView::initWithEffect(self.mtm.alloc(), Some(&effect));
        // 0.5pt top hairline, crisp on 2x/3x; sized to the live width in `apply_cg_frame`.
        let hairline = CALayer::new();
        let separator = uicolor_from_rgba(0x3C3C_4359);
        // SAFETY: `separator` outlives the `CGColor()` borrow applied to the hairline layer.
        unsafe {
            hairline.setBackgroundColor(Some(&separator.CGColor()));
        }
        blur.layer().addSublayer(&hairline);
        self.glass_hairlines.insert(id, hairline);
        self.glass_content.insert(id, blur.contentView());
        blur.into_super()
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

    fn destroy_view(&mut self, id: NodeId) {
        self.layout_transitions.remove(&id);
        self.prev_frames.remove(&id);
        // Pan recognizer + configs/bindings are dropped with the node (the recognizer releases
        // with its view; we only need to drop our retained references and plain-data config).
        self.pan_motion.remove(&id);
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
                    self.pending_ghost_exits.push((ghost, preset, size));
                    self.ghosts.insert(ghost, view);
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
        self.applied_backgrounds.remove(&id);
        self.applied_frames.borrow_mut().remove(&id);
        self.kinds.remove(&id);
        self.list_slots.remove(&id);
        self.glass_content.remove(&id);
        self.glass_hairlines.remove(&id);
        self.liquid_glass.remove(&id);
        self.hero_flights.remove(&id);
        self.overlays.remove(&id);
        self.text_styles.remove(&id);
        self.rich_texts.remove(&id);
        self.link_targets.remove(&id);
        self.live_scrolls.remove(&id);
        self.feedback.remove(&id);
        self.rubber_bands.remove(&id);
        self.back_controllers.remove(&id);
        self.swipe_handlers.remove(&id);
        self.anchors.remove(&id);
        crate::images::forget(scion_core::node_id_to_u64(id));
        self.last_hidden.remove(&id);
        self.last_secure.remove(&id);
        self.scroll_delegates.remove(&id);
        self.swipe_rows.remove(&id);
        self.entered.remove(&id);
        self.decorations.remove(&id);
        self.text_views.remove(&id);
        self.web_views.remove(&id);
        self.multiline_views.remove(&id);
        self.scroll_axes.remove(&id);
        self.text_alerts.remove(&id);
        self.frames.remove(id);
    }

    /// Clears all exit/FLIP bookkeeping and tears down every remaining ghost view — called on a
    /// live rebuild (theme switch) and on `Drop`, so no ghost outlives the view tree it belonged to.
    pub(crate) fn clear_motion_state(&mut self) {
        self.drop_all_ghosts();
        self.exit_registry.clear();
        self.pending_ghost_exits.clear();
        self.layout_transitions.clear();
        self.prev_frames.clear();
        self.pending_flips.clear();
        self.pan_motion.clear();
        self.pan_configs.clear();
        self.scroll_bindings.clear();
    }

    fn attach_child(&mut self, parent: NodeId, child: NodeId, index: usize) {
        // A frosted-glass dock mounts its children inside the blur's `contentView`, not over it.
        let parent_view = self
            .glass_content
            .get(&parent)
            .or_else(|| self.views.get(&parent));
        if let (Some(parent_view), Some(child_view)) = (parent_view, self.views.get(&child)) {
            parent_view.insertSubview_atIndex(child_view, index as isize);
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
    /// new rect. `CGAffineTransform` pivots about the layer centre, so the top-left-anchored delta
    /// from [`scion_core::flip_delta`] is converted to a centre-anchored translation here.
    fn detect_flip(&mut self, id: NodeId, local: Frame) {
        let Some(&spring) = self.layout_transitions.get(&id) else {
            return;
        };
        if let Some(&old) = self.prev_frames.get(&id) {
            let moved = (old.x - local.x).abs() > 0.5
                || (old.y - local.y).abs() > 0.5
                || (old.width - local.width).abs() > 0.5
                || (old.height - local.height).abs() > 0.5;
            if moved {
                let d = scion_core::flip_delta(
                    (old.x, old.y, old.width, old.height),
                    (local.x, local.y, local.width, local.height),
                );
                // Top-left → centre-anchored translation (scale is anchor-independent).
                let inv = scion_core::MotionTransform {
                    translate_x: d.translate_x + (old.width - local.width) * 0.5,
                    translate_y: d.translate_y + (old.height - local.height) * 0.5,
                    scale_x: d.scale_x,
                    scale_y: d.scale_y,
                    rotate_deg: 0.0,
                    anchor_x: 0.5,
                    anchor_y: 0.5,
                };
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
        }
        self.prev_frames.insert(id, local);
    }

    fn apply_cg_frame(&self, id: NodeId, frame: Frame) {
        // A sheet-hosted root fills the sheet via autoresize; don't let the base-tree layout
        // pass yank it back to its off-screen absolute frame while it is presented.
        if self.sheet_host.as_ref().is_some_and(|h| h.node == id) {
            return;
        }
        if let Some(view) = self.views.get(&id) {
            // A node that moved with its parent keeps its local frame: nothing to set.
            if self.applied_frames.borrow_mut().insert(id, frame) != Some(frame) {
                let rect = CGRect::new(
                    CGPoint::new(frame.x as CGFloat, frame.y as CGFloat),
                    CGSize::new(frame.width as CGFloat, frame.height as CGFloat),
                );
                view.setFrame(rect);
                if let Some(image_view) = view.downcast_ref::<UIImageView>() {
                    crate::images::frame_changed(
                        image_view,
                        scion_core::node_id_to_u64(id),
                        frame.width as CGFloat,
                        frame.height as CGFloat,
                    );
                }
                // Keep a frosted dock's 0.5pt top hairline spanning the live width.
                if let Some(hairline) = self.glass_hairlines.get(&id) {
                    hairline.setFrame(CGRect::new(
                        CGPoint::new(0.0, 0.0),
                        CGSize::new(frame.width as CGFloat, 0.5),
                    ));
                }
            }
            // True capsule: never let the radius exceed half the shorter side.
            if let Some(&wanted) = self.corner_radii.get(&id) {
                let clamped = clamp_corner_radius(wanted, frame.width, frame.height);
                let is_card = self.cards.contains_key(&id);
                let key = (clamped, if is_card { frame.width } else { 0.0 }, if is_card { frame.height } else { 0.0 });
                if self.applied_corners.borrow().get(&id) == Some(&key) {
                    return;
                }
                if !self.liquid_glass.contains_key(&id) {
                    set_continuous_corner(&view.layer(), clamped);
                }
                // Keep the card shadow path in sync with the live bounds.
                if is_card {
                    let bounds = CGRect::new(
                        CGPoint::new(0.0, 0.0),
                        CGSize::new(frame.width as CGFloat, frame.height as CGFloat),
                    );
                    let path = objc2_ui_kit::UIBezierPath::bezierPathWithRoundedRect_cornerRadius(
                        bounds,
                        clamped as CGFloat,
                    );
                    view.layer().setShadowPath(Some(&path.CGPath()));
                }
                self.applied_corners.borrow_mut().insert(id, key);
            }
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
        let anim_block = StackBlock::new(move || {
            view.setFrame(rect);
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
    }

    fn animate_visibility(&self, id: NodeId, hidden: bool, opacity: f32, spec: TransitionSpec) {
        let Some(view) = self.views.get(&id).cloned() else {
            return;
        };
        if !hidden {
            view.setHidden(false);
        }
        let target_alpha = if hidden {
            0.0
        } else {
            opacity.clamp(0.0, 1.0) as CGFloat
        };
        let duration = (spec.duration_ms as f64 / 1000.0).max(0.01);
        let anim_block = StackBlock::new(move || {
            view.setAlpha(target_alpha);
            if hidden {
                view.setHidden(true);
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
    }

    fn set_content_size(&self, id: NodeId, width: f32, height: f32, runtime: &Runtime) {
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
            view.setIsAccessibilityElement(true, self.mtm);
            view.setAccessibilityLabel(Some(&ns_label), self.mtm);
            if role == A11yRole::Alert {
                announce(&ns_label);
            }
        } else if role == A11yRole::Alert {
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
        if label.is_some() || role != A11yRole::Alert {
            self.text_alerts.remove(&id);
        }
        view.setAccessibilityHint(hint.map(NSString::from_str).as_deref(), self.mtm);
        // SAFETY: Reading static UIKit accessibility trait bitflags on the main thread.
        unsafe {
            let traits = match role {
                A11yRole::Button | A11yRole::Tab => UIAccessibilityTraitButton,
                A11yRole::Header => UIAccessibilityTraitHeader,
                A11yRole::Text => UIAccessibilityTraitStaticText,
                A11yRole::Image => UIAccessibilityTraitImage,
                A11yRole::Link => UIAccessibilityTraitLink,
                // No trait of their own, so keep what UIKit set. Clearing it would stop VoiceOver
                // announcing a text field as one.
                A11yRole::None | A11yRole::Input | A11yRole::List | A11yRole::Alert => {
                    view.accessibilityTraits(self.mtm)
                }
            };
            let traits = if disabled {
                traits | UIAccessibilityTraitNotEnabled
            } else {
                traits & !UIAccessibilityTraitNotEnabled
            };
            view.setAccessibilityTraits(traits, self.mtm);
        }
    }

    fn push_route(&self, title: Option<&str>, animated: bool) {
        let Some(ref nav) = self.nav_controller else {
            return;
        };
        let vc = UIViewController::new(self.mtm);
        if let Some(t) = title {
            let ns = NSString::from_str(t);
            vc.setTitle(Some(&ns));
        }
        nav.pushViewController_animated(&vc, animated);
    }

    fn pop_route(&self, animated: bool) {
        let Some(ref nav) = self.nav_controller else {
            return;
        };
        let _ = nav.popViewControllerAnimated(animated);
    }

    /// Presents the subtree tagged [`TAG_SHEET`] as a genuine detented native sheet
    /// (`UISheetPresentationController`) with drag-to-dismiss, a grabber, and fractional detents
    /// (`>= 0.85` maps to the large detent, otherwise medium). The hosted content is reparented
    /// into the sheet view and restored to the base tree on dismissal.
    fn present_sheet(&mut self, detents: &[f32], animated: bool, runtime: &Runtime) {
        let Some(nav) = self.nav_controller.clone() else {
            return;
        };
        let sheet_vc = UIViewController::new(self.mtm);
        sheet_vc.setModalPresentationStyle(UIModalPresentationStyle::PageSheet);
        if let Some(sheet) = sheet_vc.sheetPresentationController() {
            let fractions: &[f32] = if detents.is_empty() {
                &[0.6, 0.99]
            } else {
                detents
            };
            let mut arr: Vec<Retained<UISheetPresentationControllerDetent>> =
                Vec::with_capacity(fractions.len());
            for d in fractions {
                arr.push(if *d >= 0.85 {
                    UISheetPresentationControllerDetent::largeDetent(self.mtm)
                } else {
                    UISheetPresentationControllerDetent::mediumDetent(self.mtm)
                });
            }
            let ns_detents = NSArray::from_retained_slice(&arr);
            sheet.setDetents(&ns_detents);
            sheet.setPrefersGrabberVisible(true);
            sheet.setPrefersScrollingExpandsWhenScrolledToEdge(true);
        }

        if let Some(sheet_view) = sheet_vc.view() {
            sheet_view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
            // Host the tagged content subtree inside the sheet; it fills the sheet via autoresize
            // (its own child layout stays relative, so inner frames remain correct).
            if let Some(node) = self.find_tagged(TAG_SHEET, runtime)
                && let Some(content) = self.views.get(&node).cloned()
            {
                content.setHidden(false);
                content.setFrame(sheet_view.bounds());
                self.applied_frames.borrow_mut().remove(&node);
                content.setAutoresizingMask(
                    UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
                );
                sheet_view.addSubview(&content);
                self.sheet_host = Some(SheetHost {
                    node,
                    presenter: sheet_vc.clone(),
                });
            }
        }
        nav.presentViewController_animated_completion(&sheet_vc, animated, None);
    }

    fn dismiss_sheet(&mut self, animated: bool) {
        let Some(ref nav) = self.nav_controller else {
            return;
        };
        // Restore hosted content back into the base view tree and re-hide it; the next reactive
        // flush re-parents/re-frames it under its real container.
        if let Some(host) = self.sheet_host.take() {
            self.applied_frames.borrow_mut().remove(&host.node);
            if let Some(content) = self.views.get(&host.node).cloned() {
                content.removeFromSuperview();
                content.setAutoresizingMask(UIViewAutoresizing(0));
                content.setHidden(true);
                self.root_container.addSubview(&content);
            }
            let _ = host.presenter;
        }
        nav.dismissViewControllerAnimated_completion(animated, None);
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
            tabular: false,
        });
        let spans = scion_layout::rich::decode(encoded);
        label.setAttributedText(Some(&crate::rich::attributed(&spans, base)));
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
        let Some(view) = self.views.get(&id) else {
            return;
        };
        // `scion:` families are a text-traits list (tabular numerals, Dynamic Type cap, secure
        // entry) shared with the layout engine so measurement and rendering always agree.
        let traits = scion_layout::TextTraits::parse(font_family);
        let font_scale = traits.effective_font_scale(runtime.viewport().font_scale);
        let scaled_size = (font_size * font_scale).max(1.0) as CGFloat;
        let ui_weight = css_weight_to_uikit_weight(weight) as CGFloat;
        // Resolve a registered bundled font by family + weight; otherwise use the system font.
        let font = font_family
            .filter(|family| !scion_layout::is_text_traits(Some(family)))
            .and_then(|family| self.fonts.resolve(family, FontWeight::from_numeric(weight)))
            .and_then(|name| UIFont::fontWithName_size(&NSString::from_str(&name), scaled_size))
            .unwrap_or_else(|| {
                if traits.tabular_numerals {
                    UIFont::monospacedDigitSystemFontOfSize_weight(scaled_size, ui_weight)
                } else {
                    UIFont::systemFontOfSize_weight(scaled_size, ui_weight)
                }
            });
        let color = uicolor_from_rgba(color_rgba);
        match self.kinds.get(&id).copied() {
            Some(WidgetKind::Text) => {
                // Records the style; the text renders off the main thread (`async_text`).
                self.texts.set_style(id, &font, color_rgba);
                self.text_styles.insert(
                    id,
                    crate::rich::BaseStyle {
                        size: scaled_size,
                        weight,
                        color: color_rgba,
                        tabular: traits.tabular_numerals,
                    },
                );
                if self.rich_texts.contains_key(&id) {
                    self.apply_rich(id);
                }
            }
            Some(WidgetKind::Button) => {
                // Records the style; the title renders off the main thread (`ScionButton`).
                self.texts.set_style(id, &font, color_rgba);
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
                if self.style_text_view(id, &font, &color) {
                    return;
                }
                if let Some(field) = view.downcast_ref::<UITextField>() {
                    field.setFont(Some(&font));
                    field.setTextColor(Some(&color));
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
            Some(WidgetKind::RichTextInput) => {
                if let Some(text_view) = view.downcast_ref::<UITextView>() {
                    text_view.setFont(Some(&font));
                    text_view.setTextColor(Some(&color));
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
        // Frosted-glass dock: keep the live blur visible. Clip to the rounded bounds but never
        // paint an opaque fill (that would hide the material); skip border/card-shadow styling.
        if self.glass_content.contains_key(&id) {
            self.cards.remove(&id);
            if let Some(view) = self.views.get(&id) {
                if let Some(&style) = self.liquid_glass.get(&id) {
                    // Liquid Glass shapes itself from the corner configuration; a radius of at
                    // least half the height is authored as a capsule (floating docks/pills).
                    let bounds = view.bounds().size;
                    let config = if wanted > 0.0 && wanted * 2.0 >= bounds.height as f32 {
                        UICornerConfiguration::capsuleConfiguration()
                    } else {
                        UICornerConfiguration::configurationWithUniformRadius(
                            &UICornerRadius::fixedRadius(wanted as CGFloat),
                        )
                    };
                    view.setCornerConfiguration(&config);
                    // The node's background tints the glass (at 65% so it stays translucent),
                    // keeping labels on it as legible as the contrast audit assumes.
                    if let Some(effect_view) = view.downcast_ref::<UIVisualEffectView>() {
                        let glass = UIGlassEffect::effectWithStyle(style, self.mtm);
                        glass.setInteractive(true);
                        let alpha = (color_rgba & 0xFF) * 65 / 100;
                        if alpha > 0 {
                            let tint = uicolor_from_rgba((color_rgba & !0xFF) | alpha);
                            glass.setTintColor(Some(&tint));
                        }
                        effect_view.setEffect(Some(&glass));
                    }
                } else {
                    let bounds = view.bounds().size;
                    let radius =
                        clamp_corner_radius(wanted, bounds.width as f32, bounds.height as f32);
                    set_continuous_corner(&view.layer(), radius);
                    view.setClipsToBounds(wanted > 0.0);
                }
            }
            return;
        }
        // Rounded + bordered plain containers render as soft cards: a diffused shadow
        // (opacity 0.06, radius 12, offset (0, 4)) and no bounds clipping so it can show.
        let is_card = matches!(self.kinds.get(&id), Some(WidgetKind::View))
            && wanted > 0.0
            && border_width > 0.0;
        if is_card {
            self.cards.insert(id, wanted);
        } else {
            self.cards.remove(&id);
        }
        let Some(view) = self.views.get(&id) else {
            return;
        };
        let key = (color_rgba, wanted.to_bits(), border_width.to_bits(), border_rgba, is_card);
        let previous = self.applied_backgrounds.insert(id, key);
        if previous == Some(key) {
            return;
        }
        let bg_color = uicolor_from_rgba(color_rgba);
        // Sets the layer's background too.
        view.setBackgroundColor(Some(&bg_color));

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
            // Shadow constants only change when a node becomes (or stops being) a card.
            if previous.is_none_or(|(_, _, _, _, was_card)| was_card != is_card) {
                if is_card {
                    let shadow = uicolor_from_rgba(0x0000_00FF);
                    layer.setShadowColor(Some(&shadow.CGColor()));
                    layer.setShadowOpacity(0.06);
                    layer.setShadowRadius(12.0);
                    layer.setShadowOffset(CGSize::new(0.0, 4.0));
                } else {
                    layer.setShadowOpacity(0.0);
                }
            }
        }
        let embeds_content = matches!(
            self.kinds.get(&id),
            Some(WidgetKind::PlatformView | WidgetKind::WebView)
        );
        // Clip rounded corners — but never a shadow-casting card — and always clip embedded
        // native/web content to its frame.
        view.setClipsToBounds((wanted > 0.0 && !is_card) || embeds_content);
    }

    fn set_visibility(&self, id: NodeId, hidden: bool, opacity: f32) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        view.setHidden(hidden);
        view.setAlpha(opacity.clamp(0.0, 1.0) as CGFloat);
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
        if event == EventKind::TextChanged && self.bind_text_view(id, handler_id) {
            return;
        }
        if event == EventKind::Swipe {
            // Delivered by predictive back (and future native swipe recognizers).
            self.swipe_handlers.insert(id, handler_id);
            if let Some(controller) = self.back_controllers.get(&id) {
                controller.set_handler(handler_id);
            }
            return;
        }
        if event == EventKind::Refresh {
            self.bind_refresh(id, handler_id);
            return;
        }
        if let Some(text_view) = view.downcast_ref::<UITextView>() {
            if event == EventKind::TextChanged {
                let delegate = ScionTextViewDelegate::new(handler_id, self.mtm);
                // SAFETY: UIKit holds delegates weakly; `self.text_views` keeps this one alive as
                // long as the view.
                unsafe {
                    text_view.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
                }
                self.text_views.insert(id, delegate);
            }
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
                }
                view.setUserInteractionEnabled(true);
                view.addGestureRecognizer(&recognizer);
                self.targets.insert(handler_id, target);
            }
            return;
        };

        let target = ScionActionTarget::new(handler_id, haptic, self.mtm);
        let (selector, events) = match event {
            EventKind::Tap => (sel!(handleTap:), UIControlEvents::TouchUpInside),
            EventKind::TextChanged => (sel!(handleTextChanged:), UIControlEvents::EditingChanged),
            _ => return,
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
        self.targets.insert(handler_id, target);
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
        view.setAlpha((opacity as CGFloat).clamp(0.0, 1.0));
    }

    /// Updates a `UIProgressView`'s value (`Indeterminate` shows an animating bar at ~0.5).
    fn set_progress(&self, id: NodeId, value: ProgressValue) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        if let Some(progress) = view.downcast_ref::<UIProgressView>() {
            match value {
                ProgressValue::Determinate(fraction) => {
                    progress.setProgress(fraction.clamp(0.0, 1.0));
                }
                ProgressValue::Indeterminate => {
                    progress.setProgress(0.5);
                }
            }
        }
    }

    /// Fires native haptic feedback via the appropriate feedback generator.
    // The `init*` feedback-generator constructors are marked deprecated in recent SDKs in favor of
    // `UIFeedbackGenerator(view:)`, which requires a hosting view; the parameterless/style
    // constructors remain the correct choice for app-wide feedback.
    #[allow(deprecated)]
    fn perform_haptic(&self, style: HapticStyle) {
        match style {
            HapticStyle::Light | HapticStyle::Medium | HapticStyle::Heavy => {
                let ui_style = match style {
                    HapticStyle::Light => UIImpactFeedbackStyle::Light,
                    HapticStyle::Heavy => UIImpactFeedbackStyle::Heavy,
                    _ => UIImpactFeedbackStyle::Medium,
                };
                let generator =
                    UIImpactFeedbackGenerator::initWithStyle(self.mtm.alloc(), ui_style);
                generator.impactOccurred();
            }
            HapticStyle::Selection => {
                let generator = UISelectionFeedbackGenerator::init(self.mtm.alloc());
                generator.selectionChanged();
            }
            HapticStyle::Success | HapticStyle::Warning => {
                let generator = UINotificationFeedbackGenerator::init(self.mtm.alloc());
                let kind = if matches!(style, HapticStyle::Success) {
                    UINotificationFeedbackType::Success
                } else {
                    UINotificationFeedbackType::Warning
                };
                generator.notificationOccurred(kind);
            }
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
            // UITextField answers `setReturnKeyType:` through message forwarding to a private
            // traits object, so objc2's debug lookup of the method fails (launch-time panic)
            // and KVC is rejected (NSUnknownKeyException). Swift's `returnKeyType = ...` is a
            // plain forwarded objc_msgSend; do exactly that.
            type SetInteger = unsafe extern "C-unwind" fn(*const AnyObject, objc2::runtime::Sel, isize);
            // SAFETY: `objc_msgSend` called with the receiver, selector and one NSInteger
            // argument matches `-[UITextField setReturnKeyType:(UIReturnKeyType)]`; the field is
            // a live UITextField on the main thread.
            unsafe {
                let send: SetInteger = std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
                send(any_ref(field), sel!(setReturnKeyType:), ui_kind.0);
            }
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
