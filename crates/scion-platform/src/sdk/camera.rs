//! `scion::sdk::camera` — a live camera preview surface plus photo/video capture, torch, zoom,
//! camera switching and QR scanning.
//!
//! The preview is a native `PlatformView` ([`CAMERA_PREVIEW_SLOT`]); capture and camera controls go
//! through the installed [`CameraController`] backend (iOS `AVCaptureSession`, Android `Camera2`).
//! QR payloads scanned from the live feed arrive on the shared [`crate::qr`] queue, so the
//! [`QR_SCANNER_SLOT`] preview and `drain_scanned_qr` keep working unchanged.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

pub use super::SdkError;
pub use crate::qr::QR_SCANNER_SLOT;

/// `PlatformView` slot name for the live camera preview (`cx.platform_view(CAMERA_PREVIEW_SLOT)`).
pub const CAMERA_PREVIEW_SLOT: &str = "scion.camera";

/// Which physical camera to use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraFacing {
    /// The rear/world-facing camera (the default).
    #[default]
    Back,
    /// The front/selfie camera.
    Front,
}

/// A captured still image or recorded clip on the local filesystem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedMedia {
    /// Local filesystem path to the captured JPEG (photo) or MP4/MOV (video).
    pub path: PathBuf,
    /// Pixel width, when known (`0` for video or when unavailable).
    pub width: u32,
    /// Pixel height, when known (`0` for video or when unavailable).
    pub height: u32,
}

/// A one-shot capture result callback.
pub type CaptureCallback = Box<dyn FnOnce(Result<CapturedMedia, SdkError>) + Send>;

/// The native camera backend driving capture and the preview session.
pub trait CameraController: Send + Sync {
    /// Captures a still photo, delivering the file asynchronously.
    fn capture_photo(&self, callback: CaptureCallback);
    /// Begins recording video to a backend-chosen temporary file.
    ///
    /// # Errors
    /// When recording cannot start (already recording, no capture device, permission denied).
    fn start_recording(&self) -> Result<(), SdkError>;
    /// Stops recording, delivering the finished clip asynchronously.
    fn stop_recording(&self, callback: CaptureCallback);
    /// Turns the torch (flash LED) on or off.
    fn toggle_torch(&self, on: bool);
    /// Switches the active camera to `facing`.
    fn switch_camera(&self, facing: CameraFacing);
    /// Sets the zoom factor (`1.0` = no zoom); clamped by the backend to the device range.
    fn set_zoom(&self, factor: f32);
}

type Provider = Box<dyn CameraController>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

fn with_backend<R>(f: impl FnOnce(&dyn CameraController) -> R, unavailable: impl FnOnce() -> R) -> R {
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        Some(p) => f(p.as_ref()),
        None => unavailable(),
    }
}

/// Installs the native camera backend (host only; apps never call this).
pub fn install(controller: impl CameraController + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(controller));
}

/// Captures a still photo. Without a backend, `callback` fires with [`SdkError::Unavailable`].
pub fn capture_photo(callback: CaptureCallback) {
    let guard = registry().lock().unwrap_or_else(PoisonError::into_inner);
    match guard.as_ref() {
        Some(c) => c.capture_photo(callback),
        None => callback(Err(SdkError::Unavailable("no camera backend installed".into()))),
    }
}

/// Begins recording video.
///
/// # Errors
/// [`SdkError::Unavailable`] when no backend is installed, else whatever the backend reports.
pub fn start_recording() -> Result<(), SdkError> {
    with_backend(
        |c| c.start_recording(),
        || Err(SdkError::Unavailable("no camera backend installed".into())),
    )
}

/// Stops recording, delivering the clip. Without a backend, `callback` fires with
/// [`SdkError::Unavailable`].
pub fn stop_recording(callback: CaptureCallback) {
    let guard = registry().lock().unwrap_or_else(PoisonError::into_inner);
    match guard.as_ref() {
        Some(c) => c.stop_recording(callback),
        None => callback(Err(SdkError::Unavailable("no camera backend installed".into()))),
    }
}

/// Turns the torch on or off (no-op without a backend).
pub fn toggle_torch(on: bool) {
    with_backend(|c| c.toggle_torch(on), || {});
}

/// Switches the active camera (no-op without a backend).
pub fn switch_camera(facing: CameraFacing) {
    with_backend(|c| c.switch_camera(facing), || {});
}

/// Sets the zoom factor (no-op without a backend).
pub fn set_zoom(factor: f32) {
    with_backend(|c| c.set_zoom(factor), || {});
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn no_backend_capture_errors_cleanly() {
        let (tx, rx) = mpsc::channel();
        capture_photo(Box::new(move |r| tx.send(r).unwrap()));
        assert!(matches!(rx.recv().unwrap(), Err(SdkError::Unavailable(_))));
        assert!(matches!(start_recording(), Err(SdkError::Unavailable(_))));
        // Control calls are no-ops without a backend (must not panic).
        toggle_torch(true);
        switch_camera(CameraFacing::Front);
        set_zoom(2.0);
    }

    #[test]
    fn preview_slot_names_are_stable() {
        assert_eq!(CAMERA_PREVIEW_SLOT, "scion.camera");
        assert_eq!(QR_SCANNER_SLOT, "scion.qr_scanner");
    }
}
