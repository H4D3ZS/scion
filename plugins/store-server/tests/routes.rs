//! The three routes: the same purchase three ways, twice, late and in the wrong order.

#[allow(dead_code, reason = "the other test uses the rest")]
mod common;

use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use common::{Shape, Signer};
use scion_store_contract::access::{Access, Without};
use scion_store_contract::catalog::Catalog;
use scion_store_contract::claim::{Claim, Claimed};
use scion_store_contract::{Environment, ProductKind, Proof, Shop};
use scion_store_server::apple::Verifier;
use scion_store_server::book::Book;
use scion_store_server::play::{OneTime, Subscription, Told};
use scion_store_server::route::{APPLE_PATH, CLAIM_PATH, Desk, PLAY_PATH, Reply};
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
        let claim = Claim { shop: Shop::AppStore, proof: Proof::Jws(jws.to_owned()), token: String::new(), products: Vec::new(), kind: ProductKind::Consumable };
        self.post(Some(account), CLAIM_PATH, &serde_json::to_string(&claim).unwrap())
    }

    fn claim_play(&mut self, account: &str, token: &str, kind: ProductKind) -> Reply {
        let claim = Claim { shop: Shop::Play, proof: Proof::None, token: token.into(), products: Vec::new(), kind };
        self.post(Some(account), CLAIM_PATH, &serde_json::to_string(&claim).unwrap())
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
        self.desk.book.of(account, Environment::Production).balances.get("coins").copied().unwrap_or(0)
    }

    fn access(&self, account: &str) -> Access {
        self.desk.book.entitlement(&self.desk.catalog, account, Environment::Production, "pro", NOW).access
    }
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
        assert_eq!(serde_json::from_str::<Claimed>(&reply.body).unwrap().balances["coins"], 100);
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
    assert!(server.desk.book.spend(ADA, Environment::Production, "coins", 30));
    let refunded = server.transaction("7", "coins", json!({ "revocationDate": NOW + 5, "revocationReason": 0, "signedDate": NOW + 5 }));
    for uuid in ["r-1", "r-1", "r-2"] {
        server.apple(uuid, "REFUND", None, &refunded, renewal());
    }
    assert_eq!(server.coins(ADA), -30, "it was spent before it was refunded");
    assert!(!server.desk.book.spend(ADA, Environment::Production, "coins", 1));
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
    assert_eq!(serde_json::from_str::<Claimed>(&reply.body).unwrap().balances["coins"], 100);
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
    let fake = Claim { shop: Shop::AppStore, proof: Proof::None, token: String::new(), products: vec!["lifetime".into()], kind: ProductKind::Unlock };
    assert_eq!(server.post(Some(ADA), CLAIM_PATH, &serde_json::to_string(&fake).unwrap()).status, 422);
    let jws = server.transaction("1", "lifetime", json!({}));
    let claim = serde_json::to_string(&Claim { proof: Proof::Jws(jws), ..fake }).unwrap();
    assert_eq!(server.post(None, CLAIM_PATH, &claim).status, 401);
    assert_eq!(server.post(Some(ADA), CLAIM_PATH, "{").status, 400);
    assert_eq!(server.post(None, APPLE_PATH, &json!({ "signedPayload": "a.b.c" }).to_string()).status, 400);
    assert_eq!(server.desk.answer(Some(ADA), "GET", CLAIM_PATH, "", NOW).status, 405);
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
    let claimed = server.desk.book.of(ADA, Environment::Production);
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
    assert_eq!((server.coins(ADA), server.desk.book.of(ADA, Environment::Sandbox).balances["coins"]), (0, 100));
}

#[test]
fn a_message_for_another_app_is_refused_and_a_new_kind_is_kept() {
    let mut server = Server::new();
    assert_eq!(server.play("m", json!({ "packageName": "com.other" })).status, 400);
    assert_eq!(server.play("m", json!({ "testNotification": { "version": "1.0" } })).status, 200);
    assert_eq!(server.play("n", json!({ "somethingOf2028": {} })).status, 200);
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
