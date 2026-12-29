//! Ed25519 signing/verification, SHA-256 hashing, and `PatchManifest` schema.

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use scion_wasm_abi::{ABI_VERSION, native_abi_fingerprint};

use crate::OtaError;
use crate::manager::{compare_versions, is_version};

/// The manifest format this crate signs and accepts. Format 1 signed neither the app nor the
/// channel, so it is refused.
pub const MANIFEST_FORMAT: u32 = 2;

/// Largest `app.wasm` a device accepts, checked before the file is held in memory.
pub const MAX_PATCH_BYTES: u64 = 64 * 1024 * 1024;

/// Longest time from issue to expiry that a device accepts.
pub const MAX_VALIDITY_SECS: u64 = 366 * DAY_SECS;

/// Time from issue to expiry unless the signer chooses another.
pub const DEFAULT_VALIDITY_SECS: u64 = 90 * DAY_SECS;

/// How far a device's clock may be behind the signer's.
const CLOCK_TOLERANCE_SECS: u64 = DAY_SECS;

const DAY_SECS: u64 = 24 * 60 * 60;

/// Starts every signed manifest message, so that a signature over anything else is not one.
const SIGNING_DOMAIN: &[u8] = b"scion-ota-manifest-v2\0";

/// Signed description of an OTA `app.wasm` (`patch-manifest.json`).
///
/// The signature covers every other field, and a field this type does not have is an error, so
/// nothing in the file is unauthenticated.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchManifest {
    /// [`MANIFEST_FORMAT`].
    pub format: u32,
    /// Bundle or application identifier of the only app that may run the patch.
    pub app_id: String,
    /// The only release channel that may run it, such as `"production"`.
    pub channel: String,
    /// SemVer patch release string (e.g., `"1.0.1"`).
    pub version: String,
    /// Oldest native app version that may run it.
    pub min_native_version: String,
    /// Binary ABI wire version (`scion_wasm_abi::ABI_VERSION`).
    pub abi_version: u32,
    /// Deterministic SHA-256 fingerprint of the native host ABI required by this patch.
    pub native_abi_fingerprint: String,
    /// Lowercase 64-character SHA-256 hex digest of the raw `.wasm` payload.
    pub sha256: String,
    /// Length of the payload in bytes.
    pub size: u64,
    /// When it was signed, in Unix seconds.
    pub issued_at: u64,
    /// When it stops being accepted, in Unix seconds.
    pub expires_at: u64,
    /// [`key_id`] of the key that signed it.
    pub key_id: String,
    /// Lowercase 128-character hex Ed25519 signature over [`Self::signing_message`].
    pub ed25519_sig: String,
}

impl PatchManifest {
    /// Reads a `patch-manifest.json`.
    pub fn parse(json: &[u8]) -> Result<Self, OtaError> {
        #[derive(Deserialize)]
        struct Probe {
            // Format 1 did not say what it was.
            #[serde(default = "first_format")]
            format: u32,
        }
        fn first_format() -> u32 {
            1
        }
        let invalid = |e: serde_json::Error| OtaError::InvalidManifest(e.to_string());
        let Probe { format } = serde_json::from_slice(json).map_err(invalid)?;
        if format != MANIFEST_FORMAT {
            return Err(OtaError::UnsupportedFormat(format));
        }
        serde_json::from_slice(json).map_err(invalid)
    }

    /// The bytes `ed25519_sig` signs: a tag naming the format, then every other field in a fixed
    /// order. A string is its length and its bytes, and a number is 8 bytes, all little-endian, so
    /// two different manifests never have the same message.
    pub fn signing_message(&self) -> Vec<u8> {
        let mut message = SIGNING_DOMAIN.to_vec();
        for text in [
            &self.app_id,
            &self.channel,
            &self.version,
            &self.min_native_version,
            &self.native_abi_fingerprint,
            &self.sha256,
            &self.key_id,
        ] {
            message.extend((text.len() as u64).to_le_bytes());
            message.extend(text.as_bytes());
        }
        for number in [
            u64::from(self.format),
            u64::from(self.abi_version),
            self.size,
            self.issued_at,
            self.expires_at,
        ] {
            message.extend(number.to_le_bytes());
        }
        message
    }

    /// Signs the manifest as it is with `secret_key`, setting `key_id` and `ed25519_sig`.
    pub fn sign(&mut self, secret_key: &[u8; 32]) {
        self.key_id = key_id(&public_key_from_secret(secret_key));
        self.ed25519_sig = sign_detached(secret_key, &self.signing_message());
    }
}

/// What a patch is signed for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchTarget {
    /// Bundle or application identifier.
    pub app_id: String,
    /// Release channel.
    pub channel: String,
    /// Oldest native app version that may run the patch.
    pub min_native_version: String,
    /// When it is signed, in Unix seconds.
    pub issued_at: u64,
    /// When it stops being accepted, in Unix seconds.
    pub expires_at: u64,
}

impl PatchTarget {
    /// A patch signed now, for [`DEFAULT_VALIDITY_SECS`].
    pub fn new(
        app_id: impl Into<String>,
        channel: impl Into<String>,
        min_native_version: impl Into<String>,
    ) -> Self {
        let issued_at = unix_now();
        Self {
            app_id: app_id.into(),
            channel: channel.into(),
            min_native_version: min_native_version.into(),
            issued_at,
            expires_at: issued_at.saturating_add(DEFAULT_VALIDITY_SECS),
        }
    }
}

/// The app a device runs, which a patch has to be signed for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIdentity {
    app_id: String,
    channel: String,
    native_version: String,
}

impl AppIdentity {
    /// `app_id` is the bundle or application identifier, `channel` the release channel of this
    /// build, and `native_version` the version of the native app, which no patch may be older than.
    pub fn new(
        app_id: impl Into<String>,
        channel: impl Into<String>,
        native_version: impl Into<String>,
    ) -> Self {
        Self {
            app_id: app_id.into(),
            channel: channel.into(),
            native_version: native_version.into(),
        }
    }

    /// The native app's version.
    pub fn native_version(&self) -> &str {
        &self.native_version
    }

    fn require_complete(&self) -> Result<(), OtaError> {
        let problem = if self.app_id.trim().is_empty() {
            "the app id is empty".to_string()
        } else if self.channel.trim().is_empty() {
            "the channel is empty".to_string()
        } else if !is_version(&self.native_version) {
            format!("the native version {:?} is not a version", self.native_version)
        } else {
            return Ok(());
        };
        Err(OtaError::InvalidIdentity(problem))
    }
}

/// The public keys an app accepts patches from.
///
/// To rotate, release an app that has both keys, sign with the new one, and drop the old one in a
/// later release. To revoke a leaked key, release an app that lists it in [`Self::with_revoked`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrustedKeys {
    keys: Vec<[u8; 32]>,
    revoked: BTreeSet<String>,
}

impl TrustedKeys {
    /// Trusts `public_key` only.
    pub fn new(public_key: [u8; 32]) -> Self {
        Self::default().with_key(public_key)
    }

    /// Trusts `public_key` too.
    pub fn with_key(mut self, public_key: [u8; 32]) -> Self {
        self.keys.push(public_key);
        self
    }

    /// Refuses everything `public_key` signed, installed patches included, even if it is also a
    /// trusted key. Its patches no longer count as versions this device has seen either, so a thief
    /// cannot block updates by signing a very high version.
    pub fn with_revoked(mut self, public_key: [u8; 32]) -> Self {
        self.revoked.insert(key_id(&public_key));
        self
    }

    pub(crate) fn is_revoked(&self, key_id: &str) -> bool {
        self.revoked.contains(key_id)
    }

    fn find(&self, id: &str) -> Result<&[u8; 32], OtaError> {
        if self.is_revoked(id) {
            return Err(OtaError::RevokedKey(id.to_string()));
        }
        self.keys
            .iter()
            .find(|key| key_id(key) == id)
            .ok_or_else(|| OtaError::UnknownKey(id.to_string()))
    }
}

impl From<[u8; 32]> for TrustedKeys {
    fn from(public_key: [u8; 32]) -> Self {
        Self::new(public_key)
    }
}

/// Names a public key in a manifest: the SHA-256 of the key, in hex.
pub fn key_id(public_key: &[u8; 32]) -> String {
    sha256_hex(public_key)
}

/// The device's clock in Unix seconds, or 0 if it is before 1970.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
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

/// Signs `wasm_bytes` with `secret_key` as patch `version` of `target`, for hosts with the current
/// [`ABI_VERSION`] and [`native_abi_fingerprint()`].
pub fn sign_patch(
    secret_key: &[u8; 32],
    target: &PatchTarget,
    version: impl Into<String>,
    wasm_bytes: &[u8],
) -> PatchManifest {
    let mut manifest = PatchManifest {
        format: MANIFEST_FORMAT,
        app_id: target.app_id.clone(),
        channel: target.channel.clone(),
        version: version.into(),
        min_native_version: target.min_native_version.clone(),
        abi_version: ABI_VERSION,
        native_abi_fingerprint: native_abi_fingerprint(),
        sha256: sha256_hex(wasm_bytes),
        size: wasm_bytes.len() as u64,
        issued_at: target.issued_at,
        expires_at: target.expires_at,
        key_id: String::new(),
        ed25519_sig: String::new(),
    };
    manifest.sign(secret_key);
    manifest
}

/// Checks that a trusted key signed `manifest`, that it is for `app` and valid at `now` (Unix
/// seconds), and that `wasm_bytes` are the payload it describes.
///
/// The signature comes first: no other field means anything until it holds. Whether the version may
/// replace what the device already has is for [`crate::OtaManager`], which remembers that.
pub fn verify_patch_manifest(
    keys: &TrustedKeys,
    app: &AppIdentity,
    now: u64,
    manifest: &PatchManifest,
    wasm_bytes: &[u8],
    expected_native_abi_fingerprint: &str,
) -> Result<(), OtaError> {
    app.require_complete()?;
    if manifest.format != MANIFEST_FORMAT {
        return Err(OtaError::UnsupportedFormat(manifest.format));
    }
    let public_key = keys.find(&manifest.key_id)?;
    let signature =
        decode_hex_64(&manifest.ed25519_sig).map_err(|_| OtaError::InvalidSignature)?;
    verify_detached(public_key, &manifest.signing_message(), &signature)?;

    if manifest.app_id != app.app_id {
        return Err(OtaError::WrongApp {
            expected: app.app_id.clone(),
            actual: manifest.app_id.clone(),
        });
    }
    if manifest.channel != app.channel {
        return Err(OtaError::WrongChannel {
            expected: app.channel.clone(),
            actual: manifest.channel.clone(),
        });
    }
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
    if !is_version(&manifest.min_native_version)
        || compare_versions(&app.native_version, &manifest.min_native_version).is_lt()
    {
        return Err(OtaError::NativeTooOld {
            required: manifest.min_native_version.clone(),
            actual: app.native_version.clone(),
        });
    }

    let validity = manifest.expires_at.saturating_sub(manifest.issued_at);
    if validity == 0 || validity > MAX_VALIDITY_SECS {
        return Err(OtaError::InvalidManifest(format!(
            "valid for {validity} seconds; the limit is {MAX_VALIDITY_SECS}"
        )));
    }
    if manifest.issued_at > now.saturating_add(CLOCK_TOLERANCE_SECS) {
        return Err(OtaError::NotYetValid {
            issued_at: manifest.issued_at,
            now,
        });
    }
    if now >= manifest.expires_at {
        return Err(OtaError::Expired {
            expires_at: manifest.expires_at,
            now,
        });
    }

    let size = wasm_bytes.len() as u64;
    if size > MAX_PATCH_BYTES {
        return Err(OtaError::TooLarge {
            limit: MAX_PATCH_BYTES,
        });
    }
    if size != manifest.size {
        return Err(OtaError::SizeMismatch {
            expected: manifest.size,
            actual: size,
        });
    }
    let actual = sha256_hex(wasm_bytes);
    if actual != manifest.sha256 {
        return Err(OtaError::HashMismatch {
            expected: manifest.sha256.clone(),
            actual,
        });
    }
    Ok(())
}
