use scion::prelude::*;

/// Sign-up form whose welcome line is always in the tree, hidden until there is someone to welcome.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let name = cx.use_state(String::new());
    let email = cx.use_state(String::new());
    let welcome = cx.use_state(None::<String>);
    let no_error = cx.use_state(None::<String>);
    let error = cx.use_derived(move || {
        let value = email.get();
        (!value.is_empty() && !value.contains('@')).then(|| "Enter a valid email".to_string())
    });
    cx.vstack(move |cx| {
        app_bar(cx, "Sign up", theme);
        form_field(cx, "Name", no_error, theme, move |cx| {
            cx.text_input(name)
                .a11y_label("Name")
                .test_id("name")
                .min_height(theme.min_hit)
                .width(Dimension::Percent(100.0));
        });
        form_field(cx, "Email", error, theme, move |cx| {
            cx.text_input(email)
                .a11y_label("Email")
                .test_id("email")
                .min_height(theme.min_hit)
                .width(Dimension::Percent(100.0));
        });
        button(cx, "Create account", ButtonVariant::Primary, theme)
            .test_id("submit")
            .on_tap(move || {
                let who = name.get_untracked();
                if !who.trim().is_empty() && email.get_untracked().contains('@') {
                    welcome.set(Some(format!("Welcome, {}!", who.trim())));
                }
            });
        cx.reactive_text(move || welcome.get().unwrap_or_else(|| "Welcome".to_string()))
            .test_id("welcome")
            .text_style(TextStyle::body(theme))
            .reactive(move |patch| patch.set_hidden(welcome.get().is_none()));
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
