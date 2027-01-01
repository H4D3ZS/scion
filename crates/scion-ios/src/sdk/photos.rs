//! iOS photo/video picking via `PHPickerViewController` (PhotosUI). The out-of-process picker needs
//! no library permission. Picked items are copied out of their transient URLs into a place of their own in
//! the app cache inside the load completion block (the system deletes the originals when the block returns).
//!
//! `PhotosUI` / `Photos` are linked only here (module compiled solely under `sdk-photos`).

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSArray, NSError, NSString};
use scion_platform::sdk::photos::{
    MediaFilter, PhotoPickerOptions, PhotoPicker, PhotosPickCallback, PickedMedia, SdkError,
};
use scion_platform::sdk::taken;

// Force-link PhotosUI + Photos only when this module is compiled (sdk-photos).
#[link(name = "PhotosUI", kind = "framework")]
unsafe extern "C" {}
#[link(name = "Photos", kind = "framework")]
unsafe extern "C" {}

type Collected = (Vec<PickedMedia>, usize, Option<PhotosPickCallback>);

struct Pending {
    collected: Arc<Mutex<Collected>>,
}

fn pending() -> &'static Mutex<Option<Pending>> {
    static P: std::sync::OnceLock<Mutex<Option<Pending>>> = std::sync::OnceLock::new();
    P.get_or_init(|| Mutex::new(None))
}

thread_local! {
    static DELEGATE: RefCell<Option<Retained<ScionPhotoPickerDelegate>>> = const { RefCell::new(None) };
}

fn finish_if_done(collected: &Arc<Mutex<Collected>>) {
    let mut guard = collected.lock().unwrap_or_else(PoisonError::into_inner);
    if guard.1 == 0
        && let Some(cb) = guard.2.take()
    {
        let items = std::mem::take(&mut guard.0);
        drop(guard);
        // A cancel does not come here: something was chosen, and none of it could be had.
        cb(if items.is_empty() { Err(SdkError::Failed("none of the items chosen could be read".into())) } else { Ok(items) });
    }
}

/// Copies a transient picked URL into the app cache, returning the new local path.
fn copy_into_cache(url: *mut AnyObject) -> Option<(PathBuf, bool)> {
    // SAFETY: `url` is a valid file NSURL live for the duration of the load completion block.
    unsafe {
        if url.is_null() {
            return None;
        }
        let path_ns: *mut NSString = msg_send![url, path];
        let last_ns: *mut NSString = msg_send![url, lastPathComponent];
        if path_ns.is_null() {
            return None;
        }
        let src = (*path_ns).to_string();
        let name = if last_ns.is_null() { "media".to_string() } else { (*last_ns).to_string() };
        let dest = taken::place(&name).ok()?;
        if std::fs::copy(&src, &dest).is_err() {
            // What there is of it is of no use to anybody.
            let _ = std::fs::remove_file(&dest);
            return None;
        }
        let is_video = matches!(
            dest.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(),
            Some("mov" | "mp4" | "m4v" | "avi")
        );
        Some((dest, is_video))
    }
}

fn mime_for(path: &std::path::Path, is_video: bool) -> String {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("heic") => "image/heic",
        Some("mp4" | "m4v") => "video/mp4",
        Some("mov") => "video/quicktime",
        _ if is_video => "video/mp4",
        _ => "application/octet-stream",
    }
    .to_string()
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionPhotoPickerDelegate"]
    struct ScionPhotoPickerDelegate;

    unsafe impl NSObjectProtocol for ScionPhotoPickerDelegate {}

    impl ScionPhotoPickerDelegate {
        #[unsafe(method(picker:didFinishPicking:))]
        fn did_finish(&self, picker: *mut AnyObject, results: *mut NSArray<AnyObject>) {
            // SAFETY: dismiss the picker and iterate the PHPickerResult array.
            unsafe {
                if !picker.is_null() {
                    let nil: *mut AnyObject = std::ptr::null_mut();
                    let _: () = msg_send![picker, dismissViewControllerAnimated: true, completion: nil];
                }
            }
            let taken = pending().lock().unwrap_or_else(PoisonError::into_inner).take();
            let Some(p) = taken else { return };
            let results: Retained<NSArray<AnyObject>> = match unsafe { Retained::retain(results) } {
                Some(r) => r,
                None => {
                    finish_if_done(&p.collected);
                    return;
                }
            };
            let count = results.count();
            if count == 0 {
                // Cancelled (or empty) -> deliver an empty selection.
                if let Some(cb) = p.collected.lock().unwrap_or_else(PoisonError::into_inner).2.take() {
                    cb(Ok(Vec::new()));
                }
                return;
            }
            p.collected.lock().unwrap_or_else(PoisonError::into_inner).1 = count;
            let type_id = NSString::from_str("public.item");
            for i in 0..count {
                let result = results.objectAtIndex(i);
                let collected = Arc::clone(&p.collected);
                let collected_for_block = Arc::clone(&collected);
                // SAFETY: load each item's file representation; copy it inside the completion block.
                unsafe {
                    let provider: *mut AnyObject = msg_send![&*result, itemProvider];
                    let completion = RcBlock::new(move |url: *mut AnyObject, _err: *mut NSError| {
                        {
                            let mut g = collected_for_block.lock().unwrap_or_else(PoisonError::into_inner);
                            if let Some((path, is_video)) = copy_into_cache(url) {
                                let mime = mime_for(&path, is_video);
                                g.0.push(PickedMedia { path, mime_type: mime, is_video });
                            }
                            g.1 = g.1.saturating_sub(1);
                        }
                        finish_if_done(&collected_for_block);
                    });
                    if provider.is_null() {
                        {
                            let mut g = collected.lock().unwrap_or_else(PoisonError::into_inner);
                            g.1 = g.1.saturating_sub(1);
                        }
                        finish_if_done(&collected);
                        continue;
                    }
                    let _: *mut AnyObject = msg_send![
                        provider,
                        loadFileRepresentationForTypeIdentifier: &*type_id,
                        completionHandler: &*completion
                    ];
                    std::mem::forget(completion);
                }
            }
        }
    }
);

/// The iOS photo-picker backend.
pub struct IosPhotoPicker;

impl PhotoPicker for IosPhotoPicker {
    fn pick(&self, options: &PhotoPickerOptions, callback: PhotosPickCallback) {
        let Some(mtm) = MainThreadMarker::new() else {
            callback(Err(SdkError::Failed("photo picker must run on the main thread".into())));
            return;
        };
        let Some(top) = crate::sdk::top_view_controller(mtm) else {
            callback(Err(SdkError::Unavailable("no view controller to present the picker".into())));
            return;
        };
        let limit: isize = if options.allow_multiple {
            isize::try_from(options.max).unwrap_or(0)
        } else {
            1
        };
        let collected = Arc::new(Mutex::new((Vec::new(), 0usize, Some(callback))));
        *pending().lock().unwrap_or_else(PoisonError::into_inner) =
            Some(Pending { collected: Arc::clone(&collected) });

        // SAFETY: build PHPickerConfiguration + PHPickerViewController and present it.
        unsafe {
            let config: *mut AnyObject = msg_send![class_ptr("PHPickerConfiguration"), new];
            let _: () = msg_send![config, setSelectionLimit: limit];
            let filter: *mut AnyObject = match options.filter {
                MediaFilter::Images => msg_send![class_ptr("PHPickerFilter"), imagesFilter],
                MediaFilter::Videos => msg_send![class_ptr("PHPickerFilter"), videosFilter],
                MediaFilter::All => std::ptr::null_mut(),
            };
            if !filter.is_null() {
                let _: () = msg_send![config, setFilter: filter];
            }
            let picker: *mut AnyObject = msg_send![class_ptr("PHPickerViewController"), alloc];
            let picker: *mut AnyObject = msg_send![picker, initWithConfiguration: config];

            let delegate: Retained<ScionPhotoPickerDelegate> =
                msg_send![mtm.alloc::<ScionPhotoPickerDelegate>(), init];
            let _: () = msg_send![picker, setDelegate: &*delegate];
            DELEGATE.with(|c| *c.borrow_mut() = Some(delegate));

            let nil: *mut AnyObject = std::ptr::null_mut();
            let _: () = msg_send![&*top, presentViewController: picker, animated: true, completion: nil];
            let _: () = msg_send![picker, release];
        }
    }
}

/// Looks up an Objective-C class by name at runtime (the Photos UI classes are not in `objc2`).
fn class_ptr(name: &str) -> &'static objc2::runtime::AnyClass {
    objc2::runtime::AnyClass::get(&std::ffi::CString::new(name).unwrap())
        .unwrap_or_else(|| panic!("class {name} not found; is PhotosUI linked?"))
}
