//! The pieces this app builds out of the framework's components: a transaction row, a category
//! circle, a section heading, and the handle every screen is given.
//!
//! Nothing here reimplements a Scion component. Each one is an arrangement of them with this
//! application's data in it.

use std::rc::Rc;

use scion::prelude::*;

use crate::data::{Category, Cents, Day, Transaction};
use crate::domain::budget::{Standing, Verdict};
use crate::domain::search::Filter;
use crate::format::{initials, money, short_date, signed_money};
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
    /// The transaction that stands beside the ledger on a wide window.
    pub chosen: Signal<Option<u32>>,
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

    /// Says so if the last change is not on the disk, and whether it did.
    pub fn warn_if_unsaved(&self) -> bool {
        let fault = self.store.unsaved();
        if let Some(fault) = &fault {
            self.toasts.show(StatusKind::Danger, fault.title());
        }
        fault.is_some()
    }
}

/// The optional `(label, on_tap)` a section heading shows on its right.
pub type HeadingAction<'a> = (&'a str, Box<dyn Fn()>);

/// A heading over a group, with an optional action on the right.
pub fn section_heading(cx: &mut UiContext<'_>, title: &str, theme: Theme, action: Option<HeadingAction<'_>>) {
    let title = title.to_string();
    let has_action = action.is_some();
    cx.hstack(move |cx| {
        cx.text(title)
            .text_style(TextStyle::label(theme).color(theme.ink_secondary).letter_spacing(0.06))
            .flex_grow(1.0);
        if let Some((label, on_tap)) = action {
            link_button(cx, label, theme).on_tap(on_tap);
        }
    })
    .flex_wrap(true)
    .align_items(Align::Center)
    // The 44 points of the action reach into the gaps, so the air around every heading is the same.
    .margin(Insets::symmetric(if has_action { -theme.s } else { 0.0 }, 0.0))
    .width(Dimension::Percent(100.0));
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
    .background(theme.tint_on_surface(category.color(), 0x24))
    .border(theme.hairline_width, theme.tint_on_surface(category.color(), 0x44));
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
            cx.text(merchant).text_style(TextStyle::body(theme).weight(600)).max_lines(1);
            cx.text(subtitle).text_style(TextStyle::caption(theme).color(theme.ink_secondary)).max_lines(1);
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
    .corner_radius(theme.radius_card)
    .a11y_label(name)
    .a11y_role(A11yRole::Button)
    .interactive_press()
    .on_tap(move || app.router.push(Route::Transaction(id)));
}

/// The rows a virtualized list is reading. A signal, because everything drawn from them has to be
/// told when the filter changes them.
pub type Rows = Signal<Rc<Vec<Transaction>>>;

/// Whether a name of ten letters has no room beside an amount of five figures in a row of a list. A recycled row cannot
/// wrap by itself: its height is given before it is laid out.
fn stacks_amounts(viewport: Viewport, theme: Theme) -> bool {
    stacks(Fit::of(viewport).within_padding(theme.m), theme, "ten lettrs", "-$1,234.56")
}

/// How high a [`transaction_cell`] is. A recycled list has to know before a row is laid out, and a row grows with the
/// type in it: two lines, or three where the amount goes below the name.
#[must_use]
pub fn transaction_cell_height(viewport: Viewport, theme: Theme) -> f32 {
    let lines = if stacks_amounts(viewport, theme) { 72.0 } else { 48.0 };
    16.0 + lines * viewport.font_scale.max(1.0)
}

/// The amount of the transaction that is in a recycled row now.
fn amount_in_cell(cx: &mut UiContext<'_>, index: Signal<usize>, rows: Rows, app: App) {
    let (theme, unit) = (app.theme, app.currency());
    let row = move || rows.with(|rows| rows.get(index.get()).cloned());
    cx.reactive_text(move || row().map_or_else(String::new, |t| signed_money(t.amount, &unit)))
        .text_style(TextStyle::body(theme).weight(700).tabular())
        .max_lines(1)
        .reactive(move |patch| {
            let Some(t) = row() else { return };
            patch.set_text_color(if t.amount > 0 { theme.success } else { theme.ink });
        });
}

/// One row of a **virtualized** transactions list.
///
/// A recycled cell is built once and then reused for whatever row scrolls into it, so every part
/// of this one is written from `index` inside a `reactive` closure rather than from a borrowed
/// [`Transaction`]. [`transaction_row`] is the plain version, for the short lists.
///
/// Where one of them is `shown` beside the list, a tap shows another one there. Otherwise it opens the screen of its own.
pub fn transaction_cell(cx: &mut UiContext<'_>, index: Signal<usize>, rows: Rows, app: App, shown: Option<Signal<Option<u32>>>) {
    let theme = app.theme;
    let row = move |i: usize| rows.with(|rows| rows.get(i).cloned());
    let is_stacked = stacks_amounts(cx.viewport(), theme);
    // The card fills the height the list gives it. Real type is lower than what the list reckons with.
    let height = transaction_cell_height(cx.viewport(), theme);

    cx.hstack(move |cx| {
        cx.zstack(move |cx| {
            Icon::system(Category::Groceries.symbol(), 18.0, theme.ink).mount(cx).reactive(move |patch| {
                let Some(t) = row(index.get()) else { return };
                patch.set_image(
                    ImageSource::Asset(format!(
                        "{}{}",
                        scion::scion_ui::icon::SYSTEM_SYMBOL_PREFIX,
                        t.category.symbol()
                    )),
                    ContentMode::Contain,
                );
                patch.set_text_color(t.category.color());
            });
        })
        .width(Dimension::Px(40.0))
        .height(Dimension::Px(40.0))
        .justify_content(Justify::Center)
        .align_items(Align::Center)
        .corner_radius(20.0)
        .reactive(move |patch| {
            let Some(t) = row(index.get()) else { return };
            patch.set_background_color(theme.tint_on_surface(t.category.color(), 0x24));
        });
        cx.vstack(move |cx| {
            cx.reactive_text(move || row(index.get()).map_or_else(String::new, |t| t.merchant))
                .text_style(TextStyle::body(theme).weight(600))
                .max_lines(1);
            cx.reactive_text(move || {
                row(index.get())
                    .map_or_else(String::new, |t| format!("{} · {}", t.category.label(), short_date(t.date)))
            })
            .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
            .max_lines(1);
            if is_stacked {
                amount_in_cell(cx, index, rows, app);
            }
        })
        .gap(2.0)
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
        if !is_stacked {
            amount_in_cell(cx, index, rows, app);
        }
    })
    .gap(theme.m)
    .align_items(Align::Center)
    .padding(Theme::inset_vh(theme.s, theme.m))
    .min_height(Dimension::Px(height))
    .width(Dimension::Percent(100.0))
    .corner_radius(theme.radius_card)
    // Spoken as one item — "Tesco, Groceries · 12 Dec, -24.10" — from the three texts above, not
    // from a label set once. A recycled cell is built for one row and then reused for whichever row
    // scrolls into it, so a fixed label would name the wrong transaction from the second screenful
    // on. Joining live descendant text is the only form of this that survives recycling.
    .a11y_group()
    .a11y_role(A11yRole::Button)
    .interactive_press()
    .reactive(move |patch| {
        let Some(shown) = shown else { return };
        let is_shown = row(index.get()).is_some_and(|t| shown.get() == Some(t.id));
        patch.set_a11y_state(A11yState::selected(is_shown));
        patch.set_background_color(if is_shown { theme.accent_soft } else { theme.transparent });
    })
    .on_tap(move || {
        let Some(t) = row(index.get_untracked()) else { return };
        match shown {
            Some(shown) => shown.set(Some(t.id)),
            None => app.router.push(Route::Transaction(t.id)),
        }
    });
}

/// A row of the accounts list: tint stripe, name, last four, balance.
pub fn account_row(cx: &mut UiContext<'_>, account: &crate::data::Account, app: App) {
    let theme = app.theme;
    let currency = app.currency();
    let (id, name, kind, last4, balance) =
        (account.id, account.name.clone(), account.kind, account.last4.clone(), account.balance);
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
            .width(Dimension::Px(44.0))
            .height(Dimension::Px(44.0))
            .justify_content(Justify::Center)
            .align_items(Align::Center)
            .corner_radius(14.0)
            .background(theme.tint_on_surface(color, 0x22));
        },
        move |cx| {
            cx.text(name).text_style(TextStyle::body(theme).weight(600)).max_lines(1);
            cx.text(format!("•••• {last4}")).text_style(TextStyle::caption(theme).color(theme.ink_secondary));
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

/// The bar under a budget: how much of the limit is gone, amber when the month is ahead of it,
/// red when it is over.
pub fn budget_bar(cx: &mut UiContext<'_>, standing: Standing, theme: Theme) {
    let color = match standing.verdict() {
        Verdict::Over => theme.danger,
        Verdict::Fast => theme.warning,
        Verdict::Fine => theme.success,
    };
    cx.zstack(move |cx| {
        cx.view(|_| {})
            .width(Dimension::Percent(standing.ratio().clamp(0.0, 1.0) * 100.0))
            .height(Dimension::Px(8.0))
            .corner_radius(4.0)
            .background(color);
    })
    .width(Dimension::Percent(100.0))
    .height(Dimension::Px(8.0))
    .corner_radius(4.0)
    .justify_content(Justify::Start)
    .background(theme.chip_bg);
}

/// The circle with a merchant's initials in it, for a list that has no category to show.
pub fn merchant_badge(cx: &mut UiContext<'_>, name: &str, size: f32, theme: Theme) {
    avatar(cx, initials(name), size, theme);
}

/// A screen that has nothing to show yet, with the thing to do about it.
pub fn nothing_here(cx: &mut UiContext<'_>, symbol: &str, title: &str, body: &str, theme: Theme) {
    empty_state(cx, symbol, title, body, theme, |_| {});
}
