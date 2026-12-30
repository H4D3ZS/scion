//! The store of `scion-plugin-store` over RevenueCat, with a native half that a test writes.

use std::rc::Rc;

use scion_core::Runtime;
use scion_plugin::{NativeFailure, Outcome, Plugin, ScriptedNative};
use scion_plugin_revenuecat::{ADAPTERS, CONTRACT, RevenueCat};
use scion_plugin_store::{Access, Bought, Catalog, MemoryKeep, Said, Setup, Store, Why, Window};
use serde_json::{Value, json};

const PRODUCTS: &str = "[store.products]\nmonthly = \"subscription pro P1M\"\ncoins = \"consumable coins 100\"\nlifetime = \"unlock pro\"\n";

fn info(coins: &[&str], monthly: bool) -> Value {
    let bought: Vec<Value> = coins.iter().map(|id| json!({ "id": id, "product": "coins", "at": 5 })).collect();
    let held = json!([{ "product": "monthly", "active": monthly, "until": 4_000_000_000_000_u64, "renews": true, "bought_at": 5 }]);
    json!({ "info": { "said_at": 10, "entitlements": held, "purchases": bought } })
}

fn open(native: ScriptedNative) -> (Runtime, Store, std::sync::Arc<ScriptedNative>) {
    let products = json!({ "products": [{ "id": "coins", "name": "100 coins", "description": "", "display": "$0.99", "micros": 990_000, "currency": "USD" }] });
    let (shop, native) = RevenueCat::scripted(native.answers("configure", Value::Null).answers("products", products).stays_open("events"));
    let mut rt = Runtime::new();
    let setup = Setup { shop: Some(Rc::new(shop)), keep: Some(Rc::new(MemoryKeep::default())), ..Setup::default() };
    let store = rt.build(|cx| Store::open_with(cx, Catalog::read(PRODUCTS).unwrap(), setup));
    settle(&mut rt);
    (rt, store, native)
}

fn settle(rt: &mut Runtime) {
    for _ in 0..8 {
        rt.flush_mutations();
    }
}

#[test]
fn every_adapter_has_the_table_of_this_crate() {
    for source in ADAPTERS {
        let (plugin, _): (Plugin, _) = ScriptedNative::new().with_table_of(source).connect(&CONTRACT);
        assert_eq!((plugin.support().gaps().len(), plugin.support().extra().len()), (0, 0));
    }
}

#[test]
fn coins_are_given_once_although_the_whole_list_comes_each_time() {
    let (mut rt, store, native) = open(ScriptedNative::new().answers("customer", info(&["a"], false)).answers("purchase", info(&["a", "b"], false)));
    assert_eq!(rt.enter(|| store.balance("coins")), 100, "bought before");
    let Window::Open(shelf) = rt.enter(|| store.window()) else { panic!("closed") };
    assert_eq!((shelf.products.len(), shelf.missing.len()), (1, 2));
    for _ in 0..2 {
        assert!(native.emit("events", info(&["a", "b"], true)));
        settle(&mut rt);
    }
    assert_eq!(rt.enter(|| store.balance("coins")), 200);
    assert!(rt.enter(|| store.has("pro")));
}

/// An unlock is in both of their lists. Only the entitlement says whether it is open.
#[test]
fn an_unlock_that_revenuecat_calls_inactive_is_closed() {
    let info = |active: bool, at: u64, is_listed: bool| {
        let bought = if is_listed { json!([{ "id": "a", "product": "lifetime", "at": 5 }]) } else { json!([]) };
        json!({ "info": { "said_at": at, "entitlements": [{ "product": "lifetime", "active": active, "until": null, "bought_at": 5 }], "purchases": bought } })
    };
    for is_listed in [true, false] {
        let (mut rt, store, native) = open(ScriptedNative::new().answers("customer", info(true, 10, true)));
        assert!(rt.enter(|| store.has("pro")));
        assert!(native.emit("events", info(false, 20, is_listed)));
        settle(&mut rt);
        assert!(!rt.enter(|| store.has("pro")), "refunded, and still in the list of purchases: {is_listed}");
    }
}

#[test]
fn what_revenuecat_does_not_answer_stays_open() {
    let lost = NativeFailure::new(Outcome::Inconclusive, "no_answer", "offline half way");
    let (mut rt, store, _) = open(ScriptedNative::new().answers("customer", info(&[], false)).refuses("purchase", lost));
    rt.enter(|| store.buy("coins"));
    settle(&mut rt);
    assert!(matches!(rt.enter(|| store.said()), Some(Said::Purchase(_, Err(error))) if error.why == Why::NoAnswer));
}

#[test]
fn a_subscription_opens_and_ends() {
    let (mut rt, store, native) = open(ScriptedNative::new().answers("customer", info(&[], true)).answers("purchase", info(&[], true)));
    rt.enter(|| store.buy("monthly"));
    settle(&mut rt);
    assert_eq!(rt.enter(|| store.said()), Some(Said::Purchase("monthly".into(), Ok(Bought::Given))));
    assert!(matches!(rt.enter(|| store.entitlement("pro").access), Access::Active { .. }));
    let mut over = info(&[], false);
    over["info"]["said_at"] = 11.into();
    assert!(native.emit("events", over));
    settle(&mut rt);
    assert!(!rt.enter(|| store.has("pro")));
}
