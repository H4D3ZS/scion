//! iOS share sheet via `UIActivityViewController`, presented from the top view controller with an
//! iPad popover anchor so it never crashes on a regular-width size class.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadMarker;
use objc2_foundation::{NSArray, NSString, NSURL};
use objc2_ui_kit::UIActivityViewController;
use scion_platform::PlatformError;
use scion_platform::sdk::share::ShareProvider;

/// The iOS share backend.
pub struct IosShare;

fn present_items(items: &NSArray<AnyObject>) -> Result<(), PlatformError> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| PlatformError::System("share must be presented on the main thread".into()))?;
    let Some(top) = crate::sdk::top_view_controller(mtm) else {
        return Err(PlatformError::Unavailable("no view controller to present the share sheet".into()));
    };
    // SAFETY: standard UIActivityViewController presentation; `items` holds valid NSString/NSURL.
    unsafe {
        let activity = UIActivityViewController::initWithActivityItems_applicationActivities(
            mtm.alloc(),
            items,
            None,
        );
        // iPad / regular width presents in a popover that must be anchored to avoid a crash.
        if let Some(popover) = activity.popoverPresentationController() {
            let view = top.view();
            if let Some(view) = view.as_ref() {
                popover.setSourceView(Some(view));
                let bounds = view.bounds();
                let anchor = objc2_core_foundation::CGRect {
                    origin: objc2_core_foundation::CGPoint {
                        x: bounds.size.width / 2.0,
                        y: bounds.size.height / 2.0,
                    },
                    size: objc2_core_foundation::CGSize { width: 0.0, height: 0.0 },
                };
                popover.setSourceRect(anchor);
            }
        }
        top.presentViewController_animated_completion(&activity, true, None);
    }
    Ok(())
}

fn text_item(text: &str) -> Retained<NSArray<AnyObject>> {
    let s: Retained<NSString> = NSString::from_str(text);
    let obj: &AnyObject = &s;
    NSArray::from_slice(&[obj])
}

impl ShareProvider for IosShare {
    fn share_text(&self, text: &str, _title: &str) -> Result<(), PlatformError> {
        present_items(&text_item(text))
    }

    fn share_url(&self, url: &str, _title: &str) -> Result<(), PlatformError> {
        let ns = NSString::from_str(url);
        let Some(ns_url) = NSURL::URLWithString(&ns) else {
            return Err(PlatformError::System(format!("invalid share URL '{url}'")));
        };
        let obj: &AnyObject = &ns_url;
        present_items(&NSArray::from_slice(&[obj]))
    }

    fn share_file(&self, path: &str, _mime_type: &str, _title: &str) -> Result<(), PlatformError> {
        let ns = NSString::from_str(path);
        let file_url = NSURL::fileURLWithPath(&ns);
        let obj: &AnyObject = &file_url;
        present_items(&NSArray::from_slice(&[obj]))
    }
}
