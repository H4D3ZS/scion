### 3. Form with validation

`Field` holds the text and the rules it has to meet; `Form` says whether the whole thing may be
submitted. Errors stay hidden until the user leaves a field or presses the button, so a form does
not open red. Every rule except `Rule::required` passes on empty text, so say `required` when a
field has to be filled in.

`PageScaffold` keeps the fields above the keyboard; on a plain `cx.screen(..)` add
`.avoid_keyboard(KeyboardBehavior::PadBottom)`. `.return_key_type(ReturnKeyType::Next)` names the
return key and `.on_submit(..)` runs when it is pressed (iOS and Android, single-line inputs).

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Fintech.resolve(cx);
        let email = Field::new(cx, "", vec![
            Rule::required("Enter your email"),
            Rule::email("Enter a valid email"),
        ]);
        let password = Field::new(cx, "", vec![
            Rule::required("Choose a password"),
            Rule::min_len(8, "At least 8 characters"),
        ]);
        let form = Form::new(cx, vec![email, password]);
        let sent = cx.use_state(false);
        PageScaffold::new(theme).mount(cx, move |cx| {
            app_bar(cx, "Create account", theme);
            email.mount(cx, "Email", "you@example.com", theme);
            password.mount_password(cx, "Password", "At least 8 characters", theme);
            button(cx, "Sign up", ButtonVariant::Primary, theme)
                .reactive(move |patch| patch.set_opacity(if form.is_valid() { 1.0 } else { 0.5 }))
                .on_tap(move || {
                    if form.submit() {
                        sent.set(true);
                    }
                });
            toast(cx, StatusKind::Success, "Check your inbox", sent, theme);
        });
    });
}

fn main() {
    run_app(build_app);
}
```

`field.value` is the `Signal<String>` to read when it is valid, `field.number()` parses it, and
`field.set_error("…")` puts an error on a field that no rule could know about (a name already
taken). For a control that is not a text box, keep the `Field` for its rules and draw it with
`form_field(cx, label, …)` yourself.
