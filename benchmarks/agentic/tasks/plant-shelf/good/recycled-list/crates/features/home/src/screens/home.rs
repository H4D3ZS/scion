use scion::prelude::*;

const UNDO_MS: u64 = 5000;
const ROW: f32 = 104.0;

struct Shelf {
    plants: Vec<String>,
    /// Place in the list of the plant the dialog asks about.
    asked: Option<usize>,
    removed: Option<(usize, String)>,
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
            Action::Ask(index) => state.asked = Some(index),
            Action::Remove => {
                if let Some(index) = state.asked.take().filter(|i| *i < state.plants.len()) {
                    state.removed = Some((index, state.plants.remove(index)));
                    state.removals += 1;
                    return Effect::delay(UNDO_MS, Action::Expire(state.removals));
                }
            }
            Action::Undo => {
                if let Some((index, name)) = state.removed.take() {
                    state.plants.insert(index.min(state.plants.len()), name);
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
    let shelf = cx.create_store::<Plants>(Shelf {
        plants: ["Fern", "Basil", "Aloe"].map(String::from).to_vec(),
        asked: None,
        removed: None,
        removals: 0,
    });
    let plants = shelf.select(|s| s.plants.clone());
    let removed = shelf.select(|s| s.removed.as_ref().map(|(_, name)| name.clone()));
    let question = cx.use_state(String::new());
    let asking = cx.use_state(false);
    cx.vstack(move |cx| {
        app_bar(cx, "My plants", theme);
        cx.hstack(move |cx| {
            cx.reactive_text(move || removed.get().map(|name| format!("{name} removed")).unwrap_or_default())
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
            .reactive(move |patch| patch.set_hidden(!plants.get().is_empty()));
        VirtualList::builder(move || plants.get().len(), ROW).viewport_height(ROW * 6.0).build(cx, move |cx, index| {
            let name = move || plants.get().get(index.get()).cloned().unwrap_or_default();
            cx.hstack(move |cx| {
                cx.reactive_text(name)
                    .text_style(TextStyle::body(theme))
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                button(cx, "Remove", ButtonVariant::Ghost, theme)
                    .width(Dimension::Auto)
                    .reactive(move |patch| {
                        let name = name();
                        patch.set_text(if name.is_empty() { "" } else { "Remove" });
                        patch.set_a11y_label(if name.is_empty() { name } else { format!("Remove {name}") });
                    })
                    .on_tap(move || {
                        question.set(format!("Remove {}?", name()));
                        shelf.dispatch(Action::Ask(index.get_untracked()));
                        asking.set(true);
                    });
            })
            .align_items(Align::Center)
            .gap(theme.m)
            .height(ROW)
            .width(Dimension::Percent(100.0));
        });
        Modal::new(theme).mount(cx, asking, move |cx| {
            cx.reactive_text(move || question.get()).text_style(TextStyle::title(theme));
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
