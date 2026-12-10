//! A small guest app built into several distinct `.wasm` modules (see the Cargo features) for the
//! `scion dev` hot-reload contract tests in `scion-ota`.

#![deny(unsafe_code)]

use scion_core::Runtime;
use scion_router::{Route, Router};

/// Fixture routes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    /// Root.
    Home,
    /// A pushed detail page.
    Detail(u32),
}

impl Route for Page {
    fn route_id(&self) -> String {
        match self {
            Self::Home => "home".into(),
            Self::Detail(n) => format!("detail/{n}"),
        }
    }

    fn from_route_id(id: &str) -> Option<Self> {
        match id {
            "home" => Some(Self::Home),
            _ => id.strip_prefix("detail/")?.parse().ok().map(Self::Detail),
        }
    }
}

/// The fixture app.
pub fn build_app(rt: &mut Runtime) {
    if cfg!(feature = "panic") {
        panic!("fixture build failed on purpose");
    }

    let router = Router::new(rt, Page::Home);
    let route = router.select_current();
    #[cfg(not(feature = "retype"))]
    let count = rt.create_signal(0i32);
    #[cfg(feature = "retype")]
    let count = rt.create_signal(String::from("zero"));
    rt.build(|cx| {
        let name = cx.use_state(String::new());
        cx.screen(|cx| {
            cx.reactive_text(move || format!("Count: {}", count.get()));
            #[cfg(not(feature = "retype"))]
            cx.button(if cfg!(feature = "v2") { "Add one" } else { "Increment" }).on_tap(move || count.update(|n| *n += 1));
            #[cfg(feature = "retype")]
            cx.button("Increment").on_tap(move || count.update(|s| s.push('!')));
            cx.text_input(name);
            cx.reactive_text(move || format!("Hello {}", name.get()));
            cx.reactive_text(move || format!("Route: {}", route.get().route_id()));
            cx.button("Open detail").on_tap(move || router.push(Page::Detail(7)));
            #[cfg(feature = "v2")]
            cx.text("New in v2");
            #[cfg(feature = "net")]
            cx.spawn(async {
                let _ = scion_net::fetch(scion_net::Request::get("https://fixture.invalid/slow")).await;
            });
        });
    });
}

scion_wasm_abi::export_guest_app!(build_app);
