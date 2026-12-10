//! First-party component library: flagship-quality building blocks on authentic native views.
//!
//! Every component is a plain function over [`UiContext`] that mounts real OS primitives
//! (`UIButton`, `UITextField`, `UILabel`, `UIScrollView`, system symbols) and returns the root
//! [`NodeBuilder`] so callers can chain `.tag`, `.on_tap`, `.reactive`, or layout modifiers.
//! Styling comes entirely from a [`Theme`], so an app re-skins from one value. Nothing here is
//! rasterized: the OS draws every pixel, VoiceOver reads every control.

use scion_core::{
    A11yRole, Align, BackgroundStyle, Dimension, HapticStyle, Insets, Justify, NodeBuilder,
    ProgressValue, ScrollAxis, Signal, SpringSpec, SwipeDirection, UiContext,
};

use crate::physics::{FeedbackStyle, Tactile};
use crate::chrome::{GLASS_DOCK_TAG, SHEET_CONTENT_TAG};
use crate::icon::Icon;
use crate::theme::Theme;
use crate::motion::Spring;

/// Visual weight of a [`button`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonVariant {
    /// Filled accent capsule — the one primary action on a screen.
    Primary,
    /// Outlined capsule on the elevated surface — supporting actions.
    Secondary,
    /// Text-only accent label with a 44pt hit area — inline / tertiary actions.
    Ghost,
    /// Outlined capsule with danger ink — destructive-but-quiet (sign out, remove).
    Destructive,
}

/// A native button with spring press feedback and a haptic. Full-width capsule, 44pt tall.
pub fn button<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    variant: ButtonVariant,
    theme: Theme,
) -> NodeBuilder<'a> {
    let (bg, ink, border_w, border) = match variant {
        ButtonVariant::Primary => (theme.accent, theme.accent_ink, 0.0, theme.transparent),
        ButtonVariant::Secondary => (
            theme.surface_elevated,
            theme.ink,
            theme.hairline_width,
            theme.hairline,
        ),
        ButtonVariant::Ghost => (theme.transparent, theme.accent, 0.0, theme.transparent),
        ButtonVariant::Destructive => (
            theme.surface_elevated,
            theme.danger,
            theme.hairline_width,
            theme.hairline,
        ),
    };
    let haptic = match variant {
        ButtonVariant::Primary => HapticStyle::Medium,
        _ => HapticStyle::Light,
    };
    // Filled buttons ripple / bloom in their on-accent ink, which reads on the accent fill.
    let feedback = match (variant, theme.feedback) {
        (ButtonVariant::Primary, FeedbackStyle::Ripple | FeedbackStyle::Bloom) => (theme.accent_ink & 0xFFFF_FF00) | 0x3D,
        _ => theme.feedback_color(),
    };
    cx.button(label)
        .font_size(theme.body)
        .font_weight(700)
        .text_color(ink)
        .background(bg)
        .border(border_w, border)
        .corner_radius(theme.radius_pill)
        .min_height(theme.min_hit)
        .padding(Theme::inset_vh(theme.s, theme.l))
        .width(Dimension::Percent(100.0))
        .spring(SpringSpec::snappy())
        .haptic(haptic)
        .touch_feedback_style(theme.feedback, feedback)
}

/// Fill and ink for a selectable [`chip`] in the given state (for reactive re-styling).
#[must_use]
pub const fn chip_colors(theme: Theme, selected: bool) -> (u32, u32) {
    if selected {
        (theme.ink, theme.accent_ink)
    } else {
        (theme.surface_elevated, theme.chip_ink)
    }
}

/// A selectable filter chip (category pills, size filters). Capsule, 44pt tall, hairline when
/// unselected, solid ink when selected. Re-style reactively with [`chip_colors`].
pub fn chip<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    selected: bool,
    theme: Theme,
) -> NodeBuilder<'a> {
    let (bg, ink) = chip_colors(theme, selected);
    cx.button(label)
        .font_size(theme.meta)
        .font_weight(700)
        .text_color(ink)
        .background(bg)
        .border(theme.hairline_width, theme.hairline)
        .corner_radius(theme.radius_pill)
        .min_height(theme.min_hit)
        .padding(Theme::inset_vh(theme.s, theme.l))
        .haptic(HapticStyle::Light)
        .touch_feedback(theme)
}

/// A pill search input. The placeholder carries the prompt (no duplicate label line).
pub fn search_field<'a>(
    cx: &'a mut UiContext<'_>,
    placeholder: impl Into<String>,
    binding: Signal<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let placeholder = placeholder.into();
    cx.text_input(binding)
        .a11y_label(placeholder.clone())
        .placeholder(placeholder)
        .placeholder_color(theme.ink_secondary)
        .font_size(theme.body)
        .text_color(theme.ink)
        .background(theme.surface_elevated)
        .border(theme.hairline_width, theme.hairline)
        .corner_radius(theme.radius_pill)
        .min_height(theme.min_hit)
        .padding(Theme::inset(theme.m))
        .width(Dimension::Percent(100.0))
}

/// A labeled form field: a small-caps meta label over a rounded native text input.
pub fn text_field<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    placeholder: impl Into<String>,
    binding: Signal<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let label = label.into();
    let placeholder = placeholder.into();
    cx.vstack(move |cx| {
        cx.text(label.clone())
            .font_size(theme.meta)
            .font_weight(600)
            .text_color(theme.ink_secondary);
        // The caption above is a separate label; screen readers need the name on the field.
        cx.text_input(binding)
            .a11y_label(label)
            .placeholder(placeholder)
            .placeholder_color(theme.ink_secondary)
            .font_size(theme.body)
            .text_color(theme.ink)
            .background(theme.surface_elevated)
            .border(theme.hairline_width, theme.hairline)
            .corner_radius(theme.radius_card)
            .min_height(theme.min_hit)
            .padding(Theme::inset(theme.m))
            .width(Dimension::Percent(100.0));
    })
    .gap(theme.xs)
    .width(Dimension::Percent(100.0))
}

/// An elevated card: rounded, hairline-bordered surface (the native mounter adds a soft shadow).
pub fn card<'a>(
    cx: &'a mut UiContext<'_>,
    theme: Theme,
    children: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    cx.vstack(children)
        .background(theme.surface_elevated)
        .border(theme.hairline_width, theme.hairline)
        .corner_radius(theme.radius_card)
        .padding(Theme::inset(theme.l))
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
}

/// A centered empty / intro state: symbol, headline, supporting line, then any `extra`
/// children (typically a [`button`] call-to-action).
pub fn empty_state<'a>(
    cx: &'a mut UiContext<'_>,
    icon: impl Into<String>,
    title: impl Into<String>,
    subtitle: impl Into<String>,
    theme: Theme,
    extra: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    let icon = icon.into();
    let title = title.into();
    let subtitle = subtitle.into();
    cx.vstack(move |cx| {
        Icon::system(icon, 40.0, theme.ink_secondary).mount(cx);
        cx.text(title)
            .font_size(theme.title)
            .font_weight(700)
            .text_color(theme.ink);
        cx.text(subtitle)
            .font_size(theme.body)
            .text_color(theme.ink_secondary);
        extra(cx);
    })
    .align_items(Align::Center)
    .justify_content(Justify::Center)
    .gap(theme.m)
    .padding(Theme::inset(theme.xl))
    .width(Dimension::Percent(100.0))
}

/// A navigation bar row: a bold title (a header for VoiceOver / TalkBack). For a pushed screen
/// use [`app_bar_with_back`].
pub fn app_bar<'a>(cx: &'a mut UiContext<'_>, title: impl Into<String>, theme: Theme) -> NodeBuilder<'a> {
    app_bar_inner(cx, title.into(), theme, None::<fn()>)
}

/// [`app_bar`] with an accent "Back" ghost button that runs `on_back` (typically `router.pop()`).
pub fn app_bar_with_back<'a>(
    cx: &'a mut UiContext<'_>,
    title: impl Into<String>,
    theme: Theme,
    on_back: impl Fn() + 'static,
) -> NodeBuilder<'a> {
    app_bar_inner(cx, title.into(), theme, Some(on_back))
}

fn app_bar_inner<'a>(
    cx: &'a mut UiContext<'_>,
    title: String,
    theme: Theme,
    on_back: Option<impl Fn() + 'static>,
) -> NodeBuilder<'a> {
    cx.hstack(move |cx| {
        if let Some(back) = on_back {
            cx.button("Back")
                .a11y_label("Back")
                .font_size(theme.body)
                .font_weight(600)
                .text_color(theme.accent)
                .background(theme.transparent)
                .min_height(theme.min_hit)
                .min_width(Dimension::Px(theme.min_hit))
                .haptic(HapticStyle::Light)
                .on_tap(back);
        }
        cx.text(title)
            .a11y_role(A11yRole::Header)
            .font_size(theme.title)
            .font_weight(700)
            .text_color(theme.ink)
            .flex_grow(1.0);
    })
    .align_items(Align::Center)
    .gap(theme.s)
    .min_height(theme.min_hit)
    .width(Dimension::Percent(100.0))
}

thread_local! {
    // Already `const`: clippy reports `missing_const_for_thread_local` here on Android only.
    #[allow(clippy::missing_const_for_thread_local)]
    static SAFE_BOTTOM_CLAIMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Clears the "bottom inset already owned" flag before a scaffold builds its footer.
pub(crate) fn reset_safe_bottom_claim() {
    SAFE_BOTTOM_CLAIMED.with(|c| c.set(false));
}

/// Whether a component built since the last reset (a tab dock) owns the bottom inset.
pub(crate) fn safe_bottom_claimed() -> bool {
    SAFE_BOTTOM_CLAIMED.with(std::cell::Cell::get)
}

/// Height of the interactive tab-dock row (the bottom safe area is added beneath it).
pub const TAB_DOCK_ROW_HEIGHT: f32 = 52.0;
/// Top padding of the tab-dock row, between the dock's top border and the indicator pill.
pub const TAB_DOCK_TOP_PADDING: f32 = 8.0;
/// Maximum width of the tab items on wide viewports (centered; the glass stays edge-to-edge).
pub const TAB_DOCK_MAX_WIDTH: f32 = 520.0;
/// Semantic tag of the tab-dock item row.
pub const TAB_DOCK_ROW_TAG: &str = "tab-dock-row";

/// A frosted-glass bottom tab dock with an animated active indicator.
///
/// `items` are `(symbol, label)` pairs. `is_active(i)` is evaluated inside reactive closures,
/// so read a `Signal`/`Selector` in it and the dock re-styles itself; `on_select(i)` fires on tap.
pub fn tab_dock<'a>(
    cx: &'a mut UiContext<'_>,
    items: &[(&str, &str)],
    theme: Theme,
    is_active: impl Fn(usize) -> bool + Clone + 'static,
    on_select: impl Fn(usize) + Clone + 'static,
) -> NodeBuilder<'a> {
    let items: Vec<(String, String)> = items
        .iter()
        .map(|(i, l)| ((*i).to_string(), (*l).to_string()))
        .collect();
    cx.vstack(move |cx| {
        cx.hstack(move |cx| {
            for (i, (symbol, label)) in items.into_iter().enumerate() {
                let active_for_pill = is_active.clone();
                let active_for_icon = is_active.clone();
                let active_for_label = is_active.clone();
                let select = on_select.clone();
                let a11y = label.clone();
                cx.vstack(move |cx| {
                    // Animated indicator pill: springs its opacity in on the active tab.
                    cx.view(|_| {})
                        .width(Dimension::Px(18.0))
                        .height(Dimension::Px(3.0))
                        .corner_radius(1.5)
                        .background(theme.accent)
                        .opacity(0.0)
                        .transition(Spring::tactile().transition())
                        .reactive(move |patch| {
                            patch.set_opacity(if active_for_pill(i) { 1.0 } else { 0.0 });
                        });
                    Icon::system(symbol, 22.0, theme.ink_secondary)
                        .mount(cx)
                        .reactive(move |patch| {
                            patch.set_text_color(if active_for_icon(i) {
                                theme.accent
                            } else {
                                theme.ink_secondary
                            });
                        });
                    cx.text(label)
                        .font_size(theme.caption)
                        .font_weight(600)
                        .reactive(move |patch| {
                            patch.set_text_color(if active_for_label(i) {
                                theme.accent
                            } else {
                                theme.ink_secondary
                            });
                        });
                })
                .a11y_label(a11y)
                .a11y_role(A11yRole::Tab)
                .align_items(Align::Center)
                .justify_content(Justify::Center)
                .gap(2.0)
                .min_height(theme.min_hit)
                .min_width(Dimension::Px(0.0))
                .flex_grow(1.0)
                .haptic(HapticStyle::Light)
                .on_tap(move || select(i));
            }
        })
        .tag(TAB_DOCK_ROW_TAG)
        // The interactive row: exactly 52pt with 8pt of air under the top border, items
        // centered, capped at 520pt (centered) so tabs never spread across an iPad.
        .align_items(Align::Center)
        .padding(scion_core::Insets { top: TAB_DOCK_TOP_PADDING, bottom: 0.0, left: theme.s, right: theme.s })
        .height(Dimension::Px(TAB_DOCK_ROW_HEIGHT))
        .width(Dimension::Percent(100.0))
        .max_width(Dimension::Px(TAB_DOCK_MAX_WIDTH))
        .align_self(Align::Center);
        // The home-indicator inset lives *inside* the glass, under the row, sized live.
        SAFE_BOTTOM_CLAIMED.with(|c| c.set(true));
        cx.view(|_| {})
            .tag(scion_layout::SAFE_BOTTOM_TAG)
            .width(Dimension::Percent(100.0));
    })
    .tag(GLASS_DOCK_TAG)
    .background(theme.surface_elevated)
    .width(Dimension::Percent(100.0))
}

/// A grouped quantity stepper: one outlined pill holding − / value / +, clamped to `min..=max`.
pub fn stepper<'a>(
    cx: &'a mut UiContext<'_>,
    value: Signal<u8>,
    min: u8,
    max: u8,
    theme: Theme,
) -> NodeBuilder<'a> {
    cx.hstack(move |cx| {
        cx.button("\u{2212}")
            .a11y_label("Decrease")
            .font_size(theme.body)
            .font_weight(700)
            .text_color(theme.ink)
            .background(theme.transparent)
            .min_width(Dimension::Px(theme.min_hit))
            .min_height(theme.min_hit)
            .haptic(HapticStyle::Light)
            .on_tap(move || value.update(|v| *v = v.saturating_sub(1).max(min)));
        cx.reactive_text(move || value.get().to_string())
            .font_size(theme.body)
            .font_weight(700)
            .text_color(theme.ink)
            .min_width(Dimension::Px(theme.xl));
        cx.button("+")
            .a11y_label("Increase")
            .font_size(theme.body)
            .font_weight(700)
            .text_color(theme.ink)
            .background(theme.transparent)
            .min_width(Dimension::Px(theme.min_hit))
            .min_height(theme.min_hit)
            .haptic(HapticStyle::Light)
            .on_tap(move || value.update(|v| *v = v.saturating_add(1).min(max)));
    })
    .align_items(Align::Center)
    .justify_content(Justify::Center)
    .background(theme.surface_elevated)
    .border(theme.hairline_width, theme.hairline)
    .corner_radius(theme.radius_pill)
    .min_height(theme.min_hit)
}

/// A compact editorial badge ("DROP 04", "LOW STOCK", "VERIFIED"): small bold caps on a fill.
pub fn badge<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    bg: u32,
    ink: u32,
    theme: Theme,
) -> NodeBuilder<'a> {
    cx.text(label)
        .font_size(theme.caption)
        .font_weight(800)
        .text_color(ink)
        .background(bg)
        .corner_radius(theme.xs)
        .padding(Theme::inset_vh(theme.xs, theme.s))
}

/// A circular accent avatar with centered initials.
pub fn avatar<'a>(
    cx: &'a mut UiContext<'_>,
    initials: impl Into<String>,
    size: f32,
    theme: Theme,
) -> NodeBuilder<'a> {
    let initials = initials.into();
    cx.vstack(move |cx| {
        cx.text(initials)
            .font_size(size * 0.4)
            .font_weight(700)
            .text_color(theme.accent_ink);
    })
    .a11y_role(A11yRole::Image)
    .width(Dimension::Px(size))
    .height(Dimension::Px(size))
    .min_width(Dimension::Px(size))
    .flex_shrink(0.0)
    .justify_content(Justify::Center)
    .align_items(Align::Center)
    .background(theme.accent)
    .corner_radius(size / 2.0)
}

/// A circular accent avatar whose centered initials update reactively from a closure/selector.
pub fn avatar_reactive<'a>(
    cx: &'a mut UiContext<'_>,
    initials: impl Fn() -> String + 'static,
    size: f32,
    theme: Theme,
) -> NodeBuilder<'a> {
    cx.vstack(move |cx| {
        cx.reactive_text(initials)
            .font_size((size * 0.4).min(theme.body))
            .font_weight(700)
            .text_color(theme.accent_ink);
    })
    .a11y_role(A11yRole::Image)
    .width(Dimension::Px(size))
    .height(Dimension::Px(size))
    .min_width(Dimension::Px(size))
    .flex_shrink(0.0)
    .justify_content(Justify::Center)
    .align_items(Align::Center)
    .background(theme.accent)
    .corner_radius(size / 2.0)
}

/// A settings-style list row: leading symbol, left-aligned label, trailing chevron.
pub fn list_row<'a>(
    cx: &'a mut UiContext<'_>,
    icon: impl Into<String>,
    label: impl Into<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let icon = icon.into();
    let label = label.into();
    let a11y = label.clone();
    cx.hstack(move |cx| {
        Icon::system(icon, 20.0, theme.ink_secondary).mount(cx);
        cx.text(label)
            .font_size(theme.body)
            .font_weight(600)
            .text_color(theme.ink)
            .flex_grow(1.0);
        Icon::system("chevron.right", 14.0, theme.ink_secondary).mount(cx);
    })
    .a11y_label(a11y)
    .a11y_role(A11yRole::Button)
    .align_items(Align::Center)
    .gap(theme.m)
    .background(theme.surface_elevated)
    .border(theme.hairline_width, theme.hairline)
    .corner_radius(theme.radius_card)
    .min_height(theme.min_hit)
    .padding(Theme::inset(theme.l))
    .width(Dimension::Percent(100.0))
    .haptic(HapticStyle::Light)
}

/// A full-width hairline divider.
pub fn divider<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    cx.view(|_| {})
        .height(Dimension::Px(theme.hairline_width))
        .background(theme.hairline)
        .width(Dimension::Percent(100.0))
}

/// A centered labeled divider: hairline — label — hairline (e.g. "or").
pub fn divider_labeled<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let label = label.into();
    cx.hstack(move |cx| {
        cx.view(|_| {})
            .height(Dimension::Px(theme.hairline_width))
            .background(theme.hairline)
            .flex_grow(1.0);
        cx.text(label)
            .font_size(theme.meta)
            .font_weight(600)
            .text_color(theme.ink_secondary);
        cx.view(|_| {})
            .height(Dimension::Px(theme.hairline_width))
            .background(theme.hairline)
            .flex_grow(1.0);
    })
    .align_items(Align::Center)
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}

/// A sticky bottom action bar (e.g. price + "Add to Bag"): elevated, hairline-bordered,
/// laid out as a centered row. Place it after a `flex_grow` scroll area inside a `vstack`.
pub fn sticky_bar<'a>(
    cx: &'a mut UiContext<'_>,
    theme: Theme,
    children: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    cx.hstack(children)
        .align_items(Align::Center)
        .gap(theme.m)
        .padding(Theme::inset_vh(theme.m, theme.l))
        .background(theme.surface_elevated)
        .border(theme.hairline_width, theme.hairline)
        .width(Dimension::Percent(100.0))
}

/// Background style for a color [`swatch`]: a crisp ink ring when selected, hairline otherwise.
#[must_use]
pub const fn swatch_style(theme: Theme, rgba: u32, selected: bool) -> BackgroundStyle {
    BackgroundStyle {
        color_rgba: rgba,
        corner_radius: theme.radius_pill,
        border_width: if selected { 2.5 } else { theme.hairline_width },
        border_rgba: if selected { theme.ink } else { theme.hairline },
    }
}

/// A 44pt circular color swatch announced to VoiceOver as `label` (e.g. the colorway name).
/// Re-style reactively with [`swatch_style`].
pub fn swatch<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    rgba: u32,
    selected: bool,
    theme: Theme,
) -> NodeBuilder<'a> {
    let style = swatch_style(theme, rgba, selected);
    cx.button("")
        .a11y_label(label)
        .a11y_role(A11yRole::Button)
        .min_width(Dimension::Px(theme.min_hit))
        .min_height(theme.min_hit)
        .background(style.color_rgba)
        .border(style.border_width, style.border_rgba)
        .corner_radius(style.corner_radius)
        .haptic(HapticStyle::Light)
}

/// A shimmering skeleton placeholder (GPU gradient, zero per-frame Rust work) of the given size.
pub fn skeleton<'a>(
    cx: &'a mut UiContext<'_>,
    width: Dimension,
    height: f32,
    theme: Theme,
) -> NodeBuilder<'a> {
    cx.shimmer()
        .width(width)
        .height(Dimension::Px(height))
        .background(theme.chip_bg)
        .corner_radius(theme.radius_card)
}

/// Builder wrapper around [`tab_dock`] for a frosted-glass bottom navigation dock.
#[derive(Clone, Debug)]
pub struct TabDock<'s> {
    items: &'s [(&'s str, &'s str)],
    theme: Theme,
}

impl<'s> TabDock<'s> {
    /// Creates a [`TabDock`] from `(symbol, label)` tab descriptors styled by `theme`.
    #[must_use]
    pub const fn new(items: &'s [(&'s str, &'s str)], theme: Theme) -> Self {
        Self { items, theme }
    }

    /// Mounts the frosted-glass tab dock with reactive active state and tap selection.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        is_active: impl Fn(usize) -> bool + Clone + 'static,
        on_select: impl Fn(usize) + Clone + 'static,
    ) -> NodeBuilder<'a> {
        tab_dock(cx, self.items, self.theme, is_active, on_select)
    }
}

// ---------------------------------------------------------------------------
// Overlays & Feedback
// ---------------------------------------------------------------------------

/// Semantic severity tone for [`StatusBanner`] and [`Toast`], derived from [`Theme`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatusKind {
    /// Neutral informational callout.
    Info,
    /// Positive confirmation callout.
    Success,
    /// Caution / attention callout.
    Warning,
    /// Error / destructive callout.
    Danger,
}

impl StatusKind {
    /// Returns the default system symbol name for this tone.
    #[must_use]
    pub const fn icon_name(self) -> &'static str {
        match self {
            Self::Info => "info.circle.fill",
            Self::Success => "checkmark.circle.fill",
            Self::Warning => "exclamationmark.triangle.fill",
            Self::Danger => "xmark.octagon.fill",
        }
    }

    /// Returns `(surface_bg, accent_color, text_ink)` derived purely from `theme`.
    ///
    /// `surface_bg` is an opaque soft tint composited over `theme.surface_elevated` so both
    /// `accent_color` and `text_ink` satisfy WCAG AA contrast against the banner surface.
    #[must_use]
    pub const fn colors(self, theme: Theme) -> (u32, u32, u32) {
        let accent = match self {
            Self::Info => theme.info,
            Self::Success => theme.success,
            Self::Warning => theme.warning,
            Self::Danger => theme.danger,
        };
        // 10% tint over `surface_elevated` preserves >= 4.5:1 AA contrast for `accent` and `ink`.
        let bg = theme.tint_on_surface(accent, 0x1A);
        (bg, accent, theme.ink)
    }
}

/// Inline status banner (`info` / `success` / `warning` / `danger`) derived from [`Theme`].
#[derive(Clone, Debug)]
pub struct StatusBanner {
    kind: StatusKind,
    title: Option<String>,
    message: String,
    theme: Theme,
}

impl StatusBanner {
    /// Creates a status banner of the given [`StatusKind`].
    #[must_use]
    pub fn new(kind: StatusKind, message: impl Into<String>, theme: Theme) -> Self {
        Self {
            kind,
            title: None,
            message: message.into(),
            theme,
        }
    }

    /// Convenience constructor for an informational banner.
    #[must_use]
    pub fn info(message: impl Into<String>, theme: Theme) -> Self {
        Self::new(StatusKind::Info, message, theme)
    }

    /// Convenience constructor for a success banner.
    #[must_use]
    pub fn success(message: impl Into<String>, theme: Theme) -> Self {
        Self::new(StatusKind::Success, message, theme)
    }

    /// Convenience constructor for a warning banner.
    #[must_use]
    pub fn warning(message: impl Into<String>, theme: Theme) -> Self {
        Self::new(StatusKind::Warning, message, theme)
    }

    /// Convenience constructor for a danger/error banner.
    #[must_use]
    pub fn danger(message: impl Into<String>, theme: Theme) -> Self {
        Self::new(StatusKind::Danger, message, theme)
    }

    /// Adds an optional bold heading line above the message.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Mounts the status banner with an optional dismiss callback (44pt accessible button).
    pub fn mount<'a>(self, cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
        self.mount_inner(cx, None::<fn()>)
    }

    /// Mounts the status banner with a trailing 44pt dismiss button.
    pub fn mount_dismissible<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        on_dismiss: impl Fn() + 'static,
    ) -> NodeBuilder<'a> {
        self.mount_inner(cx, Some(on_dismiss))
    }

    fn mount_inner<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        on_dismiss: Option<impl Fn() + 'static>,
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let (bg, accent, ink) = self.kind.colors(theme);
        let border = theme.tint_on_surface(accent, 0x55);
        let icon_name = self.kind.icon_name();
        let title = self.title;
        let message = self.message;
        let a11y = match &title {
            Some(t) => format!("{t}: {message}"),
            None => message.clone(),
        };

        cx.hstack(move |cx| {
            Icon::system(icon_name, 20.0, accent).mount(cx);
            cx.vstack(move |cx| {
                if let Some(t) = title {
                    cx.text(t)
                        .font_size(theme.meta)
                        .font_weight(700)
                        .text_color(accent);
                }
                cx.text(message)
                    .font_size(theme.meta)
                    .font_weight(500)
                    .text_color(ink);
            })
            .gap(theme.xs)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));

            if let Some(dismiss) = on_dismiss {
                cx.vstack(|cx| {
                    Icon::system("xmark", 14.0, theme.ink_secondary).mount(cx);
                })
                .a11y_label("Dismiss banner")
                .a11y_role(A11yRole::Button)
                .width(Dimension::Px(theme.min_hit))
                .height(Dimension::Px(theme.min_hit))
                .flex_shrink(0.0)
                .align_items(Align::Center)
                .justify_content(Justify::Center)
                .haptic(HapticStyle::Light)
                .on_tap(dismiss);
            }
        })
        .a11y_label(a11y)
        .a11y_role(A11yRole::Alert)
        .align_items(Align::Center)
        .gap(theme.m)
        .padding(Theme::inset_vh(theme.m, theme.l))
        .background(bg)
        .border(theme.hairline_width, border)
        .corner_radius(theme.radius_card)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// Functional shorthand for [`StatusBanner::new`].
pub fn status_banner<'a>(
    cx: &'a mut UiContext<'_>,
    kind: StatusKind,
    message: impl Into<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    StatusBanner::new(kind, message, theme).mount(cx)
}

/// A compact floating notification toast banner driven reactively by a `Signal<bool>`.
#[derive(Clone, Debug)]
pub struct Toast {
    kind: StatusKind,
    message: String,
    theme: Theme,
}

impl Toast {
    /// Creates a [`Toast`] with the given [`StatusKind`] and message.
    #[must_use]
    pub fn new(kind: StatusKind, message: impl Into<String>, theme: Theme) -> Self {
        Self {
            kind,
            message: message.into(),
            theme,
        }
    }

    /// Mounts the toast banner, toggled reactively by `visible` with a spring transition and a
    /// 44pt accessible dismiss button.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        visible: Signal<bool>,
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let (_, accent, _) = self.kind.colors(theme);
        let icon_name = self.kind.icon_name();
        let message = self.message;
        let a11y = message.clone();

        cx.hstack(move |cx| {
            Icon::system(icon_name, 18.0, accent).mount(cx);
            cx.text(message)
                .font_size(theme.meta)
                .font_weight(600)
                .text_color(theme.ink)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
            cx.vstack(|cx| {
                Icon::system("xmark", 14.0, theme.ink_secondary).mount(cx);
            })
            .a11y_label("Dismiss notification")
            .a11y_role(A11yRole::Button)
            .width(Dimension::Px(theme.min_hit))
            .height(Dimension::Px(theme.min_hit))
            .flex_shrink(0.0)
            .align_items(Align::Center)
            .justify_content(Justify::Center)
            .haptic(HapticStyle::Light)
            .on_tap(move || visible.set(false));
        })
        .a11y_label(a11y)
        .a11y_role(A11yRole::Alert)
        .align_items(Align::Center)
        .gap(theme.s)
        .padding(Insets {
            top: theme.xs,
            bottom: theme.xs,
            left: theme.l,
            right: theme.xs,
        })
        .background(theme.surface_elevated)
        .border(theme.hairline_width, theme.hairline)
        .corner_radius(theme.radius_pill)
        .min_height(theme.min_hit)
        .width(Dimension::Percent(100.0))
        .max_width(Dimension::Px(480.0))
        .min_width(Dimension::Px(0.0))
        .transition(Spring::landing().transition())
        .reactive(move |patch| {
            let show = visible.get();
            patch.set_hidden(!show);
            patch.set_opacity(if show { 1.0 } else { 0.0 });
        })
    }
}

/// Functional shorthand for [`Toast::new`].
pub fn toast<'a>(
    cx: &'a mut UiContext<'_>,
    kind: StatusKind,
    message: impl Into<String>,
    visible: Signal<bool>,
    theme: Theme,
) -> NodeBuilder<'a> {
    Toast::new(kind, message, theme).mount(cx, visible)
}

/// Native detented bottom sheet tagged with [`SHEET_CONTENT_TAG`] (`scion:sheet`).
///
/// Supports both modal overlay presentation driven by a `Signal<bool>` ([`BottomSheet::mount`])
/// and standalone detented sheet content for `Router::present_sheet`
/// ([`BottomSheet::mount_content`]).
#[derive(Clone, Debug)]
pub struct BottomSheet {
    title: Option<String>,
    dismiss_on_backdrop: bool,
    theme: Theme,
}

impl BottomSheet {
    /// Creates a [`BottomSheet`] styled by `theme`.
    #[must_use]
    pub const fn new(theme: Theme) -> Self {
        Self {
            title: None,
            dismiss_on_backdrop: true,
            theme,
        }
    }

    /// Sets an optional title displayed in the sheet header alongside the close control.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Configures whether tapping the dimmed backdrop dismisses the sheet (default `true`).
    #[must_use]
    pub const fn dismiss_on_backdrop(mut self, dismiss: bool) -> Self {
        self.dismiss_on_backdrop = dismiss;
        self
    }

    /// Mounts the bottom sheet inside a reactive modal overlay driven by `visible`.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        visible: Signal<bool>,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let title = self.title;
        let dismiss = self.dismiss_on_backdrop;
        cx.overlay(visible, dismiss, move |cx| {
            cx.vstack(move |cx| {
                Self::build_sheet_surface(cx, title, theme, move || visible.set(false), children);
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0))
            .justify_content(Justify::End)
            .align_items(Align::Center);
        })
        .transition(Spring::landing().transition())
        .a11y_label("Dismiss sheet")
        .background(theme.scrim)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }

    /// Mounts just the native detented sheet surface (`SHEET_CONTENT_TAG`) for router-presented
    /// native sheets (`UISheetPresentationController` / `BottomSheetDialog`).
    pub fn mount_content<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        on_close: impl Fn() + 'static,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        Self::build_sheet_surface(cx, self.title, self.theme, on_close, children)
    }

    fn build_sheet_surface<'a>(
        cx: &'a mut UiContext<'_>,
        title: Option<String>,
        theme: Theme,
        on_close: impl Fn() + 'static,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        cx.vstack(move |cx| {
            // Drag grabber indicator pill.
            cx.hstack(|cx| {
                cx.view(|_| {})
                    .width(Dimension::Px(36.0))
                    .height(Dimension::Px(4.0))
                    .corner_radius(2.0)
                    .background(theme.hairline);
            })
            .justify_content(Justify::Center)
            .width(Dimension::Percent(100.0));

            // Header bar (title + 44pt close button).
            cx.hstack(move |cx| {
                if let Some(t) = title {
                    cx.text(t)
                        .a11y_role(A11yRole::Header)
                        .font_size(theme.body + 2.0)
                        .font_weight(700)
                        .text_color(theme.ink)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                } else {
                    cx.view(|_| {}).flex_grow(1.0);
                }
                cx.vstack(|cx| {
                    Icon::system("xmark", 16.0, theme.ink_secondary).mount(cx);
                })
                .a11y_label("Close sheet")
                .a11y_role(A11yRole::Button)
                .width(Dimension::Px(theme.min_hit))
                .height(Dimension::Px(theme.min_hit))
                .flex_shrink(0.0)
                .align_items(Align::Center)
                .justify_content(Justify::Center)
                .haptic(HapticStyle::Light)
                .on_tap(on_close);
            })
            .align_items(Align::Center)
            .gap(theme.s)
            .width(Dimension::Percent(100.0))
            .min_width(Dimension::Px(0.0));

            children(cx);
        })
        .tag(SHEET_CONTENT_TAG)
        .gap(theme.m)
        .padding(Theme::inset(theme.l))
        .background(theme.surface_elevated)
        .border(theme.hairline_width, theme.hairline)
        .corner_radius(theme.radius_card)
        .width(Dimension::Percent(100.0))
        .max_width(Dimension::Px(600.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// Functional shorthand for [`BottomSheet::new`].
pub fn bottom_sheet<'a>(
    cx: &'a mut UiContext<'_>,
    title: impl Into<String>,
    visible: Signal<bool>,
    theme: Theme,
    children: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    BottomSheet::new(theme)
        .title(title)
        .mount(cx, visible, children)
}

/// Modal confirmation / alert dialog rendered in a centered overlay card.
#[derive(Clone, Debug)]
pub struct AlertDialog {
    title: String,
    message: String,
    confirm_label: String,
    cancel_label: Option<String>,
    destructive: bool,
    dismiss_on_backdrop: bool,
    theme: Theme,
}

impl AlertDialog {
    /// Creates an [`AlertDialog`] with a title, body message, and default `"OK"` confirm action.
    #[must_use]
    pub fn new(
        title: impl Into<String>,
        message: impl Into<String>,
        theme: Theme,
    ) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            confirm_label: "OK".to_string(),
            cancel_label: None,
            destructive: false,
            dismiss_on_backdrop: true,
            theme,
        }
    }

    /// Sets the primary confirmation button label.
    #[must_use]
    pub fn confirm_label(mut self, label: impl Into<String>) -> Self {
        self.confirm_label = label.into();
        self
    }

    /// Adds a secondary cancel button with the given label.
    #[must_use]
    pub fn cancel_label(mut self, label: impl Into<String>) -> Self {
        self.cancel_label = Some(label.into());
        self
    }

    /// Styles the confirmation action as [`ButtonVariant::Destructive`].
    #[must_use]
    pub const fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }

    /// Configures whether tapping the scrim backdrop dismisses the dialog (default `true`).
    #[must_use]
    pub const fn dismiss_on_backdrop(mut self, dismiss: bool) -> Self {
        self.dismiss_on_backdrop = dismiss;
        self
    }

    /// Mounts the alert dialog inside a reactive modal overlay driven by `visible`.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        visible: Signal<bool>,
        on_confirm: impl Fn() + 'static,
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let title = self.title;
        let message = self.message;
        let confirm_label = self.confirm_label;
        let cancel_label = self.cancel_label;
        let confirm_variant = if self.destructive {
            ButtonVariant::Destructive
        } else {
            ButtonVariant::Primary
        };

        cx.overlay(visible, self.dismiss_on_backdrop, move |cx| {
            cx.vstack(move |cx| {
                cx.vstack(move |cx| {
                    cx.text(title)
                        .a11y_role(A11yRole::Header)
                        .font_size(theme.body + 4.0)
                        .font_weight(700)
                        .text_color(theme.ink);
                    cx.text(message)
                        .font_size(theme.body)
                        .text_color(theme.ink_secondary);
                    cx.hstack(move |cx| {
                        if let Some(cancel) = cancel_label {
                            button(cx, cancel, ButtonVariant::Secondary, theme)
                                .width(Dimension::Auto)
                                .flex_grow(1.0)
                                .min_width(Dimension::Px(0.0))
                                .on_tap(move || visible.set(false));
                        }
                        button(cx, confirm_label, confirm_variant, theme)
                            .width(Dimension::Auto)
                            .flex_grow(1.0)
                            .min_width(Dimension::Px(0.0))
                            .on_tap(move || {
                                on_confirm();
                                visible.set(false);
                            });
                    })
                    .gap(theme.s)
                    .width(Dimension::Percent(100.0))
                    .min_width(Dimension::Px(0.0));
                })
                .a11y_role(A11yRole::Alert)
                .gap(theme.m)
                .padding(Theme::inset(theme.l))
                .background(theme.surface_elevated)
                .border(theme.hairline_width, theme.hairline)
                .corner_radius(theme.radius_card)
                .width(Dimension::Percent(100.0))
                .max_width(Dimension::Px(360.0))
                .min_width(Dimension::Px(0.0));
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0))
            .padding(Theme::inset(theme.l))
            .justify_content(Justify::Center)
            .align_items(Align::Center);
        })
        .transition(Spring::landing().transition())
        .a11y_label("Dismiss dialog")
        .background(theme.scrim)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// Functional shorthand for [`AlertDialog::new`] with cancel + confirm actions.
pub fn alert_dialog<'a>(
    cx: &'a mut UiContext<'_>,
    title: impl Into<String>,
    message: impl Into<String>,
    confirm_label: impl Into<String>,
    visible: Signal<bool>,
    theme: Theme,
    on_confirm: impl Fn() + 'static,
) -> NodeBuilder<'a> {
    AlertDialog::new(title, message, theme)
        .confirm_label(confirm_label)
        .cancel_label("Cancel")
        .mount(cx, visible, on_confirm)
}

// ---------------------------------------------------------------------------
// Navigation & Controls
// ---------------------------------------------------------------------------

/// A segmented control with equal-width tabs and a spring-animated active pill.
#[derive(Clone, Debug)]
pub struct SegmentedControl<'s> {
    segments: &'s [&'s str],
    theme: Theme,
}

impl<'s> SegmentedControl<'s> {
    /// Creates a [`SegmentedControl`] from slice of segment labels styled by `theme`.
    #[must_use]
    pub const fn new(segments: &'s [&'s str], theme: Theme) -> Self {
        Self { segments, theme }
    }

    /// Mounts the segmented control bound two-way to `selected`.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        selected: Signal<usize>,
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let labels: Vec<String> = self.segments.iter().map(|s| (*s).to_string()).collect();

        cx.hstack(move |cx| {
            for (i, label) in labels.into_iter().enumerate() {
                let a11y = label.clone();
                cx.button(label)
                    .a11y_label(a11y)
                    .a11y_role(A11yRole::Tab)
                    .font_size(theme.meta)
                    .font_weight(700)
                    .min_height(theme.min_hit)
                    .padding(Theme::inset_vh(theme.s, theme.s))
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .corner_radius(theme.radius_pill)
                    .transition(Spring::tactile().transition())
                    .haptic(HapticStyle::Light)
                    .reactive(move |patch| {
                        let active = selected.get() == i;
                        patch.set_background(BackgroundStyle {
                            color_rgba: if active {
                                theme.surface_elevated
                            } else {
                                theme.transparent
                            },
                            corner_radius: theme.radius_pill,
                            border_width: if active { theme.hairline_width } else { 0.0 },
                            border_rgba: if active {
                                theme.hairline
                            } else {
                                theme.transparent
                            },
                        });
                        // Inactive labels sit on the chip track, where secondary ink can dip
                        // under 4.5:1; muted ink stays legible in every theme.
                        patch.set_text_color(if active {
                            theme.ink
                        } else {
                            theme.ink_muted
                        });
                    })
                    .on_tap(move || selected.set(i));
            }
        })
        .align_items(Align::Center)
        .gap(theme.xs)
        .padding(Theme::inset(theme.xs))
        .background(theme.chip_bg)
        .border(theme.hairline_width, theme.hairline)
        .corner_radius(theme.radius_pill)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// Functional shorthand for [`SegmentedControl::new`].
pub fn segmented_control<'a>(
    cx: &'a mut UiContext<'_>,
    segments: &[&str],
    selected: Signal<usize>,
    theme: Theme,
) -> NodeBuilder<'a> {
    SegmentedControl::new(segments, theme).mount(cx, selected)
}

/// Paged horizontal hero banner carousel with swipe tracking and spring-animated page indicator
/// dots (each wrapped in a 44pt accessible hit target).
#[derive(Clone, Copy, Debug)]
pub struct Carousel {
    slide_count: usize,
    height: f32,
    gap: f32,
    theme: Theme,
}

impl Carousel {
    /// Creates a [`Carousel`] for `slide_count` slides of logical height `height`.
    #[must_use]
    pub const fn new(slide_count: usize, height: f32, theme: Theme) -> Self {
        Self {
            slide_count,
            height,
            gap: theme.m,
            theme,
        }
    }

    /// Overrides the horizontal gap between slides (default `theme.m`).
    #[must_use]
    pub const fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// Mounts the horizontal slide track and animated dot strip driven by `active`.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        active: Signal<usize>,
        slides: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let count = self.slide_count;
        let height = self.height;
        let gap = self.gap;

        cx.vstack(move |cx| {
            cx.scroll_view(ScrollAxis::Horizontal, slides)
                .height(Dimension::Px(height))
                .gap(gap)
                .width(Dimension::Percent(100.0))
                .min_width(Dimension::Px(0.0))
                .on_swipe(move |dir| {
                    if count == 0 {
                        return;
                    }
                    match dir {
                        SwipeDirection::Left => {
                            active.update(|idx| *idx = (*idx + 1).min(count - 1));
                        }
                        SwipeDirection::Right => {
                            active.update(|idx| *idx = idx.saturating_sub(1));
                        }
                        _ => {}
                    }
                });

            if count > 1 {
                cx.hstack(move |cx| {
                    for i in 0..count {
                        cx.vstack(move |cx| {
                            cx.view(|_| {})
                                .width(Dimension::Px(8.0))
                                .height(Dimension::Px(6.0))
                                .corner_radius(3.0)
                                .transition(Spring::tactile().transition())
                                .reactive(move |patch| {
                                    let is_cur = active.get() == i;
                                    patch.set_background_color(if is_cur {
                                        theme.accent
                                    } else {
                                        theme.hairline
                                    });
                                    patch.set_min_width(Dimension::Px(if is_cur {
                                        20.0
                                    } else {
                                        6.0
                                    }));
                                });
                        })
                        .a11y_label(format!("Slide {} of {}", i + 1, count))
                        .a11y_role(A11yRole::Button)
                        .width(Dimension::Px(theme.min_hit))
                        .height(Dimension::Px(theme.min_hit))
                        .align_items(Align::Center)
                        .justify_content(Justify::Center)
                        .haptic(HapticStyle::Light)
                        .on_tap(move || active.set(i));
                    }
                })
                .justify_content(Justify::Center)
                .align_items(Align::Center)
                .flex_wrap(true)
                .gap(theme.xs)
                .width(Dimension::Percent(100.0))
                .min_width(Dimension::Px(0.0));
            }
        })
        .gap(theme.xs)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// Functional shorthand for [`Carousel::new`].
pub fn carousel<'a>(
    cx: &'a mut UiContext<'_>,
    slide_count: usize,
    height: f32,
    active: Signal<usize>,
    theme: Theme,
    slides: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    Carousel::new(slide_count, height, theme).mount(cx, active, slides)
}

/// Native-feel pill toggle switch bound two-way to a `Signal<bool>`.
#[derive(Clone, Debug)]
pub struct ToggleSwitch {
    label: String,
    theme: Theme,
}

impl ToggleSwitch {
    /// Creates a [`ToggleSwitch`] with an accessible label styled by `theme`.
    #[must_use]
    pub fn new(label: impl Into<String>, theme: Theme) -> Self {
        Self {
            label: label.into(),
            theme,
        }
    }

    /// Mounts the labeled toggle row with a 44pt+ accessible hit area and spring-animated thumb.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        checked: Signal<bool>,
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let label = self.label;
        let a11y = label.clone();

        cx.hstack(move |cx| {
            cx.text(label)
                .font_size(theme.body)
                .font_weight(500)
                .text_color(theme.ink)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));

            // 52x32pt capsule track with spring-animated sliding 26pt circular thumb.
            cx.hstack(move |cx| {
                cx.view(|_| {})
                    .flex_grow(1.0)
                    .reactive(move |patch| patch.set_hidden(!checked.get()));
                cx.view(|_| {})
                    .width(Dimension::Px(26.0))
                    .height(Dimension::Px(26.0))
                    .corner_radius(13.0)
                    .background(theme.surface_elevated)
                    .border(theme.hairline_width, theme.hairline)
                    .transition(Spring::tactile().transition());
            })
            .width(Dimension::Px(52.0))
            .height(Dimension::Px(32.0))
            .flex_shrink(0.0)
            .align_items(Align::Center)
            .padding(Theme::inset(3.0))
            .corner_radius(16.0)
            .transition(Spring::tactile().transition())
            .reactive(move |patch| {
                patch.set_background_color(if checked.get() {
                    theme.accent
                } else {
                    theme.hairline
                });
            });
        })
        .a11y_label(a11y)
        .a11y_role(A11yRole::Button)
        .align_items(Align::Center)
        .gap(theme.m)
        .min_height(theme.min_hit)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
        .haptic(HapticStyle::Light)
        .on_tap(move || checked.update(|v| *v = !*v))
    }
}

/// Functional shorthand for [`ToggleSwitch::new`].
pub fn toggle_switch<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    checked: Signal<bool>,
    theme: Theme,
) -> NodeBuilder<'a> {
    ToggleSwitch::new(label, theme).mount(cx, checked)
}

/// Accessible checkbox control bound two-way to a `Signal<bool>`.
#[derive(Clone, Debug)]
pub struct Checkbox {
    label: String,
    theme: Theme,
}

impl Checkbox {
    /// Creates a [`Checkbox`] with an accessible label styled by `theme`.
    #[must_use]
    pub fn new(label: impl Into<String>, theme: Theme) -> Self {
        Self {
            label: label.into(),
            theme,
        }
    }

    /// Mounts the checkbox row (`>= 44pt` tall) with a rounded check indicator and SF `checkmark`.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        checked: Signal<bool>,
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let label = self.label;
        let a11y = label.clone();

        cx.hstack(move |cx| {
            cx.vstack(move |cx| {
                Icon::system("checkmark", 14.0, theme.accent_ink)
                    .weight(700)
                    .mount(cx)
                    .reactive(move |patch| patch.set_hidden(!checked.get()));
            })
            .width(Dimension::Px(24.0))
            .height(Dimension::Px(24.0))
            .flex_shrink(0.0)
            .align_items(Align::Center)
            .justify_content(Justify::Center)
            .corner_radius(6.0)
            .reactive(move |patch| {
                let on = checked.get();
                patch.set_background(BackgroundStyle {
                    color_rgba: if on { theme.accent } else { theme.surface_elevated },
                    corner_radius: 6.0,
                    border_width: if on { 0.0 } else { 1.5 },
                    border_rgba: if on { theme.accent } else { theme.ink_secondary },
                });
            });

            cx.text(label)
                .font_size(theme.body)
                .font_weight(500)
                .text_color(theme.ink)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
        })
        .a11y_label(a11y)
        .a11y_role(A11yRole::Button)
        .align_items(Align::Center)
        .gap(theme.m)
        .min_height(theme.min_hit)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
        .haptic(HapticStyle::Light)
        .on_tap(move || checked.update(|v| *v = !*v))
    }
}

/// Functional shorthand for [`Checkbox::new`].
pub fn checkbox<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    checked: Signal<bool>,
    theme: Theme,
) -> NodeBuilder<'a> {
    Checkbox::new(label, theme).mount(cx, checked)
}

/// Labeled password field with a 44pt accessible show/hide visibility toggle (`eye`/`eye.slash`).
#[derive(Clone, Debug)]
pub struct PasswordField {
    label: String,
    placeholder: String,
    theme: Theme,
}

impl PasswordField {
    /// Creates a [`PasswordField`] with a label and placeholder styled by `theme`.
    #[must_use]
    pub fn new(
        label: impl Into<String>,
        placeholder: impl Into<String>,
        theme: Theme,
    ) -> Self {
        Self {
            label: label.into(),
            placeholder: placeholder.into(),
            theme,
        }
    }

    /// Mounts the password field bound two-way to `binding`.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        binding: Signal<String>,
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let label = self.label;
        let placeholder = self.placeholder;
        let revealed = cx.create_signal(false);

        cx.vstack(move |cx| {
            cx.text(label.clone())
                .font_size(theme.meta)
                .font_weight(600)
                .text_color(theme.ink_secondary);

            cx.hstack(move |cx| {
                cx.text_input(binding)
                    .a11y_label(label)
                    .placeholder(placeholder)
                    .placeholder_color(theme.ink_secondary)
                    .font_size(theme.body)
                    .text_color(theme.ink)
                    .font_family("scion:secure")
                    .background(theme.surface_elevated)
                    .border(theme.hairline_width, theme.hairline)
                    .corner_radius(theme.radius_card)
                    .min_height(theme.min_hit)
                    .padding(Theme::inset(theme.m))
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .reactive(move |patch| {
                        patch.set_text_style(scion_core::ResolvedTextStyle {
                            font_size: theme.body,
                            weight: 400,
                            color_rgba: theme.ink,
                            font_family: if revealed.get() {
                                None
                            } else {
                                Some("scion:secure".to_string())
                            },
                        });
                    });

                cx.zstack(move |cx| {
                    cx.vstack(|cx| {
                        Icon::system("eye", 18.0, theme.ink_secondary).mount(cx);
                    })
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Percent(100.0))
                    .align_items(Align::Center)
                    .justify_content(Justify::Center)
                    .reactive(move |patch| patch.set_hidden(revealed.get()));
                    cx.vstack(|cx| {
                        Icon::system("eye.slash", 18.0, theme.ink).mount(cx);
                    })
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Percent(100.0))
                    .align_items(Align::Center)
                    .justify_content(Justify::Center)
                    .reactive(move |patch| patch.set_hidden(!revealed.get()));
                })
                .a11y_label("Toggle password visibility")
                .a11y_role(A11yRole::Button)
                .width(Dimension::Px(theme.min_hit))
                .height(Dimension::Px(theme.min_hit))
                .flex_shrink(0.0)
                .align_items(Align::Center)
                .justify_content(Justify::Center)
                .background(theme.surface_elevated)
                .border(theme.hairline_width, theme.hairline)
                .corner_radius(theme.radius_card)
                .haptic(HapticStyle::Light)
                .on_tap(move || revealed.update(|v| *v = !*v));
            })
            .align_items(Align::Center)
            .gap(theme.s)
            .width(Dimension::Percent(100.0))
            .min_width(Dimension::Px(0.0));
        })
        .gap(theme.xs)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// Functional shorthand for [`PasswordField::new`].
pub fn password_field<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    placeholder: impl Into<String>,
    binding: Signal<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    PasswordField::new(label, placeholder, theme).mount(cx, binding)
}

/// Multi-line text area input with configurable minimum height and optional character counter.
#[derive(Clone, Debug)]
pub struct TextArea {
    label: Option<String>,
    placeholder: String,
    min_height: f32,
    max_chars: Option<usize>,
    theme: Theme,
}

impl TextArea {
    /// Creates a [`TextArea`] with default `108pt` minimum height styled by `theme`.
    #[must_use]
    pub fn new(placeholder: impl Into<String>, theme: Theme) -> Self {
        Self {
            label: None,
            placeholder: placeholder.into(),
            min_height: 108.0,
            max_chars: None,
            theme,
        }
    }

    /// Adds a field label above the text area.
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Sets the minimum height in logical points (clamped to `>= theme.min_hit`).
    #[must_use]
    pub fn min_height(mut self, height: f32) -> Self {
        self.min_height = height.max(self.theme.min_hit);
        self
    }

    /// Enables a live character count caption (e.g. `12 / 240`).
    #[must_use]
    pub const fn max_chars(mut self, max: usize) -> Self {
        self.max_chars = Some(max);
        self
    }

    /// Mounts the text area bound two-way to `binding`.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        binding: Signal<String>,
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let label = self.label;
        let placeholder = self.placeholder;
        let min_h = self.min_height;
        let max_chars = self.max_chars;

        cx.vstack(move |cx| {
            if let Some(l) = label.clone() {
                cx.text(l)
                    .font_size(theme.meta)
                    .font_weight(600)
                    .text_color(theme.ink_secondary);
            }
            cx.text_input(binding)
                .a11y_label(label.unwrap_or_else(|| placeholder.clone()))
                .placeholder(placeholder)
                .placeholder_color(theme.ink_secondary)
                .font_size(theme.body)
                .text_color(theme.ink)
                .background(theme.surface_elevated)
                .border(theme.hairline_width, theme.hairline)
                .corner_radius(theme.radius_card)
                .min_height(min_h)
                .padding(Theme::inset(theme.m))
                .width(Dimension::Percent(100.0))
                .min_width(Dimension::Px(0.0));

            if let Some(limit) = max_chars {
                cx.hstack(move |cx| {
                    cx.view(|_| {}).flex_grow(1.0);
                    cx.reactive_text(move || format!("{} / {limit}", binding.get().chars().count()))
                        .font_size(theme.caption)
                        .reactive(move |patch| {
                            let over = binding.get().chars().count() > limit;
                            patch.set_text_color(if over {
                                theme.danger
                            } else {
                                theme.ink_secondary
                            });
                        });
                })
                .width(Dimension::Percent(100.0));
            }
        })
        .gap(theme.xs)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// Functional shorthand for [`TextArea::new`].
pub fn text_area<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    placeholder: impl Into<String>,
    binding: Signal<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    TextArea::new(placeholder, theme)
        .label(label)
        .mount(cx, binding)
}

/// Form field wrapper pairing a label, optional required indicator, arbitrary control slot,
/// helper hint, and reactive inline validation error.
#[derive(Clone, Debug)]
pub struct FormField {
    label: String,
    hint: Option<String>,
    required: bool,
    theme: Theme,
}

impl FormField {
    /// Creates a [`FormField`] wrapper with the given label styled by `theme`.
    #[must_use]
    pub fn new(label: impl Into<String>, theme: Theme) -> Self {
        Self {
            label: label.into(),
            hint: None,
            required: false,
            theme,
        }
    }

    /// Marks the field as required (displays a danger-tinted `*` indicator).
    #[must_use]
    pub const fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    /// Adds a supporting helper caption displayed below the control.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Mounts the field with a reactive inline error closure (`None` or empty string hides the
    /// error row cleanly).
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        error: impl Fn() -> Option<String> + Clone + 'static,
        control: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let label = self.label;
        let hint = self.hint;
        let required = self.required;
        let err_for_vis = error.clone();

        cx.vstack(move |cx| {
            cx.hstack(move |cx| {
                cx.text(label)
                    .font_size(theme.meta)
                    .font_weight(600)
                    .text_color(theme.ink_secondary);
                if required {
                    cx.text("*")
                        .font_size(theme.meta)
                        .font_weight(700)
                        .text_color(theme.danger);
                }
            })
            .gap(theme.xs)
            .width(Dimension::Percent(100.0));

            control(cx);

            if let Some(h) = hint {
                cx.text(h)
                    .font_size(theme.caption)
                    .text_color(theme.ink_secondary);
            }

            cx.reactive_text(move || error().unwrap_or_default())
                .a11y_role(A11yRole::Alert)
                .font_size(theme.meta)
                .font_weight(600)
                .text_color(theme.danger)
                .reactive(move |patch| {
                    let has_err = err_for_vis().is_some_and(|e| !e.is_empty());
                    patch.set_hidden(!has_err);
                });
        })
        .gap(theme.xs)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// Functional shorthand for [`FormField::new`] backed by a `Signal<Option<String>>` error.
pub fn form_field<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    error: Signal<Option<String>>,
    theme: Theme,
    control: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    FormField::new(label, theme).mount(cx, move || error.get(), control)
}

// ---------------------------------------------------------------------------
// Commerce & Content Cards
// ---------------------------------------------------------------------------

/// Elevated media card with an aspect-locked stage, non-swallowing top-right action slot,
/// and flexible content body.
#[derive(Clone, Copy, Debug)]
pub struct MediaCard {
    aspect_ratio: f32,
    stage_height: Option<f32>,
    theme: Theme,
}

impl MediaCard {
    /// Creates a [`MediaCard`] with a default `4:3` aspect-locked stage styled by `theme`.
    #[must_use]
    pub const fn new(theme: Theme) -> Self {
        Self {
            aspect_ratio: 4.0 / 3.0,
            stage_height: None,
            theme,
        }
    }

    /// Sets the stage aspect ratio (`width / height`, e.g. `1.0`, `4.0 / 3.0`, `16.0 / 9.0`).
    #[must_use]
    pub const fn aspect_ratio(mut self, ratio: f32) -> Self {
        self.aspect_ratio = ratio;
        self
    }

    /// Pins an explicit logical height on the stage instead of computing from aspect ratio.
    #[must_use]
    pub const fn stage_height(mut self, height: f32) -> Self {
        self.stage_height = Some(height);
        self
    }

    /// Mounts the card with a `stage` builder, a `top_right` action slot (pinned inside a `44pt`
    /// top strip so it never swallows touches on the stage below), and a `body` builder.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        stage: impl FnOnce(&mut UiContext<'_>),
        top_right: impl FnOnce(&mut UiContext<'_>),
        body: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let ratio = self.aspect_ratio;
        let fixed_h = self.stage_height;

        cx.vstack(move |cx| {
            let mut stage_node = cx.zstack(move |cx| {
                stage(cx);
                cx.hstack(top_right)
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Px(theme.min_hit))
                    .align_self(Align::Start)
                    .justify_content(Justify::End);
            })
            .width(Dimension::Percent(100.0))
            .min_width(Dimension::Px(0.0))
            .background(theme.stage)
            .corner_radius(theme.radius_card);

            stage_node = match fixed_h {
                Some(h) => stage_node.height(Dimension::Px(h)),
                None => stage_node.aspect_ratio(ratio).min_height(Dimension::Px(120.0)),
            };
            let _ = stage_node;

            body(cx);
        })
        .gap(theme.s)
        .padding(Theme::inset(theme.m))
        .background(theme.surface_elevated)
        .border(theme.hairline_width, theme.hairline)
        .corner_radius(theme.radius_card)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// Functional shorthand for [`MediaCard::new`].
pub fn media_card<'a>(
    cx: &'a mut UiContext<'_>,
    theme: Theme,
    stage: impl FnOnce(&mut UiContext<'_>),
    top_right: impl FnOnce(&mut UiContext<'_>),
    body: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    MediaCard::new(theme).mount(cx, stage, top_right, body)
}

/// Flagship commerce product card: aspect-locked stage (with optional watermark & colorway
/// artwork), non-swallowing top-right action slot, rating + colorway dots, wrapping editorial
/// badge row, and a tabular price footer with a quick-add action slot.
#[derive(Clone, Debug)]
pub struct ProductCard {
    title: String,
    price: String,
    original_price: Option<String>,
    rating: Option<String>,
    monogram: Option<String>,
    artwork_symbol: Option<(String, u32)>,
    badges: Vec<(String, u32, u32)>,
    swatches: Vec<u32>,
    aspect_ratio: f32,
    stage_height: Option<f32>,
    stage_tag: Option<String>,
    theme: Theme,
}

impl ProductCard {
    /// Creates a [`ProductCard`] with a title and formatted tabular price styled by `theme`.
    #[must_use]
    pub fn new(
        title: impl Into<String>,
        price: impl Into<String>,
        theme: Theme,
    ) -> Self {
        Self {
            title: title.into(),
            price: price.into(),
            original_price: None,
            rating: None,
            monogram: None,
            artwork_symbol: None,
            badges: Vec::new(),
            swatches: Vec::new(),
            aspect_ratio: 1.2,
            stage_height: None,
            stage_tag: None,
            theme,
        }
    }

    /// Sets an optional pre-discount original price displayed beneath the sale price.
    #[must_use]
    pub fn original_price(mut self, price: impl Into<String>) -> Self {
        self.original_price = Some(price.into());
        self
    }

    /// Sets a star rating string (e.g. `"4.8"`).
    #[must_use]
    pub fn rating(mut self, rating: impl Into<String>) -> Self {
        self.rating = Some(rating.into());
        self
    }

    /// Sets an oversized brand monogram watermark behind the stage artwork.
    #[must_use]
    pub fn monogram(mut self, monogram: impl Into<String>) -> Self {
        self.monogram = Some(monogram.into());
        self
    }

    /// Sets a platform system symbol tinted with `rgba` as the centered stage artwork.
    #[must_use]
    pub fn artwork_symbol(mut self, symbol: impl Into<String>, rgba: u32) -> Self {
        self.artwork_symbol = Some((symbol.into(), rgba));
        self
    }

    /// Appends an editorial badge pill `(label, bg_rgba, ink_rgba)` to the badge row.
    #[must_use]
    pub fn badge(mut self, label: impl Into<String>, bg: u32, ink: u32) -> Self {
        self.badges.push((label.into(), bg, ink));
        self
    }

    /// Sets decorative colorway preview dots shown alongside the rating row.
    #[must_use]
    pub fn swatches(mut self, colors: impl IntoIterator<Item = u32>) -> Self {
        self.swatches = colors.into_iter().take(4).collect();
        self
    }

    /// Sets the stage aspect ratio (`width / height`, default `1.2`).
    #[must_use]
    pub const fn aspect_ratio(mut self, ratio: f32) -> Self {
        self.aspect_ratio = ratio;
        self
    }

    /// Pins an explicit stage height (overrides `aspect_ratio`).
    #[must_use]
    pub const fn stage_height(mut self, height: f32) -> Self {
        self.stage_height = Some(height);
        self
    }

    /// Sets a semantic tag on the showcase stage node (for headless audit / UI tests).
    #[must_use]
    pub fn stage_tag(mut self, tag: impl Into<String>) -> Self {
        self.stage_tag = Some(tag.into());
        self
    }

    /// Mounts the product card with `on_open` (stage & title tap), `top_right` action slot (e.g.
    /// favorite heart), and `footer_action` slot (e.g. quick-add `+` button).
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        on_open: impl Fn() + Clone + 'static,
        top_right: impl FnOnce(&mut UiContext<'_>),
        footer_action: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let title = self.title;
        let stage_a11y = format!("{title}, view details");
        let price = self.price;
        let original_price = self.original_price;
        let rating = self.rating;
        let monogram = self.monogram;
        let artwork = self.artwork_symbol;
        let badges = self.badges;
        let swatches = self.swatches;
        let ratio = self.aspect_ratio;
        let fixed_h = self.stage_height;
        let stage_tag = self.stage_tag;
        let open_title = on_open.clone();

        cx.vstack(move |cx| {
            // Aspect-locked showcase stage.
            let mut stage = cx.zstack(move |cx| {
                if let Some(mono) = monogram {
                    cx.vstack(move |cx| {
                        cx.text(mono)
                            .font_size(24.0)
                            .font_weight(900)
                            .text_color(theme.watermark);
                    })
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Percent(100.0))
                    .justify_content(Justify::Center)
                    .align_items(Align::Center);
                }

                cx.vstack(move |cx| {
                    if let Some((sym, tint)) = artwork {
                        Icon::system(sym, 88.0, tint).weight(600).mount(cx);
                    }
                })
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0))
                .justify_content(Justify::Center)
                .align_items(Align::Center)
                .a11y_label(stage_a11y)
                .a11y_role(A11yRole::Button)
                .on_tap(on_open);

                // Top-right 44pt strip so controls never swallow taps on the stage beneath.
                cx.hstack(top_right)
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Px(theme.min_hit))
                    .align_self(Align::Start)
                    .justify_content(Justify::End);
            })
            .width(Dimension::Percent(100.0))
            .min_width(Dimension::Px(0.0))
            .background(theme.stage)
            .corner_radius(theme.radius_card);

            stage = match fixed_h {
                Some(h) => stage.height(Dimension::Px(h)),
                None => stage.aspect_ratio(ratio).min_height(Dimension::Px(120.0)),
            };
            if let Some(tag) = stage_tag {
                stage = stage.tag(tag);
            }
            let _ = stage;

            // Title.
            cx.text(title)
                .font_size(theme.body)
                .font_weight(700)
                .text_color(theme.ink)
                .on_tap(open_title);

            // Rating + decorative colorway dots.
            if rating.is_some() || !swatches.is_empty() {
                cx.hstack(move |cx| {
                    if let Some(r) = rating {
                        Icon::system("star.fill", 14.0, theme.star).mount(cx);
                        cx.text(r)
                            .font_size(theme.meta)
                            .font_weight(600)
                            .text_color(theme.ink_muted);
                    }
                    cx.view(|_| {}).flex_grow(1.0);
                    for rgba in swatches {
                        cx.view(|_| {})
                            .width(Dimension::Px(theme.m))
                            .height(Dimension::Px(theme.m))
                            .flex_shrink(0.0)
                            .background(rgba)
                            .border(theme.hairline_width, theme.hairline)
                            .corner_radius(theme.m / 2.0);
                    }
                })
                .align_items(Align::Center)
                .gap(theme.xs)
                .width(Dimension::Percent(100.0))
                .min_width(Dimension::Px(0.0));
            }

            // Editorial badge row (wraps cleanly on narrow 320pt / Dynamic Type viewports).
            if !badges.is_empty() {
                cx.hstack(move |cx| {
                    for (label, bg, ink) in badges {
                        badge(cx, label, bg, ink, theme);
                    }
                })
                .flex_wrap(true)
                .gap(6.0)
                .width(Dimension::Percent(100.0))
                .min_width(Dimension::Px(0.0));
            }

            // Tabular price footer + quick-add slot.
            cx.hstack(move |cx| {
                cx.vstack(move |cx| {
                    cx.text(price)
                        .font_size(theme.body)
                        .font_weight(700)
                        .font_family("scion:tnum")
                        .text_color(theme.ink);
                    if let Some(orig) = original_price {
                        cx.text(orig)
                            .font_size(theme.meta)
                            .font_family("scion:tnum")
                            .text_color(theme.ink_secondary);
                    }
                })
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));

                footer_action(cx);
            })
            .align_items(Align::End)
            .gap(theme.xs)
            .width(Dimension::Percent(100.0))
            .min_width(Dimension::Px(0.0));
        })
        .gap(theme.s)
        .padding(Theme::inset(theme.m))
        .background(theme.surface_elevated)
        .border(theme.hairline_width, theme.hairline)
        .corner_radius(theme.radius_card)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// Functional shorthand for mounting a simple [`ProductCard`].
pub fn product_card<'a>(
    cx: &'a mut UiContext<'_>,
    title: impl Into<String>,
    price: impl Into<String>,
    theme: Theme,
    on_open: impl Fn() + Clone + 'static,
    top_right: impl FnOnce(&mut UiContext<'_>),
    footer_action: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    ProductCard::new(title, price, theme).mount(cx, on_open, top_right, footer_action)
}

/// Compact KPI / metric tile showing a label, optional leading/trailing icon, bold headline
/// value, and optional trend/delta caption.
#[derive(Clone, Debug)]
pub struct StatTile {
    label: String,
    value: String,
    delta: Option<(String, u32)>,
    icon: Option<String>,
    theme: Theme,
}

impl StatTile {
    /// Creates a [`StatTile`] displaying `label` and headline `value` styled by `theme`.
    #[must_use]
    pub fn new(
        label: impl Into<String>,
        value: impl Into<String>,
        theme: Theme,
    ) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            delta: None,
            icon: None,
            theme,
        }
    }

    /// Adds a trailing platform symbol in the header row.
    #[must_use]
    pub fn icon(mut self, symbol: impl Into<String>) -> Self {
        self.icon = Some(symbol.into());
        self
    }

    /// Adds a positive trend caption tinted with `theme.success`.
    #[must_use]
    pub fn delta_positive(mut self, text: impl Into<String>) -> Self {
        self.delta = Some((text.into(), self.theme.success));
        self
    }

    /// Adds a negative trend caption tinted with `theme.danger`.
    #[must_use]
    pub fn delta_negative(mut self, text: impl Into<String>) -> Self {
        self.delta = Some((text.into(), self.theme.danger));
        self
    }

    /// Adds a neutral supporting caption tinted with `theme.ink_secondary`.
    #[must_use]
    pub fn caption(mut self, text: impl Into<String>) -> Self {
        self.delta = Some((text.into(), self.theme.ink_secondary));
        self
    }

    /// Mounts the stat tile card.
    pub fn mount<'a>(self, cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
        let theme = self.theme;
        let label = self.label;
        let value = self.value;
        let icon = self.icon;
        let delta = self.delta;

        cx.vstack(move |cx| {
            cx.hstack(move |cx| {
                cx.text(label)
                    .font_size(theme.meta)
                    .font_weight(600)
                    .text_color(theme.ink_secondary)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                if let Some(sym) = icon {
                    Icon::system(sym, 18.0, theme.accent).mount(cx);
                }
            })
            .align_items(Align::Center)
            .gap(theme.s)
            .width(Dimension::Percent(100.0))
            .min_width(Dimension::Px(0.0));

            cx.text(value)
                .font_size(theme.title)
                .font_weight(700)
                .font_family("scion:tnum")
                .text_color(theme.ink);

            if let Some((text, color)) = delta {
                cx.text(text)
                    .font_size(theme.meta)
                    .font_weight(600)
                    .text_color(color);
            }
        })
        .gap(theme.xs)
        .padding(Theme::inset(theme.l))
        .background(theme.surface_elevated)
        .border(theme.hairline_width, theme.hairline)
        .corner_radius(theme.radius_card)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// Functional shorthand for [`StatTile::new`].
pub fn stat_tile<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    value: impl Into<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    StatTile::new(label, value, theme).mount(cx)
}

/// Native progress bar (`UIProgressView` / Android `ProgressBar`) with optional label and
/// percentage readout, plus a reactive `Signal<f32>` fill variant.
#[derive(Clone, Debug)]
pub struct ProgressBar {
    value: ProgressValue,
    label: Option<String>,
    show_percent: bool,
    height: f32,
    theme: Theme,
}

impl ProgressBar {
    /// Creates a determinate [`ProgressBar`] with fraction clamped to `0.0..=1.0`.
    #[must_use]
    pub fn determinate(fraction: f32, theme: Theme) -> Self {
        Self {
            value: ProgressValue::Determinate(fraction.clamp(0.0, 1.0)),
            label: None,
            show_percent: false,
            height: 8.0,
            theme,
        }
    }

    /// Creates an indeterminate [`ProgressBar`].
    #[must_use]
    pub const fn indeterminate(theme: Theme) -> Self {
        Self {
            value: ProgressValue::Indeterminate,
            label: None,
            show_percent: false,
            height: 8.0,
            theme,
        }
    }

    /// Adds a descriptive label above the bar.
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Shows a right-aligned percentage caption (e.g. `65%`) for determinate bars.
    #[must_use]
    pub const fn show_percent(mut self, show: bool) -> Self {
        self.show_percent = show;
        self
    }

    /// Sets the track height in logical points (default `8pt`).
    #[must_use]
    pub const fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    /// Mounts the native progress bar (`WidgetKind::ProgressBar`).
    pub fn mount<'a>(self, cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
        let theme = self.theme;
        let value = self.value;
        let label = self.label;
        let show_pct = self.show_percent;
        let height = self.height;

        cx.vstack(move |cx| {
            if label.is_some() || show_pct {
                cx.hstack(move |cx| {
                    if let Some(l) = label {
                        cx.text(l)
                            .font_size(theme.meta)
                            .font_weight(600)
                            .text_color(theme.ink_secondary)
                            .flex_grow(1.0)
                            .min_width(Dimension::Px(0.0));
                    } else {
                        cx.view(|_| {}).flex_grow(1.0);
                    }
                    if show_pct
                        && let ProgressValue::Determinate(f) = value
                    {
                        let pct = (f.clamp(0.0, 1.0) * 100.0).round() as u32;
                        cx.text(format!("{pct}%"))
                            .font_size(theme.meta)
                            .font_weight(700)
                            .text_color(theme.ink);
                    }
                })
                .align_items(Align::Center)
                .gap(theme.s)
                .width(Dimension::Percent(100.0))
                .min_width(Dimension::Px(0.0));
            }

            cx.progress_bar(value)
                .height(Dimension::Px(height))
                .width(Dimension::Percent(100.0))
                .min_width(Dimension::Px(0.0))
                .background(theme.chip_bg)
                .text_color(theme.accent)
                .corner_radius(height / 2.0);
        })
        .gap(theme.xs)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }

    /// Mounts a reactive capsule progress bar whose fill width and percentage update live from a
    /// `Signal<f32>` (`0.0..=1.0`).
    pub fn mount_reactive<'a>(
        cx: &'a mut UiContext<'_>,
        label: impl Into<String>,
        progress: Signal<f32>,
        theme: Theme,
    ) -> NodeBuilder<'a> {
        let label = label.into();
        cx.vstack(move |cx| {
            cx.hstack(move |cx| {
                cx.text(label)
                    .font_size(theme.meta)
                    .font_weight(600)
                    .text_color(theme.ink_secondary)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                cx.reactive_text(move || {
                    let pct = (progress.get().clamp(0.0, 1.0) * 100.0).round() as u32;
                    format!("{pct}%")
                })
                .font_size(theme.meta)
                .font_weight(700)
                .text_color(theme.ink);
            })
            .align_items(Align::Center)
            .gap(theme.s)
            .width(Dimension::Percent(100.0))
            .min_width(Dimension::Px(0.0));

            cx.hstack(move |cx| {
                cx.view(|_| {})
                    .height(Dimension::Percent(100.0))
                    .background(theme.accent)
                    .corner_radius(4.0)
                    .transition(Spring::landing().transition())
                    .reactive(move |patch| {
                        patch.set_width_pct(Some(progress.get().clamp(0.0, 1.0) * 100.0));
                    });
            })
            .height(Dimension::Px(8.0))
            .width(Dimension::Percent(100.0))
            .min_width(Dimension::Px(0.0))
            .background(theme.chip_bg)
            .corner_radius(4.0);
        })
        .gap(theme.xs)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// Functional shorthand for [`ProgressBar::determinate`].
pub fn progress_bar<'a>(
    cx: &'a mut UiContext<'_>,
    fraction: f32,
    theme: Theme,
) -> NodeBuilder<'a> {
    ProgressBar::determinate(fraction, theme).mount(cx)
}
