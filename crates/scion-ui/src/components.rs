//! First-party component library: flagship-quality building blocks on authentic native views.
//!
//! Every component is a plain function over [`UiContext`] that mounts real OS primitives
//! (`UIButton`, `UITextField`, `UILabel`, `UIScrollView`, system symbols) and returns the root
//! [`NodeBuilder`] so callers can chain `.tag`, `.on_tap`, `.reactive`, or layout modifiers.
//! Styling comes entirely from a [`Theme`], so an app re-skins from one value. Nothing here is
//! rasterized: the OS draws every pixel, VoiceOver reads every control.

use scion_core::{
    A11yRole, Align, BackgroundStyle, Dimension, HapticStyle, Justify, NodeBuilder, Signal,
    SpringSpec, TransitionSpec, UiContext,
};

use crate::chrome::GLASS_DOCK_TAG;
use crate::icon::Icon;
use crate::theme::Theme;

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
}

/// A pill search input. The placeholder carries the prompt (no duplicate label line).
pub fn search_field<'a>(
    cx: &'a mut UiContext<'_>,
    placeholder: impl Into<String>,
    binding: Signal<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    cx.text_input(binding)
        .placeholder(placeholder.into())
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
        cx.text(label)
            .font_size(theme.meta)
            .font_weight(600)
            .text_color(theme.ink_secondary);
        cx.text_input(binding)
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

/// A navigation bar row: optional accent "Back" ghost button and a bold title.
pub fn app_bar<'a>(
    cx: &'a mut UiContext<'_>,
    title: impl Into<String>,
    theme: Theme,
    on_back: Option<impl Fn() + 'static>,
) -> NodeBuilder<'a> {
    let title = title.into();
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
                        .transition(TransitionSpec::spring(320, 0.82, 0.34))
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
                .gap(theme.xs)
                .min_height(theme.min_hit)
                .flex_grow(1.0)
                .haptic(HapticStyle::Light)
                .on_tap(move || select(i));
            }
        })
        .padding(scion_core::Insets {
            top: theme.s,
            bottom: theme.xs,
            left: theme.s,
            right: theme.s,
        })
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
