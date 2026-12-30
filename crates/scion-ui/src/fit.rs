//! Whether texts fit beside each other (`scion_ui::fit`).
//!
//! Most rows need nothing from here: in a row with `.flex_wrap(true)` the layout itself measures the words with the
//! platform's text engine, and what does not fit goes to the next line. [`Fit`] is for what has to be decided while the
//! tree is built, because the two forms are not the same nodes: a segmented control with a sliding thumb or a group in
//! several lines, buttons beside or below each other, the height of a recycled row.
//!
//! The tree is built again when the width or the text size changes, so the answer stays right.

use std::cell::Cell;

use scion_core::{Align, Dimension, Insets, NodeBuilder, UiContext, Viewport};

use crate::responsive::{LARGE_TYPE, PageScaffold, page_gutter};
use crate::theme::Theme;
use crate::typography::TextStyle;

/// How wide a letter is at most on average, as a fraction of the font size. The system fonts draw a word narrower than this, so
/// a text that fits by this reckoning fits on the screen. `scion verify` measures with the same numbers.
const LETTER: f32 = 0.6;
/// The same for bold type, from a weight of 600.
const BOLD_LETTER: f32 = 0.63;
/// Scripts that are written in squares, from Hangul Jamo on.
const FIRST_SQUARE: char = '\u{1100}';
/// Letters that alone are much wider than the others: "We", "100%".
const WIDE: [char; 5] = ['M', 'W', 'm', 'w', '%'];
const WIDE_LETTER: f32 = 1.0;
/// A bold digit of one width. Apple draws "100%" at 3.07 times the font size.
const BOLD_DIGIT: f32 = 0.71;

thread_local! {
    /// The width [`in_room`] was told, while its children are built.
    static ROOM: Cell<Option<f32>> = const { Cell::new(None) };
}

/// Builds `children` knowing that they have `room` points beside each other, and not a page of their own: a pane, a column, a
/// cell of a grid. [`Fit::of`] reckons with it. [`two_columns`], `MasterDetail` and `ResponsiveGrid` say it for you.
///
/// What a `cx.dynamic` in there builds again later is built outside of this call, so say it again inside.
pub fn in_room<R>(cx: &mut UiContext<'_>, room: f32, children: impl FnOnce(&mut UiContext<'_>) -> R) -> R {
    let outer = ROOM.with(|cell| cell.replace(Some(room.max(0.0))));
    let built = children(cx);
    ROOM.with(|cell| cell.set(outer));
    built
}

fn column(cx: &mut UiContext<'_>, room: f32, theme: Theme, body: impl FnOnce(&mut UiContext<'_>)) {
    cx.vstack(|cx| in_room(cx, room, body)).gap(theme.m).flex_grow(1.0).min_width(Dimension::Px(0.0));
}

/// How many letters a line of a column holds at least. A column of fewer is hard to read, so there is one column instead.
const COLUMN_LETTERS: f32 = 28.0;

/// `first` and `second` beside each other on a tablet or an unfolded phone, and `second` below `first` where one of the two
/// columns would hold less than about 28 letters in a line. So large type on a tablet is one column again.
///
/// ```
/// # use scion_ui::prelude::*;
/// # fn page(cx: &mut UiContext<'_>, theme: Theme) {
/// PageScaffold::new(theme).mount(cx, |cx| {
///     two_columns(
///         cx,
///         theme,
///         |cx| { stat_tile(cx, "Net worth", "$48.2k", theme); },
///         |cx| { list_row(cx, "tray", "Activity", theme); },
///     );
/// });
/// # }
/// ```
pub fn two_columns<'a>(
    cx: &'a mut UiContext<'_>,
    theme: Theme,
    first: impl FnOnce(&mut UiContext<'_>),
    second: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    let fit = Fit::of(cx.viewport());
    let half = (fit.room() - theme.l) / 2.0;
    if !fit.has_two_columns(theme) {
        // One column in the other: the gap of the page goes on between the two halves.
        return cx
            .vstack(|cx| {
                first(cx);
                second(cx);
            })
            .gap(theme.m)
            .width(Dimension::Percent(100.0))
            .min_width(Dimension::Px(0.0));
    }
    cx.hstack(move |cx| {
        column(cx, half, theme, first);
        column(cx, half, theme, second);
    })
    .gap(theme.l)
    .align_items(Align::Start)
    .width(Dimension::Percent(100.0))
    .min_width(Dimension::Px(0.0))
}

/// Answers whether texts fit beside each other, in the text size and the width in force.
///
/// ```
/// # use scion_ui::prelude::*;
/// # fn actions(cx: &mut UiContext<'_>, theme: Theme) {
/// let fit = Fit::of(cx.viewport());
/// let label = TextStyle::body(theme).weight(700);
/// let half = fit.line("Recategorize", label) + 2.0 * theme.l;
/// // Beside each other while the longer one fits in half of the row, below each other after that.
/// row_or_column(cx, fit.beside(theme.s, &[half, half]), theme.s, |cx| {
///     button(cx, "Edit", ButtonVariant::Secondary, theme);
///     button(cx, "Recategorize", ButtonVariant::Secondary, theme);
/// });
/// # }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    viewport: Viewport,
    room: f32,
}

impl Fit {
    /// Reckons with the width a [`PageScaffold`] leaves between its margins, or with what [`in_room`] said.
    #[must_use]
    pub fn of(viewport: Viewport) -> Self {
        if let Some(room) = ROOM.with(Cell::get) {
            return Self { viewport, room };
        }
        let widest = viewport.usable_width().min(PageScaffold::DEFAULT_MAX_WIDTH);
        Self { viewport, room: (widest - 2.0 * page_gutter(viewport.width, viewport.font_scale)).max(0.0) }
    }

    /// The same inside a [`card`](crate::components::card) of `theme`.
    #[must_use]
    pub fn in_card(self, theme: Theme) -> Self {
        self.within_padding(card_inset(self.viewport, theme))
    }

    /// The same inside a padding of `inset` points on each side.
    #[must_use]
    pub fn within_padding(self, inset: f32) -> Self {
        self.within(self.room - 2.0 * inset)
    }

    /// Reckons with `room` points instead, such as the width of one pane of two.
    #[must_use]
    pub const fn within(mut self, room: f32) -> Self {
        self.room = room.max(0.0);
        self
    }

    /// What the page keeps free on each side of the room; 0 where [`in_room`] said how much there is.
    #[must_use]
    pub fn margin(self) -> f32 {
        if ROOM.with(Cell::get).is_some() { 0.0 } else { page_gutter(self.viewport.width, self.viewport.font_scale) }
    }

    /// How high `text` is when it wraps in the room, in `most` lines at most. For a picture or a recycled row whose height has to be
    /// known before it is laid out. Rather too high than too low.
    #[must_use]
    pub fn height(self, text: &str, style: TextStyle, most: u16) -> f32 {
        let size = style.fluid.map_or(style.size, |fluid| fluid.resolve(&self.viewport));
        let size = size * style.traits().effective_font_scale(self.viewport.font_scale);
        // A line ends before the word that does not fit, so it is not full.
        let lines = (1.12 * self.line(text, style) / self.room.max(1.0)).ceil().clamp(1.0, f32::from(most.max(1)));
        lines * size * style.line_height.unwrap_or(1.3)
    }

    /// The width it reckons with.
    #[must_use]
    pub const fn room(self) -> f32 {
        self.room
    }

    /// Whether [`two_columns`] stand beside each other here.
    #[must_use]
    pub fn has_two_columns(self, theme: Theme) -> bool {
        let line = COLUMN_LETTERS * LETTER * theme.body * self.viewport.font_scale;
        let column = line + 2.0 * card_inset(self.viewport, theme);
        self.beside(theme.l, &[column, column])
    }

    /// How wide `text` is in one line. Rather too wide than too narrow.
    #[must_use]
    pub fn line(self, text: &str, style: TextStyle) -> f32 {
        let size = style.fluid.map_or(style.size, |fluid| fluid.resolve(&self.viewport));
        width_at(text, style, size * style.traits().effective_font_scale(self.viewport.font_scale))
    }

    /// How wide the longest word of `text` is: the least `text` can be given.
    #[must_use]
    pub fn word(self, text: &str, style: TextStyle) -> f32 {
        scion_layout::unbroken(text).map(|piece| self.line(piece, style)).fold(0.0, f32::max)
    }

    /// Whether `widths` fit beside each other, with `gap` between them.
    #[must_use]
    pub fn beside(self, gap: f32, widths: &[f32]) -> bool {
        let gaps = gap * widths.len().saturating_sub(1) as f32;
        widths.iter().sum::<f32>() + gaps <= self.room
    }
}

/// `style`, growing with the type size only as far as `widest` still fits in `width` points.
///
/// Only for a text whose place is fixed by what it belongs to and cannot grow or move: a day in the seven columns of a
/// month, a figure in a ring, the label of a tick on an axis. Everywhere else give the text another place, not less size.
#[must_use]
pub fn fixed_place(style: TextStyle, widest: &str, width: f32) -> TextStyle {
    let natural = width_at(widest, style, style.size).max(1.0);
    let fits = (width / natural).clamp(1.0, 4.0);
    style.max_scale(style.max_scale.map_or(fits, |own| own.min(fits)))
}

/// The padding of a card. It gives way to words where the type is very large.
pub(crate) fn card_inset(viewport: Viewport, theme: Theme) -> f32 {
    if viewport.font_scale < LARGE_TYPE { theme.l } else { theme.m }
}

fn width_at(text: &str, style: TextStyle, size: f32) -> f32 {
    let letter = if style.weight >= 600 { BOLD_LETTER } else { LETTER };
    let few = text.chars().count() <= 5;
    let em: f32 = text.chars().map(|c| style.letter_spacing + match c {
        FIRST_SQUARE.. => 1.0,
        // In a longer text the narrow letters make up for them.
        _ if few && WIDE.contains(&c) => WIDE_LETTER,
        '0'..='9' if few && style.tabular && style.weight >= 600 => BOLD_DIGIT,
        _ => letter,
    }).sum();
    (em * size).ceil()
}

/// `style` for a title, growing with the type until its longest word fills the width there is. Every other word goes to the next
/// line; this one could only be broken.
#[must_use]
pub fn title_that_fits(viewport: Viewport, style: TextStyle, title: &str) -> TextStyle {
    let wide = |piece: &str| width_at(piece, style, style.size);
    let widest = scion_layout::unbroken(title).max_by(|a, b| wide(a).total_cmp(&wide(b))).unwrap_or("");
    fixed_place(style, widest, Fit::of(viewport).room())
}

/// `strip`, a view that scrolls sideways, from one edge of the window to the other, with its first child in line with the page.
/// `margin` is [`Fit::margin`]; inside a card or a column of two it is 0 and changes nothing.
pub fn edge_to_edge(strip: NodeBuilder<'_>, margin: f32) -> NodeBuilder<'_> {
    strip
        .width(Dimension::Auto)
        .align_self(Align::Stretch)
        .margin(Insets::symmetric(0.0, -margin))
        .padding(Insets::symmetric(0.0, margin))
}

/// `children` in a row where `beside` is true, and otherwise in a column, in the same order. For buttons that are 100% wide,
/// as [`button`](crate::components::button) is: they share the row evenly, and each fills a line of the column.
pub fn row_or_column<'a>(
    cx: &'a mut UiContext<'_>,
    beside: bool,
    gap: f32,
    children: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    let node = if beside { cx.hstack(children) } else { cx.vstack(children) };
    node.gap(gap).width(Dimension::Percent(100.0)).min_width(Dimension::Px(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(width: f32, font_scale: f32) -> Fit {
        Fit::of(Viewport { width, font_scale, ..Viewport::default() })
    }

    #[test]
    fn a_small_phone_and_a_large_type_are_the_same_question() {
        let style = TextStyle::body(Theme::light());
        let fits = |fit: Fit| fit.beside(8.0, &[fit.line("Investments", style), fit.line("$12,345.67", style)]);
        assert!(fits(at(393.0, 1.0)) && fits(at(320.0, 1.0)));
        assert!(!fits(at(320.0, 1.5)) && !fits(at(393.0, 2.0)));
        assert!(fits(at(834.0, 2.0)), "a tablet has the room at any size");
    }

    #[test]
    fn what_stands_in_a_column_reckons_with_the_column() {
        let theme = Theme::light();
        let mut rt = scion_core::Runtime::with_viewport(Viewport { width: 834.0, ..Viewport::default() });
        rt.build(|cx| {
            let page = Fit::of(cx.viewport()).room();
            let (mut left, mut right) = (0.0, 0.0);
            two_columns(cx, theme, |cx| left = Fit::of(cx.viewport()).room(), |cx| right = Fit::of(cx.viewport()).room());
            assert!((left + right + theme.l - page).abs() < 0.1 && (left - right).abs() < 0.1, "{left} {right} of {page}");
            assert!((Fit::of(cx.viewport()).room() - page).abs() < 0.1, "and the page is itself again");
        });
        assert!(at(673.0, 1.0).has_two_columns(theme), "an unfolded phone");
        assert!(!at(430.0, 1.0).has_two_columns(theme) && !at(834.0, 2.0).has_two_columns(theme));
    }

    #[test]
    fn a_title_grows_until_its_longest_word_fills_the_page() {
        let style = TextStyle::label(Theme::light()).size(26.0).weight(700);
        let on = |scale: f32| Viewport { width: 393.0, font_scale: scale, ..Viewport::default() };
        let scale = title_that_fits(on(3.1), style, "New transaction").max_scale.expect("limited");
        assert!((1.75..2.6).contains(&scale), "it grows, and no further than the page is wide: {scale}");
        assert!(title_that_fits(on(3.1), style, "Alerts").max_scale.expect("limited") > 3.0, "a short one as far as any text");
    }

    /// The widths that Apple's text engine gave for these on 30 December 2026, in a ring of 56 points and a column of a month.
    #[test]
    fn a_short_figure_is_not_reckoned_narrower_than_it_is_drawn() {
        let bold = TextStyle::title(Theme::light()).size(13.0).tabular();
        assert!(width_at("100%", bold, 13.0) >= 39.86 && width_at("68%", bold, 13.0) >= 31.08);
        assert!(width_at("100%", bold, 14.17) >= 43.4);
        let day = TextStyle::caption(Theme::light()).weight(700);
        assert!(width_at("We", day, 34.0) > 32.0, "it broke in 32 points");
    }

    #[test]
    fn a_word_is_the_longest_and_no_wider_than_its_line() {
        let (fit, style) = (at(393.0, 1.0), TextStyle::body(Theme::light()));
        assert!((fit.word("Old Chefchaouen", style) - fit.line("Chefchaouen", style)).abs() < f32::EPSILON);
        assert!(fit.word("", style).abs() < f32::EPSILON);
        assert!(fit.line("東京", style) > fit.line("To", style), "a square letter is wider");
    }

    #[test]
    fn a_text_in_a_fixed_place_grows_only_as_far_as_it_has_room() {
        let theme = Theme::light();
        let day = fixed_place(TextStyle::label(theme), "30", 39.0);
        let scale = day.max_scale.expect("limited");
        assert!(scale > 1.5, "it grows: {scale}");
        assert!(width_at("30", day, day.size * scale) <= 40.0);
        let title = TextStyle::headline(theme);
        assert_eq!(fixed_place(title, "A", 900.0).max_scale, title.max_scale, "a role keeps its own limit");
    }
}
