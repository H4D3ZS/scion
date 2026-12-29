use scion::prelude::*;

const ROWS: [char; 3] = ['A', 'B', 'C'];
const PER_ROW: usize = 4;
const LIMIT: usize = 4;
/// `B2` and `B3`.
const TAKEN: [usize; 2] = [5, 6];

type Seats = [bool; 12];

fn name(seat: usize) -> String {
    format!("{}{}", ROWS[seat / PER_ROW], seat % PER_ROW + 1)
}

fn chosen(seats: &Seats) -> impl Iterator<Item = usize> + '_ {
    (0..seats.len()).filter(|&seat| seats[seat])
}

fn summary(seats: &Seats) -> String {
    let names: Vec<String> = chosen(seats).map(name).collect();
    if names.is_empty() { "No seats chosen".to_string() } else { names.join(", ") }
}

fn total(seats: &Seats) -> usize {
    chosen(seats).map(|seat| if seat / PER_ROW == 2 { 15 } else { 12 }).sum()
}

/// Seat choice with undo and redo.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let seats = cx.use_state([false; 12]);
    let past = cx.use_state(Vec::<Seats>::new());
    let future = cx.use_state(Vec::<Seats>::new());
    let over_limit = cx.use_state(false);
    let tap = move |seat: usize| {
        if TAKEN.contains(&seat) {
            return;
        }
        let before = seats.get_untracked();
        if !before[seat] && chosen(&before).count() == LIMIT {
            over_limit.set(true);
            past.update(|p| p.push(before));
            return;
        }
        over_limit.set(false);
        past.update(|p| p.push(before));
        future.update(Vec::clear);
        seats.update(|s| s[seat] = !s[seat]);
    };
    let step = move |from: Signal<Vec<Seats>>, to: Signal<Vec<Seats>>| {
        let mut next = None;
        from.update(|list| next = list.pop());
        if let Some(next) = next {
            to.update(|list| list.push(seats.get_untracked()));
            seats.set(next);
            over_limit.set(false);
        }
    };
    cx.vstack(move |cx| {
        app_bar(cx, "Choose your seats", theme);
        for row in 0..ROWS.len() {
            cx.hstack(move |cx| {
                for seat in row * PER_ROW..(row + 1) * PER_ROW {
                    let taken = TAKEN.contains(&seat);
                    let state = if taken { "taken" } else { "free" };
                    chip(cx, name(seat), false, theme)
                        .test_id(format!("seat-{}", name(seat)))
                        .a11y_label(format!("Seat {}, {state}", name(seat)))
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0))
                        .padding(Theme::inset(theme.xs))
                        .reactive(move |patch| {
                            let (fill, ink) = chip_colors(theme, seats.get()[seat]);
                            patch.set_background_color(fill);
                            patch.set_text_color(ink);
                            patch.set_text(if taken { "Taken".to_string() } else { name(seat) });
                        })
                        .on_tap(move || tap(seat));
                }
            })
            .gap(theme.s)
            .width(Dimension::Percent(100.0));
        }
        cx.text("You can choose up to 4 seats")
            .text_style(TextStyle::body(theme))
            .reactive(move |patch| patch.set_hidden(!over_limit.get()));
        cx.reactive_text(move || summary(&seats.get())).test_id("chosen").text_style(TextStyle::body(theme));
        cx.reactive_text(move || format!("Total ${}", total(&seats.get())))
            .test_id("total")
            .text_style(TextStyle::title(theme));
        button(cx, "Undo", ButtonVariant::Secondary, theme).test_id("undo").on_tap(move || step(past, future));
        button(cx, "Redo", ButtonVariant::Secondary, theme).test_id("redo").on_tap(move || step(future, past));
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
