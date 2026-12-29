//! Signed interpreted OTA hotfix engine (`wasmi` bytecode
//! interpreter, zero JIT, Ed25519 + SHA-256 verification, atomic `pending_patch.lock`
//! boot-crash rollback to built-in native AOT Rust).
//!
//! # Execution model
//! - Uses `wasmi` (100% pure Rust bytecode interpreter; ZERO JIT / executable W^X memory pages).
//! - Verifies that a trusted key signed the `PatchManifest` for this app, channel, native version
//!   and ABI, that it has not expired, and the payload's size and SHA-256, BEFORE loading a single
//!   Wasm byte. `docs/OTA_SECURITY.md` has the threats and the control for each.
//! - Sandboxed host imports expose ONLY `host_measure_text`, `host_emit_effect`, `host_log`,
//!   `host_storage` (which keeps nothing for a guest here) and `host_net` (`scion::net` over the app's own OS transport; see [`OtaSession::pump_net`])
//!   (never raw `objc2`, `JNIEnv`, or `.with_native_view`).
//! - Strictly opt-in via `scion-ui`'s `ota` Cargo feature.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod crypto;
mod disk;
#[cfg(any(debug_assertions, feature = "devtools"))]
pub mod hot;
mod install;
pub mod manager;
pub mod parity;
#[cfg(test)]
mod power_cut_tests;
pub mod runtime;
mod state;

pub use crypto::{
    AppIdentity, MAX_PATCH_BYTES, PatchManifest, PatchTarget, TrustedKeys, decode_hex_32,
    decode_hex_64_sig, encode_hex, format_rust_public_key_const, generate_keypair, key_id,
    public_key_from_secret, random_hex_32, sha256_hex, sign_detached, sign_patch, unix_now,
    verify_detached, verify_patch_manifest,
};
pub use manager::{OtaBootOutcome, OtaManager, compare_versions, is_same_major, is_version};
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
    /// bytecode instruction and traps when it reaches zero, bounding worst-case CPU per frame. Translating a
    /// function to `wasmi`'s own code, once, when it is first called, is not charged.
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
    /// The manifest is of another format. Format 1 did not sign the app or the channel.
    UnsupportedFormat(u32),
    /// The manifest is malformed, or valid for longer than a device accepts.
    InvalidManifest(String),
    /// The app was configured without a usable app id, channel or native version.
    InvalidIdentity(String),
    /// The key that signed the patch is not one the app trusts.
    UnknownKey(String),
    /// The key that signed the patch has been revoked.
    RevokedKey(String),
    /// The patch was signed for another app.
    WrongApp {
        /// The running app.
        expected: String,
        /// The app in the manifest.
        actual: String,
    },
    /// The patch was signed for another release channel.
    WrongChannel {
        /// The running app's channel.
        expected: String,
        /// The channel in the manifest.
        actual: String,
    },
    /// The patch needs a newer native app.
    NativeTooOld {
        /// Oldest native version the patch accepts.
        required: String,
        /// The running app's version.
        actual: String,
    },
    /// The patch was signed later than the device's clock says it is.
    NotYetValid {
        /// When it was signed, in Unix seconds.
        issued_at: u64,
        /// The time on the device.
        now: u64,
    },
    /// The patch has expired.
    Expired {
        /// When it expired, in Unix seconds.
        expires_at: u64,
        /// The time on the device, or the latest it has seen if that is later.
        now: u64,
    },
    /// The payload is not as long as the manifest says.
    SizeMismatch {
        /// Bytes in the manifest.
        expected: u64,
        /// Bytes in the payload.
        actual: u64,
    },
    /// A file of the patch is larger than a device reads.
    TooLarge {
        /// The limit in bytes.
        limit: u64,
    },
    /// The patch is not newer than the native app and every patch this device has seen; refused
    /// even with a valid signature, to stop replays and rollbacks.
    DowngradeRejected {
        /// Current anti-downgrade floor the patch must strictly exceed.
        floor: String,
        /// Version declared by the rejected patch manifest.
        attempted: String,
    },
    /// The patch has another major version than the native app.
    WrongMajorVersion {
        /// The running app's version.
        native: String,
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
            Self::UnsupportedFormat(format) => write!(
                f,
                "OTA manifest format {format} is not supported; sign the patch again with this scion"
            ),
            Self::InvalidManifest(msg) => write!(f, "OTA manifest is invalid: {msg}"),
            Self::InvalidIdentity(msg) => write!(f, "OTA is misconfigured: {msg}"),
            Self::UnknownKey(id) => write!(f, "OTA patch is signed by unknown key {id:?}"),
            Self::RevokedKey(id) => write!(f, "OTA patch is signed by revoked key {id}"),
            Self::WrongApp { expected, actual } => {
                write!(f, "OTA patch is for app {actual:?}, not {expected:?}")
            }
            Self::WrongChannel { expected, actual } => {
                write!(f, "OTA patch is for channel {actual:?}, not {expected:?}")
            }
            Self::NativeTooOld { required, actual } => write!(
                f,
                "OTA patch needs native app {required:?} or newer, and this is {actual}"
            ),
            Self::NotYetValid { issued_at, now } => {
                write!(f, "OTA patch is signed at {issued_at}, and the clock says {now}")
            }
            Self::Expired { expires_at, now } => {
                write!(f, "OTA patch expired at {expires_at}, and it is {now}")
            }
            Self::SizeMismatch { expected, actual } => {
                write!(f, "OTA payload has {actual} bytes, and its manifest says {expected}")
            }
            Self::TooLarge { limit } => write!(f, "OTA file is larger than {limit} bytes"),
            Self::DowngradeRejected { floor, attempted } => write!(
                f,
                "OTA downgrade rejected: patch version {attempted} <= anti-downgrade floor {floor}"
            ),
            Self::WrongMajorVersion { native, attempted } => write!(
                f,
                "OTA patch version {attempted} has another major version than native app {native}"
            ),
            Self::InvalidEncoding(msg) => write!(f, "OTA key/signature encoding error: {msg}"),
            Self::WasmTrap(msg) => write!(f, "OTA Wasm interpreter trap: {msg}"),
            Self::CodecError(msg) => write!(f, "OTA ABI codec error: {msg}"),
            Self::Io(msg) => write!(f, "OTA storage I/O error: {msg}"),
        }
    }
}

impl std::error::Error for OtaError {}

/// Selects the directory holding a downloaded patch (`app.wasm` and `patch-manifest.json`) for the
/// next platform startup. Pass public key constants embedded in the shipped binary, and the
/// identity of this build. `state_dir` must be in private app storage; installed patches live there.
pub fn configure_patch(
    bundle: std::path::PathBuf,
    state_dir: std::path::PathBuf,
    keys: impl Into<TrustedKeys>,
    app: AppIdentity,
) -> Result<(), OtaError> {
    configure_manager(bundle, OtaManager::new(state_dir, keys, app))
}

/// Selects a signed bundle for the next platform startup, as [`configure_patch`] does, with a
/// manager that sets limits or allowed plugins.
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

/// Installs the configured patch if it is acceptable, then starts the installed one with the
/// platform's text measurement and mounting callbacks. If neither can run, the normal native
/// application startup path stays active.
pub fn boot_configured(
    viewport: scion_core::Viewport,
    measurer: Box<dyn scion_layout::TextMeasurer>,
    mount: impl FnMut(&[scion_core::MutationOp]) -> Result<(), String>,
) -> Option<OtaSession> {
    let (bundle, manager) = NATIVE_PATCH.get()?;
    match manager.boot_bundle(bundle, viewport, measurer, mount, |_| Vec::new()) {
        OtaBootOutcome::OtaActive { session, .. } => Some(*session),
        OtaBootOutcome::NativeFallback { .. } => None,
    }
}
