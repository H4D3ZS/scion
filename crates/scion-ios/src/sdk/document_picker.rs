//! iOS document picking via `UIDocumentPickerViewController` in import mode (the picked files are
//! copied into the app's temporary inbox by the system, so they are readable directly). A
//! `UIDocumentPickerDelegate` delivers the selection to the portable one-shot callback.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, class, define_class, msg_send};
use objc2_foundation::{NSArray, NSString, NSURL};
#[allow(deprecated, reason = "initWithDocumentTypes:inMode: is the UTType-free picker initializer; the replacement needs typed UniformTypeIdentifiers bindings, an extra crate")]
use objc2_ui_kit::UIDocumentPickerMode;
use objc2_ui_kit::{UIDocumentPickerDelegate, UIDocumentPickerViewController};
use scion_platform::sdk::document_picker::{
    DocumentPickerOptions, DocumentPickerProvider, PickCallback, PickedDocument, SdkError,
};

struct Pending {
    callback: Option<PickCallback>,
    copy_to_cache: bool,
}

fn pending() -> &'static Mutex<Option<Pending>> {
    static P: OnceLock<Mutex<Option<Pending>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(None))
}

thread_local! {
    static DELEGATE: RefCell<Option<Retained<ScionPickerDelegate>>> = const { RefCell::new(None) };
}

fn finish(result: Result<Vec<PickedDocument>, SdkError>) {
    let taken = pending().lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(mut p) = taken
        && let Some(cb) = p.callback.take()
    {
        cb(result);
    }
}

fn describe(url: &NSURL, copy_to_cache: bool) -> PickedDocument {
    {
        let path = url.path().map(|s| s.to_string()).unwrap_or_default();
        let name = url
            .lastPathComponent()
            .map(|s| s.to_string())
            .unwrap_or_else(|| "document".to_string());
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let local_path = if copy_to_cache && !path.is_empty() {
            let dest = scion_platform::sdk::filesystem::cache_dir().join(&name);
            match std::fs::copy(&path, &dest) {
                Ok(_) => Some(dest),
                Err(_) => Some(PathBuf::from(&path)),
            }
        } else {
            Some(PathBuf::from(&path))
        };
        PickedDocument {
            name,
            uri: url.absoluteString().map(|s| s.to_string()).unwrap_or(path),
            local_path,
            mime_type: String::new(),
            size_bytes: size,
        }
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionPickerDelegate"]
    struct ScionPickerDelegate;

    unsafe impl NSObjectProtocol for ScionPickerDelegate {}

    unsafe impl UIDocumentPickerDelegate for ScionPickerDelegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn did_pick(&self, _controller: &UIDocumentPickerViewController, urls: &NSArray<NSURL>) {
            let copy = pending()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .is_some_and(|p| p.copy_to_cache);
            let docs: Vec<PickedDocument> = urls.iter().map(|u| describe(&u, copy)).collect();
            finish(Ok(docs));
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn was_cancelled(&self, _controller: &UIDocumentPickerViewController) {
            finish(Ok(Vec::new()));
        }
    }
);

#[link(name = "UniformTypeIdentifiers", kind = "framework")]
unsafe extern "C" {}

/// The type identifiers for `mime_types`: any item for none, and for one that iOS does not know.
fn document_types(mime_types: &[String]) -> Vec<Retained<NSString>> {
    let any = || NSString::from_str("public.item");
    if mime_types.is_empty() {
        return vec![any()];
    }
    let identifier = |mime: &String| match mime.as_str() {
        "image/*" => NSString::from_str("public.image"),
        "video/*" => NSString::from_str("public.movie"),
        "audio/*" => NSString::from_str("public.audio"),
        "text/*" => NSString::from_str("public.text"),
        mime => {
            // SAFETY: a class method taking an NSString and returning an autoreleased UTType or nil,
            // and a property of it that is never nil.
            unsafe {
                let kind: Option<Retained<AnyObject>> = msg_send![class!(UTType), typeWithMIMEType: &*NSString::from_str(mime)];
                kind.map_or_else(any, |kind| msg_send![&*kind, identifier])
            }
        }
    };
    mime_types.iter().map(identifier).collect()
}

/// The iOS document-picker backend.
pub struct IosDocumentPicker;

impl DocumentPickerProvider for IosDocumentPicker {
    fn pick(&self, options: &DocumentPickerOptions, callback: PickCallback) {
        let Some(mtm) = MainThreadMarker::new() else {
            callback(Err(SdkError::Failed("document picker must run on the main thread".into())));
            return;
        };
        let Some(top) = crate::sdk::top_view_controller(mtm) else {
            callback(Err(SdkError::Unavailable("no view controller to present the picker".into())));
            return;
        };
        *pending().lock().unwrap_or_else(PoisonError::into_inner) =
            Some(Pending { callback: Some(callback), copy_to_cache: options.copy_to_cache });

        let types = NSArray::from_retained_slice(&document_types(&options.allowed_mime_types));
        // SAFETY: standard document picker setup + presentation on the main thread.
        #[allow(deprecated, reason = "UTType-free initializer; see the import note")]
        unsafe {
            let delegate: Retained<ScionPickerDelegate> = msg_send![mtm.alloc::<ScionPickerDelegate>(), init];
            let picker = UIDocumentPickerViewController::initWithDocumentTypes_inMode(
                mtm.alloc(),
                &types,
                UIDocumentPickerMode::Import,
            );
            let _: () = msg_send![&*picker, setAllowsMultipleSelection: options.allow_multiple];
            let proto = ProtocolObject::from_ref(&*delegate);
            picker.setDelegate(Some(proto));
            DELEGATE.with(|c| *c.borrow_mut() = Some(delegate));
            top.presentViewController_animated_completion(&picker, true, None);
        }
    }
}
