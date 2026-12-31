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

    // Saved navigation and deep links are rebuilt through this.
    fn from_route_id(id: &str) -> Option<Self> {
        match id {
            "home" => Some(Self::Home),
            "cart" => Some(Self::Cart),
            other => other.strip_prefix("product/").and_then(|n| n.parse().ok()).map(Self::Product),
        }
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

`.prepare(|rt| ...)` puts the app's stores in the state a fixture is about, such as `ScreenState::Empty`.

#### Starting again where the user left off

You do nothing. After the system ended the app in the background, the router has its tabs, its stacks and its modal screens
again as soon as it is made, and each screen has what the user left in it. `Route::from_route_id` has to know every id that
`route_id` gives: a screen it does not know is left out, with what was opened from it, and so is one whose `comes_back`
says no, or that was opened for a result. The ids are written down, so an id is no place for data. A `router.gate(..)`
covers what came back until it opens.

```rust
# use scion::prelude::*;
# let mut rt = Runtime::new();
rt.build(|cx| {
    let picked = cx.use_state(None::<u32>);
    // Fields, switches, choices and sheets come back by themselves. A row of your own does with this,
    // right after the hook:
    cx.restores(picked);
});
```

A screen comes back whole or not at all: when one of its values does not fit any more, all of it starts afresh, and
`cx.started_afresh()` says so. A signal made in a `for` has no name of its own and does not come back, so build rows with
`cx.keyed`. A setting that you store yourself is `cx.never_restores(..)`.

A field that masks its text, or asks for a password, a code or a card, is left out. Mark another secret with
`Field::private(..)` or `.private()`. This is for development only until it has been read a second time: see the note in
`docs/STATE.md`.
