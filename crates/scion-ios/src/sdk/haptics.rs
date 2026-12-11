//! Real iOS haptics via `UIImpactFeedbackGenerator`, `UINotificationFeedbackGenerator` and
//! `UISelectionFeedbackGenerator`. Generators are created on demand on the main thread; a call
//! made off the main thread is a safe no-op (haptics are a main-thread UI affordance).

use objc2::MainThreadMarker;
use objc2_ui_kit::{
    UIImpactFeedbackGenerator, UIImpactFeedbackStyle, UINotificationFeedbackGenerator,
    UINotificationFeedbackType, UISelectionFeedbackGenerator,
};
use scion_platform::sdk::haptics::{HapticProvider, ImpactStyle, NotificationFeedback};

/// The process haptic backend. A zero-sized handle; each call builds the right generator on the
/// main thread, so the type stays `Send + Sync`.
pub struct IosHaptics;

impl HapticProvider for IosHaptics {
    fn impact(&self, style: ImpactStyle) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let style = match style {
            ImpactStyle::Light => UIImpactFeedbackStyle::Light,
            ImpactStyle::Medium => UIImpactFeedbackStyle::Medium,
            ImpactStyle::Heavy => UIImpactFeedbackStyle::Heavy,
            ImpactStyle::Rigid => UIImpactFeedbackStyle::Rigid,
            ImpactStyle::Soft => UIImpactFeedbackStyle::Soft,
        };
        // `initWithStyle:` is deprecated in favor of a view-attached generator, but it is the
        // style-honoring constructor that needs no view and remains fully functional.
        #[allow(
            deprecated,
            reason = "initWithStyle: honors the requested style without a view; the view-attached replacement is unavailable in a Send+Sync provider"
        )]
        let generator = UIImpactFeedbackGenerator::initWithStyle(mtm.alloc(), style);
        generator.prepare();
        generator.impactOccurred();
    }

    fn notification(&self, feedback: NotificationFeedback) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let kind = match feedback {
            NotificationFeedback::Success => UINotificationFeedbackType::Success,
            NotificationFeedback::Warning => UINotificationFeedbackType::Warning,
            NotificationFeedback::Error => UINotificationFeedbackType::Error,
        };
        let generator = UINotificationFeedbackGenerator::new(mtm);
        generator.prepare();
        generator.notificationOccurred(kind);
    }

    fn selection(&self) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let generator = UISelectionFeedbackGenerator::new(mtm);
        generator.prepare();
        generator.selectionChanged();
    }
}
