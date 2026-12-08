//! `OtaManager`: signature/fingerprint verification + atomic `pending_patch.lock` boot-crash
//! rollback to the built-in native AOT Rust application.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use scion_core::{MutationOp, Viewport};
use scion_layout::TextMeasurer;
use scion_wasm_abi::native_abi_fingerprint;

use crate::crypto::{PatchManifest, verify_patch_manifest};
use crate::runtime::OtaSession;
use crate::{OtaError, OtaLimits};

const PENDING_LOCK_FILE: &str = "pending_patch.lock";
const BAD_PATCHES_FILE: &str = "bad_patches.json";
const INSTALLED_VERSION_FILE: &str = "installed_version.lock";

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
    base_version: String,
    limits: OtaLimits,
}

impl OtaManager {
    /// Creates an [`OtaManager`] storing rollback state in `cache_dir` and verifying patches
    /// against `embedded_public_key` and the host binary's `native_abi_fingerprint()`.
    ///
    /// The anti-downgrade `base_version` defaults to `"0.0.0"`; set the shipped native app
    /// version with [`Self::with_base_version`] so older patches cannot be replayed.
    pub fn new(cache_dir: impl Into<PathBuf>, embedded_public_key: [u8; 32]) -> Self {
        Self {
            cache_dir: cache_dir.into(),
            embedded_public_key,
            expected_native_abi_fingerprint: native_abi_fingerprint(),
            base_version: "0.0.0".to_string(),
            limits: OtaLimits::default(),
        }
    }

    /// Overrides the expected `native_abi_fingerprint` (primarily for tests).
    pub fn with_expected_fingerprint(mut self, fingerprint: impl Into<String>) -> Self {
        self.expected_native_abi_fingerprint = fingerprint.into();
        self
    }

    /// Sets the built-in native AOT application version. A patch is only accepted when its
    /// version strictly exceeds `max(base_version, last_installed_version)`.
    pub fn with_base_version(mut self, base_version: impl Into<String>) -> Self {
        self.base_version = base_version.into();
        self
    }

    /// Overrides the sandbox [`OtaLimits`] (fuel metering, memory cap, op-batch cap).
    pub fn with_limits(mut self, limits: OtaLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Returns the path to the persisted highest-booted patch version marker.
    pub fn installed_version_path(&self) -> PathBuf {
        self.cache_dir.join(INSTALLED_VERSION_FILE)
    }

    /// Reads the highest patch version that has previously booted cleanly, if any.
    pub fn last_installed_version(&self) -> Option<String> {
        let raw = fs::read_to_string(self.installed_version_path()).ok()?;
        let trimmed = raw.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }

    /// Current monotonic anti-downgrade floor: `max(base_version, last_installed_version)`.
    pub fn downgrade_floor(&self) -> String {
        match self.last_installed_version() {
            Some(installed) if compare_versions(&installed, &self.base_version).is_gt() => installed,
            _ => self.base_version.clone(),
        }
    }

    fn record_installed_version(&self, version: &str) -> Result<(), OtaError> {
        // Only advance the marker; never move it backwards.
        if let Some(prev) = self.last_installed_version()
            && compare_versions(version, &prev).is_le()
        {
            return Ok(());
        }
        write_atomic(&self.installed_version_path(), version.trim().as_bytes())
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

        // 3b. Monotonic anti-downgrade: reject any patch (even validly signed) whose version is
        // <= max(base_version, last_installed_version) to block replay/rollback attacks.
        let floor = self.downgrade_floor();
        if compare_versions(&manifest.version, &floor).is_le() {
            return OtaBootOutcome::NativeFallback {
                ops: native_fallback(viewport),
                reason: OtaError::DowngradeRejected {
                    floor,
                    attempted: manifest.version.clone(),
                },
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
                let mut session =
                    OtaSession::instantiate_with_limits(wasm_bytes, measurer, self.limits)?;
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
                // Advance the monotonic anti-downgrade marker now that this version booted cleanly.
                let _ = self.record_installed_version(&manifest.version);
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

/// Compares two SemVer-ish version strings (`major.minor.patch[-prerelease]`).
///
/// Core `(major, minor, patch)` triples are compared numerically; on a tie a release version
/// outranks a pre-release (`1.0.0` > `1.0.0-rc1`), and two pre-releases compare by ASCII. Missing
/// or non-numeric core components default to `0`, so a malformed version never panics and simply
/// sorts low — the anti-downgrade floor then rejects it.
fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    fn parse(v: &str) -> ([u64; 3], Option<String>) {
        let v = v.trim();
        let (core, pre) = match v.split_once('-') {
            Some((c, p)) => (c, Some(p.to_string())),
            None => (v, None),
        };
        let mut parts = [0u64; 3];
        for (i, seg) in core.split('.').take(3).enumerate() {
            parts[i] = seg.trim().parse().unwrap_or(0);
        }
        (parts, pre)
    }

    let (core_a, pre_a) = parse(a);
    let (core_b, pre_b) = parse(b);
    match core_a.cmp(&core_b) {
        Ordering::Equal => match (pre_a, pre_b) {
            (None, None) => Ordering::Equal,
            // A release (no pre-release) is greater than any pre-release of the same core.
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(x), Some(y)) => x.cmp(&y),
        },
        other => other,
    }
}

fn write_atomic(dest: &Path, data: &[u8]) -> Result<(), OtaError> {
    let tmp = dest.with_extension("tmp");
    fs::write(&tmp, data)
        .map_err(|e| OtaError::Io(format!("failed writing {}: {e}", tmp.display())))?;
    fs::rename(&tmp, dest)
        .map_err(|e| OtaError::Io(format!("failed replacing {}: {e}", dest.display())))
}
