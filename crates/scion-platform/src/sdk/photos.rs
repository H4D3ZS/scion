//! `scion::sdk::photos` — the system photo/video picker (iOS `PHPickerViewController`, Android
//! `ACTION_PICK_IMAGES` / the Photo Picker). Selection is asynchronous: picked items (or an empty
//! cancel / error) arrive via a one-shot callback. On iOS 14+ and Android 13+ the modern pickers
//! run out-of-process and require no library permission.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

pub use super::SdkError;

/// What kinds of media the picker should offer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaFilter {
    /// Still images only (the default).
    #[default]
    Images,
    /// Videos only.
    Videos,
    /// Both images and videos.
    All,
}

/// Options controlling the picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhotoPickerOptions {
    /// Which media kinds to offer.
    pub filter: MediaFilter,
    /// Allow selecting more than one item.
    pub allow_multiple: bool,
    /// Maximum selection count (`0` = backend default/unbounded). Ignored when not multiple.
    pub max: usize,
}

impl Default for PhotoPickerOptions {
    fn default() -> Self {
        Self { filter: MediaFilter::Images, allow_multiple: false, max: 0 }
    }
}

/// One picked photo or video, copied into the app cache so it is readable with `std::fs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickedMedia {
    /// Local filesystem path to the copied item.
    pub path: PathBuf,
    /// MIME type (e.g. `image/jpeg`, `video/mp4`), if resolvable.
    pub mime_type: String,
    /// Whether the item is a video (`false` = image).
    pub is_video: bool,
}

/// A one-shot picker-result callback (empty vec = the user cancelled).
pub type PhotosPickCallback = Box<dyn FnOnce(Result<Vec<PickedMedia>, SdkError>) + Send>;

/// The native photo-picker backend.
pub trait PhotoPicker: Send + Sync {
    /// Presents the picker, delivering the result to `callback` asynchronously.
    fn pick(&self, options: &PhotoPickerOptions, callback: PhotosPickCallback);
}

type Provider = Box<dyn PhotoPicker>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

/// Installs the native photo-picker backend (host only).
pub fn install(provider: impl PhotoPicker + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(provider));
}

/// Presents the photo picker. Without a backend, `callback` fires with [`SdkError::Unavailable`].
pub fn pick(options: PhotoPickerOptions, callback: PhotosPickCallback) {
    let guard = registry().lock().unwrap_or_else(PoisonError::into_inner);
    match guard.as_ref() {
        Some(p) => p.pick(&options, callback),
        None => callback(Err(SdkError::Unavailable("no photo picker backend installed".into()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn no_backend_errors_cleanly() {
        let (tx, rx) = mpsc::channel();
        pick(
            PhotoPickerOptions { filter: MediaFilter::All, allow_multiple: true, max: 5 },
            Box::new(move |r| tx.send(r).unwrap()),
        );
        assert!(matches!(rx.recv().unwrap(), Err(SdkError::Unavailable(_))));
    }
}
