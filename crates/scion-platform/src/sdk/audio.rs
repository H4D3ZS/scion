//! `scion::sdk::audio` — audio playback and recording (iOS `AVAudioPlayer` / `AVAudioRecorder`,
//! Android `MediaPlayer` / `MediaRecorder`).
//!
//! Playback is handle-based: [`play`] returns a [`SoundId`] you can [`pause`], [`resume`], [`stop`]
//! or [`set_volume`] on. Recording is single-session: [`start_recording`] to a path, then
//! [`stop_recording`].

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use scion_core::Failure;

pub use super::SdkError;

/// An opaque handle to a playing sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SoundId(pub u64);

/// The native audio backend.
pub trait AudioBackend: Send + Sync {
    /// Starts playing the audio file at `path`, returning its live handle.
    ///
    /// # Errors
    /// When the file cannot be opened or decoded.
    fn play(&self, id: SoundId, path: &Path, looping: bool, volume: f32) -> Result<(), SdkError>;
    /// Pauses a playing sound (no-op if already paused / unknown).
    fn pause(&self, id: SoundId);
    /// Resumes a paused sound (no-op if unknown).
    fn resume(&self, id: SoundId);
    /// Stops and releases a sound (no-op if unknown).
    fn stop(&self, id: SoundId);
    /// Sets a sound's volume in `0.0..=1.0` (no-op if unknown).
    fn set_volume(&self, id: SoundId, volume: f32);

    /// Starts recording microphone audio to `path` (backend picks the container/codec by
    /// extension).
    ///
    /// # Errors
    /// When already recording or the microphone is unavailable / permission denied.
    fn start_recording(&self, path: &Path) -> Result<(), SdkError>;
    /// Stops recording and returns the finished file path.
    ///
    /// # Errors
    /// When no recording is in progress or finalizing the file fails.
    fn stop_recording(&self) -> Result<PathBuf, SdkError>;
    /// Whether a recording session is currently active.
    fn is_recording(&self) -> bool;
}

type Provider = Box<dyn AudioBackend>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

fn next_id() -> SoundId {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    SoundId(NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Installs the native audio backend, and has a sign-out end what it records (host only).
pub fn install(provider: impl AudioBackend + 'static) {
    scion_core::forgets(PART, forget);
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(provider));
}

/// Plays `path`, returning a handle for later control.
///
/// # Errors
/// [`SdkError::Unavailable`] without a backend, the source file missing, or a backend decode error.
pub fn play(path: impl AsRef<Path>, looping: bool, volume: f32) -> Result<SoundId, SdkError> {
    let path = path.as_ref();
    if !path.is_file() {
        return Err(SdkError::Failed(format!("no audio file at {}", path.display())));
    }
    let id = next_id();
    let guard = registry().lock().unwrap_or_else(PoisonError::into_inner);
    match guard.as_ref() {
        Some(b) => b.play(id, path, looping, volume.clamp(0.0, 1.0)).map(|()| id),
        None => Err(SdkError::Unavailable("no audio backend installed".into())),
    }
}

/// Pauses a sound (no-op without a backend).
pub fn pause(id: SoundId) {
    if let Some(b) = registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        b.pause(id);
    }
}

/// Resumes a paused sound (no-op without a backend).
pub fn resume(id: SoundId) {
    if let Some(b) = registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        b.resume(id);
    }
}

/// Stops and releases a sound (no-op without a backend).
pub fn stop(id: SoundId) {
    if let Some(b) = registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        b.stop(id);
    }
}

/// Sets a sound's volume (no-op without a backend).
pub fn set_volume(id: SoundId, volume: f32) {
    if let Some(b) = registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        b.set_volume(id, volume.clamp(0.0, 1.0));
    }
}

/// What a sign-out calls it.
const PART: &str = "the microphone";

/// Ends the recording of somebody who has signed out. Its file stays: the app has said where it is, so it is the app's to
/// delete, in a part of its own ([`scion_core::forgets`]).
fn forget() -> Result<(), Failure> {
    if !is_recording() {
        return Ok(());
    }
    stop_recording().map(|_| ()).map_err(|e| Failure::Failed(format!("it still records: {e}")))
}

/// Starts recording microphone audio to `path`. A sign-out ends it, and leaves the file.
///
/// # Errors
/// [`SdkError::Unavailable`] without a backend, else the backend's error.
pub fn start_recording(path: impl AsRef<Path>) -> Result<(), SdkError> {
    let guard = registry().lock().unwrap_or_else(PoisonError::into_inner);
    match guard.as_ref() {
        Some(b) => b.start_recording(path.as_ref()),
        None => Err(SdkError::Unavailable("no audio backend installed".into())),
    }
}

/// Stops recording, returning the finished file path.
///
/// # Errors
/// [`SdkError::Unavailable`] without a backend, else the backend's error.
pub fn stop_recording() -> Result<PathBuf, SdkError> {
    let guard = registry().lock().unwrap_or_else(PoisonError::into_inner);
    match guard.as_ref() {
        Some(b) => b.stop_recording(),
        None => Err(SdkError::Unavailable("no audio backend installed".into())),
    }
}

/// Whether a recording session is active (`false` without a backend).
#[must_use]
pub fn is_recording() -> bool {
    registry()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|b| b.is_recording())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_backend_behaves() {
        assert!(matches!(play("/no/file.m4a", false, 1.0), Err(SdkError::Failed(_))));
        assert!(matches!(start_recording("/tmp/x.m4a"), Err(SdkError::Unavailable(_))));
        assert!(matches!(stop_recording(), Err(SdkError::Unavailable(_))));
        assert!(!is_recording());
        // Control calls on an unknown handle must not panic.
        pause(SoundId(1));
        stop(SoundId(1));
        set_volume(SoundId(1), 0.5);
    }
}
