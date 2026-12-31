//! The recognizers of `.on_zoom_motion(..)`, and those of a drag that starts with a long press.
//!
//! Reporters like the one of `.on_pan_motion(..)`: they say what the fingers did, and `scion_core` decides what the view does.

use std::cell::{Cell, RefCell};

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool, NSObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSArray, NSObjectProtocol, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibilityAction, UIAccessibilityCustomAction, UIGestureRecognizer, UIGestureRecognizerDelegate, UIGestureRecognizerState, UILongPressGestureRecognizer, UIPanGestureRecognizer,
    UIImageView, UIPinchGestureRecognizer, UIRotationGestureRecognizer, UITapGestureRecognizer, UIView, UIViewContentMode,
};
use scion_core::{HapticStyle, NodeId, PanPhase, ZoomInput, ZoomMotionConfig, ZoomSample, node_id_from_u64, node_id_to_u64};
use scion_layout::motion::VelocityTracker;

use super::motion::{push_pan_sample, push_zoom_input};

/// A view that is this much larger than laid out is zoomed in, and one finger moves it.
const ZOOMED_IN: f64 = 1.01;

/// The fingers as one recognizer saw them last.
#[derive(Clone, Copy, Default)]
struct Seen {
    touches: usize,
    at: CGPoint,
}

pub struct ZoomIvars {
    node: u64,
    view: Weak<UIView>,
    /// Which recognizers are at it: a bit each, as in [`bit`].
    active: Cell<u8>,
    seen: Cell<Seen>,
}

const PAN: u8 = 1;
const PINCH: u8 = 2;
const TURN: u8 = 4;

fn bit(recognizer: &UIGestureRecognizer) -> u8 {
    if recognizer.downcast_ref::<UIPanGestureRecognizer>().is_some() {
        PAN
    } else if recognizer.downcast_ref::<UIPinchGestureRecognizer>().is_some() {
        PINCH
    } else {
        TURN
    }
}

define_class!(
    /// Hears the pinch, the turn, the drag and the double tap of one view, and makes one report of them.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionZoomTarget"]
    #[ivars = ZoomIvars]
    pub struct ScionZoomTarget;

    unsafe impl NSObjectProtocol for ScionZoomTarget {}

    unsafe impl UIGestureRecognizerDelegate for ScionZoomTarget {
        /// One finger is the page's as long as nothing is zoomed in.
        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn should_begin(&self, recognizer: &UIGestureRecognizer) -> Bool {
            let is_drag = bit(recognizer) == PAN;
            Bool::new(!is_drag || recognizer.numberOfTouches() > 1 || recognizer.view().is_some_and(|view| is_zoomed_in(&view)))
        }

        /// The recognizers of one view work together, and with no other.
        #[unsafe(method(gestureRecognizer:shouldRecognizeSimultaneouslyWithGestureRecognizer:))]
        fn simultaneous(&self, one: &UIGestureRecognizer, other: &UIGestureRecognizer) -> Bool {
            let views = one.view().zip(other.view());
            let is_ours = other.downcast_ref::<UITapGestureRecognizer>().is_none();
            Bool::new(is_ours && views.is_some_and(|(one, other)| std::ptr::eq(&raw const *one, &raw const *other)))
        }

        /// A page that scrolls waits until this view has said that it is not zoomed in, which it does at once. A single tap waits
        /// until it is clear that no second one comes, whether the picture hears it or a box around it, and whichever of the two
        /// got its recognizer first.
        #[unsafe(method(gestureRecognizer:shouldBeRequiredToFailByGestureRecognizer:))]
        fn goes_first(&self, one: &UIGestureRecognizer, other: &UIGestureRecognizer) -> Bool {
            if one.downcast_ref::<UITapGestureRecognizer>().is_some() {
                return Bool::new(other.downcast_ref::<UITapGestureRecognizer>().is_some_and(|tap| tap.numberOfTapsRequired() == 1));
            }
            let is_page = other.downcast_ref::<UIPanGestureRecognizer>().is_some();
            let views = one.view().zip(other.view());
            Bool::new(is_page && bit(one) == PAN && views.is_some_and(|(one, other)| !std::ptr::eq(&raw const *one, &raw const *other)))
        }
    }

    impl ScionZoomTarget {
        #[unsafe(method(handleZoom:))]
        fn handle_zoom(&self, sender: Option<&AnyObject>) {
            if let Some(recognizer) = sender.and_then(|sender| sender.downcast_ref::<UIGestureRecognizer>()) {
                self.on_fingers(recognizer);
            }
        }

        #[unsafe(method(goCloser:))]
        fn go_closer(&self, _action: Option<&AnyObject>) -> Bool {
            self.tell_what_it_shows();
            push_zoom_input(ZoomInput::Step { node: self.node(), closer: true });
            Bool::YES
        }

        #[unsafe(method(goBack:))]
        fn go_back(&self, _action: Option<&AnyObject>) -> Bool {
            self.tell_what_it_shows();
            push_zoom_input(ZoomInput::Step { node: self.node(), closer: false });
            Bool::YES
        }

        #[unsafe(method(handleDoubleTap:))]
        fn handle_double_tap(&self, sender: Option<&AnyObject>) {
            let Some(tap) = sender.and_then(|sender| sender.downcast_ref::<UITapGestureRecognizer>()) else { return };
            if let Some(at) = tap.view().and_then(|view| from_the_middle(tap, &view)) {
                self.tell_what_it_shows();
                push_zoom_input(ZoomInput::DoubleTap { node: self.node(), x: at.x as f32, y: at.y as f32 });
            }
        }
    }
);

fn is_zoomed_in(view: &UIView) -> bool {
    let shown = view.transform();
    shown.a.hypot(shown.b) > ZOOMED_IN
}

/// Where the fingers are, from the middle of the place `view` was laid out in. A transform does not move that middle.
fn from_the_middle(recognizer: &UIGestureRecognizer, view: &UIView) -> Option<CGPoint> {
    let parent = view.superview()?;
    let (at, middle) = (recognizer.locationInView(Some(&parent)), view.center());
    Some(CGPoint::new(at.x - middle.x, at.y - middle.y))
}

impl ScionZoomTarget {
    fn new(view: &UIView, node: NodeId, mtm: MainThreadMarker) -> Retained<Self> {
        let ivars = ZoomIvars { node: node_id_to_u64(node), view: Weak::new(view), active: Cell::new(0), seen: Cell::new(Seen::default()) };
        let this = mtm.alloc::<Self>().set_ivars(ivars);
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }

    fn node(&self) -> NodeId {
        node_id_from_u64(self.ivars().node)
    }

    /// A picture that is fitted into its view leaves bars beside it, and those are not to be dragged into sight.
    fn tell_what_it_shows(&self) {
        let Some(view) = self.ivars().view.load() else { return };
        let picture = view.downcast_ref::<UIImageView>().filter(|view| view.contentMode() == UIViewContentMode::ScaleAspectFit);
        // SAFETY: a plain getter, on the main thread.
        let size = picture.and_then(|view| view.image()).map(|image| unsafe { image.size() });
        let aspect = size.filter(|size| size.width > 0.0 && size.height > 0.0).map_or(0.0, |size| (size.width / size.height) as f32);
        push_zoom_input(ZoomInput::Shows { node: self.node(), aspect });
    }

    fn on_fingers(&self, recognizer: &UIGestureRecognizer) {
        let Some(view) = recognizer.view() else { return };
        let Some(at) = from_the_middle(recognizer, &view) else { return };
        let (ivars, own) = (self.ivars(), bit(recognizer));
        let was = ivars.active.get();
        let state = recognizer.state();
        let is_over = matches!(
            state,
            UIGestureRecognizerState::Ended | UIGestureRecognizerState::Cancelled | UIGestureRecognizerState::Failed
        );
        if state == UIGestureRecognizerState::Began {
            if was == 0 {
                self.tell_what_it_shows();
                push_zoom_input(ZoomInput::Moved(ZoomSample::at(self.node(), PanPhase::Began, at.x as f32, at.y as f32)));
            }
            ivars.active.set(was | own);
        } else if was & own == 0 {
            return;
        }
        let mut report = ZoomSample::at(self.node(), PanPhase::Changed, at.x as f32, at.y as f32);
        // Each reads what it adds and starts again from nothing.
        if let Some(pinch) = recognizer.downcast_ref::<UIPinchGestureRecognizer>() {
            report.scale_by = pinch.scale() as f32;
            pinch.setScale(1.0);
        } else if let Some(turn) = recognizer.downcast_ref::<UIRotationGestureRecognizer>() {
            report.turn_by = turn.rotation().to_degrees() as f32;
            turn.setRotation(0.0);
        }
        (report.dx, report.dy) = self.moved(recognizer, at, own, ivars.active.get());
        if is_over {
            ivars.active.set(ivars.active.get() & !own);
            if ivars.active.get() == 0 {
                report.phase = if state == UIGestureRecognizerState::Ended { PanPhase::Ended } else { PanPhase::Cancelled };
                if let Some(drag) = recognizer.downcast_ref::<UIPanGestureRecognizer>() {
                    let speed = drag.velocityInView(view.superview().as_deref());
                    (report.vx, report.vy) = (speed.x as f32, speed.y as f32);
                }
            }
        }
        push_zoom_input(ZoomInput::Moved(report));
    }

    /// How far the point between the fingers moved. One recognizer tells it for all: the first at it in the order of the bits.
    /// A finger that is added or lifted moves the point without anybody moving.
    fn moved(&self, recognizer: &UIGestureRecognizer, at: CGPoint, own: u8, active: u8) -> (f32, f32) {
        if own != active.isolate_lowest_one() {
            return (0.0, 0.0);
        }
        let now = Seen { touches: recognizer.numberOfTouches(), at };
        let last = self.ivars().seen.replace(now);
        if recognizer.state() == UIGestureRecognizerState::Began || last.touches != now.touches {
            return (0.0, 0.0);
        }
        ((at.x - last.at.x) as f32, (at.y - last.at.y) as f32)
    }
}

/// The recognizers a view got, with the target they report to. They do not keep the target, so it lives here.
pub(super) struct Attached {
    recognizers: Vec<Retained<UIGestureRecognizer>>,
    _target: Retained<AnyObject>,
}

impl Drop for Attached {
    fn drop(&mut self) {
        for recognizer in &self.recognizers {
            if let Some(view) = recognizer.view() {
                view.removeGestureRecognizer(recognizer);
            }
        }
    }
}

/// A view that two fingers zoom.
pub(super) struct Zoom {
    pub(super) config: ZoomMotionConfig,
    /// Whether the tree that is on the screen asked for it, and not only the one before.
    is_asked_for: bool,
    /// The view that offers the actions of a screen reader.
    view: Retained<UIView>,
    _attached: Attached,
}

impl Drop for Zoom {
    fn drop(&mut self) {
        self.view.setAccessibilityCustomActions(None, self.view.mtm());
    }
}

impl Zoom {
    /// Whether the recognizers there are the ones `config` needs.
    pub(super) fn hears_the_same(&self, config: &ZoomMotionConfig) -> bool {
        let needs = |config: &ZoomMotionConfig| (config.angles.is_empty(), config.double_tap.is_some());
        needs(&self.config) == needs(config) && self.config.actions == config.actions
    }

    pub(super) fn keep(&mut self, config: ZoomMotionConfig) {
        (self.config, self.is_asked_for) = (config, true);
    }

    pub(super) fn forget(&mut self) {
        self.is_asked_for = false;
    }

    pub(super) fn is_asked_for(&self) -> bool {
        self.is_asked_for
    }
}

/// Lets `view` be zoomed as `config` says.
pub(super) fn attach_zoom(view: &UIView, node: NodeId, config: ZoomMotionConfig, mtm: MainThreadMarker) -> Zoom {
    let target = ScionZoomTarget::new(view, node, mtm);
    let object: &AnyObject = target.as_ref();
    let action = Some(sel!(handleZoom:));
    let mut recognizers: Vec<Retained<UIGestureRecognizer>> = Vec::new();
    // SAFETY: `target` implements `handleZoom:` and is kept by what this returns, which takes the recognizers off first.
    unsafe {
        let drag = UIPanGestureRecognizer::initWithTarget_action(mtm.alloc(), Some(object), action);
        drag.setMaximumNumberOfTouches(2);
        recognizers.push(Retained::into_super(drag));
        recognizers.push(Retained::into_super(UIPinchGestureRecognizer::initWithTarget_action(mtm.alloc(), Some(object), action)));
        if !config.angles.is_empty() {
            recognizers.push(Retained::into_super(UIRotationGestureRecognizer::initWithTarget_action(mtm.alloc(), Some(object), action)));
        }
    }
    for recognizer in &recognizers {
        recognizer.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    }
    if config.double_tap.is_some() {
        // SAFETY: as above, for `handleDoubleTap:`.
        let double =
            unsafe { UITapGestureRecognizer::initWithTarget_action(mtm.alloc(), Some(object), Some(sel!(handleDoubleTap:))) };
        double.setNumberOfTapsRequired(2);
        double.setDelegate(Some(ProtocolObject::from_ref(&*target)));
        recognizers.push(Retained::into_super(double));
    }
    let action = |name: &str, does| {
        // SAFETY: `target` implements both and is kept by what this returns, which takes the actions off first.
        unsafe { UIAccessibilityCustomAction::initWithName_target_selector(mtm.alloc(), &NSString::from_str(name), Some(object), does) }
    };
    let (closer, further) = &config.actions;
    let actions = NSArray::from_retained_slice(&[action(closer, sel!(goCloser:)), action(further, sel!(goBack:))]);
    view.setAccessibilityCustomActions(Some(&actions), mtm);
    let attached = attach(view, recognizers, Retained::into_super(Retained::into_super(target)));
    Zoom { config, is_asked_for: true, view: view.retain(), _attached: attached }
}

fn attach(view: &UIView, recognizers: Vec<Retained<UIGestureRecognizer>>, target: Retained<AnyObject>) -> Attached {
    view.setUserInteractionEnabled(true);
    for recognizer in &recognizers {
        view.addGestureRecognizer(recognizer);
    }
    Attached { recognizers, _target: target }
}

pub struct LiftIvars {
    node: u64,
    from: Cell<CGPoint>,
    speed: RefCell<VelocityTracker>,
}

define_class!(
    /// Hears a finger that rests on a view and then drags it.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionLiftTarget"]
    #[ivars = LiftIvars]
    pub struct ScionLiftTarget;

    unsafe impl NSObjectProtocol for ScionLiftTarget {}

    impl ScionLiftTarget {
        #[unsafe(method(handleLift:))]
        fn handle_lift(&self, sender: Option<&AnyObject>) {
            let Some(press) = sender.and_then(|sender| sender.downcast_ref::<UILongPressGestureRecognizer>()) else { return };
            let ivars = self.ivars();
            // In the window, because the list the view is in may scroll under the finger.
            let (at, time) = (press.locationInView(None), objc2_quartz_core::CACurrentMediaTime());
            let phase = match press.state() {
                UIGestureRecognizerState::Began => {
                    ivars.from.set(at);
                    ivars.speed.borrow_mut().reset();
                    super::play_haptic(HapticStyle::Medium, MainThreadMarker::from(self));
                    if let Some(view) = press.view() {
                        raise(&view);
                    }
                    super::motion::PanPhase::Began
                }
                UIGestureRecognizerState::Changed => super::motion::PanPhase::Changed,
                UIGestureRecognizerState::Ended => super::motion::PanPhase::Ended,
                UIGestureRecognizerState::Cancelled | UIGestureRecognizerState::Failed => super::motion::PanPhase::Cancelled,
                _ => return,
            };
            ivars.speed.borrow_mut().add(time, at.x as f32, at.y as f32);
            let (vx, vy) = ivars.speed.borrow().velocity();
            let from = ivars.from.get();
            push_pan_sample(super::motion::PanSample {
                node: ivars.node,
                phase,
                tx: (at.x - from.x) as f32,
                ty: (at.y - from.y) as f32,
                vx,
                vy,
            });
        }
    }
);

/// Draws `view` over the views beside it, and keeps it there: on its way back it still passes over them.
fn raise(view: &UIView) {
    for beside in view.superview().iter().flat_map(|parent| parent.subviews().to_vec()) {
        beside.layer().setZPosition(0.0);
    }
    view.layer().setZPosition(1.0);
}

/// Lets `view` be dragged once a finger has rested on it.
pub(super) fn attach_lift(view: &UIView, node: NodeId, mtm: MainThreadMarker) -> Attached {
    let ivars = LiftIvars { node: node_id_to_u64(node), from: Cell::new(CGPoint::ZERO), speed: RefCell::new(VelocityTracker::default()) };
    let this = mtm.alloc::<ScionLiftTarget>().set_ivars(ivars);
    // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
    let target: Retained<ScionLiftTarget> = unsafe { msg_send![super(this), init] };
    // SAFETY: `target` implements `handleLift:` and is kept by what this returns, which takes the recognizer off first.
    let press =
        unsafe { UILongPressGestureRecognizer::initWithTarget_action(mtm.alloc(), Some(target.as_ref()), Some(sel!(handleLift:))) };
    press.setMinimumPressDuration(0.35);
    attach(view, vec![Retained::into_super(press)], Retained::into_super(Retained::into_super(target)))
}
