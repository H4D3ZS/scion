//! The screen `scion compose --example validated_form` generates, kept verbatim so that it is
//! compiled.
//!
//! A composed screen is a verified recipe only if it builds, and `scion-cli` cannot check that:
//! it does not depend on the framework. Here the workspace compiles it on every `cargo test`, and
//! `compose::the_validated_form_example_is_the_file_that_is_compiled` fails if the generator and
//! this file ever drift apart.
//!
//! Regenerate with `scion compose --example validated_form`, keeping this header.

#![allow(dead_code)]

use scion::prelude::*;

/// Create an account.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let welcome = cx.use_state::<String>(String::new());
    let email = Field::new(cx, String::new(), vec![Rule::required("An address, so a receipt has somewhere to go"), Rule::email("That is not an email address")]);
    let password = Field::new(cx, String::new(), vec![Rule::required("A password is needed"), Rule::min_len(8, "Eight characters or more")]);
    let again = Field::new(cx, String::new(), vec![Rule::same_as(password.value, "The two do not match")]);
    let form = Form::new(cx, vec![email, password, again]);
    cx.vstack(move |cx| {
        app_bar(cx, "Create an account", theme);
        email.mount(cx, "Email", "you@example.com", theme)
            .test_id("email");
        password.mount_password(cx, "Password", "", theme)
            .test_id("password");
        again.mount_password(cx, "Password again", "", theme)
            .test_id("again");
        button(cx, "Create account", ButtonVariant::Primary, theme)
            .test_id("submit")
            .on_tap(move || {
                if form.submit() {
                    welcome.set(format!("Welcome, {}!", email.value.get_untracked()));
                }
            });
        cx.reactive_text(move || welcome.get())
            .text_style(TextStyle::body(theme))
            .test_id("welcome");
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}

#[test]
fn the_composed_screen_mounts() {
    let mut rt = Runtime::with_viewport(Viewport::default());
    let theme = scion_finance::ui::theme_for(false);
    rt.build(|cx| {
        home_screen(cx, theme);
    });
    assert!(rt.nodes().count() > 5, "the generated screen built nothing");
}
