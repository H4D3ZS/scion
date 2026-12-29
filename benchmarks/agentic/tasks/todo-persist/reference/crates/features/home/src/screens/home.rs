use scion::prelude::*;

const KEY: &str = "todos.v1";

fn load() -> Vec<String> {
    storage::kv().get(KEY).ok().flatten().unwrap_or_default()
}

fn save(items: Signal<Vec<String>>) {
    if let Err(err) = items.with(|list| storage::kv().set(KEY, list)) {
        eprintln!("todos not saved: {err}");
    }
}

/// Saved to-do list.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let items = cx.use_state(load());
    let draft = cx.use_state(String::new());
    cx.vstack(move |cx| {
        app_bar(cx, "To do", theme);
        cx.text_input(draft)
            .placeholder("New item")
            .a11y_label("New item")
            .test_id("new-item")
            .min_height(theme.min_hit)
            .width(Dimension::Percent(100.0));
        button(cx, "Add", ButtonVariant::Primary, theme).test_id("add").on_tap(move || {
            let text = draft.get_untracked().trim().to_string();
            if !text.is_empty() {
                items.update(|list| list.push(text));
                save(items);
                draft.set(String::new());
            }
        });
        button(cx, "Clear", ButtonVariant::Secondary, theme).test_id("clear").on_tap(move || {
            items.set(Vec::new());
            save(items);
        });
        cx.reactive_text(move || format!("{} items", items.with(Vec::len)))
            .test_id("count")
            .text_style(TextStyle::caption(theme));
        VirtualList::builder(move || items.with(Vec::len), 48.0).build(cx, move |cx, index| {
            cx.reactive_text(move || items.with(|list| list.get(index.get()).cloned().unwrap_or_default()))
                .text_style(TextStyle::body(theme));
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
