//! `scion::sdk::document_picker` — the system document picker (iOS
//! `UIDocumentPickerViewController`, Android `ACTION_OPEN_DOCUMENT`). Selection is asynchronous:
//! the picked documents (or an error / empty cancel) arrive via a one-shot callback.
//!
//! **With `copy_to_cache` the copies are the app's** ([`sdk::taken`](super::taken)): copy what you want to keep, and
//! delete a file once you have used it. A sign-out deletes them. An app without accounts never signs anybody out, so nothing of Scion's ever deletes them there, and
//! only the system does when it needs room.
//! Without it there is no copy, and no rule of Scion's for the file that `uri` names.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

pub use super::SdkError;

/// Options controlling the picker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentPickerOptions {
    /// Allowed MIME types (empty = any). Mapped to UTTypes on iOS, `EXTRA_MIME_TYPES` on Android.
    pub allowed_mime_types: Vec<String>,
    /// Allow selecting more than one document.
    pub allow_multiple: bool,
    /// Copy the picked documents into the app cache and populate `local_path`.
    pub copy_to_cache: bool,
}

/// One picked document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickedDocument {
    /// Display name.
    pub name: String,
    /// Opaque source URI (`file://`, `content://`, or a security-scoped URL). On iOS with `copy_to_cache` it names the copy.
    pub uri: String,
    /// Local filesystem path when `copy_to_cache` was set (readable with `std::fs`).
    pub local_path: Option<PathBuf>,
    /// MIME type, if resolvable.
    pub mime_type: String,
    /// Size in bytes, if resolvable.
    pub size_bytes: u64,
}

/// A one-shot picker-result callback (empty vec = the user cancelled).
pub type PickCallback = Box<dyn FnOnce(Result<Vec<PickedDocument>, SdkError>) + Send>;

/// The native document-picker backend.
pub trait DocumentPickerProvider: Send + Sync {
    /// Presents the picker, delivering the result to `callback` asynchronously.
    fn pick(&self, options: &DocumentPickerOptions, callback: PickCallback);
}

type Provider = Arc<dyn DocumentPickerProvider>;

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

/// Installs the native document-picker backend (host only).
pub fn install(provider: impl DocumentPickerProvider + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(provider));
}

/// Presents the document picker. Without a backend, `callback` fires with [`SdkError::Unavailable`].
pub fn pick(options: DocumentPickerOptions, callback: PickCallback) {
    let asked = super::asked::Asked::now();
    let callback: PickCallback = Box::new(move |answer| {
        callback(asked.answer(answer, |items: &Vec<PickedDocument>| items.iter().filter_map(|item| item.local_path.clone()).collect()));
    });
    match backend() {
        Some(p) => p.pick(&options, callback),
        None => callback(Err(SdkError::Unavailable("no document picker backend installed".to_string()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn no_backend_errors_cleanly() {
        let (tx, rx) = mpsc::channel();
        pick(DocumentPickerOptions { allow_multiple: true, ..Default::default() }, Box::new(move |r| tx.send(r).unwrap()));
        assert!(matches!(rx.recv().unwrap(), Err(SdkError::Unavailable(_))));
    }
}
