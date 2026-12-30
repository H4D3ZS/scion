//! What Apple signed is believed, and nothing that only looks like it.

mod common;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::{OTHER_PURPOSE, Shape, Signer};
use scion_store_contract::Environment;
use scion_store_server::apple::api::Key;
use scion_store_server::apple::{At, Revocation, Verifier};
use scion_store_server::{Doubt, Wrong};
use serde_json::{Value, json};

/// 30 December 2026.
const NOW: u64 = 1_798_600_000_000;

fn transaction() -> Value {
    json!({
        "transactionId": "2", "originalTransactionId": "1", "bundleId": "dev.scion.demo", "productId": "monthly", "type": "Auto-Renewable Subscription",
        "purchaseDate": NOW, "expiresDate": NOW + 1, "signedDate": NOW, "environment": "Production",
    })
}

fn verifier(signer: &Signer) -> Verifier {
    Verifier::new("dev.scion.demo", 42).with_root(&signer.root)
}

fn wrong(verifier: &Verifier, jws: &str) -> Wrong {
    match verifier.transaction(jws, At::Now(NOW)) {
        Err(Doubt::Failed(wrong)) => wrong,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_transaction_of_this_app_is_read() {
    let signer = Signer::new(&Shape::default());
    // Several, because a signature is shorter when its numbers happen to be.
    for _ in 0..64 {
        let read = verifier(&signer).transaction(&signer.sign(&transaction()), At::Now(NOW)).unwrap();
        assert_eq!((read.transaction_id.as_str(), read.product_id.as_str()), ("2", "monthly"));
    }
}

#[test]
fn one_changed_letter_is_noticed() {
    let signer = Signer::new(&Shape::default());
    let (verifier, jws) = (verifier(&signer), signer.sign(&transaction()));
    let parts: Vec<&str> = jws.split('.').collect();
    let other = URL_SAFE_NO_PAD.encode(transaction().to_string().replace("monthly", "forever"));
    assert_eq!(wrong(&verifier, &format!("{}.{other}.{}", parts[0], parts[2])), Wrong::Signature);
    for text in ["", "a.b", "a.b.c.d", "!.!.!", &format!("{}.{}.", parts[0], parts[1]), &"a".repeat(300_000)] {
        assert!(matches!(wrong(&verifier, text), Wrong::Form(_)), "{}", &text[..text.len().min(20)]);
    }
}

/// The oldest trick with signed tokens: the message says how it wants to be checked.
#[test]
fn the_message_does_not_choose_how_it_is_checked() {
    let signer = Signer::new(&Shape::default());
    for algorithm in ["none", "HS256", "RS256", "es256", ""] {
        assert_eq!(wrong(&verifier(&signer), &signer.sign_as(algorithm, &signer.chain, &transaction())), Wrong::Algorithm, "{algorithm}");
    }
}

/// A chain that is whole and right, and leads to a root of its own.
#[test]
fn the_root_in_the_message_is_not_believed() {
    let (apple, stranger) = (Signer::new(&Shape::default()), Signer::new(&Shape::default()));
    assert!(matches!(wrong(&verifier(&apple), &stranger.sign(&transaction())), Wrong::Chain(_)));
    // With Apple's real root nobody but Apple gets in.
    assert!(matches!(wrong(&Verifier::new("dev.scion.demo", 42), &apple.sign(&transaction())), Wrong::Chain(_)));
    // The stranger's signer, under the certificates of the other.
    let mixed = [stranger.chain[0].clone(), apple.chain[1].clone(), apple.chain[2].clone()];
    assert!(matches!(wrong(&verifier(&apple), &stranger.sign_as("ES256", &mixed, &transaction())), Wrong::Chain(_)));
}

/// Apple gives certificates to every developer. They lead to its root too.
#[test]
fn a_certificate_for_something_else_does_not_sign_purchases() {
    for shape in [
        Shape { signer_marker: Some(OTHER_PURPOSE), ..Shape::default() },
        Shape { signer_marker: None, ..Shape::default() },
        Shape { intermediate_marker: None, ..Shape::default() },
    ] {
        let signer = Signer::new(&shape);
        assert_eq!(wrong(&verifier(&signer), &signer.sign(&transaction())), Wrong::Purpose);
    }
    let signer = Signer::new(&Shape { intermediate_is_authority: false, ..Shape::default() });
    assert!(matches!(wrong(&verifier(&signer), &signer.sign(&transaction())), Wrong::Chain(_)));
}

#[test]
fn a_certificate_has_its_time() {
    let signer = Signer::new(&Shape { signer_valid: ("240101000000Z", "250101000000Z"), ..Shape::default() });
    let old = |signed: u64| {
        let mut payload = transaction();
        payload["signedDate"] = signed.into();
        signer.sign(&payload)
    };
    let verifier = verifier(&signer);
    assert!(matches!(wrong(&verifier, &old(NOW)), Wrong::Chain(_)));
    let in_2024 = 1_718_000_000_000;
    assert!(verifier.transaction(&old(in_2024), At::Signed).is_ok(), "stored long ago, and good then");
    assert!(verifier.transaction(&old(NOW), At::Signed).is_err());
}

#[test]
fn nobody_who_answers_about_revocation_is_not_a_yes() {
    let signer = Signer::new(&Shape::default());
    for (says, is_so) in [(Revocation::Good, "Ok"), (Revocation::Revoked, "Failed(Revoked)"), (Revocation::NoAnswer, "Inconclusive")] {
        let verifier = verifier(&signer).asking_revocation(move |certificates| {
            assert_eq!(certificates.len(), 2);
            says
        });
        let read = format!("{:?}", verifier.transaction(&signer.sign(&transaction()), At::Now(NOW)));
        assert!(read.contains(is_so), "{says:?}: {read}");
    }
}

#[test]
fn another_app_and_another_world_are_refused() {
    let signer = Signer::new(&Shape::default());
    let with = |key: &str, value: &str| {
        let mut payload = transaction();
        payload[key] = value.into();
        signer.sign(&payload)
    };
    let verifier = verifier(&signer);
    assert_eq!(wrong(&verifier, &with("bundleId", "com.other.app")), Wrong::App("com.other.app".into()));
    assert_eq!(wrong(&verifier, &with("environment", "Xcode")), Wrong::Environment(Environment::Xcode));
    assert_eq!(wrong(&verifier, &with("environment", "Mars")), Wrong::Environment(Environment::Unknown));
    // TestFlight and App Review buy in the sandbox. A server that refuses it gets the app rejected.
    assert!(verifier.transaction(&with("environment", "Sandbox"), At::Now(NOW)).is_ok());
}

/// What Xcode signs has one certificate that signed itself.
#[test]
fn xcode_is_believed_only_by_a_server_that_was_told_so() {
    let signer = Signer::new(&Shape::default());
    let mut payload = transaction();
    payload["environment"] = "Xcode".into();
    let alone = signer.sign_as("ES256", &signer.chain[..1], &payload);
    assert_eq!(wrong(&verifier(&signer), &alone), Wrong::Environment(Environment::Xcode));
    assert!(verifier(&signer).trusting_xcode(&signer.chain[0]).transaction(&alone, At::Now(NOW)).is_ok());
    let stranger = Signer::new(&Shape::default());
    assert_eq!(wrong(&verifier(&signer).trusting_xcode(&stranger.chain[0]), &alone), Wrong::Environment(Environment::Xcode));
}

/// The transaction inside a notification is signed by itself, and checked by itself.
#[test]
fn a_notification_is_only_as_good_as_what_is_in_it() {
    let (signer, stranger) = (Signer::new(&Shape::default()), Signer::new(&Shape::default()));
    let notification = |info: String, app: u64| {
        signer.sign(&json!({
            "notificationType": "DID_RENEW", "notificationUUID": "u-1", "signedDate": NOW,
            "data": { "bundleId": "dev.scion.demo", "appAppleId": app, "environment": "Production", "status": 1, "signedTransactionInfo": info },
        }))
    };
    let verifier = verifier(&signer);
    let read = verifier.notification(&notification(signer.sign(&transaction()), 42), At::Now(NOW)).unwrap();
    assert_eq!(read.data.unwrap().transaction.unwrap().transaction_id, "2");
    assert!(verifier.notification(&notification(stranger.sign(&transaction()), 42), At::Now(NOW)).is_err());
    assert_eq!(verifier.notification(&notification(signer.sign(&transaction()), 43), At::Now(NOW)), Err(Doubt::Failed(Wrong::App("43".into()))));
}

#[test]
fn the_token_for_apples_api_is_what_apple_asks_for() {
    use ring::signature::{ECDSA_P256_SHA256_FIXED, ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair, UnparsedPublicKey};
    let random = ring::rand::SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random).unwrap();
    let body = base64::engine::general_purpose::STANDARD.encode(pkcs8.as_ref());
    let label = ["PRIVATE", "KEY"].join(" ");
    let key = Key::from_p8(&format!("-----BEGIN {label}-----\n{}\n{}\n-----END {label}-----\n", &body[..64], &body[64..]), "K1", "I1", "dev.scion.demo").unwrap();
    let token = key.token(NOW).unwrap();
    let (signed, signature) = token.rsplit_once('.').unwrap();
    let public = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &random).unwrap().public_key().as_ref().to_vec();
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, public).verify(signed.as_bytes(), &URL_SAFE_NO_PAD.decode(signature).unwrap()).unwrap();
    let part = |at: usize| -> Value { serde_json::from_slice(&URL_SAFE_NO_PAD.decode(signed.split('.').nth(at).unwrap()).unwrap()).unwrap() };
    assert_eq!(part(0), json!({ "alg": "ES256", "kid": "K1", "typ": "JWT" }));
    assert_eq!(part(1), json!({ "iss": "I1", "iat": NOW / 1000, "exp": NOW / 1000 + 300, "aud": "appstoreconnect-v1", "bid": "dev.scion.demo" }));
    assert_eq!(format!("{key:?}"), "Key { id: \"K1\", .. }");
    assert!(Key::from_p8("nonsense!", "K1", "I1", "b").is_err());
}
