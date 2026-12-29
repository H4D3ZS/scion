### 19. Saved list with a detail view and an entrance

`storage::kv().get` returns `Result<Option<T>, StorageError>`. The crate that derives `Serialize`
needs `serde = { version = "1", features = ["derive"] }` in its own `Cargo.toml`.

```rust,no_run
use scion::prelude::*;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Trip {
    pub id: u32,
    pub name: String,
}

const KEY: &str = "trips.v1";

fn load() -> Vec<Trip> {
    storage::kv().get(KEY).ok().flatten().unwrap_or_default()
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Shadcn.resolve(cx);
        let trips = cx.use_state(load());
        let open = cx.use_state(None::<Trip>);
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.vstack(move |cx| {
                app_bar(cx, "Trips", theme);
                button(cx, "Add trip", ButtonVariant::Primary, theme).on_tap(move || {
                    trips.update(|list| {
                        let id = list.last().map_or(1, |trip| trip.id + 1);
                        list.push(Trip { id, name: format!("Trip {id}") });
                    });
                    if let Err(err) = trips.with(|list| storage::kv().set(KEY, list)) {
                        eprintln!("trips not saved: {err}");
                    }
                });
                VirtualList::builder(move || trips.with(Vec::len), 56.0).build(cx, move |cx, index| {
                    let trip = move || trips.with(|list| list.get(index.get()).cloned());
                    cx.reactive_text(move || trip().map(|t| t.name).unwrap_or_default())
                        .text_style(TextStyle::body(theme))
                        .entering(scion::motion::Preset::FadeInUp(16.0))
                        .on_tap(move || open.set(trip()));
                });
            })
            .gap(theme.m)
            .reactive(move |patch| patch.set_hidden(open.get().is_some()));
            cx.vstack(move |cx| {
                app_bar_with_back(cx, "Trip", theme, move || open.set(None));
                cx.reactive_text(move || open.get().map(|t| t.name).unwrap_or_default())
                    .text_style(TextStyle::title(theme));
            })
            .reactive(move |patch| patch.set_hidden(open.get().is_none()));
        });
    });
}

fn main() {
    run_app(build_app);
}
```
