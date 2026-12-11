//! `scion::sdk::haptics` — impact, notification and selection feedback.
//!
//! ```
//! use scion_platform::sdk::haptics::{self, ImpactStyle};
//! // A no-op on a desktop/test host; a real taptic buzz on device.
//! haptics::impact(ImpactStyle::Light);
//! haptics::selection();
//! ```

use std::sync::{Mutex, OnceLock, PoisonError};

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
        *registry().lock().unwrap() = None;
    }
}
