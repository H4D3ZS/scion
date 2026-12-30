//! Google's signature over a purchase, with a key of the test's own.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use scion_store_server::play::check_signature;

/// Made once with `openssl genrsa 2048`, `openssl dgst -sha1 -sign`, and thrown away. Only its public half is here.
const PUBLIC: &str = include_str!("fixtures/play_public_key.txt");
const SIGNATURE: &str = include_str!("fixtures/play_signature.txt");
const PURCHASE: &str = r#"{"orderId":"GPA.0000-0000-0000-00000","packageName":"dev.scion.demo","productId":"coins","purchaseTime":1798600000000,"purchaseState":0,"purchaseToken":"token","quantity":1,"acknowledged":false}"#;

#[test]
fn a_purchase_is_checked_byte_for_byte() {
    assert_eq!(check_signature(PURCHASE, SIGNATURE, PUBLIC), Ok(()));
    assert!(check_signature(&PURCHASE.replace("\"quantity\":1", "\"quantity\":9"), SIGNATURE, PUBLIC).is_err());
    assert!(check_signature(&format!("{PURCHASE} "), SIGNATURE, PUBLIC).is_err());
    let mut other = STANDARD.decode(SIGNATURE.trim()).unwrap();
    other[10] ^= 1;
    assert!(check_signature(PURCHASE, &STANDARD.encode(other), PUBLIC).is_err());
    for key in ["", "AAAA", "not base64!"] {
        assert!(check_signature(PURCHASE, SIGNATURE, key).is_err(), "{key}");
    }
}
