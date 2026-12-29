//! Fixed Ed25519 vectors, so a new release of the signature crate cannot change what installed apps
//! accept or what `scion` signs.

use scion_ota::{
    OtaError, crypto::decode_hex, decode_hex_32, decode_hex_64_sig, encode_hex, public_key_from_secret,
    sign_detached, verify_detached,
};

/// RFC 8032, section 7.1, test 2.
const SECRET: &str = "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb";
const PUBLIC: &str = "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c";
const MESSAGE: &str = "72";
const SIGNATURE: &str = "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
                         085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00";

fn verify(public: &str, signature: &str) -> Result<(), OtaError> {
    verify_detached(
        &decode_hex_32(public).unwrap(),
        &decode_hex(MESSAGE).unwrap(),
        &decode_hex_64_sig(signature).unwrap(),
    )
}

#[test]
fn matches_rfc_8032() {
    let secret = decode_hex_32(SECRET).unwrap();
    assert_eq!(encode_hex(&public_key_from_secret(&secret)), PUBLIC);
    assert_eq!(sign_detached(&secret, &decode_hex(MESSAGE).unwrap()), SIGNATURE);
    verify(PUBLIC, SIGNATURE).unwrap();
}

/// The same signature with the group order added to its second half. It satisfies the equation, and
/// accepting it would let anyone make a second valid signature from the first.
#[test]
fn rejects_a_malleated_signature() {
    let malleated = "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
                     f52db7415978abc61b2c2eb6aeebfca0387b2eaeb4302aeeb00d291612bb0c10";
    assert!(matches!(verify(PUBLIC, malleated), Err(OtaError::InvalidSignature)));
}

/// With the identity as public key, one fixed signature fits every message.
#[test]
fn rejects_a_small_order_key() {
    let identity = format!("01{}", "00".repeat(31));
    let signature = format!("{identity}{}", "00".repeat(32));
    assert!(matches!(verify(&identity, &signature), Err(OtaError::InvalidSignature)));
}
