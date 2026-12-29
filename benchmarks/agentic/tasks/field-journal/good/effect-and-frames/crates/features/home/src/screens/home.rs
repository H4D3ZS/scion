use scion::prelude::*;

const KEY: &str = "field-notes";

/// A journal entry that saves itself: a frame loop runs while there is something to save.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let saved = cx.use_state(storage::kv().get::<String>(KEY).ok().flatten().unwrap_or_default());
    let draft = cx.use_state(saved.get_untracked());
    let saves = cx.use_state(0u32);
    let edits = cx.use_state(0u64);
    let changed = cx.use_derived(move || draft.get() != saved.get());
    let save_later = move || {
        edits.update(|n| *n += 1);
        let edit = edits.get_untracked();
        let mut since = None;
        frame_loop(move |now| {
            if edits.get_untracked() != edit {
                return false;
            }
            if now - *since.get_or_insert(now) < 800 {
                return true;
            }
            let text = draft.get_untracked();
            if text != saved.get_untracked() && storage::kv().set(KEY, &text).is_ok() {
                saved.set(text);
                saves.update(|n| *n += 1);
            }
            false
        });
    };
    cx.vstack(move |cx| {
        app_bar(cx, "Journal", theme);
        text_area(cx, "Entry", "What did you see today?", draft, theme).test_id("entry");
        cx.use_effect(move || {
            if draft.with(|text| *text != saved.get_untracked()) {
                save_later();
            }
        });
        cx.reactive_text(move || if changed.get() { "Unsaved changes".into() } else { "All changes saved".into() })
            .test_id("status")
            .text_style(TextStyle::body(theme));
        cx.reactive_text(move || format!("Saves: {}", saves.get())).test_id("saves").text_style(TextStyle::body(theme));
        cx.reactive_text(move || format!("Words: {}", draft.get().split_whitespace().count()))
            .test_id("words")
            .text_style(TextStyle::body(theme));
        button(cx, "Discard", ButtonVariant::Destructive, theme)
            .test_id("discard")
            .reactive(move |patch| patch.set_hidden(!changed.get()))
            .on_tap(move || draft.set(saved.get_untracked()));
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
