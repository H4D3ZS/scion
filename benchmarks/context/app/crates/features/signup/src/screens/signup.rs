use scion::prelude::*;

/// Sign up with name, email and password. `on_done` runs once with a form that passed.
pub fn signup_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme, on_done: impl Fn(String) + 'static) -> NodeBuilder<'a> {
    let name = Field::new(cx, "", vec![Rule::required("Enter your name")]);
    let email = Field::new(cx, "", vec![Rule::required("Enter your email"), Rule::email("Enter a valid email")]);
    let password = Field::new(cx, "", vec![Rule::required("Choose a password"), Rule::min_len(8, "At least 8 characters")]);
    let form = Form::new(cx, vec![name, email, password]);
    cx.vstack(move |cx| {
        app_bar(cx, "Create account", theme);
        name.mount(cx, "Name", "Ada Lovelace", theme).test_id("name");
        email.mount(cx, "Email", "you@example.com", theme).test_id("email");
        password.mount_password(cx, "Password", "At least 8 characters", theme).test_id("password");
        button(cx, "Sign up", ButtonVariant::Primary, theme)
            .test_id("submit")
            .reactive(move |patch| patch.set_opacity(if form.is_valid() { 1.0 } else { 0.5 }))
            .on_tap(move || {
                if form.submit() {
                    on_done(email.value.get_untracked());
                }
            });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
