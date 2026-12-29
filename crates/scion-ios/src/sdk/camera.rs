//! iOS camera via `AVCaptureSession` (AVFoundation): a live preview `PlatformView`
//! ([`CAMERA_PREVIEW_SLOT`] backed by `AVCaptureVideoPreviewLayer`), still photo capture
//! (`AVCapturePhotoOutput`), movie recording (`AVCaptureMovieFileOutput`), torch/zoom/camera
//! switching, and continuous QR decoding (`AVCaptureMetadataOutput`) delivered to
//! [`scion_platform::qr`]. The QR scanner slot ([`QR_SCANNER_SLOT`]) shares the same session.
//!
//! AVFoundation is linked only here (module compiled solely under `sdk-camera`).

use std::cell::RefCell;
use std::sync::{Mutex, PoisonError};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObject, NSObjectProtocol};
use objc2::{MainThreadMarker, MainThreadOnly, class, define_class, msg_send};
use objc2_foundation::{NSArray, NSError, NSString};
use objc2_ui_kit::UIView;
use scion_platform::sdk::camera::{
    CameraController, CameraFacing, CaptureCallback, CapturedMedia, SdkError, CAMERA_PREVIEW_SLOT,
    QR_SCANNER_SLOT,
};

use crate::embed::{PlatformViewHandlers, register_platform_view_with};

// Force-link AVFoundation only when this module is compiled (sdk-camera).
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}

// Stable AVFoundation string constant values (avoid linking the typed framework crate):
//   AVMediaTypeVideo == "vide", AVMetadataObjectTypeQRCode == "org.iso.QRCode",
//   AVCaptureDeviceTypeBuiltInWideAngleCamera == "AVCaptureDeviceTypeBuiltInWideAngleCamera".
const MEDIA_TYPE_VIDEO: &str = "vide";
const METADATA_TYPE_QR: &str = "org.iso.QRCode";
const DEVICE_TYPE_WIDE: &str = "AVCaptureDeviceTypeBuiltInWideAngleCamera";

// AVCaptureDevicePosition.
const POSITION_BACK: isize = 1;
const POSITION_FRONT: isize = 2;

#[derive(Default)]
struct Session {
    session: Option<usize>,
    input: Option<usize>,
    device: Option<usize>,
    photo_output: Option<usize>,
    movie_output: Option<usize>,
    facing: CameraFacing,
    recording_path: Option<std::path::PathBuf>,
    /// Mounted preview and QR scanner views.
    previews: usize,
}

fn session_state() -> &'static Mutex<Session> {
    static S: std::sync::OnceLock<Mutex<Session>> = std::sync::OnceLock::new();
    S.get_or_init(|| Mutex::new(Session::default()))
}

fn photo_pending() -> &'static Mutex<Option<CaptureCallback>> {
    static P: std::sync::OnceLock<Mutex<Option<CaptureCallback>>> = std::sync::OnceLock::new();
    P.get_or_init(|| Mutex::new(None))
}

fn movie_pending() -> &'static Mutex<Option<CaptureCallback>> {
    static P: std::sync::OnceLock<Mutex<Option<CaptureCallback>>> = std::sync::OnceLock::new();
    P.get_or_init(|| Mutex::new(None))
}

thread_local! {
    static PHOTO_DELEGATE: RefCell<Option<Retained<ScionPhotoCaptureDelegate>>> = const { RefCell::new(None) };
    static MOVIE_DELEGATE: RefCell<Option<Retained<ScionMovieDelegate>>> = const { RefCell::new(None) };
    static META_DELEGATE: RefCell<Option<Retained<ScionMetadataDelegate>>> = const { RefCell::new(None) };
}

fn ptr(p: Option<usize>) -> Option<*mut AnyObject> {
    p.map(|v| v as *mut AnyObject)
}

/// Finds an `AVCaptureDevice` for `facing` via a discovery session; returns a +0 reference.
fn discover_device(facing: CameraFacing) -> *mut AnyObject {
    let position = if matches!(facing, CameraFacing::Front) { POSITION_FRONT } else { POSITION_BACK };
    // SAFETY: standard AVCaptureDeviceDiscoverySession query for the wide-angle camera.
    unsafe {
        let type_wide = NSString::from_str(DEVICE_TYPE_WIDE);
        let types = NSArray::from_retained_slice(&[type_wide]);
        let media = NSString::from_str(MEDIA_TYPE_VIDEO);
        let discovery: *mut AnyObject = msg_send![
            class!(AVCaptureDeviceDiscoverySession),
            discoverySessionWithDeviceTypes: &*types,
            mediaType: &*media,
            position: position
        ];
        if discovery.is_null() {
            return std::ptr::null_mut();
        }
        let devices: *mut NSArray<AnyObject> = msg_send![discovery, devices];
        if devices.is_null() {
            return std::ptr::null_mut();
        }
        let count: usize = msg_send![devices, count];
        if count == 0 {
            // Fall back to the default video device.
            let media = NSString::from_str(MEDIA_TYPE_VIDEO);
            return msg_send![class!(AVCaptureDevice), defaultDeviceWithMediaType: &*media];
        }
        msg_send![devices, objectAtIndex: 0usize]
    }
}

/// Lazily builds the capture session (preview + QR metadata + photo + movie outputs).
/// [`sync_running`] starts it.
fn ensure_session(mtm: MainThreadMarker) {
    {
        if session_state().lock().unwrap_or_else(PoisonError::into_inner).session.is_some() {
            return;
        }
    }
    // SAFETY: build and wire an AVCaptureSession on the main thread.
    unsafe {
        let session: *mut AnyObject = msg_send![class!(AVCaptureSession), new];
        let _: () = msg_send![session, beginConfiguration];

        let device = discover_device(CameraFacing::Back);
        let mut input: *mut AnyObject = std::ptr::null_mut();
        if !device.is_null() {
            let mut err: *mut NSError = std::ptr::null_mut();
            input = msg_send![class!(AVCaptureDeviceInput), deviceInputWithDevice: device, error: &mut err];
            let can_add: bool = if input.is_null() { false } else { msg_send![session, canAddInput: input] };
            if can_add {
                let _: () = msg_send![session, addInput: input];
            }
        }

        let photo_output: *mut AnyObject = msg_send![class!(AVCapturePhotoOutput), new];
        let can_photo: bool = msg_send![session, canAddOutput: photo_output];
        if can_photo {
            let _: () = msg_send![session, addOutput: photo_output];
        }

        let movie_output: *mut AnyObject = msg_send![class!(AVCaptureMovieFileOutput), new];
        let can_movie: bool = msg_send![session, canAddOutput: movie_output];
        if can_movie {
            let _: () = msg_send![session, addOutput: movie_output];
        }

        // QR metadata output + delegate on the main queue.
        let meta_output: *mut AnyObject = msg_send![class!(AVCaptureMetadataOutput), new];
        let can_meta: bool = msg_send![session, canAddOutput: meta_output];
        if can_meta {
            let _: () = msg_send![session, addOutput: meta_output];
            let delegate: Retained<ScionMetadataDelegate> =
                msg_send![mtm.alloc::<ScionMetadataDelegate>(), init];
            let main_queue: *mut AnyObject = {
                // dispatch_get_main_queue()
                dispatch_get_main_queue_ptr()
            };
            let _: () = msg_send![meta_output, setMetadataObjectsDelegate: &*delegate, queue: main_queue];
            let qr_type = NSString::from_str(METADATA_TYPE_QR);
            let qr_types = NSArray::from_retained_slice(&[qr_type]);
            let available: *mut NSArray<AnyObject> = msg_send![meta_output, availableMetadataObjectTypes];
            if !available.is_null() {
                let acount: usize = msg_send![available, count];
                if acount > 0 {
                    let _: () = msg_send![meta_output, setMetadataObjectTypes: &*qr_types];
                }
            }
            META_DELEGATE.with(|c| *c.borrow_mut() = Some(delegate));
        }

        let _: () = msg_send![session, commitConfiguration];

        {
            let mut st = session_state().lock().unwrap_or_else(PoisonError::into_inner);
            st.session = Some(session as usize);
            st.input = if input.is_null() { None } else { Some(input as usize) };
            st.device = if device.is_null() { None } else { Some(device as usize) };
            st.photo_output = if can_photo { Some(photo_output as usize) } else { None };
            st.movie_output = if can_movie { Some(movie_output as usize) } else { None };
            st.facing = CameraFacing::Back;
        }
        // Retain the session for the process lifetime.
        let _: *mut AnyObject = msg_send![session, retain];
    }
}

/// `dispatch_get_main_queue()` as a raw pointer (the symbol is a global, not a function on iOS).
fn dispatch_get_main_queue_ptr() -> *mut AnyObject {
    unsafe extern "C" {
        static _dispatch_main_q: AnyObject;
    }
    // Taking the address of the global main dispatch-queue object (no deref) is safe.
    std::ptr::addr_of!(_dispatch_main_q) as *mut AnyObject
}

/// Runs the session while a preview is mounted, a photo is pending or a movie is recording, and
/// stops it otherwise. Off the main thread, because both calls block.
fn sync_running() {
    let block = RcBlock::new(|| {
        settle_running();
    });
    // dispatch_async to a global queue.
    let queue = dispatch_get_global_queue_ptr();
    dispatch_async_block(queue, &block);
    // (RcBlock derefs to Block for the call above.)
}

/// [`sync_running`] on this thread. A capture without a running preview waits for it, because
/// AVFoundation refuses one on a stopped session.
fn settle_running() {
    static RUNNING: Mutex<()> = Mutex::new(());
    // One at a time, each reading the need afresh, so the last one always settles it.
    let _guard = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    let photo = photo_pending()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_some();
    let (session, needed) = {
        let st = session_state()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        (
            ptr(st.session),
            photo || st.previews > 0 || st.recording_path.is_some(),
        )
    };
    let Some(session) = session else { return };
    // SAFETY: the session is retained for the process lifetime; startRunning and stopRunning
    // are safe to call from any thread.
    unsafe {
        let running: bool = msg_send![session, isRunning];
        if needed && !running {
            let _: () = msg_send![session, startRunning];
        } else if !needed && running {
            let _: () = msg_send![session, stopRunning];
        }
    }
}

/// Whether `output` can capture video now: AVFoundation raises an exception when a capture starts
/// without an active, enabled connection, which is what denied camera access leaves.
fn video_connection_ready(output: *mut AnyObject) -> Result<(), SdkError> {
    use scion_platform::sdk::PermissionStatus;
    let media = NSString::from_str(MEDIA_TYPE_VIDEO);
    // SAFETY: `output` is a live AVCaptureOutput; the connection is nil when it has no video input.
    let ready = unsafe {
        let connection: *mut AnyObject = msg_send![output, connectionWithMediaType: &*media];
        if connection.is_null() {
            false
        } else {
            let active: bool = msg_send![connection, isActive];
            let enabled: bool = msg_send![connection, isEnabled];
            active && enabled
        }
    };
    if ready {
        return Ok(());
    }
    Err(match av_media_auth(MEDIA_TYPE_VIDEO) {
        PermissionStatus::Denied | PermissionStatus::Restricted => {
            SdkError::Denied("camera access is not allowed".into())
        }
        _ => SdkError::Unavailable("no active camera connection".into()),
    })
}

fn dispatch_get_global_queue_ptr() -> *mut AnyObject {
    unsafe extern "C" {
        fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut AnyObject;
    }
    // SAFETY: returns the default-priority global concurrent queue.
    unsafe { dispatch_get_global_queue(0, 0) }
}

fn dispatch_async_block(queue: *mut AnyObject, block: &block2::Block<dyn Fn()>) {
    unsafe extern "C" {
        fn dispatch_async(queue: *mut AnyObject, block: *const std::ffi::c_void);
    }
    // SAFETY: dispatch_async copies the block; `queue` is a valid dispatch queue.
    unsafe {
        dispatch_async(queue, block as *const _ as *const std::ffi::c_void);
    }
}

// ---------------------------------------------------------------------------------------------
// Delegates
// ---------------------------------------------------------------------------------------------

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "ScionCameraMetadataDelegate"]
    struct ScionMetadataDelegate;

    unsafe impl NSObjectProtocol for ScionMetadataDelegate {}

    impl ScionMetadataDelegate {
        #[unsafe(method(captureOutput:didOutputMetadataObjects:fromConnection:))]
        fn did_output(&self, _output: *mut AnyObject, objects: *mut NSArray<AnyObject>, _conn: *mut AnyObject) {
            // SAFETY: each object is an AVMetadataMachineReadableCodeObject with a `stringValue`.
            unsafe {
                if objects.is_null() {
                    return;
                }
                let count: usize = msg_send![objects, count];
                for i in 0..count {
                    let obj: *mut AnyObject = msg_send![objects, objectAtIndex: i];
                    let responds: bool = msg_send![obj, respondsToSelector: objc2::sel!(stringValue)];
                    if !responds {
                        continue;
                    }
                    let value: *mut NSString = msg_send![obj, stringValue];
                    if !value.is_null() {
                        let payload = (*value).to_string();
                        if !payload.is_empty() {
                            let now = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_millis() as u64)
                                .unwrap_or(0);
                            scion_platform::qr::deliver_scanned_qr(payload, now);
                        }
                    }
                }
            }
        }
    }
);

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "ScionPhotoCaptureDelegate"]
    struct ScionPhotoCaptureDelegate;

    unsafe impl NSObjectProtocol for ScionPhotoCaptureDelegate {}

    impl ScionPhotoCaptureDelegate {
        #[unsafe(method(captureOutput:didFinishProcessingPhoto:error:))]
        fn did_finish_photo(&self, _output: *mut AnyObject, photo: *mut AnyObject, error: *mut NSError) {
            let Some(cb) = photo_pending().lock().unwrap_or_else(PoisonError::into_inner).take() else { return };
            sync_running();
            // SAFETY: `photo` is an AVCapturePhoto; `fileDataRepresentation` yields JPEG NSData.
            unsafe {
                if !error.is_null() {
                    let desc: Retained<NSString> = msg_send![error, localizedDescription];
                    cb(Err(SdkError::Failed(desc.to_string())));
                    return;
                }
                let data: *mut AnyObject = msg_send![photo, fileDataRepresentation];
                if data.is_null() {
                    cb(Err(SdkError::Failed("no photo data".into())));
                    return;
                }
                let path = scion_platform::sdk::filesystem::cache_dir()
                    .join(format!("scion-photo-{}.jpg", unique_suffix()));
                let path_ns = NSString::from_str(&path.to_string_lossy());
                let wrote: bool = msg_send![data, writeToFile: &*path_ns, atomically: true];
                if wrote {
                    cb(Ok(CapturedMedia { path, width: 0, height: 0 }));
                } else {
                    cb(Err(SdkError::Failed("failed to write photo to cache".into())));
                }
            }
        }
    }
);

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "ScionMovieDelegate"]
    struct ScionMovieDelegate;

    unsafe impl NSObjectProtocol for ScionMovieDelegate {}

    impl ScionMovieDelegate {
        #[unsafe(method(captureOutput:didFinishRecordingToOutputFileAtURL:fromConnections:error:))]
        fn did_finish_movie(&self, _output: *mut AnyObject, url: *mut AnyObject, _conns: *mut AnyObject, error: *mut NSError) {
            let cb = {
                // Under the session lock, so a `stop_recording` either sees the recording and is
                // answered here, or sees none.
                let mut st = session_state().lock().unwrap_or_else(PoisonError::into_inner);
                st.recording_path = None;
                movie_pending().lock().unwrap_or_else(PoisonError::into_inner).take()
            };
            sync_running();
            let Some(cb) = cb else { return };
            // SAFETY: `url` is the finished movie file URL.
            unsafe {
                if !error.is_null() {
                    let desc: Retained<NSString> = msg_send![error, localizedDescription];
                    cb(Err(SdkError::Failed(desc.to_string())));
                    return;
                }
                let path_ns: *mut NSString = if url.is_null() { std::ptr::null_mut() } else { msg_send![url, path] };
                if path_ns.is_null() {
                    cb(Err(SdkError::Failed("no movie output path".into())));
                    return;
                }
                let path = std::path::PathBuf::from((*path_ns).to_string());
                cb(Ok(CapturedMedia { path, width: 0, height: 0 }));
            }
        }
    }
);

fn unique_suffix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// Preview PlatformView (AVCaptureVideoPreviewLayer-backed UIView)
// ---------------------------------------------------------------------------------------------

define_class!(
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionCameraPreviewView"]
    struct ScionCameraPreviewView;

    impl ScionCameraPreviewView {
        #[unsafe(method(layerClass))]
        fn layer_class() -> &'static AnyClass {
            class!(AVCaptureVideoPreviewLayer)
        }
    }
);

fn create_preview_view(_params: &str, mtm: MainThreadMarker) -> Retained<UIView> {
    ensure_session(mtm);
    session_state()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .previews += 1;
    sync_running();
    // SAFETY: wire the preview layer to the shared session.
    unsafe {
        let view: Retained<ScionCameraPreviewView> =
            msg_send![mtm.alloc::<ScionCameraPreviewView>(), init];
        if let Some(session) = ptr(session_state().lock().unwrap_or_else(PoisonError::into_inner).session) {
            let layer: *mut AnyObject = msg_send![&*view, layer];
            let _: () = msg_send![layer, setSession: session];
            let gravity = NSString::from_str("AVLayerVideoGravityResizeAspectFill");
            let _: () = msg_send![layer, setVideoGravity: &*gravity];
        }
        view.into_super()
    }
}

/// A preview left the screen: the camera stops with the last one.
fn release_preview(_view: &UIView, _mtm: MainThreadMarker) {
    {
        let mut st = session_state()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        st.previews = st.previews.saturating_sub(1);
    }
    sync_running();
}

// ---------------------------------------------------------------------------------------------
// Controller
// ---------------------------------------------------------------------------------------------

/// The iOS camera backend.
pub struct IosCamera;

impl CameraController for IosCamera {
    fn capture_photo(&self, callback: CaptureCallback) {
        let Some(mtm) = MainThreadMarker::new() else {
            callback(Err(SdkError::Failed("camera must be driven on the main thread".into())));
            return;
        };
        ensure_session(mtm);
        let Some(output) = ptr(session_state().lock().unwrap_or_else(PoisonError::into_inner).photo_output) else {
            callback(Err(SdkError::Unavailable("no photo output".into())));
            return;
        };
        let refused = {
            let mut pending = photo_pending()
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if pending.is_some() {
                Some(callback)
            } else {
                *pending = Some(callback);
                None
            }
        };
        if let Some(callback) = refused {
            callback(Err(SdkError::Failed(
                "a photo capture is already in progress".into(),
            )));
            return;
        }
        settle_running();
        if let Err(error) = video_connection_ready(output) {
            let callback = photo_pending()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            sync_running();
            if let Some(callback) = callback {
                callback(Err(error));
            }
            return;
        }
        // SAFETY: build default photo settings and trigger capture with the retained delegate.
        unsafe {
            let delegate: Retained<ScionPhotoCaptureDelegate> =
                msg_send![mtm.alloc::<ScionPhotoCaptureDelegate>(), init];
            let settings: *mut AnyObject = msg_send![class!(AVCapturePhotoSettings), photoSettings];
            let _: () = msg_send![output, capturePhotoWithSettings: settings, delegate: &*delegate];
            PHOTO_DELEGATE.with(|c| *c.borrow_mut() = Some(delegate));
        }
    }

    fn start_recording(&self) -> Result<(), SdkError> {
        let Some(mtm) = MainThreadMarker::new() else {
            return Err(SdkError::Failed("camera must be driven on the main thread".into()));
        };
        ensure_session(mtm);
        let output = ptr(session_state().lock().unwrap_or_else(PoisonError::into_inner).movie_output);
        let Some(output) = output else {
            return Err(SdkError::Unavailable("no movie output".into()));
        };
        let path = scion_platform::sdk::filesystem::cache_dir()
            .join(format!("scion-video-{}.mov", unique_suffix()));
        {
            // Set before recording starts: a failed start clears it from another thread.
            let mut st = session_state()
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if st.recording_path.is_some() {
                return Err(SdkError::Failed(
                    "a recording is already in progress".into(),
                ));
            }
            st.recording_path = Some(path.clone());
        }
        settle_running();
        if let Err(error) = video_connection_ready(output) {
            session_state()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .recording_path = None;
            sync_running();
            return Err(error);
        }
        // SAFETY: start recording to a file URL with the retained delegate.
        unsafe {
            let delegate: Retained<ScionMovieDelegate> = msg_send![mtm.alloc::<ScionMovieDelegate>(), init];
            let path_ns = NSString::from_str(&path.to_string_lossy());
            let url: *mut AnyObject = msg_send![class!(NSURL), fileURLWithPath: &*path_ns];
            let _: () = msg_send![output, startRecordingToOutputFileURL: url, recordingDelegate: &*delegate];
            MOVIE_DELEGATE.with(|c| *c.borrow_mut() = Some(delegate));
        }
        Ok(())
    }

    fn stop_recording(&self, callback: CaptureCallback) {
        let output = ptr(session_state().lock().unwrap_or_else(PoisonError::into_inner).movie_output);
        let Some(output) = output else {
            callback(Err(SdkError::Unavailable("no movie output".into())));
            return;
        };
        let refused = {
            let st = session_state()
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut pending = movie_pending()
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if st.recording_path.is_none() {
                Some((callback, "no recording in progress"))
            } else if pending.is_some() {
                Some((callback, "the recording is already stopping"))
            } else {
                *pending = Some(callback);
                None
            }
        };
        if let Some((callback, reason)) = refused {
            callback(Err(SdkError::Failed(reason.into())));
            return;
        }
        // SAFETY: stops recording; the movie delegate fires the callback with the file.
        unsafe { let _: () = msg_send![output, stopRecording]; }
    }

    fn toggle_torch(&self, on: bool) {
        let device = ptr(session_state().lock().unwrap_or_else(PoisonError::into_inner).device);
        let Some(device) = device else { return };
        // SAFETY: torch mode requires locking the device for configuration.
        unsafe {
            let has_torch: bool = msg_send![device, hasTorch];
            if !has_torch {
                return;
            }
            let mut err: *mut NSError = std::ptr::null_mut();
            let locked: bool = msg_send![device, lockForConfiguration: &mut err];
            if locked {
                // AVCaptureTorchMode: off = 0, on = 1.
                let mode: isize = if on { 1 } else { 0 };
                let _: () = msg_send![device, setTorchMode: mode];
                let _: () = msg_send![device, unlockForConfiguration];
            }
        }
    }

    fn switch_camera(&self, facing: CameraFacing) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        ensure_session(mtm);
        let (session, old_input) = {
            let st = session_state().lock().unwrap_or_else(PoisonError::into_inner);
            (ptr(st.session), ptr(st.input))
        };
        let Some(session) = session else { return };
        let new_device = discover_device(facing);
        if new_device.is_null() {
            return;
        }
        // SAFETY: swap the session's video input to the device for `facing`.
        unsafe {
            let mut err: *mut NSError = std::ptr::null_mut();
            let new_input: *mut AnyObject =
                msg_send![class!(AVCaptureDeviceInput), deviceInputWithDevice: new_device, error: &mut err];
            if new_input.is_null() {
                return;
            }
            let _: () = msg_send![session, beginConfiguration];
            if let Some(old) = old_input {
                let _: () = msg_send![session, removeInput: old];
            }
            let can_add: bool = msg_send![session, canAddInput: new_input];
            if can_add {
                let _: () = msg_send![session, addInput: new_input];
                let _: *mut AnyObject = msg_send![new_input, retain];
                let mut st = session_state().lock().unwrap_or_else(PoisonError::into_inner);
                st.input = Some(new_input as usize);
                st.device = Some(new_device as usize);
                st.facing = facing;
            } else if let Some(old) = old_input {
                let _: () = msg_send![session, addInput: old];
            }
            let _: () = msg_send![session, commitConfiguration];
        }
    }

    fn set_zoom(&self, factor: f32) {
        let device = ptr(session_state().lock().unwrap_or_else(PoisonError::into_inner).device);
        let Some(device) = device else { return };
        // SAFETY: zoom requires locking the device for configuration; clamp to the device maximum.
        unsafe {
            let mut err: *mut NSError = std::ptr::null_mut();
            let locked: bool = msg_send![device, lockForConfiguration: &mut err];
            if locked {
                let max_zoom: f64 = msg_send![device, maxAvailableVideoZoomFactor];
                let clamped = (factor as f64).clamp(1.0, if max_zoom > 0.0 { max_zoom } else { 1.0 });
                let _: () = msg_send![device, setVideoZoomFactor: clamped];
                let _: () = msg_send![device, unlockForConfiguration];
            }
        }
    }
}

/// Camera (video) capture authorization status (for `permissions::status(Permission::Camera)`).
pub fn permission_status() -> scion_platform::sdk::PermissionStatus {
    av_media_auth(MEDIA_TYPE_VIDEO)
}

/// Requests camera capture access, returning the status after prompting.
pub fn request_permission() -> scion_platform::sdk::PermissionStatus {
    av_media_request(MEDIA_TYPE_VIDEO)
}

/// Maps `AVCaptureDevice.authorizationStatusForMediaType:` to [`PermissionStatus`].
pub(crate) fn av_media_auth(media: &str) -> scion_platform::sdk::PermissionStatus {
    use scion_platform::sdk::PermissionStatus;
    let media_ns = NSString::from_str(media);
    // SAFETY: class method returning AVAuthorizationStatus (0 notDetermined,1 restricted,2 denied,3 authorized).
    let status: isize = unsafe {
        msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: &*media_ns]
    };
    match status {
        3 => PermissionStatus::Granted,
        2 => PermissionStatus::Denied,
        1 => PermissionStatus::Restricted,
        _ => PermissionStatus::NotDetermined,
    }
}

/// Triggers `requestAccessForMediaType:` (async prompt) and returns the current status.
pub(crate) fn av_media_request(media: &str) -> scion_platform::sdk::PermissionStatus {
    let media_ns = NSString::from_str(media);
    let noop = RcBlock::new(|_granted: objc2::runtime::Bool| {});
    // SAFETY: standard async authorization request; the no-op block is retained for its lifetime.
    unsafe {
        let _: () = msg_send![
            class!(AVCaptureDevice),
            requestAccessForMediaType: &*media_ns,
            completionHandler: &*noop
        ];
    }
    std::mem::forget(noop);
    av_media_auth(media)
}

/// Registers the camera + QR preview `PlatformView` slots and installs the controller. Call at
/// boot on the main thread.
pub fn install() {
    if let Some(mtm) = MainThreadMarker::new() {
        register_platform_view_with(
            CAMERA_PREVIEW_SLOT,
            mtm,
            PlatformViewHandlers {
                create: Box::new(create_preview_view),
                update: None,
                unmount: Some(Box::new(release_preview)),
            },
        );
        register_platform_view_with(
            QR_SCANNER_SLOT,
            mtm,
            PlatformViewHandlers {
                create: Box::new(create_preview_view),
                update: None,
                unmount: Some(Box::new(release_preview)),
            },
        );
    }
    scion_platform::sdk::camera::install(IosCamera);
}
