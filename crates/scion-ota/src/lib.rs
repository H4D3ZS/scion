//! Signed interpreted OTA hotfix engine (`wasmi` bytecode
//! interpreter, zero JIT, Ed25519 + SHA-256 verification, atomic `pending_patch.lock`
//! boot-crash rollback to built-in native AOT Rust).
//!
//! # Execution model
//! - Uses `wasmi` (100% pure Rust bytecode interpreter; ZERO JIT / executable W^X memory pages).
//! - Verifies `PatchManifest` Ed25519 signature, SHA-256 digest, `ABI_VERSION`, and
//!   `native_abi_fingerprint()` BEFORE loading a single Wasm byte.
//! - Sandboxed host imports expose ONLY `host_measure_text`, `host_emit_effect`, `host_log`, and
//!   `host_net` (`scion::net` over the app's own OS transport; see [`OtaSession::pump_net`])
//!   (never raw `objc2`, `JNIEnv`, or `.with_native_view`).
//! - Strictly opt-in via `scion-ui`'s `ota` Cargo feature.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod crypto;
#[cfg(any(debug_assertions, feature = "devtools"))]
pub mod hot;
pub mod manager;
pub mod parity;
pub mod runtime;

pub use crypto::{
    PatchManifest, decode_hex_32, decode_hex_64_sig, encode_hex, format_rust_public_key_const,
    generate_keypair, public_key_from_secret, random_hex_32, sha256_hex, sign_detached, sign_patch,
    verify_detached, verify_patch_manifest,
};
pub use manager::{OtaBootOutcome, OtaManager, compare_versions};
pub use parity::{DualTargetReport, ParityStep, ViewTree, run_dual_target_parity};
pub use runtime::OtaSession;

use std::fmt;

/// Wasm sandbox resource limits enforced per OTA dispatch inside `wasmi` (pure interpreter,
/// zero JIT). On exhaustion the interpreter aborts the call cleanly and the host falls back to
/// the built-in native AOT Rust app instead of freezing or OOM-ing the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OtaLimits {
    /// Fuel budget granted before every guest call (`scion_init`, `scion_dispatch_event`,
    /// `scion_advance_clock`, `scion_on_viewport`). `wasmi` consumes one unit per executed
    /// bytecode instruction and traps when it reaches zero, bounding worst-case CPU per frame.
    pub fuel_per_dispatch: u64,
    /// Maximum guest linear-memory size in 64 KiB Wasm pages (`256` pages = 16 MiB). Instantiation
    /// or a `memory.grow` beyond this cap is denied by the `wasmi` store limiter.
    pub memory_pages: u32,
    /// Maximum number of [`scion_core::MutationOp`]s a single frame diff may decode. A guest that
    /// emits a larger batch is rejected (preventing an interpreter-side allocation blow-up).
    pub max_ops_per_frame: usize,
}

impl Default for OtaLimits {
    fn default() -> Self {
        Self {
            fuel_per_dispatch: 5_000_000,
            memory_pages: 256,
            max_ops_per_frame: 10_000,
        }
    }
}

impl OtaLimits {
    /// Linear-memory cap in bytes (`memory_pages * 64 KiB`).
    #[inline]
    pub const fn memory_bytes(&self) -> usize {
        (self.memory_pages as usize) * 64 * 1024
    }
}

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
    /// Patch version is less than or equal to the monotonic anti-downgrade floor
    /// (`max(base_version, last_installed_version)`); rejected even with a valid signature to
    /// block replay/rollback attacks.
    DowngradeRejected {
        /// Current anti-downgrade floor the patch must strictly exceed.
        floor: String,
        /// Version declared by the rejected patch manifest.
        attempted: String,
    },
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
            Self::DowngradeRejected { floor, attempted } => write!(
                f,
                "OTA downgrade rejected: patch version {attempted} <= anti-downgrade floor {floor}"
            ),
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
    configure_manager(bundle, OtaManager::new(state_dir, public_key))
}

/// Selects a signed bundle for the next platform startup, as [`configure_patch`] does, with a
/// manager that sets the app's version, limits or allowed plugins.
pub fn configure_manager(
    bundle: std::path::PathBuf,
    manager: OtaManager,
) -> Result<(), OtaError> {
    NATIVE_PATCH
        .set((bundle, manager))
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
