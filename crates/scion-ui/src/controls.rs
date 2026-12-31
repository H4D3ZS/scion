//! Extended controls and overlays (`scion_ui::controls`): [`action_sheet`], [`progress_ring`],
//! [`avatar_stack`], [`otp_pin_input`], [`radio_group`], [`select_picker`], and
//! [`date_picker_row`] (with the dependency-free [`CalendarDate`]).
//!
//! Like every first-party component they mount authentic OS primitives (`UIButton`,
//! `UITextField`, `UILabel`, `UIView` layers), read only from a [`Theme`], keep every
//! interactive target at `>= 44pt`, and give VoiceOver a name for every control.

use std::rc::Rc;

use scion_core::{
    A11yRole, A11yState, Align, Dimension, HapticStyle, Insets, Justify, NodeBuilder, ScrollAxis,
    Signal, TextContent, UiContext,
};

use crate::components::avatar;
use crate::fit::{Fit, fixed_place};
use crate::icon::{Icon, chevron_back, chevron_forward};
use crate::motion::{self, MotionKind, animated_counter};
use crate::theme::Theme;
use crate::motion::Spring;
use crate::typography::{TextStyle, Typography};

/// One action in an [`action_sheet`].
#[derive(Clone)]
pub struct SheetAction {
    pub(crate) label: String,
    pub(crate) destructive: bool,
    pub(crate) on_tap: Rc<dyn Fn()>,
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
    action_sheet_with_cancel(cx, visible, title.into(), actions, "Cancel".to_string(), theme)
}

/// [`action_sheet`] with its Cancel button in the app's language.
pub(crate) fn action_sheet_with_cancel<'a>(
    cx: &'a mut UiContext<'_>,
    visible: Signal<bool>,
    title: String,
    actions: Vec<SheetAction>,
    cancel_label: String,
    theme: Theme,
) -> NodeBuilder<'a> {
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
            cx.button(cancel_label.clone())
                .a11y_label(cancel_label)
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

/// Gap between a [`progress_ring`]'s stroke and its inner text column.
pub const RING_LABEL_GAP: f32 = 8.0;

/// How far inside a [`progress_ring`] of `size` its text sits: past the arc on every side, but
/// never so far into a small ring that the reading in the middle has nowhere to go.
///
/// Exported because a test that re-derives this rule drifts away from the ring the moment the
/// rule changes, and then reports a defect that is its own.
#[must_use]
pub fn ring_label_inset(size: f32) -> f32 {
    let stroke = (size * 0.1).clamp(4.0, 12.0);
    (stroke + RING_LABEL_GAP).min(size * 0.14)
}

/// Diameter of the dot a marked day carries in [`calendar_picker_marked`].
const DAY_MARK_SIZE: f32 = 5.0;

/// A circular progress ring (`progress` in `0.0..=1.0`): a native vector arc (track + sweep
/// from 12 o'clock) that animates smoothly to every new value, with a rolling tabular
/// percentage and an optional caption in the center.
pub fn progress_ring<'a>(
    cx: &'a mut UiContext<'_>,
    progress: Signal<f32>,
    size: f32,
    label: impl Into<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let label = label.into();
    let stroke = (size * 0.1).clamp(4.0, 12.0);
    let inside = size - 2.0 * ring_label_inset(size);
    // Apple draws "100%" 3.07 times as wide as its type is large, and it has to fit at the usual type size too.
    let figure = (size * 0.24).round().min((inside / 3.07).floor());
    let a11y = if label.is_empty() { "Progress".to_string() } else { label.clone() };
    cx.zstack(move |cx| {
        cx.vstack(move |cx| {
            animated_counter(
                cx,
                move || f64::from((progress.get().clamp(0.0, 1.0) * 100.0).round()),
                |v| format!("{v:.0}%"),
                // The ring does not grow with the type, so its figure stops where "100%" fills it.
                fixed_place(TextStyle::title(theme).size(figure).tabular(), "100%", inside),
            )
            // "100%" is four characters wide and belongs on one line of its own ring.
            .max_lines(1);
            if !label.is_empty() {
                // Scaled to the ring and capped for Dynamic Type; may shrink / wrap, never
                // reaching the stroke.
                cx.text(label)
                    .text_style(TextStyle::caption(theme).size((size * 0.1).round().clamp(9.0, 13.0)).max_scale(1.2))
                    .tag("progress-ring-label")
                    .flex_shrink(1.0)
                    .min_width(Dimension::Px(0.0))
                    .max_width(Dimension::Percent(100.0));
            }
        })
        .tag("progress-ring-inner")
        .align_items(Align::Center)
        .justify_content(Justify::Center)
        .padding(Theme::inset(ring_label_inset(size)))
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    })
    .tag("progress-ring")
    .a11y_label(a11y)
    .a11y_role(A11yRole::Image)
    .width(Dimension::Px(size))
    .height(Dimension::Px(size))
    .flex_shrink(0.0)
    .reactive(move |patch| {
        motion::play(
            patch.id(),
            MotionKind::Arc {
                progress: progress.get().clamp(0.0, 1.0),
                track: theme.chip_bg,
                color: theme.accent,
                width: stroke,
            },
        );
    })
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
    // The bubble is as large as the avatars, so its figure stops where it fills it.
    let overflow_style = TextStyle::label(theme).size((size * 0.36).round()).color(theme.ink).tabular();
    let overflow_style = fixed_place(overflow_style, &format!("+{overflow}"), size * 0.84);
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
                        .text_style(overflow_style)
                        .max_lines(1);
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
        // The field over the boxes says what is in them. A reader that also read the boxes would read a
        // passcode out digit by digit, and an empty one as nothing at all.
        .a11y_hidden(true)
        .gap(theme.s)
        .width(Dimension::Percent(100.0));
        cx.text_input(binding)
            .content_type(TextContent::OneTimeCode)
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

/// Has a choice come back as what was chosen and not as its number: the list may have another option in front by then,
/// and an app that pays would pay from another account. It comes back when an option says the same, wherever it stands
/// now, and when no other one does.
pub(crate) fn restores_choice(cx: &UiContext<'_>, selected: Signal<usize>, options: impl IntoIterator<Item = impl Into<String>>) {
    let options: Rc<[String]> = options.into_iter().map(Into::into).collect();
    let now = Rc::clone(&options);
    cx.restores_as(
        selected,
        move |index| options.get(*index).cloned().unwrap_or_else(|| format!("no option {index}")),
        move |chosen| {
            let mut same = (0..now.len()).filter(|index| now[*index] == chosen);
            same.next().filter(|_| same.next().is_none())
        },
    );
}

/// A vertical radio group bound to `selected` (index into `options`).
pub fn radio_group<'a>(
    cx: &'a mut UiContext<'_>,
    options: &[&str],
    selected: Signal<usize>,
    theme: Theme,
) -> NodeBuilder<'a> {
    restores_choice(cx, selected, options.iter().copied());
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
                        .transition(Spring::tactile().transition())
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
            .a11y_role(A11yRole::Radio)
            .reactive(move |patch| {
                patch.set_a11y_state(A11yState::selected(selected.get() == i));
            })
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
    .bound_to(selected)
}

/// A disclosure select: a row showing `label` and the current option; tapping expands an
/// inline option list (checkmark on the selected one) that collapses on choice.
#[track_caller]
pub fn select_picker<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    options: &[&str],
    selected: Signal<usize>,
    theme: Theme,
) -> NodeBuilder<'a> {
    restores_choice(cx, selected, options.iter().copied());
    let label = label.into();
    let options: Vec<String> = options.iter().map(|s| (*s).to_string()).collect();
    let expanded = cx.component_state(false);
    cx.restores_if_it_fits(expanded);
    let shown = options.clone();
    let a11y = label.clone();
    cx.vstack(move |cx| {
        cx.hstack(move |cx| {
            // What is chosen goes below the label where the two do not fit in one line.
            cx.hstack(move |cx| {
                cx.text(label)
                    .text_style(TextStyle::body(theme).weight(600))
                    .flex_grow(1.0);
                cx.reactive_text(move || shown.get(selected.get()).cloned().unwrap_or_default())
                    .text_style(TextStyle::body(theme).color(theme.ink_secondary));
            })
            .flex_wrap(true)
            .align_items(Align::Center)
            .gap(theme.xs)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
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
                .reactive(move |patch| {
                    patch.set_a11y_state(A11yState::selected(selected.get() == i));
                })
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
    .bound_to(selected)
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

    /// Full month name (`"December"`).
    #[must_use]
    pub fn month_name(self) -> &'static str {
        [
            "January", "February", "March", "April", "May", "June", "July", "August",
            "September", "October", "November", "December",
        ][usize::from(self.month - 1)]
    }

    /// Number of days in this date's month (`28..=31`).
    #[must_use]
    pub fn month_len(self) -> u8 {
        days_in_month(self.year, self.month)
    }

    /// First day of the next or previous month (`delta = +1` or `-1`).
    #[must_use]
    pub fn add_months(self, delta: i32) -> Self {
        let total = self.year * 12 + i32::from(self.month - 1) + delta;
        let year = total.div_euclid(12);
        let month = (total.rem_euclid(12) + 1) as u8;
        Self::new(year, month, 1)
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
    // The strip scrolls, so a day may be as wide as the type makes it.
    let fit = Fit::of(cx.viewport());
    let widest = fit.line("30", TextStyle::title(theme)).max(fit.line("Wed", TextStyle::caption(theme)));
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
    .width(Dimension::Px((widest + theme.m).max(52.0)))
    .min_height(60.0)
    .flex_shrink(0.0)
    .corner_radius(theme.radius_card.min(14.0))
    .border(theme.hairline_width, theme.hairline)
    .transition(Spring::tactile().transition())
    .reactive(move |patch| {
        patch.set_background_color(if sel_bg() { theme.accent } else { theme.surface_elevated });
    })
    .haptic(HapticStyle::Selection)
}

/// A date row (label + formatted value + chevron) that expands an inline two-week strip of
/// day chips starting at `from`.
#[track_caller]
pub fn date_picker_row<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    value: Signal<CalendarDate>,
    from: CalendarDate,
    theme: Theme,
) -> NodeBuilder<'a> {
    cx.restores(value);
    let label = label.into();
    let expanded = cx.component_state(false);
    cx.restores_if_it_fits(expanded);
    let a11y = label.clone();
    cx.vstack(move |cx| {
        cx.hstack(move |cx| {
            Icon::system("calendar", 18.0, theme.ink_secondary).mount(cx);
            cx.hstack(move |cx| {
                cx.text(label)
                    .text_style(TextStyle::body(theme).weight(600))
                    .flex_grow(1.0);
                cx.reactive_text(move || value.get().display())
                    .text_style(TextStyle::label(theme).tabular());
            })
            .flex_wrap(true)
            .align_items(Align::Center)
            .gap(theme.xs)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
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
    .bound_to(value)
}

impl scion_core::Restore for CalendarDate {
    fn save(&self) -> String {
        self.to_days().to_string()
    }
    fn restore(saved: &str) -> Option<Self> {
        saved.parse().ok().map(Self::from_days)
    }
}

impl scion_core::Restore for TimeOfDay {
    fn save(&self) -> String {
        (self.hour, self.minute).save()
    }
    fn restore(saved: &str) -> Option<Self> {
        <(u8, u8)>::restore(saved).map(|(hour, minute)| Self::new(hour, minute))
    }
}

/// Wall-clock time of day in 24-hour form (`hour: 0..=23`, `minute: 0..=59`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeOfDay {
    /// Hour `0..=23`.
    pub hour: u8,
    /// Minute `0..=59`.
    pub minute: u8,
}

impl TimeOfDay {
    /// Creates a normalized [`TimeOfDay`], clamping `hour` to `0..=23` and `minute` to `0..=59`.
    #[must_use]
    pub fn new(hour: u8, minute: u8) -> Self {
        Self {
            hour: hour % 24,
            minute: minute % 60,
        }
    }

    /// Adds `delta_minutes` (positive or negative), wrapping around midnight.
    #[must_use]
    pub fn add_minutes(self, delta_minutes: i32) -> Self {
        let total = (i32::from(self.hour) * 60 + i32::from(self.minute) + delta_minutes)
            .rem_euclid(24 * 60);
        Self {
            hour: (total / 60) as u8,
            minute: (total % 60) as u8,
        }
    }

    /// Returns whether this time is in the afternoon/evening (`12:00..=23:59`).
    #[must_use]
    pub const fn is_pm(self) -> bool {
        self.hour >= 12
    }

    /// 12-hour clock display (`"9:30 AM"`, `"12:00 PM"`).
    #[must_use]
    pub fn display_12h(self) -> String {
        let h12 = match self.hour % 12 {
            0 => 12,
            h => h,
        };
        let suffix = if self.is_pm() { "PM" } else { "AM" };
        format!("{h12}:{:02} {suffix}", self.minute)
    }

    /// 24-hour clock display (`"09:30"`).
    #[must_use]
    pub fn display_24h(self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }
}

/// Interactive time picker: header row with tabular 12-hour display, accessible hour/minute
/// steppers (`>= 44pt`), AM/PM toggle, and quarter-hour quick picks (`:00`, `:15`, `:30`, `:45`).
pub fn time_picker<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    value: Signal<TimeOfDay>,
    theme: Theme,
) -> NodeBuilder<'a> {
    cx.restores(value);
    let label = label.into();
    // The button has the size of a finger, and the sign on it stops growing where it fills that.
    let sign = TextStyle::title(theme).size(theme.title).weight(700).color(theme.ink).max_scale(1.25);
    cx.vstack(move |cx| {
        cx.hstack(move |cx| {
            Icon::system("clock", 18.0, theme.ink_secondary)
                .mount(cx)
                .a11y_hidden(true);
            cx.text(label)
                .text_style(TextStyle::body(theme).weight(600))
                .flex_grow(1.0);
            cx.reactive_text(move || value.get().display_12h())
                .text_style(TextStyle::title(theme).tabular().color(theme.accent));
        })
        .flex_wrap(true)
        .align_items(Align::Center)
        .gap(theme.s)
        .width(Dimension::Percent(100.0));

        // Hour & minute stepper + AM/PM row.
        cx.hstack(move |cx| {
            // Hour stepper.
            cx.hstack(move |cx| {
                cx.button("-")
                    .a11y_label("Decrease hour")
                    .text_style(sign)
                    .background(theme.chip_bg)
                    .corner_radius(theme.radius_pill)
                    .width(Dimension::Px(theme.min_hit))
                    .height(Dimension::Px(theme.min_hit))
                    .haptic(HapticStyle::Selection)
                    .on_tap(move || value.update(|t| *t = t.add_minutes(-60)));
                cx.reactive_text(move || {
                    let h = value.get().hour % 12;
                    format!("{:02}", if h == 0 { 12 } else { h })
                })
                .text_style(TextStyle::title(theme).tabular())
                .padding(Insets::symmetric(0.0, theme.xs))
                .max_lines(1)
                .flex_shrink(0.0);
                cx.button("+")
                    .a11y_label("Increase hour")
                    .text_style(sign)
                    .background(theme.chip_bg)
                    .corner_radius(theme.radius_pill)
                    .width(Dimension::Px(theme.min_hit))
                    .height(Dimension::Px(theme.min_hit))
                    .haptic(HapticStyle::Selection)
                    .on_tap(move || value.update(|t| *t = t.add_minutes(60)));
            })
            .align_items(Align::Center)
            .gap(theme.xs);

            cx.text(":").text_style(TextStyle::title(theme).tabular());

            // Minute stepper (5-minute increments).
            cx.hstack(move |cx| {
                cx.button("-")
                    .a11y_label("Decrease minute")
                    .text_style(sign)
                    .background(theme.chip_bg)
                    .corner_radius(theme.radius_pill)
                    .width(Dimension::Px(theme.min_hit))
                    .height(Dimension::Px(theme.min_hit))
                    .haptic(HapticStyle::Selection)
                    .on_tap(move || value.update(|t| *t = t.add_minutes(-5)));
                cx.reactive_text(move || format!("{:02}", value.get().minute))
                    .text_style(TextStyle::title(theme).tabular())
                    .padding(Insets::symmetric(0.0, theme.xs))
                    .max_lines(1)
                    .flex_shrink(0.0);
                cx.button("+")
                    .a11y_label("Increase minute")
                    .text_style(sign)
                    .background(theme.chip_bg)
                    .corner_radius(theme.radius_pill)
                    .width(Dimension::Px(theme.min_hit))
                    .height(Dimension::Px(theme.min_hit))
                    .haptic(HapticStyle::Selection)
                    .on_tap(move || value.update(|t| *t = t.add_minutes(5)));
            })
            .align_items(Align::Center)
            .gap(theme.xs);

            cx.view(|_| {}).flex_grow(1.0);

            // AM / PM toggle.
            cx.button("AM")
                .a11y_label("Toggle AM or PM")
                .font_size(theme.meta)
                .font_weight(700)
                .min_height(theme.min_hit)
                .min_width(Dimension::Px(56.0))
                .corner_radius(theme.radius_pill)
                .background(theme.accent)
                .text_color(theme.accent_ink)
                .haptic(HapticStyle::Selection)
                .reactive(move |patch| {
                    patch.set_text(if value.get().is_pm() { "PM" } else { "AM" });
                })
                .on_tap(move || value.update(|t| *t = t.add_minutes(12 * 60)));
        })
        .flex_wrap(true)
        .align_items(Align::Center)
        .gap(theme.xs)
        .width(Dimension::Percent(100.0));

        // Quarter-hour quick picks.
        cx.hstack(move |cx| {
            for min in [0u8, 15, 30, 45] {
                cx.button(format!(":{min:02}"))
                    .a11y_label(format!("{min:02} minutes"))
                    .font_size(theme.meta)
                    .font_weight(700)
                    .min_height(theme.min_hit)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .corner_radius(theme.radius_pill)
                    .haptic(HapticStyle::Selection)
                    .reactive(move |patch| {
                        let on = value.get().minute == min;
                        patch.set_a11y_state(A11yState::selected(on));
                        patch.set_background_color(if on { theme.accent } else { theme.chip_bg });
                        patch.set_text_color(if on { theme.accent_ink } else { theme.chip_ink });
                    })
                    .on_tap(move || {
                        value.update(|t| {
                            t.minute = min;
                        });
                    });
            }
        })
        .flex_wrap(true)
        .gap(theme.xs)
        .width(Dimension::Percent(100.0));
    })
    .tag("time-picker")
    .gap(theme.m)
    .padding(Insets::all(theme.l))
    .background(theme.surface_elevated)
    .border(theme.hairline_width, theme.hairline)
    .corner_radius(theme.radius_card)
    .width(Dimension::Percent(100.0))
    .bound_to(value)
}

/// Full 7-column month grid calendar picker with previous/next month navigation, weekday headers
/// (`Mo`..`Su`), today highlight, and accessible selected state (`A11yState::selected`).
#[track_caller]
pub fn calendar_picker<'a>(
    cx: &'a mut UiContext<'_>,
    selected: Signal<CalendarDate>,
    today: CalendarDate,
    theme: Theme,
) -> NodeBuilder<'a> {
    calendar_picker_marked(cx, selected, today, |_| false, theme)
}

/// What `scion verify` reports beside a day that is narrower than 44 points, and does not fail on. Seven of them are 308
/// points, and a phone of 320 has not that many left between the edges of a page and of a card. Apple's own calendar
/// has days of 40 there, and WCAG 2.2 AA asks for 24. A day is 44 points tall on every phone.
const NARROW_DAY: &str = "justify:seven days of 44 pt do not fit beside each other on a phone this narrow";

/// A month grid that also marks days, with a dot under the number: the days a bill falls on, the
/// days something is booked. `marked` is asked for every day drawn, including as the month moves.
#[track_caller]
pub fn calendar_picker_marked<'a>(
    cx: &'a mut UiContext<'_>,
    selected: Signal<CalendarDate>,
    today: CalendarDate,
    marked: impl Fn(CalendarDate) -> bool + 'static,
    theme: Theme,
) -> NodeBuilder<'a> {
    cx.restores(selected);
    let marked: Rc<dyn Fn(CalendarDate) -> bool> = Rc::new(marked);
    // The month somebody turned to. Until then it is the one that is chosen, so it starts from the same thing in every
    // process.
    let turned_to = cx.use_state(None::<CalendarDate>);
    cx.restores_if_it_fits(turned_to);
    let month = move || {
        turned_to.get().unwrap_or_else(|| {
            let chosen = selected.get();
            CalendarDate::new(chosen.year, chosen.month, 1)
        })
    };
    // What the picker's own padding leaves of the page or the pane it is in.
    let days = Fit::of(cx.viewport()).within_padding(theme.s).room();
    let is_narrow = days < 7.0 * theme.min_hit;

    cx.vstack(move |cx| {
        // The month, and the buttons to the one before and after it. The buttons go below a long name at large type.
        cx.hstack(move |cx| {
            cx.reactive_text(move || {
                let m = month();
                format!("{} {}", m.month_name(), m.year)
            })
            .a11y_role(A11yRole::Header)
            .text_style(TextStyle::title(theme))
            .padding(Insets::symmetric(0.0, theme.s))
            .flex_grow(1.0);

            cx.hstack(move |cx| {
                let vp = cx.viewport();
                for (symbol, name, months) in [(chevron_back(vp), "Previous month", -1), (chevron_forward(vp), "Next month", 1)] {
                    cx.vstack(move |cx| {
                        Icon::system(symbol, 16.0, theme.ink).mount(cx).a11y_hidden(true);
                    })
                    .a11y_label(name)
                    .a11y_role(A11yRole::Button)
                    .width(Dimension::Px(theme.min_hit))
                    .height(Dimension::Px(theme.min_hit))
                    .flex_shrink(0.0)
                    .align_items(Align::Center)
                    .justify_content(Justify::Center)
                    .haptic(HapticStyle::Light)
                    .on_tap(move || turned_to.set(Some(month().add_months(months))));
                }
            });
        })
        .flex_wrap(true)
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0));

        // Seven columns share the width, so what stands in them grows only until it fills one.
        let column = days / 7.0 - 2.0;
        // Weekday column headers (Monday first).
        cx.hstack(move |cx| {
            for wd in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"] {
                cx.vstack(move |cx| {
                    cx.text(wd)
                        .text_style(fixed_place(TextStyle::caption(theme).weight(700).color(theme.ink_secondary), "We", column));
                })
                .align_items(Align::Center)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
            }
        })
        .flex_wrap(false)
        .width(Dimension::Percent(100.0));

        // 6 fixed week rows (42 cells), reactively updated when the month changes.
        for week in 0..6usize {
            let week_marked = Rc::clone(&marked);
            cx.hstack(move |cx| {
                for dow in 0..7usize {
                    let slot = (week * 7 + dow) as i32;
                    let cell_date = move || -> Option<CalendarDate> {
                        let first = month();
                        let offset = i32::from(first.weekday());
                        let day_idx = slot - offset + 1;
                        if day_idx >= 1 && day_idx <= i32::from(first.month_len()) {
                            Some(CalendarDate::new(first.year, first.month, day_idx as u8))
                        } else {
                            None
                        }
                    };
                    let dot_marked = Rc::clone(&week_marked);
                    let label_marked = Rc::clone(&week_marked);
                    let day = cx.vstack(move |cx| {
                        cx.reactive_text(move || {
                            cell_date().map_or_else(String::new, |d| d.day.to_string())
                        })
                        .text_style(fixed_place(TextStyle::label(theme).tabular(), "30", column * 0.7))
                        .reactive(move |patch| {
                            let d = cell_date();
                            let is_sel = d.is_some_and(|dt| selected.get() == dt);
                            let is_today = d.is_some_and(|dt| dt == today);
                            patch.set_text_color(if is_sel {
                                theme.accent_ink
                            } else if is_today {
                                theme.accent
                            } else {
                                theme.ink
                            });
                        });
                        // The mark, under the number: a dot, never the only thing that says it --
                        // the day's own label says it too, for a reader that cannot see the dot.
                        cx.view(|_| {})
                            .width(Dimension::Px(DAY_MARK_SIZE))
                            .height(Dimension::Px(DAY_MARK_SIZE))
                            .corner_radius(DAY_MARK_SIZE / 2.0)
                            .reactive(move |patch| {
                                let d = cell_date();
                                let on = d.is_some_and(|dt| dot_marked(dt));
                                patch.set_hidden(!on);
                                let is_sel = d.is_some_and(|dt| selected.get() == dt);
                                patch.set_background_color(if is_sel {
                                    theme.accent_ink
                                } else {
                                    theme.accent
                                });
                            });
                    })
                    .a11y_role(A11yRole::Button)
                    .align_items(Align::Center)
                    .justify_content(Justify::Center)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .min_height(theme.min_hit)
                    .corner_radius(theme.radius_pill)
                    .haptic(HapticStyle::Selection)
                    .reactive(move |patch| {
                        let d = cell_date();
                        let is_sel = d.is_some_and(|dt| selected.get() == dt);
                        let is_today = d.is_some_and(|dt| dt == today);
                        patch.set_inert(d.is_none());
                        patch.set_a11y_state(A11yState::selected(is_sel));
                        // A slot outside the month is blank: it keeps its handler so the cell can
                        // be reused next month, but VoiceOver must not land on an unnamed button.
                        patch.set_a11y_hidden(d.is_none());
                        if let Some(dt) = d {
                            patch.set_a11y_label(if label_marked(dt) {
                                format!("{}, marked", dt.display())
                            } else {
                                dt.display()
                            });
                        }
                        patch.set_background(scion_core::BackgroundStyle {
                            color_rgba: if is_sel {
                                theme.accent
                            } else {
                                theme.transparent
                            },
                            corner_radius: theme.radius_pill,
                            border_width: if is_today && !is_sel { 1.5 } else { 0.0 },
                            border_rgba: if is_today && !is_sel {
                                theme.accent
                            } else {
                                theme.transparent
                            },
                        });
                    })
                    .on_tap(move || {
                        if let Some(dt) = cell_date() {
                            selected.set(dt);
                        }
                    });
                    if is_narrow {
                        day.tag(NARROW_DAY);
                    }
                }
            })
            .flex_wrap(false)
            .width(Dimension::Percent(100.0));
        }
    })
    .tag("calendar-picker")
    .gap(theme.xs)
    // Tight horizontal padding: seven columns have to fit, and every point spent here comes off
    // the width of a day cell, which has to stay a 44pt target.
    .padding(Theme::inset_vh(theme.m, theme.s))
    .background(theme.surface_elevated)
    .border(theme.hairline_width, theme.hairline)
    .corner_radius(theme.radius_card)
    .width(Dimension::Percent(100.0))
    .bound_to(selected)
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
