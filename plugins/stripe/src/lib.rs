//! Paying on Stripe's own page, for what is **used outside the app**: goods that are shipped, food, tickets, rides.
//!
//! **Not for anything inside it.** A feature, content, credits or a digital subscription has to be an in-app purchase
//! (App Store guideline 3.1.1, and Play's payments policy), or the app is rejected: that is `scion-plugin-store`. On the
//! United States storefront an app may also link to another way to pay; elsewhere only with an entitlement of Apple.
//!
//! ```no_run
//! use scion_plugin_stripe::{Checkout, Order, Paid};
//! use scion_plugin_store::{StoreError, now};
//!
//! # async fn pay(open: fn(&str) -> Result<(), StoreError>) -> Result<(), StoreError> {
//! // Your server made the order, its page at Stripe, and the number that keeps it from being paid twice.
//! let order = Order::from_server("order-1042", "https://checkout.stripe.com/c/pay/cs_live_x")?;
//! // `open`: scion::sdk::browser::open. The question goes to your server, which hears of the payment from Stripe.
//! let checkout = Checkout::new(open, |order| now(Ok(Paid::Open)));
//! checkout.pay(&order).await?;
//! # Ok(())
//! # }
//! ```
//!
//! The server's half is `scion_store_server::stripe`: the request that makes the page, and the check of what Stripe says.
//! Whoever wants Stripe's payment sheet in the app needs its SDK, which this crate does not bring.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::rc::Rc;

use scion_core::sleep_ms;
use scion_plugin_store::{Later, StoreError, Why};

/// An order, as the app's server made it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    id: String,
    page: String,
}

impl Order {
    /// The order `id` with its page. The page has to be one of Stripe's, over HTTPS: what comes from a server is input.
    ///
    /// # Errors
    /// *Not executed*, when it is another address. A shop with a domain of its own at Stripe uses [`Self::on_domain`].
    pub fn from_server(id: impl Into<String>, page: impl Into<String>) -> Result<Self, StoreError> {
        Self::on_domain(id, page, "checkout.stripe.com")
    }

    /// The same, for a shop whose page has a domain of its own.
    ///
    /// # Errors
    /// As [`Self::from_server`].
    pub fn on_domain(id: impl Into<String>, page: impl Into<String>, domain: &str) -> Result<Self, StoreError> {
        let page = page.into();
        let host = page.strip_prefix("https://").and_then(|rest| rest.split(['/', '?', '#']).next());
        if host == Some(domain) {
            Ok(Self { id: id.into(), page })
        } else {
            Err(StoreError::new(Why::Rejected("page".to_owned()), format!("the page is not on https://{domain}")))
        }
    }

    /// Its id at the app's server.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }
}

/// What the app's server knows about an order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paid {
    /// Stripe told it, signed, that the money is there.
    Yes,
    /// Nothing is known yet. Some ways to pay take days.
    Open,
    /// It was given up, or the page has expired.
    No,
}

type Open = Rc<dyn Fn(&str) -> Result<(), StoreError>>;
type Ask = Rc<dyn Fn(&str) -> Later<Paid>>;

/// Shows the page and waits for the server's word.
#[derive(Clone)]
pub struct Checkout {
    open: Open,
    ask: Ask,
    patience_ms: u64,
}

impl Checkout {
    /// `open` shows an address in the system's browser, and `ask` asks the app's server about an order.
    #[must_use]
    pub fn new(open: impl Fn(&str) -> Result<(), StoreError> + 'static, ask: impl Fn(&str) -> Later<Paid> + 'static) -> Self {
        Self { open: Rc::new(open), ask: Rc::new(ask), patience_ms: 10 * 60_000 }
    }

    /// How long to wait for a word before the answer is "nobody knows". Ten minutes without this.
    #[must_use]
    pub const fn patience(mut self, ms: u64) -> Self {
        self.patience_ms = ms;
        self
    }

    /// Lets somebody pay.
    ///
    /// **Coming back from the page proves nothing**: anybody can open that address. `Ok` is the server's word alone.
    ///
    /// # Errors
    /// [`Why::NoAnswer`] when nobody knows yet: keep the order and ask again, and **make no second one**. [`Why::Cancelled`]
    /// when it was given up.
    pub async fn pay(&self, order: &Order) -> Result<(), StoreError> {
        // Somebody who comes back to an order may have paid it already.
        if (self.ask)(&order.id).await == Ok(Paid::Yes) {
            return Ok(());
        }
        (self.open)(&order.page)?;
        let mut waited = 0;
        while waited < self.patience_ms {
            sleep_ms(2_000).await;
            waited += 2_000;
            match (self.ask)(&order.id).await {
                Ok(Paid::Yes) => return Ok(()),
                Ok(Paid::No) => return Err(StoreError::new(Why::Cancelled, "the order was given up")),
                // The server cannot be reached while the browser is in front. That says nothing about the money.
                Ok(Paid::Open) | Err(_) => {}
            }
        }
        Err(StoreError::new(Why::NoAnswer, format!("the order {} may have been paid; ask again before a new one is made", order.id)))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;
    use scion_core::Runtime;
    use scion_plugin_store::now;

    fn pay(answers: Vec<Result<Paid, StoreError>>, patience: u64) -> (Option<Result<(), StoreError>>, usize) {
        let (opened, end) = (Rc::new(Cell::new(0)), Rc::new(RefCell::new(None)));
        let (opens, ends) = (Rc::clone(&opened), Rc::clone(&end));
        let answers = RefCell::new(answers.into_iter());
        let checkout = Checkout::new(
            move |page| {
                assert_eq!(page, "https://checkout.stripe.com/c/pay/1");
                opens.set(opens.get() + 1);
                Ok(())
            },
            move |_| now(answers.borrow_mut().next().unwrap_or(Ok(Paid::Open))),
        );
        let mut rt = Runtime::new();
        rt.build(|cx| {
            cx.spawn(async move {
                let order = Order::from_server("1", "https://checkout.stripe.com/c/pay/1").unwrap();
                ends.replace(Some(checkout.patience(patience).pay(&order).await));
            });
        });
        for _ in 0..10 {
            rt.flush_mutations();
            rt.advance_clock(2_000);
        }
        rt.flush_mutations();
        (end.take(), opened.get())
    }

    #[test]
    fn only_the_server_says_that_it_is_paid() {
        let offline = || Err(StoreError::new(Why::Offline, "x"));
        assert_eq!(pay(vec![Ok(Paid::Open), Ok(Paid::Open), offline(), Ok(Paid::Yes)], 60_000), (Some(Ok(())), 1));
        assert_eq!(pay(vec![Ok(Paid::Yes)], 60_000), (Some(Ok(())), 0), "paid before, so no page");
        let (end, _) = pay(vec![Ok(Paid::Open), Ok(Paid::No)], 60_000);
        assert_eq!(end.unwrap().unwrap_err().why, Why::Cancelled);
        let (end, _) = pay(vec![], 6_000);
        assert!(end.unwrap().unwrap_err().is_open(), "nobody knows, and that is not a no");
        assert_eq!(pay(vec![], 60_000).0, None);
    }

    #[test]
    fn only_a_page_of_stripe_is_opened() {
        for page in ["http://checkout.stripe.com/x", "https://checkout.stripe.com.evil.example/x", "https://evil.example/checkout.stripe.com", "javascript:1", "https://user@checkout.stripe.com/"] {
            assert!(Order::from_server("1", page).is_err(), "{page}");
        }
        assert!(Order::on_domain("1", "https://pay.shop.example/x", "pay.shop.example").is_ok());
    }
}
