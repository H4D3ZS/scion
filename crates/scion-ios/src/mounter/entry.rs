//! What is typed in a text field ([`TextEntry`]): its keyboard, what the system may offer to fill in,
//! capitals and correction. The names are those of `scion_core::component::EntryNames`.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use objc2_ui_kit::{
    UISearchTextField, UITextBorderStyle, UITextField, UITextFieldViewMode,
    UIKeyboardType, UITextAutocapitalizationType, UITextAutocorrectionType, UITextContentTypeCreditCardNumber, UITextContentTypeEmailAddress,     UITextContentTypeFamilyName, UITextContentTypeFullStreetAddress, UITextContentTypeGivenName,
    UITextContentTypeName, UITextContentTypeNewPassword, UITextContentTypeOneTimeCode, UITextContentTypePassword,
    UITextContentTypePostalCode, UITextContentTypeTelephoneNumber, UITextContentTypeURL, UITextContentTypeUsername,
    UITextSmartDashesType, UITextSmartQuotesType, UITextSpellCheckingType, UIView,
};
use scion_core::{Capitals, Keyboard, NodeId, TextContent, TextEntry};

use super::{IosMounter, any_ref};

/// Leaves a new field without a box, with room at both ends of its text. The app paints the box, or the row
/// the field is in, and on Android and the web a field has none either. UIKit's own rounded one is white, or
/// black in the dark, on whatever the app has there.
pub(super) fn pad(field: &UITextField, mtm: MainThreadMarker) {
    /// Where the text of the rounded box began and ended.
    const ROOM: (f64, f64) = (17.0, 7.0);
    field.setBorderStyle(UITextBorderStyle::None);
    let room = |width| UIView::initWithFrame(mtm.alloc(), CGRect::new(CGPoint::ZERO, CGSize::new(width, 1.0)));
    field.setLeftView(Some(&room(ROOM.0)));
    field.setLeftViewMode(UITextFieldViewMode::Always);
    field.setRightView(Some(&room(ROOM.1)));
    field.setRightViewMode(UITextFieldViewMode::Always);
}

/// The system's search field. It brings its own shape, magnifier and clear button.
pub(super) fn search_field(mtm: MainThreadMarker) -> Retained<UIView> {
    let field = UISearchTextField::new(mtm);
    field.setClearButtonMode(UITextFieldViewMode::WhileEditing);
    field.into_super().into_super().into_super()
}

/// Sets a number of `UITextInputTraits` on a `UITextField` or `UITextView`.
///
/// Both answer these setters by forwarding them to a private traits object, so `objc2`'s debug lookup of
/// the method would panic, and key-value coding is refused. Swift's `keyboardType = ...` is a plain
/// forwarded `objc_msgSend`; this is the same.
pub(super) fn set_trait(field: &UIView, setter: Sel, value: isize) {
    type SetInteger = unsafe extern "C-unwind" fn(*const AnyObject, Sel, isize);
    // SAFETY: every caller names a setter of `UITextInputTraits` that takes one `NSInteger` enum, and
    // `field` is a live text field or text view on the main thread.
    unsafe {
        let send: SetInteger = std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        send(any_ref(field), setter, value);
    }
}

/// As [`set_trait`], for `textContentType`.
fn set_content(field: &UIView, content: Option<&NSString>) {
    type SetObject = unsafe extern "C-unwind" fn(*const AnyObject, Sel, *const NSString);
    let content = content.map_or(std::ptr::null(), std::ptr::from_ref);
    // SAFETY: `-[UITextInputTraits setTextContentType:]` takes one string, which may be nil and which it
    // copies; `field` is as in `set_trait`.
    unsafe {
        let send: SetObject = std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        send(any_ref(field), sel!(setTextContentType:), content);
    }
}

/// UIKit's name for `content`. Every one of them is older than the oldest system the host runs on, except
/// `UITextContentTypeCreditCardSecurityCode`: that is of iOS 17, and an app that names it does not start on iOS 15. So
/// the system offers nothing there.
fn content_type(content: TextContent) -> Option<&'static NSString> {
    // SAFETY: immutable strings of UIKit's.
    unsafe {
        Some(match content {
            TextContent::Name => UITextContentTypeName,
            TextContent::GivenName => UITextContentTypeGivenName,
            TextContent::FamilyName => UITextContentTypeFamilyName,
            TextContent::Email => UITextContentTypeEmailAddress,
            TextContent::Phone => UITextContentTypeTelephoneNumber,
            TextContent::Url => UITextContentTypeURL,
            TextContent::Username => UITextContentTypeUsername,
            TextContent::Password => UITextContentTypePassword,
            TextContent::NewPassword => UITextContentTypeNewPassword,
            TextContent::OneTimeCode => UITextContentTypeOneTimeCode,
            TextContent::StreetAddress => UITextContentTypeFullStreetAddress,
            TextContent::PostalCode => UITextContentTypePostalCode,
            TextContent::CardNumber => UITextContentTypeCreditCardNumber,
            TextContent::CardSecurityCode => return None,
        })
    }
}

impl IosMounter {
    /// Gives the field `id` the keyboard and content that its text traits name.
    pub(super) fn set_entry(&mut self, id: NodeId, font_family: Option<&str>) {
        let mut entry = TextEntry::parse(font_family);
        // Kept from the first time it was masked, for the eye that shows a password: UIKit stops
        // treating the field as one then, and would suggest what is in it.
        if scion_layout::TextTraits::parse(font_family).secure || self.last_secure.contains_key(&id) {
            entry = entry.secret();
        }
        if self.entries.insert(id, entry).unwrap_or_default() == entry {
            return;
        }
        let Some(field) = self.views.get(&id) else { return };
        let keyboard = match entry.keyboard {
            Keyboard::Text => UIKeyboardType::Default,
            Keyboard::Email => UIKeyboardType::EmailAddress,
            Keyboard::Number => UIKeyboardType::ASCIICapableNumberPad,
            Keyboard::Decimal => UIKeyboardType::DecimalPad,
            Keyboard::Phone => UIKeyboardType::PhonePad,
            Keyboard::Url => UIKeyboardType::URL,
        };
        let capitals = match entry.capitals {
            Capitals::Never => UITextAutocapitalizationType::None,
            Capitals::Words => UITextAutocapitalizationType::Words,
            Capitals::Sentences => UITextAutocapitalizationType::Sentences,
            Capitals::All => UITextAutocapitalizationType::AllCharacters,
        };
        // `Default` leaves it to the user's settings.
        let (corrects, checks, quotes, dashes) = if entry.corrects {
            (
                UITextAutocorrectionType::Default,
                UITextSpellCheckingType::Default,
                UITextSmartQuotesType::Default,
                UITextSmartDashesType::Default,
            )
        } else {
            (
                UITextAutocorrectionType::No,
                UITextSpellCheckingType::No,
                UITextSmartQuotesType::No,
                UITextSmartDashesType::No,
            )
        };
        set_trait(field, sel!(setKeyboardType:), keyboard.0);
        set_trait(field, sel!(setAutocapitalizationType:), capitals.0);
        set_trait(field, sel!(setAutocorrectionType:), corrects.0);
        set_trait(field, sel!(setSpellCheckingType:), checks.0);
        set_trait(field, sel!(setSmartQuotesType:), quotes.0);
        set_trait(field, sel!(setSmartDashesType:), dashes.0);
        set_content(field, entry.content.and_then(content_type));
        if field.isFirstResponder() {
            // The keyboard that is up was made for what the field was.
            field.reloadInputViews();
        }
    }
}
