//! Native `UIView` registry, `ScionActionTarget` UIControl trampoline, `ScionMetalView`,
//! and `MutationOp` execution on the UIKit main thread.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use block2::StackBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString};
use objc2_quartz_core::{CAMetalLayer, CATransaction};
use objc2_ui_kit::{
    NSLineBreakMode, UIButton, UIButtonType, UIColor, UIControl, UIControlEvents, UIControlState,
    UIFont, UILabel, UIScrollView, UITextBorderStyle, UITextField, UITextFieldViewMode, UIView,
};
use scion_core::{EventKind, EventPayload, Frame, HandlerId, MutationOp, NodeId, Runtime, WidgetKind};

use crate::app::enqueue_event_and_flush;
use crate::common::{FrameResolver, css_weight_to_uikit_weight, rgba_u32_to_components};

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
    views: HashMap<NodeId, Retained<UIView>>,
    kinds: HashMap<NodeId, WidgetKind>,
    targets: HashMap<HandlerId, Retained<ScionActionTarget>>,
    frames: FrameResolver,
}

impl IosMounter {
    /// Creates an [`IosMounter`] targeting `root_container` (typically `ScionRootViewController.view`).
    pub fn new(root_container: Retained<UIView>, mtm: MainThreadMarker) -> Self {
        Self {
            mtm,
            root_container,
            views: HashMap::new(),
            kinds: HashMap::new(),
            targets: HashMap::new(),
            frames: FrameResolver::new(),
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

    /// Applies a flat frame-diff slice of [`MutationOp`]s directly to UIKit views inside a
    /// non-animated `CATransaction` + `UIView::performWithoutAnimation` block so state updates
    /// paint on the very next VSync with zero 250ms implicit cross-fade lag.
    pub fn apply_ops(&mut self, ops: &[MutationOp], runtime: &Runtime) {
        if ops.is_empty() {
            return;
        }
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let mtm = self.mtm;
        let this = RefCell::new(self);
        let this_ref = &this;
        let block = StackBlock::new(move || {
            this_ref.borrow_mut().apply_ops_inner(ops, runtime);
        });
        UIView::performWithoutAnimation(&block, mtm);
        CATransaction::commit();
    }

    fn apply_ops_inner(&mut self, ops: &[MutationOp], runtime: &Runtime) {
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
                } => {
                    self.set_frame(
                        *id,
                        Frame {
                            x: *x,
                            y: *y,
                            width: *width,
                            height: *height,
                        },
                    );
                }
                MutationOp::SetContentSize { id, width, height } => {
                    self.set_content_size(*id, *width, *height);
                }
                MutationOp::SetText { id, text } => {
                    self.set_text(*id, text);
                }
                MutationOp::SetTextStyle {
                    id,
                    font_size,
                    weight,
                    color_rgba,
                } => {
                    self.set_text_style(*id, *font_size, *weight, *color_rgba, runtime);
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
                } => {
                    self.set_visibility(*id, *hidden, *opacity);
                }
                MutationOp::BindEvent {
                    id,
                    event,
                    handler_id,
                } => {
                    self.bind_event(*id, *event, *handler_id);
                }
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
                // Fire touches on nested UIButtons immediately without the ~150ms scroll-delay wait.
                scroll.setDelaysContentTouches(false);
                scroll.into_super()
            }
            WidgetKind::MetalSurface => ScionMetalView::new(self.mtm).into_super(),
        };

        // Single geometry authority: disable Auto Layout constraint translation.
        view.setTranslatesAutoresizingMaskIntoConstraints(true);

        if runtime.root() == Some(id) || kind == WidgetKind::Screen {
            self.root_container.addSubview(&view);
        }

        // Fire `.with_native_view(|view| ...)` escape-hatch hooks with a cloned `Retained<UIView>`.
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

    fn set_frame(&mut self, id: NodeId, abs_frame: Frame) {
        let (local, child_updates) = self.frames.set_abs_frame(id, abs_frame);
        self.apply_cg_frame(id, local);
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

    fn set_content_size(&self, id: NodeId, width: f32, height: f32) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        if let Some(scroll) = view.downcast_ref::<UIScrollView>() {
            scroll.setContentSize(CGSize::new(width as CGFloat, height as CGFloat));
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
            _ => {}
        }
    }

    fn set_text_style(
        &self,
        id: NodeId,
        font_size: f32,
        weight: u16,
        color_rgba: u32,
        runtime: &Runtime,
    ) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        let scaled_size = (font_size * runtime.viewport().font_scale).max(1.0) as CGFloat;
        let ui_weight = css_weight_to_uikit_weight(weight) as CGFloat;
        let font = UIFont::systemFontOfSize_weight(scaled_size, ui_weight);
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
        view.setClipsToBounds(corner_radius > 0.0);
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
