//! `scion:native:alert` and `scion:native:action-sheet`: a `UIAlertController`, one at a time.
//!
//! UIKit has taken it off the screen when it runs the action of a button. So a choice is only reported, and
//! the app's answer decides whether the dialog stays away or comes again.

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::DefinedClass;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIAlertAction, UIAlertActionStyle, UIAlertController, UIAlertControllerStyle,
    UIPopoverArrowDirection, UITraitEnvironment, UIUserInterfaceIdiom, UIUserInterfaceStyle,
    UIViewController,
};
use scion_core::native::{self, NativeModel};
use scion_core::{EventPayload, NodeId, Runtime};

use super::native::set_appearance;
use super::pickers::ScionPickTarget;
use super::{IosMounter, uicolor_from_rgba, user_interface_style};
use crate::app::{enqueue_event_and_flush, flush_soon, log_unsupported_once};
use crate::choices::{Content, Dialog, anchor, main_choice, wants_dialog};
use crate::navigation::{Request, Sheet, SheetStep};

/// The dialog on screen.
pub(super) struct Talk {
    id: NodeId,
    controller: Retained<UIAlertController>,
    target: Retained<ScionPickTarget>,
}

impl Talk {
    /// Shows the dialog light or dark.
    pub(super) fn wear(&self, style: UIUserInterfaceStyle) {
        set_appearance(&self.controller, style);
    }
}

fn text(text: Option<&str>) -> Option<Retained<NSString>> {
    text.map(NSString::from_str)
}

impl IosMounter {
    pub(super) fn settle_dialogs(&mut self, runtime: &Runtime) {
        if let Some(talk) = &self.native.talk {
            if let Some(model) = native::read(runtime, talk.id) {
                talk.target.hear(&model);
                for (shown, wanted, set) in [
                    (talk.controller.title(), &model.title, UIAlertController::setTitle as fn(&_, Option<&NSString>)),
                    (talk.controller.message(), &model.message, UIAlertController::setMessage),
                ] {
                    if shown.map(|text| text.to_string()) != *wanted {
                        set(&talk.controller, text(wanted.as_deref()).as_deref());
                    }
                }
            }
            let told = talk.target.ivars().gone.get();
            // What it stood on was dismissed under it, or it never got to the screen.
            let lost = self.native.dialogs.is_open()
                && !talk.controller.isBeingPresented()
                && talk.controller.presentingViewController().is_none();
            if told || lost {
                self.native.dialogs.gone();
                let open = talk.target.ivars().open.get();
                self.native.talk = None;
                if let (false, Some(open)) = (told, open) {
                    // Settled again after the app has heard.
                    enqueue_event_and_flush(open, EventPayload::Value(0.0));
                    return;
                }
            }
        }
        let asked = self.native.requests.iter().filter(|(_, request)| matches!(request, Request::Dialog(_)));
        let wanted: Vec<Sheet> =
            asked.filter(|(id, _)| wants_dialog(runtime, *id)).map(|&(id, _)| Sheet::Request(id)).collect();
        if self.native.dialogs.showing().is_none() && !wanted.is_empty() && self.must_wait() {
            return;
        }
        match self.native.dialogs.next(&wanted) {
            Some(SheetStep::Present(Sheet::Request(id))) => self.ask(id, runtime),
            Some(SheetStep::Close(_)) => self.take_back(),
            _ => {}
        }
    }

    fn ask(&mut self, id: NodeId, runtime: &Runtime) {
        let kind = self.native.requests.iter().find_map(|(node, request)| match request {
            Request::Dialog(kind) if *node == id => Some(*kind),
            _ => None,
        });
        let (Some(kind), Some(model)) = (kind, native::read(runtime, id)) else {
            self.native.dialogs.gone();
            return;
        };
        let target = ScionPickTarget::new(self.mtm);
        target.hear(&model);
        let Some(presenter) = self.topmost_controller() else {
            let why = "there is no window to present it in";
            if native::refuse(&model.tag, why) {
                log_unsupported_once(&format!("`{}`: {why}", model.tag));
            }
            self.native.dialogs.gone();
            // The app's signal must not stay on for a question nobody sees.
            if let Some(open) = target.ivars().open.get() {
                enqueue_event_and_flush(open, EventPayload::Value(0.0));
            }
            return;
        };
        let controller = self.dialog(kind, &model, &target);
        set_appearance(&controller, user_interface_style(runtime.viewport().dark_mode));
        if kind == Dialog::ActionSheet {
            self.point(&controller, &model, &presenter);
        }
        // The keyboard would cover it.
        self.root_container.endEditing(true);
        let shown = RcBlock::new(flush_soon);
        presenter.presentViewController_animated_completion(&controller, true, Some(&shown));
        self.native.talk = Some(Talk { id, controller, target });
    }

    fn dialog(&self, kind: Dialog, model: &NativeModel, target: &Retained<ScionPickTarget>) -> Retained<UIAlertController> {
        let style = match kind {
            Dialog::Alert => UIAlertControllerStyle::Alert,
            Dialog::ActionSheet => UIAlertControllerStyle::ActionSheet,
        };
        let controller = UIAlertController::alertControllerWithTitle_message_preferredStyle(
            text(model.title.as_deref()).as_deref(),
            text(model.message.as_deref()).as_deref(),
            style,
            self.mtm,
        );
        let content = Content::of(model);
        let mut closes = false;
        for (index, choice) in content.choices.iter().enumerate() {
            // UIKit raises an exception for a second one that cancels.
            let style = match (choice.cancel && !closes, choice.destructive) {
                (true, _) => UIAlertActionStyle::Cancel,
                (_, true) => UIAlertActionStyle::Destructive,
                _ => UIAlertActionStyle::Default,
            };
            closes |= choice.cancel;
            let picked = target.clone();
            let run = RcBlock::new(move |_: NonNull<UIAlertAction>| {
                picked.ivars().gone.set(true);
                picked.pick(Some(index));
            });
            let label = NSString::from_str(&choice.label);
            let action = UIAlertAction::actionWithTitle_style_handler(Some(&label), style, Some(&run), self.mtm);
            action.setEnabled(choice.enabled);
            if choice.spoken != choice.label {
                action.setAccessibilityLabel(Some(&NSString::from_str(&choice.spoken)), self.mtm);
            }
            controller.addAction(&action);
            if kind == Dialog::Alert && main_choice(&content.choices) == Some(index) {
                controller.setPreferredAction(Some(&action));
            }
        }
        if let (Some(view), Some(tint)) = (controller.view(), content.tint) {
            // SAFETY: a live colour.
            unsafe { view.setTintColor(Some(&uicolor_from_rgba(tint))) };
        }
        controller
    }

    /// Says where an action sheet comes from. On an iPad one without a source raises an exception. On an
    /// iPhone the anchor is where it grows out of from iOS 26, and without one it is in the middle.
    fn point(&self, controller: &UIAlertController, model: &NativeModel, presenter: &UIViewController) {
        let Some(popover) = controller.popoverPresentationController() else { return };
        if let Some(view) = anchor(model).and_then(|id| self.views.get(&id)).filter(|view| view.window().is_some()) {
            popover.setSourceView(Some(view));
            popover.setSourceRect(view.bounds());
            return;
        }
        // SAFETY: a plain read on the main thread.
        if unsafe { presenter.traitCollection().userInterfaceIdiom() } == UIUserInterfaceIdiom::Phone {
            return;
        }
        if let Some(view) = presenter.view() {
            let size = view.bounds().size;
            popover.setSourceView(Some(&view));
            popover.setSourceRect(CGRect::new(CGPoint::new(size.width / 2.0, size.height), CGSize::ZERO));
            popover.setPermittedArrowDirections(UIPopoverArrowDirection::empty());
        }
    }

    /// Closes the dialog for the app.
    pub(super) fn take_back(&self) {
        let Some(talk) = &self.native.talk else { return };
        let target = talk.target.clone();
        let gone = RcBlock::new(move || {
            target.ivars().gone.set(true);
            flush_soon();
        });
        match talk.controller.presentingViewController() {
            Some(presenter) => presenter.dismissViewControllerAnimated_completion(true, Some(&gone)),
            None => gone.call(()),
        }
    }

    /// Whether UIKit would drop a controller that is presented now: another one is on its way in or out, or the
    /// app is just starting and its window is not there yet. Asks for a flush when that should be over.
    pub(super) fn must_wait(&self) -> bool {
        /// How often a window is waited for: two seconds and a half. An app has one long before, and an embedded
        /// screen that nobody shows may never have one.
        const PATIENCE: u8 = 20;
        let waits = match self.root_container.window().and_then(|window| window.rootViewController()) {
            Some(top) => {
                self.native.no_window.set(0);
                std::iter::successors(top.presentedViewController(), |shown| shown.presentedViewController())
                    .any(|shown| shown.isBeingPresented() || shown.isBeingDismissed())
            }
            None => {
                let times = self.native.no_window.get().saturating_add(1);
                self.native.no_window.set(times);
                times <= PATIENCE
            }
        };
        if waits {
            crate::app::flush_later(std::time::Duration::from_millis(120));
        }
        waits
    }
}
