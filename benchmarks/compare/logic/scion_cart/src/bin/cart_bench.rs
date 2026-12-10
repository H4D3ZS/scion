//! Dispatches `N` cart events through a Scion store with a subscribed selector (the UI-binding
//! path) and prints `SCION_LOGIC {json}`.

use scion_cart::{CartBloc, event};
use scion_core::{Runtime, Store};

fn main() {
    let n: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(1_000_000);
    let rt = Runtime::new();
    let cart: Store<CartBloc> = rt.create_store(scion_cart::Cart::default());
    // What a bound label observes: re-evaluated on every dispatch.
    let total = cart.select(|c| c.total_cents());
    let mut best = f64::MAX;
    for _ in 0..5 {
        cart.dispatch(scion_cart::CartEvent::Clear);
        let start = std::time::Instant::now();
        for i in 0..n {
            cart.dispatch(event(i));
        }
        best = best.min(start.elapsed().as_secs_f64());
    }
    println!(
        "SCION_LOGIC {{\"framework\":\"scion\",\"events\":{n},\"best_ms\":{:.2},\"ns_per_event\":{:.1},\"total\":{}}}",
        best * 1e3,
        best * 1e9 / n as f64,
        total.get()
    );
}
