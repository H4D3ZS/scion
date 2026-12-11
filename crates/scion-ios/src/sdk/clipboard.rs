//! iOS clipboard via `UIPasteboard.generalPasteboard`.

use objc2_foundation::NSString;
use objc2_ui_kit::UIPasteboard;
use scion_platform::sdk::clipboard::ClipboardProvider;

/// The iOS clipboard backend.
pub struct IosClipboard;

impl ClipboardProvider for IosClipboard {
    fn get_string(&self) -> Option<String> {
        // SAFETY: `generalPasteboard` and its `string` accessor are safe to call from any thread
        // for reading text; the returned `NSString` is autoreleased.
        unsafe { UIPasteboard::generalPasteboard().string().map(|s| s.to_string()) }
    }

    fn set_string(&self, text: &str) {
        let value = NSString::from_str(text);
        // SAFETY: setting the general pasteboard's string with a valid `NSString`.
        unsafe { UIPasteboard::generalPasteboard().setString(Some(&value)) };
    }

    fn clear(&self) {
        // SAFETY: clearing text by setting an empty string.
        unsafe { UIPasteboard::generalPasteboard().setString(Some(&NSString::from_str(""))) };
    }
}
