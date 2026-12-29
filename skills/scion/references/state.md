### 2. State, derived values and effects

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Editorial.resolve(cx);
        let qty = cx.use_state(1u8);
        let unit_cents: i64 = 2_400;
        let total = cx.use_derived(move || i64::from(qty.get()) * unit_cents);
        cx.use_effect(move || println!("quantity is now {}", qty.get()));
        PageScaffold::new(theme).mount(cx, move |cx| {
            Row::new(cx, move |cx| {
                stepper(cx, qty, 1, 9, theme);
                Spacer::new(cx);
                cx.reactive_text(move || {
                    let c = total.get();
                    format!("${}.{:02}", c / 100, c % 100)
                })
                .text_style(TextStyle::title(theme).tabular());
            })
            .align_items(Align::Center)
            .gap(theme.s);
            button(cx, "Reset", ButtonVariant::Ghost, theme).on_tap(move || qty.set(1));
        });
    });
}

fn main() {
    run_app(build_app);
}
```
