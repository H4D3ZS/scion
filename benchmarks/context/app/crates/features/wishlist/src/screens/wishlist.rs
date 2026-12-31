use scion::prelude::*;

/// Rows that can be swiped away: it asks, deletes, and offers undo for five seconds.
pub fn wishlist_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let items = cx.use_state(vec!["Sneakers".to_string(), "Mug".to_string(), "Lamp".to_string()]);
    let asking = cx.use_state(false);
    let chosen = cx.use_state(None::<usize>);
    let toasts = ToastQueue::create(cx);
    cx.vstack(move |cx| {
        app_bar(cx, "Wishlist", theme);
        cx.keyed(ContainerKind::VStack, move || items.get(), move |cx, item| {
            let name = item.clone();
            let title = item.clone();
            swipe_action_row(
                cx,
                vec![SwipeAction::delete(theme, move || {
                    chosen.set(items.with_untracked(|all| all.iter().position(|one| *one == name)));
                    asking.set(true);
                })],
                theme,
                move |cx| {
                    ListRow::new(title, theme).chevron(false).mount(cx, || {});
                },
            )
        });
        AlertDialog::new("Delete this item?", "You can undo it for five seconds.", theme)
            .confirm_label("Delete it")
            .cancel_label("Keep")
            .destructive(true)
            .mount(cx, asking, move || {
                let Some(at) = chosen.get_untracked() else { return };
                let removed = items.with_untracked(|all| all.get(at).cloned());
                let Some(removed) = removed else { return };
                items.update(|all| {
                    all.remove(at);
                });
                toasts.show_with_action(StatusKind::Info, format!("{removed} deleted"), 5_000, "Undo", move || {
                    let removed = removed.clone();
                    items.update(move |all| all.insert(at.min(all.len()), removed));
                });
            });
        toast_host(cx, toasts, theme);
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
