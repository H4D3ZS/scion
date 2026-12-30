//! The two real stores over adapters that a test writes: what the engine makes of the words of the Swift and the Java.
//! The Swift itself runs in `plugins/storekit2/tests`, and the Java in `plugins/play-billing/tests`.

use std::rc::Rc;
use std::sync::Arc;

use scion_core::Runtime;
use scion_plugin::{NativeFailure, Outcome, ScriptedNative};
use scion_plugin_play_billing::PlayBilling;
use scion_plugin_storekit2::Storekit2;
use scion_plugin_store::{
    AppStore, Bought, Catalog, MemoryKeep, Move, OfferChoice, Open, Order, Play, Said, Setup, Shop, Store, StoreError, Why, Window, Without, Access,
};
use serde_json::{Value, json};

const PRODUCTS: &str = "[store.products]\n\
    monthly = \"subscription pro P1M play=pro/monthly apple=com.shop.monthly\"\n\
    yearly = \"subscription pro P1Y play=pro/yearly apple=com.shop.yearly\"\n\
    coins = \"consumable coins 100\"\n\
    lifetime = \"unlock pro\"\n\
    basic = \"subscription basic P1M\"\n";

struct App {
    rt: Runtime,
    store: Store,
    native: Arc<ScriptedNative>,
}

impl App {
    fn open(shop: Rc<dyn Shop>, native: Arc<ScriptedNative>) -> Self {
        Self::over(shop, native, &MemoryKeep::default())
    }

    fn over(shop: Rc<dyn Shop>, native: Arc<ScriptedNative>, keep: &MemoryKeep) -> Self {
        let mut rt = Runtime::new();
        let setup = Setup { shop: Some(shop), keep: Some(Rc::new(keep.clone())), ..Setup::default() };
        let store = rt.build(|cx| Store::open_with(cx, Catalog::read(PRODUCTS).unwrap(), setup));
        let mut app = Self { rt, store, native };
        app.settle();
        app
    }

    fn apple(native: ScriptedNative) -> Self {
        Self::apple_with(native, &MemoryKeep::default())
    }

    fn apple_with(native: ScriptedNative, keep: &MemoryKeep) -> Self {
        let native = native.stays_open("events").answers("products", json!({ "products": [] })).answers("owned", json!({ "transactions": [] })).answers("is_test", json!({ "yes": null }));
        let (kit, native) = Storekit2::scripted(native);
        Self::over(Rc::new(AppStore::over(kit)), native, keep)
    }

    fn play(native: ScriptedNative) -> Self {
        Self::play_with(native, &MemoryKeep::default())
    }

    fn play_with(native: ScriptedNative, keep: &MemoryKeep) -> Self {
        let (billing, native) = PlayBilling::scripted(native.stays_open("events").answers("products", json!({ "products": [], "missing": [] })));
        Self::over(Rc::new(Play::over(billing)), native, keep)
    }

    fn settle(&mut self) {
        for _ in 0..8 {
            self.rt.flush_mutations();
        }
    }

    fn with<T>(&mut self, act: impl FnOnce(&Store) -> T) -> T {
        let made = self.rt.enter(|| act(&self.store));
        self.settle();
        made
    }

    fn buy(&mut self, order: impl Into<Order>) -> Result<Bought, StoreError> {
        self.with(|store| store.buy(order));
        match self.with(Store::said) {
            Some(Said::Purchase(_, end)) => end,
            other => panic!("{other:?}"),
        }
    }

    /// The arguments of every call of `method`.
    fn asked(&self, method: &str) -> Vec<Value> {
        self.native.calls().into_iter().filter(|(name, _)| name == method).map(|(_, args)| args).collect()
    }
}

fn transaction(id: &str, product: &str, kind: &str, more: Value) -> Value {
    let mut json = json!({
        "transactionId": id, "originalTransactionId": id, "productId": product, "type": kind, "purchaseDate": 1_000, "signedDate": 1_000,
        "quantity": 1, "environment": "Xcode", "bundleId": "dev.scion.demo", "inAppOwnershipType": "PURCHASED",
    });
    for (key, value) in more.as_object().into_iter().flatten() {
        json[key] = value.clone();
    }
    json!({ "json": json, "jws": "a.b.c" })
}

fn play_purchase(token: &str, product: &str, state: i64, acknowledged: bool) -> Value {
    json!({ "token": token, "products": [product], "quantity": 1, "state": state, "acknowledged": acknowledged, "time": 1_000, "json": "{}", "signature": "s" })
}

#[test]
fn apple_is_told_after_the_coins_are_there() {
    let bought = transaction("7", "coins", "Consumable", json!({ "quantity": 2 }));
    let native = ScriptedNative::new()
        .answers("unfinished", json!({ "transactions": [] }))
        .answers("purchase", json!({ "transaction": bought }))
        .answers("finish", Value::Null);
    let mut app = App::apple(native);
    assert_eq!(app.buy(Order::new("coins").quantity(2)), Ok(Bought::Given));
    assert_eq!(app.with(|store| store.balance("coins")), 200);
    assert_eq!(app.asked("purchase"), [json!({ "product": "coins", "quantity": 2, "account": null, "offer": null })]);
    assert_eq!(app.asked("finish"), [json!({ "id": "7" })]);
}

/// Every way in which the Swift can end a purchase, and what becomes of it.
#[test]
fn each_word_of_the_swift_has_its_state() {
    use Outcome::{Blocked, Failed, Inconclusive, NotExecuted, Unsupported};
    for (outcome, code, why, open) in [
        (NotExecuted, "user_cancelled", Why::Cancelled, None),
        (Inconclusive, "awaiting_action", Why::Waiting, Some(Open::Waiting)),
        (Inconclusive, "no_answer", Why::NoAnswer, Some(Open::NoAnswer)),
        (Inconclusive, "unknown_case", Why::UnknownAnswer("text".into()), Some(Open::NoAnswer)),
        (Blocked, "payments_restricted", Why::PaymentsRestricted, None),
        (Blocked, "not_for_sale", Why::NotForSale, None),
        (Blocked, "not_entitled", Why::NotEntitled, None),
        (Blocked, "no_screen", Why::NoScreen, None),
        (Unsupported, "not_in_this_country", Why::Unsupported, None),
        (Failed, "offer", Why::Rejected("offer".into()), None),
    ] {
        let native = ScriptedNative::new().answers("unfinished", json!({ "transactions": [] }));
        let mut app = App::apple(native.refuses("purchase", NativeFailure::new(outcome, code, "text")));
        let error = app.buy("lifetime").unwrap_err();
        assert_eq!((error.outcome(), error.why), (outcome, why), "{code}");
        assert_eq!(app.with(|store| store.is_open(&"lifetime".into())), open, "{code}");
        assert_eq!(app.asked("finish"), Vec::<Value>::new());
    }
}

#[test]
fn a_refund_and_a_status_arrive_as_events() {
    let monthly = |more: Value| transaction("8", "com.shop.monthly", "Auto-Renewable Subscription", more);
    let native = ScriptedNative::new().answers("unfinished", json!({ "transactions": [] })).answers("finish", Value::Null);
    let mut app = App::apple(native);
    let far = 4_000_000_000_000_u64;
    let said = |app: &mut App, kind: &str, value: Value| {
        assert!(app.native.emit("events", json!({ "kind": kind, "value": value })));
        app.settle();
        app.with(|store| store.entitlement("pro"))
    };
    let bought = said(&mut app, "transaction", monthly(json!({ "expiresDate": far })));
    assert_eq!((bought.access, bought.product), (Access::Active { until: Some(far) }, Some("monthly".into())));
    let status = json!({ "state": 4, "transaction": monthly(json!({ "expiresDate": 2_000 }))["json"], "renewal": { "gracePeriodExpiresDate": far + 1, "autoRenewStatus": 1, "signedDate": 3_000 } });
    assert_eq!(said(&mut app, "status", status).access, Access::Grace { until: Some(far + 1) });
    assert!(said(&mut app, "something_new", Value::Null).access.is_open(), "a newer adapter does no harm");
    let refunded = monthly(json!({ "expiresDate": far, "revocationDate": 5_000, "revocationReason": 0, "signedDate": 5_000 }));
    assert_eq!(said(&mut app, "transaction", refunded).access, Access::None(Without::Revoked));
}

#[test]
fn play_uses_coins_up_and_acknowledges_the_rest() {
    for (product, name, method) in [("coins", "coins", "consume"), ("lifetime", "lifetime", "acknowledge")] {
        let native = ScriptedNative::new()
            .answers("owned", json!({ "purchases": [] }))
            .answers("purchase", json!({ "purchases": [play_purchase("t", name, 1, false)] }))
            .answers("consume", Value::Null)
            .answers("acknowledge", Value::Null);
        let mut app = App::play(native);
        assert_eq!(app.buy(product), Ok(Bought::Given));
        assert_eq!(app.asked(method), [json!({ "token": "t" })]);
        assert_eq!(app.asked("consume").len() + app.asked("acknowledge").len(), 1);
    }
}

/// Play's screen can be closed by something else than the customer, and Play then says "cancelled" too. The list knows better.
#[test]
fn a_cancelled_purchase_at_play_is_looked_up_and_given() {
    let cancelled = || NativeFailure::new(Outcome::NotExecuted, "user_cancelled", "1");
    let native = ScriptedNative::new().answers("owned", json!({ "purchases": [] })).refuses("purchase", cancelled());
    let mut app = App::play(native);
    assert_eq!(app.asked("owned").len(), 1, "once, when the app opens");
    assert_eq!(app.buy("lifetime").unwrap_err().why, Why::Cancelled);
    assert_eq!(app.asked("owned").len(), 2);
    let native = ScriptedNative::new()
        .answers("owned", json!({ "purchases": [play_purchase("t", "lifetime", 1, false)] }))
        .refuses("purchase", cancelled())
        .answers("acknowledge", Value::Null);
    // The phone was full when the app opened, so nothing was given then.
    let keep = MemoryKeep::default();
    keep.break_down(true);
    let mut app = App::play_with(native, &keep);
    assert!(!app.with(|store| store.has("pro")));
    keep.break_down(false);
    assert_eq!(app.buy("lifetime"), Ok(Bought::Given));
    assert!(app.with(|store| store.has("pro")));
    assert_eq!(app.asked("acknowledge"), [json!({ "token": "t" })]);
}

/// Google: with `DEFERRED` the new token comes with the **old** product until the renewal.
#[test]
fn a_change_at_the_renewal_is_arranged_and_not_unclear() {
    let native = ScriptedNative::new()
        .answers("owned", json!({ "purchases": [play_purchase("old", "pro", 1, true)] }))
        .answers("purchase", json!({ "purchases": [play_purchase("new", "pro", 1, false)] }))
        .answers("acknowledge", Value::Null);
    let mut app = App::play(native);
    app.with(|store| store.change_plan("basic", Move::AtRenewal));
    assert!(matches!(app.with(Store::said), Some(Said::Purchase(_, Ok(Bought::Later)))), "{:?}", app.with(Store::said));
    assert_eq!((&app.asked("purchase")[0]["replaces"], app.asked("acknowledge").len()), (&json!("old"), 1));
    assert_eq!(app.with(|store| (store.has("pro"), store.has("basic"))), (true, false));
    // The renewal: the same token has the other product now, and the dear plan is over.
    assert!(app.native.emit("events", json!({ "purchases": [play_purchase("new", "basic", 1, true)] })));
    app.settle();
    assert!(app.with(|store| store.has("basic")));
}

/// Google and Apple tell of refunds that happened while the app was closed only if they are asked.
#[test]
fn a_refund_while_the_app_was_closed_is_found_in_the_history() {
    let coins = |more| transaction("7", "coins", "Consumable", more);
    let native = ScriptedNative::new()
        .answers("unfinished", json!({ "transactions": [] }))
        .answers("purchase", json!({ "transaction": coins(json!({})) }))
        .answers("finish", Value::Null)
        .answers("refunded", json!({ "transactions": [] }));
    let keep = MemoryKeep::default();
    let mut app = App::apple_with(native, &keep);
    app.buy("coins").unwrap();
    assert_eq!(app.with(|store| store.balance("coins")), 100);
    drop(app);
    let refunded = coins(json!({ "revocationDate": 5_000, "revocationReason": 0, "signedDate": 5_000 }));
    let native = ScriptedNative::new().answers("unfinished", json!({ "transactions": [] })).answers("refunded", json!({ "transactions": [refunded] }));
    let mut app = App::apple_with(native, &keep);
    assert_eq!(app.with(|store| store.balance("coins")), 0);
}

/// StoreKit says of a transaction that its signature is not right, and of the status with the same transaction too.
#[test]
fn a_status_opens_nothing_that_was_not_believed() {
    let far = 4_000_000_000_000_u64;
    let mut bad = transaction("1", "com.shop.monthly", "Auto-Renewable Subscription", json!({ "expiresDate": far, "subscriptionGroupIdentifier": "g" }));
    bad["refused"] = "invalidSignature".into();
    let status = |refused: Value| json!({ "statuses": [{ "state": 1, "transaction": bad["json"], "renewal": { "autoRenewStatus": 1, "signedDate": 2_000 }, "refused": refused }] });
    // An adapter that forgets to say so does not open it either: the purchase itself was refused.
    for refused in ["invalidSignature".into(), Value::Null] {
        let native = ScriptedNative::new().answers("unfinished", json!({ "transactions": [bad] })).answers("statuses", status(refused));
        let mut app = App::apple(native);
        assert!(!app.asked("statuses").is_empty());
        assert!(!app.with(|store| store.has("pro")), "{:?}", app.with(|store| store.entitlement("pro")));
        assert_eq!(app.asked("finish"), Vec::<Value>::new());
    }
}

/// One that a newer system writes differently does not hide the others, and does not end the stream.
#[test]
fn one_that_cannot_be_read_does_not_silence_the_rest() {
    let good = |id: &str, product: &str, kind: &str| transaction(id, product, kind, json!({}));
    let mut bad = good("2", "lifetime", "Non-Consumable");
    bad["json"]["quantity"] = json!(1.5);
    let native = ScriptedNative::new().answers("unfinished", json!({ "transactions": [bad, good("1", "coins", "Consumable")] })).answers("finish", Value::Null);
    let mut app = App::apple(native);
    assert_eq!(app.with(|store| store.balance("coins")), 100);
    for event in [json!({ "kind": "status", "value": { "state": 1 } }), json!({ "kind": "transaction", "value": bad }), json!({ "value": 5 })] {
        assert!(app.native.emit("events", event));
        app.settle();
    }
    assert!(app.native.emit("events", json!({ "kind": "transaction", "value": good("3", "lifetime", "Non-Consumable") })), "it still listens");
    app.settle();
    assert!(app.with(|store| store.has("pro")));
    let native = ScriptedNative::new().answers("owned", json!({ "purchases": [{ "token": 5 }, play_purchase("t", "lifetime", 1, true)] }));
    assert!(App::play(native).with(|store| store.has("pro")));
}

#[test]
fn a_purchase_that_waits_for_cash_gives_nothing_and_is_not_acknowledged() {
    let native = ScriptedNative::new()
        .answers("owned", json!({ "purchases": [] }))
        .answers("purchase", json!({ "purchases": [play_purchase("t", "coins", 2, false)] }));
    let mut app = App::play(native);
    assert_eq!(app.buy("coins").unwrap_err().why, Why::Waiting);
    assert_eq!((app.with(|store| store.balance("coins")), app.asked("consume").len()), (0, 0));
    // The cash is paid while the app is open.
    assert!(app.native.emit("events", json!({ "purchases": [play_purchase("t", "coins", 1, false)] })));
    app.settle();
    assert_eq!((app.with(|store| store.balance("coins")), app.asked("consume").len()), (100, 1));
}

#[test]
fn each_plan_is_asked_for_by_its_name() {
    let native = ScriptedNative::new().answers("owned", json!({ "purchases": [] }));
    let mut app = App::play(native);
    assert_eq!(app.asked("products"), [json!({ "one_time": ["coins", "lifetime"], "subscriptions": ["basic", "pro"] })], "one id for two plans");
    let _ = app.buy(Order::new("yearly").offer(OfferChoice::Play("trial".into())));
    let asked = &app.asked("purchase")[0];
    assert_eq!((&asked["product"], &asked["base_plan"], &asked["offer_token"]), (&json!("pro"), &json!("yearly"), &json!("trial")));
}

/// What only one store has is said by the other, and not left out.
#[test]
fn the_differences_stay_visible() {
    let mut apple = App::apple(ScriptedNative::new().answers("unfinished", json!({ "transactions": [] })));
    let mut play = App::play(ScriptedNative::new().answers("owned", json!({ "purchases": [] })));
    let play_offer = Order::new("monthly").offer(OfferChoice::Play("t".into()));
    let win_back = Order::new("monthly").offer(OfferChoice::WinBack("w".into()));
    assert_eq!(apple.buy(play_offer).unwrap_err().why, Why::Unsupported);
    assert_eq!(play.buy(win_back).unwrap_err().why, Why::Unsupported);
    assert_eq!(play.buy(Order::new("coins").quantity(3)).unwrap_err().why, Why::Unsupported);
    assert_eq!((apple.asked("purchase").len(), play.asked("purchase").len()), (0, 0));
}

#[test]
fn a_build_without_an_adapter_is_blocked_and_says_so() {
    let mut app = App::open(Rc::new(AppStore::default()), ScriptedNative::new().connect(&scion_plugin_storekit2::CONTRACT).1);
    let window = app.with(Store::window);
    assert!(matches!(&window, Window::Closed(error) if error.why == Why::AdapterMissing), "{window:?}");
    assert_eq!(app.buy("coins").unwrap_err().why, Why::AdapterMissing);
}
