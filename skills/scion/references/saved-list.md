### 19. Saved list with a detail view and an entrance

`storage::kv().get` returns `Result<Option<T>, StorageError>`. The crate that derives `Serialize`
needs `serde = { version = "1", features = ["derive"] }` in its own `Cargo.toml`.

**Never read it with `.ok()`.** An error means that something is there and cannot be read, for example because `Trip` has another required
field since the last version of the app. Taken for an empty list, it is gone from the screen, and the next save puts the real one
aside: `storage::kv().put_aside::<Vec<OldTrip>>(KEY)` gives it back, as the type it was written as. There is one for each key, and the
next one that cannot be read takes its place. A list nobody may lose belongs in `storage::SaveFile`, which keeps every copy and
brings an older version along.

```rust,no_run
use scion::prelude::*;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Trip {
    pub id: u32,
    pub name: String,
}

const KEY: &str = "trips.v1";

/// An empty list on the first launch, and an error when there is one that cannot be read.
fn load() -> Result<Vec<Trip>, storage::StorageError> {
    Ok(storage::kv().get(KEY)?.unwrap_or_default())
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Shadcn.resolve(cx);
        // A list that could not be read is still on the phone, so nothing is saved over it.
        let (saved, may_save) = match load() {
            Ok(saved) => (saved, true),
            Err(err) => {
                eprintln!("trips not read: {err}");
                (Vec::new(), false)
            }
        };
        let trips = cx.use_state(saved);
        let open = cx.use_state(None::<Trip>);
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.vstack(move |cx| {
                app_bar(cx, "Trips", theme);
                if !may_save {
                    cx.text("Your trips could not be read. Changes are not saved.").text_style(TextStyle::body(theme));
                }
                button(cx, "Add trip", ButtonVariant::Primary, theme).on_tap(move || {
                    trips.update(|list| {
                        let id = list.last().map_or(1, |trip| trip.id + 1);
                        list.push(Trip { id, name: format!("Trip {id}") });
                    });
                    if may_save && let Err(err) = trips.with(|list| storage::kv().set(KEY, list)) {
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
