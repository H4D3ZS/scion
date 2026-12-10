//! Cart business logic as a Scion [`Bloc`]: plain data and a pure reducer, with no UI types.
//! The Dart twin is `flutter_bench/lib/cart.dart`.

use scion_core::{Bloc, Effect};

/// One cart line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Stock keeping unit.
    pub sku: u32,
    /// Unit price in cents.
    pub price_cents: u64,
    /// Quantity.
    pub qty: u32,
}

/// Cart state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cart {
    /// Lines in insertion order.
    pub lines: Vec<Line>,
    /// Applied discount in percent.
    pub discount_pct: u64,
}

impl Cart {
    /// Units in the cart.
    #[must_use]
    pub fn count(&self) -> u32 {
        self.lines.iter().map(|l| l.qty).sum()
    }

    /// Total after discount, in cents.
    #[must_use]
    pub fn total_cents(&self) -> u64 {
        let gross: u64 = self.lines.iter().map(|l| l.price_cents * u64::from(l.qty)).sum();
        gross - gross * self.discount_pct / 100
    }
}

/// What can happen to a cart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CartEvent {
    /// Add `qty` of `sku` at `price_cents`.
    Add { sku: u32, price_cents: u64, qty: u32 },
    /// Remove one of `sku`.
    RemoveOne { sku: u32 },
    /// Apply a coupon code.
    Coupon(&'static str),
    /// Empty the cart.
    Clear,
}

/// The cart store's reducer.
pub struct CartBloc;

impl Bloc for CartBloc {
    type State = Cart;
    type Event = CartEvent;

    fn reduce(cart: &mut Cart, event: CartEvent) -> Effect<CartEvent> {
        match event {
            CartEvent::Add { sku, price_cents, qty } => match cart.lines.iter_mut().find(|l| l.sku == sku) {
                Some(line) => line.qty += qty,
                None => cart.lines.push(Line { sku, price_cents, qty }),
            },
            CartEvent::RemoveOne { sku } => {
                if let Some(i) = cart.lines.iter().position(|l| l.sku == sku) {
                    cart.lines[i].qty -= 1;
                    if cart.lines[i].qty == 0 {
                        cart.lines.remove(i);
                    }
                }
            }
            CartEvent::Coupon(code) => cart.discount_pct = if code == "SAVE10" { 10 } else { 0 },
            CartEvent::Clear => *cart = Cart::default(),
        }
        Effect::none()
    }
}

/// The benchmark's event stream: event `i` of a deterministic shopping session over 50 SKUs.
#[must_use]
pub fn event(i: u64) -> CartEvent {
    let sku = (i * 7 % 50) as u32;
    match i % 10 {
        0..=5 => CartEvent::Add { sku, price_cents: 199 + u64::from(sku) * 25, qty: 1 },
        6 | 7 => CartEvent::RemoveOne { sku },
        8 => CartEvent::Coupon(if i % 20 == 8 { "SAVE10" } else { "NOPE" }),
        _ if i % 1000 == 999 => CartEvent::Clear,
        _ => CartEvent::Add { sku, price_cents: 199 + u64::from(sku) * 25, qty: 2 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_core::Runtime;

    #[test]
    fn adding_merges_lines_and_totals() {
        let rt = Runtime::new();
        let cart = rt.create_store::<CartBloc>(Cart::default());
        cart.dispatch(CartEvent::Add { sku: 1, price_cents: 500, qty: 2 });
        cart.dispatch(CartEvent::Add { sku: 1, price_cents: 500, qty: 1 });
        cart.dispatch(CartEvent::Add { sku: 2, price_cents: 250, qty: 1 });
        cart.with_state(|c| {
            assert_eq!(c.lines.len(), 2);
            assert_eq!(c.count(), 4);
            assert_eq!(c.total_cents(), 1750);
        });
    }

    #[test]
    fn coupons_and_removal() {
        let rt = Runtime::new();
        let cart = rt.create_store::<CartBloc>(Cart::default());
        cart.dispatch(CartEvent::Add { sku: 3, price_cents: 1000, qty: 1 });
        cart.dispatch(CartEvent::Coupon("SAVE10"));
        cart.with_state(|c| assert_eq!(c.total_cents(), 900));
        cart.dispatch(CartEvent::RemoveOne { sku: 3 });
        cart.with_state(|c| assert!(c.lines.is_empty()));
        cart.dispatch(CartEvent::Coupon("NOPE"));
        cart.with_state(|c| assert_eq!(c.discount_pct, 0));
    }

    #[test]
    fn the_session_is_deterministic() {
        let rt = Runtime::new();
        let cart = rt.create_store::<CartBloc>(Cart::default());
        for i in 0..9_500 {
            cart.dispatch(event(i));
        }
        let (count, total) = cart.with_state(|c| (c.count(), c.total_cents()));
        assert_eq!((count, total), (SESSION_COUNT, SESSION_TOTAL), "the Dart twin asserts the same numbers");
    }

    /// Expected result of `event(0..9_500)`; `flutter_bench/test/cart_test.dart` checks the same.
    const SESSION_COUNT: u32 = 400;
    const SESSION_TOTAL: u64 = 318_350;
}
