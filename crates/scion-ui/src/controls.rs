//! Extended controls and overlays (`scion_ui::controls`): [`action_sheet`], [`progress_ring`],
//! [`avatar_stack`], [`otp_pin_input`], [`radio_group`], [`select_picker`], and
//! [`date_picker_row`] (with the dependency-free [`CalendarDate`]).
//!
//! Like every first-party component they mount authentic OS primitives (`UIButton`,
//! `UITextField`, `UILabel`, `UIView` layers), read only from a [`Theme`], keep every
//! interactive target at `>= 44pt`, and give VoiceOver a name for every control.

use std::rc::Rc;

use scion_core::{
    A11yRole, Align, Dimension, HapticStyle, Insets, Justify, NodeBuilder,
    ScrollAxis, Signal, Transform, TransitionSpec, UiContext,
};

use crate::components::avatar;
use crate::icon::Icon;
use crate::theme::Theme;
use crate::typography::{TextStyle, Typography};

/// One action in an [`action_sheet`].
#[derive(Clone)]
pub struct SheetAction {
    label: String,
    destructive: bool,
    on_tap: Rc<dyn Fn()>,
}

impl SheetAction {
    /// A default-styled action.
    pub fn new(label: impl Into<String>, on_tap: impl Fn() + 'static) -> Self {
        Self {
            label: label.into(),
            destructive: false,
            on_tap: Rc::new(on_tap),
        }
    }

    /// Styles the action as destructive (danger ink).
    #[must_use]
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
}

impl std::fmt::Debug for SheetAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SheetAction")
            .field("label", &self.label)
            .field("destructive", &self.destructive)
            .finish_non_exhaustive()
    }
}

/// A bottom action sheet: a dimmed scrim, a grouped card of actions, and a separate Cancel
/// button. Shown while `visible` is `true`; any action or the backdrop dismisses it.
pub fn action_sheet<'a>(
    cx: &'a mut UiContext<'_>,
    visible: Signal<bool>,
    title: impl Into<String>,
    actions: Vec<SheetAction>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let title = title.into();
    cx.overlay(visible, true, move |cx| {
        cx.vstack(move |cx| {
            cx.view(|_| {}).flex_grow(1.0);
            cx.vstack(move |cx| {
                cx.text(title)
                    .text_style(TextStyle::label(theme))
                    .padding(Insets::symmetric(theme.m, theme.l));
                for action in actions {
                    cx.view(|_| {})
                        .height(Dimension::Px(theme.hairline_width))
                        .background(theme.hairline)
                        .width(Dimension::Percent(100.0));
                    let run = Rc::clone(&action.on_tap);
                    cx.button(action.label.clone())
                        .a11y_label(action.label)
                        .font_size(theme.body)
                        .font_weight(600)
                        .text_color(if action.destructive {
                            theme.danger
                        } else {
                            theme.ink
                        })
                        .background(theme.transparent)
                        .min_height(52.0)
                        .width(Dimension::Percent(100.0))
                        .haptic(if action.destructive {
                            HapticStyle::Warning
                        } else {
                            HapticStyle::Light
                        })
                        .on_tap(move || {
                            visible.set(false);
                            run();
                        });
                }
            })
            .tag("action-sheet-card")
            .align_items(Align::Center)
            .background(theme.surface_elevated)
            .corner_radius(theme.radius_card.max(12.0))
            .width(Dimension::Percent(100.0));
            cx.button("Cancel")
                .a11y_label("Cancel")
                .font_size(theme.body)
                .font_weight(700)
                .text_color(theme.ink)
                .background(theme.surface_elevated)
                .corner_radius(theme.radius_card.max(12.0))
                .min_height(52.0)
                .width(Dimension::Percent(100.0))
                .haptic(HapticStyle::Light)
                .on_tap(move || visible.set(false));
        })
        .gap(theme.s)
        .padding(Insets {
            top: theme.l,
            bottom: theme.xl,
            left: theme.s,
            right: theme.s,
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0))
        .max_width(560.0)
        .align_self(Align::Center);
    })
    .tag("action-sheet")
    .a11y_label("Dismiss")
    .background(theme.scrim)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0))
}

/// Number of tick segments in a [`progress_ring`].
pub const PROGRESS_RING_TICKS: usize = 36;

/// A circular segmented progress ring (`progress` in `0.0..=1.0`) with a tabular percentage in
/// the center. Built from rotated native layer ticks — no canvas — and re-tinted reactively.
pub fn progress_ring<'a>(
    cx: &'a mut UiContext<'_>,
    progress: Signal<f32>,
    size: f32,
    label: impl Into<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let label = label.into();
    let tick_h = (size * 0.14).max(4.0);
    let tick_w = (size * 0.045).max(2.0);
    cx.zstack(move |cx| {
        for i in 0..PROGRESS_RING_TICKS {
            let angle = std::f32::consts::TAU * i as f32 / PROGRESS_RING_TICKS as f32;
            cx.vstack(move |cx| {
                cx.view(|_| {})
                    .width(Dimension::Px(tick_w))
                    .height(Dimension::Px(tick_h))
                    .corner_radius(tick_w / 2.0)
                    .background(theme.chip_bg)
                    .transition(TransitionSpec::ease(180))
                    .reactive(move |patch| {
                        let filled = (i as f32 + 0.5) / PROGRESS_RING_TICKS as f32
                            <= progress.get().clamp(0.0, 1.0);
                        patch.set_background_color(if filled { theme.accent } else { theme.chip_bg });
                    });
            })
            .align_items(Align::Center)
            .justify_content(Justify::Start)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0))
            .transform(Transform {
                rotation_rad: angle,
                ..Transform::IDENTITY
            });
        }
        cx.vstack(move |cx| {
            cx.reactive_text(move || format!("{}%", (progress.get().clamp(0.0, 1.0) * 100.0).round()))
                .text_style(TextStyle::title(theme).size((size * 0.24).round()).tabular());
            if !label.is_empty() {
                cx.text(label)
                    .text_style(TextStyle::caption(theme).size((size * 0.12).round().max(9.0)));
            }
        })
        .align_items(Align::Center)
        .justify_content(Justify::Center)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    })
    .tag("progress-ring")
    .a11y_role(A11yRole::Image)
    .width(Dimension::Px(size))
    .height(Dimension::Px(size))
    .flex_shrink(0.0)
}

/// Overlapping avatars (initials) with a `+N` overflow bubble after `max_visible`.
pub fn avatar_stack<'a>(
    cx: &'a mut UiContext<'_>,
    initials: &[&str],
    max_visible: usize,
    size: f32,
    theme: Theme,
) -> NodeBuilder<'a> {
    let shown: Vec<String> = initials
        .iter()
        .take(max_visible.max(1))
        .map(|s| (*s).to_string())
        .collect();
    let overflow = initials.len().saturating_sub(shown.len());
    let step = (size * 0.66).round();
    let total = shown.len() + usize::from(overflow > 0);
    let a11y = format!("{} people", initials.len());
    cx.zstack(move |cx| {
        for (i, who) in shown.into_iter().enumerate() {
            cx.hstack(move |cx| {
                avatar(cx, who, size, theme).border(2.0, theme.surface_elevated);
            })
            .padding(Insets {
                top: 0.0,
                bottom: 0.0,
                left: step * i as f32,
                right: 0.0,
            });
        }
        if overflow > 0 {
            let at = step * (total - 1) as f32;
            cx.hstack(move |cx| {
                cx.vstack(move |cx| {
                    cx.text(format!("+{overflow}"))
                        .text_style(TextStyle::label(theme).size((size * 0.36).round()).color(theme.ink).tabular());
                })
                .width(Dimension::Px(size))
                .height(Dimension::Px(size))
                .justify_content(Justify::Center)
                .align_items(Align::Center)
                .background(theme.chip_bg)
                .border(2.0, theme.surface_elevated)
                .corner_radius(size / 2.0);
            })
            .padding(Insets {
                top: 0.0,
                bottom: 0.0,
                left: at,
                right: 0.0,
            });
        }
    })
    .tag("avatar-stack")
    .a11y_label(a11y)
    .a11y_role(A11yRole::Image)
    .height(Dimension::Px(size))
    .flex_shrink(0.0)
}

/// A one-time-code entry: `digits` boxes over a single native text field (so paste, autofill,
/// and the numeric keyboard work natively). The active box rings in the accent color.
pub fn otp_pin_input<'a>(
    cx: &'a mut UiContext<'_>,
    binding: Signal<String>,
    digits: usize,
    theme: Theme,
) -> NodeBuilder<'a> {
    let digits = digits.clamp(1, 8);
    let code = move || -> Vec<char> {
        binding
            .get()
            .chars()
            .filter(char::is_ascii_digit)
            .take(digits)
            .collect()
    };
    cx.zstack(move |cx| {
        cx.hstack(move |cx| {
            for i in 0..digits {
                cx.vstack(move |cx| {
                    cx.reactive_text(move || code().get(i).map(char::to_string).unwrap_or_default())
                        .text_style(TextStyle::title(theme).tabular());
                })
                .justify_content(Justify::Center)
                .align_items(Align::Center)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0))
                .height(Dimension::Px(52.0))
                .corner_radius(theme.radius_card.min(12.0))
                .background(theme.surface_elevated)
                .border(1.0, theme.hairline)
                .reactive(move |patch| {
                    let len = code().len();
                    let active = i == len.min(digits - 1) && len < digits;
                    patch.set_background(scion_core::BackgroundStyle {
                        color_rgba: theme.surface_elevated,
                        corner_radius: theme.radius_card.min(12.0),
                        border_width: if active { 2.0 } else { 1.0 },
                        border_rgba: if active { theme.accent } else { theme.hairline },
                    });
                });
            }
        })
        .gap(theme.s)
        .width(Dimension::Percent(100.0));
        cx.text_input(binding)
            .tag("otp-field")
            .a11y_label(format!("One-time code, {digits} digits"))
            .text_color(theme.transparent)
            .background(theme.transparent)
            .font_size(theme.body)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Px(52.0));
    })
    .tag("otp-pin-input")
    .width(Dimension::Percent(100.0))
    .max_width(56.0 * digits as f32 + theme.s * (digits as f32 - 1.0))
}

/// A vertical radio group bound to `selected` (index into `options`).
pub fn radio_group<'a>(
    cx: &'a mut UiContext<'_>,
    options: &[&str],
    selected: Signal<usize>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let options: Vec<String> = options.iter().map(|s| (*s).to_string()).collect();
    cx.vstack(move |cx| {
        for (i, label) in options.into_iter().enumerate() {
            let a11y = label.clone();
            cx.hstack(move |cx| {
                cx.vstack(move |cx| {
                    cx.view(|_| {})
                        .width(Dimension::Px(10.0))
                        .height(Dimension::Px(10.0))
                        .corner_radius(5.0)
                        .background(theme.accent)
                        .transition(TransitionSpec::spring(260, 0.8, 0.3))
                        .reactive(move |patch| {
                            patch.set_opacity(if selected.get() == i { 1.0 } else { 0.0 });
                        });
                })
                .width(Dimension::Px(22.0))
                .height(Dimension::Px(22.0))
                .justify_content(Justify::Center)
                .align_items(Align::Center)
                .corner_radius(11.0)
                .flex_shrink(0.0)
                .border(2.0, theme.ink_secondary)
                .reactive(move |patch| {
                    patch.set_background(scion_core::BackgroundStyle {
                        color_rgba: theme.transparent,
                        corner_radius: 11.0,
                        border_width: 2.0,
                        border_rgba: if selected.get() == i {
                            theme.accent
                        } else {
                            theme.ink_secondary
                        },
                    });
                });
                cx.text(label)
                    .text_style(TextStyle::body(theme))
                    .flex_grow(1.0);
            })
            .a11y_label(a11y)
            .a11y_role(A11yRole::Button)
            .align_items(Align::Center)
            .gap(theme.m)
            .min_height(theme.min_hit)
            .width(Dimension::Percent(100.0))
            .haptic(HapticStyle::Selection)
            .on_tap(move || selected.set(i));
        }
    })
    .tag("radio-group")
    .width(Dimension::Percent(100.0))
}

/// A disclosure select: a row showing `label` and the current option; tapping expands an
/// inline option list (checkmark on the selected one) that collapses on choice.
pub fn select_picker<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    options: &[&str],
    selected: Signal<usize>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let label = label.into();
    let options: Vec<String> = options.iter().map(|s| (*s).to_string()).collect();
    let expanded = cx.create_signal(false);
    let shown = options.clone();
    let a11y = label.clone();
    cx.vstack(move |cx| {
        cx.hstack(move |cx| {
            cx.text(label)
                .text_style(TextStyle::body(theme).weight(600))
                .flex_grow(1.0);
            cx.reactive_text(move || shown.get(selected.get()).cloned().unwrap_or_default())
                .text_style(TextStyle::body(theme).color(theme.ink_secondary));
            Icon::system("chevron.up.chevron.down", 14.0, theme.ink_secondary).mount(cx);
        })
        .a11y_label(a11y)
        .a11y_role(A11yRole::Button)
        .align_items(Align::Center)
        .gap(theme.s)
        .min_height(theme.min_hit)
        .padding(Insets::symmetric(theme.xs, theme.l))
        .width(Dimension::Percent(100.0))
        .haptic(HapticStyle::Light)
        .on_tap(move || expanded.update(|e| *e = !*e));
        cx.vstack(move |cx| {
            for (i, option) in options.into_iter().enumerate() {
                let a11y = option.clone();
                cx.view(|_| {})
                    .height(Dimension::Px(theme.hairline_width))
                    .background(theme.hairline)
                    .width(Dimension::Percent(100.0));
                cx.hstack(move |cx| {
                    cx.text(option)
                        .text_style(TextStyle::body(theme))
                        .flex_grow(1.0);
                    Icon::system("checkmark", 14.0, theme.accent)
                        .weight(700)
                        .mount(cx)
                        .reactive(move |patch| patch.set_hidden(selected.get() != i));
                })
                .a11y_label(a11y)
                .a11y_role(A11yRole::Button)
                .align_items(Align::Center)
                .min_height(theme.min_hit)
                .padding(Insets::symmetric(theme.xs, theme.l))
                .width(Dimension::Percent(100.0))
                .haptic(HapticStyle::Selection)
                .on_tap(move || {
                    selected.set(i);
                    expanded.set(false);
                });
            }
        })
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(!expanded.get()));
    })
    .tag("select-picker")
    .background(theme.surface_elevated)
    .border(theme.hairline_width, theme.hairline)
    .corner_radius(theme.radius_card)
    .width(Dimension::Percent(100.0))
}

/// A proleptic-Gregorian calendar date (no time zone, no dependencies).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalendarDate {
    /// Year (e.g. `2026`).
    pub year: i32,
    /// Month `1..=12`.
    pub month: u8,
    /// Day `1..=31`.
    pub day: u8,
}

impl CalendarDate {
    /// Builds a date, clamping month and day into range.
    #[must_use]
    pub fn new(year: i32, month: u8, day: u8) -> Self {
        let month = month.clamp(1, 12);
        let day = day.clamp(1, days_in_month(year, month));
        Self { year, month, day }
    }

    /// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
    #[must_use]
    pub fn to_days(self) -> i64 {
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(self.month);
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// Inverse of [`Self::to_days`].
    #[must_use]
    pub fn from_days(days: i64) -> Self {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        Self { year, month, day }
    }

    /// The date `n` days later (negative = earlier).
    #[must_use]
    pub fn add_days(self, n: i64) -> Self {
        Self::from_days(self.to_days() + n)
    }

    /// Weekday, `0 = Monday ..= 6 = Sunday`.
    #[must_use]
    pub fn weekday(self) -> u8 {
        // 1970-01-01 was a Thursday (index 3).
        ((self.to_days() + 3).rem_euclid(7)) as u8
    }

    /// Short weekday name (`"Mon"`).
    #[must_use]
    pub fn weekday_short(self) -> &'static str {
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][usize::from(self.weekday())]
    }

    /// Short month name (`"Dec"`).
    #[must_use]
    pub fn month_short(self) -> &'static str {
        [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ][usize::from(self.month - 1)]
    }

    /// Medium display string (`"Wed, Dec 9, 2026"`).
    #[must_use]
    pub fn display(self) -> String {
        format!(
            "{}, {} {}, {}",
            self.weekday_short(),
            self.month_short(),
            self.day,
            self.year
        )
    }
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap { 29 } else { 28 }
        }
    }
}

/// A compact 44pt day chip (weekday over day number) used by date and booking pickers.
pub(crate) fn day_chip<'a>(
    cx: &'a mut UiContext<'_>,
    date: CalendarDate,
    is_selected: impl Fn() -> bool + Clone + 'static,
    theme: Theme,
) -> NodeBuilder<'a> {
    let sel_bg = is_selected.clone();
    let sel_a = is_selected.clone();
    let sel_b = is_selected;
    cx.vstack(move |cx| {
        cx.text(date.weekday_short())
            .text_style(TextStyle::caption(theme))
            .reactive(move |patch| {
                patch.set_text_color(if sel_a() { theme.accent_ink } else { theme.ink_secondary });
            });
        cx.text(date.day.to_string())
            .text_style(TextStyle::title(theme).tabular())
            .reactive(move |patch| {
                patch.set_text_color(if sel_b() { theme.accent_ink } else { theme.ink });
            });
    })
    .a11y_label(date.display())
    .a11y_role(A11yRole::Button)
    .align_items(Align::Center)
    .justify_content(Justify::Center)
    .gap(2.0)
    .width(Dimension::Px(52.0))
    .min_height(60.0)
    .flex_shrink(0.0)
    .corner_radius(theme.radius_card.min(14.0))
    .border(theme.hairline_width, theme.hairline)
    .transition(TransitionSpec::spring(260, 0.85, 0.3))
    .reactive(move |patch| {
        patch.set_background_color(if sel_bg() { theme.accent } else { theme.surface_elevated });
    })
    .haptic(HapticStyle::Selection)
}

/// A date row (label + formatted value + chevron) that expands an inline two-week strip of
/// day chips starting at `from`.
pub fn date_picker_row<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    value: Signal<CalendarDate>,
    from: CalendarDate,
    theme: Theme,
) -> NodeBuilder<'a> {
    let label = label.into();
    let expanded = cx.create_signal(false);
    let a11y = label.clone();
    cx.vstack(move |cx| {
        cx.hstack(move |cx| {
            Icon::system("calendar", 18.0, theme.ink_secondary).mount(cx);
            cx.text(label)
                .text_style(TextStyle::body(theme).weight(600))
                .flex_grow(1.0);
            cx.reactive_text(move || value.get().display())
                .text_style(TextStyle::label(theme).tabular());
            Icon::system("chevron.down", 12.0, theme.ink_secondary).mount(cx);
        })
        .a11y_label(a11y)
        .a11y_role(A11yRole::Button)
        .align_items(Align::Center)
        .gap(theme.s)
        .min_height(theme.min_hit)
        .padding(Insets::symmetric(theme.xs, theme.l))
        .width(Dimension::Percent(100.0))
        .haptic(HapticStyle::Light)
        .on_tap(move || expanded.update(|e| *e = !*e));
        cx.scroll_view(ScrollAxis::Horizontal, move |cx| {
            for n in 0..14 {
                let date = from.add_days(n);
                day_chip(cx, date, move || value.get() == date, theme).on_tap(move || {
                    value.set(date);
                    expanded.set(false);
                });
            }
        })
        .gap(theme.s)
        .padding(Insets {
            top: 0.0,
            bottom: theme.m,
            left: theme.l,
            right: theme.l,
        })
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(!expanded.get()));
    })
    .tag("date-picker-row")
    .background(theme.surface_elevated)
    .border(theme.hairline_width, theme.hairline)
    .corner_radius(theme.radius_card)
    .width(Dimension::Percent(100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_round_trips_and_weekdays() {
        let d = CalendarDate::new(2026, 12, 9);
        assert_eq!(CalendarDate::from_days(d.to_days()), d);
        assert_eq!(d.weekday_short(), "Wed");
        assert_eq!(CalendarDate::new(1970, 1, 1).to_days(), 0);
        assert_eq!(d.add_days(23), CalendarDate::new(2027, 1, 1));
        assert_eq!(CalendarDate::new(2024, 2, 30).day, 29);
        assert_eq!(CalendarDate::new(2024, 2, 28).add_days(1), CalendarDate::new(2024, 2, 29));
        assert_eq!(d.display(), "Wed, Dec 9, 2026");
    }
}
