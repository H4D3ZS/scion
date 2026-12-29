use scion::prelude::*;

const UNDO_MS: u64 = 5000;
const PLANTS: [&str; 3] = ["Fern", "Basil", "Aloe"];

struct Shelf {
    here: [bool; 3],
    /// The plant the dialog asks about.
    asked: usize,
    /// The plant that `undo` brings back.
    removed: Option<usize>,
    /// Number of removals, so that the time of an earlier one is ignored.
    removals: u32,
}

enum Action {
    Ask(usize),
    Remove,
    Undo,
    Expire(u32),
}

struct Plants;

impl Bloc for Plants {
    type State = Shelf;
    type Event = Action;

    fn reduce(state: &mut Shelf, action: Action) -> Effect<Action> {
        match action {
            Action::Ask(plant) => state.asked = plant,
            Action::Remove => {
                state.here[state.asked] = false;
                state.removed = Some(state.asked);
                state.removals += 1;
                return Effect::delay(UNDO_MS, Action::Expire(state.removals));
            }
            Action::Undo => {
                if let Some(plant) = state.removed.take() {
                    state.here = [true; 3];
                    state.asked = plant;
                }
            }
            Action::Expire(removal) => {
                if removal == state.removals {
                    state.removed = None;
                }
            }
        }
        Effect::none()
    }
}

/// The plant list.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let shelf = cx.create_store::<Plants>(Shelf { here: [true; 3], asked: 0, removed: None, removals: 0 });
    let here = shelf.select(|s| s.here);
    let asked = shelf.select(|s| s.asked);
    let removed = shelf.select(|s| s.removed);
    let asking = cx.use_state(false);
    cx.vstack(move |cx| {
        app_bar(cx, "My plants", theme);
        cx.hstack(move |cx| {
            cx.reactive_text(move || removed.get().map(|plant| format!("{} removed", PLANTS[plant])).unwrap_or_default())
                .text_style(TextStyle::body(theme))
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
            button(cx, "Undo", ButtonVariant::Secondary, theme)
                .test_id("undo")
                .width(Dimension::Auto)
                .on_tap(move || shelf.dispatch(Action::Undo));
        })
        .align_items(Align::Center)
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(removed.get().is_none()));
        cx.text("No plants left")
            .text_style(TextStyle::body(theme))
            .reactive(move |patch| patch.set_hidden(here.get().contains(&true)));
        for (plant, name) in PLANTS.into_iter().enumerate() {
            cx.hstack(move |cx| {
                cx.text(name).text_style(TextStyle::body(theme)).flex_grow(1.0).min_width(Dimension::Px(0.0));
                button(cx, "Remove", ButtonVariant::Ghost, theme)
                    .a11y_label(format!("Remove {name}"))
                    .width(Dimension::Auto)
                    .on_tap(move || {
                        shelf.dispatch(Action::Ask(plant));
                        asking.set(true);
                    });
            })
            .align_items(Align::Center)
            .gap(theme.m)
            .width(Dimension::Percent(100.0))
            .reactive(move |patch| patch.set_hidden(!here.get()[plant]));
        }
        Modal::new(theme).mount(cx, asking, move |cx| {
            cx.reactive_text(move || format!("Remove {}?", PLANTS[asked.get()])).text_style(TextStyle::title(theme));
            button(cx, "Keep it", ButtonVariant::Secondary, theme).test_id("keep").on_tap(move || asking.set(false));
            button(cx, "Remove", ButtonVariant::Destructive, theme).test_id("confirm-remove").on_tap(move || {
                asking.set(false);
                shelf.dispatch(Action::Remove);
            });
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
