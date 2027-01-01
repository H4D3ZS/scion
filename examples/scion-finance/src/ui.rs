//! The pieces this app builds out of the framework's components: a transaction row, a category
//! circle, a section heading, and the handle every screen is given.
//!
//! Nothing here reimplements a Scion component. Each one is an arrangement of them with this
//! application's data in it.

use std::rc::Rc;

use scion::motion::{play, reduced_motion};
use scion::prelude::*;

use crate::data::{Category, Cents, Day, Transaction};
use crate::domain::budget::{Standing, Verdict};
use crate::domain::search::Filter;
use crate::format::{money, short_date, signed_money};
use crate::routes::Route;
use crate::store::Store;

/// Everything a screen needs, in one `Copy` handle.
#[derive(Clone, Copy)]
pub struct App {
    /// The data.
    pub store: Store,
    /// Where the app is, and how to go somewhere else.
    pub router: Router<Route>,
    /// Colours, type and spacing, already resolved for the appearance in force.
    pub theme: Theme,
    /// Where a confirmation goes.
    pub toasts: ToastQueue,
    /// What the transactions list is showing.
    pub filter: Signal<Rc<Filter>>,
    /// The month the analytics screens are looking at.
    pub month: Signal<Day>,
    /// What is in the search box.
    pub query: Signal<String>,
    /// The transaction a swipe is asking to delete, if any.
    pub confirm_delete: Signal<Option<u32>>,
    /// The transaction that is being moved to another category, if the sheet for it is open.
    pub moving: Signal<Option<u32>>,
    /// The transaction that stands beside the ledger on a wide window.
    pub chosen: Signal<Option<u32>>,
    /// How many days back the line of the net worth goes.
    pub span: Signal<usize>,
    /// Whether that line has been drawn once. It draws itself when the application opens, and not at each change.
    pub drawn: Signal<bool>,
}

/// An account, the names of categories, an amount from and to, a day from and to, and a text.
type FilterParts = ((Option<u32>, Vec<String>), ((Option<Cents>, Option<Cents>), ((Option<DayParts>, Option<DayParts>), String)));
type DayParts = (i32, (u32, u32));

/// `filter` as [`filter_from_text`] reads it.
#[must_use]
pub fn filter_as_text(filter: &Filter) -> String {
    let day = |day: Day| (day.year, (day.month, day.day));
    let names = filter.categories.iter().map(|category| category.label().to_owned()).collect();
    let days = (filter.from.map(day), filter.to.map(day));
    let parts: FilterParts =
        ((filter.account, names), ((filter.min_amount, filter.max_amount), (days, filter.text.clone())));
    parts.save()
}

/// The filter that was saved as `text`.
#[must_use]
pub fn filter_from_text(text: &str) -> Option<Filter> {
    let day = |(year, (month, day)): DayParts| Day::new(year, month, day);
    let ((account, names), ((min_amount, max_amount), ((from, to), text))) = FilterParts::restore(text)?;
    let categories = names.iter().map(|name| Category::from_label(name)).collect::<Option<_>>()?;
    Some(Filter { account, categories, min_amount, max_amount, from: from.map(day), to: to.map(day), text })
}

impl App {
    /// The currency symbol, read once per build.
    #[must_use]
    pub fn currency(&self) -> String {
        self.store.currency()
    }

    /// Reads the filter without cloning the whole thing.
    pub fn with_filter<R>(&self, read: impl FnOnce(&Filter) -> R) -> R {
        self.filter.with(|f| read(f))
    }

    /// Changes the filter.
    pub fn set_filter(&self, filter: Filter) {
        self.filter.set(Rc::new(filter));
    }

    /// Says a change is `done`, or says that it is not saved. Every change a person makes on purpose
    /// is confirmed with this, so none of them can claim more than happened.
    pub fn confirm(&self, done: impl Into<String>) {
        if !self.warn_if_unsaved() {
            self.toasts.show(StatusKind::Success, done);
        }
    }

    /// Opens the sheet that puts `t` into another category. A transfer and a correction are in none.
    pub fn ask_where_to(&self, t: &Transaction) {
        match t.category {
            Category::Transfer => self.toasts.show(StatusKind::Info, "A transfer stays yours, so it has no category"),
            Category::Adjustment => self.toasts.show(StatusKind::Info, "A correction has no category"),
            _ => self.moving.set(Some(t.id)),
        }
    }

    /// Says so if the last change is not on the disk, and whether it did.
    pub fn warn_if_unsaved(&self) -> bool {
        let fault = self.store.unsaved();
        if let Some(fault) = &fault {
            self.toasts.show(StatusKind::Danger, fault.title());
        }
        fault.is_some()
    }
}

/// The colours, the type and the corners of the application, for one appearance.
///
/// The preset gives the brand and the colours that mean something. What is set here is what makes it sit on a phone: a page
/// that is a little darker than the cards on it, cards without an outline, and type in the sizes the system itself uses.
#[must_use]
pub fn theme_for(dark: bool) -> Theme {
    let preset = Preset::Fintech.theme(dark);
    let colours = if dark {
        Theme {
            surface: 0x0000_00FF,
            surface_elevated: 0x1719_1DFF,
            stage: 0x2226_2CFF,
            chip_bg: 0x262A_31FF,
            hairline: 0x2B2F_37FF,
            border_muted: 0x2328_2FFF,
            ink: 0xF4F6_F9FF,
            ink_muted: 0xC9CF_D8FF,
            ink_secondary: 0x9DA5_B2FF,
            ..preset
        }
    } else {
        Theme {
            surface: 0xF2F4_F7FF,
            surface_elevated: 0xFFFF_FFFF,
            stage: 0xE7EB_F0FF,
            chip_bg: 0xE9ED_F2FF,
            hairline: 0xE3E7_EDFF,
            border_muted: 0xEBEE_F2FF,
            ink: 0x0B12_20FF,
            ink_secondary: 0x5663_75FF,
            ..preset
        }
    };
    Theme { title: 26.0, body: 16.0, meta: 14.0, caption: 12.5, radius_card: 22.0, radius_pill: 14.0, shadow: 0, ..colours }
}

/// A group of things that belong together: a lighter sheet on the page, without an outline and without a shadow.
pub fn card<'a>(cx: &'a mut UiContext<'_>, theme: Theme, content: impl FnOnce(&mut UiContext<'_>)) -> NodeBuilder<'a> {
    scion::prelude::card(cx, theme, content).border(0.0, theme.transparent)
}

/// A [`card`] of rows. They bring their own padding, and [`between`] stands between them.
pub fn rows<'a>(cx: &'a mut UiContext<'_>, theme: Theme, content: impl FnOnce(&mut UiContext<'_>)) -> NodeBuilder<'a> {
    card(cx, theme, content).gap(0.0).padding(Theme::inset_vh(theme.xs, 0.0))
}

/// The line between two rows of a list. It begins where the words do, as in the system's own lists.
pub fn between(cx: &mut UiContext<'_>, theme: Theme) {
    let start = 40.0 + 2.0 * theme.m;
    let margin = if cx.viewport().direction.is_rtl() {
        Insets { right: start, ..Insets::ZERO }
    } else {
        Insets { left: start, ..Insets::ZERO }
    };
    cx.view(|_| {}).height(Dimension::Px(theme.hairline_width)).background(theme.hairline).margin(margin);
}

/// Builds `content` again each time the ledger changes, and only that: the page around it keeps its bar and how far it is
/// scrolled.
pub fn live<'a>(cx: &'a mut UiContext<'_>, app: App, content: impl Fn(&mut UiContext<'_>) + 'static) -> NodeBuilder<'a> {
    let gap = app.theme.m;
    let content = Rc::new(content);
    cx.dynamic(ContainerKind::VStack, move || app.store.revision(), move |cx, _| {
        let content = Rc::clone(&content);
        cx.vstack(move |cx| content(cx)).gap(gap).width(Dimension::Percent(100.0))
    })
    .width(Dimension::Percent(100.0))
}

/// `style`, which grows with the user's type until the longest word of `text` fills a line of `fit`, and stops there. Type
/// has no other limit in this application.
#[must_use]
pub fn fills(fit: Fit, style: TextStyle, text: &str) -> TextStyle {
    let longest = text.split_whitespace().max_by_key(|word| word.chars().count()).unwrap_or("");
    fixed_place(style, longest, fit.room())
}

/// A chip to choose with, whose word stays whole on its line at the largest type.
pub fn choice<'a>(cx: &'a mut UiContext<'_>, label: &str, theme: Theme) -> NodeBuilder<'a> {
    let style = TextStyle::label(theme).size(theme.meta).weight(700).color(chip_colors(theme, false).1);
    let style = fills(Fit::of(cx.viewport()).within_padding(theme.l), style, label);
    chip(cx, label, false, theme).text_style(style)
}

/// The optional `(label, on_tap)` a section heading shows on its right.
pub type HeadingAction<'a> = (&'a str, Box<dyn Fn()>);

/// A heading over a group, with an optional action on the right.
pub fn section_heading(cx: &mut UiContext<'_>, title: &str, theme: Theme, action: Option<HeadingAction<'_>>) {
    let title = title.to_string();
    let has_action = action.is_some();
    let style = TextStyle::title(theme).weight(700);
    let style = fills(Fit::of(cx.viewport()), style, &title);
    cx.hstack(move |cx| {
        cx.text(title).text_style(style).a11y_role(A11yRole::Header).flex_grow(1.0);
        if let Some((label, on_tap)) = action {
            link_button(cx, label, theme).on_tap(on_tap);
        }
    })
    .flex_wrap(true)
    .align_items(Align::Center)
    // More air above a heading than below it, so that it belongs to what follows. The 44 points of the action are part of it.
    .margin(Insets { top: if has_action { theme.xs } else { theme.m }, bottom: if has_action { -theme.s } else { -theme.xs }, ..Insets::ZERO })
    .width(Dimension::Percent(100.0));
}

/// A small line over a figure that says what it is.
pub fn caption(cx: &mut UiContext<'_>, text: impl Into<String>, theme: Theme) {
    cx.text(text.into()).text_style(TextStyle::label(theme).weight(500).color(theme.ink_secondary));
}

/// The figure a page is about, `size` points large and rolling to its new value. `says` is what it says and its colour.
pub fn figure(cx: &mut UiContext<'_>, theme: Theme, size: f32, says: impl Fn() -> (String, u32) + 'static) {
    let style = TextStyle::display(theme).size(size).weight(700).tabular().letter_spacing(-0.03);
    let (now, colour) = says();
    let style = fixed_place(style, &now, Fit::of(cx.viewport()).room()).color(colour);
    let before = std::cell::RefCell::new(None::<String>);
    cx.text(String::new()).text_style(style).max_lines(1).reactive(move |patch| {
        let (now, colour) = says();
        if before.borrow().as_ref().is_some_and(|before| *before != now) {
            play(patch.id(), MotionKind::RollText { up: true });
        }
        patch.set_text(now.clone());
        patch.set_text_color(colour);
        before.replace(Some(now));
    });
}

/// The colour a filled tile of tint `index` begins and ends with. White is legible on both, in either appearance.
#[must_use]
pub fn tile_colours(index: crate::data::Tint) -> (u32, u32) {
    const TILES: [(u32, u32); TINTS] = [
        (0x0F76_6EFF, 0x0B4F_5CFF),
        (0x1D4E_D8FF, 0x3730_A3FF),
        (0x0467_4FFF, 0x0B4A_3EFF),
        (0x9A48_09FF, 0x7C2D_12FF),
        (0x2B33_44FF, 0x1118_27FF),
        (0x6D28_D9FF, 0x4C1D_95FF),
    ];
    TILES[index as usize % TINTS]
}

/// A chart that is drawn from its start when it is first shown: a cover in the colour behind it moves out of the way.
/// `width` is what the chart takes. With Reduce Motion the chart is simply there.
pub fn drawn_from_the_start(cx: &mut UiContext<'_>, app: App, width: f32, behind: u32, chart: impl FnOnce(&mut UiContext<'_>)) {
    let is_first = !app.drawn.get_untracked();
    let away = if cx.viewport().direction.is_rtl() { -width } else { width };
    cx.zstack(move |cx| {
        chart(cx);
        if is_first && !reduced_motion() {
            app.drawn.set(true);
            let cover = cx
                .view(|_| {})
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0))
                .background(behind)
                .a11y_hidden(true)
                .id();
            animate(cover).translate_x(away).ease(scion::motion::Curve::ease_in_out(), 900).play();
        }
    })
    .tag(scion::scion_ui::kit::accordion::CLIP_TAG)
    .width(Dimension::Percent(100.0));
}

/// The points of a line over time, which runs the way one reads: from the right where the page does.
#[must_use]
pub fn as_one_reads(viewport: Viewport, points: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    if viewport.direction.is_rtl() { points.into_iter().map(|(x, y)| (1.0 - x, y)).collect() } else { points }
}

/// How many tints an account or a goal can be given.
pub const TINTS: usize = 6;

/// The colour of tint `index`, resolved against the theme in force.
///
/// Six semantic tokens rather than six literals, so the whole app re-tints itself when the phone
/// switches appearance instead of keeping the hex it was built with.
#[must_use]
pub fn tint(index: crate::data::Tint, theme: Theme) -> u32 {
    let palette = [theme.accent, theme.info, theme.success, theme.warning, theme.danger, theme.accent_alt];
    palette[index as usize % palette.len()]
}

/// `(fill, ink)` for a chip tinted with a category's colour.
///
/// The colour itself is only used as ink when it is legible on its own tint; otherwise the
/// theme's primary ink is, which is the same rule [`Tone::colors`] follows. Using the raw
/// category colour on a tint of itself fails WCAG at 2.9:1, which the headless audit catches.
#[must_use]
pub fn chip_tint(color: u32, selected: bool, theme: Theme) -> (u32, u32) {
    if !selected {
        return (theme.chip_bg, theme.chip_ink);
    }
    let fill = theme.tint_on_surface(color, 0x24);
    let ink = if contrast_ratio(color, fill) >= 4.5 { color } else { theme.ink };
    (fill, ink)
}

/// The coloured circle with a category's symbol in it.
pub fn category_badge(cx: &mut UiContext<'_>, category: Category, size: f32, theme: Theme) {
    cx.zstack(move |cx| {
        Icon::system(category.symbol(), size * 0.46, category.color()).mount(cx);
    })
    .width(Dimension::Px(size))
    .height(Dimension::Px(size))
    .justify_content(Justify::Center)
    .align_items(Align::Center)
    .corner_radius(size / 2.0)
    .background(theme.tint_on_surface(category.color(), 0x24));
}

/// Whether `name` has no room beside `amount` in a row with a badge of 40 points, so that every row of the list has its amount
/// below the name. Row for row, some would and some would not.
#[must_use]
pub fn stacks(fit: Fit, theme: Theme, name: &str, amount: &str) -> bool {
    let name = fit.line(name, TextStyle::body(theme).weight(700));
    let amount = fit.line(amount, TextStyle::body(theme).weight(700));
    !fit.beside(theme.m, &[40.0, name, amount])
}

/// A badge, what it stands for, and the amount: at the end of the row, or below the name where it is `stacked`. There the badge
/// goes above both if a word needs its room as well.
pub fn amount_row<'a>(
    cx: &'a mut UiContext<'_>,
    theme: Theme,
    stacked: bool,
    badge: impl FnOnce(&mut UiContext<'_>),
    name: impl FnOnce(&mut UiContext<'_>),
    amount: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    cx.hstack(move |cx| {
        badge(cx);
        if stacked {
            cx.vstack(move |cx| {
                name(cx);
                amount(cx);
            })
            .gap(2.0)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
        } else {
            cx.vstack(name).gap(2.0).flex_grow(1.0).min_width(Dimension::Px(0.0));
            cx.vstack(amount).gap(2.0).align_items(Align::End);
        }
    })
    .flex_wrap(stacked)
    .gap(theme.m)
    .align_items(Align::Center)
    .width(Dimension::Percent(100.0))
}

/// One line of a transactions list: who, what, when, how much.
///
/// The amount goes below the name where [`stacks`] says so, for all of them together.
pub fn transaction_row(cx: &mut UiContext<'_>, t: &Transaction, app: App, show_account: bool) {
    let theme = app.theme;
    let currency = app.currency();
    let (id, merchant, category, amount, date) = (t.id, t.merchant.clone(), t.category, t.amount, t.date);
    let subtitle = if show_account {
        format!("{} · {}", category.label(), app.store.account_name(t.account))
    } else {
        format!("{} · {}", category.label(), short_date(date))
    };
    let name = format!("{merchant}, {}, {}", money(amount, &currency), short_date(date));
    let stacked = stacks_amounts(cx.viewport(), theme);
    amount_row(
        cx,
        theme,
        stacked,
        move |cx| category_badge(cx, category, 40.0, theme),
        move |cx| {
            // Below each other there is room for a long name at large type.
            let lines = if stacked { 3 } else { 1 };
            let (mut of_name, mut of_rest) = (TextStyle::body(theme).weight(600), TextStyle::caption(theme).color(theme.ink_secondary));
            if stacked {
                let line = Fit::of(cx.viewport()).within_padding(theme.m);
                (of_name, of_rest) = (fills(line, of_name, &merchant), fills(line, of_rest, &subtitle));
            }
            cx.text(merchant).text_style(of_name).max_lines(lines);
            cx.text(subtitle).text_style(of_rest).max_lines(lines);
        },
        move |cx| {
            let color = if amount > 0 { theme.success } else { theme.ink };
            cx.text(signed_money(amount, &currency))
                .text_style(TextStyle::body(theme).weight(700).tabular().color(color))
                .max_lines(1);
        },
    )
    .padding(Theme::inset_vh(theme.s, theme.m))
    .min_height(Dimension::Px(64.0))
    .width(Dimension::Percent(100.0))
    .a11y_label(name)
    .a11y_role(A11yRole::Button)
    .interactive_press()
    .on_tap(move || app.router.push(Route::Transaction(id)));
}

/// The transaction a recycled row shows now, and what its account held after it where that is known.
pub type Row = Signal<Option<Rc<(Transaction, Option<Cents>)>>>;

/// Whether a name of ten letters has no room beside an amount of five figures in a row of a list. A recycled row cannot
/// wrap by itself: its height is given before it is laid out.
fn stacks_amounts(viewport: Viewport, theme: Theme) -> bool {
    stacks(Fit::of(viewport).within_padding(theme.m), theme, "ten lettrs", "-$1,234.56")
}

/// How high a [`transaction_cell`] is. A recycled list has to know before a row is laid out, and a row grows with the
/// type in it: two lines, or four where the amount goes below a name that may take two.
#[must_use]
pub fn transaction_cell_height(viewport: Viewport, theme: Theme) -> f32 {
    let lines = if stacks_amounts(viewport, theme) { 94.0 } else { 48.0 };
    16.0 + lines * viewport.font_scale.max(1.0)
}

/// How wide a line beside the badge is in a [`transaction_cell`].
fn room_in_cell(viewport: Viewport, theme: Theme) -> f32 {
    viewport.usable_width() - 40.0 - theme.m - 2.0 * theme.l
}

/// The amount of the transaction that is in a recycled row now, and the balance after it.
fn amount_in_cell(cx: &mut UiContext<'_>, row: Row, app: App) {
    let (theme, unit) = (app.theme, app.currency());
    let after = unit.clone();
    // Under the name it has the line beside the badge, and no amount of this size may be cut there.
    let style = fixed_place(TextStyle::body(theme).weight(600).tabular(), "-$12,345.67", room_in_cell(cx.viewport(), theme));
    cx.reactive_text(move || row.get().map_or_else(String::new, |row| signed_money(row.0.amount, &unit)))
        .text_style(style)
        .max_lines(1)
        .reactive(move |patch| {
            let Some(row) = row.get() else { return };
            patch.set_text_color(if row.0.amount > 0 { theme.success } else { theme.ink });
        });
    cx.reactive_text(move || row.get().and_then(|row| row.1).map_or_else(String::new, |held| money(held, &after)))
        .text_style(TextStyle::caption(theme).color(theme.ink_secondary).tabular())
        .max_lines(1)
        .reactive(move |patch| patch.set_hidden(row.get().is_none_or(|row| row.1.is_none())));
}

/// One row of a **virtualized** transactions list.
///
/// A recycled cell is built once and then reused for whatever row scrolls into it, so every part of this one is written from
/// `row` inside a `reactive` closure rather than from a borrowed [`Transaction`]. [`transaction_row`] is the plain version, for
/// the short lists.
///
/// Where one of them is `shown` beside the list, a tap shows another one there. Otherwise it opens the screen of its own.
pub fn transaction_cell<'a>(cx: &'a mut UiContext<'_>, row: Row, app: App, shown: Option<Signal<Option<u32>>>) -> NodeBuilder<'a> {
    let theme = app.theme;
    let is_stacked = stacks_amounts(cx.viewport(), theme);
    // The row fills the height the list gives it. Real type is lower than what the list reckons with.
    let height = transaction_cell_height(cx.viewport(), theme);
    let start = 40.0 + theme.l + theme.m;
    let under = if cx.viewport().direction.is_rtl() { Insets { right: start, ..Insets::ZERO } } else { Insets { left: start, ..Insets::ZERO } };

    cx.zstack(move |cx| {
        cx.hstack(move |cx| {
            cx.zstack(move |cx| {
                Icon::system(Category::Groceries.symbol(), 18.0, theme.ink).mount(cx).reactive(move |patch| {
                    let Some(row) = row.get() else { return };
                    let symbol = format!("{}{}", scion::scion_ui::icon::SYSTEM_SYMBOL_PREFIX, row.0.category.symbol());
                    patch.set_image(ImageSource::Asset(symbol), ContentMode::Contain);
                    patch.set_text_color(row.0.category.color());
                });
            })
            .width(Dimension::Px(40.0))
            .height(Dimension::Px(40.0))
            .flex_shrink(0.0)
            .justify_content(Justify::Center)
            .align_items(Align::Center)
            .corner_radius(20.0)
            .reactive(move |patch| {
                let Some(row) = row.get() else { return };
                patch.set_background_color(theme.tint_on_surface(row.0.category.color(), 0x24));
            });
            cx.vstack(move |cx| {
                // The row shows one name after another, so its type is for a word of eleven letters and not for the one it has now.
                let name = TextStyle::body(theme).weight(600);
                let name = if is_stacked { fixed_place(name, "Electronics", room_in_cell(cx.viewport(), theme)) } else { name };
                cx.reactive_text(move || row.get().map_or_else(String::new, |row| row.0.merchant.clone()))
                    .text_style(name)
                    .max_lines(if is_stacked { 2 } else { 1 });
                cx.reactive_text(move || {
                    row.get().map_or_else(String::new, |row| {
                        let state = if row.0.cleared { "" } else { " \u{b7} pending" };
                        format!("{} \u{b7} {}{state}", short_date(row.0.date), row.0.category.label())
                    })
                })
                .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
                .max_lines(1);
                if is_stacked {
                    amount_in_cell(cx, row, app);
                }
            })
            .gap(2.0)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
            if !is_stacked {
                cx.vstack(move |cx| amount_in_cell(cx, row, app)).gap(2.0).align_items(Align::End);
            }
        })
        .gap(theme.m)
        .align_items(Align::Center)
        .padding(Theme::inset_vh(theme.s, theme.l))
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
        // The line under the row, from where the words begin.
        cx.view(|_| {})
            .height(Dimension::Px(theme.hairline_width))
            .align_self(Align::End)
            .margin(under)
            .background(theme.hairline);
    })
    .width(Dimension::Percent(100.0))
    .height(Dimension::Px(height))
    // Spoken as one item, "Tesco, 12 Dec, Groceries, -24.10", from the texts above and not from a label set once. A recycled
    // cell is built for one row and then reused for whichever row scrolls into it, so a fixed label would name the wrong
    // transaction from the second screenful on. Joining live descendant text is the only form of this that survives recycling.
    .a11y_group()
    .a11y_role(A11yRole::Button)
    .interactive_press()
    .reactive(move |patch| {
        let Some(shown) = shown else { return };
        let is_shown = row.get().is_some_and(|row| shown.get() == Some(row.0.id));
        patch.set_a11y_state(A11yState::selected(is_shown));
        patch.set_background_color(if is_shown { theme.tint_on_surface(theme.accent, 0x24) } else { theme.transparent });
    })
    .on_tap(move || {
        let Some(row) = row.get_untracked() else { return };
        match shown {
            Some(shown) => shown.set(Some(row.0.id)),
            None => app.router.push(Route::Transaction(row.0.id)),
        }
    })
}

/// The last four digits of an account that has some. Cash has none, and older ledgers have a dash there.
#[must_use]
pub fn digits_of(account: &crate::data::Account) -> &str {
    if account.last4.len() == 4 && account.last4.bytes().all(|b| b.is_ascii_digit()) { &account.last4 } else { "" }
}

/// What a field for an amount asks of what is typed in it.
pub fn amount_rules(needed: Option<&str>, currency: &str) -> Vec<Rule> {
    let mut rules: Vec<Rule> = needed.map(Rule::required).into_iter().collect();
    rules.push(Rule::custom(crate::format::is_money, format!("Digits only, such as {}", crate::format::edit_money(123_450, currency))));
    if !crate::domain::money::has_cents(currency) {
        let is_whole = |typed: &str| crate::format::read_money(typed).is_some_and(|amount| amount % 100 == 0);
        rules.push(Rule::custom(is_whole, "This currency has nothing smaller than one"));
    }
    rules
}

/// [`amount_rules`] for an amount that has to be more than nothing.
pub fn some_amount(needed: &str, currency: &str) -> Vec<Rule> {
    let mut rules = amount_rules(Some(needed), currency);
    rules.push(Rule::custom(|typed| crate::format::read_money(typed).is_some_and(|cents| cents > 0), "More than nothing"));
    rules
}

/// A row of the accounts list: tint stripe, name, last four, balance.
pub fn account_row(cx: &mut UiContext<'_>, account: &crate::data::Account, app: App) {
    let theme = app.theme;
    let currency = app.currency();
    let (id, name, kind, last4, balance) =
        (account.id, account.name.clone(), account.kind, digits_of(account).to_string(), account.balance);
    let color = tint(account.tint, theme);
    let label = format!("{name}, {}", money(balance, &currency));
    let stacked = stacks_amounts(cx.viewport(), theme);
    amount_row(
        cx,
        theme,
        stacked,
        move |cx| {
            cx.zstack(move |cx| {
                Icon::system(kind.symbol(), 20.0, color).mount(cx);
            })
            .width(Dimension::Px(40.0))
            .height(Dimension::Px(40.0))
            .justify_content(Justify::Center)
            .align_items(Align::Center)
            .corner_radius(12.0)
            .background(theme.tint_on_surface(color, 0x22));
        },
        move |cx| {
            cx.text(name).text_style(TextStyle::body(theme).weight(600)).max_lines(1);
            let under = if last4.is_empty() { kind.label().to_string() } else { format!("•••• {last4}") };
            cx.text(under).text_style(TextStyle::caption(theme).color(theme.ink_secondary));
        },
        move |cx| {
            cx.text(money(balance, &currency))
                .text_style(TextStyle::body(theme).weight(700).tabular().color(if balance < 0 { theme.danger } else { theme.ink }))
                .max_lines(1);
        },
    )
    .padding(Theme::inset_vh(theme.s, theme.m))
    .min_height(Dimension::Px(64.0))
    .width(Dimension::Percent(100.0))
    .a11y_label(label)
    .a11y_role(A11yRole::Button)
    .interactive_press()
    .on_tap(move || app.router.push(Route::Account(id)));
}

/// A day as the leaf of a calendar: its month, small, over its number.
pub fn date_tile(cx: &mut UiContext<'_>, day: Day, theme: Theme) {
    // A leaf does not grow with the type, so both stop where they fill it.
    let month = fixed_place(TextStyle::caption(theme).size(10.0).weight(700).color(theme.danger), "MMM", 34.0);
    let number = fixed_place(TextStyle::body(theme).size(17.0).weight(700).tabular(), "00", 24.0);
    cx.vstack(move |cx| {
        cx.text(Day::month_short(day.month).to_uppercase()).text_style(month).max_lines(1);
        cx.text(day.day.to_string()).text_style(number).max_lines(1);
    })
    .align_items(Align::Center)
    .justify_content(Justify::Center)
    .width(Dimension::Px(40.0))
    .height(Dimension::Px(44.0))
    .flex_shrink(0.0)
    .corner_radius(11.0)
    .background(theme.chip_bg)
    .a11y_hidden(true);
}

/// The bar under a budget: how much of the limit is gone, amber when the month is ahead of it,
/// red when it is over. A tick on it says where the month is, so that ahead and behind can be seen.
pub fn budget_bar(cx: &mut UiContext<'_>, standing: Standing, theme: Theme) {
    let color = match standing.verdict() {
        Verdict::Over => theme.danger,
        Verdict::Fast => theme.warning,
        Verdict::Fine => theme.success,
    };
    let expected = standing.expected.clamp(0.0, 1.0);
    cx.zstack(move |cx| {
        cx.view(|_| {})
            .width(Dimension::Percent(100.0))
            .height(Dimension::Px(8.0))
            .corner_radius(4.0)
            .background(theme.chip_bg);
        cx.view(|_| {})
            .width(Dimension::Percent(standing.ratio().clamp(0.0, 1.0) * 100.0))
            .height(Dimension::Px(8.0))
            .corner_radius(4.0)
            .background(color);
        if expected > 0.02 && expected < 0.98 {
            cx.hstack(move |cx| {
                cx.view(|_| {}).width(Dimension::Percent(expected * 100.0));
                cx.view(|_| {}).width(Dimension::Px(2.0)).height(Dimension::Px(14.0)).corner_radius(1.0).background(theme.ink);
            })
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0));
        }
    })
    .width(Dimension::Percent(100.0))
    .height(Dimension::Px(14.0))
    .align_items(Align::Center)
    .justify_content(Justify::Start);
}

/// A screen that has nothing to show yet, with the thing to do about it.
pub fn nothing_here(cx: &mut UiContext<'_>, symbol: &str, title: &str, body: &str, theme: Theme) {
    empty_state(cx, symbol, title, body, theme, |_| {});
}

/// The same, with the one thing there is to do about it.
pub fn begin_here(
    cx: &mut UiContext<'_>,
    (symbol, title, body): (&str, &str, &str),
    theme: Theme,
    (label, act): (&str, impl Fn() + 'static),
) {
    empty_state(cx, symbol, title, body, theme, move |cx| {
        button(cx, label, ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .max_width(Dimension::Px(420.0))
            .margin(Insets { top: theme.s, ..Insets::ZERO })
            .on_tap(act);
    });
}
