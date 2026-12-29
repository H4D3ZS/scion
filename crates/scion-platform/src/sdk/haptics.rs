//! `scion::sdk::haptics` — impact, notification and selection feedback.
//!
//! ```
//! use scion_platform::sdk::haptics::{self, ImpactStyle};
//! // A no-op on a desktop/test host; a real taptic buzz on device.
//! haptics::impact(ImpactStyle::Light);
//! haptics::selection();
//! // To play one says nothing about whether it was felt. This does:
//! assert!(haptics::check().is_err(), "a desktop has no motor");
//! ```

use std::sync::{Mutex, OnceLock, PoisonError};

use crate::PlatformError;

/// Physical impact feedback intensity (maps to `UIImpactFeedbackGenerator.FeedbackStyle` and to
/// tuned `VibrationEffect`s on Android).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImpactStyle {
    /// A light tap.
    Light,
    /// A medium tap.
    Medium,
    /// A heavy tap.
    Heavy,
    /// A crisp, high-stiffness tap.
    Rigid,
    /// A soft, damped tap.
    Soft,
}

/// Semantic notification feedback (`UINotificationFeedbackGenerator.FeedbackType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationFeedback {
    /// An action succeeded.
    Success,
    /// A cautionary result.
    Warning,
    /// An action failed.
    Error,
}

/// The native haptic backend installed by the platform host.
pub trait HapticProvider: Send + Sync {
    /// Plays an impact of the given style.
    fn impact(&self, style: ImpactStyle);
    /// Plays semantic notification feedback.
    fn notification(&self, feedback: NotificationFeedback);
    /// Plays a selection-changed tick.
    fn selection(&self);
    /// What keeps the others from being felt, if the platform says.
    fn check(&self) -> Result<(), PlatformError> {
        Ok(())
    }
}

type Provider = Box<dyn HapticProvider>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

/// Installs the native haptic backend (platform host only).
pub fn install(provider: impl HapticProvider + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(provider));
}

fn with_provider(f: impl FnOnce(&dyn HapticProvider)) {
    if let Some(p) = registry().lock().unwrap_or_else(PoisonError::into_inner).as_deref() {
        f(p);
    }
}

/// Plays an impact; a no-op when no backend is installed.
pub fn impact(style: ImpactStyle) {
    with_provider(|p| p.impact(style));
}

/// Plays semantic notification feedback; a no-op when no backend is installed.
pub fn notification(feedback: NotificationFeedback) {
    with_provider(|p| p.notification(feedback));
}

/// Plays a selection tick; a no-op when no backend is installed.
pub fn selection() {
    with_provider(|p| p.selection());
}

/// Whether a haptic can be felt now. The calls that play one return nothing, so ask here before a
/// setting that offers them. iOS answers `Ok` always: it does not tell an app that the user turned
/// haptics off.
///
/// # Errors
/// [`PlatformError::PermissionDenied`] when the Android manifest does not declare `VIBRATE`, which
/// the `haptics` module of `scion.toml` does. [`PlatformError::Unavailable`] without a motor or without a
/// backend.
pub fn check() -> Result<(), PlatformError> {
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_deref() {
        Some(provider) => provider.check(),
        None => Err(PlatformError::Unavailable("this build has no haptics backend".to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex as StdMutex};

    static GUARD: StdMutex<()> = StdMutex::new(());

    struct Counting(Arc<AtomicU32>);
    impl HapticProvider for Counting {
        fn impact(&self, _: ImpactStyle) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        fn notification(&self, _: NotificationFeedback) {
            self.0.fetch_add(10, Ordering::SeqCst);
        }
        fn selection(&self) {
            self.0.fetch_add(100, Ordering::SeqCst);
        }
    }

    #[test]
    fn no_backend_is_a_safe_no_op() {
        let _g = GUARD.lock().unwrap();
        *registry().lock().unwrap() = None;
        impact(ImpactStyle::Heavy);
        notification(NotificationFeedback::Error);
        selection();
        assert!(matches!(check(), Err(PlatformError::Unavailable(_))));
    }

    #[test]
    fn installed_backend_receives_every_event() {
        let _g = GUARD.lock().unwrap();
        let count = Arc::new(AtomicU32::new(0));
        install(Counting(Arc::clone(&count)));
        impact(ImpactStyle::Light);
        notification(NotificationFeedback::Success);
        selection();
        assert_eq!(count.load(Ordering::SeqCst), 111);
        assert_eq!(check(), Ok(()), "a backend that knows of no obstacle");
        *registry().lock().unwrap() = None;
    }
}
