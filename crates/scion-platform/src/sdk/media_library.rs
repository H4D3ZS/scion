//! `scion::sdk::media_library` — save images and videos the app produced into the device's media
//! library (iOS `PHPhotoLibrary`, Android `MediaStore`). Saving is asynchronous and reports success
//! or a typed error via a one-shot callback.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

pub use super::SdkError;

/// A one-shot save-result callback (the saved asset identifier/URI on success).
pub type SaveCallback = Box<dyn FnOnce(Result<String, SdkError>) + Send>;

/// The native media-library backend.
pub trait MediaLibrary: Send + Sync {
    /// Saves the image at `path` into the library, reporting the new asset id/URI.
    fn save_image(&self, path: &Path, callback: SaveCallback);
    /// Saves the video at `path` into the library, reporting the new asset id/URI.
    fn save_video(&self, path: &Path, callback: SaveCallback);
}

type Provider = Arc<dyn MediaLibrary>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

/// The installed backend. The lock is released before it is called, because a backend may run a
/// callback at once and that callback may use this module again.
fn backend() -> Option<Provider> {
    registry()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Installs the native media-library backend (host only).
pub fn install(provider: impl MediaLibrary + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(provider));
}

fn ensure_exists(path: &Path) -> Result<PathBuf, SdkError> {
    if path.is_file() {
        Ok(path.to_path_buf())
    } else {
        Err(SdkError::Failed(format!("no file at {}", path.display())))
    }
}

/// Saves an image file into the device library. Without a backend, `callback` fires with
/// [`SdkError::Unavailable`]; a missing source file fails with [`SdkError::Failed`] before any
/// native work.
pub fn save_image(path: impl AsRef<Path>, callback: SaveCallback) {
    match ensure_exists(path.as_ref()) {
        Err(e) => callback(Err(e)),
        Ok(p) => match backend() {
            Some(b) => b.save_image(&p, callback),
            None => callback(Err(SdkError::Unavailable(
                "no media-library backend installed".into(),
            ))),
        },
    }
}

/// Saves a video file into the device library. See [`save_image`] for error behavior.
pub fn save_video(path: impl AsRef<Path>, callback: SaveCallback) {
    match ensure_exists(path.as_ref()) {
        Err(e) => callback(Err(e)),
        Ok(p) => match backend() {
            Some(b) => b.save_video(&p, callback),
            None => callback(Err(SdkError::Unavailable(
                "no media-library backend installed".into(),
            ))),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn missing_file_fails_before_backend() {
        let (tx, rx) = mpsc::channel();
        save_image("/no/such/file.jpg", Box::new(move |r| tx.send(r).unwrap()));
        assert!(matches!(rx.recv().unwrap(), Err(SdkError::Failed(_))));
    }

    #[test]
    fn existing_file_without_backend_is_unavailable() {
        let f = std::env::temp_dir().join("scion-media-lib-test.bin");
        std::fs::write(&f, b"x").unwrap();
        let (tx, rx) = mpsc::channel();
        save_video(&f, Box::new(move |r| tx.send(r).unwrap()));
        assert!(matches!(rx.recv().unwrap(), Err(SdkError::Unavailable(_))));
        let _ = std::fs::remove_file(&f);
    }
}
