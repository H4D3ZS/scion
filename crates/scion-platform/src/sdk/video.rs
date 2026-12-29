//! `scion::sdk::video` — a native video playback surface (iOS `AVPlayer` + `AVPlayerLayer`,
//! Android `VideoView`).
//!
//! The picture is a native `PlatformView` ([`VIDEO_VIEW_SLOT`]); transport (source, play, pause,
//! seek, mute) goes through the installed [`VideoController`] backend, which drives the most
//! recently mounted video surface.

use std::sync::{Mutex, OnceLock, PoisonError};

pub use super::SdkError;

/// `PlatformView` slot name for the video surface (`cx.platform_view(VIDEO_VIEW_SLOT)`).
pub const VIDEO_VIEW_SLOT: &str = "scion.video";

/// The native video backend controlling the mounted video surface.
pub trait VideoController: Send + Sync {
    /// Sets the player source to `uri` (`http(s)://` for streaming, `file://` or an absolute path
    /// for local playback) and prepares it.
    ///
    /// # Errors
    /// When the URI is unsupported or no video surface is mounted.
    fn load(&self, uri: &str) -> Result<(), SdkError>;
    /// Starts/resumes playback.
    fn play(&self);
    /// Pauses playback.
    fn pause(&self);
    /// Seeks to `position_ms` from the start.
    fn seek(&self, position_ms: u64);
    /// Mutes or unmutes audio.
    fn set_muted(&self, muted: bool);
    /// Current playback position in milliseconds (`0` when unknown).
    fn position_ms(&self) -> u64;
    /// Total duration in milliseconds (`0` when unknown / not yet loaded).
    fn duration_ms(&self) -> u64;
}

type Provider = Box<dyn VideoController>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

fn with_backend<R>(f: impl FnOnce(&dyn VideoController) -> R, fallback: impl FnOnce() -> R) -> R {
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        Some(p) => f(p.as_ref()),
        None => fallback(),
    }
}

/// Installs the native video backend (host only).
pub fn install(controller: impl VideoController + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(controller));
}

/// Loads `uri` into the mounted video surface.
///
/// # Errors
/// [`SdkError::Unavailable`] without a backend, else the backend's error.
pub fn load(uri: &str) -> Result<(), SdkError> {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return Err(SdkError::Failed("empty video URI".into()));
    }
    with_backend(
        |c| c.load(trimmed),
        || Err(SdkError::Unavailable("no video backend installed".into())),
    )
}

/// Starts/resumes playback (no-op without a backend).
pub fn play() {
    with_backend(|c| c.play(), || {});
}

/// Pauses playback (no-op without a backend).
pub fn pause() {
    with_backend(|c| c.pause(), || {});
}

/// Seeks to `position_ms` (no-op without a backend).
pub fn seek(position_ms: u64) {
    with_backend(|c| c.seek(position_ms), || {});
}

/// Mutes or unmutes (no-op on Android, or without a backend).
pub fn set_muted(muted: bool) {
    with_backend(|c| c.set_muted(muted), || {});
}

/// Current playback position in milliseconds (`0` without a backend).
#[must_use]
pub fn position_ms() -> u64 {
    with_backend(|c| c.position_ms(), || 0)
}

/// Total duration in milliseconds (`0` without a backend).
#[must_use]
pub fn duration_ms() -> u64 {
    with_backend(|c| c.duration_ms(), || 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_backend_behaves() {
        assert!(matches!(load(""), Err(SdkError::Failed(_))));
        assert!(matches!(load("https://example.com/v.mp4"), Err(SdkError::Unavailable(_))));
        play();
        pause();
        seek(1000);
        set_muted(true);
        assert_eq!(position_ms(), 0);
        assert_eq!(duration_ms(), 0);
        assert_eq!(VIDEO_VIEW_SLOT, "scion.video");
    }
}
