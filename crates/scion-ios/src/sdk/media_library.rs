//! iOS media-library saving via `PHPhotoLibrary.performChanges`. The `Photos` framework is linked
//! only here (module compiled solely under `sdk-media-library`), so a default build never links it.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send};
use objc2_foundation::{NSError, NSString};
use scion_platform::sdk::media_library::{MediaLibrary, SaveCallback, SdkError};

// Force-link Photos only when this module is compiled (sdk-media-library).
#[link(name = "Photos", kind = "framework")]
unsafe extern "C" {}

/// Photo-library add authorization status (for `permissions::status(Permission::Photos)`).
pub fn permission_status() -> scion_platform::sdk::PermissionStatus {
    ph_auth()
}

/// Requests add-only photo-library access (async prompt) and returns the current status.
pub fn request_permission() -> scion_platform::sdk::PermissionStatus {
    let noop = RcBlock::new(|_status: isize| {});
    // SAFETY: async add-only authorization request (PHAccessLevel.addOnly == 1); block retained.
    unsafe {
        let _: () = msg_send![
            class!(PHPhotoLibrary),
            requestAuthorizationForAccessLevel: 1isize,
            handler: &*noop
        ];
    }
    std::mem::forget(noop);
    ph_auth()
}

fn ph_auth() -> scion_platform::sdk::PermissionStatus {
    use scion_platform::sdk::PermissionStatus;
    // PHAuthorizationStatus: 0 notDetermined, 1 restricted, 2 denied, 3 authorized, 4 limited.
    // SAFETY: class method; PHAccessLevel.addOnly == 1.
    let status: isize = unsafe {
        msg_send![class!(PHPhotoLibrary), authorizationStatusForAccessLevel: 1isize]
    };
    match status {
        3 | 4 => PermissionStatus::Granted,
        2 => PermissionStatus::Denied,
        1 => PermissionStatus::Restricted,
        _ => PermissionStatus::NotDetermined,
    }
}

/// The iOS media-library backend.
pub struct IosMediaLibrary;

fn file_url(path: &Path) -> Retained<AnyObject> {
    let s = NSString::from_str(&path.to_string_lossy());
    // SAFETY: `+[NSURL fileURLWithPath:]` returns an autoreleased file URL for a valid path string.
    unsafe {
        let url: *mut AnyObject = msg_send![class!(NSURL), fileURLWithPath: &*s];
        Retained::retain(url).expect("fileURLWithPath returned nil")
    }
}

fn save(path: &Path, is_video: bool, callback: SaveCallback) {
    let url = file_url(path);
    // The created asset's local identifier, captured in the change block, reported on completion.
    let asset_id = Arc::new(Mutex::new(String::new()));
    let slot = Arc::new(Mutex::new(Some(callback)));

    let url_for_change = url.clone();
    let id_for_change = Arc::clone(&asset_id);
    let change = RcBlock::new(move || {
        // SAFETY: runs inside PHPhotoLibrary's change transaction; creates one asset request.
        unsafe {
            let cls = class!(PHAssetChangeRequest);
            let req: *mut AnyObject = if is_video {
                msg_send![cls, creationRequestForAssetFromVideoAtFileURL: &*url_for_change]
            } else {
                msg_send![cls, creationRequestForAssetFromImageAtFileURL: &*url_for_change]
            };
            if !req.is_null() {
                let placeholder: *mut AnyObject = msg_send![req, placeholderForCreatedAsset];
                if !placeholder.is_null() {
                    let ident: *mut NSString = msg_send![placeholder, localIdentifier];
                    if !ident.is_null() {
                        *id_for_change.lock().unwrap_or_else(PoisonError::into_inner) =
                            (*ident).to_string();
                    }
                }
            }
        }
    });

    let completion = RcBlock::new(move |success: Bool, error: *mut NSError| {
        let Some(cb) = slot.lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
        if success.as_bool() {
            let id = asset_id.lock().unwrap_or_else(PoisonError::into_inner).clone();
            cb(Ok(id));
        } else {
            // SAFETY: on failure the Photos framework passes a valid NSError.
            let message = unsafe {
                if error.is_null() {
                    "photo library save failed".to_string()
                } else {
                    let desc: Retained<NSString> = msg_send![error, localizedDescription];
                    desc.to_string()
                }
            };
            // A denied add-only authorization surfaces here as an error.
            cb(Err(SdkError::Failed(message)));
        }
    });

    // SAFETY: `+[PHPhotoLibrary sharedPhotoLibrary]` + `performChanges:completionHandler:` run the
    // change block in a transaction and then the completion block exactly once.
    unsafe {
        let lib: *mut AnyObject = msg_send![class!(PHPhotoLibrary), sharedPhotoLibrary];
        let _: () = msg_send![lib, performChanges: &*change, completionHandler: &*completion];
    }
    // The URL and blocks must outlive the async transaction.
    std::mem::forget(url);
    std::mem::forget(change);
    std::mem::forget(completion);
}

impl MediaLibrary for IosMediaLibrary {
    fn save_image(&self, path: &Path, callback: SaveCallback) {
        save(path, false, callback);
    }

    fn save_video(&self, path: &Path, callback: SaveCallback) {
        save(path, true, callback);
    }
}
