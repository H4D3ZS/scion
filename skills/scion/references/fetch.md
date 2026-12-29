### 11. Fetch JSON into a `Query` with every state handled

Deriving needs `serde = { version = "1", features = ["derive"] }` in the crate's own `Cargo.toml`.

```rust,no_run
use scion::prelude::*;

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct User {
    pub name: String,
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(move |cx| {
        let api = net::Client::new("https://api.example.com");
        let theme = Preset::Shadcn.resolve(cx);
        let user = cx.use_query::<User>();
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.reactive_text(move || match user.state() {
                QueryState::Idle | QueryState::Loading => "Loading…".to_string(),
                QueryState::Ready(u) | QueryState::Stale(u) => format!("Hello, {}", u.name),
                QueryState::Error(e) => format!("Could not load: {e}"),
            })
            .text_style(TextStyle::title(theme));
            // Always ends: in `Ready` or in `Error`. `user.failure()` says which kind, and a request that got no
            // answer is `Inconclusive` and not `Failed`. With a plain `fetch` and `?` it would be `Failed`.
            user.load(cx, move || api.json(api.get("/me")));
        });
    });
}

fn main() {
    run_app(build_app);
}
```
