//! First-party component library: flagship-quality building blocks on authentic native views.
//!
//! Every component is a plain function over [`UiContext`] that mounts real OS primitives
//! (`UIButton`, `UITextField`, `UILabel`, `UIScrollView`, system symbols) and returns the root
//! [`NodeBuilder`] so callers can chain `.tag`, `.on_tap`, `.reactive`, or layout modifiers.
//! Styling comes entirely from a [`Theme`], so an app re-skins from one value. Nothing here is
//! rasterized: the OS draws every pixel, VoiceOver reads every control.

use std::cell::Cell;
use std::rc::Rc;

use scion_core::{
    A11yRole, A11yState, Align, BackgroundStyle, Corners, Dimension, EventKind, EventPayload,
    HapticStyle, Insets, Justify, NodeBuilder, PanEvent, PanMotionAxis, PanMotionConfig,
    ProgressValue, ReturnKeyType, ScrollAxis, Signal, TextContent, Transform, UiContext, after_ms,
    dismiss_keyboard,
};
use scion_layout::TextTraits;
use scion_layout::motion::{MotionKind, MotionTransform, is_played};

use crate::blocks::commerce::PAGED_TAG;
use crate::physics::{FeedbackStyle, Tactile};
use crate::chrome::{GLASS_DOCK_TAG, SHEET_CONTENT_TAG};
use crate::fit::{Fit, card_inset, fixed_place, in_room, row_or_column, title_that_fits};
use crate::icon::{Icon, chevron_back, chevron_forward};
use crate::theme::{Elevated, Elevation, Theme, relative_luminance};
use crate::motion::{self, MotionModifiers, Spring, scroll_to_x};
use crate::typography::{TextStyle, Typography};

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

/// Size scale of a [`Button`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonSize {
    /// Compact (`min_height` 44pt for HIG compliance, tighter horizontal padding and meta text).
    Small,
    /// Standard action button (body text, 44pt height).
    Medium,
    /// Prominent CTA button (52pt height, generous horizontal padding).
    Large,
}

/// Configurable native button supporting variants, sizes, leading icons, reactive loading spinner
/// (`cx.spinner()`), disabled state (`A11yState::disabled`), and full-width vs. content-width sizing.
#[derive(Clone, Debug)]
pub struct Button {
    label: String,
    variant: ButtonVariant,
    size: ButtonSize,
    full_width: bool,
    leading_icon: Option<String>,
    loading: Option<Signal<bool>>,
    disabled: Option<Signal<bool>>,
    theme: Theme,
}

impl Button {
    /// Creates a primary medium full-width button.
    #[must_use]
    pub fn new(label: impl Into<String>, theme: Theme) -> Self {
        Self {
            label: label.into(),
            variant: ButtonVariant::Primary,
            size: ButtonSize::Medium,
            full_width: true,
            leading_icon: None,
            loading: None,
            disabled: None,
            theme,
        }
    }

    /// Selects the visual variant.
    #[must_use]
    pub const fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Selects the button size scale.
    #[must_use]
    pub const fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// Controls whether the button stretches to 100% width (default `true`).
    #[must_use]
    pub const fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Adds a leading system symbol icon before the label.
    #[must_use]
    pub fn leading_icon(mut self, symbol: impl Into<String>) -> Self {
        self.leading_icon = Some(symbol.into());
        self
    }

    /// Binds a reactive loading state: displays a native spinner and blocks taps while `true`.
    #[must_use]
    pub const fn loading(mut self, loading: Signal<bool>) -> Self {
        self.loading = Some(loading);
        self
    }

    /// Binds a reactive disabled state: dims the button, sets `A11yState::disabled`, and blocks taps.
    #[must_use]
    pub const fn disabled(mut self, disabled: Signal<bool>) -> Self {
        self.disabled = Some(disabled);
        self
    }

    /// Mounts the button with tap callback `on_tap`.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        on_tap: impl Fn() + 'static,
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let (bg, ink, border_w, border) = match self.variant {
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
        let (font_size, min_h, pad) = match self.size {
            ButtonSize::Small => (theme.meta, theme.min_hit, Theme::inset_vh(theme.xs, theme.m)),
            ButtonSize::Medium => (theme.body, theme.min_hit, Theme::inset_vh(theme.s, theme.l)),
            ButtonSize::Large => (theme.body + 1.0, 52.0, Theme::inset_vh(theme.m, theme.xl)),
        };
        let haptic = match self.variant {
            ButtonVariant::Primary => HapticStyle::Medium,
            _ => HapticStyle::Light,
        };
        let feedback = match (self.variant, theme.feedback) {
            (ButtonVariant::Primary, FeedbackStyle::Ripple | FeedbackStyle::Bloom) => {
                (theme.accent_ink & 0xFFFF_FF00) | 0x3D
            }
            _ => theme.feedback_color(),
        };
        let loading = self.loading;
        let disabled = self.disabled;
        let label = self.label;
        let a11y = label.clone();
        let leading_icon = self.leading_icon;
        let mut style = TextStyle::label(theme).size(font_size).weight(700).color(ink);
        if self.full_width {
            // It has the whole page, so a word that does not fit in it could only be broken: its type stops where the word fills it.
            let room = Fit::of(cx.viewport()).within_padding(pad.left).room();
            let fits = in_room(cx, room, |cx| title_that_fits(cx.viewport(), style, &label));
            if fits.max_scale.is_some_and(|scale| scale < cx.viewport().font_scale) {
                style = fits;
            }
        }

        let mut row = cx
            .hstack(move |cx| {
                if let Some(load_sig) = loading {
                    cx.spinner()
                        .a11y_hidden(true)
                        .reactive(move |patch| {
                            patch.set_hidden(!load_sig.get());
                        });
                }
                if let Some(sym) = leading_icon {
                    let icon_node = Icon::system(sym, font_size, ink).mount(cx).a11y_hidden(true);
                    if let Some(load_sig) = loading {
                        icon_node.reactive(move |patch| {
                            patch.set_hidden(load_sig.get());
                        });
                    }
                }
                cx.text(label).text_style(style);
            })
            .a11y_group()
            .a11y_label(a11y)
            .a11y_role(A11yRole::Button)
            .align_items(Align::Center)
            .justify_content(Justify::Center)
            .gap(theme.s)
            .background(bg)
            .border(border_w, border)
            .corner_radius(theme.radius_pill)
            .min_height(min_h)
            .padding(pad)
            .haptic(haptic)
            .touch_feedback_style(theme.feedback, feedback)
            .reactive(move |patch| {
                let is_loading = loading.is_some_and(|s| s.get());
                let is_disabled = disabled.is_some_and(|s| s.get()) || is_loading;
                patch.set_opacity(if is_disabled { 0.48 } else { 1.0 });
                patch.set_inert(is_disabled);
                patch.set_a11y_disabled(is_disabled);
            })
            .on_tap(move || {
                let is_loading = loading.is_some_and(|s| s.get_untracked());
                let is_disabled = disabled.is_some_and(|s| s.get_untracked()) || is_loading;
                if !is_disabled {
                    on_tap();
                }
            });
        if self.full_width {
            row = row.width(Dimension::Percent(100.0));
        }
        row
    }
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
        .haptic(haptic)
        .touch_feedback_style(theme.feedback, feedback)
}

/// Fill and ink for a selectable [`chip`] in the given state (for reactive re-styling).
#[must_use]
pub const fn chip_colors(theme: Theme, selected: bool) -> (u32, u32) {
    if selected {
        (theme.ink, theme.surface_elevated)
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

/// Configurable search bar with leading magnifier symbol, reactive clear button (44pt target),
/// and optional Cancel button that clears focus/keyboard.
#[derive(Clone, Debug)]
pub struct SearchBar {
    pub(crate) placeholder: String,
    pub(crate) show_cancel: bool,
    pub(crate) cancel_label: String,
    pub(crate) theme: Theme,
}

impl SearchBar {
    /// Creates a [`SearchBar`] with `placeholder`.
    #[must_use]
    pub fn new(placeholder: impl Into<String>, theme: Theme) -> Self {
        Self {
            placeholder: placeholder.into(),
            show_cancel: false,
            cancel_label: "Cancel".into(),
            theme,
        }
    }

    /// Shows a trailing Cancel button that clears the query, dismisses the keyboard, and runs
    /// `on_cancel`.
    #[must_use]
    pub const fn show_cancel(mut self, show: bool) -> Self {
        self.show_cancel = show;
        self
    }

    /// Overrides the Cancel button text (for localization).
    #[must_use]
    pub fn cancel_label(mut self, label: impl Into<String>) -> Self {
        self.cancel_label = label.into();
        self
    }

    /// Mounts the search bar bound two-way to `binding`.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        binding: Signal<String>,
        on_cancel: impl Fn() + 'static,
    ) -> NodeBuilder<'a> {
        self.mount_submitting(cx, binding, on_cancel, None)
    }

    /// Mounts the search bar, calling `on_submit` when the keyboard's Search key is pressed.
    ///
    /// This exists because the builder `mount` returns is the bar's *container*, and only a text
    /// input raises `Submit`: `search_field(..).on_submit(..)` bound a handler that could never be
    /// called. The handler has to reach the field inside, so it is given here.
    pub fn mount_submitting<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        binding: Signal<String>,
        on_cancel: impl Fn() + 'static,
        on_submit: Option<Box<dyn Fn() + 'static>>,
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let placeholder = self.placeholder;
        let show_cancel = self.show_cancel;
        let cancel_label = self.cancel_label;
        cx.hstack(move |cx| {
            cx.hstack(move |cx| {
                Icon::system("magnifyingglass", 16.0, theme.ink_secondary)
                    .mount(cx)
                    .a11y_hidden(true);
                let field = cx
                    .text_input(binding)
                    .a11y_label(placeholder.clone())
                    .placeholder(placeholder)
                    .placeholder_color(theme.ink_secondary)
                    .return_key_type(ReturnKeyType::Search)
                    .font_size(theme.body)
                    .text_color(theme.ink)
                    .background(theme.transparent)
                    .min_height(theme.min_hit)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                match on_submit {
                    Some(submit) => field.on_submit(submit),
                    None => field,
                };
                cx.vstack(|cx| {
                    Icon::system("xmark.circle.fill", 16.0, theme.ink_secondary)
                        .mount(cx)
                        .a11y_hidden(true);
                })
                .a11y_label("Clear search")
                .a11y_role(A11yRole::Button)
                .width(Dimension::Px(theme.min_hit))
                .height(Dimension::Px(theme.min_hit))
                .flex_shrink(0.0)
                .align_items(Align::Center)
                .justify_content(Justify::Center)
                .haptic(HapticStyle::Light)
                .reactive(move |patch| {
                    let empty = binding.get().is_empty();
                    patch.set_hidden(empty);
                    patch.set_inert(empty);
                })
                .on_tap(move || binding.set(String::new()));
            })
            .align_items(Align::Center)
            .gap(theme.xs)
            .padding(Insets {
                top: 0.0,
                bottom: 0.0,
                left: theme.m,
                right: theme.xs,
            })
            .background(theme.surface_elevated)
            .border(theme.hairline_width, theme.hairline)
            .corner_radius(theme.radius_pill)
            .min_height(theme.min_hit)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));

            if show_cancel {
                search_cancel(cx, cancel_label, binding, theme, on_cancel);
            }
        })
        .tag("search-bar")
        .align_items(Align::Center)
        .gap(theme.xs)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// The button beside a search field that clears it, puts the keyboard away and runs `on_cancel`.
pub(crate) fn search_cancel(
    cx: &mut UiContext<'_>,
    label: String,
    binding: Signal<String>,
    theme: Theme,
    on_cancel: impl Fn() + 'static,
) {
    cx.button(label.clone())
        .a11y_label(label)
        .font_size(theme.body)
        .font_weight(600)
        .text_color(theme.accent)
        .background(theme.transparent)
        .min_height(theme.min_hit)
        .padding(Insets::symmetric(0.0, theme.s))
        .flex_shrink(0.0)
        .haptic(HapticStyle::Light)
        .on_tap(move || {
            binding.set(String::new());
            dismiss_keyboard();
            on_cancel();
        });
}

/// A pill search input with leading magnifier icon and reactive clear button.
pub fn search_field<'a>(
    cx: &'a mut UiContext<'_>,
    placeholder: impl Into<String>,
    binding: Signal<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    SearchBar::new(placeholder, theme).mount(cx, binding, || {})
}

/// A search field that calls `on_submit` when the keyboard's Search key is pressed.
///
/// Use this rather than `search_field(..).on_submit(..)`: that binds to the bar's container, and
/// only a text input raises `Submit`, so the handler never ran.
pub fn search_field_submitting<'a>(
    cx: &'a mut UiContext<'_>,
    placeholder: impl Into<String>,
    binding: Signal<String>,
    theme: Theme,
    on_submit: impl Fn() + 'static,
) -> NodeBuilder<'a> {
    SearchBar::new(placeholder, theme).mount_submitting(cx, binding, || {}, Some(Box::new(on_submit)))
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
        caption(cx, &label, theme);
        // The caption above is a separate label; screen readers need the name on the field.
        text_input_control(cx, label, placeholder, binding, theme, None, None).width(Dimension::Percent(100.0));
    })
    .gap(theme.xs)
    .width(Dimension::Percent(100.0))
}

/// The small label above an input. Nothing is drawn for an empty one: a blank text node still
/// takes a line of height, and a screen reader still stops on it.
fn caption(cx: &mut UiContext<'_>, label: &str, theme: Theme) {
    if label.trim().is_empty() {
        return;
    }
    cx.text(label.to_string())
        .font_size(theme.meta)
        .font_weight(600)
        .text_color(theme.ink_secondary);
}

/// The input of a text field: styled, named for a screen reader, and nothing else around it.
///
/// `on_blur` is wired to the control itself, because only a control is ever focused — the same
/// callback on a surrounding stack is never called by either host.
pub(crate) fn text_input_control<'a>(
    cx: &'a mut UiContext<'_>,
    name: String,
    placeholder: String,
    binding: Signal<String>,
    theme: Theme,
    content: Option<TextContent>,
    on_blur: Option<Box<dyn Fn()>>,
) -> NodeBuilder<'a> {
    let field = cx
        .text_input(binding)
        .a11y_label(name)
        .placeholder(placeholder)
        .placeholder_color(theme.ink_secondary)
        .font_size(theme.body)
        .text_color(theme.ink)
        .background(theme.surface_elevated)
        .border(theme.hairline_width, theme.hairline)
        .corner_radius(theme.radius_card)
        .min_height(theme.min_hit)
        .padding(Theme::inset(theme.m));
    let field = match content {
        None => field,
        Some(content) => field.content_type(content),
    };
    match on_blur {
        None => field,
        Some(blur) => field.on_focus_changed(move |focused| {
            if !focused {
                blur();
            }
        }),
    }
}

/// An elevated card: rounded, hairline-bordered surface with the theme's card shadow.
pub fn card<'a>(
    cx: &'a mut UiContext<'_>,
    theme: Theme,
    children: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    let inset = card_inset(cx.viewport(), theme);
    cx.vstack(children)
        .elevated(theme, Elevation::Card)
        .padding(Theme::inset(inset))
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
}

/// A centered empty / intro state: symbol, headline, supporting line, then any `extra`
/// children (typically a [`button`] call-to-action).
///
/// It is the error state too, called `ErrorState` or `error_state` elsewhere: say what did not work, and give a button that
/// tries again.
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
    // The air at the sides gives way to a long word at large type.
    let fit = Fit::of(cx.viewport());
    let headline = TextStyle::label(theme).size(theme.title).weight(700).color(theme.ink);
    let headline = title_that_fits(cx.viewport(), headline, &title);
    let longest = fit.word(&title, headline).max(fit.word(&subtitle, TextStyle::body(theme)));
    let side = theme.xl.min(((fit.room() - longest) / 2.0).max(0.0));
    cx.vstack(move |cx| {
        Icon::system(icon, 40.0, theme.ink_secondary).mount(cx);
        cx.text(title).text_style(headline).text_align(scion_core::TextAlign::Center);
        cx.text(subtitle)
            .font_size(theme.body)
            .text_color(theme.ink_secondary)
            .text_align(scion_core::TextAlign::Center);
        extra(cx);
    })
    .align_items(Align::Center)
    .justify_content(Justify::Center)
    .gap(theme.m)
    .padding(Theme::inset_vh(theme.xl, side))
    .width(Dimension::Percent(100.0))
}

/// A navigation bar row: a bold title (a header for VoiceOver / TalkBack). For a pushed screen
/// use [`app_bar_with_back`].
pub fn app_bar<'a>(cx: &'a mut UiContext<'_>, title: impl Into<String>, theme: Theme) -> NodeBuilder<'a> {
    app_bar_inner(cx, title.into(), theme, 0.0, None::<(String, fn())>)
}

/// [`app_bar`] with an accent "Back" ghost button that runs `on_back` (typically `router.pop()`).
pub fn app_bar_with_back<'a>(
    cx: &'a mut UiContext<'_>,
    title: impl Into<String>,
    theme: Theme,
    on_back: impl Fn() + 'static,
) -> NodeBuilder<'a> {
    app_bar_inner(cx, title.into(), theme, 0.0, Some(("Back".to_string(), on_back)))
}

/// [`app_bar`], and the label and handler of its back button if it has one.
pub(crate) fn app_bar_inner<'a>(
    cx: &'a mut UiContext<'_>,
    title: String,
    theme: Theme,
    // How much of the line the buttons at its end take.
    taken: f32,
    back: Option<(String, impl Fn() + 'static)>,
) -> NodeBuilder<'a> {
    let style = TextStyle::label(theme).size(theme.title).weight(700).color(theme.ink);
    let longest = title.split(scion_layout::ends_a_line).max_by_key(|word| word.chars().count()).unwrap_or("");
    let style = fixed_place(style, longest, Fit::of(cx.viewport()).room() - taken);
    cx.hstack(move |cx| {
        if let Some((label, back)) = back {
            let spoken = label.clone();
            cx.hstack(move |cx| {
                Icon::system(chevron_back(cx.viewport()), 16.0, theme.accent)
                    .weight(600)
                    .mount(cx)
                    .a11y_hidden(true);
                cx.text(label)
                    .max_lines(1)
                    .font_size(theme.body)
                    .font_weight(600)
                    .text_color(theme.accent);
            })
            .a11y_group()
            .a11y_label(spoken)
            .a11y_role(A11yRole::Button)
            .align_items(Align::Center)
            .gap(theme.xs)
            .min_height(theme.min_hit)
            .min_width(Dimension::Px(theme.min_hit))
            .padding(Insets::symmetric(0.0, theme.xs))
            .haptic(HapticStyle::Light)
            .touch_feedback(theme)
            .on_tap(back);
        }
        cx.text(title)
            .a11y_role(A11yRole::Header)
            .text_style(style)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
    })
    // Where the button leaves too little for a word of the title, the title gets a line of its own.
    .flex_wrap(true)
    .align_items(Align::Center)
    .gap(theme.s)
    .min_height(theme.min_hit)
    .width(Dimension::Percent(100.0))
}

/// Large-title navigation header that collapses smoothly into a compact inline title bar as
/// `scroll_y` moves past `36pt` (standard iOS large-title / Material medium top-bar behavior).
pub fn large_title_bar<'a>(
    cx: &'a mut UiContext<'_>,
    title: impl Into<String>,
    scroll_y: Signal<f32>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let title = title.into();
    let compact = title.clone();
    cx.vstack(move |cx| {
        large_title_compact(cx, compact, scroll_y, theme);
        large_title_display(cx, title, scroll_y, theme);
    })
    .tag("large-title-bar")
    .gap(theme.xs)
    .width(Dimension::Percent(100.0))
}

/// The inline bar half of a large title: empty until the large title has scrolled away, then
/// showing the title itself. It belongs in a pinned header — see
/// [`crate::responsive::PageScaffold::mount_with_large_title`] — because a bar that scrolls with
/// the body has nothing left to say by the time it is off the screen.
pub fn large_title_compact<'a>(
    cx: &'a mut UiContext<'_>,
    title: impl Into<String>,
    scroll_y: Signal<f32>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let title = title.into();
    cx.hstack(move |cx| {
        cx.text(title)
            .max_lines(1)
            .font_size(theme.body + 1.0)
            .font_weight(700)
            .text_color(theme.ink)
            .opacity(0.0)
            .reactive(move |patch| {
                let t = ((scroll_y.get() - 28.0) / 20.0).clamp(0.0, 1.0);
                patch.set_opacity(t);
            });
    })
    .tag("large-title-compact")
    .align_items(Align::Center)
    .justify_content(Justify::Center)
    .min_height(theme.min_hit)
    .width(Dimension::Percent(100.0))
}

/// The display half of a large title: the big line at the top of the body, which fades and then
/// gives up its height as the body scrolls under the pinned bar.
pub fn large_title_display<'a>(
    cx: &'a mut UiContext<'_>,
    title: impl Into<String>,
    scroll_y: Signal<f32>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let title = title.into();
    let style = TextStyle::label(theme).size((theme.title + 8.0).min(34.0)).weight(800).color(theme.ink);
    let style = title_that_fits(cx.viewport(), style, &title);
    cx.text(title)
        .tag("large-title-display")
        .a11y_role(A11yRole::Header)
        .text_style(style)
        .reactive(move |patch| {
            let y = scroll_y.get();
            let alpha = (1.0 - y / 36.0).clamp(0.0, 1.0);
            patch.set_opacity(alpha);
            patch.set_hidden(y > 48.0);
        })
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

/// Says that the component being built has the bottom inset inside it.
pub(crate) fn claim_safe_bottom() {
    SAFE_BOTTOM_CLAIMED.with(|c| c.set(true));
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
    tab_dock_with(cx, items, theme, None, is_active, on_select)
}

/// [`tab_dock`] whose tabs ask `badge` what their badges say.
pub(crate) fn tab_dock_with<'a>(
    cx: &'a mut UiContext<'_>,
    items: &[(&str, &str)],
    theme: Theme,
    badge: Option<crate::native::TabBadge>,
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
                let active_for_row = is_active.clone();
                let select = on_select.clone();
                let a11y = label.clone();
                let (badge, spoken) = (badge.clone(), badge.clone());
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
                    let icon = move |cx: &mut UiContext<'_>| {
                        Icon::system(symbol, 22.0, theme.ink_secondary)
                            .mount(cx)
                            .reactive(move |patch| {
                                patch.set_text_color(if active_for_icon(i) {
                                    theme.accent
                                } else {
                                    theme.ink_secondary
                                });
                            });
                    };
                    match badge {
                        Some(badge) => tab_badge(cx, theme, move || badge(i), icon),
                        None => icon(cx),
                    }
                    cx.text(label)
                        // A dock is one row of fixed height at the bottom of every screen, so its
                        // labels follow Dynamic Type only so far: past this they would wrap into
                        // the icons. The name is still read out in full.
                        .text_style(TextStyle::caption(theme).weight(600).max_scale(1.3))
                        .max_lines(1)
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
                // Colour and a pill are what a sighted user sees; without this a screen reader is
                // read five tabs and told nothing about which one it is on.
                .reactive(move |patch| {
                    let value = spoken.as_ref().and_then(|badge| badge(i));
                    patch.set_a11y_state(A11yState { value, ..A11yState::selected(active_for_row(i)) });
                })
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
        claim_safe_bottom();
        cx.view(|_| {})
            .tag(scion_layout::SAFE_BOTTOM_TAG)
            .width(Dimension::Percent(100.0));
    })
    .tag(GLASS_DOCK_TAG)
    .background(theme.surface_elevated)
    .width(Dimension::Percent(100.0))
}

/// `icon` with what `says` at its upper end: a number, or a dot for an empty text. It takes no room, so a tab
/// does not move when it comes.
fn tab_badge(
    cx: &mut UiContext<'_>,
    theme: Theme,
    says: impl Fn() -> Option<String> + Clone + 'static,
    icon: impl FnOnce(&mut UiContext<'_>),
) {
    const SIZE: f32 = 16.0;
    cx.zstack(move |cx| {
        icon(cx);
        let shown = says.clone();
        cx.reactive_text(move || says().unwrap_or_default())
            .text_style(TextStyle::caption(theme).weight(700).max_scale(1.0))
            .text_color(if relative_luminance(theme.danger) > 0.4 { 0x0000_00FF } else { 0xFFFF_FFFF })
            .max_lines(1)
            .background(theme.danger)
            .corner_radius(SIZE / 2.0)
            .min_width(Dimension::Px(SIZE))
            .padding(scion_core::Insets { top: 0.0, bottom: 0.0, left: 4.0, right: 4.0 })
            .align_self(Align::Start)
            .transform(Transform { translate_x: 14.0, translate_y: -4.0, ..Transform::default() })
            // The tab says it with its name.
            .a11y_hidden(true)
            .reactive(move |patch| patch.set_hidden(shown().is_none()));
    });
}

/// A grouped quantity stepper: one outlined pill holding − / value / +, clamped to `min..=max`.
pub fn stepper<'a>(
    cx: &'a mut UiContext<'_>,
    value: Signal<u8>,
    min: u8,
    max: u8,
    theme: Theme,
) -> NodeBuilder<'a> {
    stepper_named(cx, value, min, max, ["Decrease".to_string(), "Increase".to_string()], theme)
}

/// [`stepper`] with the spoken names of its two buttons.
pub(crate) fn stepper_named<'a>(
    cx: &'a mut UiContext<'_>,
    value: Signal<u8>,
    min: u8,
    max: u8,
    [decrease, increase]: [String; 2],
    theme: Theme,
) -> NodeBuilder<'a> {
    cx.restores(value);
    cx.allows(value, |count| (min..=max.max(min)).contains(count));
    cx.hstack(move |cx| {
        cx.button("\u{2212}")
            .a11y_label(decrease)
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
            .a11y_label(increase)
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
    .bound_to(value)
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

/// Initials in a circle of `size`. The circle does not grow with the type, so they stop where two letters fill it.
pub(crate) fn initials_style(font_size: f32, size: f32, theme: Theme) -> TextStyle {
    fixed_place(TextStyle::label(theme).size(font_size).weight(700).color(theme.accent_ink), "MW", size * 0.84)
}

/// A circular accent avatar with centered initials.
pub fn avatar<'a>(
    cx: &'a mut UiContext<'_>,
    initials: impl Into<String>,
    size: f32,
    theme: Theme,
) -> NodeBuilder<'a> {
    let initials = initials.into();
    let style = initials_style(size * 0.4, size, theme);
    cx.vstack(move |cx| {
        cx.text(initials).text_style(style).max_lines(1);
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
    let style = initials_style((size * 0.4).min(theme.body), size, theme);
    cx.vstack(move |cx| {
        cx.reactive_text(initials).text_style(style).max_lines(1);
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

/// Configurable settings / menu row supporting optional leading icon, subtitle, trailing value
/// text, chevron toggle, grouped (borderless inside a shared card) vs standalone card appearance,
/// and native touch press feedback.
#[derive(Clone, Debug)]
pub struct ListRow {
    icon: Option<String>,
    label: String,
    subtitle: Option<String>,
    trailing_text: Option<String>,
    chevron: bool,
    grouped: bool,
    theme: Theme,
}

impl ListRow {
    /// Creates a [`ListRow`] with `label`.
    #[must_use]
    pub fn new(label: impl Into<String>, theme: Theme) -> Self {
        Self {
            icon: None,
            label: label.into(),
            subtitle: None,
            trailing_text: None,
            chevron: true,
            grouped: false,
            theme,
        }
    }

    /// Adds a leading system symbol icon.
    #[must_use]
    pub fn icon(mut self, symbol: impl Into<String>) -> Self {
        self.icon = Some(symbol.into());
        self
    }

    /// Adds a secondary subtitle line beneath the label.
    #[must_use]
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Adds trailing status or value text before the chevron.
    #[must_use]
    pub fn trailing_text(mut self, text: impl Into<String>) -> Self {
        self.trailing_text = Some(text.into());
        self
    }

    /// Controls whether the trailing disclosure chevron is shown (default `true`).
    #[must_use]
    pub const fn chevron(mut self, show: bool) -> Self {
        self.chevron = show;
        self
    }

    /// Removes the outer card border/radius so rows stack cleanly inside a grouped card separated
    /// by [`divider`]s.
    #[must_use]
    pub const fn grouped(mut self, grouped: bool) -> Self {
        self.grouped = grouped;
        self
    }

    /// Mounts the row with tap callback `on_tap`.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        on_tap: impl Fn() + 'static,
    ) -> NodeBuilder<'a> {
        let theme = self.theme;
        let icon = self.icon;
        let label = self.label;
        let subtitle = self.subtitle;
        let trailing = self.trailing_text;
        let chevron = self.chevron;
        let a11y = match (&subtitle, &trailing) {
            (Some(sub), Some(tr)) => format!("{label}, {sub}, {tr}"),
            (Some(sub), None) => format!("{label}, {sub}"),
            (None, Some(tr)) => format!("{label}, {tr}"),
            (None, None) => label.clone(),
        };
        let inset = card_inset(cx.viewport(), theme);
        let (has_symbol, has_chevron) = row_ornaments(cx, &label, theme);
        let icon = icon.filter(|_| has_symbol);
        let chevron = chevron && has_chevron;
        let row = cx
            .hstack(move |cx| {
                if let Some(sym) = icon {
                    Icon::system(sym, 20.0, theme.ink_secondary)
                        .mount(cx)
                        .a11y_hidden(true);
                }
                // The value goes below the label where both do not fit, and the chevron stays at the edge.
                cx.hstack(move |cx| {
                    cx.vstack(move |cx| {
                        cx.text(label)
                            .font_size(theme.body)
                            .font_weight(600)
                            .text_color(theme.ink);
                        if let Some(sub) = subtitle {
                            cx.text(sub)
                                .font_size(theme.meta)
                                .text_color(theme.ink_secondary);
                        }
                    })
                    .gap(2.0)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                    if let Some(tr) = trailing {
                        cx.text(tr)
                            .font_size(theme.meta)
                            .font_weight(600)
                            .text_color(theme.ink_secondary);
                    }
                })
                .flex_wrap(true)
                .align_items(Align::Center)
                .gap(theme.xs)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
                if chevron {
                    Icon::system(chevron_forward(cx.viewport()), 14.0, theme.ink_secondary)
                        .mount(cx)
                        .a11y_hidden(true);
                }
            })
            .a11y_group()
            .a11y_label(a11y)
            .a11y_role(A11yRole::Button)
            .align_items(Align::Center)
            .gap(theme.m)
            .min_height(theme.min_hit)
            .width(Dimension::Percent(100.0))
            .haptic(HapticStyle::Light)
            .touch_feedback(theme)
            .on_tap(on_tap);
        if self.grouped {
            row.padding(Theme::inset_vh(theme.m, theme.xs))
        } else {
            row.background(theme.surface_elevated)
                .border(theme.hairline_width, theme.hairline)
                .corner_radius(theme.radius_card)
                .padding(Theme::inset(inset))
        }
    }
}

/// A settings-style list row: leading symbol, left-aligned label, trailing chevron, press feedback.
pub fn list_row<'a>(
    cx: &'a mut UiContext<'_>,
    icon: impl Into<String>,
    label: impl Into<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let icon = icon.into();
    let label = label.into();
    let a11y = label.clone();
    let (has_symbol, has_chevron) = row_ornaments(cx, &label, theme);
    let inset = card_inset(cx.viewport(), theme);
    cx.hstack(move |cx| {
        if has_symbol {
            Icon::system(icon, 20.0, theme.ink_secondary).mount(cx).a11y_hidden(true);
        }
        cx.text(label)
            .font_size(theme.body)
            .font_weight(600)
            .text_color(theme.ink)
            .flex_grow(1.0);
        if has_chevron {
            Icon::system(chevron_forward(cx.viewport()), 14.0, theme.ink_secondary).mount(cx).a11y_hidden(true);
        }
    })
    .a11y_group()
    .a11y_label(a11y)
    .a11y_role(A11yRole::Button)
    .align_items(Align::Center)
    .gap(theme.m)
    .background(theme.surface_elevated)
    .border(theme.hairline_width, theme.hairline)
    .corner_radius(theme.radius_card)
    .min_height(theme.min_hit)
    .padding(Theme::inset(inset))
    .width(Dimension::Percent(100.0))
    .haptic(HapticStyle::Light)
    .touch_feedback(theme)
}

/// Whether the symbol in front of `label`, and the chevron after it, leave its longest word whole. They only decorate a row
/// that is a button by its role, so they are the parts that go: the symbol first.
fn row_ornaments(cx: &UiContext<'_>, label: &str, theme: Theme) -> (bool, bool) {
    // The narrowest such row: grouped, in a card.
    let fit = Fit::of(cx.viewport()).in_card(theme).within_padding(theme.xs);
    let word = fit.word(label, TextStyle::label(theme).size(theme.body).weight(600));
    (fit.beside(theme.m, &[20.0, word, 14.0]), fit.beside(theme.m, &[word, 14.0]))
}

/// An action that is only a word, beside a heading or a sentence: "See all". 44 points to the finger, with the word in the
/// middle of their height, and no room of its own on either side, so it ends where the row ends.
pub fn link_button<'a>(cx: &'a mut UiContext<'_>, label: impl Into<String>, theme: Theme) -> NodeBuilder<'a> {
    let label = label.into();
    let spoken = label.clone();
    cx.hstack(move |cx| {
        cx.text(label).text_style(TextStyle::label(theme).weight(600).color(theme.accent));
    })
    .a11y_group()
    .a11y_label(spoken)
    .a11y_role(A11yRole::Button)
    .align_items(Align::Center)
    .justify_content(Justify::End)
    .min_height(theme.min_hit)
    .min_width(Dimension::Px(theme.min_hit))
    .haptic(HapticStyle::Light)
    .touch_feedback(theme)
}

/// A full-width hairline divider.
pub fn divider<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    cx.view(|_| {})
        .a11y_hidden(true)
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
            Icon::system(icon_name, 20.0, accent).mount(cx).a11y_hidden(true);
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
                    Icon::system("xmark", 14.0, theme.ink_secondary).mount(cx).a11y_hidden(true);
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
            Icon::system(icon_name, 18.0, accent).mount(cx).a11y_hidden(true);
            cx.text(message)
                .font_size(theme.meta)
                .font_weight(600)
                .text_color(theme.ink)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
            cx.vstack(|cx| {
                Icon::system("xmark", 14.0, theme.ink_secondary).mount(cx).a11y_hidden(true);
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
        .elevated(theme, Elevation::Raised)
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

/// One queued notification managed by [`ToastQueue`].
#[derive(Clone)]
pub struct ToastItem {
    /// Monotonic id distinguishing consecutive identical toasts.
    pub id: u64,
    /// Visual tone and icon.
    pub kind: StatusKind,
    /// Human-readable message.
    pub message: String,
    /// Auto-dismiss duration in milliseconds (`0` disables auto-dismiss).
    pub duration_ms: u64,
    /// Optional inline action label (e.g. `"Undo"`).
    pub action_label: Option<String>,
    action: Option<Rc<dyn Fn()>>,
}

impl std::fmt::Debug for ToastItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToastItem")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("message", &self.message)
            .field("duration_ms", &self.duration_ms)
            .field("action_label", &self.action_label)
            .finish()
    }
}

/// `Copy` handle to a timed FIFO toast queue driven by [`scion_core::VirtualClock`].
#[derive(Clone, Copy, Debug)]
pub struct ToastQueue {
    items: Signal<Vec<ToastItem>>,
    next_id: Signal<u64>,
}

impl ToastQueue {
    /// Default auto-dismiss duration (`3000ms`).
    pub const DEFAULT_DURATION_MS: u64 = 3_000;

    /// Creates a new [`ToastQueue`] scoped to `cx`.
    pub fn create(cx: &mut UiContext<'_>) -> Self {
        let queue = Self { items: cx.component_state(Vec::new()), next_id: cx.component_state(1u64) };
        // The time of a message runs here and not where it was sent from. A timer ends with the part of the page that started it,
        // and that part is often gone at once: a form that closes on "Saved", a list that is built again without its row.
        let timed = Cell::new(0u64);
        cx.use_effect(move || {
            let head = queue.items.with(|items| items.first().map(|item| (item.id, item.duration_ms)));
            let Some((id, duration_ms)) = head.filter(|(_, duration_ms)| *duration_ms > 0) else { return };
            if timed.replace(id) != id {
                after_ms(duration_ms, move || {
                    if queue.items.get_untracked().first().is_some_and(|item| item.id == id) {
                        queue.dismiss();
                    }
                });
            }
        });
        queue
    }

    /// Enqueues a toast with [`Self::DEFAULT_DURATION_MS`].
    pub fn show(self, kind: StatusKind, message: impl Into<String>) {
        self.show_for(kind, message, Self::DEFAULT_DURATION_MS);
    }

    /// Enqueues a toast auto-dismissing after `duration_ms` on the [`scion_core::VirtualClock`].
    pub fn show_for(self, kind: StatusKind, message: impl Into<String>, duration_ms: u64) {
        self.enqueue(kind, message.into(), duration_ms, None, None);
    }

    /// Enqueues a toast with an inline action button (for example `"Undo"`).
    pub fn show_with_action(
        self,
        kind: StatusKind,
        message: impl Into<String>,
        duration_ms: u64,
        action_label: impl Into<String>,
        on_action: impl Fn() + 'static,
    ) {
        self.enqueue(
            kind,
            message.into(),
            duration_ms,
            Some(action_label.into()),
            Some(Rc::new(on_action)),
        );
    }

    fn enqueue(
        self,
        kind: StatusKind,
        message: String,
        duration_ms: u64,
        action_label: Option<String>,
        action: Option<Rc<dyn Fn()>>,
    ) {
        let id = self.next_id.get_untracked();
        self.next_id.set(id.wrapping_add(1).max(1));
        self.items.update(|q| {
            q.push(ToastItem {
                id,
                kind,
                message,
                duration_ms,
                action_label,
                action,
            });
        });
    }

    /// Dismisses the currently visible head toast. The next one in the queue has its time from then on.
    pub fn dismiss(self) {
        self.items.update(|items| {
            if !items.is_empty() {
                items.remove(0);
            }
        });
    }

    /// Returns the number of queued toasts (including the visible head).
    #[must_use]
    pub fn len(self) -> usize {
        self.items.get_untracked().len()
    }

    /// Returns whether no toasts are currently queued.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
}

/// Mounts a floating toast host displaying the active head of `queue` with optional action and
/// accessible dismiss controls.
pub fn toast_host<'a>(
    cx: &'a mut UiContext<'_>,
    queue: ToastQueue,
    theme: Theme,
) -> NodeBuilder<'a> {
    toast_host_over(cx, queue, theme, 0.0)
}

/// [`toast_host`] with `clearance` points kept free under the message, for a tab bar that floats there.
pub fn toast_host_over<'a>(
    cx: &'a mut UiContext<'_>,
    queue: ToastQueue,
    theme: Theme,
    clearance: f32,
) -> NodeBuilder<'a> {
    let below = cx.viewport().safe_insets.bottom + theme.m + clearance;
    // As high as the message and no higher. In a stack that fills the window everything else is stretched over all of it.
    // What is kept free is a margin, so that a touch on it goes to what is there.
    cx.vstack(move |cx| {
        toast_pill(cx, queue, theme);
    })
    .tag(scion_layout::OVER_KEYBOARD_TAG)
    .align_self(Align::End)
    .align_items(Align::Center)
    .padding(Insets::symmetric(0.0, theme.l))
    .margin(Insets { bottom: below, ..Insets::ZERO })
    .width(Dimension::Percent(100.0))
}

fn toast_pill<'a>(cx: &'a mut UiContext<'_>, queue: ToastQueue, theme: Theme) -> NodeBuilder<'a> {
    let items = queue.items;
    cx.hstack(move |cx| {
        cx.view(|_| {})
            .width(Dimension::Px(8.0))
            .height(Dimension::Px(8.0))
            .corner_radius(4.0)
            .flex_shrink(0.0)
            .reactive(move |patch| {
                let color = items
                    .get()
                    .first()
                    .map_or(theme.accent, |t| t.kind.colors(theme).1);
                patch.set_background_color(color);
            });
        cx.reactive_text(move || {
            items
                .get()
                .first()
                .map(|t| t.message.clone())
                .unwrap_or_default()
        })
        .font_size(theme.meta)
        .font_weight(600)
        .text_color(theme.ink)
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));

        cx.button("Action")
            .font_size(theme.meta)
            .font_weight(700)
            .text_color(theme.accent)
            .background(theme.transparent)
            .min_height(theme.min_hit)
            .padding(Insets::symmetric(0.0, theme.s))
            .flex_shrink(0.0)
            .haptic(HapticStyle::Light)
            .reactive(move |patch| {
                let label = items.get().first().and_then(|t| t.action_label.clone());
                let has = label.is_some();
                patch.set_hidden(!has);
                patch.set_inert(!has);
                if let Some(l) = label {
                    patch.set_text(l.clone());
                    patch.set_a11y_label(l);
                }
            })
            .on_tap(move || {
                let cb = items
                    .get_untracked()
                    .first()
                    .and_then(|t| t.action.clone());
                queue.dismiss();
                if let Some(run) = cb {
                    run();
                }
            });

        cx.vstack(|cx| {
            Icon::system("xmark", 14.0, theme.ink_secondary)
                .mount(cx)
                .a11y_hidden(true);
        })
        .a11y_label("Dismiss notification")
        .a11y_role(A11yRole::Button)
        .width(Dimension::Px(theme.min_hit))
        .height(Dimension::Px(theme.min_hit))
        .flex_shrink(0.0)
        .align_items(Align::Center)
        .justify_content(Justify::Center)
        .haptic(HapticStyle::Light)
        .on_tap(move || queue.dismiss());
    })
    .tag("toast-host")
    .a11y_role(A11yRole::Alert)
    .align_items(Align::Center)
    .gap(theme.s)
    .padding(Insets {
        top: theme.xs,
        bottom: theme.xs,
        left: theme.l,
        right: theme.xs,
    })
    .elevated(theme, Elevation::Overlay)
    .corner_radius(theme.radius_pill)
    .min_height(theme.min_hit)
    .width(Dimension::Percent(100.0))
    .max_width(Dimension::Px(480.0))
    .min_width(Dimension::Px(0.0))
    .transition(Spring::landing().transition())
    .reactive(move |patch| {
        let head = items.get();
        let show = !head.is_empty();
        patch.set_hidden(!show);
        patch.set_inert(!show);
        patch.set_opacity(if show { 1.0 } else { 0.0 });
        if let Some(first) = head.first() {
            patch.set_a11y_label(first.message.clone());
        }
    })
}

/// Native detented bottom sheet tagged with [`SHEET_CONTENT_TAG`] (`scion:sheet`).
///
/// Supports drag-to-detent & velocity-projected swipe-to-dismiss via [`MotionModifiers::on_pan_motion`],
/// modal overlay presentation driven by a `Signal<bool>` ([`BottomSheet::mount`]), and router sheet
/// content ([`BottomSheet::mount_content`]).
#[derive(Clone, Debug)]
pub struct BottomSheet {
    pub(crate) title: Option<String>,
    pub(crate) dismiss_on_backdrop: bool,
    pub(crate) detents: Vec<f32>,
    pub(crate) theme: Theme,
}

impl BottomSheet {
    /// Creates a [`BottomSheet`] styled by `theme`.
    #[must_use]
    pub const fn new(theme: Theme) -> Self {
        Self {
            title: None,
            dismiss_on_backdrop: true,
            detents: Vec::new(),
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

    /// Sets normalized detent heights in `(0.1..=1.0]` of the window (e.g. `vec![0.45, 0.9]`). The sheet is at least as high as the
    /// highest, and opens there where Scion draws it. Without any it is as high as what is in it. Dragging the
    /// sheet snaps between detents with release velocity and dismisses past the lowest detent.
    #[must_use]
    pub fn detents(mut self, detents: Vec<f32>) -> Self {
        self.detents = detents
            .into_iter()
            .map(|d| d.clamp(0.15, 1.0))
            .collect();
        self
    }

    /// Mounts the bottom sheet inside a reactive modal overlay driven by `visible`.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        visible: Signal<bool>,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        // It may follow something else that comes back, such as the row it was opened for.
        cx.restores_if_it_fits(visible);
        let theme = self.theme;
        let title = self.title;
        let dismiss = self.dismiss_on_backdrop;
        let detents = self.detents;
        let vp_h = cx.viewport().height;
        let mut sorted = detents;
        sorted.sort_by(|a, b| a.total_cmp(b));
        let max_detent = sorted.last().copied().unwrap_or(0.65);
        let mut snaps: Vec<f32> = sorted
            .iter()
            .rev()
            .map(|&d| ((max_detent - d) * vp_h).max(0.0))
            .collect();
        if snaps.is_empty() {
            snaps.push(0.0);
        }
        let dismiss_y = (vp_h * max_detent).max(260.0);
        let dismiss_threshold = snaps.last().copied().unwrap_or(0.0) + 110.0;
        // How far down it rests, and how far down the finger has it. A drag counts from where the sheet was, and not from the top.
        // Signals, because a tree that is built again, as when the phone goes dark, finds the sheet where it was.
        let (rests, at, was_open) = (cx.component_state(0.0_f32), cx.component_state(0.0_f32), cx.component_state(false));

        // As high as its highest stop, so that what is below a lower one is the rest of the sheet. Without stops it is as high as
        // what is in it.
        let least = if sorted.is_empty() { Dimension::Auto } else { Dimension::Percent(max_detent * 100.0) };
        cx.overlay(visible, dismiss, move |cx| {
            cx.vstack(move |cx| {
                let surface = Self::build_sheet_surface(
                    cx,
                    title,
                    theme,
                    true,
                    SHEET_CONTENT_TAG,
                    move || visible.set(false),
                    |cx| {
                        children(cx);
                        // The bar of the system is over the foot of the sheet.
                        cx.view(|_| {}).tag(scion_layout::SAFE_BOTTOM_TAG);
                    },
                )
                .min_height(least)
                .flex_shrink(0.0);
                let detents = snaps.clone();
                let mut pan_cfg = PanMotionConfig::new(PanMotionAxis::Y)
                    .bounds_y(0.0, dismiss_y);
                pan_cfg.snap_y = snaps;
                let sheet = surface
                    .on_pan_motion(pan_cfg)
                    .on_pan(move |ev| match ev {
                        PanEvent::Began => at.set(rests.get_untracked()),
                        PanEvent::Changed { dy, .. } => at.set(rests.get_untracked() + dy),
                        PanEvent::Ended { vy, .. } => {
                            // As the engine lets it rest.
                            rests.set(scion_core::nearest_detent(at.get_untracked(), &detents).unwrap_or(0.0));
                            if at.get_untracked() + vy * 0.2 > dismiss_threshold {
                                visible.set(false);
                            }
                        }
                    })
                    .id();
                // A sheet that was let go of is closed, and the engine still brings it to the height that was nearest. It opens where
                // it opened first. One that is open when the tree is built again stays where it was. Either is told to the engine and
                // not taken from it: a host that could not keep its views has an engine that knows nothing of this sheet.
                cx.use_effect(move || {
                    // It reads `was_open` to run again when that is taken back: with one sheet more or less each starts again, and that is
                    // certain only after this has run for the first time.
                    let opens = visible.get() && !was_open.get();
                    was_open.set_if_changed(visible.get_untracked());
                    if opens {
                        rests.set(0.0);
                    }
                    if visible.get_untracked() {
                        let y = rests.get_untracked();
                        at.set(y);
                        let _ = motion::animate(sheet).from_translate_y(y).translate_y(y).play();
                    }
                });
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
    /// native sheets (`UISheetPresentationController`).
    ///
    /// `on_close` runs for the close button and when the user swipes the native sheet away. Have it call
    /// `router.dismiss_sheet()`, or the router goes on saying that the sheet is open.
    pub fn mount_content<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        on_close: impl Fn() + 'static,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        let on_close = Rc::new(on_close);
        let swiped = Rc::clone(&on_close);
        Self::build_sheet_surface(cx, self.title, self.theme, true, SHEET_CONTENT_TAG, move || on_close(), |cx| {
            // What the host tells when the user swipes the sheet away. It is always on: whether the sheet
            // is open is the router's to say.
            let open = cx.create_signal(true);
            cx.switch(open)
                .on_value_changed(move |_| swiped())
                .tag(scion_core::native::part::OPEN)
                .hidden(true);
            children(cx);
        })
    }

    /// The surface of a sheet; `grabber` draws the pill to drag it by, which a native sheet has.
    pub(crate) fn build_sheet_surface<'a>(
        cx: &'a mut UiContext<'_>,
        title: Option<String>,
        theme: Theme,
        grabber: bool,
        tag: &'static str,
        on_close: impl Fn() + 'static,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        cx.vstack(move |cx| {
            // Drag grabber indicator pill (purely decorative).
            if grabber {
                cx.hstack(|cx| {
                    cx.view(|_| {})
                        .width(Dimension::Px(36.0))
                        .height(Dimension::Px(4.0))
                        .corner_radius(2.0)
                        .background(theme.hairline);
                })
                .a11y_hidden(true)
                .justify_content(Justify::Center)
                .width(Dimension::Percent(100.0));
            }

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
                    Icon::system("xmark", 16.0, theme.ink_secondary).mount(cx).a11y_hidden(true);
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
        .tag(tag)
        .gap(theme.m)
        .padding(Theme::inset(theme.l))
        .elevated(theme, Elevation::Overlay)
        .corners(Corners::TOP)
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
    pub(crate) title: String,
    pub(crate) message: String,
    pub(crate) confirm_label: String,
    pub(crate) cancel_label: Option<String>,
    pub(crate) destructive: bool,
    pub(crate) dismiss_on_backdrop: bool,
    pub(crate) theme: Theme,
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

    /// Configures whether tapping the scrim backdrop dismisses the dialog (default `true`). With `false` Android's Back does not
    /// either: one of its buttons has to be pressed.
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
        let inset = card_inset(cx.viewport(), theme);
        // Both as wide as the longer label, in a card that is no wider than this.
        let vp = cx.viewport();
        let fit = Fit::of(vp).within((vp.usable_width() - 2.0 * theme.l).min(DIALOG_WIDTH)).within_padding(inset);
        let half = [Some(&confirm_label), cancel_label.as_ref()]
            .into_iter()
            .flatten()
            .map(|label| fit.line(label, TextStyle::body(theme).weight(700)) + 2.0 * theme.l)
            .fold(0.0, f32::max);
        let beside = cancel_label.is_none() || fit.beside(theme.s, &[half, half]);

        let has_to_be_answered = !self.dismiss_on_backdrop;
        let dialog = cx.overlay(visible, self.dismiss_on_backdrop, move |cx| {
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
                    row_or_column(cx, beside, theme.s, move |cx| {
                        if let Some(cancel) = cancel_label {
                            button(cx, cancel, ButtonVariant::Secondary, theme)
                                .min_width(Dimension::Px(0.0))
                                .on_tap(move || visible.set(false));
                        }
                        button(cx, confirm_label, confirm_variant, theme)
                            .min_width(Dimension::Px(0.0))
                            .on_tap(move || {
                                on_confirm();
                                visible.set(false);
                            });
                    });
                })
                .a11y_role(A11yRole::Alert)
                .gap(theme.m)
                .padding(Theme::inset(inset))
                .elevated(theme, Elevation::Overlay)
                .width(Dimension::Percent(100.0))
                .max_width(Dimension::Px(DIALOG_WIDTH))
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
        .min_width(Dimension::Px(0.0));
        if has_to_be_answered { dialog.requires_answer() } else { dialog }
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

/// The widest an [`AlertDialog`] is.
const DIALOG_WIDTH: f32 = 360.0;

/// A segmented control with equal-width tabs and a spring-animated active pill. Where the labels do not fit in equal parts of
/// one line, it is a group of the same tabs in as many lines as they need, and the chosen one is filled in place.
#[derive(Clone, Debug)]
pub struct SegmentedControl<'s> {
    pub(crate) segments: &'s [&'s str],
    pub(crate) theme: Theme,
    room: Option<f32>,
}

impl<'s> SegmentedControl<'s> {
    /// Creates a [`SegmentedControl`] from slice of segment labels styled by `theme`.
    #[must_use]
    pub const fn new(segments: &'s [&'s str], theme: Theme) -> Self {
        Self { segments, theme, room: None }
    }

    /// Says how wide the control is where that is less than a card on a page, as in one pane of two.
    #[must_use]
    pub const fn within(mut self, room: f32) -> Self {
        self.room = Some(room);
        self
    }

    /// Mounts the segmented control bound two-way to `selected` with a spring-sliding thumb pill
    /// and `A11yState::selected` semantics.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        selected: Signal<usize>,
    ) -> NodeBuilder<'a> {
        crate::controls::restores_choice(cx, selected, self.segments.iter().copied());
        let theme = self.theme;
        let labels: Vec<String> = self.segments.iter().map(|s| (*s).to_string()).collect();
        let count = labels.len().max(1);
        let is_rtl = cx.viewport().direction.is_rtl();
        let pad = theme.xs;
        let fit = Fit::of(cx.viewport()).in_card(theme);
        let fit = self.room.map_or(fit, |room| fit.within(room)).within_padding(pad);
        let label = TextStyle::label(theme).weight(700);
        let widest = labels.iter().map(|l| fit.line(l, label) + 2.0 * theme.s).fold(0.0, f32::max);
        let in_one_line = fit.beside(0.0, &vec![widest; count]);
        let slides = in_one_line && is_played();
        // The chosen segment is lit from above, so it is lighter than its track in dark, too, where the surfaces of a theme are not.
        let is_darker = relative_luminance(theme.surface_elevated) < relative_luminance(theme.chip_bg);
        let chosen = if is_darker { Theme::blend_over((theme.ink & 0xFFFF_FF00) | 0x2E, theme.chip_bg) } else { theme.surface_elevated };
        // Half the height of one line, so a group of several is a card with round corners and not a capsule.
        let radius = if in_one_line { theme.radius_pill } else { theme.radius_pill.min(theme.min_hit / 2.0 + pad) };

        cx.zstack(move |cx| {
            // Spring-animated sliding thumb pill (native hosts with motion player). The layout puts it on the choice the control
            // opens with, which needs no width; from there it is moved by its own width for each part.
            if slides {
                let start = selected.get_untracked().min(count - 1);
                let forward = if is_rtl { -1.0 } else { 1.0 };
                cx.hstack(move |cx| {
                    cx.view(|_| {}).flex_grow(start as f32).min_width(Dimension::Px(0.0));
                    cx.view(|_| {})
                        .tag("segmented-thumb")
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0))
                        .min_height(theme.min_hit)
                        .background(chosen)
                        .border(theme.hairline_width, theme.hairline)
                        .corner_radius(theme.radius_pill)
                        .reactive(move |patch| {
                            let parts = selected.get().min(count - 1) as f32 - start as f32;
                            let Some(part) = patch.frame().map(|frame| frame.width).filter(|width| *width > 0.0) else { return };
                            let to = MotionTransform { translate_x: forward * parts * part, ..MotionTransform::IDENTITY };
                            motion::play(patch.id(), MotionKind::Animate { to, spring: Spring::brisk() });
                        });
                    cx.view(|_| {}).flex_grow((count - 1 - start) as f32).min_width(Dimension::Px(0.0));
                })
                .a11y_hidden(true)
                .width(Dimension::Percent(100.0));
            }

            cx.hstack(move |cx| {
                for (i, label) in labels.into_iter().enumerate() {
                    let a11y = label.clone();
                    let segment = cx.button(label);
                    // In several lines a label is as wide as it is, and all share what is left of their line.
                    let segment = if in_one_line { segment.min_width(Dimension::Px(0.0)) } else { segment };
                    segment
                        .a11y_label(a11y)
                        .a11y_role(A11yRole::Tab)
                        .font_size(theme.meta)
                        .font_weight(700)
                        .min_height(theme.min_hit)
                        .padding(Theme::inset_vh(theme.s, theme.s))
                        .flex_grow(1.0)
                        .corner_radius(theme.radius_pill)
                        .transition(Spring::tactile().transition())
                        .haptic(HapticStyle::Light)
                        .reactive(move |patch| {
                            let active = selected.get() == i;
                            patch.set_a11y_state(A11yState::selected(active));
                            let show_bg = active && !slides;
                            patch.set_background(BackgroundStyle {
                                color_rgba: if show_bg {
                                    chosen
                                } else {
                                    theme.transparent
                                },
                                corner_radius: theme.radius_pill,
                                border_width: if show_bg { theme.hairline_width } else { 0.0 },
                                border_rgba: if show_bg {
                                    theme.hairline
                                } else {
                                    theme.transparent
                                },
                            });
                            patch.set_text_color(if active {
                                theme.ink
                            } else {
                                theme.ink_muted
                            });
                        })
                        .on_tap(move || selected.set(i));
                }
            })
            .flex_wrap(!in_one_line)
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0))
            .min_width(Dimension::Px(0.0));
        })
        .padding(Theme::inset(pad))
        .background(theme.chip_bg)
        .border(theme.hairline_width, theme.hairline)
        .corner_radius(radius)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
        .bound_to(selected)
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
        cx.restores(active);
        let theme = self.theme;
        let count = self.slide_count;
        let height = self.height;
        let gap = self.gap;

        // A settled scroll offset waiting to be turned into a slide index, and measured slide pitch.
        let settled = cx.component_state(None::<f32>);
        let measured_pitch = Rc::new(Cell::new(cx.viewport().width.max(320.0)));
        let track_pitch = Rc::clone(&measured_pitch);

        cx.vstack(move |cx| {
            let scroller_id = cx
                .scroll_view(ScrollAxis::Horizontal, slides)
                .tag(PAGED_TAG)
                .height(Dimension::Px(height))
                .gap(gap)
                .width(Dimension::Percent(100.0))
                .min_width(Dimension::Px(0.0))
                .on_event(EventKind::Scroll, move |payload| {
                    if let EventPayload::Scroll { x, .. } = payload {
                        settled.set(Some(x));
                    }
                })
                .reactive(move |patch| {
                    if let Some(content) = patch.content_size().filter(|c| count > 0 && c.width > 0.0) {
                        let pitch = ((content.width + gap) / count as f32).max(1.0);
                        track_pitch.set(pitch);
                    } else if let Some(frame) = patch.frame().filter(|f| f.width > 0.0) {
                        track_pitch.set(frame.width + gap);
                    }
                    let Some(x) = settled.get() else { return };
                    settled.set(None);
                    if count > 0 {
                        let pitch = track_pitch.get().max(1.0);
                        active
                            .set_if_changed(((x / pitch).round().max(0.0) as usize).min(count - 1));
                    }
                })
                .id();

            if count > 1 {
                cx.hstack(move |cx| {
                    for i in 0..count {
                        let dot_pitch = Rc::clone(&measured_pitch);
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
                        .reactive(move |patch| {
                            patch.set_a11y_state(A11yState::selected(active.get() == i));
                        })
                        .width(Dimension::Px(theme.min_hit))
                        .height(Dimension::Px(theme.min_hit))
                        .align_items(Align::Center)
                        .justify_content(Justify::Center)
                        .haptic(HapticStyle::Light)
                        .on_tap(move || {
                            active.set(i);
                            scroll_to_x(scroller_id, i as f32 * dot_pitch.get(), true);
                        });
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
        cx.restores(checked);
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
        // The switch goes below a word that needs the whole line.
        .flex_wrap(true)
        .a11y_label(a11y)
        .a11y_role(A11yRole::Switch)
        // The role alone says what it is; without this a screen reader cannot say whether it is on.
        .reactive(move |patch| patch.set_a11y_state(A11yState::checked(checked.get())))
        .align_items(Align::Center)
        .gap(theme.m)
        .min_height(theme.min_hit)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
        .haptic(HapticStyle::Light)
        .on_tap(move || checked.update(|v| *v = !*v))
        .bound_to(checked)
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
        cx.restores(checked);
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
        .a11y_role(A11yRole::Checkbox)
        // The role alone says what it is; without this a screen reader cannot say whether it is on.
        .reactive(move |patch| patch.set_a11y_state(A11yState::checked(checked.get())))
        .align_items(Align::Center)
        .gap(theme.m)
        .min_height(theme.min_hit)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
        .haptic(HapticStyle::Light)
        .on_tap(move || checked.update(|v| *v = !*v))
        .bound_to(checked)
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
    content: TextContent,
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
            content: TextContent::Password,
            theme,
        }
    }

    /// Asks for a password that is being chosen: the system offers a strong one, and to save it,
    /// where it would have offered a saved one.
    #[must_use]
    pub const fn new_password(mut self) -> Self {
        self.content = TextContent::NewPassword;
        self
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
        let content = self.content;

        cx.vstack(move |cx| {
            caption(cx, &label, theme);
            secure_input_control(cx, label, placeholder, binding, theme, content, None);
        })
        .gap(theme.xs)
        .width(Dimension::Percent(100.0))
        .min_width(Dimension::Px(0.0))
    }
}

/// A secure input with its own show/hide control: the field is named for a screen reader and
/// carries `on_blur`, and the eye button is a 44pt target beside it.
pub(crate) fn secure_input_control<'a>(
    cx: &'a mut UiContext<'_>,
    name: String,
    placeholder: String,
    binding: Signal<String>,
    theme: Theme,
    content: TextContent,
    on_blur: Option<Box<dyn Fn()>>,
) -> NodeBuilder<'a> {
    let revealed = cx.component_state(false);
    cx.hstack(move |cx| {
        let field = cx
            .text_input(binding)
            .a11y_label(name)
            .placeholder(placeholder)
            .placeholder_color(theme.ink_secondary)
            .font_size(theme.body)
            .text_color(theme.ink)
            .font_family("scion:secure")
            .content_type(content)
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
        match on_blur {
            None => field,
            Some(blur) => field.on_focus_changed(move |focused| {
                if !focused {
                    blur();
                }
            }),
        };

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
    .min_width(Dimension::Px(0.0))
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
            let multiline = TextTraits {
                multiline: true,
                ..TextTraits::default()
            };
            cx.text_input(binding)
                .a11y_label(label.unwrap_or_else(|| placeholder.clone()))
                .font_family(multiline.encode().unwrap_or_default())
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
        let err_for_ring = error.clone();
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

            cx.vstack(control)
                .width(Dimension::Percent(100.0))
                .corner_radius(theme.radius_card)
                .reactive(move |patch| {
                    let has_err = err_for_ring().is_some_and(|e| !e.is_empty());
                    patch.set_background(BackgroundStyle {
                        color_rgba: theme.transparent,
                        corner_radius: theme.radius_card,
                        border_width: if has_err { 1.5 } else { 0.0 },
                        border_rgba: if has_err {
                            theme.danger
                        } else {
                            theme.transparent
                        },
                    });
                });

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
        .elevated(theme, Elevation::Card)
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
        let title_a11y = title.clone();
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

            // Title. It opens too, so it is as high as a finger needs.
            cx.hstack(move |cx| {
                cx.text(title).font_size(theme.body).font_weight(700).text_color(theme.ink).flex_shrink(1.0);
            })
            .width(Dimension::Percent(100.0))
            .min_height(theme.min_hit)
            .align_items(Align::Center)
            .a11y_label(title_a11y)
            .a11y_role(A11yRole::Button)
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
        .elevated(theme, Elevation::Card)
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
            cx.text(label)
                .font_size(theme.meta)
                .font_weight(600)
                .text_color(theme.ink_secondary)
                .width(Dimension::Percent(100.0));

            // The icon stands beside the figure. Beside the label it took the end of "Countries" to a second line, with three
            // tiles on an ordinary phone.
            cx.hstack(move |cx| {
                cx.text(value)
                    .font_size(theme.title)
                    .font_weight(700)
                    .font_family("scion:tnum")
                    // A figure is one line: "$2.3k" broken after the "3" is a different number.
                    .max_lines(1)
                    .text_color(theme.ink)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                if let Some(sym) = icon {
                    Icon::system(sym, 18.0, theme.accent).mount(cx);
                }
            })
            .align_items(Align::Center)
            .gap(theme.xs)
            .width(Dimension::Percent(100.0))
            .min_width(Dimension::Px(0.0));

            if let Some((text, color)) = delta {
                cx.text(text)
                    .font_size(theme.meta)
                    .font_weight(600)
                    .text_color(color);
            }
        })
        .gap(theme.xs)
        .padding(Theme::inset(theme.l))
        .elevated(theme, Elevation::Card)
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
                            .flex_grow(1.0);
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
                .flex_wrap(true)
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
