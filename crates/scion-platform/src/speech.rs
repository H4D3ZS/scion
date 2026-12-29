//! Voice dictation interface. Not implemented on iOS or Android yet: neither platform has a
//! recognizer behind it, so starting a session returns [`PlatformError::Unavailable`].

use std::sync::{Mutex, OnceLock, PoisonError};

use crate::{PermissionStatus, PlatformError};

/// Live voice dictation state surfaced in the keyboard-aware composer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DictationState {
    /// Not actively listening.
    #[default]
    Idle,
    /// Streaming microphone audio through the OS recognizer.
    Listening,
    /// OS microphone or speech recognition permission was denied.
    PermissionDenied,
    /// Device or simulator lacks speech recognition hardware/services.
    Unavailable,
}

/// Incremental transcript event emitted by a [`VoiceDictation`] backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DictationEvent {
    /// Live partial hypothesis while the user is speaking.
    Partial(String),
    /// Finalized transcript utterance ready to insert into the composer.
    Final(String),
    /// Recognizer stopped due to permission denial or transient OS error.
    Error(PlatformError),
}

/// Cross-platform voice dictation backend. Scion has no working one yet; [`install`] adds one.
pub trait VoiceDictation: Send {
    /// Current OS speech + microphone permission status.
    fn permission_status(&self) -> PermissionStatus;

    /// Current dictation session state.
    fn state(&self) -> DictationState;

    /// Starts listening for speech in `locale` (e.g. `"en-US"`). Returns
    /// [`PlatformError::PermissionDenied`] gracefully when permission is denied.
    fn start(&mut self, locale: &str) -> Result<(), PlatformError>;

    /// Stops listening and finalizes any in-flight hypothesis.
    fn stop(&mut self);

    /// Drains newly recognized transcript events without blocking the UI thread.
    fn drain_events(&mut self) -> Vec<DictationEvent>;
}

/// Boxed dictation handle returned by [`open`].
pub type BoxedVoiceDictation = Box<dyn VoiceDictation>;

type Factory = Box<dyn Fn() -> BoxedVoiceDictation + Send + Sync>;

static FACTORY: OnceLock<Mutex<Option<Factory>>> = OnceLock::new();

fn factory() -> &'static Mutex<Option<Factory>> {
    FACTORY.get_or_init(|| Mutex::new(None))
}

/// Installs a voice dictation backend. The one `scion-ios` installs only reads the
/// permission and cannot start; `scion-android` installs none.
pub fn install(open_fn: impl Fn() -> BoxedVoiceDictation + Send + Sync + 'static) {
    *factory().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(open_fn));
}

/// Opens a [`VoiceDictation`] session. When no native recognizer is installed, returns a graceful
/// unavailable stub rather than panicking so the composer degrades cleanly to text input.
#[must_use]
pub fn open() -> BoxedVoiceDictation {
    if let Some(open_fn) = factory().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        return open_fn();
    }
    Box::new(UnavailableDictation)
}

struct UnavailableDictation;

impl VoiceDictation for UnavailableDictation {
    fn permission_status(&self) -> PermissionStatus {
        PermissionStatus::NotDetermined
    }

    fn state(&self) -> DictationState {
        DictationState::Unavailable
    }

    fn start(&mut self, _locale: &str) -> Result<(), PlatformError> {
        Err(PlatformError::Unavailable(
            "voice dictation is unavailable on this host; type in the composer instead".into(),
        ))
    }

    fn stop(&mut self) {}

    fn drain_events(&mut self) -> Vec<DictationEvent> {
        Vec::new()
    }
}

/// Deterministic mock dictation backend for unit tests and UI verification.
#[cfg(debug_assertions)]
#[derive(Clone, Debug)]
pub struct MockVoiceDictation {
    permission: PermissionStatus,
    state: DictationState,
    scripted_transcript: String,
    events: Vec<DictationEvent>,
}

#[cfg(debug_assertions)]
impl MockVoiceDictation {
    /// Creates a mock with granted permission that emits `transcript` on [`Self::start`].
    #[must_use]
    pub fn with_transcript(transcript: impl Into<String>) -> Self {
        Self {
            permission: PermissionStatus::Granted,
            state: DictationState::Idle,
            scripted_transcript: transcript.into(),
            events: Vec::new(),
        }
    }

    /// Creates a mock simulating denied OS speech permission.
    #[must_use]
    pub fn denied() -> Self {
        Self {
            permission: PermissionStatus::Denied,
            state: DictationState::PermissionDenied,
            scripted_transcript: String::new(),
            events: Vec::new(),
        }
    }
}

#[cfg(debug_assertions)]
impl VoiceDictation for MockVoiceDictation {
    fn permission_status(&self) -> PermissionStatus {
        self.permission
    }

    fn state(&self) -> DictationState {
        self.state
    }

    fn start(&mut self, _locale: &str) -> Result<(), PlatformError> {
        if self.permission != PermissionStatus::Granted {
            self.state = DictationState::PermissionDenied;
            return Err(PlatformError::PermissionDenied(
                "speech recognition permission denied".into(),
            ));
        }
        self.state = DictationState::Listening;
        if !self.scripted_transcript.is_empty() {
            self.events
                .push(DictationEvent::Final(self.scripted_transcript.clone()));
        }
        Ok(())
    }

    fn stop(&mut self) {
        if self.state == DictationState::Listening {
            self.state = DictationState::Idle;
        }
    }

    fn drain_events(&mut self) -> Vec<DictationEvent> {
        std::mem::take(&mut self.events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graceful_fallback_on_denied_permission_and_unavailable_host() {
        let mut unavail = UnavailableDictation;
        assert_eq!(unavail.state(), DictationState::Unavailable);
        assert!(matches!(unavail.start("en-US"), Err(PlatformError::Unavailable(_))));

        let mut denied = MockVoiceDictation::denied();
        assert!(matches!(denied.start("en-US"), Err(PlatformError::PermissionDenied(_))));
        assert_eq!(denied.state(), DictationState::PermissionDenied);

        let mut ok = MockVoiceDictation::with_transcript("Run cargo test");
        ok.start("en-US").unwrap();
        assert_eq!(ok.drain_events(), vec![DictationEvent::Final("Run cargo test".into())]);
        ok.stop();
        assert_eq!(ok.state(), DictationState::Idle);
    }
}
