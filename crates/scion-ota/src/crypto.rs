//! Ed25519 signing/verification, SHA-256 hashing, and `PatchManifest` schema.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use scion_wasm_abi::{ABI_VERSION, native_abi_fingerprint};

use crate::OtaError;

/// Signed metadata manifest accompanying an OTA `.wasm` hotfix (`patch-manifest.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchManifest {
    /// SemVer patch release string (e.g., `"1.0.1"`).
    pub version: String,
    /// Binary ABI wire version (`scion_wasm_abi::ABI_VERSION`).
    pub abi_version: u32,
    /// Deterministic SHA-256 fingerprint of the native host ABI required by this patch.
    pub native_abi_fingerprint: String,
    /// Lowercase 64-character SHA-256 hex digest of the raw `.wasm` payload.
    pub sha256: String,
    /// Lowercase 128-character hex Ed25519 signature over [`Self::signing_message`].
    pub ed25519_sig: String,
    /// Relative `.wasm` filename inside the OTA bundle (default `"patch.wasm"`).
    #[serde(default = "default_wasm_file")]
    pub wasm_file: String,
}

fn default_wasm_file() -> String {
    "patch.wasm".to_string()
}

impl PatchManifest {
    /// Returns the canonical byte message covered by `ed25519_sig`, cryptographically binding
    /// version, ABI version, native ABI fingerprint, and `.wasm` SHA-256 digest together.
    pub fn signing_message(&self) -> Vec<u8> {
        format!(
            "scion-ota-v1\n{}\n{}\n{}\n{}\n",
            self.version, self.abi_version, self.native_abi_fingerprint, self.sha256
        )
        .into_bytes()
    }
}

/// Computes the lowercase 64-character SHA-256 hex digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    encode_hex(&digest)
}

/// Encodes `bytes` as lowercase hexadecimal.
pub fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Decodes a hexadecimal string into raw bytes.
pub fn decode_hex(hex: &str) -> Result<Vec<u8>, OtaError> {
    let trimmed = hex.trim();
    if !trimmed.len().is_multiple_of(2) {
        return Err(OtaError::InvalidEncoding(format!(
            "hex string has odd length {}",
            trimmed.len()
        )));
    }
    let mut out = Vec::with_capacity(trimmed.len() / 2);
    let raw = trimmed.as_bytes();
    for pair in raw.as_chunks::<2>().0 {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> Result<u8, OtaError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        other => Err(OtaError::InvalidEncoding(format!(
            "invalid hex byte 0x{other:02x}"
        ))),
    }
}

/// Decodes a 64-character hex string into a fixed 32-byte array (Ed25519 secret or public key).
pub fn decode_hex_32(hex: &str) -> Result<[u8; 32], OtaError> {
    let bytes = decode_hex(hex)?;
    bytes.try_into().map_err(|v: Vec<u8>| {
        OtaError::InvalidEncoding(format!("expected 32 bytes (64 hex chars), got {}", v.len()))
    })
}

fn decode_hex_64(hex: &str) -> Result<[u8; 64], OtaError> {
    let bytes = decode_hex(hex)?;
    bytes.try_into().map_err(|v: Vec<u8>| {
        OtaError::InvalidEncoding(format!(
            "expected 64 bytes (128 hex chars), got {}",
            v.len()
        ))
    })
}

/// Generates a fresh cryptographically random Ed25519 `(secret_key, public_key)` pair using OS
/// entropy (`getrandom`).
pub fn generate_keypair() -> Result<([u8; 32], [u8; 32]), OtaError> {
    let mut secret = [0u8; 32];
    getrandom::getrandom(&mut secret)
        .map_err(|e| OtaError::Io(format!("OS CSPRNG failure: {e}")))?;
    let public = public_key_from_secret(&secret);
    Ok((secret, public))
}

/// Derives the 32-byte Ed25519 verifying (public) key corresponding to a 32-byte secret key.
pub fn public_key_from_secret(secret: &[u8; 32]) -> [u8; 32] {
    let signing = SigningKey::from_bytes(secret);
    signing.verifying_key().to_bytes()
}

/// Generates a cryptographically random lowercase 64-character hex string (32 bytes of OS
/// entropy). Used for `scion mcp` / `scion web dev` bearer session tokens (`SCION_MCP_TOKEN`).
pub fn random_hex_32() -> Result<String, OtaError> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|e| OtaError::Io(format!("OS CSPRNG failure: {e}")))?;
    Ok(encode_hex(&bytes))
}

/// Produces a detached Ed25519 signature over an arbitrary `message`, returned as a lowercase
/// 128-character hex string. The counterpart to [`verify_detached`]; used by `scion ship` / release
/// tooling to sign runner SDKs and `.scion-pkg` archives with a sidecar `.sig`.
pub fn sign_detached(secret_key: &[u8; 32], message: &[u8]) -> String {
    let signing = SigningKey::from_bytes(secret_key);
    encode_hex(&signing.sign(message).to_bytes())
}

/// Verifies a detached Ed25519 signature over an arbitrary `message` against `public_key`.
///
/// Used to authenticate downloaded runner SDKs (`ios-shell.app`, `ScionActivity.aar`) and
/// `.scion-pkg` archives (via a sidecar `.sig` file) **before** they are cached under
/// `~/.scion/cache/`. Uses `verify_strict` (rejects non-canonical / small-order points).
pub fn verify_detached(
    public_key: &[u8; 32],
    message: &[u8],
    signature: &[u8; 64],
) -> Result<(), OtaError> {
    let verifying = VerifyingKey::from_bytes(public_key).map_err(|_| OtaError::InvalidSignature)?;
    let sig = Signature::from_bytes(signature);
    verifying
        .verify_strict(message, &sig)
        .map_err(|_| OtaError::InvalidSignature)
}

/// Decodes a 128-character hex string into a fixed 64-byte Ed25519 signature array.
pub fn decode_hex_64_sig(hex: &str) -> Result<[u8; 64], OtaError> {
    decode_hex_64(hex)
}

/// Formats a 32-byte Ed25519 public key as a ready-to-embed Rust `const` declaration.
pub fn format_rust_public_key_const(public_key: &[u8; 32]) -> String {
    let mut lines = String::from("pub const SCION_OTA_PUBLIC_KEY: [u8; 32] = [\n");
    for chunk in public_key.chunks(8) {
        lines.push_str("    ");
        for (idx, b) in chunk.iter().enumerate() {
            if idx > 0 {
                lines.push(' ');
            }
            use std::fmt::Write;
            let _ = write!(&mut lines, "0x{b:02X},");
        }
        lines.push('\n');
    }
    lines.push_str("];\n");
    lines
}

/// Signs `wasm_bytes` with `secret_key` for `version`, producing a verified [`PatchManifest`]
/// bound to the current [`ABI_VERSION`] and [`native_abi_fingerprint()`].
pub fn sign_patch(
    secret_key: &[u8; 32],
    version: impl Into<String>,
    wasm_bytes: &[u8],
) -> PatchManifest {
    sign_patch_with_fingerprint(secret_key, version, wasm_bytes, native_abi_fingerprint())
}

/// Signs `wasm_bytes` with an explicit `native_abi_fingerprint` (useful for tests).
pub fn sign_patch_with_fingerprint(
    secret_key: &[u8; 32],
    version: impl Into<String>,
    wasm_bytes: &[u8],
    fingerprint: String,
) -> PatchManifest {
    let signing = SigningKey::from_bytes(secret_key);
    let mut manifest = PatchManifest {
        version: version.into(),
        abi_version: ABI_VERSION,
        native_abi_fingerprint: fingerprint,
        sha256: sha256_hex(wasm_bytes),
        ed25519_sig: String::new(),
        wasm_file: default_wasm_file(),
    };
    let sig = signing.sign(&manifest.signing_message());
    manifest.ed25519_sig = encode_hex(&sig.to_bytes());
    manifest
}

/// Strictly verifies a [`PatchManifest`] + raw `.wasm` payload against `public_key` and
/// `expected_native_abi_fingerprint` **before** a single Wasm byte is passed to `wasmi`.
pub fn verify_patch_manifest(
    public_key: &[u8; 32],
    manifest: &PatchManifest,
    wasm_bytes: &[u8],
    expected_native_abi_fingerprint: &str,
) -> Result<(), OtaError> {
    if manifest.abi_version != ABI_VERSION {
        return Err(OtaError::AbiVersionMismatch {
            expected: ABI_VERSION,
            actual: manifest.abi_version,
        });
    }
    if manifest.native_abi_fingerprint != expected_native_abi_fingerprint {
        return Err(OtaError::NativeAbiFingerprintMismatch {
            expected: expected_native_abi_fingerprint.to_string(),
            actual: manifest.native_abi_fingerprint.clone(),
        });
    }

    let actual_sha = sha256_hex(wasm_bytes);
    if actual_sha != manifest.sha256.trim().to_ascii_lowercase() {
        return Err(OtaError::HashMismatch {
            expected: manifest.sha256.clone(),
            actual: actual_sha,
        });
    }

    let verifying = VerifyingKey::from_bytes(public_key).map_err(|_| OtaError::InvalidSignature)?;
    let sig_bytes = decode_hex_64(&manifest.ed25519_sig).map_err(|_| OtaError::InvalidSignature)?;
    let signature = Signature::from_bytes(&sig_bytes);

    verifying
        .verify_strict(&manifest.signing_message(), &signature)
        .map_err(|_| OtaError::InvalidSignature)
}
