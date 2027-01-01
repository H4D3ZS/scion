### 7. Stack navigation with typed routes

`RouterHost` mounts one screen builder per route: it keeps each tab's stack and scroll position
alive, disposes a popped screen's signals, animates the platform's own push, pop, present and
dismiss, and wires the back gesture (a leading-edge drag on iOS, predictive back on Android, a card
pulled down to dismiss a modal). Screens are plain functions of `(cx, route)`.

```rust
use scion::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
enum AppRoute {
    Home,
    Product(u32),
    Cart,
}

impl Route for AppRoute {
    fn route_id(&self) -> String {
        match self {
            Self::Home => "home".into(),
            Self::Product(id) => format!("product/{id}"),
            Self::Cart => "cart".into(),
        }
    }

    // Saved navigation is rebuilt through this.
    fn from_route_id(id: &str) -> Option<Self> {
        match id {
            "home" => Some(Self::Home),
            "cart" => Some(Self::Cart),
            other => other.strip_prefix("product/").and_then(|n| n.parse().ok()).map(Self::Product),
        }
    }

    // A link from outside. Without this one no link opens anything.
    fn parse_deep_link(url: &str) -> Option<Self> {
        Self::from_route_id(url.strip_prefix("shop://")?)
    }
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Shadcn.resolve(cx);
        let router = Router::create(cx, AppRoute::Home);
        RouterHost::new(router).mount(cx, move |cx, route| match route {
            AppRoute::Home => {
                cx.vstack(move |cx| {
                    app_bar(cx, "Shop", theme);
                    for id in [7u32, 42] {
                        list_row(cx, "bag", format!("Product {id}"), theme)
                            .on_tap(move || router.push(AppRoute::Product(id)));
                    }
                    button(cx, "Cart", ButtonVariant::Primary, theme).on_tap(move || router.present(AppRoute::Cart));
                })
                .gap(theme.s);
            }
            AppRoute::Product(id) => {
                let id = *id;
                cx.vstack(move |cx| {
                    app_bar_with_back(cx, "Product", theme, move || router.pop());
                    cx.text(format!("Product {id}")).text_style(TextStyle::title(theme));
                })
                .gap(theme.s);
            }
            // Presented with `present`, so a finger pulls this one down to dismiss it on iOS.
            AppRoute::Cart => {
                cx.vstack(move |cx| {
                    app_bar_with_back(cx, "Cart", theme, move || router.dismiss());
                })
                .gap(theme.s);
            }
        });
    });
}

fn main() {
    run_app(build_app);
}
```

`router.push`, `pop`, `present`, `dismiss`, `replace`, `switch_tab`, `pop_to_root` and
`push_for_result` move the app; `select_current()` and `store().select(..)` read it reactively.
Every move tells a screen reader to start reading the screen that arrived.

List every screen in `Route::every_route`, and `scion verify` opens each one. Without it only the screen the
app launches on is verified, and the report says so (`routes.outcome` is `not-executed`).

```rust
# use scion::prelude::*;
# #[derive(Clone, Debug, PartialEq, Eq)]
# enum AppRoute { SignIn, Home, Product(u32), Cart, Scanner }
impl Route for AppRoute {
#     fn route_id(&self) -> String { "home".into() }
    // ...
    fn every_route() -> Vec<RouteFixture<Self>> {
        vec![
            RouteFixture::new(Self::SignIn).signed_out(), // opened with the gate closed
            Self::Home.into(),
            RouteFixture::new(Self::Product(7)).deep_link("shop://product/7"),
            RouteFixture::new(Self::Product(0)).state(ScreenState::Error), // a product that is gone
            RouteFixture::new(Self::Cart).modal(),
            RouteFixture::new(Self::Scanner).unsupported("needs a camera"),
        ]
    }
}
# assert_eq!(AppRoute::every_route().len(), 6);
```

A link such as `shop://product/42` opens what `parse_deep_link` makes of it, cold or warm, once the app owns the scheme.
`scion.toml`:

```toml
[links]
scheme = "shop"
```

A test follows one with `router.handle_deep_link("shop://product/42")`, which is false for a link no screen answers.

**Behind a sign-in** (the whole of it: `signing-in.md`): `router.gate(signed_in, AppRoute::SignIn)` right after the router is made, where `fn signed_in() -> bool` reads
what you know of the session. While it says no, `SignIn` covers every screen and a link waits. Call `router.refresh_gate()` after each
change, and `signed_out()` in the one place that signs somebody out, after what you keep yourself is deleted: it returns what is `left`
(screens, reminders, a widget) and why. The token belongs in `scion::sdk::secure_store` (`scion add secure-store`), never in `storage::kv()`.

`.prepare(|rt| ...)` puts the app's stores in the state a fixture is about, such as `ScreenState::Empty`.

What comes back after the system ended the app: `starting-again.md`.
