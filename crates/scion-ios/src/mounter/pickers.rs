//! The controls of UIKit's that a `scion:native:*` request shows in place: a select, day and time pickers, a
//! calendar, a segmented control and a stepper. What they show is decided in [`crate::choices`].

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSDate, NSObject, NSString, NSTimeZone};
use objc2_ui_kit::{
    NSDirectionalRectEdge, NSLineBreakMode, NSObjectUIAccessibility, NSObjectUIAccessibilityContainer,
    UIAccessibilityContainerType, UIAction, UIButton, UIButtonConfiguration,
    UIButtonConfigurationSize, UIControl, UIControlContentHorizontalAlignment, UIControlEvents, UIDatePicker,
    UIDatePickerMode, UIDatePickerStyle, UIImage, UIImageSymbolConfiguration, UIImageSymbolScale, UIMenu,
    UIMenuElement, UIMenuElementAttributes, UIMenuElementState, UIMenuOptions, UISegmentedControl,
    UISemanticContentAttribute, UIStepper,
};
use scion_core::native::{self, NativeModel};
use scion_core::{ControlStyle, EventPayload, HandlerId, NodeId, Runtime};

use super::{IosMounter, uicolor_from_rgba};
use crate::app::{enqueue_event_and_flush, flush_soon};
use crate::choices::{
    Choice, Content, Control, at_the_end, day_of_moment, day_range, moment_of_day, moment_of_time, time_of_moment,
};
use crate::navigation::{Request, selected, taps};

#[derive(Default)]
pub(super) struct PickIvars {
    /// The handler of each choice, as the app last built them.
    pub(super) taps: RefCell<Vec<Option<HandlerId>>>,
    /// The handler of the value.
    value: Cell<Option<HandlerId>>,
    /// The handler that hears `0.0` when the user closes what this belongs to, and `1.0` when it opens.
    pub(super) open: Cell<Option<HandlerId>>,
    /// Whether what this belongs to has left the screen.
    pub(super) gone: Cell<bool>,
    /// Whether the user has chosen since it opened: closing is then not reported as well.
    pub(super) picked: Cell<bool>,
    control: Cell<Option<Control>>,
}

define_class!(
    /// Hears from UIKit what the user chose, and tells the handler the app has for it now. A choice is named
    /// by its place among the request's items.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionPickTarget"]
    #[ivars = PickIvars]
    pub(super) struct ScionPickTarget;

    unsafe impl NSObjectProtocol for ScionPickTarget {}

    impl ScionPickTarget {
        #[unsafe(method(valueChanged:))]
        fn value_changed(&self, sender: &AnyObject) {
            if let Some(segments) = sender.downcast_ref::<UISegmentedControl>() {
                return self.pick(usize::try_from(segments.selectedSegmentIndex()).ok());
            }
            let value = if let Some(stepper) = sender.downcast_ref::<UIStepper>() {
                stepper.value() as f32
            } else if let Some(picker) = sender.downcast_ref::<UIDatePicker>() {
                let moment = picker.date().timeIntervalSince1970();
                if self.ivars().control.get() == Some(Control::Time) { time_of_moment(moment) } else { day_of_moment(moment) }
            } else {
                return;
            };
            match self.ivars().value.get() {
                Some(handler) => enqueue_event_and_flush(handler, EventPayload::Value(value)),
                None => flush_soon(),
            }
        }
    }
);

impl ScionPickTarget {
    pub(super) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(PickIvars::default());
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }

    /// Runs the handler of a choice. The flush after it shows what the app made of it, and so does the one
    /// that is asked for where there is no handler.
    pub(super) fn pick(&self, index: Option<usize>) {
        self.ivars().picked.set(true);
        let tap = index.and_then(|index| self.ivars().taps.borrow().get(index).copied().flatten());
        match tap {
            Some(tap) => enqueue_event_and_flush(tap, EventPayload::Click),
            None => flush_soon(),
        }
    }

    /// Takes the handlers of `model`.
    pub(super) fn hear(&self, model: &NativeModel) {
        self.ivars().taps.replace(taps(model));
        self.ivars().value.set(model.value.as_ref().and_then(|(_, handler)| *handler));
        self.ivars().open.set(model.open.and_then(|(_, handler)| handler));
    }
}

/// The system symbol called `name`, if there is one.
pub(super) fn symbol(name: &str) -> Option<Retained<UIImage>> {
    UIImage::systemImageNamed(&NSString::from_str(name))
}

fn action(index: usize, choice: &Choice, chosen: bool, target: &Retained<ScionPickTarget>) -> Retained<UIMenuElement> {
    let mtm = target.mtm();
    let picked = target.clone();
    // The action keeps the target, and the target keeps nothing of UIKit's: there is no circle.
    let run = RcBlock::new(move |_: NonNull<UIAction>| picked.pick(Some(index)));
    let image = choice.symbol.as_deref().and_then(symbol);
    // SAFETY: the block takes the action, as it should, and UIKit copies it.
    let action = unsafe {
        UIAction::actionWithTitle_image_identifier_handler(
            &NSString::from_str(&choice.label),
            image.as_deref(),
            None,
            RcBlock::as_ptr(&run),
            mtm,
        )
    };
    let mut attributes = UIMenuElementAttributes::empty();
    if choice.destructive {
        attributes |= UIMenuElementAttributes::Destructive;
    }
    if !choice.enabled {
        attributes |= UIMenuElementAttributes::Disabled;
    }
    action.setAttributes(attributes);
    action.setState(if chosen { UIMenuElementState::On } else { UIMenuElementState::Off });
    if choice.spoken != choice.label {
        action.setAccessibilityLabel(Some(&NSString::from_str(&choice.spoken)), mtm);
    }
    action.into_super()
}

/// A menu of `content`'s choices, with a divider between its groups.
pub(super) fn menu(content: &Content, chosen: Option<usize>, target: &Retained<ScionPickTarget>, options: UIMenuOptions) -> Retained<UIMenu> {
    let mtm = target.mtm();
    let titled = |options, children: &[Retained<UIMenuElement>]| {
        let children = NSArray::from_retained_slice(children);
        UIMenu::menuWithTitle_image_identifier_options_children(&NSString::new(), None, None, options, &children, mtm)
    };
    let groups: Vec<Vec<_>> = content
        .groups()
        .into_iter()
        .map(|group| group.map(|i| action(i, &content.choices[i], chosen == Some(i), target)).collect())
        .collect();
    match &groups[..] {
        [] => titled(options, &[]),
        [only] => titled(options, only),
        several => {
            let inline: Vec<Retained<UIMenuElement>> =
                several.iter().map(|group| titled(UIMenuOptions::DisplayInline, group).into_super()).collect();
            titled(options, &inline)
        }
    }
}

enum Shown {
    Select(Retained<UIButton>),
    Picker(Retained<UIDatePicker>),
    Segmented(Retained<UISegmentedControl>),
    Stepper(Retained<UIStepper>),
}

pub(super) struct MountedControl {
    kind: Control,
    view: Shown,
    target: Retained<ScionPickTarget>,
    content: Option<Content>,
    /// What a select says is chosen. The other controls are asked.
    chosen: Option<usize>,
}

impl MountedControl {
    fn new(kind: Control, mtm: MainThreadMarker) -> Self {
        let target = ScionPickTarget::new(mtm);
        target.ivars().control.set(Some(kind));
        let picker = |mode, style| {
            let picker = UIDatePicker::new(mtm);
            picker.setDatePickerMode(mode);
            picker.setPreferredDatePickerStyle(style);
            // A `CalendarDate` is a day on a calendar and no moment: see `choices::moment_of_day`.
            picker.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));
            Shown::Picker(picker)
        };
        let view = match kind {
            Control::Select => {
                let button = UIButton::new(mtm);
                button.setShowsMenuAsPrimaryAction(true);
                button.setContentHorizontalAlignment(UIControlContentHorizontalAlignment::Trailing);
                Shown::Select(button)
            }
            Control::Date => picker(UIDatePickerMode::Date, UIDatePickerStyle::Compact),
            Control::Time => picker(UIDatePickerMode::Time, UIDatePickerStyle::Compact),
            Control::Calendar => picker(UIDatePickerMode::Date, UIDatePickerStyle::Inline),
            Control::Segmented => Shown::Segmented(UISegmentedControl::new(mtm)),
            Control::Stepper => Shown::Stepper(UIStepper::new(mtm)),
        };
        let mounted = Self { kind, view, target, content: None, chosen: None };
        if kind != Control::Select {
            // SAFETY: the target implements the selector, and [`Self::detach`] takes it off again.
            unsafe {
                mounted.control().addTarget_action_forControlEvents(
                    Some(mounted.target.as_ref()),
                    sel!(valueChanged:),
                    UIControlEvents::ValueChanged,
                );
            }
        }
        mounted
    }

    fn control(&self) -> &UIControl {
        match &self.view {
            Shown::Select(button) => button,
            Shown::Picker(picker) => picker,
            Shown::Segmented(segments) => segments,
            Shown::Stepper(stepper) => stepper,
        }
    }

    /// Brings the control in line with `model`.
    fn show(&mut self, model: &NativeModel, mtm: MainThreadMarker) {
        self.target.hear(model);
        let content = Content::of(model);
        let rebuild = self.content.as_ref() != Some(&content);
        if rebuild {
            self.rebuild(&content, mtm);
        }
        let chosen = selected(model);
        match &self.view {
            Shown::Select(button) => {
                // UIKit ticks what the user picks before it says so, and cannot be asked what is ticked.
                let touched = self.target.ivars().picked.take();
                if rebuild || touched || self.chosen != chosen {
                    say(button, &content, chosen, mtm);
                    button.setMenu(Some(&menu(&content, chosen, &self.target, UIMenuOptions::SingleSelection)));
                    self.chosen = chosen;
                }
            }
            Shown::Segmented(segments) => {
                /// `UISegmentedControlNoSegment`.
                const NONE: isize = -1;
                let wanted = chosen.and_then(|chosen| isize::try_from(chosen).ok()).unwrap_or(NONE);
                if segments.selectedSegmentIndex() != wanted {
                    segments.setSelectedSegmentIndex(wanted);
                }
            }
            Shown::Picker(picker) => {
                if let Some((ControlStyle { value, .. }, _)) = model.value {
                    let shown = picker.date().timeIntervalSince1970();
                    let (shown, moment) = if self.kind == Control::Time {
                        (time_of_moment(shown), moment_of_time(value))
                    } else {
                        (day_of_moment(shown), moment_of_day(value))
                    };
                    if shown != value || rebuild {
                        picker.setDate(&NSDate::dateWithTimeIntervalSince1970(moment));
                    }
                }
            }
            Shown::Stepper(stepper) => {
                if let Some((ControlStyle { value, .. }, _)) = model.value {
                    if stepper.value() != f64::from(value) {
                        stepper.setValue(value.into());
                    }
                    let says = NSString::from_str(&value.to_string());
                    stepper.setAccessibilityValue(Some(&says), mtm);
                }
            }
        }
        self.content = Some(content);
    }

    fn rebuild(&self, content: &Content, mtm: MainThreadMarker) {
        let control = self.control();
        if control.isEnabled() != content.enabled {
            control.setEnabled(content.enabled);
        }
        control.setAccessibilityLabel(content.label.as_deref().map(NSString::from_str).as_deref(), mtm);
        if self.kind != Control::Select {
            // They are made of elements that say their own part. The name is that of the group.
            control.setAccessibilityContainerType(UIAccessibilityContainerType::SemanticGroup, mtm);
        }
        control.setAccessibilityHint(content.hint.as_deref().map(NSString::from_str).as_deref(), mtm);
        let tint = content.tint.map(uicolor_from_rgba);
        match &self.view {
            Shown::Select(_) => {}
            Shown::Segmented(segments) => {
                segments.removeAllSegments();
                for (i, choice) in content.choices.iter().enumerate() {
                    segments.insertSegmentWithTitle_atIndex_animated(Some(&NSString::from_str(&choice.label)), i, false);
                    segments.setEnabled_forSegmentAtIndex(choice.enabled, i);
                }
            }
            Shown::Picker(picker) => {
                // SAFETY: a live colour, or none for the system's.
                unsafe { picker.setTintColor(tint.as_deref()) };
                if let Some((min, max)) = content.range.filter(|_| self.kind != Control::Time) {
                    let (first, last) = day_range(min, max);
                    picker.setMinimumDate(Some(&NSDate::dateWithTimeIntervalSince1970(first)));
                    picker.setMaximumDate(Some(&NSDate::dateWithTimeIntervalSince1970(last)));
                }
            }
            Shown::Stepper(stepper) => {
                if let Some((min, max)) = content.range {
                    // Lowest first would raise the highest with it, and the value too.
                    stepper.setMaximumValue(max.into());
                    stepper.setMinimumValue(min.into());
                }
            }
        }
    }

    /// Where the control goes in a box of this size.
    fn place(&self, size: CGSize, rtl: bool) {
        let whole = CGRect::new(CGPoint::ZERO, size);
        let control = self.control();
        let frame = match self.kind {
            Control::Segmented | Control::Calendar => whole,
            Control::Select | Control::Date | Control::Time | Control::Stepper => {
                let own = control.sizeThatFits(size);
                // A select is as high as the row, so that a finger finds it.
                let height = if self.kind == Control::Select { size.height } else { own.height };
                let at = at_the_end(
                    (size.width as f32, size.height as f32),
                    (own.width.ceil() as f32, height as f32),
                    rtl,
                );
                CGRect::new(CGPoint::new(at.x.into(), at.y.into()), CGSize::new(at.width.into(), at.height.into()))
            }
        };
        if control.frame() != frame {
            control.setFrame(frame);
        }
    }

    pub(super) fn detach(self) {
        // SAFETY: a live target; no action takes all of its actions off.
        unsafe {
            self.control().removeTarget_action_forControlEvents(Some(self.target.as_ref()), None, UIControlEvents::AllEvents);
        }
        self.target.ivars().taps.borrow_mut().clear();
        // The choice being handled may be what removes the control: let its action return first.
        let _ = Retained::autorelease_ptr(self.target);
    }
}

/// Has a select say its choice, in the accent, with the two chevrons that mean that there are more.
fn say(button: &UIButton, content: &Content, chosen: Option<usize>, mtm: MainThreadMarker) {
    let choice = chosen.and_then(|chosen| content.choices.get(chosen));
    let title = NSString::from_str(choice.map_or("", |choice| &choice.label));
    let look = UIButtonConfiguration::plainButtonConfiguration(mtm);
    look.setTitle(Some(&title));
    look.setTitleLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    look.setImage(symbol("chevron.up.chevron.down").as_deref());
    look.setPreferredSymbolConfigurationForImage(Some(&UIImageSymbolConfiguration::configurationWithScale(
        UIImageSymbolScale::Small,
    )));
    look.setImagePlacement(NSDirectionalRectEdge::Trailing);
    look.setImagePadding(4.0);
    look.setButtonSize(UIButtonConfigurationSize::Medium);
    let mut room = look.contentInsets();
    // It ends where the row ends.
    room.trailing = 0.0;
    look.setContentInsets(room);
    look.setBaseForegroundColor(content.tint.map(uicolor_from_rgba).as_deref());
    button.setConfiguration(Some(&look));
    let spoken = NSString::from_str(choice.map_or("", |choice| &choice.spoken));
    button.setAccessibilityValue(Some(&spoken), mtm);
}

impl IosMounter {
    /// Brings every control in line with what the arena says now.
    pub(super) fn settle_controls(&mut self, runtime: &Runtime) {
        let rtl = runtime.viewport().direction.is_rtl();
        for &(id, request) in &self.native.requests {
            let Request::Control(kind) = request else { continue };
            let (Some(model), Some(container)) = (native::read(runtime, id), self.views.get(&id)) else { continue };
            let mounted = self.native.controls.entry(id).or_insert_with(|| {
                let mounted = MountedControl::new(kind, self.mtm);
                if rtl {
                    mounted.control().setSemanticContentAttribute(UISemanticContentAttribute::ForceRightToLeft);
                }
                container.addSubview(mounted.control());
                mounted
            });
            mounted.show(&model, self.mtm);
            mounted.place(container.bounds().size, rtl);
        }
    }

    pub(super) fn forget_control(&mut self, id: NodeId) {
        if let Some(mounted) = self.native.controls.remove(&id) {
            mounted.detach();
        }
    }
}
