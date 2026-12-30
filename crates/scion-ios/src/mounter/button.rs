//! `ScionButton`: the native view behind `Button` nodes, a `UIButton` whose title is a title-mode
//! `ScionTextView` instead of its `titleLabel`.
//!
//! Restyling a `UIButton` title (`titleLabel.setFont`) invalidates the label and the button's
//! layout, and the label then re-lays out and redraws on the main thread; on an A12 that was
//! ~0.4 ms per visible button for every font-changing theme switch. Here the title renders like
//! any `Text` node (off the main thread for style and size changes, synchronously for new text).
//!
//! It is still a real `UIButton` / `UIControl`: touch tracking, target-action events, the press
//! animation and haptics are unchanged. As with `UIButtonType.system`, the title dims to 20% while
//! highlighted and fades back on release, and VoiceOver reads the title with the button trait
//! unless the node sets an explicit label.

use std::cell::OnceCell;

use block2::StackBlock;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::CGRect;
use objc2_foundation::NSString;
use objc2_ui_kit::{UIButton, UIControl, UIResponder, UIView};

use super::async_text::ScionTextView;

/// Title alpha while highlighted, as a system button dims its title.
const HIGHLIGHTED_ALPHA: f64 = 0.2;

#[derive(Default)]
pub(crate) struct ButtonIvars {
    title: OnceCell<Retained<ScionTextView>>,
}

define_class!(
    /// A `Button` node's view.
    #[unsafe(super(UIButton, UIControl, UIView, UIResponder, objc2::runtime::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionButton"]
    #[ivars = ButtonIvars]
    pub(crate) struct ScionButton;

    unsafe impl NSObjectProtocol for ScionButton {}

    impl ScionButton {
        #[unsafe(method(setHighlighted:))]
        fn set_highlighted(&self, highlighted: Bool) {
            // SAFETY: forwards to `UIControl`'s setter.
            let _: () = unsafe { msg_send![super(self), setHighlighted: highlighted] };
            let Some(title) = self.ivars().title.get().cloned() else { return };
            if highlighted.as_bool() {
                title.setAlpha(HIGHLIGHTED_ALPHA);
            } else {
                let fade = StackBlock::new(move || title.setAlpha(1.0));
                UIView::animateWithDuration_animations(0.2, &fade, MainThreadMarker::from(self));
            }
        }

        /// The explicit label (`.a11y_label`) if the node has one, else the title, like `UIButton`.
        #[unsafe(method_id(accessibilityLabel))]
        fn accessibility_label(&self) -> Option<Retained<NSString>> {
            // SAFETY: forwards to `UIButton`'s accessibility label (explicit, else derived).
            let explicit: Option<Retained<NSString>> = unsafe { msg_send![super(self), accessibilityLabel] };
            explicit.or_else(|| {
                let text = self.ivars().title.get()?.text();
                (!text.is_empty()).then(|| NSString::from_str(&text))
            })
        }
    }
);

impl ScionButton {
    pub(crate) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ButtonIvars::default());
        // SAFETY: `initWithFrame:` is UIView's designated initializer (a custom-type button).
        let button: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] };
        // The pointer of a trackpad takes the shape of the button. Nobody sees it on a phone.
        button.setPointerInteractionEnabled(true);
        button
    }

    /// Adopts the title view drawn by `TextViews`.
    pub(crate) fn set_title_view(&self, title: Retained<ScionTextView>) {
        let _ = self.ivars().title.set(title);
    }
}
