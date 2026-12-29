//! Native sliders, switches and spinners, and what VoiceOver says about the ones an app draws.
//!
//! UIKit owns how a control looks, moves and is announced. [`MutationOp::SetControl`] gives it its
//! range, state and colors, and [`EventPayload::Value`] reports where a person moved it.
//!
//! [`MutationOp::SetControl`]: scion_core::MutationOp::SetControl

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect};
use objc2_foundation::NSString;
use objc2_ui_kit::{
    NSObjectUIAccessibility, NSObjectUIAccessibilityContainer, UIAccessibilityContainerType,
    UIAccessibilityExpandedStatus, UIAccessibilityTraitButton, UIAccessibilityTraitHeader,
    UIAccessibilityTraitImage, UIAccessibilityTraitLink, UIAccessibilityTraitNotEnabled,
    UIAccessibilityTraitSelected, UIAccessibilityTraitStaticText, UIAccessibilityTraits,
    UIActivityIndicatorView, UIActivityIndicatorViewStyle, UIColor, UIControl, UIControlEvents,
    UIEvent, UIResponder, UISlider, UISwitch, UIView,
};
use scion_core::{A11yRole, A11yState, A11yTree, ControlStyle, EventPayload, HandlerId, HapticStyle, NodeId, WidgetKind};

use super::{IosMounter, play_haptic, uicolor_from_rgba};
use crate::app::enqueue_event_and_flush;
use crate::common::{IosA11yContainer, IosA11yNode, nudged};
use crate::spoken::{Announced, opened};

/// `UIAccessibilityTraitToggleButton`. The constant is only exported from iOS 17, where linking to
/// it would keep an app from starting on iOS 16; `UISwitch` has had the trait for longer.
const TOGGLE_BUTTON: UIAccessibilityTraits = 1 << 53;

/// A spinner whose shorter side is at least this takes the large style (37 points instead of 20).
const LARGE_SPINNER: CGFloat = 30.0;

define_class!(
    /// A `Slider` node's view. VoiceOver moves a `UISlider` by a tenth of its range, which one with
    /// larger steps would snap back from: this one moves by a step or more.
    #[unsafe(super(UISlider, UIControl, UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionSlider"]
    #[ivars = Cell<ControlStyle>]
    pub(crate) struct ScionSlider;

    unsafe impl NSObjectProtocol for ScionSlider {}

    impl ScionSlider {
        #[unsafe(method(accessibilityIncrement))]
        fn accessibility_increment(&self) {
            self.nudge(true);
        }

        #[unsafe(method(accessibilityDecrement))]
        fn accessibility_decrement(&self) {
            self.nudge(false);
        }
    }
);

impl ScionSlider {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(Cell::new(ControlStyle::default()));
        // SAFETY: `initWithFrame:` is `UIView`'s designated initializer.
        unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] }
    }

    fn nudge(&self, up: bool) {
        let to = nudged(&self.ivars().get(), self.value(), up);
        if to != self.value() {
            self.setValue_animated(to, true);
            self.sendActionsForControlEvents(UIControlEvents::ValueChanged);
        }
    }
}

/// The height and width a finger needs.
const FINGER: CGFloat = 44.0;

define_class!(
    /// A `Switch` node's view: a `UISwitch`, which is lower than a finger, with room around it.
    #[unsafe(super(UISwitch, UIControl, UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionSwitch"]
    pub(crate) struct ScionSwitch;

    unsafe impl NSObjectProtocol for ScionSwitch {}

    impl ScionSwitch {
        #[unsafe(method(pointInside:withEvent:))]
        fn point_inside(&self, point: CGPoint, _event: Option<&UIEvent>) -> bool {
            let size = self.bounds().size;
            let within = |at: CGFloat, side: CGFloat| {
                let room = ((FINGER - side) / 2.0).max(0.0);
                at >= -room && at < side + room
            };
            within(point.x, size.width) && within(point.y, size.height)
        }
    }
);

/// Instance variables stored inside [`ScionControlTarget`].
#[derive(Default)]
pub(crate) struct ControlIvars {
    handler: Cell<Option<HandlerId>>,
    haptic: Cell<Option<HapticStyle>>,
    /// What the control was last given or moved to.
    style: Cell<ControlStyle>,
}

define_class!(
    /// Receives the moves of one slider or switch and reports each new value once.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionControlTarget"]
    #[ivars = ControlIvars]
    pub(crate) struct ScionControlTarget;

    unsafe impl NSObjectProtocol for ScionControlTarget {}

    impl ScionControlTarget {
        #[unsafe(method(handleValueChanged:))]
        fn handle_value_changed(&self, sender: Option<&AnyObject>) {
            let Some(sender) = sender else { return };
            let style = self.ivars().style.get();
            let value = if let Some(slider) = sender.downcast_ref::<UISlider>() {
                let value = style.snap(slider.value());
                if value != slider.value() {
                    slider.setValue(value);
                }
                value
            } else if let Some(switch) = sender.downcast_ref::<UISwitch>() {
                f32::from(u8::from(switch.isOn()))
            } else {
                return;
            };
            // A drag moves many times within one step.
            if value == style.value {
                return;
            }
            self.ivars().style.set(ControlStyle { value, ..style });
            // A switch plays its own.
            if style.step > 0.0
                && let Some(haptic) = self.ivars().haptic.get()
            {
                play_haptic(haptic, MainThreadMarker::from(self));
            }
            if let Some(handler) = self.ivars().handler.get() {
                enqueue_event_and_flush(handler, EventPayload::Value(value));
            }
        }
    }
);

impl ScionControlTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ControlIvars::default());
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }

    /// Reports to `handler` from now on, with `haptic` at each step of a slider.
    pub(super) fn bind(&self, handler: HandlerId, haptic: Option<HapticStyle>) {
        self.ivars().handler.set(Some(handler));
        self.ivars().haptic.set(haptic);
    }
}

/// What the app says about a node, and what its view was given for it.
#[derive(Default)]
pub(super) struct Spoken {
    role: A11yRole,
    disabled: bool,
    has_label: bool,
    tree: A11yTree,
    state: A11yState,
    /// Traits set here, to be taken off again without touching UIKit's own.
    traits: UIAccessibilityTraits,
    valued: bool,
}

/// A color of the app's, or `None` for UIKit's own.
fn tint(rgba: u32) -> Option<Retained<UIColor>> {
    (rgba != 0).then(|| uicolor_from_rgba(rgba))
}

/// Gives a spinner the style that fits `shorter`, the shorter side of its frame.
pub(super) fn fit_spinner(spinner: &UIActivityIndicatorView, shorter: CGFloat) {
    let style = if shorter >= LARGE_SPINNER {
        UIActivityIndicatorViewStyle::Large
    } else {
        UIActivityIndicatorViewStyle::Medium
    };
    if spinner.activityIndicatorViewStyle() != style {
        // A new style brings its own color.
        let color = spinner.color();
        spinner.setActivityIndicatorViewStyle(style);
        // SAFETY: the spinner's own color, given back to it.
        unsafe { spinner.setColor(color.as_deref()) };
    }
}

impl IosMounter {
    pub(super) fn create_slider(&mut self, id: NodeId) -> Retained<UIView> {
        let slider = ScionSlider::new(self.mtm);
        self.receive_moves(id, &slider);
        slider.into_super().into_super().into_super()
    }

    pub(super) fn create_switch(&mut self, id: NodeId) -> Retained<UIView> {
        // SAFETY: `initWithFrame:` is `UIView`'s designated initializer; the class has no ivars.
        let switch: Retained<ScionSwitch> =
            unsafe { msg_send![self.mtm.alloc::<ScionSwitch>(), initWithFrame: CGRect::ZERO] };
        self.receive_moves(id, &switch);
        switch.into_super().into_super().into_super()
    }

    pub(super) fn create_spinner(&self) -> Retained<UIView> {
        let spinner = UIActivityIndicatorView::initWithActivityIndicatorStyle(
            self.mtm.alloc(),
            UIActivityIndicatorViewStyle::Medium,
        );
        spinner.startAnimating();
        spinner.into_super()
    }

    fn receive_moves(&mut self, id: NodeId, control: &UIControl) {
        let target = ScionControlTarget::new(self.mtm);
        // SAFETY: `target` implements the selector and stays in `self.controls` until
        // `release_targets` takes it off the control.
        unsafe {
            control.addTarget_action_forControlEvents(
                Some(target.as_ref()),
                sel!(handleValueChanged:),
                UIControlEvents::ValueChanged,
            );
        }
        self.controls.insert(id, target);
    }

    pub(super) fn set_control(&mut self, id: NodeId, style: ControlStyle) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        if let Some(spinner) = view.downcast_ref::<UIActivityIndicatorView>() {
            // SAFETY: the property is `null_resettable`: `None` is UIKit's own color.
            unsafe { spinner.setColor(tint(style.active_rgba).as_deref()) };
            return;
        }
        let (Some(control), Some(target)) = (view.downcast_ref::<UIControl>(), self.controls.get(&id)) else {
            return;
        };
        let was = target.ivars().style.replace(style);
        if let Some(slider) = view.downcast_ref::<ScionSlider>() {
            slider.ivars().set(style);
            // The range first: UIKit keeps the value inside it.
            if (style.min, style.max) != (was.min, was.max) {
                slider.setMinimumValue(style.min);
                slider.setMaximumValue(style.max);
            }
            if slider.value() != style.value {
                slider.setValue(style.value);
            }
            if style.active_rgba != was.active_rgba {
                slider.setMinimumTrackTintColor(tint(style.active_rgba).as_deref());
            }
            if style.track_rgba != was.track_rgba {
                slider.setMaximumTrackTintColor(tint(style.track_rgba).as_deref());
            }
            if style.thumb_rgba != was.thumb_rgba {
                slider.setThumbTintColor(tint(style.thumb_rgba).as_deref());
            }
        } else if let Some(switch) = view.downcast_ref::<UISwitch>() {
            if style.active_rgba != was.active_rgba {
                switch.setOnTintColor(tint(style.active_rgba).as_deref());
            }
            if style.track_rgba != was.track_rgba {
                // UIKit has no color for a switch that is off: it veils what is behind it.
                switch.setBackgroundColor(tint(style.track_rgba).as_deref());
                switch.layer().setCornerRadius(switch.bounds().size.height / 2.0);
            }
            if style.thumb_rgba != was.thumb_rgba {
                switch.setThumbTintColor(tint(style.thumb_rgba).as_deref());
            }
            if switch.isOn() != style.is_on() {
                if self.applied_frames.borrow().contains_key(&id) {
                    self.pending_switches.push((switch.retain(), style.is_on()));
                } else {
                    switch.setOn(style.is_on());
                }
            }
        }
        if control.isEnabled() != style.enabled {
            control.setEnabled(style.enabled);
            self.speak(id);
        }
    }

    /// Turns the switches the app turned in the last batch of ops. They slide as under a finger,
    /// which they would not while the batch is applied: that runs with animations off.
    pub(super) fn turn_switches(&mut self) {
        for (switch, on) in self.pending_switches.drain(..) {
            switch.setOn_animated(on, true);
        }
    }

    pub(super) fn set_a11y_role(&mut self, id: NodeId, role: A11yRole, disabled: bool, has_label: bool) {
        let spoken = self.spoken.entry(id).or_default();
        spoken.role = role;
        spoken.disabled = disabled;
        spoken.has_label = has_label;
        self.apply_a11y_structure(id);
        self.speak(id);
    }

    pub(super) fn set_a11y_tree(&mut self, id: NodeId, tree: A11yTree) {
        let spoken = self.spoken.entry(id).or_default();
        let was_modal = spoken.tree == A11yTree::Modal;
        spoken.tree = tree;
        self.apply_a11y_structure(id);
        if tree == A11yTree::Modal && !was_modal && self.last_hidden.get(&id).copied() != Some(true) {
            self.pending_modal_announcement = Some(Some(id));
        }
    }

    pub(super) fn is_a11y_modal(&self, id: NodeId) -> bool {
        self.overlays.contains(&id)
            || self.spoken.get(&id).is_some_and(|s| s.tree == A11yTree::Modal)
    }

    pub(super) fn apply_a11y_structure(&self, id: NodeId) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        let kind = self.kinds.get(&id).copied().unwrap_or(WidgetKind::View);
        let is_overlay = self.overlays.contains(&id);
        let (role, tree, has_label) = self
            .spoken
            .get(&id)
            .map(|s| (s.role, s.tree, s.has_label))
            .unwrap_or((A11yRole::None, A11yTree::Auto, false));
        // `.a11y_group()` asks for one element; without it a page or a map stays open.
        let resolved = match IosA11yNode::resolve(kind, role, tree, is_overlay, has_label) {
            grouped if tree == A11yTree::Group => grouped,
            node => opened(kind, node, has_label),
        };
        view.setAccessibilityElementsHidden(resolved.elements_hidden, self.mtm);
        view.setIsAccessibilityElement(resolved.is_element, self.mtm);
        view.setAccessibilityViewIsModal(resolved.is_modal, self.mtm);
        let container_type = match resolved.container {
            IosA11yContainer::None => UIAccessibilityContainerType::None,
            IosA11yContainer::SemanticGroup => UIAccessibilityContainerType::SemanticGroup,
            IosA11yContainer::List => UIAccessibilityContainerType::List,
        };
        view.setAccessibilityContainerType(container_type, self.mtm);
    }

    pub(super) fn set_a11y_state(&mut self, id: NodeId, state: &A11yState) {
        let was = std::mem::replace(&mut self.spoken.entry(id).or_default().state, state.clone());
        if let Some(view) = self.views.get(&id)
            && was.expanded != state.expanded
            // From iOS 18.
            && view.respondsToSelector(sel!(setAccessibilityExpandedStatus:))
        {
            let status = match state.expanded {
                None => UIAccessibilityExpandedStatus::Unsupported,
                Some(true) => UIAccessibilityExpandedStatus::Expanded,
                Some(false) => UIAccessibilityExpandedStatus::Collapsed,
            };
            view.setAccessibilityExpandedStatus(status, self.mtm);
        }
        self.speak(id);
    }

    /// Gives `id`'s view the traits and value of what the app said about it. A view is only written
    /// to when that changes something: UIKit works out its own controls' traits until they are set.
    fn speak(&mut self, id: NodeId) {
        let (Some(view), Some(spoken)) = (self.views.get(&id), self.spoken.get_mut(&id)) else {
            return;
        };
        let kind = self.kinds.get(&id).copied().unwrap_or(WidgetKind::View);
        let said = Announced::of(kind, spoken.role, &spoken.state);
        // SAFETY: the traits are immutable UIKit constants.
        let (role, selected, not_enabled) = unsafe {
            let role = match said.role {
                A11yRole::Button | A11yRole::Tab | A11yRole::Switch | A11yRole::Checkbox | A11yRole::Radio => {
                    UIAccessibilityTraitButton
                }
                A11yRole::Header => UIAccessibilityTraitHeader,
                A11yRole::Text => UIAccessibilityTraitStaticText,
                A11yRole::Image => UIAccessibilityTraitImage,
                A11yRole::Link => UIAccessibilityTraitLink,
                // UIKit has no trait for these.
                A11yRole::None | A11yRole::Input | A11yRole::List | A11yRole::Alert | A11yRole::Slider => 0,
            };
            (role, UIAccessibilityTraitSelected, UIAccessibilityTraitNotEnabled)
        };
        let mut traits = role;
        if said.toggle {
            traits |= TOGGLE_BUTTON;
        }
        if said.selected {
            traits |= selected;
        }
        if spoken.disabled || view.downcast_ref::<UIControl>().is_some_and(|control| !control.isEnabled()) {
            traits |= not_enabled;
        }
        let current = view.accessibilityTraits(self.mtm);
        // A role takes the place of what the view is. Without one it stays what UIKit made it:
        // VoiceOver would no longer announce a text field as one.
        let own = if role == 0 { current & !spoken.traits } else { 0 };
        if own | traits != current {
            view.setAccessibilityTraits(own | traits, self.mtm);
        }
        spoken.traits = traits;

        // One that UIKit works out itself is written over only while the app has words for it.
        let valued = said.value.is_some();
        if valued || spoken.valued {
            view.setAccessibilityValue(said.value.map(NSString::from_str).as_deref(), self.mtm);
        }
        spoken.valued = valued;
    }
}
