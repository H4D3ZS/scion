//! A certificate authority of the test's own, with chains in the shape of Apple's. No recorded payload of anybody.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, ECDSA_P384_SHA384_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
use serde_json::Value;

fn der(tag: u8, body: &[u8]) -> Vec<u8> {
    let length = body.len();
    let mut out = vec![tag];
    match length {
        0..=0x7f => out.push(length as u8),
        0x80..=0xff => out.extend([0x81, length as u8]),
        _ => out.extend([0x82, (length >> 8) as u8, length as u8]),
    }
    out.extend_from_slice(body);
    out
}

fn sequence(parts: &[Vec<u8>]) -> Vec<u8> {
    der(0x30, &parts.concat())
}

const P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const P384: &[u8] = &[0x2b, 0x81, 0x04, 0x00, 0x22];
const EC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const ECDSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x03];
pub const INTERMEDIATE: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x63, 0x64, 0x06, 0x02, 0x01];
pub const SIGNS_PURCHASES: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x63, 0x64, 0x06, 0x0b, 0x01];
/// Another purpose of Apple's: Developer ID.
pub const OTHER_PURPOSE: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x63, 0x64, 0x06, 0x01, 0x0d];

fn name(text: &str) -> Vec<u8> {
    let part = sequence(&[der(0x06, &[0x55, 0x04, 0x03]), der(0x0c, text.as_bytes())]);
    sequence(&[der(0x31, &part)])
}

struct Certificate<'a> {
    subject: &'a str,
    issuer: &'a str,
    public_key: &'a [u8],
    curve: &'a [u8],
    is_authority: bool,
    /// `YYMMDDHHMMSSZ`.
    valid: (&'a str, &'a str),
    marker: Option<&'a [u8]>,
}

impl Certificate<'_> {
    fn signed_by(&self, key: &EcdsaKeyPair) -> Vec<u8> {
        let algorithm = sequence(&[der(0x06, ECDSA_SHA384)]);
        let extension = |oid: &[u8], is_critical: bool, value: &[u8]| {
            let critical = if is_critical { der(0x01, &[0xff]) } else { Vec::new() };
            sequence(&[der(0x06, oid), critical, der(0x04, value)])
        };
        let constraints = if self.is_authority { sequence(&[der(0x01, &[0xff])]) } else { sequence(&[]) };
        let mut extensions = vec![extension(&[0x55, 0x1d, 0x13], true, &constraints)];
        extensions.extend(self.marker.map(|oid| extension(oid, false, &[0x05, 0x00])));
        let bits = |bytes: &[u8]| der(0x03, &[&[0], bytes].concat());
        let body = sequence(&[
            der(0xa0, &der(0x02, &[2])),
            der(0x02, &[7]),
            algorithm.clone(),
            name(self.issuer),
            sequence(&[der(0x17, self.valid.0.as_bytes()), der(0x17, self.valid.1.as_bytes())]),
            name(self.subject),
            sequence(&[sequence(&[der(0x06, EC_KEY), der(0x06, self.curve)]), bits(self.public_key)]),
            der(0xa3, &sequence(&extensions)),
        ]);
        let signature = key.sign(&SystemRandom::new(), &body).unwrap();
        sequence(&[body, algorithm, bits(signature.as_ref())])
    }
}

fn key(algorithm: &'static ring::signature::EcdsaSigningAlgorithm) -> EcdsaKeyPair {
    let random = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(algorithm, &random).unwrap();
    EcdsaKeyPair::from_pkcs8(algorithm, pkcs8.as_ref(), &random).unwrap()
}

/// Somebody who signs as Apple does.
pub struct Signer {
    pub root: Vec<u8>,
    pub chain: Vec<Vec<u8>>,
    key: EcdsaKeyPair,
}

pub struct Shape<'a> {
    pub signer_marker: Option<&'a [u8]>,
    pub intermediate_marker: Option<&'a [u8]>,
    pub intermediate_is_authority: bool,
    pub signer_valid: (&'a str, &'a str),
}

impl Default for Shape<'_> {
    fn default() -> Self {
        Self {
            signer_marker: Some(SIGNS_PURCHASES),
            intermediate_marker: Some(INTERMEDIATE),
            intermediate_is_authority: true,
            signer_valid: ("250101000000Z", "280101000000Z"),
        }
    }
}

impl Signer {
    pub fn new(shape: &Shape<'_>) -> Self {
        let (root, between, signer) = (key(&ECDSA_P384_SHA384_ASN1_SIGNING), key(&ECDSA_P384_SHA384_ASN1_SIGNING), key(&ECDSA_P256_SHA256_FIXED_SIGNING));
        let long = ("200101000000Z", "400101000000Z");
        let authority = |subject, public_key, marker, is_authority| Certificate { subject, issuer: "Test Root", public_key, curve: P384, is_authority, valid: long, marker };
        let root_der = authority("Test Root", root.public_key().as_ref(), None, true).signed_by(&root);
        let between_der = authority("Test Between", between.public_key().as_ref(), shape.intermediate_marker, shape.intermediate_is_authority).signed_by(&root);
        let signer_der = Certificate {
            subject: "Test Signer",
            issuer: "Test Between",
            public_key: signer.public_key().as_ref(),
            curve: P256,
            is_authority: false,
            valid: shape.signer_valid,
            marker: shape.signer_marker,
        }
        .signed_by(&between);
        Self { root: root_der.clone(), chain: vec![signer_der, between_der, root_der], key: signer }
    }

    pub fn sign(&self, payload: &Value) -> String {
        self.sign_as("ES256", &self.chain, payload)
    }

    pub fn sign_as(&self, algorithm: &str, chain: &[Vec<u8>], payload: &Value) -> String {
        let chain: Vec<String> = chain.iter().map(|der| STANDARD.encode(der)).collect();
        let header = serde_json::json!({ "alg": algorithm, "x5c": chain });
        let signed = format!("{}.{}", URL_SAFE_NO_PAD.encode(header.to_string()), URL_SAFE_NO_PAD.encode(payload.to_string()));
        let signature = self.key.sign(&SystemRandom::new(), signed.as_bytes()).unwrap();
        format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature))
    }
}
