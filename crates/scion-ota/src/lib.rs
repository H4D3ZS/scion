//! Signed interpreted OTA hotfix engine (`wasmi` bytecode
//! interpreter, zero JIT, Ed25519 + SHA-256 verification, atomic `pending_patch.lock`
//! boot-crash rollback to built-in native AOT Rust).
//!
//! # Execution model
//! - Uses `wasmi` (100% pure Rust bytecode interpreter; ZERO JIT / executable W^X memory pages).
//! - Verifies `PatchManifest` Ed25519 signature, SHA-256 digest, `ABI_VERSION`, and
//!   `native_abi_fingerprint()` BEFORE loading a single Wasm byte.
//! - Sandboxed host imports expose ONLY `host_measure_text`, `host_emit_effect`, and `host_log`
//!   (never raw `objc2`, `JNIEnv`, or `.with_native_view`).
//! - Strictly opt-in via `scion-ui`'s `ota` Cargo feature.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod crypto;
pub mod manager;
pub mod runtime;

pub use crypto::{
    PatchManifest, decode_hex_32, encode_hex, format_rust_public_key_const, generate_keypair,
    public_key_from_secret, sha256_hex, sign_patch, verify_patch_manifest,
};
pub use manager::{OtaBootOutcome, OtaManager};
pub use runtime::OtaSession;

use std::fmt;

/// Unified error returned by `scion-ota` verification, `wasmi` execution, and rollback logic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OtaError {
    /// Ed25519 cryptographic signature failed verification against the embedded public key.
    InvalidSignature,
    /// SHA-256 hash of `.wasm` bytes did not match `PatchManifest::sha256`.
    HashMismatch {
        /// Expected hex digest declared in `PatchManifest`.
        expected: String,
        /// Actual SHA-256 hex digest computed from the `.wasm` payload.
        actual: String,
    },
    /// Guest `ABI_VERSION` did not match host `scion_wasm_abi::ABI_VERSION`.
    AbiVersionMismatch {
        /// Expected host ABI version.
        expected: u32,
        /// Version declared by manifest or guest export.
        actual: u32,
    },
    /// Manifest `native_abi_fingerprint` did not match the running native binary's ABI fingerprint.
    NativeAbiFingerprintMismatch {
        /// Fingerprint compiled into the host binary.
        expected: String,
        /// Fingerprint declared by the OTA patch manifest.
        actual: String,
    },
    /// Patch was previously flagged bad after trapping or crashing during boot.
    PreviousBootCrashed(String),
    /// Invalid hexadecimal key or signature encoding.
    InvalidEncoding(String),
    /// WebAssembly validation, instantiation, or runtime execution trap inside `wasmi`.
    WasmTrap(String),
    /// Binary ABI codec error decoding guest output.
    CodecError(String),
    /// Filesystem I/O error reading/writing rollback markers or manifests.
    Io(String),
}

impl fmt::Display for OtaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSignature => write!(f, "OTA patch Ed25519 signature verification failed"),
            Self::HashMismatch { expected, actual } => {
                write!(
                    f,
                    "OTA patch SHA-256 mismatch: expected {expected}, got {actual}"
                )
            }
            Self::AbiVersionMismatch { expected, actual } => {
                write!(
                    f,
                    "OTA ABI version mismatch: expected v{expected}, got v{actual}"
                )
            }
            Self::NativeAbiFingerprintMismatch { expected, actual } => write!(
                f,
                "OTA native_abi_fingerprint mismatch: host={expected}, patch={actual} (native store update required)"
            ),
            Self::PreviousBootCrashed(hash) => {
                write!(
                    f,
                    "OTA patch {hash} previously crashed on boot; rolled back to native AOT"
                )
            }
            Self::InvalidEncoding(msg) => write!(f, "OTA key/signature encoding error: {msg}"),
            Self::WasmTrap(msg) => write!(f, "OTA Wasm interpreter trap: {msg}"),
            Self::CodecError(msg) => write!(f, "OTA ABI codec error: {msg}"),
            Self::Io(msg) => write!(f, "OTA storage I/O error: {msg}"),
        }
    }
}

impl std::error::Error for OtaError {}

/// Selects a signed bundle for the next platform startup. Pass a public key constant
/// embedded in the shipped binary. Keep rollback state in private app storage.
pub fn configure_patch(
    bundle: std::path::PathBuf,
    state_dir: std::path::PathBuf,
    public_key: [u8; 32],
) -> Result<(), OtaError> {
    NATIVE_PATCH
        .set((bundle, OtaManager::new(state_dir, public_key)))
        .map_err(|_| OtaError::Io("OTA already configured".into()))
}

static NATIVE_PATCH: std::sync::OnceLock<(std::path::PathBuf, OtaManager)> =
    std::sync::OnceLock::new();

/// Starts the configured patch with the platform's text measurement and mounting callbacks.
/// A missing or rejected patch leaves the normal native application startup path active.
pub fn boot_configured(
    viewport: scion_core::Viewport,
    measurer: Box<dyn scion_layout::TextMeasurer>,
    mount: impl FnMut(&[scion_core::MutationOp]) -> Result<(), String>,
) -> Option<OtaSession> {
    let (dir, manager) = NATIVE_PATCH.get()?;
    let manifest =
        serde_json::from_slice(&std::fs::read(dir.join("patch-manifest.json")).ok()?).ok()?;
    let wasm = std::fs::read(dir.join("app.wasm")).ok()?;
    match manager.boot_and_mount(&manifest, &wasm, viewport, measurer, mount, |_| Vec::new()) {
        OtaBootOutcome::OtaActive { session, .. } => Some(*session),
        OtaBootOutcome::NativeFallback { .. } => None,
    }
}
