//! `scion:native:menu` and `scion:native:context-menu`: a `UIMenu` on the view of another node.
//!
//! UIKit opens a menu by itself, on the touch that asks for it, and says so afterwards. The app hears `1.0`
//! on the request's `open` part then. An app that opens one by its signal is served from iOS 17.4 on for the
//! menu of a tap. For anything else there is no call, and the signal goes back to off.

use std::cell::RefCell;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{NSArray, NSObject, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIBezierPath, UIButton, UIColor, UIContextMenuConfiguration, UIContextMenuInteraction,
    UIContextMenuInteractionAnimating, UIContextMenuInteractionDelegate, UIControl, UIInteraction,
    UIMenuElement, UIMenuOptions, UIPreviewParameters, UIResponder, UITargetedPreview, UIView, UIViewAutoresizing,
};
use scion_core::native::{self, NativeModel};
use scion_core::{EventPayload, NodeId, Runtime};

use super::backdrop::background_alpha;
use super::pickers::{ScionPickTarget, menu};
use super::IosMounter;
use crate::app::{enqueue_event_and_flush, flush_soon, log_unsupported_once};
use crate::choices::{Content, MenuBy, anchor, page_shows};
use crate::navigation::Request;

/// Tells the app that the menu of `target` opened or closed. When it closed on a choice, the choice says so.
fn tell_open(target: &ScionPickTarget, opened: bool) {
    let ivars = target.ivars();
    if opened {
        ivars.gone.set(false);
        ivars.picked.set(false);
        if let Some(open) = ivars.open.get() {
            enqueue_event_and_flush(open, EventPayload::Value(1.0));
        }
        return;
    }
    // UIKit runs the choice after this, or has run it: only the next turn knows. Until then it counts as
    // open, or a flush in between would open it again.
    let target: Retained<ScionPickTarget> = objc2::Message::retain(target);
    let mtm = MainThreadMarker::from(&*target);
    let target = dispatch2::MainThreadBound::new(target, mtm);
    dispatch2::DispatchQueue::main().exec_async(move || {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let ivars = target.get(mtm).ivars();
        ivars.gone.set(true);
        match ivars.open.get().filter(|_| !ivars.picked.take()) {
            Some(open) => enqueue_event_and_flush(open, EventPayload::Value(0.0)),
            None => flush_soon(),
        }
    });
}

define_class!(
    /// The clear button over an anchor whose tap opens a menu. It is what the finger and VoiceOver find.
    #[unsafe(super(UIButton, UIControl, UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionMenuButton"]
    #[ivars = Retained<ScionPickTarget>]
    struct ScionMenuButton;

    unsafe impl NSObjectProtocol for ScionMenuButton {}

    impl ScionMenuButton {
        #[unsafe(method(contextMenuInteraction:willDisplayMenuForConfiguration:animator:))]
        fn will_display(
            &self,
            interaction: &UIContextMenuInteraction,
            configuration: &UIContextMenuConfiguration,
            animator: Option<&ProtocolObject<dyn UIContextMenuInteractionAnimating>>,
        ) {
            // SAFETY: `UIControl` implements this method with these types.
            let _: () = unsafe {
                msg_send![super(self), contextMenuInteraction: interaction, willDisplayMenuForConfiguration: configuration, animator: animator]
            };
            tell_open(self.ivars(), true);
        }

        #[unsafe(method(contextMenuInteraction:willEndForConfiguration:animator:))]
        fn will_end(
            &self,
            interaction: &UIContextMenuInteraction,
            configuration: &UIContextMenuConfiguration,
            animator: Option<&ProtocolObject<dyn UIContextMenuInteractionAnimating>>,
        ) {
            // SAFETY: as above.
            let _: () = unsafe {
                msg_send![super(self), contextMenuInteraction: interaction, willEndForConfiguration: configuration, animator: animator]
            };
            tell_open(self.ivars(), false);
        }
    }
);

struct PressIvars {
    target: Retained<ScionPickTarget>,
    content: RefCell<Content>,
}

define_class!(
    /// Gives the anchor of a context menu its menu, when the user presses it long enough.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionContextMenu"]
    #[ivars = PressIvars]
    struct ScionContextMenu;

    unsafe impl NSObjectProtocol for ScionContextMenu {}

    unsafe impl UIContextMenuInteractionDelegate for ScionContextMenu {
        #[unsafe(method_id(contextMenuInteraction:configurationForMenuAtLocation:))]
        fn configuration(
            &self,
            _interaction: &UIContextMenuInteraction,
            _at: CGPoint,
        ) -> Option<Retained<UIContextMenuConfiguration>> {
            self.offer()
        }

        #[unsafe(method_id(contextMenuInteraction:previewForHighlightingMenuWithConfiguration:))]
        fn lifted(
            &self,
            interaction: &UIContextMenuInteraction,
            _configuration: &UIContextMenuConfiguration,
        ) -> Option<Retained<UITargetedPreview>> {
            interaction.view().and_then(|view| preview(&view))
        }

        #[unsafe(method_id(contextMenuInteraction:previewForDismissingMenuWithConfiguration:))]
        fn put_back(
            &self,
            interaction: &UIContextMenuInteraction,
            _configuration: &UIContextMenuConfiguration,
        ) -> Option<Retained<UITargetedPreview>> {
            interaction.view().and_then(|view| preview(&view))
        }

        #[unsafe(method(contextMenuInteraction:willDisplayMenuForConfiguration:animator:))]
        fn will_display(
            &self,
            _interaction: &UIContextMenuInteraction,
            _configuration: &UIContextMenuConfiguration,
            _animator: Option<&ProtocolObject<dyn UIContextMenuInteractionAnimating>>,
        ) {
            tell_open(&self.ivars().target, true);
        }

        #[unsafe(method(contextMenuInteraction:willEndForConfiguration:animator:))]
        fn will_end(
            &self,
            _interaction: &UIContextMenuInteraction,
            _configuration: &UIContextMenuConfiguration,
            _animator: Option<&ProtocolObject<dyn UIContextMenuInteractionAnimating>>,
        ) {
            tell_open(&self.ivars().target, false);
        }
    }
);

impl ScionContextMenu {
    /// The menu as the app has it now, or nothing when there is nothing to choose.
    fn offer(&self) -> Option<Retained<UIContextMenuConfiguration>> {
        let content = self.ivars().content.borrow().clone();
        if content.choices.is_empty() {
            return None;
        }
        let target = self.ivars().target.clone();
        let make = RcBlock::new(move |_: std::ptr::NonNull<NSArray<UIMenuElement>>| {
            Retained::autorelease_ptr(menu(&content, None, &target, UIMenuOptions::empty()))
        });
        // SAFETY: the block returns an autoreleased menu, as UIKit expects, and UIKit copies the block.
        Some(unsafe {
            UIContextMenuConfiguration::configurationWithIdentifier_previewProvider_actionProvider(
                None,
                std::ptr::null_mut(),
                RcBlock::as_ptr(&make),
                self.mtm(),
            )
        })
    }
}

/// `view` lifted off the page in its own shape. UIKit would lift a square, white where the view paints
/// nothing.
fn preview(view: &UIView) -> Option<Retained<UITargetedPreview>> {
    // UIKit raises an exception for a view that is in no window.
    view.window()?;
    let mtm = view.mtm();
    let look = UIPreviewParameters::new(mtm);
    let radius = view.layer().cornerRadius();
    if radius > 0.0 {
        look.setVisiblePath(Some(&UIBezierPath::bezierPathWithRoundedRect_cornerRadius(view.bounds(), radius)));
    }
    if background_alpha(view) <= 0.0 {
        look.setBackgroundColor(Some(&UIColor::clearColor()));
    }
    Some(UITargetedPreview::initWithView_parameters(mtm.alloc(), view, &look))
}

enum Opener {
    Button(Retained<ScionMenuButton>),
    Press(Retained<ScionContextMenu>, Retained<UIContextMenuInteraction>),
}

pub(super) struct MountedMenu {
    anchor: NodeId,
    /// The anchor's view when the menu was put on it. A rebuild gives the node another one.
    on: Retained<UIView>,
    opener: Opener,
    target: Retained<ScionPickTarget>,
    content: Option<Content>,
}

impl MountedMenu {
    fn new(by: MenuBy, anchor: NodeId, on: &Retained<UIView>, room: &UIView, mtm: MainThreadMarker) -> Self {
        let target = ScionPickTarget::new(mtm);
        target.ivars().gone.set(true);
        on.setUserInteractionEnabled(true);
        let opener = match by {
            MenuBy::Tap => {
                let this = mtm.alloc::<ScionMenuButton>().set_ivars(target.clone());
                // SAFETY: `initWithFrame:` is `UIView`'s designated initializer.
                let button: Retained<ScionMenuButton> = unsafe { msg_send![super(this), initWithFrame: room.bounds()] };
                button.setAutoresizingMask(UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight);
                button.setShowsMenuAsPrimaryAction(true);
                room.addSubview(&button);
                Opener::Button(button)
            }
            MenuBy::Press => {
                let ivars = PressIvars { target: target.clone(), content: RefCell::new(Content::default()) };
                let this = mtm.alloc::<ScionContextMenu>().set_ivars(ivars);
                // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
                let delegate: Retained<ScionContextMenu> = unsafe { msg_send![super(this), init] };
                let press =
                    UIContextMenuInteraction::initWithDelegate(mtm.alloc(), ProtocolObject::from_ref(&*delegate));
                on.addInteraction(ProtocolObject::from_ref(&*press));
                Opener::Press(delegate, press)
            }
        };
        Self { anchor, on: on.clone(), opener, target, content: None }
    }

    fn show(&mut self, model: &NativeModel, name: Option<&str>, mtm: MainThreadMarker) {
        self.target.hear(model);
        let content = Content::of(model);
        if let Opener::Button(button) = &self.opener {
            let label = name.or(content.label.as_deref()).map(NSString::from_str);
            button.setAccessibilityLabel(label.as_deref(), mtm);
            // UIKit hides what is inside an accessibility element, and the button is inside the anchor.
            self.on.setIsAccessibilityElement(false, mtm);
            button.setFrame(CGRect::new(CGPoint::ZERO, button.superview().map_or(CGRect::ZERO, |room| room.bounds()).size));
            if let Some(room) = button.superview() {
                room.bringSubviewToFront(button);
            }
        }
        if self.content.as_ref() == Some(&content) {
            return;
        }
        match &self.opener {
            Opener::Button(button) => button.setMenu(Some(&menu(&content, None, &self.target, UIMenuOptions::empty()))),
            Opener::Press(delegate, _) => drop(delegate.ivars().content.replace(content.clone())),
        }
        self.content = Some(content);
    }

    fn is_showing(&self) -> bool {
        !self.target.ivars().gone.get()
    }

    fn close(&self) {
        match &self.opener {
            Opener::Button(button) => {
                if let Some(interaction) = button.contextMenuInteraction() {
                    interaction.dismissMenu();
                }
            }
            Opener::Press(_, press) => press.dismissMenu(),
        }
    }

    /// Opens it for the app. `false` where UIKit has no way to.
    fn open(&self) -> bool {
        match &self.opener {
            Opener::Button(button) if button.respondsToSelector(sel!(performPrimaryAction)) => {
                button.performPrimaryAction();
                true
            }
            _ => false,
        }
    }

    pub(super) fn detach(self) {
        if self.is_showing() {
            self.close();
        }
        self.target.ivars().taps.borrow_mut().clear();
        self.target.ivars().open.set(None);
        match &self.opener {
            Opener::Button(button) => button.removeFromSuperview(),
            Opener::Press(_, press) => self.on.removeInteraction(ProtocolObject::from_ref(&**press)),
        }
    }
}

impl IosMounter {
    /// Puts every menu on its anchor, and opens or closes those the app did.
    pub(super) fn settle_menus(&mut self, runtime: &Runtime) {
        for (id, request) in self.native.requests.clone() {
            let Request::Menu(by) = request else { continue };
            let Some(model) = native::read(runtime, id) else { continue };
            let found = anchor(&model).and_then(|anchor| Some((anchor, self.views.get(&anchor)?.clone())));
            let stale = |menu: &MountedMenu| found.as_ref().is_none_or(|(_, view)| menu.on != *view);
            if self.native.menus.get(&id).is_some_and(stale) {
                self.forget_menu(id);
            }
            let Some((anchor, view)) = found else { continue };
            let name = runtime.get_node(anchor).and_then(|node| node.a11y_label.clone().or_else(|| node.text.clone()));
            // Glass mounts what is in it inside the material.
            let room = self.glass.get(&anchor).map_or_else(|| view.clone(), |glass| glass.content.clone());
            let mounted =
                self.native.menus.entry(id).or_insert_with(|| MountedMenu::new(by, anchor, &view, &room, self.mtm));
            mounted.show(&model, name.as_deref(), self.mtm);
            if by == MenuBy::Press
                && let Some((_, press)) = self.long_presses.get(&anchor)
                && press.isEnabled()
            {
                // Two recognizers for the same press: the system's opens the menu and reports it.
                press.setEnabled(false);
            }
            let open = model.open.is_some_and(|(open, _)| open) && page_shows(runtime, id);
            match (open, mounted.is_showing()) {
                (false, true) => mounted.close(),
                (true, false) if !mounted.target.ivars().picked.get() && !mounted.open() => {
                    let why = "this version of iOS opens this menu on a touch only";
                    if native::refuse(&model.tag, why) {
                        log_unsupported_once(&format!("`{}` opened by the app: {why}", model.tag));
                    }
                    if let Some(open) = mounted.target.ivars().open.get() {
                        enqueue_event_and_flush(open, EventPayload::Value(0.0));
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn forget_menu(&mut self, id: NodeId) {
        let Some(mounted) = self.native.menus.remove(&id) else { return };
        let anchor = mounted.anchor;
        mounted.detach();
        if let Some((_, press)) = self.long_presses.get(&anchor) {
            press.setEnabled(true);
        }
        self.apply_a11y_structure(anchor);
    }
}
