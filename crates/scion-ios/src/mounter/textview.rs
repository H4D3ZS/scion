//! Multi-line, auto-growing text entry: a `TextInput` whose text traits include `multiline`
//! mounts as a `UITextView` (instead of a single-line `UITextField`). The layout engine sizes it
//! from its wrapped text, so it grows line by line up to the node's max height, after which it
//! scrolls internally. A delegate forwards edits as `TextChanged`, and a placeholder label shows
//! while it is empty.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{NSAttributedString, NSDictionary, NSObject, NSObjectProtocol, NSString};
use objc2_ui_kit::{
    NSForegroundColorAttributeName, NSTextAlignment, UIColor, UIEdgeInsets, UIFont, UILabel, UITextField, UITextView, UITextViewDelegate, UIView,
    UIScrollViewDelegate,
};
use scion_core::{EventKind, EventPayload, HandlerId, NodeId};

use super::{IosMounter, uicolor_from_rgba};
use crate::app::enqueue_event_and_flush;

/// Leading / trailing text inset inside a multi-line field.
const INSET_H: CGFloat = 12.0;
/// Top / bottom text inset inside a multi-line field.
const INSET_V: CGFloat = 10.0;

/// Instance variables of [`ScionMultilineDelegate`].
pub struct TextViewIvars {
    handler_id: Cell<Option<HandlerId>>,
    focus_handler: Cell<Option<HandlerId>>,
    placeholder: RefCell<Option<Retained<UILabel>>>,
}

define_class!(
    /// `UITextViewDelegate` forwarding edits to Rust and toggling the placeholder label.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionMultilineDelegate"]
    #[ivars = TextViewIvars]
    pub struct ScionMultilineDelegate;

    unsafe impl NSObjectProtocol for ScionMultilineDelegate {}

    unsafe impl UIScrollViewDelegate for ScionMultilineDelegate {}

    unsafe impl UITextViewDelegate for ScionMultilineDelegate {
        #[unsafe(method(textViewDidChange:))]
        fn did_change(&self, text_view: &UITextView) {
            let text = text_view.text().to_string();
            if let Some(label) = self.ivars().placeholder.borrow().as_ref() {
                label.setHidden(!text.is_empty());
            }
            if let Some(handler) = self.ivars().handler_id.get() {
                enqueue_event_and_flush(handler, EventPayload::Text(text));
            }
        }

        #[unsafe(method(textViewDidBeginEditing:))]
        fn did_begin_editing(&self, _text_view: &UITextView) {
            self.focus_changed(true);
        }

        #[unsafe(method(textViewDidEndEditing:))]
        fn did_end_editing(&self, _text_view: &UITextView) {
            self.focus_changed(false);
        }
    }
);

impl ScionMultilineDelegate {
    fn new(placeholder: Retained<UILabel>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TextViewIvars {
            handler_id: Cell::new(None),
            focus_handler: Cell::new(None),
            placeholder: RefCell::new(Some(placeholder)),
        });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }

    fn focus_changed(&self, focused: bool) {
        if let Some(handler) = self.ivars().focus_handler.get() {
            enqueue_event_and_flush(handler, EventPayload::Focus(focused));
        }
    }
}

impl IosMounter {
    /// Creates the `UITextView` (+ placeholder + delegate) for a multi-line `TextInput`.
    pub(super) fn create_text_view(&mut self, id: NodeId) -> Retained<UIView> {
        let mtm = self.mtm;
        let text_view = UITextView::initWithFrame_textContainer(mtm.alloc(), CGRect::ZERO, None);
        text_view.setBackgroundColor(Some(&UIColor::clearColor()));
        text_view.setTextContainerInset(UIEdgeInsets {
            top: INSET_V,
            left: INSET_H - 5.0,
            bottom: INSET_V,
            right: INSET_H - 5.0,
        });
        text_view.setScrollEnabled(true);
        let placeholder = UILabel::initWithFrame(
            mtm.alloc(),
            CGRect::ZERO,
        );
        placeholder.setNumberOfLines(0);
        let ph_color = UIColor::placeholderTextColor();
        // SAFETY: `ph_color` is a valid retained UIColor; main thread.
        unsafe {
            placeholder.setTextColor(Some(&ph_color));
        }
        placeholder.setUserInteractionEnabled(false);
        text_view.addSubview(&placeholder);
        let delegate = ScionMultilineDelegate::new(placeholder.clone(), mtm);
        // SAFETY: the delegate is retained in `self.multiline_views` for the view's lifetime.
        unsafe {
            text_view.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        }
        self.multiline_views.insert(id, (delegate, placeholder));
        text_view.into_super().into_super()
    }

    /// Routes `TextChanged` and `FocusChanged` for a multi-line field through its delegate.
    /// Returns `false` for another event, and when `id` is not a multi-line field.
    pub(super) fn bind_text_view(
        &self,
        id: NodeId,
        event: EventKind,
        handler_id: HandlerId,
    ) -> bool {
        let Some((delegate, _)) = self.multiline_views.get(&id) else {
            return false;
        };
        match event {
            EventKind::TextChanged => delegate.ivars().handler_id.set(Some(handler_id)),
            EventKind::FocusChanged => delegate.ivars().focus_handler.set(Some(handler_id)),
            _ => return false,
        }
        true
    }

    /// Applies text to a multi-line field (no-op if unchanged). Returns `false` if not a text view.
    pub(super) fn set_text_view_text(&self, id: NodeId, text: &str) -> bool {
        let Some(tv) = self.views.get(&id).and_then(|v| v.downcast_ref::<UITextView>()) else {
            return false;
        };
        if tv.text().to_string() != text {
            tv.setText(Some(&NSString::from_str(text)));
        }
        if let Some((_, ph)) = self.multiline_views.get(&id) {
            ph.setHidden(!text.is_empty());
        }
        true
    }

    /// Applies font + color to a multi-line field. Returns `false` if not a text view.
    pub(super) fn style_text_view(&self, id: NodeId, font: &UIFont, color: &UIColor, align: NSTextAlignment) -> bool {
        let Some(tv) = self.views.get(&id).and_then(|v| v.downcast_ref::<UITextView>()) else {
            return false;
        };
        tv.setFont(Some(font));
        tv.setTextColor(Some(color));
        tv.setTextAlignment(align);
        if let Some((_, ph)) = self.multiline_views.get(&id) {
            // SAFETY: as above.
            unsafe {
                ph.setFont(Some(font));
            }
            ph.setTextAlignment(align);
        }
        self.layout_placeholder(id);
        true
    }

    /// Sets the hint of an empty field, single- or multi-line.
    pub(super) fn set_placeholder_text(&mut self, id: NodeId, text: &str) {
        let text = NSString::from_str(text);
        if let Some((_, ph)) = self.multiline_views.get(&id) {
            ph.setText(Some(&text));
            self.layout_placeholder(id);
        } else if let Some(field) = self.views.get(&id).and_then(|v| v.downcast_ref::<UITextField>()) {
            field.setPlaceholder(Some(&text));
            // UIKit draws a new one in its own color.
            self.hints.entry(id).or_default().paint(field);
        }
    }

    /// Colors a field's hint.
    pub(super) fn set_placeholder_color(&mut self, id: NodeId, color_rgba: u32) {
        let hint = self.hints.entry(id).or_default();
        hint.chosen = Some(color_rgba);
        if let Some(field) = self.views.get(&id).and_then(|v| v.downcast_ref::<UITextField>()) {
            hint.paint(field);
        }
        if let Some((_, ph)) = self.multiline_views.get(&id) {
            // SAFETY: the color is a valid retained UIColor; main thread.
            unsafe {
                ph.setTextColor(Some(&uicolor_from_rgba(color_rgba)));
            }
        }
    }

    /// Fits a multi-line field's placeholder to the field. The style arrives before the first
    /// frame, so both call this.
    pub(super) fn layout_placeholder(&self, id: NodeId) {
        let Some((_, ph)) = self.multiline_views.get(&id) else {
            return;
        };
        let Some(field) = self.views.get(&id).map(|v| v.bounds().size) else {
            return;
        };
        let width = (field.width - 2.0 * INSET_H).max(0.0);
        let room = (field.height - 2.0 * INSET_V).max(0.0);
        let fit = ph.sizeThatFits(CGSize::new(width, CGFloat::MAX));
        ph.setFrame(CGRect::new(
            CGPoint::new(INSET_H, INSET_V),
            CGSize::new(width, fit.height.min(room)),
        ));
    }
}

/// The colors a hint is drawn with.
#[derive(Clone, Copy)]
pub(super) struct Hint {
    /// That of the field's text.
    pub(super) ink: u32,
    /// The app's own for the hint.
    pub(super) chosen: Option<u32>,
}

impl Default for Hint {
    fn default() -> Self {
        Self { ink: 0x0000_00FF, chosen: None }
    }
}

impl Hint {
    /// Gives the hint of a `UITextField` the color the app chose, or else its text's own, as faint as the system
    /// draws a hint. The system's is dark in a light app, whatever the field lies on.
    pub(super) fn paint(self, field: &UITextField) {
        /// The alpha of `UIColor.placeholderText`.
        const FAINT: u32 = 0x4C;
        let Some(text) = field.placeholder().filter(|text| !text.is_empty()) else { return };
        let color = uicolor_from_rgba(self.chosen.unwrap_or((self.ink & 0xFFFF_FF00) | FAINT));
        // SAFETY: the key is an immutable constant of UIKit's, and its value a color.
        let colored = unsafe {
            let attributes =
                NSDictionary::<NSString, AnyObject>::from_slices(&[NSForegroundColorAttributeName], &[super::any_ref(&*color)]);
            NSAttributedString::initWithString_attributes(NSAttributedString::alloc(), &text, Some(&attributes))
        };
        field.setAttributedPlaceholder(Some(&colored));
    }
}
