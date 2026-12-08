//! `OtaManager`: signature/fingerprint verification + atomic `pending_patch.lock` boot-crash
//! rollback to the built-in native AOT Rust application.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use scion_core::{MutationOp, Viewport};
use scion_layout::TextMeasurer;
use scion_wasm_abi::native_abi_fingerprint;

use crate::OtaError;
use crate::crypto::{PatchManifest, verify_patch_manifest};
use crate::runtime::OtaSession;

const PENDING_LOCK_FILE: &str = "pending_patch.lock";
const BAD_PATCHES_FILE: &str = "bad_patches.json";

/// Result of attempting to boot an OTA patch via [`OtaManager`].
pub enum OtaBootOutcome {
    /// OTA `.wasm` patch verified, booted cleanly inside `wasmi`, and emitted initial `MutationOp`s.
    OtaActive {
        /// Live interpreted `wasmi` session ready for events, clock ticks, and viewport updates.
        /// Boxed to keep the `OtaBootOutcome` enum's variants size-balanced
        /// (`clippy::large_enum_variant`): `OtaSession` embeds the heavyweight `wasmi` store.
        session: Box<OtaSession>,
        /// Initial frame's `Vec<MutationOp>` batch ready for `IosMounter` / `AndroidMounter`.
        initial_ops: Vec<MutationOp>,
        /// Verified patch SemVer version.
        version: String,
        /// Verified patch SHA-256 digest.
        sha256: String,
    },
    /// Verification failed or the patch trapped/crashed; automatically fell back to native AOT Rust.
    NativeFallback {
        /// Initial `Vec<MutationOp>` emitted by the built-in native AOT Rust app.
        ops: Vec<MutationOp>,
        /// Exact reason the OTA patch was rejected or rolled back.
        reason: OtaError,
    },
}

/// Manages signed OTA `.wasm` patch verification, atomic `pending_patch.lock` crash guards,
/// bad-patch blocklisting, and automatic native AOT fallback.
#[derive(Clone, Debug)]
pub struct OtaManager {
    cache_dir: PathBuf,
    embedded_public_key: [u8; 32],
    expected_native_abi_fingerprint: String,
}

impl OtaManager {
    /// Creates an [`OtaManager`] storing rollback state in `cache_dir` and verifying patches
    /// against `embedded_public_key` and the host binary's `native_abi_fingerprint()`.
    pub fn new(cache_dir: impl Into<PathBuf>, embedded_public_key: [u8; 32]) -> Self {
        Self {
            cache_dir: cache_dir.into(),
            embedded_public_key,
            expected_native_abi_fingerprint: native_abi_fingerprint(),
        }
    }

    /// Overrides the expected `native_abi_fingerprint` (primarily for tests).
    pub fn with_expected_fingerprint(mut self, fingerprint: impl Into<String>) -> Self {
        self.expected_native_abi_fingerprint = fingerprint.into();
        self
    }

    /// Returns the path to `pending_patch.lock`.
    pub fn pending_lock_path(&self) -> PathBuf {
        self.cache_dir.join(PENDING_LOCK_FILE)
    }

    /// Returns the path to `bad_patches.json`.
    pub fn bad_patches_path(&self) -> PathBuf {
        self.cache_dir.join(BAD_PATCHES_FILE)
    }

    /// Checks whether a previous process crashed while `pending_patch.lock` was armed; if so,
    /// permanently marks that patch SHA-256 as bad and removes the stale lock.
    pub fn recover_from_prior_crash(&self) -> Result<Option<String>, OtaError> {
        let lock_path = self.pending_lock_path();
        if !lock_path.is_file() {
            return Ok(None);
        }
        let crashed_sha = fs::read_to_string(&lock_path)
            .map_err(|e| OtaError::Io(format!("failed reading {}: {e}", lock_path.display())))?
            .trim()
            .to_string();
        if !crashed_sha.is_empty() {
            self.mark_patch_bad(&crashed_sha)?;
        }
        let _ = fs::remove_file(&lock_path);
        Ok((!crashed_sha.is_empty()).then_some(crashed_sha))
    }

    /// Returns `true` if `sha256` has been quarantined after a failed boot or trap.
    pub fn is_patch_bad(&self, sha256: &str) -> bool {
        self.load_bad_patches()
            .is_ok_and(|set| set.contains(&sha256.trim().to_ascii_lowercase()))
    }

    /// Clears `pending_patch.lock` once the native UI mounter has mounted the first OTA frame
    /// cleanly with zero crashes.
    pub fn confirm_first_frame_mounted(&self) -> Result<(), OtaError> {
        let lock_path = self.pending_lock_path();
        if lock_path.exists() {
            fs::remove_file(&lock_path).map_err(|e| {
                OtaError::Io(format!("failed clearing {}: {e}", lock_path.display()))
            })?;
        }
        Ok(())
    }

    /// Verifies `manifest` + `wasm_bytes`, arms `pending_patch.lock`, instantiates & boots the
    /// `.wasm` patch inside `wasmi`, and calls `mount_first_frame(&ops)`.
    ///
    /// - If verification fails, the patch is rejected before touching `wasmi` and `native_fallback` runs.
    /// - If `wasmi` instantiation, `scion_init`, or `mount_first_frame` fails/traps, the patch is
    ///   marked bad in `bad_patches.json`, `pending_patch.lock` is cleared, and `native_fallback` runs.
    /// - If the first frame mounts cleanly, `pending_patch.lock` is cleared and `OtaActive` is returned.
    pub fn boot_and_mount<M, F>(
        &self,
        manifest: &PatchManifest,
        wasm_bytes: &[u8],
        viewport: Viewport,
        measurer: Box<dyn TextMeasurer>,
        mut mount_first_frame: M,
        native_fallback: F,
    ) -> OtaBootOutcome
    where
        M: FnMut(&[MutationOp]) -> Result<(), String>,
        F: FnOnce(Viewport) -> Vec<MutationOp>,
    {
        if let Err(err) = fs::create_dir_all(&self.cache_dir) {
            return OtaBootOutcome::NativeFallback {
                ops: native_fallback(viewport),
                reason: OtaError::Io(format!(
                    "failed creating OTA cache dir {}: {err}",
                    self.cache_dir.display()
                )),
            };
        }

        // The OS releases this lock if boot terminates abruptly.
        let guard = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.cache_dir.join("boot.lock"));
        let _guard = match guard.and_then(|file| {
            file.try_lock()?;
            Ok(file)
        }) {
            Ok(file) => file,
            Err(err) => {
                return OtaBootOutcome::NativeFallback {
                    ops: native_fallback(viewport),
                    reason: OtaError::Io(err.to_string()),
                };
            }
        };
        // 1. Recover from any ungraceful hard crash during a prior boot attempt.
        if let Err(reason) = self.recover_from_prior_crash() {
            return OtaBootOutcome::NativeFallback {
                ops: native_fallback(viewport),
                reason,
            };
        }

        // 2. Refuse patches already quarantined after an earlier crash/trap.
        let normalized_sha = manifest.sha256.trim().to_ascii_lowercase();
        if self.is_patch_bad(&normalized_sha) {
            return OtaBootOutcome::NativeFallback {
                ops: native_fallback(viewport),
                reason: OtaError::PreviousBootCrashed(normalized_sha),
            };
        }

        // 3. Cryptographic & ABI verification BEFORE passing a single byte to `wasmi`.
        if let Err(err) = verify_patch_manifest(
            &self.embedded_public_key,
            manifest,
            wasm_bytes,
            &self.expected_native_abi_fingerprint,
        ) {
            return OtaBootOutcome::NativeFallback {
                ops: native_fallback(viewport),
                reason: err,
            };
        }

        // 4. Arm atomic `pending_patch.lock` before instantiating Wasm.
        if let Err(err) = self.write_pending_lock(&normalized_sha) {
            return OtaBootOutcome::NativeFallback {
                ops: native_fallback(viewport),
                reason: err,
            };
        }

        // 5. Instantiate and render initial frame inside `wasmi` interpreter.
        let boot_result: Result<(OtaSession, Vec<MutationOp>), OtaError> =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut session = OtaSession::instantiate(wasm_bytes, measurer)?;
                let ops = session.init(&viewport)?;
                if !ops.iter().any(|op| {
                    matches!(
                        op,
                        MutationOp::CreateView {
                            kind: scion_core::WidgetKind::Screen,
                            ..
                        }
                    )
                }) {
                    return Err(OtaError::WasmTrap(
                        "guest initial frame contains no screen".into(),
                    ));
                }
                mount_first_frame(&ops).map_err(|msg| {
                    OtaError::WasmTrap(format!("first frame mount failed: {msg}"))
                })?;
                Ok((session, ops))
            }))
            .unwrap_or_else(|_| Err(OtaError::WasmTrap("initial frame panicked".into())));

        match boot_result {
            Ok((session, initial_ops)) => {
                if let Err(reason) = self.confirm_first_frame_mounted() {
                    return OtaBootOutcome::NativeFallback {
                        ops: native_fallback(viewport),
                        reason,
                    };
                }
                OtaBootOutcome::OtaActive {
                    session: Box::new(session),
                    initial_ops,
                    version: manifest.version.clone(),
                    sha256: normalized_sha,
                }
            }
            Err(err) => {
                if self.mark_patch_bad(&normalized_sha).is_ok() {
                    let _ = self.confirm_first_frame_mounted();
                }
                OtaBootOutcome::NativeFallback {
                    ops: native_fallback(viewport),
                    reason: err,
                }
            }
        }
    }

    fn write_pending_lock(&self, sha256: &str) -> Result<(), OtaError> {
        let lock_path = self.pending_lock_path();
        let tmp_path = self.cache_dir.join("pending_patch.lock.tmp");
        fs::write(&tmp_path, sha256.as_bytes())
            .map_err(|e| OtaError::Io(format!("failed writing {}: {e}", tmp_path.display())))?;
        fs::rename(&tmp_path, &lock_path).map_err(|e| {
            OtaError::Io(format!(
                "failed atomically renaming {} -> {}: {e}",
                tmp_path.display(),
                lock_path.display()
            ))
        })
    }

    fn load_bad_patches(&self) -> Result<BTreeSet<String>, OtaError> {
        let path = self.bad_patches_path();
        if !path.is_file() {
            return Ok(BTreeSet::new());
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| OtaError::Io(format!("failed reading {}: {e}", path.display())))?;
        serde_json::from_str(&raw)
            .map_err(|e| OtaError::Io(format!("invalid {}: {e}", path.display())))
    }

    fn mark_patch_bad(&self, sha256: &str) -> Result<(), OtaError> {
        fs::create_dir_all(&self.cache_dir)
            .map_err(|e| OtaError::Io(format!("failed creating cache dir: {e}")))?;
        let mut set = self.load_bad_patches()?;
        set.insert(sha256.trim().to_ascii_lowercase());
        let json = serde_json::to_string_pretty(&set)
            .map_err(|e| OtaError::Io(format!("failed serializing bad patches: {e}")))?;
        write_atomic(&self.bad_patches_path(), json.as_bytes())
    }
}

fn write_atomic(dest: &Path, data: &[u8]) -> Result<(), OtaError> {
    let tmp = dest.with_extension("tmp");
    fs::write(&tmp, data)
        .map_err(|e| OtaError::Io(format!("failed writing {}: {e}", tmp.display())))?;
    fs::rename(&tmp, dest)
        .map_err(|e| OtaError::Io(format!("failed replacing {}: {e}", dest.display())))
}
