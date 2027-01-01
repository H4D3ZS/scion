//! Components the platform draws itself, for screens that should look and behave like the system's.
//!
//! Each function here is one call for every host. Where the host mounts the component
//! ([`scion_core::native::supports`]), the call builds a request for it: a node with a
//! `scion:native:*` tag whose hidden children are its data. Elsewhere (the web, a test, an
//! over-the-air guest, a component the platform lacks) it builds the one this crate draws, and never
//! both. What an app passes in works the same either way: its signals are the truth, and a control
//! goes back to them when the app refuses a change.
//!
//! A native control takes the theme's accent and leaves the rest of its look to the system: the
//! theme's fonts, corners and shadows do not reach it.
//!
//! The node returned is a plain container around the request, so `.tag(..)`, `.margin(..)` and
//! `.reactive(..)` on it are safe.

use std::ops::RangeInclusive;
use std::rc::Rc;

use scion_core::native::{self, part};
use scion_core::{
    A11yRole, A11yState, Align, Dimension, HapticStyle, Insets, Justify, NodeBuilder, NodeId, ResolvedTextStyle,
    KeyboardBehavior, ReturnKeyType, ScrollAxis, Signal, UiContext, node_id_to_u64,
};

use crate::blocks::icon_button;
use crate::components::{
    AlertDialog, BottomSheet, SearchBar, SegmentedControl, app_bar_inner, claim_safe_bottom, large_title_compact, large_title_display, search_cancel,
    stepper_named, sticky_bar, tab_dock_with,
};
use crate::controls::{
    CalendarDate, SheetAction, TimeOfDay, action_sheet_with_cancel, calendar_picker, select_picker, time_picker,
};
use crate::icon::Icon;
use crate::kit::popover::{MenuItem, dropdown_menu};
use crate::theme::Theme;
use crate::typography::{TextStyle, Typography};

/// Height of a [`native_tab_bar`] above the bottom inset, in points, where the platform does not say another
/// ([`native_tab_bar_height`]).
pub const NATIVE_TAB_BAR_HEIGHT: f32 = 49.0;
/// Height of a [`native_tab_bar`] above the bottom inset, in points, as the platform draws it in this window; the number to put in
/// `scion:under-bar=` on the screens behind one. A narrow window of an iPad has a higher one than an iPhone.
#[must_use]
pub fn native_tab_bar_height() -> f32 {
    native::tab_bar_height().unwrap_or(NATIVE_TAB_BAR_HEIGHT)
}
/// Height of a [`NativeAppBar`], and of a [`native_toolbar`] above the bottom inset.
const BAR_HEIGHT: f32 = 44.0;
/// Height of a [`NativeAppBar::page`]'s bar below the top inset, with its large title: the row of buttons and the
/// line of the title, which grows with the user's text as [`large_title_scale`] says.
const LARGE_BAR_ROW: f32 = 54.0;
const LARGE_TITLE_LINE: f32 = 52.0;

/// How much larger UIKit's large title is where body text is `font_scale` times as large. It is 34 points at the usual size and 60 at
/// the largest, and grows more slowly than the body all the way.
fn large_title_scale(font_scale: f32) -> f32 {
    // Body and large title at each of the system's text sizes.
    const SIZES: [(f32, f32); 9] =
        [(17.0, 34.0), (19.0, 36.0), (21.0, 38.0), (23.0, 40.0), (28.0, 44.0), (33.0, 48.0), (40.0, 52.0), (47.0, 56.0), (53.0, 60.0)];
    let body = (font_scale * 17.0).clamp(17.0, 53.0);
    let above = SIZES.iter().position(|(size, _)| *size >= body).unwrap_or(SIZES.len() - 1).max(1);
    let ((from, low), (to, high)) = (SIZES[above - 1], SIZES[above]);
    (low + (high - low) * (body - from) / (to - from)) / 34.0
}
/// What a subtitle adds.
const SUBTITLE_LINE: f32 = 19.0;
/// Room for a month: the weekdays, six weeks and the header.
const CALENDAR_HEIGHT: f32 = 340.0;
/// Room for the two buttons of a stepper.
const STEPPER_WIDTH: f32 = 104.0;

// ---- Requests and their parts ----

/// The accent as a request's text color. The core reads its own default as "none was set", so an
/// accent that is exactly that color moves by one step of blue.
fn tint(theme: Theme) -> u32 {
    if theme.accent == ResolvedTextStyle::default().color_rgba { theme.accent ^ 0x100 } else { theme.accent }
}

/// A request that is shown in place. `parts` are its data, and what else its container holds.
fn embedded<'a>(
    cx: &'a mut UiContext<'_>,
    tag: impl Into<String>,
    theme: Theme,
    parts: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    cx.vstack(parts).tag(tag).text_color(tint(theme))
}

/// A request for something that opens over the screen, in a wrapper that takes no room.
fn presented<'a>(
    cx: &'a mut UiContext<'_>,
    tag: impl Into<String>,
    label: String,
    theme: Theme,
    parts: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    cx.view(|cx| {
        embedded(cx, tag, theme, parts).a11y_label(label).hidden(true);
    })
    .hidden(true)
}

/// Whether a presented component is showing. The host writes `false` when the user closes it. An alert or a menu
/// does not come back with the screen; a sheet says itself that it does.
fn open_part(cx: &mut UiContext<'_>, open: Signal<bool>) {
    cx.switch_part(open).tag(part::OPEN).hidden(true);
}

/// A choice. `options` are those of [`part::ITEM`], each with its colon.
fn item_part<'a>(cx: &'a mut UiContext<'_>, label: impl Into<String>, options: &str) -> NodeBuilder<'a> {
    cx.button(label).tag(format!("{}{options}", part::ITEM)).hidden(true)
}

/// The option that names a choice's symbol. A name with a colon in it cannot be put in a tag.
fn symbol_option(symbol: &str) -> String {
    if symbol.is_empty() || symbol.contains(':') { String::new() } else { format!(":symbol={symbol}") }
}

fn menu_part<'a>(cx: &'a mut UiContext<'_>, item: &MenuItem) -> NodeBuilder<'a> {
    let mut options = String::new();
    for (on, option) in [(item.destructive, ":destructive"), (item.separated, ":separated")] {
        options.push_str(if on { option } else { "" });
    }
    options.push_str(&item.icon.as_deref().map(symbol_option).unwrap_or_default());
    item_part(cx, item.label.clone(), &options)
}

/// A whole number from `min` to `max`. `shown` is what the app has, `change` what the user picked.
fn value_part(
    cx: &mut UiContext<'_>,
    shown: impl Fn() -> f32 + 'static,
    min: f32,
    max: f32,
    theme: Theme,
    change: impl Fn(f32) + 'static,
) {
    // The app's value is read below, where reading it subscribes the part and nothing else.
    let start = cx.component_state(min);
    cx.never_restores(start);
    // A slider has to have two ends. With one value there is nothing to pick.
    cx.slider(start, min..=max.max(min + 1.0))
        .step(1.0)
        .reactive(move |patch| patch.set_control_value(shown()))
        .on_value_changed(change)
        .control_enabled(max > min)
        .control_colors(theme.accent, 0, 0)
        .tag(part::VALUE)
        .hidden(true);
}

/// A row with `label` at its start and what `control` builds at its end.
fn labeled_row<'a>(
    cx: &'a mut UiContext<'_>,
    label: String,
    theme: Theme,
    wraps: bool,
    control: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    cx.hstack(move |cx| {
        cx.text(label)
            .text_style(TextStyle::body(theme).weight(600))
            // The control beside it says the name.
            .a11y_hidden(true)
            .flex_grow(1.0)
            .min_width(if wraps { Dimension::Auto } else { Dimension::Px(0.0) });
        control(cx);
    })
    // Large type leaves no room for a word beside a control with a width of its own, which then goes under it.
    .flex_wrap(wraps)
    .align_items(Align::Center)
    .gap(theme.s)
    .min_height(theme.min_hit)
    .width(Dimension::Percent(100.0))
}

/// From this size on, a label and a control beside each other have no room for a word: the control goes under
/// the label, as in the system's own settings.
const STACKS_FROM: f32 = 1.6;

/// [`labeled_row`] with a request that takes half of it, or a line of its own under the label where text is
/// large.
fn half_row<'a>(
    cx: &'a mut UiContext<'_>,
    tag: &'static str,
    label: String,
    theme: Theme,
    parts: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    let name = label.clone();
    if cx.viewport().font_scale >= STACKS_FROM {
        return cx
            .vstack(move |cx| {
                cx.text(label).text_style(TextStyle::body(theme).weight(600)).a11y_hidden(true);
                embedded(cx, tag, theme, parts)
                    .a11y_label(name)
                    .width(Dimension::Percent(100.0))
                    .height(theme.min_hit * 1.4);
            })
            .gap(theme.xs)
            .width(Dimension::Percent(100.0));
    }
    labeled_row(cx, label, theme, false, move |cx| {
        embedded(cx, tag, theme, parts)
            .a11y_label(name)
            .width(Dimension::Percent(50.0))
            .height(theme.min_hit)
            .flex_shrink(0.0);
    })
}

// ---- Dialogs and sheets ----

/// A title or a message. One that is empty is left out, and not drawn as a blank line.
fn text_part(cx: &mut UiContext<'_>, tag: &'static str, text: String) {
    if !text.is_empty() {
        cx.text(text).tag(tag).hidden(true);
    }
}

impl AlertDialog {
    /// [`AlertDialog::mount`] with the platform's alert, where the host has one.
    ///
    /// iOS never closes an alert on a tap outside it, whatever `dismiss_on_backdrop` says.
    pub fn mount_native<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        visible: Signal<bool>,
        on_confirm: impl Fn() + 'static,
    ) -> NodeBuilder<'a> {
        if !native::supports(native::ALERT) {
            return self.mount(cx, visible, on_confirm);
        }
        let tag = format!("{}{}", native::ALERT, if self.dismiss_on_backdrop { "" } else { ":persistent" });
        presented(cx, tag, self.title.clone(), self.theme, move |cx| {
            text_part(cx, part::TITLE, self.title);
            text_part(cx, part::MESSAGE, self.message);
            if let Some(cancel) = self.cancel_label {
                item_part(cx, cancel, ":cancel").on_tap(move || visible.set(false));
            }
            item_part(cx, self.confirm_label, if self.destructive { ":destructive" } else { "" }).on_tap(move || {
                on_confirm();
                visible.set(false);
            });
            open_part(cx, visible);
        })
    }
}

/// An [`action_sheet`](crate::controls::action_sheet) the platform draws, with `cancel_label` on the
/// button that closes it.
///
/// It is a sheet at the bottom of an iPhone, or in its middle from iOS 26, a popover on an iPad and a dialog on
/// Android. Where it opens
/// from a button, use [`native_action_sheet_from`]: a popover has to point at something.
pub fn native_action_sheet<'a>(
    cx: &'a mut UiContext<'_>,
    visible: Signal<bool>,
    title: impl Into<String>,
    actions: Vec<SheetAction>,
    cancel_label: impl Into<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    sheet_of_actions(cx, visible, None, title.into(), actions, cancel_label.into(), theme)
}

/// [`native_action_sheet`] for the button or card `anchor`. The popover of an iPad points at it, and from
/// iOS 26 the sheet of an iPhone grows out of it. Everywhere else it makes no difference.
pub fn native_action_sheet_from<'a>(
    cx: &'a mut UiContext<'_>,
    visible: Signal<bool>,
    anchor: NodeId,
    title: impl Into<String>,
    actions: Vec<SheetAction>,
    cancel_label: impl Into<String>,
    theme: Theme,
) -> NodeBuilder<'a> {
    sheet_of_actions(cx, visible, Some(anchor), title.into(), actions, cancel_label.into(), theme)
}

fn sheet_of_actions<'a>(
    cx: &'a mut UiContext<'_>,
    visible: Signal<bool>,
    anchor: Option<NodeId>,
    title: String,
    actions: Vec<SheetAction>,
    cancel_label: String,
    theme: Theme,
) -> NodeBuilder<'a> {
    if !native::supports(native::ACTION_SHEET) {
        return action_sheet_with_cancel(cx, visible, title, actions, cancel_label, theme);
    }
    let anchor = anchor.map(|anchor| format!(":anchor={}", node_id_to_u64(anchor))).unwrap_or_default();
    presented(cx, format!("{}{anchor}", native::ACTION_SHEET), title.clone(), theme, move |cx| {
        text_part(cx, part::TITLE, title);
        for SheetAction { label, destructive, on_tap } in actions {
            item_part(cx, label, if destructive { ":destructive" } else { "" }).on_tap(move || {
                visible.set(false);
                on_tap();
            });
        }
        item_part(cx, cancel_label, ":cancel").on_tap(move || visible.set(false));
        open_part(cx, visible);
    })
}

impl BottomSheet {
    /// [`BottomSheet::mount`] with the platform's sheet, where the host has one.
    ///
    /// The content of the platform's sheet is laid out as wide as this call's parent and moved into it, so call it where that is the
    /// width of the window, such as directly in the screen. A sheet that Scion draws covers the window wherever it is called.
    pub fn mount_native<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        visible: Signal<bool>,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'a> {
        // It may follow something else that comes back, such as the row it was opened for.
        cx.restores_if_it_fits(visible);
        if !native::supports(native::SHEET) {
            return self.mount(cx, visible, children);
        }
        let Self { title, dismiss_on_backdrop, mut detents, theme } = self;
        detents.sort_by(f32::total_cmp);
        if detents.is_empty() {
            detents.push(0.65);
        }
        let detents: Vec<String> = detents.iter().map(f32::to_string).collect();
        let persistent = if dismiss_on_backdrop { "" } else { ":persistent" };
        let tag = format!("{}{persistent}:detents={}", native::SHEET, detents.join("/"));
        let name = title.clone().unwrap_or_default();
        // The content needs a layout and must not push the page about: no height, and it overflows.
        cx.vstack(move |cx| {
            embedded(cx, tag, theme, move |cx| {
                open_part(cx, visible);
                // The surface is the request's content part, not a `scion:sheet` the host should
                // move: this sheet is the host's own. So it is tagged once, here, rather than
                // tagged `scion:sheet` and quietly overwritten.
                Self::build_sheet_surface(cx, title, theme, false, part::CONTENT, move || visible.set(false), |cx| {
                    children(cx);
                    cx.view(|_| {}).tag(scion_layout::SAFE_BOTTOM_TAG);
                })
                .flex_shrink(0.0)
                // The sheet around it has its own edge. This one would end where the content does, as a line across the sheet.
                .border(0.0, theme.transparent)
                .reactive(move |patch| patch.set_hidden(!visible.get()));
            })
            .a11y_label(name)
            .height(0.0);
        })
        .height(0.0)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(!visible.get()))
    }
}

// ---- Search ----

impl SearchBar {
    /// [`SearchBar::mount`] around the platform's search field, where the host has one. The field
    /// brings its own magnifier and clear button.
    pub fn mount_native<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        binding: Signal<String>,
        on_cancel: impl Fn() + 'static,
    ) -> NodeBuilder<'a> {
        if !native::supports(native::SEARCH) {
            return self.mount(cx, binding, on_cancel);
        }
        let Self { placeholder, show_cancel, cancel_label, theme } = self;
        cx.hstack(move |cx| {
            cx.text_input(binding)
                .tag(native::SEARCH)
                .a11y_label(placeholder.clone())
                .placeholder(placeholder)
                .text_color(theme.ink)
                .return_key_type(ReturnKeyType::Search)
                .min_height(theme.min_hit)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
            if show_cancel {
                search_cancel(cx, cancel_label, binding, theme, on_cancel);
            }
        })
        .align_items(Align::Center)
        .gap(theme.xs)
        .width(Dimension::Percent(100.0))
    }
}

// ---- Menus ----

/// A [`dropdown_menu`] the platform draws, opened by a tap on `anchor`.
///
/// Open it as you would the drawn one, with `open.set(true)` in the anchor's `on_tap`. On iOS the
/// system opens it on that tap by itself, and before iOS 17.4 it cannot be opened in any other way.
/// `label` names the menu for screen readers where the anchor has no name of its own.
///
/// `on_select(index)` runs once `open` is `false` again. No platform's menu shows
/// [`MenuItem::shortcut`].
pub fn native_dropdown_menu<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    open: Signal<bool>,
    anchor: NodeId,
    items: &[MenuItem],
    theme: Theme,
    on_select: impl Fn(usize) + 'static,
) -> NodeBuilder<'a> {
    menu(cx, native::MENU, label.into(), open, anchor, items, theme, on_select)
}

/// [`native_dropdown_menu`] for a long press: set `open` in the anchor's `on_long_press`.
///
/// Never make it the only way to an action. Nothing on the screen shows that it is there, and
/// someone who uses a screen reader may not find it.
pub fn native_context_menu<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    open: Signal<bool>,
    anchor: NodeId,
    items: &[MenuItem],
    theme: Theme,
    on_select: impl Fn(usize) + 'static,
) -> NodeBuilder<'a> {
    menu(cx, native::CONTEXT_MENU, label.into(), open, anchor, items, theme, on_select)
}

#[allow(clippy::too_many_arguments)]
fn menu<'a>(
    cx: &'a mut UiContext<'_>,
    base: &'static str,
    label: String,
    open: Signal<bool>,
    anchor: NodeId,
    items: &[MenuItem],
    theme: Theme,
    on_select: impl Fn(usize) + 'static,
) -> NodeBuilder<'a> {
    if !native::supports(base) {
        return dropdown_menu(cx, open, anchor, items, theme, on_select);
    }
    let on_select = Rc::new(on_select);
    let tag = format!("{base}:anchor={}", node_id_to_u64(anchor));
    presented(cx, tag, label, theme, |cx| {
        for (i, item) in items.iter().enumerate() {
            let on_select = Rc::clone(&on_select);
            menu_part(cx, item).on_tap(move || {
                open.set(false);
                on_select(i);
            });
        }
        open_part(cx, open);
    })
}

// ---- Controls in a row ----

/// A [`select_picker`] the platform draws: `label`, and a button that opens the list of `options`.
#[track_caller]
pub fn native_select_picker<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    options: &[&str],
    selected: Signal<usize>,
    theme: Theme,
) -> NodeBuilder<'a> {
    if !native::supports(native::SELECT) {
        return select_picker(cx, label, options, selected, theme);
    }
    half_row(cx, native::SELECT, label.into(), theme, |cx| choice_parts(cx, options, selected))
}

/// `label` and a day in `range`, which opens the platform's date picker. It follows the user's
/// language, calendar and first day of the week.
///
/// Where the host has none, the row opens the month of [`calendar_picker`] instead. A day the user
/// picks outside `range` becomes the nearest one in it.
#[track_caller]
pub fn native_date_picker<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    value: Signal<CalendarDate>,
    range: RangeInclusive<CalendarDate>,
    theme: Theme,
) -> NodeBuilder<'a> {
    let label = label.into();
    if native::supports(native::DATE) {
        half_row(cx, native::DATE, label, theme, |cx| day_part(cx, value, &range, theme))
    } else {
        drawn_date_row(cx, label, value, range, theme)
    }
}

/// A [`time_picker`] the platform draws, in 12 or 24 hours as the user has set.
pub fn native_time_picker<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    value: Signal<TimeOfDay>,
    theme: Theme,
) -> NodeBuilder<'a> {
    cx.restores(value);
    if !native::supports(native::TIME) {
        return time_picker(cx, label, value, theme);
    }
    half_row(cx, native::TIME, label.into(), theme, |cx| {
        let minutes = move || {
            let time = value.get();
            f32::from(u16::from(time.hour) * 60 + u16::from(time.minute))
        };
        value_part(cx, minutes, 0.0, 1439.0, theme, move |minutes| {
            let minutes = minutes.round().clamp(0.0, 1439.0) as u16;
            value.set(TimeOfDay::new((minutes / 60) as u8, (minutes % 60) as u8));
        });
    })
    .bound_to(value)
}

/// A [`calendar_picker`] the platform draws: a month that is always open, on the days in `range`.
/// `label` is spoken and not shown.
///
/// It takes no marked days; for those use
/// [`calendar_picker_marked`](crate::controls::calendar_picker_marked).
#[track_caller]
pub fn native_calendar_picker<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    selected: Signal<CalendarDate>,
    range: RangeInclusive<CalendarDate>,
    theme: Theme,
) -> NodeBuilder<'a> {
    if !native::supports(native::CALENDAR) {
        return drawn_calendar(cx, selected, range, theme);
    }
    cx.view(move |cx| {
        embedded(cx, native::CALENDAR, theme, |cx| day_part(cx, selected, &range, theme))
            .a11y_label(label)
            .width(Dimension::Percent(100.0))
            .max_width(Dimension::Px(400.0))
            .height(CALENDAR_HEIGHT);
    })
    .width(Dimension::Percent(100.0))
}

/// `day` moved into `range`, or to its start where the range has no days.
fn clamp_day(day: CalendarDate, range: &RangeInclusive<CalendarDate>) -> CalendarDate {
    if range.is_empty() { *range.start() } else { day.clamp(*range.start(), *range.end()) }
}

/// Days since 1970, which an `f32` holds exactly past the year 40000.
fn day_part(
    cx: &mut UiContext<'_>,
    value: Signal<CalendarDate>,
    range: &RangeInclusive<CalendarDate>,
    theme: Theme,
) {
    cx.restores(value);
    cx.allows(value, |day| clamp_day(*day, range) == *day);
    let range = range.clone();
    let (min, max) = (range.start().to_days() as f32, range.end().to_days() as f32);
    value_part(cx, move || value.get().to_days() as f32, min, max, theme, move |days| {
        value.set(clamp_day(CalendarDate::from_days(days.round() as i64), &range));
    });
}

/// [`calendar_picker`] that takes a picked day into `range`.
fn drawn_calendar<'a>(
    cx: &'a mut UiContext<'_>,
    value: Signal<CalendarDate>,
    range: RangeInclusive<CalendarDate>,
    theme: Theme,
) -> NodeBuilder<'a> {
    // Nobody here knows what day it is where the user is, so the month marks none as today.
    const NO_DAY: CalendarDate = CalendarDate { year: i32::MIN, month: 1, day: 1 };
    cx.vstack(move |cx| {
        cx.restores(value);
        cx.allows(value, |day| clamp_day(*day, &range) == *day);
        let picked = cx.component_state(value.get_untracked());
        cx.never_restores(picked);
        cx.use_effect(move || {
            picked.set_if_changed(value.get());
        });
        cx.use_effect(move || {
            let day = picked.get();
            if day != value.get_untracked() {
                value.set_if_changed(clamp_day(day, &range));
                picked.set_if_changed(value.get_untracked());
            }
        });
        calendar_picker(cx, picked, NO_DAY, theme);
    })
    .width(Dimension::Percent(100.0))
}

/// A row that opens [`drawn_calendar`] under itself, and closes it when the day changes.
fn drawn_date_row<'a>(
    cx: &'a mut UiContext<'_>,
    label: String,
    value: Signal<CalendarDate>,
    range: RangeInclusive<CalendarDate>,
    theme: Theme,
) -> NodeBuilder<'a> {
    cx.vstack(move |cx| {
        let expanded = cx.component_state(false);
        cx.use_effect(move || {
            let _ = value.get();
            expanded.set_if_changed(false);
        });
        let name = label.clone();
        cx.hstack(move |cx| {
            Icon::system("calendar", 18.0, theme.ink_secondary).mount(cx);
            cx.text(label)
                .text_style(TextStyle::body(theme).weight(600))
                .flex_grow(1.0);
            cx.reactive_text(move || value.get().display()).text_style(TextStyle::label(theme).tabular());
            Icon::system("chevron.down", 12.0, theme.ink_secondary).mount(cx);
        })
        .a11y_label(name)
        .a11y_role(A11yRole::Button)
        .reactive(move |patch| {
            patch.set_a11y_state(A11yState { value: Some(value.get().display()), ..A11yState::expanded(expanded.get()) });
        })
        .flex_wrap(true)
        .align_items(Align::Center)
        .gap(theme.s)
        .min_height(theme.min_hit)
        .padding(Insets::symmetric(theme.xs, theme.l))
        .width(Dimension::Percent(100.0))
        .haptic(HapticStyle::Light)
        .on_tap(move || expanded.update(|open| *open = !*open));
        drawn_calendar(cx, value, range, theme).reactive(move |patch| patch.set_hidden(!expanded.get()));
    })
    .background(theme.surface_elevated)
    .border(theme.hairline_width, theme.hairline)
    .corner_radius(theme.radius_card)
    .width(Dimension::Percent(100.0))
}

/// `label`, the number, and the platform's two buttons that change it from `min` to `max`.
pub fn native_stepper<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    value: Signal<u8>,
    min: u8,
    max: u8,
    theme: Theme,
) -> NodeBuilder<'a> {
    cx.restores(value);
    cx.allows(value, |count| (min..=max.max(min)).contains(count));
    let label = label.into();
    let wraps = cx.viewport().font_scale >= 1.4;
    if !native::supports(native::STEPPER) {
        let names = [format!("Decrease, {label}"), format!("Increase, {label}")];
        return labeled_row(cx, label, theme, wraps, |cx| {
            stepper_named(cx, value, min, max, names, theme);
        });
    }
    let name = label.clone();
    labeled_row(cx, label, theme, wraps, move |cx| {
        // The platform's control shows no number, and speaks it.
        cx.reactive_text(move || value.get().to_string())
            .text_style(TextStyle::body(theme).weight(700).tabular())
            .a11y_hidden(true);
        embedded(cx, native::STEPPER, theme, |cx| {
            let change = move |new: f32| value.set((new.round() as u8).clamp(min, max.max(min)));
            value_part(cx, move || f32::from(value.get()), f32::from(min), f32::from(max), theme, change);
        })
        .a11y_label(name)
        .width(STEPPER_WIDTH)
        .height(BAR_HEIGHT)
        .flex_shrink(0.0);
    })
    .bound_to(value)
}

impl SegmentedControl<'_> {
    /// [`SegmentedControl::mount`] with the platform's control, where the host has one. `label` names
    /// the group for screen readers and is not shown.
    pub fn mount_native<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        label: impl Into<String>,
        selected: Signal<usize>,
    ) -> NodeBuilder<'a> {
        if !native::supports(native::SEGMENTED) {
            return self.mount(cx, selected);
        }
        cx.view(|cx| {
            embedded(cx, native::SEGMENTED, self.theme, |cx| choice_parts(cx, self.segments, selected))
                .a11y_label(label)
                .height(self.theme.min_hit);
        })
        .width(Dimension::Percent(100.0))
    }
}

/// One item for each of `options`, of which `selected` is the current one.
fn choice_parts(cx: &mut UiContext<'_>, options: &[&str], selected: Signal<usize>) {
    crate::controls::restores_choice(cx, selected, options.iter().copied());
    for (i, option) in options.iter().enumerate() {
        item_part(cx, *option, "")
            .reactive(move |patch| patch.set_a11y_state(A11yState::selected(selected.get() == i)))
            .on_tap(move || selected.set(i));
    }
}

// ---- Bars ----

/// The row a native bar is drawn over, and the bottom inset, which it fills as well.
fn bottom_bar_body(cx: &mut UiContext<'_>, height: f32) {
    cx.view(|_| {}).height(height);
    claim_safe_bottom();
    cx.view(|_| {}).tag(scion_layout::SAFE_BOTTOM_TAG);
}

/// A [`tab_dock`](crate::components::tab_dock) the platform draws, from `items` of `(symbol, label)`. It belongs at the bottom
/// edge of the window: the bottom inset is inside it.
///
/// It only shows and reports: `is_active` says which tab is current, and `on_select(i)` runs for each
/// tap, also on the current tab. Two to five items; with any other number the dock is built.
/// [`NativeTabs`] is the same with badges and a tab that searches.
pub fn native_tab_bar<'a>(
    cx: &'a mut UiContext<'_>,
    items: &[(&str, &str)],
    theme: Theme,
    is_active: impl Fn(usize) -> bool + Clone + 'static,
    on_select: impl Fn(usize) + Clone + 'static,
) -> NodeBuilder<'a> {
    NativeTabs::new(items, theme).mount(cx, is_active, on_select)
}

/// What the badge of a tab says, by its place in the bar. It runs in a reactive closure: read a signal in
/// it, and the badge follows. `None` is no badge, and an empty text is a dot.
pub type TabBadge = Rc<dyn Fn(usize) -> Option<String>>;

/// [`native_tab_bar`] with what else a bar of tabs may have.
#[must_use = "it is a bar once it is mounted"]
pub struct NativeTabs<'s> {
    items: &'s [(&'s str, &'s str)],
    theme: Theme,
    badge: Option<TabBadge>,
    search: Option<usize>,
}

impl std::fmt::Debug for NativeTabs<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeTabs").field("items", &self.items).field("search", &self.search).finish_non_exhaustive()
    }
}

impl<'s> NativeTabs<'s> {
    /// Tabs of `(symbol, label)`.
    pub fn new(items: &'s [(&'s str, &'s str)], theme: Theme) -> Self {
        Self { items, theme, badge: None, search: None }
    }

    /// Has each tab ask `badge` what to say.
    pub fn badges(mut self, badge: impl Fn(usize) -> Option<String> + 'static) -> Self {
        self.badge = Some(Rc::new(badge));
        self
    }

    /// Makes the tab at `index` the one that searches. From iOS 26 it stands apart, at the end of the bar.
    /// It is a tab like the others in every other way, and on every other host.
    pub fn search(mut self, index: usize) -> Self {
        self.search = Some(index);
        self
    }

    pub(crate) fn with(mut self, badge: Option<TabBadge>, search: Option<usize>) -> Self {
        (self.badge, self.search) = (badge, search);
        self
    }

    /// Mounts the bar. `is_active` says which tab is current, and `on_select(i)` runs for each tap, also on
    /// the current tab.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        is_active: impl Fn(usize) -> bool + Clone + 'static,
        on_select: impl Fn(usize) + Clone + 'static,
    ) -> NodeBuilder<'a> {
        let Self { items, theme, badge, search } = self;
        if !native::supports(native::TAB_BAR) || !(2..=5).contains(&items.len()) {
            return tab_dock_with(cx, items, theme, badge, is_active, on_select);
        }
        cx.view(|cx| {
            embedded(cx, native::TAB_BAR, theme, |cx| {
                for (i, (symbol, label)) in items.iter().enumerate() {
                    let (is_active, on_select, badge) = (is_active.clone(), on_select.clone(), badge.clone());
                    let options = format!("{}{}", if search == Some(i) { ":search" } else { "" }, symbol_option(symbol));
                    item_part(cx, *label, &options)
                        .reactive(move |patch| {
                            let value = badge.as_ref().and_then(|badge| badge(i));
                            patch.set_a11y_state(A11yState { value, ..A11yState::selected(is_active(i)) });
                        })
                        .on_tap(move || on_select(i));
                }
                bottom_bar_body(cx, native_tab_bar_height());
            });
        })
        .width(Dimension::Percent(100.0))
    }
}

/// A navigation bar the platform draws: a title, a way back, and actions.
///
/// It is only a bar. Going back is the app's `on_back`, usually `router.pop()`, and the router keeps
/// the one back stack. [`Self::page`] is a whole page under such a bar, with a large title that collapses.
///
/// ```
/// use scion_ui::prelude::*;
/// # let mut rt = Runtime::new();
/// # rt.build(|cx| {
/// let theme = Theme::light();
/// NativeAppBar::new("Trip", theme)
///     .back("Trips", || { /* router.pop() */ })
///     .actions(vec![MenuItem::new("Share").icon("square.and.arrow.up")], |_index| {})
///     .mount(cx);
/// # });
/// ```
pub struct NativeAppBar {
    title: String,
    inline: bool,
    width: f32,
    subtitle: Option<String>,
    theme: Theme,
    back: Option<Back>,
    items: Vec<MenuItem>,
    on_action: Rc<dyn Fn(usize)>,
}

impl std::fmt::Debug for NativeAppBar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeAppBar")
            .field("title", &self.title)
            .field("back", &self.back.as_ref().map(|(label, _)| label))
            .field("items", &self.items)
            .finish_non_exhaustive()
    }
}

impl NativeAppBar {
    /// A bar that says `title`.
    #[must_use]
    pub fn new(title: impl Into<String>, theme: Theme) -> Self {
        Self {
            title: title.into(),
            inline: false,
            width: crate::responsive::PageScaffold::DEFAULT_MAX_WIDTH,
            subtitle: None,
            theme,
            back: None,
            items: Vec::new(),
            on_action: Rc::new(|_| {}),
        }
    }

    /// Has [`Self::page`] keep the title small and in the bar from the start: for a form, or a page that has a
    /// headline of its own.
    #[must_use]
    pub const fn inline(mut self) -> Self {
        self.inline = true;
        self
    }

    /// How wide the content of [`Self::page`] is at most. It is in the middle of a wider window.
    #[must_use]
    pub const fn max_content_width(mut self, points: f32) -> Self {
        self.width = points;
        self
    }

    /// Adds a line under the title, where the platform has room for one: on iOS from 26.
    #[must_use]
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Adds a button that goes back; `label` is where to.
    #[must_use]
    pub fn back(mut self, label: impl Into<String>, on_back: impl Fn() + 'static) -> Self {
        self.back = Some((label.into(), Box::new(on_back)));
        self
    }

    /// Adds buttons at the end. One with a symbol shows it and speaks its label. There is room for
    /// three; put more in a [`native_dropdown_menu`].
    #[must_use]
    pub fn actions(mut self, items: Vec<MenuItem>, on_action: impl Fn(usize) + 'static) -> Self {
        self.items = items;
        self.on_action = Rc::new(on_action);
        self
    }

    /// Mounts the bar at the top of the safe area.
    pub fn mount<'a>(self, cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
        let Self { title, subtitle, theme, back, items, on_action, .. } = self;
        if !native::supports(native::NAV_BAR) {
            let taken = theme.min_hit * items.len() as f32;
            return cx
                .hstack(move |cx| {
                    app_bar_inner(cx, title, theme, taken, back)
                        .width(Dimension::Auto)
                        .min_width(Dimension::Px(0.0))
                        .flex_grow(1.0);
                    drawn_actions(cx, &items, theme, &on_action);
                })
                .align_items(Align::Center)
                .width(Dimension::Percent(100.0));
        }
        cx.view(move |cx| {
            embedded(cx, native::NAV_BAR, theme, move |cx| bar_parts(cx, title, subtitle, back, &items, &on_action))
                .height(BAR_HEIGHT);
        })
        .width(Dimension::Percent(100.0))
    }

    /// Mounts a page that scrolls, with the bar over its start: the title is large above the content, and moves
    /// into the bar as the page is scrolled. It takes the whole window and keeps clear of the insets, so it is
    /// what a screen consists of.
    ///
    /// ```
    /// use scion_ui::prelude::*;
    /// # let mut rt = Runtime::new();
    /// # rt.build(|cx| {
    /// let theme = Theme::light();
    /// NativeAppBar::new("Trips", theme).page(cx, |cx| {
    ///     cx.text("Kyoto, in April");
    /// });
    /// # });
    /// ```
    ///
    /// Where the host has no such bar, the title, the way back and the actions are drawn, and the title
    /// collapses there as well.
    pub fn page<'a>(self, cx: &'a mut UiContext<'_>, body: impl FnOnce(&mut UiContext<'_>)) -> NodeBuilder<'a> {
        let is_native = native::supports(native::NAV_BAR);
        if self.inline && !is_native {
            return crate::responsive::PageScaffold::new(self.theme).max_content_width(self.width).mount_with_header(
                cx,
                move |cx| {
                    self.mount(cx);
                },
                body,
            );
        }
        let Self { title, inline, width, subtitle, theme, back, items, on_action } = self;
        if !is_native {
            let scrolled = cx.component_state(0.0f32);
            let small = title.clone();
            return crate::responsive::PageScaffold::new(theme).max_content_width(width).track_scroll(scrolled).mount_with_header(
                cx,
                move |cx| {
                    cx.hstack(move |cx| {
                        if let Some((label, on_back)) = back {
                            icon_button(cx, "chevron.backward", label, theme.accent, theme).on_tap(on_back);
                        }
                        large_title_compact(cx, small, scrolled, theme)
                            .width(Dimension::Auto)
                            .min_width(Dimension::Px(0.0))
                            .flex_grow(1.0);
                        drawn_actions(cx, &items, theme, &on_action);
                    })
                    .align_items(Align::Center)
                    .width(Dimension::Percent(100.0));
                },
                move |cx| {
                    large_title_display(cx, title, scrolled, theme);
                    if let Some(subtitle) = subtitle {
                        cx.text(subtitle).text_style(TextStyle::body(theme)).text_color(theme.ink_secondary);
                    }
                    body(cx);
                },
            );
        }
        let vp = cx.viewport();
        let line = LARGE_TITLE_LINE * large_title_scale(vp.font_scale);
        let large = LARGE_BAR_ROW + line + if subtitle.is_some() { SUBTITLE_LINE } else { 0.0 };
        let height = if inline { BAR_HEIGHT } else { large };
        // The margin of every other page, which is the one that `Fit` reckons with.
        let gutter = crate::responsive::page_gutter(vp.width, vp.font_scale);
        let room = move |cx: &mut UiContext<'_>| {
            cx.view(|_| {}).tag(scion_layout::SAFE_TOP_TAG);
            cx.view(|_| {}).height(height).flex_shrink(0.0);
        };
        cx.screen(move |cx| {
            cx.zstack(move |cx| {
                cx.scroll_view(ScrollAxis::Vertical, move |cx| {
                    room(cx);
                    cx.vstack(body)
                        .gap(theme.m)
                        .padding(Insets { top: theme.s, bottom: theme.l, left: gutter, right: gutter })
                        .width(Dimension::Percent(100.0))
                        .max_width(Dimension::Px(width))
                        .align_self(Align::Center);
                    cx.view(|_| {}).tag(scion_layout::SAFE_BOTTOM_TAG);
                })
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0));
                // The last child, so that it is over the page. `scion-layout` knows that a page does not end in it.
                if inline {
                    cx.vstack(move |cx| {
                        cx.view(|_| {}).tag(scion_layout::SAFE_TOP_TAG);
                        embedded(cx, native::NAV_BAR, theme, move |cx| bar_parts(cx, title, subtitle, back, &items, &on_action))
                            .width(Dimension::Percent(100.0))
                            .height(BAR_HEIGHT);
                    })
                    .tag(scion_layout::OVER_PAGE_TAG)
                    .width(Dimension::Percent(100.0))
                    .align_self(Align::Start);
                    return;
                }
                embedded(cx, format!("{}:large", native::NAV_BAR), theme, move |cx| {
                    bar_parts(cx, title, subtitle, back, &items, &on_action);
                    room(cx);
                })
                .width(Dimension::Percent(100.0))
                .align_self(Align::Start);
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        })
        .tag(scion_layout::SAFE_SIDES_TAG)
        .background(theme.surface)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0))
        .avoid_keyboard(KeyboardBehavior::PadBottom)
    }
}

/// A way back: where to, and how.
type Back = (String, Box<dyn Fn()>);

fn bar_parts(
    cx: &mut UiContext<'_>,
    title: String,
    subtitle: Option<String>,
    back: Option<Back>,
    items: &[MenuItem],
    on_action: &Rc<dyn Fn(usize)>,
) {
    cx.text(title).tag(part::TITLE).hidden(true);
    text_part(cx, part::MESSAGE, subtitle.unwrap_or_default());
    if let Some((label, on_back)) = back {
        item_part(cx, label, ":back").on_tap(on_back);
    }
    action_parts(cx, items, on_action);
}

/// A bar of actions at the bottom edge, drawn by the platform. The bottom inset is inside it, so a
/// screen has this or a tab bar, not both. Where the host has none it is a [`sticky_bar`], which
/// leaves the inset to the screen.
pub fn native_toolbar<'a>(
    cx: &'a mut UiContext<'_>,
    items: &[MenuItem],
    theme: Theme,
    on_select: impl Fn(usize) + 'static,
) -> NodeBuilder<'a> {
    let on_select: Rc<dyn Fn(usize)> = Rc::new(on_select);
    if !native::supports(native::TOOLBAR) {
        return sticky_bar(cx, theme, |cx| drawn_actions(cx, items, theme, &on_select))
            .justify_content(Justify::SpaceBetween);
    }
    cx.view(|cx| {
        embedded(cx, native::TOOLBAR, theme, |cx| {
            action_parts(cx, items, &on_select);
            bottom_bar_body(cx, BAR_HEIGHT);
        });
    })
    .width(Dimension::Percent(100.0))
}

fn action_parts(cx: &mut UiContext<'_>, items: &[MenuItem], on_select: &Rc<dyn Fn(usize)>) {
    for (i, item) in items.iter().enumerate() {
        let on_select = Rc::clone(on_select);
        menu_part(cx, item).on_tap(move || on_select(i));
    }
}

fn drawn_actions(cx: &mut UiContext<'_>, items: &[MenuItem], theme: Theme, on_select: &Rc<dyn Fn(usize)>) {
    for (i, item) in items.iter().enumerate() {
        let ink = if item.destructive { theme.danger } else { theme.accent };
        let on_select = Rc::clone(on_select);
        match &item.icon {
            Some(symbol) => icon_button(cx, symbol.clone(), item.label.clone(), ink, theme),
            None => cx
                .button(item.label.clone())
                .a11y_label(item.label.clone())
                .font_size(theme.body)
                .font_weight(600)
                .text_color(ink)
                .background(theme.transparent)
                .min_height(theme.min_hit)
                .min_width(Dimension::Px(theme.min_hit))
                .flex_shrink(0.0)
                .haptic(HapticStyle::Light),
        }
        .on_tap(move || on_select(i));
    }
}
