//! `Button`: the Scion button, standalone.
//!
//! A full-width 44pt capsule in four variants, themed entirely from your [`Theme`], with a
//! spring press, a haptic and the theme's touch feedback (Material 3 ripple from the touch
//! point, shadcn press ring, or glass bloom). Edit freely: nothing here is hidden in the library.

use scion_ui::prelude::*;

/// Visual weight of a [`button`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Variant {
    /// Filled accent: the one primary action on a screen.
    #[default]
    Primary,
    /// Outlined on the elevated surface: supporting actions.
    Secondary,
    /// Text only: inline / tertiary actions.
    Ghost,
    /// Outlined with danger ink: quiet destructive actions.
    Destructive,
}

/// A themed native button labeled `label`.
pub fn button<'a>(cx: &'a mut UiContext<'_>, label: impl Into<String>, variant: Variant, theme: Theme) -> NodeBuilder<'a> {
    let (bg, ink, border_width, border) = match variant {
        Variant::Primary => (theme.accent, theme.accent_ink, 0.0, theme.transparent),
        Variant::Secondary => (theme.surface_elevated, theme.ink, theme.hairline_width, theme.hairline),
        Variant::Ghost => (theme.transparent, theme.accent, 0.0, theme.transparent),
        Variant::Destructive => (theme.surface_elevated, theme.danger, theme.hairline_width, theme.hairline),
    };
    let feedback = match (variant, theme.feedback) {
        (Variant::Primary, FeedbackStyle::Ripple | FeedbackStyle::Bloom) => (theme.accent_ink & 0xFFFF_FF00) | 0x3D,
        _ => theme.feedback_color(),
    };
    cx.button(label)
        .font_size(theme.body)
        .font_weight(700)
        .text_color(ink)
        .background(bg)
        .border(border_width, border)
        .corner_radius(theme.radius_pill)
        .min_height(theme.min_hit)
        .padding(Theme::inset_vh(theme.s, theme.l))
        .width(Dimension::Percent(100.0))
        .spring(SpringSpec::snappy())
        .haptic(if variant == Variant::Primary { HapticStyle::Medium } else { HapticStyle::Light })
        .touch_feedback_style(theme.feedback, feedback)
}
