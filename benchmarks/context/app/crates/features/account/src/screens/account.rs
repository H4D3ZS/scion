use std::cell::Cell;

use scion::prelude::*;
use scion::sdk::secure_store;

const KEY: &str = "session";

thread_local! {
    static SIGNED_IN: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Whether there is a session: what `router.gate` asks.
pub fn signed_in() -> bool {
    let ask = || match secure_store::get(KEY) {
        Ok(found) => {
            SIGNED_IN.set(Some(found.is_some()));
            found.is_some()
        }
        // It cannot be read now. Nobody is in, and it is asked again.
        Err(_) => false,
    };
    SIGNED_IN.get().unwrap_or_else(ask)
}

/// Keeps the token in the Keychain or the Keystore.
///
/// # Errors
/// When the phone refuses to keep it.
pub fn keep_session(token: &Redacted<String>) -> Result<(), PlatformError> {
    secure_store::set(KEY, token.expose())?;
    SIGNED_IN.with(|known| known.set(Some(true)));
    Ok(())
}

/// Forgets the token.
///
/// # Errors
/// When the phone refuses to delete it.
pub fn end_session() -> Result<(), PlatformError> {
    secure_store::delete(KEY)?;
    SIGNED_IN.with(|known| known.set(Some(false)));
    // The screens, reminders and widgets of this account are not for the next one.
    for left in signed_out().left {
        eprintln!("{} is still there: {}", left.what, left.why.message());
    }
    Ok(())
}

/// Email and password. `sign_in` asks the server for a token, and `on_signed_in` runs once it is kept.
pub fn sign_in_screen<'a, F, Fut>(cx: &'a mut UiContext<'_>, theme: Theme, sign_in: F, on_signed_in: impl Fn() + Clone + 'static) -> NodeBuilder<'a>
where
    F: Fn(String, String) -> Fut + 'static,
    Fut: Future<Output = Result<Redacted<String>, Failure>> + 'static,
{
    let email = Field::new(cx, "", vec![Rule::required("Enter your email"), Rule::email("Enter a valid email")]);
    let password = Field::new(cx, "", vec![Rule::required("Enter your password")]);
    let form = Form::new(cx, vec![email, password]);
    let asked = cx.use_query::<()>();
    cx.vstack(move |cx| {
        app_bar(cx, "Sign in", theme);
        email.mount(cx, "Email", "you@example.com", theme).test_id("email");
        password.mount_password(cx, "Password", "Your password", theme).test_id("password");
        cx.reactive_text(move || match asked.state() {
            QueryState::Idle | QueryState::Ready(()) | QueryState::Stale(()) => String::new(),
            QueryState::Loading => "Signing in…".into(),
            QueryState::Error(why) => format!("Sign in did not work: {why}"),
        })
        .text_style(TextStyle::caption(theme));
        button(cx, "Sign in", ButtonVariant::Primary, theme).test_id("sign-in").on_tap(move || {
            if !form.submit() {
                return;
            }
            let answer = sign_in(email.value.get_untracked(), password.value.get_untracked());
            let on_signed_in = on_signed_in.clone();
            asked.reload(move || async move {
                let token = answer.await?;
                keep_session(&token).map_err(|why| Failure::Failed(why.to_string()))?;
                on_signed_in();
                Ok::<(), Failure>(())
            });
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
