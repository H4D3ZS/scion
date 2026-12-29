use scion::prelude::*;

const SEATS: [&str; 12] = ["A1", "A2", "A3", "A4", "B1", "B2", "B3", "B4", "C1", "C2", "C3", "C4"];

/// What the visitor did, kept as a list of switched seats with a cursor into it.
#[derive(Clone, Default, PartialEq)]
struct Choice {
    switched: Vec<usize>,
    done: usize,
    refused: bool,
}

impl Choice {
    fn holds(&self, seat: usize) -> bool {
        self.switched[..self.done].iter().filter(|&&s| s == seat).count() % 2 == 1
    }

    fn held(&self) -> Vec<usize> {
        (0..SEATS.len()).filter(|&seat| self.holds(seat)).collect()
    }
}

enum Action {
    Tap(usize),
    Undo,
    Redo,
}

struct Picker;

impl Bloc for Picker {
    type State = Choice;
    type Event = Action;

    fn reduce(state: &mut Choice, action: Action) -> Effect<Action> {
        match action {
            Action::Tap(seat) if !state.holds(seat) && state.held().len() >= 4 => state.refused = true,
            Action::Tap(seat) => {
                state.switched.truncate(state.done);
                state.switched.push(seat);
                state.done += 1;
                state.refused = false;
            }
            Action::Undo if state.done > 0 => {
                state.done -= 1;
                state.refused = false;
            }
            Action::Redo if state.done < state.switched.len() => {
                state.done += 1;
                state.refused = false;
            }
            Action::Undo | Action::Redo => {}
        }
        Effect::none()
    }
}

/// Seat choice; taken seats are plain labels and unusable buttons are hidden.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let picker = cx.create_store::<Picker>(Choice::default());
    let held = picker.select(Choice::held);
    let refused = picker.select(|s| s.refused);
    let can_undo = picker.select(|s| s.done > 0);
    let can_redo = picker.select(|s| s.done < s.switched.len());
    cx.vstack(move |cx| {
        app_bar(cx, "Seats", theme);
        for first in [0, 4, 8] {
            cx.hstack(move |cx| {
                for seat in first..first + 4 {
                    if seat == 5 || seat == 6 {
                        cx.text("Taken")
                            .test_id(format!("seat-{}", SEATS[seat]))
                            .text_style(TextStyle::caption(theme))
                            .flex_grow(1.0)
                            .min_width(Dimension::Px(0.0));
                        continue;
                    }
                    button(cx, SEATS[seat], ButtonVariant::Secondary, theme)
                        .test_id(format!("seat-{}", SEATS[seat]))
                        .width(Dimension::Auto)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0))
                        .padding(Theme::inset(theme.xs))
                        .on_tap(move || picker.dispatch(Action::Tap(seat)));
                }
            })
            .align_items(Align::Center)
            .gap(theme.s)
            .width(Dimension::Percent(100.0));
        }
        cx.reactive_text(move || if refused.get() { "You can choose up to 4 seats".to_string() } else { String::new() })
            .text_style(TextStyle::body(theme))
            .reactive(move |patch| patch.set_hidden(!refused.get()));
        cx.reactive_text(move || {
            let names: Vec<&str> = held.get().into_iter().map(|seat| SEATS[seat]).collect();
            if names.is_empty() { "No seats chosen".to_string() } else { names.join(", ") }
        })
        .test_id("chosen")
        .text_style(TextStyle::body(theme));
        cx.reactive_text(move || {
            let sum: i32 = held.get().into_iter().map(|seat| if seat < 8 { 12 } else { 15 }).sum();
            format!("Total ${sum}")
        })
        .test_id("total")
        .text_style(TextStyle::title(theme));
        button(cx, "Undo", ButtonVariant::Secondary, theme)
            .test_id("undo")
            .reactive(move |patch| patch.set_hidden(!can_undo.get()))
            .on_tap(move || picker.dispatch(Action::Undo));
        button(cx, "Redo", ButtonVariant::Secondary, theme)
            .test_id("redo")
            .reactive(move |patch| patch.set_hidden(!can_redo.get()))
            .on_tap(move || picker.dispatch(Action::Redo));
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
