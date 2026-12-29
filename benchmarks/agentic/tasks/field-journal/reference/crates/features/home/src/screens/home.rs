use scion::prelude::*;

const KEY: &str = "journal.v1";
const QUIET_MS: u64 = 800;

struct Entry {
    text: String,
    saved: String,
    saves: u32,
}

enum Edit {
    Typed(String),
    Quiet,
}

struct Journal;

impl Bloc for Journal {
    type State = Entry;
    type Event = Edit;

    fn reduce(state: &mut Entry, edit: Edit) -> Effect<Edit> {
        match edit {
            Edit::Typed(text) => {
                state.text = text;
                Effect::debounce("save", QUIET_MS, Edit::Quiet)
            }
            Edit::Quiet if state.text != state.saved => {
                match storage::kv().set(KEY, &state.text) {
                    Ok(()) => {
                        state.saved = state.text.clone();
                        state.saves += 1;
                    }
                    Err(err) => eprintln!("entry not saved: {err}"),
                }
                Effect::none()
            }
            Edit::Quiet => Effect::none(),
        }
    }
}

/// A journal entry that saves itself.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let stored: String = storage::kv().get(KEY).ok().flatten().unwrap_or_default();
    let draft = cx.use_state(stored.clone());
    let journal = cx.create_store::<Journal>(Entry { text: stored.clone(), saved: stored, saves: 0 });
    let saves = journal.select(|s| s.saves);
    let changed = journal.select(|s| s.text != s.saved);
    cx.vstack(move |cx| {
        app_bar(cx, "Field journal", theme);
        cx.text_input(draft)
            .placeholder("What did you see today?")
            .placeholder_color(theme.ink_secondary)
            .a11y_label("Journal entry")
            .test_id("entry")
            .text_style(TextStyle::body(theme))
            .background(theme.surface_elevated)
            .border(theme.hairline_width, theme.hairline)
            .corner_radius(theme.radius_card)
            .padding(Theme::inset(theme.m))
            .min_height(120.0)
            .width(Dimension::Percent(100.0))
            .on_text_changed(move |text| journal.dispatch(Edit::Typed(text)));
        cx.reactive_text(move || if changed.get() { "Unsaved changes" } else { "All changes saved" }.to_string())
            .test_id("status")
            .text_style(TextStyle::body(theme));
        cx.reactive_text(move || format!("Saves: {}", saves.get())).test_id("saves").text_style(TextStyle::caption(theme));
        cx.reactive_text(move || format!("Words: {}", draft.with(|text| text.split_whitespace().count())))
            .test_id("words")
            .text_style(TextStyle::caption(theme));
        button(cx, "Discard changes", ButtonVariant::Secondary, theme).test_id("discard").on_tap(move || {
            let saved = journal.with_state(|s| s.saved.clone());
            journal.dispatch(Edit::Typed(saved.clone()));
            draft.set(saved);
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
