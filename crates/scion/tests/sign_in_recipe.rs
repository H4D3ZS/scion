//! Compiles and runs the recipe `signing-in` of the guide. It is `rust,ignore` there because a doctest cannot ask for
//! the feature it needs.
#![cfg(all(not(target_arch = "wasm32"), feature = "sdk-secure-store"))]
#![allow(missing_docs, reason = "the recipe is shown to readers as written")]

// recipe
use std::cell::Cell;

use scion::prelude::*;
use scion::sdk::secure_store;

const SESSION: &str = "session";

thread_local! {
    /// Asked at every move of the router, so the answer of the Keychain is kept.
    static SIGNED_IN: Cell<Option<bool>> = const { Cell::new(None) };
}

fn signed_in() -> bool {
    let ask = || match secure_store::get(SESSION) {
        Ok(found) => {
            SIGNED_IN.set(Some(found.is_some()));
            found.is_some()
        }
        // It cannot be read now, as before the phone was first unlocked. Nobody is in, and it is asked again.
        Err(_) => false,
    };
    SIGNED_IN.get().unwrap_or_else(ask)
}

/// Keeps the token in the Keychain or the Keystore. Call `router.refresh_gate()` after it.
fn keep_session(token: &Redacted<String>) -> Result<(), PlatformError> {
    secure_store::set(SESSION, token.expose())?;
    SIGNED_IN.set(Some(true));
    Ok(())
}

/// The one place that signs somebody out. Then `router.refresh_gate()`.
pub fn end_session() -> Result<(), PlatformError> {
    secure_store::delete(SESSION)?;
    SIGNED_IN.set(Some(false));
    // Their screens, reminders and widgets are not for the next one.
    for left in signed_out().left {
        eprintln!("{} is still there: {}", left.what, left.why.message());
    }
    Ok(())
}

#[derive(serde::Deserialize)]
struct Session {
    token: String,
}

async fn ask_server(email: String, password: String) -> Result<Redacted<String>, Failure> {
    let api = net::Client::new("https://api.example.com");
    let session: Session = api.json(api.post("/sessions").json(&[email, password])?).await?;
    Ok(Redacted::new(session.token))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AppRoute {
    SignIn,
    Home,
}

impl Route for AppRoute {
    fn route_id(&self) -> String {
        if *self == Self::SignIn { "sign-in".into() } else { "home".into() }
    }
    fn from_route_id(id: &str) -> Option<Self> {
        [Self::SignIn, Self::Home].into_iter().find(|route| route.route_id() == id)
    }
    fn every_route() -> Vec<RouteFixture<Self>> {
        vec![RouteFixture::new(Self::SignIn).signed_out(), Self::Home.into()]
    }
}

fn sign_in_screen(cx: &mut UiContext<'_>, router: Router<AppRoute>, theme: Theme) {
    let email = Field::new(cx, "", vec![Rule::required("Enter your email"), Rule::email("Enter a valid email")]);
    let password = Field::new(cx, "", vec![Rule::required("Enter your password")]);
    let form = Form::new(cx, vec![email, password]);
    let asked = cx.use_query::<()>();
    app_bar(cx, "Sign in", theme);
    email.mount(cx, "Email", "you@example.com", theme).test_id("email");
    password.mount_password(cx, "Password", "Your password", theme).test_id("password");
    cx.reactive_text(move || match asked.state() {
        QueryState::Loading => "Signing in…".into(),
        QueryState::Error(why) => format!("That did not work: {why}"),
        QueryState::Idle | QueryState::Ready(()) | QueryState::Stale(()) => String::new(),
    })
    .test_id("note")
    .text_style(TextStyle::caption(theme));
    button(cx, "Sign in", ButtonVariant::Primary, theme).test_id("sign-in").on_tap(move || {
        if form.submit() {
            let answer = ask_server(email.value.get_untracked(), password.value.get_untracked());
            asked.reload(move || async move {
                keep_session(&answer.await?)?;
                router.refresh_gate();
                Ok::<(), Failure>(())
            });
        }
    });
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Shadcn.resolve(cx);
        let router = Router::create(cx, AppRoute::Home);
        router.gate(signed_in, AppRoute::SignIn);
        RouterHost::new(router).mount(cx, move |cx, route| {
            let route = route.clone();
            PageScaffold::new(theme).mount(cx, move |cx| match route {
                AppRoute::SignIn => sign_in_screen(cx, router, theme),
                AppRoute::Home => {
                    app_bar(cx, "Home", theme);
                    button(cx, "Sign out", ButtonVariant::Secondary, theme).test_id("sign-out").on_tap(move || {
                        if end_session().is_ok() {
                            router.refresh_gate();
                        }
                    });
                }
            });
        });
    });
}
// end of recipe

#[test]
fn the_guide_shows_this_recipe() {
    let source = include_str!("sign_in_recipe.rs");
    let recipe = source.split_once("// recipe\n").and_then(|(_, rest)| rest.split_once("// end of recipe")).map(|(recipe, _)| recipe).unwrap();
    let guide = include_str!("../bundled/SKILL.md");
    assert!(guide.contains(&format!("```rust,ignore\n{recipe}```")), "the guide and this file differ");
}

fn settle(rt: &mut Runtime) {
    for _ in 0..4 {
        rt.flush_mutations();
    }
    LayoutEngine::new().compute(rt, &mut MockTextMeasurer::new());
}

fn with_id(rt: &Runtime, id: &str) -> Option<NodeId> {
    rt.nodes().find(|(_, node)| node.test_id.as_deref() == Some(id)).map(|(id, _)| id)
}

#[test]
fn nobody_is_in_before_there_is_a_token_and_nobody_after_it_is_gone() {
    let _ = secure_store::delete(SESSION);
    let mut rt = Runtime::new();
    build_app(&mut rt);
    settle(&mut rt);
    assert!(with_id(&rt, "sign-out").is_none());
    let button = with_id(&rt, "sign-in").expect("the gate shows the form");
    assert!(rt.tap(button));
    settle(&mut rt);
    assert!(rt.nodes().any(|(_, node)| node.text.as_deref() == Some("Enter your email")), "an empty form asks nobody");

    keep_session(&Redacted::new("token".to_owned())).expect("a mock on this host");
    let mut rt = Runtime::new();
    build_app(&mut rt);
    settle(&mut rt);
    let out = with_id(&rt, "sign-out").expect("the app is open");
    assert!(rt.tap(out));
    assert!(!signed_in() && secure_store::get(SESSION).ok().flatten().is_none());
}
