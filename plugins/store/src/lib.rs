//! Purchases, subscriptions and what they open, over the App Store and Google Play.
//!
//! ```
//! use scion_core::Runtime;
//! use scion_plugin_store::{Answer, Catalog, FakeStore, Setup, Store};
//! use std::rc::Rc;
//!
//! let catalog = Catalog::read("[store.products]\nlifetime = \"unlock pro\"\n").unwrap();
//! let mut rt = Runtime::new();
//! let store = rt.build(|cx| {
//!     // In an app: Store::selling(cx, include_str!("../scion.toml"))
//!     let fake = FakeStore::app_store(&catalog).answers(Answer::Buys);
//!     let store = Store::open_with(cx, catalog, Setup { shop: Some(Rc::new(fake)), ..Setup::default() });
//!     let (shown, bought) = (store.clone(), store.clone());
//!     cx.reactive_text(move || if shown.has("pro") { "Thank you" } else { "Free" }.to_string());
//!     cx.button("Buy").on_tap(move || bought.buy("lifetime"));
//!     store
//! });
//! rt.flush_mutations();
//! rt.enter(|| store.buy("lifetime"));
//! rt.flush_mutations();
//! assert!(rt.enter(|| store.has("pro")));
//! ```
//!
//! # What the crate does so that nobody loses money
//!
//! - **It gives, writes down, and only then finishes.** [`Shop::settle`] takes a [`Granted`], which only the ledger
//!   makes, after it was saved.
//! - **It gives once.** The same purchase arrives from the sheet, as an event, at the next start and from the server.
//! - **It never takes "no answer" for "no".** Those purchases stay *inconclusive*. Nothing repeats them, and before a
//!   person can, the store is asked what became of the last one.
//! - **An empty list takes nothing away.** Access ends with its date, with a refund, or when a server says so.
//!
//! # Where the two stores differ
//!
//! [`Order::quantity`], [`Order::replaces`] and [`OfferChoice`] say which store has them. What only one store has ends
//! as *unsupported* in the other. `docs/COMMERCE.md` has the list.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod apple;
mod engine;
mod error;
#[cfg(any(debug_assertions, feature = "fake-store"))]
mod fake;
mod jobs;
mod ledger;
mod paywall;
mod play;
mod server;
mod shop;

use std::rc::Rc;

pub use apple::AppStore;
pub use engine::{Bought, Deliver, Said, Setup, Store, Window, on_sale};
pub use error::{StoreError, Why};
#[cfg(any(debug_assertions, feature = "fake-store"))]
pub use fake::{Answer, FakeStore, START_MS};
pub use ledger::{Granted, Keep, MemoryKeep, Open, SecureKeep};
pub use paywall::{Note, Paywall, PaywallState, Words, offer_of, paywall, paywall_state};
pub use play::Play;
pub use scion_plugin::Outcome;
pub use scion_store_contract::access::{Access, Basis, Entitlement, Fact, PartialRefund, Source, Standing, Without};
pub use scion_store_contract::catalog::{Catalog, CatalogError, Line};
pub use scion_store_contract::claim::{Act, Ask, Claim, Held, Refusal, Refused, Spend};
pub use scion_store_contract::{
    Checked, Environment, Item, Loss, Offer, OfferKind, Ownership, Payment, Period, Phase, Price, Product, ProductId, ProductKind, Proof, Purchase,
    PurchaseId, Share, Shop as Which, Stage, Taken, Terms, Unit,
};
pub use server::{HttpServer, Server};
pub use shop::{Account, Event, Events, Later, Move, NoEvents, OfferChoice, Order, Shelf, Shop, Wait, now};

/// The store of the platform the app runs on.
fn of_this_platform() -> Rc<dyn Shop> {
    if cfg!(target_os = "ios") {
        Rc::new(AppStore::default())
    } else if cfg!(target_os = "android") {
        Rc::new(Play::default())
    } else {
        Rc::new(shop::NoShop)
    }
}

/// Has the native half of this platform's store checked when the app starts, and logged if it is missing. Call it
/// before `run_app`.
pub fn declare() {
    if cfg!(target_os = "ios") {
        scion_plugin_storekit2::Storekit2::declare();
    } else if cfg!(target_os = "android") {
        scion_plugin_play_billing::PlayBilling::declare();
    }
}
