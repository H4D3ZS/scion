//! Native `UIView` registry, `ScionActionTarget` UIControl trampoline, `ScionMetalView`,
//! 120fps `UIViewPropertyAnimator` transitions, accessibility traits, `LazyList` view pooling,
//! native `UINavigationController`/`UISheetPresentationController` navigation, and `MutationOp`
//! execution on the UIKit main thread.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use block2::StackBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel,
};
use objc2_core_foundation::{CGAffineTransform, CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSData, NSNumber, NSObject, NSObjectProtocol, NSString};
use objc2_quartz_core::{
    CABasicAnimation, CAGradientLayer, CAMediaTiming, CAMetalLayer, CATransaction,
};
use objc2_ui_kit::{
    NSLineBreakMode, NSObjectUIAccessibility, UIAccessibilityAnnouncementNotification,
    UIAccessibilityPostNotification, UIAccessibilityTraitButton,
    UIAccessibilityTraitHeader, UIAccessibilityTraitImage, UIAccessibilityTraitLink,
    UIAccessibilityTraitNotEnabled, UIAccessibilityTraitStaticText, UIButton, UIButtonType, UIColor,
    UIControl, UIControlEvents, UIControlState, UIEdgeInsets, UIFont, UIImage, UIImageView,
    UIImpactFeedbackGenerator, UIImpactFeedbackStyle, UILabel, UINavigationController,
    UINotificationFeedbackGenerator, UINotificationFeedbackType, UIProgressView,
    UIProgressViewStyle, UIRefreshControl, UIReturnKeyType, UIScrollView,
    UISelectionFeedbackGenerator, UISemanticContentAttribute, UITextBorderStyle, UITextField, UITextFieldViewMode,
    UITextInputTraits, UITextView, UIView, UIViewAnimating, UIViewAnimationCurve, UIViewContentMode,
    UIViewController, UIViewPropertyAnimator,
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
        let this: Retained<Self> = unsafe { msg_send![mtm.alloc::<Self>(), initWithFrame: CGRect::ZERO] };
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
    let numbers: Vec<Retained<NSNumber>> =
        values.iter().map(|v| NSNumber::numberWithDouble(*v)).collect();
    NSArray::from_retained_slice(&numbers)
}

/// Instance variables stored inside [`ScionActionTarget`].
pub struct ActionTargetIvars {
    handler_id: Cell<HandlerId>,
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
        fn handle_tap(&self, _sender: Option<&AnyObject>) {
            let handler_id = self.ivars().handler_id.get();
            enqueue_event_and_flush(handler_id, EventPayload::Click);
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
    pub fn new(handler_id: HandlerId, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ActionTargetIvars {
            handler_id: Cell::new(handler_id),
        });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }
}

/// Direct UIKit view registry and [`MutationOp`] executor running on the iOS main thread.
///
/// Forces `setTranslatesAutoresizingMaskIntoConstraints(true)` on every view so `scion-layout`
/// (`taffy 0.16.1`) remains the sole geometry authority.
pub struct IosMounter {
    mtm: MainThreadMarker,
    root_container: Retained<UIView>,
    nav_controller: Option<Retained<UINavigationController>>,
    views: HashMap<NodeId, Retained<UIView>>,
    kinds: HashMap<NodeId, WidgetKind>,
    targets: HashMap<HandlerId, Retained<ScionActionTarget>>,
    template_pools: HashMap<u32, Vec<Retained<UIView>>>,
    list_slots: HashMap<NodeId, HashMap<usize, Retained<UIView>>>,
    web_views: HashMap<NodeId, Retained<ScionWebViewDelegate>>,
    text_views: HashMap<NodeId, Retained<ScionTextViewDelegate>>,
    scroll_axes: HashMap<NodeId, ScrollAxis>,
    /// Alerts with no label of their own, which announce their text.
    text_alerts: HashSet<NodeId>,
    frames: FrameResolver,
    fonts: FontRegistry,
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
            targets: HashMap::new(),
            template_pools: HashMap::new(),
            list_slots: HashMap::new(),
            web_views: HashMap::new(),
            text_views: HashMap::new(),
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
            this_ref.borrow_mut().apply_ops_inner(
                ops,
                runtime,
                &mut frames_ref.borrow_mut(),
                &mut vis_ref.borrow_mut(),
            );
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
                    self.bind_event(*id, *event, *handler_id);
                }
                MutationOp::SetImage {
                    id,
                    source,
                    content_mode,
                } => {
                    self.set_image(*id, source, *content_mode);
                }
                MutationOp::SetAccessibility {
                    id,
                    label,
                    role,
                    hint,
                    disabled,
                } => {
                    self.set_accessibility(
                        *id,
                        label.as_deref(),
                        *role,
                        hint.as_deref(),
                        *disabled,
                    );
                }
                MutationOp::SetScrollAxis { id, axis } => {
                    self.set_scroll_axis(*id, *axis);
                }
                MutationOp::LoadWebView { id, config } => {
                    self.load_web_view(*id, config);
                }
                MutationOp::BindPlatformView { id, slot } => {
                    if let Some(container) = self.views.get(id) {
                        mount_platform_view(container, slot, self.mtm);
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
                        pool.pop()
                            .unwrap_or_else(|| UIView::initWithFrame(self.mtm.alloc(), CGRect::ZERO))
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
                    detents: _,
                    animated,
                } => {
                    self.present_sheet(*animated);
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
                // Overlay portals, image placeholders, and native gesture recognizers
                // (long-press / swipe / pan) are compile-complete on Android; the iOS
                // recognizer-trampoline wiring is tracked as a follow-up and intentionally
                // no-ops here rather than shipping untested objc2 target-action glue.
                MutationOp::PresentOverlay { .. }
                | MutationOp::DismissOverlay { .. }
                | MutationOp::SetImagePlaceholder { .. } => {}
            }
        }
    }

    fn create_view(&mut self, id: NodeId, kind: WidgetKind, runtime: &Runtime) {
        let view: Retained<UIView> = match kind {
            WidgetKind::Screen | WidgetKind::View => {
                UIView::initWithFrame(self.mtm.alloc(), CGRect::ZERO)
            }
            WidgetKind::Text => {
                let label = UILabel::initWithFrame(self.mtm.alloc(), CGRect::ZERO);
                label.setNumberOfLines(0);
                label.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
                label.into_super()
            }
            WidgetKind::Button => {
                let button = UIButton::buttonWithType(UIButtonType::System, self.mtm);
                button.into_super().into_super()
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
                scroll.setScrollEnabled(true);
                scroll.setAlwaysBounceVertical(true);
                scroll.setDelaysContentTouches(false);
                // Commit a drag to one axis, as `scion_core::ScrollAxisLock` does.
                scroll.setDirectionalLockEnabled(true);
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
                self.web_views.insert(id, ScionWebViewDelegate::new(self.mtm));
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

        self.views.insert(id, view);
        self.kinds.insert(id, kind);
    }

    fn destroy_view(&mut self, id: NodeId) {
        if let Some(view) = self.views.remove(&id) {
            view.removeFromSuperview();
        }
        self.kinds.remove(&id);
        self.list_slots.remove(&id);
        self.web_views.remove(&id);
        self.text_views.remove(&id);
        self.scroll_axes.remove(&id);
        self.text_alerts.remove(&id);
        self.frames.remove(id);
    }

    fn attach_child(&mut self, parent: NodeId, child: NodeId, index: usize) {
        if let (Some(parent_view), Some(child_view)) =
            (self.views.get(&parent), self.views.get(&child))
        {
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
        let (local, child_updates) = self.frames.set_abs_frame(id, abs_frame);
        if let Some(spec) = transition {
            animated_frames.push((id, local, spec));
        } else {
            self.apply_cg_frame(id, local);
        }
        for (child_id, child_local) in child_updates {
            self.apply_cg_frame(child_id, child_local);
        }
    }

    fn apply_cg_frame(&self, id: NodeId, frame: Frame) {
        if let Some(view) = self.views.get(&id) {
            let rect = CGRect::new(
                CGPoint::new(frame.x as CGFloat, frame.y as CGFloat),
                CGSize::new(frame.width as CGFloat, frame.height as CGFloat),
            );
            view.setFrame(rect);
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
            let size = CGSize::new(width as CGFloat, height as CGFloat);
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

    fn set_text(&self, id: NodeId, text: &str) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        let ns_text = NSString::from_str(text);
        match self.kinds.get(&id).copied() {
            Some(WidgetKind::Text) => {
                if let Some(label) = view.downcast_ref::<UILabel>() {
                    label.setText(Some(&ns_text));
                }
                if self.text_alerts.contains(&id) {
                    announce(&ns_text);
                }
            }
            Some(WidgetKind::Button) => {
                if let Some(button) = view.downcast_ref::<UIButton>() {
                    button.setTitle_forState(Some(&ns_text), UIControlState::Normal);
                }
            }
            Some(WidgetKind::TextInput) => {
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

    fn set_image(&self, id: NodeId, source: &ImageSource, content_mode: ContentMode) {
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

        let image = match source {
            ImageSource::Bytes(bytes) => {
                let data = NSData::with_bytes(bytes);
                UIImage::imageWithData(&data)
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
            let text = view.downcast_ref::<UILabel>().and_then(|label| label.text());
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

    fn present_sheet(&self, animated: bool) {
        let Some(ref nav) = self.nav_controller else {
            return;
        };
        let sheet_vc = UIViewController::new(self.mtm);
        if let Some(sheet_view) = sheet_vc.view() {
            sheet_view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
        }
        let _ = sheet_vc.sheetPresentationController();
        nav.presentViewController_animated_completion(&sheet_vc, animated, None);
    }

    fn dismiss_sheet(&self, animated: bool) {
        let Some(ref nav) = self.nav_controller else {
            return;
        };
        nav.dismissViewControllerAnimated_completion(animated, None);
    }

    fn set_text_style(
        &self,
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
        let scaled_size = (font_size * runtime.viewport().font_scale).max(1.0) as CGFloat;
        let ui_weight = css_weight_to_uikit_weight(weight) as CGFloat;
        // Resolve a registered bundled font by family + weight; otherwise use the system font.
        let font = font_family
            .and_then(|family| self.fonts.resolve(family, FontWeight::from_numeric(weight)))
            .and_then(|name| UIFont::fontWithName_size(&NSString::from_str(&name), scaled_size))
            .unwrap_or_else(|| UIFont::systemFontOfSize_weight(scaled_size, ui_weight));
        let color = uicolor_from_rgba(color_rgba);

        match self.kinds.get(&id).copied() {
            Some(WidgetKind::Text) => {
                if let Some(label) = view.downcast_ref::<UILabel>() {
                    // SAFETY: `font` and `color` are valid retained UIKit objects on the main thread.
                    unsafe {
                        label.setFont(Some(&font));
                        label.setTextColor(Some(&color));
                    }
                }
            }
            Some(WidgetKind::Button) => {
                if let Some(button) = view.downcast_ref::<UIButton>() {
                    button.setTitleColor_forState(Some(&color), UIControlState::Normal);
                    if let Some(title_label) = button.titleLabel() {
                        // SAFETY: `font` is a valid retained `UIFont` on the main thread.
                        unsafe {
                            title_label.setFont(Some(&font));
                        }
                    }
                }
            }
            Some(WidgetKind::TextInput) => {
                if let Some(field) = view.downcast_ref::<UITextField>() {
                    field.setFont(Some(&font));
                    field.setTextColor(Some(&color));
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
        &self,
        id: NodeId,
        color_rgba: u32,
        corner_radius: f32,
        border_width: f32,
        border_rgba: u32,
    ) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        let bg_color = uicolor_from_rgba(color_rgba);
        view.setBackgroundColor(Some(&bg_color));

        let layer = view.layer();
        // SAFETY: `bg_color` and `border_color` are alive for the duration of `CGColor()` borrow.
        unsafe {
            layer.setBackgroundColor(Some(&bg_color.CGColor()));
            layer.setCornerRadius(corner_radius.max(0.0) as CGFloat);
            layer.setBorderWidth(border_width.max(0.0) as CGFloat);
            if border_width > 0.0 {
                let border_color = uicolor_from_rgba(border_rgba);
                layer.setBorderColor(Some(&border_color.CGColor()));
            } else {
                layer.setBorderColor(None);
            }
        }
        let embeds_content = matches!(
            self.kinds.get(&id),
            Some(WidgetKind::PlatformView | WidgetKind::WebView)
        );
        view.setClipsToBounds(corner_radius > 0.0 || embeds_content);
    }

    fn set_visibility(&self, id: NodeId, hidden: bool, opacity: f32) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        view.setHidden(hidden);
        view.setAlpha(opacity.clamp(0.0, 1.0) as CGFloat);
    }

    fn bind_event(&mut self, id: NodeId, event: EventKind, handler_id: HandlerId) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        if event == EventKind::Navigation {
            if let Some(delegate) = self.web_views.get(&id) {
                delegate.set_handler(handler_id);
            }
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
            return;
        };

        let target = ScionActionTarget::new(handler_id, self.mtm);
        let (selector, events) = match event {
            EventKind::Tap => (sel!(handleTap:), UIControlEvents::TouchUpInside),
            EventKind::TextChanged => (sel!(handleTextChanged:), UIControlEvents::EditingChanged),
            _ => return,
        };

        // SAFETY: `target` is retained in `self.targets` and implements `selector` on the main thread.
        unsafe {
            control.addTarget_action_forControlEvents(Some(target.as_ref()), selector, events);
        }
        self.targets.insert(handler_id, target);
    }

    /// GPU compositor fast path: applies a 2D affine transform (`CGAffineTransform`) + opacity to a
    /// view's layer with no layout pass. Composition order: scale, then rotate, then translate.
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
            field.setReturnKeyType(ui_kind);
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
