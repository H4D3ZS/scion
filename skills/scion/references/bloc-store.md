### 10. Business logic in a `Bloc` store

```rust
use scion::prelude::*;

/// Cart state; money in integer cents.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cart {
    pub items: u32,
    pub total_cents: i64,
}

pub enum CartEvent {
    Add { price_cents: i64 },
    Clear,
}

pub struct CartBloc;

impl Bloc for CartBloc {
    type State = Cart;
    type Event = CartEvent;

    fn reduce(cart: &mut Cart, event: CartEvent) -> Effect<CartEvent> {
        match event {
            CartEvent::Add { price_cents } => {
                cart.items = cart.items.saturating_add(1);
                cart.total_cents = cart.total_cents.saturating_add(price_cents);
            }
            CartEvent::Clear => *cart = Cart::default(),
        }
        Effect::none()
    }
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Editorial.resolve(cx);
        let cart = cx.create_store::<CartBloc>(Cart::default());
        // A selector re-runs readers only when the selected value changes.
        let items = cart.select(|c| c.items);
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.reactive_text(move || format!("{} items", items.get()))
                .text_style(TextStyle::title(theme));
            button(cx, "Add sneakers", ButtonVariant::Primary, theme)
                .on_tap(move || cart.dispatch(CartEvent::Add { price_cents: 13_900 }));
            button(cx, "Clear", ButtonVariant::Ghost, theme)
                .on_tap(move || cart.dispatch(CartEvent::Clear));
        });
    });
}

fn main() {
    run_app(build_app);
}
```
