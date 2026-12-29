//! `scion::sdk::biometrics` — Face ID / Touch ID / fingerprint authentication (iOS
//! `LocalAuthentication`, Android `BiometricPrompt`). Authentication is asynchronous: the result
//! is delivered to a one-shot callback, never blocking the UI thread.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

pub use super::SdkError;

/// The kind of biometric sensor available.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiometricKind {
    /// Face ID.
    FaceId,
    /// Touch ID.
    TouchId,
    /// A generic fingerprint sensor (Android).
    Fingerprint,
    /// An iris scanner (Android).
    Iris,
    /// No biometric sensor / none enrolled.
    None,
}

/// Biometric availability on this device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BiometricAvailability {
    /// The sensor kind.
    pub kind: BiometricKind,
    /// Whether an authentication can be attempted right now (sensor present and enrolled).
    pub can_authenticate: bool,
}

/// Options for an authentication prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BiometricPromptOptions {
    /// Reason shown to the user (iOS `localizedReason`, Android subtitle fallback).
    pub reason: String,
    /// Allow the device passcode / PIN as a fallback (Android: API 30 and later).
    pub fallback_to_passcode: bool,
    /// Prompt title (Android).
    pub title: String,
    /// Prompt subtitle (Android).
    pub subtitle: String,
}

/// The result of an authentication attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiometricOutcome {
    /// The user authenticated successfully.
    Authenticated,
    /// Authenticated via the passcode / PIN fallback.
    AuthenticatedWithFallback,
}

/// A one-shot authentication result callback.
pub type AuthCallback = Box<dyn FnOnce(Result<BiometricOutcome, SdkError>) + Send>;

/// The native biometric backend.
pub trait BiometricProvider: Send + Sync {
    /// Reports sensor availability.
    fn availability(&self) -> BiometricAvailability;
    /// Begins authentication, delivering the result to `callback` asynchronously.
    fn authenticate(&self, options: &BiometricPromptOptions, callback: AuthCallback);
}

type Provider = Arc<dyn BiometricProvider>;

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

/// Installs the native biometric backend (host only).
pub fn install(provider: impl BiometricProvider + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(provider));
}

/// Reports biometric availability. Without a backend: [`BiometricKind::None`], not authenticatable.
#[must_use]
pub fn availability() -> BiometricAvailability {
    match backend() {
        Some(p) => p.availability(),
        None => BiometricAvailability { kind: BiometricKind::None, can_authenticate: false },
    }
}

/// Authenticates the device owner, delivering the result to `callback` asynchronously. Without a
/// backend, `callback` is invoked immediately with [`SdkError::Unavailable`].
pub fn authenticate(options: BiometricPromptOptions, callback: AuthCallback) {
    match backend() {
        Some(p) => p.authenticate(&options, callback),
        None => callback(Err(SdkError::Unavailable("no biometric backend installed".to_string()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::sync::Mutex as StdMutex;

    static GUARD: StdMutex<()> = StdMutex::new(());

    #[test]
    fn no_backend_reports_none_and_errors_cleanly() {
        let _g = GUARD.lock().unwrap();
        *registry().lock().unwrap() = None;
        assert_eq!(availability().kind, BiometricKind::None);
        assert!(!availability().can_authenticate);
        let (tx, rx) = mpsc::channel();
        authenticate(BiometricPromptOptions::default(), Box::new(move |r| tx.send(r).unwrap()));
        assert!(matches!(rx.recv().unwrap(), Err(SdkError::Unavailable(_))));
    }

    struct FaceProvider;
    impl BiometricProvider for FaceProvider {
        fn availability(&self) -> BiometricAvailability {
            BiometricAvailability { kind: BiometricKind::FaceId, can_authenticate: true }
        }
        fn authenticate(&self, _o: &BiometricPromptOptions, cb: AuthCallback) {
            cb(Result::Ok(BiometricOutcome::Authenticated));
        }
    }

    #[test]
    fn installed_backend_delivers_outcome() {
        let _g = GUARD.lock().unwrap();
        install(FaceProvider);
        assert_eq!(availability().kind, BiometricKind::FaceId);
        let (tx, rx) = mpsc::channel();
        authenticate(BiometricPromptOptions::default(), Box::new(move |r| tx.send(r).unwrap()));
        assert_eq!(rx.recv().unwrap(), Result::Ok(BiometricOutcome::Authenticated));
        *registry().lock().unwrap() = None;
    }
}
