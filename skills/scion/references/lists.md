### 4. Long lists with `VirtualList`

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Editorial.resolve(cx);
        let orders: Vec<String> = (1..=5_000).map(|i| format!("Order #{i}")).collect();
        let count = orders.len();
        PageScaffold::new(theme).scrollable(false).mount(cx, move |cx| {
            app_bar(cx, "Orders", theme);
            // Only visible rows exist as native views; each row reads its recycled `index`.
            VirtualList::builder(move || count, 52.0).gap(1.0).build(cx, move |cx, index| {
                let orders = orders.clone();
                cx.reactive_text(move || orders.get(index.get()).cloned().unwrap_or_default())
                    .text_style(TextStyle::body(theme));
            });
        });
    });
}

fn main() {
    run_app(build_app);
}
```
