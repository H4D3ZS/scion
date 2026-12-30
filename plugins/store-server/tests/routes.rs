//! The three routes: the same purchase three ways, twice, late and in the wrong order.

#[allow(dead_code, reason = "the other test uses the rest")]
mod common;

use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use common::{Shape, Signer};
use scion_store_contract::access::{Access, Without};
use scion_store_contract::catalog::Catalog;
use scion_store_contract::claim::{Act, Ask, Claim, Held, Spend};
use scion_store_contract::tally::key;
use scion_store_contract::{Environment, ProductKind, Proof, Shop};
use scion_store_server::apple::Verifier;
use scion_store_server::book::Book;
use scion_store_server::play::{OneTime, Subscription, Told};
use scion_store_server::route::{APPLE_PATH, ACCOUNT_PATH, Desk, PLAY_PATH, Reply};
use scion_store_server::{Doubt, Wrong};
use serde_json::{Value, json};

const NOW: u64 = 1_798_600_000_000;
const DAY: u64 = 86_400_000;
const ADA: &str = "6f9619ff-8b86-4011-b42d-00c04fc964ff";
const BOB: &str = "1b4e28ba-2fa1-41d2-883f-0016d3cca427";

type Google = Arc<Mutex<Option<Value>>>;

struct Server {
    desk: Desk,
    signer: Signer,
    /// What Google says next. `None`: it does not answer.
    google: Google,
}

impl Server {
    fn new() -> Self {
        let signer = Signer::new(&Shape::default());
        let google: Google = Arc::default();
        let asked = Arc::clone(&google);
        let ask = move |token: &str, is_subscription: bool| -> Result<Told, Doubt> {
            let said = asked.lock().unwrap().clone().ok_or(Doubt::Inconclusive("Google does not answer".into()))?;
            let form = |_| Doubt::Failed(Wrong::Form("Google's answer"));
            if is_subscription {
                serde_json::from_value::<Subscription>(said).map_err(form)?.told(token, NOW)
            } else {
                serde_json::from_value::<OneTime>(said).map_err(form)?.told(token, NOW)
            }
        };
        let desk = Desk {
            catalog: Catalog::read("[store.products]\nmonthly = \"subscription pro P1M\"\nyearly = \"subscription pro P1Y\"\ncoins = \"consumable coins 100\"\nlifetime = \"unlock pro\"\n").unwrap(),
            apple: Verifier::new("dev.scion.demo", 42).with_root(&signer.root),
            package: "dev.scion.demo".into(),
            google: Box::new(ask),
            book: Book::default(),
        };
        Self { desk, signer, google }
    }

    fn transaction(&self, id: &str, product: &str, more: Value) -> String {
        let kind = match product {
            "coins" => "Consumable",
            "lifetime" => "Non-Consumable",
            _ => "Auto-Renewable Subscription",
        };
        let mut payload = json!({
            "transactionId": id, "originalTransactionId": id, "bundleId": "dev.scion.demo", "productId": product, "type": kind, "quantity": 1,
            "purchaseDate": NOW, "signedDate": NOW, "environment": "Production", "appAccountToken": ADA,
        });
        for (key, value) in more.as_object().unwrap() {
            payload[key] = value.clone();
        }
        self.signer.sign(&payload)
    }

    fn post(&mut self, account: Option<&str>, path: &str, body: &str) -> Reply {
        self.desk.answer(account, "POST", path, body, NOW)
    }

    fn claim(&mut self, account: &str, jws: &str) -> Reply {
        self.hand_in(account, Claim { shop: Shop::AppStore, proof: Proof::Jws(jws.to_owned()), token: None, kind: ProductKind::Consumable })
    }

    fn claim_play(&mut self, account: &str, token: &str, kind: ProductKind) -> Reply {
        self.hand_in(account, Claim { shop: Shop::Play, proof: Proof::None, token: Some(token.into()), kind })
    }

    fn hand_in(&mut self, account: &str, claim: Claim) -> Reply {
        self.post(Some(account), ACCOUNT_PATH, &ask(Some(Act::Purchase(claim)), &[]))
    }

    fn apple(&mut self, uuid: &str, kind: &str, status: Option<i64>, jws: &str, renewal: Value) -> Reply {
        let renewal = self.signer.sign(&renewal);
        let payload = self.signer.sign(&json!({
            "notificationType": kind, "notificationUUID": uuid, "signedDate": NOW,
            "data": { "bundleId": "dev.scion.demo", "appAppleId": 42, "environment": "Production", "status": status, "signedTransactionInfo": jws, "signedRenewalInfo": renewal },
        }));
        self.post(None, APPLE_PATH, &json!({ "signedPayload": payload }).to_string())
    }

    fn play(&mut self, id: &str, about: Value) -> Reply {
        let mut said = json!({ "version": "1.0", "packageName": "dev.scion.demo", "eventTimeMillis": "1" });
        for (key, value) in about.as_object().unwrap() {
            said[key] = value.clone();
        }
        let body = json!({ "message": { "data": STANDARD.encode(said.to_string()), "messageId": id }, "subscription": "s" });
        self.post(None, PLAY_PATH, &body.to_string())
    }

    fn coins(&self, account: &str) -> i64 {
        self.desk.book.balance(account, Environment::Production, "coins")
    }

    fn access(&self, account: &str) -> Access {
        self.desk.book.entitlement(&self.desk.catalog, account, Environment::Production, "pro", NOW).access
    }
}

fn ask(act: Option<Act>, about: &[&str]) -> String {
    let about = about.iter().map(|name| (*name).to_owned()).collect();
    serde_json::to_string(&Ask { account: None, world: Environment::Production, about, act }).unwrap()
}

fn spend(id: &str, units: u32) -> Spend {
    Spend { id: id.into(), what: "coins".into(), units }
}

fn held(reply: &Reply) -> Held {
    serde_json::from_str(&reply.body).unwrap_or_else(|error| panic!("{} {}: {error}", reply.status, reply.body))
}

fn renewal() -> Value {
    json!({ "originalTransactionId": "1", "environment": "Production", "autoRenewStatus": 1, "signedDate": NOW })
}

#[test]
fn one_purchase_three_ways_is_one_grant() {
    let mut server = Server::new();
    let jws = server.transaction("7", "coins", json!({}));
    for _ in 0..3 {
        let reply = server.claim(ADA, &jws);
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(held(&reply).balances["coins"], 100);
    }
    for uuid in ["n-1", "n-1", "n-2"] {
        assert_eq!(server.apple(uuid, "ONE_TIME_CHARGE", None, &jws, renewal()).status, 200);
    }
    assert_eq!(server.coins(ADA), 100);
}

/// Apple can be faster than the phone. The purchase names the account, so nobody has to wait.
#[test]
fn a_notification_before_the_claim_finds_its_account() {
    let mut server = Server::new();
    let jws = server.transaction("7", "coins", json!({}));
    server.apple("n-1", "ONE_TIME_CHARGE", None, &jws, renewal());
    assert_eq!((server.coins(ADA), server.coins(BOB)), (100, 0));
    // One from an offer code names nobody, until somebody claims it.
    let code = server.transaction("8", "coins", json!({ "appAccountToken": null }));
    server.apple("n-2", "ONE_TIME_CHARGE", None, &code, renewal());
    assert_eq!(server.coins(BOB), 0);
    assert_eq!(server.claim(BOB, &code).status, 200);
    assert_eq!(server.coins(BOB), 100);
}

#[test]
fn a_refund_is_taken_once_and_given_back_when_it_is_reversed() {
    let mut server = Server::new();
    let jws = server.transaction("7", "coins", json!({}));
    server.claim(ADA, &jws);
    assert!(server.desk.book.spend(ADA, Environment::Production, &spend("a", 30)));
    let refunded = server.transaction("7", "coins", json!({ "revocationDate": NOW + 5, "revocationReason": 0, "signedDate": NOW + 5 }));
    for uuid in ["r-1", "r-1", "r-2"] {
        server.apple(uuid, "REFUND", None, &refunded, renewal());
    }
    assert_eq!(server.coins(ADA), -30, "it was spent before it was refunded");
    assert!(!server.desk.book.spend(ADA, Environment::Production, &spend("b", 1)));
    // The phone sends its old copy again, days later.
    server.claim(ADA, &jws);
    assert_eq!(server.coins(ADA), -30);
    let reversed = server.transaction("7", "coins", json!({ "signedDate": NOW + 9 }));
    server.apple("r-3", "REFUND_REVERSED", None, &reversed, renewal());
    assert_eq!(server.coins(ADA), 70);
}

/// 157 hours can lie between two attempts of Apple.
#[test]
fn an_old_notification_after_a_new_one_changes_nothing() {
    let mut server = Server::new();
    let month = |server: &Server, id: &str, from: u64| {
        server.transaction(id, "monthly", json!({ "originalTransactionId": "1", "purchaseDate": from, "signedDate": from, "expiresDate": from + 30 * DAY }))
    };
    let (first, second) = (month(&server, "1", NOW - 29 * DAY), month(&server, "2", NOW));
    server.apple("n-2", "DID_RENEW", Some(1), &second, renewal());
    let mut old = renewal();
    old["signedDate"] = (NOW - 29 * DAY).into();
    server.apple("n-1", "DID_FAIL_TO_RENEW", Some(3), &first, old);
    assert_eq!(server.access(ADA), Access::Active { until: Some(NOW + 30 * DAY) });
}

/// Every state a subscription can be in, by the number that Apple sends.
#[test]
fn what_each_status_opens() {
    for (kind, status, more, access) in [
        ("DID_RENEW", 1, json!({}), Access::Active { until: Some(NOW + DAY) }),
        ("DID_CHANGE_RENEWAL_STATUS", 1, json!({ "autoRenewStatus": 0 }), Access::Active { until: Some(NOW + DAY) }),
        ("DID_FAIL_TO_RENEW", 4, json!({ "gracePeriodExpiresDate": NOW + 3 * DAY }), Access::Grace { until: Some(NOW + 3 * DAY) }),
        ("GRACE_PERIOD_EXPIRED", 3, json!({ "isInBillingRetryPeriod": true }), Access::None(Without::Unpaid)),
        ("EXPIRED", 2, json!({ "expirationIntent": 1 }), Access::None(Without::Expired)),
        // It left a bundle and goes on alone.
        ("EXPIRED", 2, json!({ "expirationIntent": 6 }), Access::Active { until: Some(NOW + DAY) }),
        ("SOMETHING_OF_2028", 9, json!({}), Access::Active { until: Some(NOW + DAY) }),
    ] {
        let mut server = Server::new();
        let jws = server.transaction("1", "monthly", json!({ "expiresDate": NOW + DAY }));
        let mut renewal = renewal();
        for (key, value) in more.as_object().unwrap() {
            renewal[key] = value.clone();
        }
        assert_eq!(server.apple("n", kind, Some(status), &jws, renewal).status, 200);
        assert_eq!(server.access(ADA), access, "{kind} {status} {more}");
    }
}

/// "A server that ends a customer's access whenever it sees a transaction with a revocationDate cuts off a customer who
/// just upgraded."
#[test]
fn an_upgrade_into_a_bundle_keeps_access() {
    let mut server = Server::new();
    let jws = server.transaction("1", "monthly", json!({ "expiresDate": NOW + DAY, "revocationDate": NOW, "revocationReason": 2 }));
    server.apple("n", "REVOKE", Some(5), &jws, renewal());
    assert_eq!(server.access(ADA), Access::Active { until: Some(NOW + DAY) });
    let jws = server.transaction("1", "monthly", json!({ "expiresDate": NOW + DAY, "revocationDate": NOW, "revocationReason": 1 }));
    server.apple("m", "REFUND", Some(5), &jws, renewal());
    assert_eq!(server.access(ADA), Access::None(Without::Revoked));
}

#[test]
fn one_purchase_does_not_open_two_accounts() {
    let mut server = Server::new();
    let jws = server.transaction("1", "lifetime", json!({}));
    let reply = server.claim(BOB, &jws);
    assert_eq!((reply.status, reply.body.as_str()), (409, r#"{"reason":"belongs_to_another_account"}"#));
    // Without a name in it the first who claims it has it.
    let unnamed = server.transaction("2", "lifetime", json!({ "appAccountToken": null }));
    assert_eq!((server.claim(ADA, &unnamed).status, server.claim(BOB, &unnamed).status), (200, 409));
    assert_eq!(server.access(BOB), Access::None(Without::Never));
    // The family can: each has a transaction of their own, which cannot carry a name.
    let shared = server.transaction("3", "lifetime", json!({ "inAppOwnershipType": "FAMILY_SHARED", "appAccountToken": ADA }));
    assert_eq!(server.claim(BOB, &shared).status, 200);
    assert!(server.access(BOB).is_open());
}

/// TestFlight costs nothing and is real to the app. It never becomes real to the books.
#[test]
fn the_sandbox_has_a_book_of_its_own() {
    let mut server = Server::new();
    let jws = server.transaction("7", "coins", json!({ "environment": "Sandbox" }));
    let reply = server.claim(ADA, &jws);
    assert_eq!(held(&reply).balances["coins"], 100);
    assert_eq!(server.coins(ADA), 0);
    // The same number in the real world is another purchase.
    let real = server.transaction("7", "coins", json!({}));
    server.claim(ADA, &real);
    assert_eq!(server.coins(ADA), 100);
}

#[test]
fn what_is_not_signed_gets_nothing() {
    let mut server = Server::new();
    let stranger = Signer::new(&Shape::default()).sign(&json!({ "transactionId": "1", "bundleId": "dev.scion.demo", "environment": "Production" }));
    assert_eq!((server.claim(ADA, &stranger).status, server.claim(ADA, "a.b.c").status), (422, 422));
    // The claim of the fake store.
    let fake = Claim { shop: Shop::AppStore, proof: Proof::None, token: None, kind: ProductKind::Unlock };
    assert_eq!(server.hand_in(ADA, fake.clone()).status, 422);
    let jws = server.transaction("1", "lifetime", json!({}));
    let claim = ask(Some(Act::Purchase(Claim { proof: Proof::Jws(jws), ..fake })), &[]);
    assert_eq!(server.post(None, ACCOUNT_PATH, &claim).status, 401);
    assert_eq!(server.post(Some(ADA), ACCOUNT_PATH, "{").status, 400);
    assert_eq!(server.post(None, APPLE_PATH, &json!({ "signedPayload": "a.b.c" }).to_string()).status, 400);
    assert_eq!(server.desk.answer(Some(ADA), "GET", ACCOUNT_PATH, "", NOW).status, 405);
    assert_eq!(server.access(ADA), Access::None(Without::Never));
}

fn subscription(state: &str, until: &str, more: Value) -> Value {
    let mut said = json!({
        "kind": "androidpublisher#subscriptionPurchaseV2", "startTime": "2026-12-01T00:00:00.000Z", "subscriptionState": state,
        "acknowledgementState": "ACKNOWLEDGEMENT_STATE_PENDING", "externalAccountIdentifiers": { "obfuscatedExternalAccountId": ADA },
        "lineItems": [{ "productId": "monthly", "expiryTime": until, "autoRenewingPlan": { "autoRenewEnabled": true } }],
    });
    for (key, value) in more.as_object().unwrap() {
        said[key] = value.clone();
    }
    said
}

/// A phone sends a token. Google says what it is worth.
#[test]
fn play_is_asked_and_not_the_phone() {
    let mut server = Server::new();
    assert_eq!(server.claim_play(ADA, "t", ProductKind::Subscription).status, 503, "nobody answers, so the phone asks again");
    assert_eq!(server.access(ADA), Access::None(Without::Never));
    for (state, until, is_open) in [
        ("SUBSCRIPTION_STATE_ACTIVE", "2027-01-30T00:00:00Z", true),
        ("SUBSCRIPTION_STATE_IN_GRACE_PERIOD", "2027-01-02T00:00:00Z", true),
        ("SUBSCRIPTION_STATE_CANCELED", "2027-01-30T00:00:00Z", true),
        ("SUBSCRIPTION_STATE_ON_HOLD", "2026-12-30T00:00:00Z", false),
        ("SUBSCRIPTION_STATE_PAUSED", "2026-12-30T00:00:00Z", false),
        ("SUBSCRIPTION_STATE_EXPIRED", "2026-12-30T00:00:00Z", false),
    ] {
        let mut server = Server::new();
        *server.google.lock().unwrap() = Some(subscription(state, until, json!({})));
        assert_eq!(server.claim_play(ADA, "t", ProductKind::Subscription).status, 200);
        assert_eq!(server.access(ADA).is_open(), is_open, "{state}");
    }
}

#[test]
fn a_new_plan_ends_the_one_it_replaces() {
    let mut server = Server::new();
    *server.google.lock().unwrap() = Some(subscription("SUBSCRIPTION_STATE_ACTIVE", "2027-01-30T00:00:00Z", json!({})));
    server.claim_play(ADA, "old", ProductKind::Subscription);
    // Somebody else would like the old token.
    let yearly = json!({ "linkedPurchaseToken": "old", "lineItems": [{ "productId": "yearly", "expiryTime": "2027-12-30T00:00:00Z", "autoRenewingPlan": {} }] });
    *server.google.lock().unwrap() = Some(subscription("SUBSCRIPTION_STATE_ACTIVE", "", yearly));
    assert_eq!(server.play("m-1", json!({ "subscriptionNotification": { "notificationType": 4, "purchaseToken": "new" } })).status, 200);
    let claimed = server.desk.book.held(ADA, Environment::Production, &[]);
    let open: Vec<&str> = claimed.facts.iter().filter(|fact| fact.standing == scion_store_contract::access::Standing::Active).map(|fact| fact.product.as_str()).collect();
    assert_eq!(open, ["yearly"]);
}

fn one_time(state: &str, quantity: u32) -> Value {
    json!({
        "productLineItem": [{ "productId": "coins", "productOfferDetails": { "quantity": quantity } }], "purchaseStateContext": { "purchaseState": state },
        "purchaseCompletionTime": "2026-12-29T10:00:00Z", "obfuscatedExternalAccountId": ADA, "acknowledgementState": "ACKNOWLEDGEMENT_STATE_PENDING",
    })
}

#[test]
fn three_packs_from_play_are_three_and_come_back_once() {
    let mut server = Server::new();
    let about = |kind: i64| json!({ "oneTimeProductNotification": { "notificationType": kind, "purchaseToken": "t" } });
    *server.google.lock().unwrap() = Some(one_time("PENDING", 3));
    assert_eq!(server.claim_play(ADA, "t", ProductKind::Consumable).status, 503, "it waits for the cash");
    assert_eq!(server.play("m-0", about(1)).status, 200);
    assert_eq!(server.coins(ADA), 0);
    *server.google.lock().unwrap() = Some(one_time("PURCHASED", 3));
    for id in ["m-1", "m-1", "m-2"] {
        assert_eq!(server.play(id, about(1)).status, 200);
    }
    assert_eq!(server.claim_play(ADA, "t", ProductKind::Consumable).status, 200);
    assert_eq!(server.coins(ADA), 300);
    *server.google.lock().unwrap() = None;
    let voided = json!({ "voidedPurchaseNotification": { "purchaseToken": "t", "productType": 2, "refundType": 1 } });
    assert_eq!(server.play("m-3", voided.clone()).status, 503, "Pub/Sub brings it again");
    *server.google.lock().unwrap() = Some(one_time("CANCELLED", 3));
    for id in ["m-3", "m-3", "m-4"] {
        assert_eq!(server.play(id, voided.clone()).status, 200);
    }
    assert_eq!(server.coins(ADA), 0);
}

/// A license tester pays nothing.
#[test]
fn a_test_purchase_of_play_is_in_the_other_book() {
    let mut server = Server::new();
    let mut said = one_time("PURCHASED", 1);
    said["testPurchaseContext"] = json!({ "fopType": "TEST" });
    *server.google.lock().unwrap() = Some(said);
    assert_eq!(server.claim_play(ADA, "t", ProductKind::Consumable).status, 200);
    assert_eq!((server.coins(ADA), server.desk.book.balance(ADA, Environment::Sandbox, "coins")), (0, 100));
}

#[test]
fn a_message_for_another_app_is_refused_and_a_new_kind_is_kept() {
    let mut server = Server::new();
    assert_eq!(server.play("m", json!({ "packageName": "com.other" })).status, 400);
    assert_eq!(server.play("m", json!({ "testNotification": { "version": "1.0" } })).status, 200);
    assert_eq!(server.play("n", json!({ "pendingRefundReviewNotification": {} })).status, 200);
    assert_eq!(server.post(None, PLAY_PATH, "{}").status, 400);
}

/// The book is one document, so a small server can keep it as that.
#[test]
fn the_book_survives_a_restart() {
    let mut server = Server::new();
    let jws = server.transaction("7", "coins", json!({}));
    server.apple("n-1", "ONE_TIME_CHARGE", None, &jws, renewal());
    let saved = serde_json::to_string(&server.desk.book).unwrap();
    server.desk.book = serde_json::from_str(&saved).unwrap();
    server.apple("n-1", "ONE_TIME_CHARGE", None, &jws, renewal());
    server.claim(ADA, &jws);
    assert_eq!(server.coins(ADA), 100);
}

// ---- What the phone and the server say to each other. `plugins/store/tests/joined.rs` has both halves ----

#[test]
fn the_answer_names_what_this_server_has() {
    let mut server = Server::new();
    let jws = server.transaction("7", "coins", json!({}));
    let names = ["AppStore:Production:7", "AppStore:Production:8"];
    let claim = Claim { shop: Shop::AppStore, proof: Proof::Jws(jws.clone()), token: None, kind: ProductKind::Consumable };
    let reply = server.post(Some(ADA), ACCOUNT_PATH, &ask(Some(Act::Purchase(claim)), &names));
    let transaction = server.desk.apple.transaction(&jws, scion_store_server::apple::At::Signed).unwrap();
    let purchase = transaction.into_purchase(jws, scion_store_contract::Checked::Verified).unwrap();
    assert_eq!(held(&reply).known, [key(&purchase)], "the phone computes the same name");
    let reply = server.post(Some(BOB), ACCOUNT_PATH, &ask(None, &names));
    assert_eq!((held(&reply).known.len(), held(&reply).balances.len()), (0, 0), "and it is nobody else's to know");
}

#[test]
fn coins_are_spent_once_for_each_name() {
    let mut server = Server::new();
    let jws = server.transaction("7", "coins", json!({}));
    server.claim(ADA, &jws);
    let mut spends = |id: &str, units: u32| {
        let spend = spend(id, units);
        let name = spend.name();
        let held = held(&server.post(Some(&ADA.to_uppercase()), ACCOUNT_PATH, &ask(Some(Act::Spend(spend)), &[&name])));
        (!held.known.is_empty(), held.balances["coins"])
    };
    assert_eq!([spends("a", 60), spends("a", 60), spends("b", 60), spends("a", 61), spends("b", 40)], [(true, 40), (true, 40), (false, 40), (false, 40), (true, 0)]);
    // Whoever calls the book directly hears the same, although nothing is left.
    assert!(server.desk.book.spend(ADA, Environment::Production, &spend("a", 60)));
}

#[test]
fn a_question_for_another_account_than_the_sessions_does_nothing() {
    let mut server = Server::new();
    let claim = Claim { shop: Shop::AppStore, proof: Proof::Jws(server.transaction("7", "coins", json!({ "appAccountToken": null }))), token: None, kind: ProductKind::Consumable };
    let ask = |account: &str| serde_json::to_string(&Ask { account: Some(account.into()), world: Environment::Production, about: vec![], act: Some(Act::Purchase(claim.clone())) }).unwrap();
    assert_eq!(server.post(Some(BOB), ACCOUNT_PATH, &ask(ADA)).status, 401);
    assert_eq!((server.coins(ADA), server.coins(BOB)), (0, 0));
    assert_eq!(server.post(Some(ADA), ACCOUNT_PATH, &ask(&ADA.to_uppercase())).status, 200);
}

/// Swift writes a UUID in capitals.
#[test]
fn an_account_in_capitals_is_the_same_account() {
    let mut server = Server::new();
    let big = ADA.to_uppercase();
    let jws = server.transaction("7", "coins", json!({}));
    server.apple("n-1", "ONE_TIME_CHARGE", None, &jws, renewal());
    assert_eq!(server.claim(&big, &jws).status, 200);
    let unnamed = server.transaction("8", "coins", json!({ "appAccountToken": null }));
    assert_eq!((server.claim(&big, &unnamed).status, server.claim(ADA, &unnamed).status), (200, 200));
    assert_eq!((server.coins(ADA), server.coins(&big)), (200, 200));
}

/// The app is newer than the server. A yes would have the phone finish what nobody wrote down, and a refund that was thrown away
/// would be given later.
#[test]
fn a_product_that_this_server_does_not_know_comes_again() {
    let mut server = Server::new();
    let jws = server.transaction("7", "coins_500", json!({ "type": "Consumable" }));
    assert_eq!((server.claim(ADA, &jws).status, server.apple("n", "ONE_TIME_CHARGE", None, &jws, renewal()).status), (503, 503));
    let mut said = one_time("PURCHASED", 1);
    said["productLineItem"][0]["productId"] = "coins_500".into();
    *server.google.lock().unwrap() = Some(said);
    let about = json!({ "oneTimeProductNotification": { "notificationType": 1, "purchaseToken": "t" } });
    assert_eq!((server.claim_play(ADA, "t", ProductKind::Consumable).status, server.play("m", about).status), (503, 503));
    server.desk.catalog = Catalog::read("[store.products]\ncoins_500 = \"consumable coins 500\"\n").unwrap();
    assert_eq!((server.claim(ADA, &jws).status, server.coins(ADA)), (200, 500));
}

/// StoreKit kept it for longer than the certificate was good. Apple's own library takes it too, when it does not ask Apple.
#[test]
fn an_old_genuine_transaction_outlives_the_certificate_that_signed_it() {
    let mut server = Server::new();
    let signer = Signer::new(&Shape { signer_valid: ("240101000000Z", "250101000000Z"), ..Shape::default() });
    server.desk.apple = Verifier::new("dev.scion.demo", 42).with_root(&signer.root);
    server.signer = signer;
    let at = |server: &Server, ms: u64| server.transaction("7", "lifetime", json!({ "purchaseDate": ms, "signedDate": ms }));
    let (good, late) = (at(&server, 1_718_000_000_000), at(&server, NOW));
    assert_eq!(server.claim(ADA, &late).status, 422, "signed after the certificate was over");
    assert_eq!(server.claim(ADA, &good).status, 200);
    assert_eq!(server.apple("n", "ONE_TIME_CHARGE", None, &good, renewal()).status, 400, "what Apple sends by itself was signed just now");
}

/// As Google documents both moments of a replacement with `DEFERRED`.
#[test]
fn after_a_change_at_the_renewal_each_plan_has_its_own_end() {
    let mut server = Server::new();
    server.desk.catalog = Catalog::read("[store.products]\npro = \"subscription pro P1M\"\nbasic = \"subscription basic P1M play=basic/monthly\"\nmore = \"subscription basic P1Y play=basic/yearly\"\n").unwrap();
    let opens = |server: &Server| ["pro", "basic"].map(|name| server.desk.book.entitlement(&server.desk.catalog, ADA, Environment::Production, name, NOW).access.is_open());
    let says = |server: &mut Server, lines: Value| {
        *server.google.lock().unwrap() = Some(subscription("SUBSCRIPTION_STATE_ACTIVE", "", json!({ "linkedPurchaseToken": "old", "lineItems": lines })));
        assert_eq!(server.claim_play(ADA, "new", ProductKind::Subscription).status, 200);
    };
    let old = |until: &str, more: Value| json!({ "productId": "pro", "expiryTime": until, "autoRenewingPlan": {}, "deferredItemReplacement": more });
    says(&mut server, json!([old("2027-01-10T00:00:00Z", json!({ "productId": "basic" })), { "productId": "basic", "autoRenewingPlan": { "autoRenewEnabled": true } }]));
    assert_eq!(opens(&server), [true, false], "until the old one ends");
    let new = json!({ "productId": "basic", "expiryTime": "2027-12-20T00:00:00Z", "autoRenewingPlan": { "autoRenewEnabled": true }, "offerDetails": { "basePlanId": "yearly" } });
    says(&mut server, json!([old("2026-12-20T00:00:00Z", Value::Null), new]));
    assert_eq!(opens(&server), [false, true]);
    let entitlement = server.desk.book.entitlement(&server.desk.catalog, ADA, Environment::Production, "basic", NOW);
    assert_eq!((entitlement.product, entitlement.renews), (Some("more".into()), Some(true)), "Google says which plan it is");
    // Later the old one is not in the list at all.
    says(&mut server, json!([new]));
    assert_eq!(opens(&server), [false, true]);
}

/// The owner's ruling holds for a pack of three as for a part of a price: nothing is taken back unless the app says so.
#[test]
fn packs_that_play_paid_back_are_taken_if_the_app_says_so() {
    use scion_store_contract::access::PartialRefund;
    for (partial, left) in [(PartialRefund::KeepAll, [300, 300, 0]), (PartialRefund::TakeShare, [200, 100, 0]), (PartialRefund::EndAccess, [0, 0, 0])] {
        let mut server = Server::new();
        server.desk.catalog.partial_refund = partial;
        *server.google.lock().unwrap() = Some(one_time("PURCHASED", 3));
        server.claim_play(ADA, "t", ProductKind::Consumable);
        assert_eq!(server.coins(ADA), 300);
        for (refundable, left) in [2, 1, 0].into_iter().zip(left) {
            let mut said = one_time("PURCHASED", 3);
            said["productLineItem"][0]["productOfferDetails"]["refundableQuantity"] = refundable.into();
            *server.google.lock().unwrap() = Some(said);
            for _ in 0..2 {
                server.play("m-3", json!({ "voidedPurchaseNotification": { "purchaseToken": "t", "productType": 2, "refundType": 2 } }));
            }
            assert_eq!(server.coins(ADA), left, "{partial:?}, {refundable} left");
        }
    }
}

/// Nobody signs the number of a message, so it proves nothing that one was here before.
#[test]
fn a_forged_push_does_not_swallow_a_refund() {
    let mut server = Server::new();
    *server.google.lock().unwrap() = Some(one_time("PURCHASED", 1));
    server.claim_play(ADA, "t", ProductKind::Consumable);
    for about in [json!({ "testNotification": {} }), json!({ "oneTimeProductNotification": { "notificationType": 1, "purchaseToken": "t" } })] {
        assert_eq!(server.play("136969346945", about).status, 200);
    }
    *server.google.lock().unwrap() = Some(one_time("CANCELLED", 1));
    server.play("136969346945", json!({ "voidedPurchaseNotification": { "purchaseToken": "t", "productType": 2, "refundType": 1 } }));
    assert_eq!(server.coins(ADA), 0);
}

/// `RESCIND_CONSENT` has no purchase in it. It names the customer's app, and every purchase of theirs has that number too.
#[test]
fn what_no_code_can_decide_waits_for_a_person() {
    use scion_store_server::book::MatterKind;
    let mut server = Server::new();
    let jws = server.transaction("7", "lifetime", json!({ "appTransactionId": "704" }));
    server.claim(ADA, &jws);
    let app = server.signer.sign(&json!({ "bundleId": "dev.scion.demo", "appTransactionId": "704", "receiptType": "Production" }));
    let payload = server.signer.sign(&json!({
        "notificationType": "RESCIND_CONSENT", "notificationUUID": "n-9", "signedDate": NOW,
        "appData": { "bundleId": "dev.scion.demo", "appAppleId": 42, "environment": "Production", "signedAppTransactionInfo": app },
    }));
    for _ in 0..2 {
        assert_eq!(server.post(None, APPLE_PATH, &json!({ "signedPayload": payload }).to_string()).status, 200);
    }
    server.apple("n-10", "CONSUMPTION_REQUEST", None, &jws, renewal());
    // It is in the book, also after a restart, until somebody has seen to it.
    server.desk.book = serde_json::from_str(&serde_json::to_string(&server.desk.book).unwrap()).unwrap();
    let mut matters: Vec<(String, MatterKind, Vec<String>)> = server.desk.book.matters().map(|(id, matter)| (id.to_owned(), matter.kind, matter.accounts.clone())).collect();
    matters.sort_by_key(|(id, ..)| id.len());
    assert_eq!(matters, [("n-9".to_owned(), MatterKind::ConsentWithdrawn, vec![ADA.to_owned()]), ("n-10".to_owned(), MatterKind::AsksAboutUse, vec![ADA.to_owned()])]);
    assert!(server.desk.book.close_matter("n-9").is_some());
    assert_eq!(server.desk.book.matters().count(), 1);
}

#[test]
fn nobody_sends_this_server_a_novel() {
    let mut server = Server::new();
    let long = "x".repeat(scion_store_server::route::LONGEST_BODY + 1);
    for path in [ACCOUNT_PATH, APPLE_PATH, PLAY_PATH] {
        assert_eq!(server.post(Some(ADA), path, &long).status, 413);
    }
    let names: Vec<String> = (0..300).map(|n| n.to_string()).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    assert_eq!(server.post(Some(ADA), ACCOUNT_PATH, &ask(None, &names)).status, 400);
}

/// A log is read by more people than may ask about a purchase.
#[test]
fn what_opens_a_purchase_is_not_printed() {
    let token = "abcdefghijklmnopqrstuvwxyz0123456789";
    let call = scion_store_server::play::subscription("dev.scion.demo", token);
    let notice = scion_store_server::play::Notice::OneTime { token: token.into(), kind: 1 };
    assert!(!format!("{call:?} {notice:?}").contains("ijkl"), "{call:?} {notice:?}");
    assert!(call.url.ends_with(token));
}
