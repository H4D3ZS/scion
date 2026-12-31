//! Rich-text spans ([`scion_layout::rich`]) as `NSAttributedString`.
//!
//! One builder serves both the layout measurer and the mounter, so a measured rich label always
//! renders at exactly its measured size. Linked spans carry a private `ScionLink` attribute with
//! their target; [`link_at`] hit-tests a tap with a TextKit layout that mirrors the label.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect};
use objc2_foundation::{
    NSObject, NSObjectProtocol, NSAttributedString, NSAttributedStringKey, NSDictionary, NSMutableAttributedString, NSNumber,
    NSRange, NSString,
};
use objc2_ui_kit::{
    NSBaselineOffsetAttributeName, NSFontAttributeName, NSForegroundColorAttributeName, NSKernAttributeName,
    NSLayoutManager, NSLineBreakMode, NSLineBreakStrategy, NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSTextAlignment,
    NSStrikethroughColorAttributeName, NSStrikethroughStyleAttributeName, NSTextContainer,
    NSTextStorage, NSUnderlineStyleAttributeName, UIGestureRecognizer, UILabel,
    UITapGestureRecognizer,
};
use scion_core::{EventPayload, HandlerId, NavigationEvent, NavigationPhase};
use scion_layout::TextTraits;
use scion_layout::rich::RichSpan;

use crate::mounter::uicolor_from_rgba;
use crate::text_layout::Setting;

/// Private attribute holding a linked span's target.
const LINK_ATTRIBUTE: &str = "ScionLink";

/// The node-level style spans inherit from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BaseStyle {
    /// Already Dynamic-Type-scaled point size.
    pub size: CGFloat,
    /// CSS weight.
    pub weight: u16,
    /// Text color (`0xRRGGBBAA`).
    pub color: u32,
    /// Typeface, spacing, alignment and line limit; tabular numerals apply to every span.
    pub traits: TextTraits,
    /// Whether the app reads right to left.
    pub rtl: bool,
}

/// Builds the attributed string for `spans` over `base`.
pub(crate) fn attributed(spans: &[RichSpan], base: BaseStyle) -> Retained<NSAttributedString> {
    let out = NSMutableAttributedString::new();
    let one = NSNumber::numberWithInteger(1);
    let link_key = NSString::from_str(LINK_ATTRIBUTE);
    let setting = Setting::new(&base.traits, base.size, base.rtl);
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setAlignment(setting.align);
    // As a label has it that is given no style. A new style has none.
    paragraph.setLineBreakStrategy(NSLineBreakStrategy::Standard);
    let mut rise = 0.0;
    if let Some(height) = setting.line_height {
        paragraph.setMinimumLineHeight(height);
        paragraph.setMaximumLineHeight(height);
        // TextKit puts all the extra height above the glyphs: lift them to the middle, every span
        // by the same amount so they share a baseline.
        // SAFETY: reading a metric of a valid font.
        rise = (height - unsafe { crate::fonts::font(&base.traits, base.size, base.weight).lineHeight() }) / 2.0;
    }
    let (kern, rise) = (NSNumber::numberWithDouble(setting.kern), NSNumber::numberWithDouble(rise));
    for span in spans {
        let size = (base.size * CGFloat::from(span.effective_scale())).max(1.0);
        let traits = TextTraits { tabular_numerals: span.tabular || base.traits.tabular_numerals, ..base.traits };
        let font = crate::fonts::font(&traits, size, span.weight.unwrap_or(base.weight));
        let color = uicolor_from_rgba(span.color.unwrap_or(base.color));
        let link = span.link.as_deref().map(NSString::from_str);
        // SAFETY: each key is a UIKit attribute constant paired with a value of its documented
        // type (UIFont, UIColor, NSNumber style mask) or our private NSString attribute.
        let piece = unsafe {
            let mut keys: Vec<&NSAttributedStringKey> =
                vec![NSFontAttributeName, NSForegroundColorAttributeName];
            let mut values: Vec<&AnyObject> = vec![font.as_ref(), color.as_ref()];
            if setting.line_height.is_some() || setting.align != NSTextAlignment::Natural {
                keys.extend([NSParagraphStyleAttributeName, NSBaselineOffsetAttributeName]);
                values.extend([paragraph.as_ref() as &AnyObject, rise.as_ref()]);
            }
            if setting.kern != 0.0 {
                keys.push(NSKernAttributeName);
                values.push(kern.as_ref());
            }
            if span.strikethrough {
                keys.extend([NSStrikethroughStyleAttributeName, NSStrikethroughColorAttributeName]);
                values.extend([one.as_ref() as &AnyObject, color.as_ref()]);
            }
            if span.underline {
                keys.push(NSUnderlineStyleAttributeName);
                values.push(one.as_ref());
            }
            if let Some(link) = &link {
                keys.push(&link_key);
                values.push(link.as_ref());
            }
            let attributes = NSDictionary::<NSString, AnyObject>::from_slices(&keys, &values);
            NSAttributedString::initWithString_attributes(
                NSAttributedString::alloc(),
                &NSString::from_str(&span.text),
                Some(&attributes),
            )
        };
        out.appendAttributedString(&piece);
    }
    out.into_super()
}

/// Shows `spans` in `label`, within the style's line limit.
pub(crate) fn show(label: &UILabel, spans: &[RichSpan], base: BaseStyle) {
    let lines = base.traits.max_lines;
    label.setNumberOfLines(isize::try_from(lines).unwrap_or(0));
    label.setAttributedText(Some(&attributed(spans, base)));
    // After the text: UIKit writes it into the paragraph style.
    label.setLineBreakMode(if lines == 0 { NSLineBreakMode::ByWordWrapping } else { NSLineBreakMode::ByTruncatingTail });
}

/// The link target under `point` (in `label`'s coordinates), if a linked span is there.
pub(crate) fn link_at(label: &UILabel, point: CGPoint) -> Option<String> {
    let text = label.attributedText()?;
    let length = text.length();
    if length == 0 {
        return None;
    }
    let bounds: CGRect = label.bounds();
    let storage = NSTextStorage::new();
    storage.setAttributedString(&text);
    // SAFETY: `length` is not nought; a null range pointer is allowed; the attribute is given a value of its type.
    unsafe {
        if text.attribute_atIndex_effectiveRange(NSParagraphStyleAttributeName, 0, std::ptr::null_mut()).is_none() {
            // The label breaks its lines like this by itself, and the finger is where the label shows the link.
            let paragraph = NSMutableParagraphStyle::new();
            paragraph.setLineBreakStrategy(NSLineBreakStrategy::Standard);
            storage.addAttribute_value_range(NSParagraphStyleAttributeName, &paragraph, NSRange::new(0, length));
        }
    }
    let layout = NSLayoutManager::new();
    storage.addLayoutManager(&layout);
    let container = NSTextContainer::initWithSize(NSTextContainer::alloc(), bounds.size);
    container.setLineFragmentPadding(0.0);
    container.setMaximumNumberOfLines(label.numberOfLines().max(0) as usize);
    layout.addTextContainer(&container);
    layout.ensureLayoutForTextContainer(&container);
    // UILabel centers its text block vertically within its bounds.
    let used = layout.usedRectForTextContainer(&container);
    let local = CGPoint::new(point.x, point.y - ((bounds.size.height - used.size.height) / 2.0).max(0.0));
    let glyph = layout.glyphIndexForPoint_inTextContainer(local, &container);
    let glyph_rect = layout.boundingRectForGlyphRange_inTextContainer(NSRange::new(glyph, 1), &container);
    if !rect_contains(glyph_rect, local) {
        return None;
    }
    let index = layout.characterIndexForGlyphAtIndex(glyph);
    if index >= length {
        return None;
    }
    let key = NSString::from_str(LINK_ATTRIBUTE);
    // SAFETY: `index` is within the string; a null effective-range pointer is allowed.
    let value = unsafe { text.attribute_atIndex_effectiveRange(&key, index, std::ptr::null_mut()) }?;
    value.downcast_ref::<NSString>().map(|s| s.to_string())
}

fn rect_contains(rect: CGRect, p: CGPoint) -> bool {
    // Generous 6pt slop so small links stay comfortably tappable.
    let slop = 6.0;
    p.x >= rect.origin.x - slop
        && p.x <= rect.origin.x + rect.size.width + slop
        && p.y >= rect.origin.y - slop
        && p.y <= rect.origin.y + rect.size.height + slop
}

define_class!(
    /// Tap target on a rich label with links: hit-tests the touch against the label's text and
    /// delivers `NavigationEvent { phase: Started, url }` for a linked span to the node's
    /// navigation handler. Taps outside any link are ignored.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionLinkTarget"]
    #[ivars = HandlerId]
    pub(crate) struct ScionLinkTarget;

    unsafe impl NSObjectProtocol for ScionLinkTarget {}

    impl ScionLinkTarget {
        #[unsafe(method(handleLinkTap:))]
        fn handle_link_tap(&self, recognizer: &UIGestureRecognizer) {
            let Some(view) = recognizer.view() else {
                return;
            };
            let Some(label) = view.downcast_ref::<UILabel>() else {
                return;
            };
            let point = recognizer.locationInView(Some(label));
            if let Some(url) = link_at(label, point) {
                crate::app::enqueue_event_and_flush(
                    *self.ivars(),
                    EventPayload::Navigation(NavigationEvent { phase: NavigationPhase::Started, url }),
                );
            }
        }
    }
);

impl ScionLinkTarget {
    /// Attaches a link-tap recognizer to `label`, returning the target (keep it alive: gesture
    /// targets are unretained).
    pub(crate) fn attach(
        label: &UILabel,
        handler: HandlerId,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(handler);
        // SAFETY: `NSObject`'s `init` is valid after `set_ivars`.
        let target: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: `target` implements `handleLinkTap:` and is retained by the mounter.
        let recognizer = unsafe {
            UITapGestureRecognizer::initWithTarget_action(
                mtm.alloc(),
                Some(target.as_ref()),
                Some(sel!(handleLinkTap:)),
            )
        };
        recognizer.setCancelsTouchesInView(false);
        label.setUserInteractionEnabled(true);
        label.addGestureRecognizer(&recognizer);
        target
    }
}
