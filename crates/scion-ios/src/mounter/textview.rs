//! Multi-line, auto-growing text entry: a `TextInput` whose text traits include `multiline`
//! mounts as a `UITextView` (instead of a single-line `UITextField`). The layout engine sizes it
//! from its wrapped text, so it grows line by line up to the node's max height, after which it
//! scrolls internally. A delegate forwards edits as `TextChanged`, and a placeholder label shows
//! while it is empty.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString};
use objc2_ui_kit::{
    UIColor, UIEdgeInsets, UIFont, UILabel, UITextView, UITextViewDelegate, UIView,
    UIScrollViewDelegate,
};
use scion_core::{EventPayload, HandlerId, NodeId, Runtime};

use super::{IosMounter, uicolor_from_rgba};
use crate::app::enqueue_event_and_flush;

/// Leading / trailing text inset inside a multi-line field.
const INSET_H: CGFloat = 12.0;
/// Top / bottom text inset inside a multi-line field.
const INSET_V: CGFloat = 10.0;

/// Instance variables of [`ScionMultilineDelegate`].
pub struct TextViewIvars {
    handler_id: Cell<Option<HandlerId>>,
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
    }
);

impl ScionMultilineDelegate {
    fn new(placeholder: Retained<UILabel>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TextViewIvars {
            handler_id: Cell::new(None),
            placeholder: RefCell::new(Some(placeholder)),
        });
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        unsafe { msg_send![super(this), init] }
    }
}

impl IosMounter {
    /// Creates the `UITextView` (+ placeholder + delegate) for a multi-line `TextInput`.
    pub(super) fn create_text_view(&mut self, id: NodeId, runtime: &Runtime) -> Retained<UIView> {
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
        let node = runtime.get_node(id);
        let placeholder = UILabel::initWithFrame(
            mtm.alloc(),
            CGRect::new(CGPoint::new(INSET_H, INSET_V), CGSize::new(240.0, 20.0)),
        );
        if let Some(text) = node.and_then(|n| n.placeholder.as_deref()) {
            placeholder.setText(Some(&NSString::from_str(text)));
        }
        let ph_color = node
            .and_then(|n| n.placeholder_color)
            .map_or_else(UIColor::placeholderTextColor, |c| uicolor_from_rgba(c.0));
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

    /// Routes `TextChanged` for a multi-line field through its delegate. Returns `false` when
    /// `id` is not a text view.
    pub(super) fn bind_text_view(&self, id: NodeId, handler_id: HandlerId) -> bool {
        match self.multiline_views.get(&id) {
            Some((delegate, _)) => {
                delegate.ivars().handler_id.set(Some(handler_id));
                true
            }
            None => false,
        }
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
    pub(super) fn style_text_view(&self, id: NodeId, font: &UIFont, color: &UIColor) -> bool {
        let Some(tv) = self.views.get(&id).and_then(|v| v.downcast_ref::<UITextView>()) else {
            return false;
        };
        tv.setFont(Some(font));
        tv.setTextColor(Some(color));
        if let Some((_, ph)) = self.multiline_views.get(&id) {
            // SAFETY: as above.
            unsafe {
                ph.setFont(Some(font));
            }
            let width = (tv.bounds().size.width - 2.0 * INSET_H).max(40.0);
            ph.setFrame(CGRect::new(
                CGPoint::new(INSET_H, INSET_V),
                // SAFETY: `font` is a valid retained UIFont.
                CGSize::new(width, unsafe { font.lineHeight() }),
            ));
        }
        true
    }
}
