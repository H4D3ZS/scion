//! `OtaManager`: signature/fingerprint verification + atomic `pending_patch.lock` boot-crash
//! rollback to the built-in native AOT Rust application.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use scion_core::{MutationOp, Viewport};
use scion_layout::TextMeasurer;
use scion_wasm_abi::native_abi_fingerprint;

use crate::crypto::{AppIdentity, PatchManifest, TrustedKeys, unix_now, verify_patch_manifest};
use crate::disk::{create_dir, remove_file, sync_dir, write_atomic};
use crate::runtime::OtaSession;
use crate::state::State;
use crate::{OtaError, OtaLimits};

const PENDING_LOCK_FILE: &str = "pending_patch.lock";
/// Starts a patch may fail to finish before it is quarantined. One is not enough: the user or the
/// OS can end a start that nothing is wrong with.
const MAX_UNFINISHED_STARTS: u32 = 2;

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
    pub(crate) cache_dir: PathBuf,
    keys: TrustedKeys,
    app: AppIdentity,
    now: Option<u64>,
    expected_native_abi_fingerprint: String,
    limits: OtaLimits,
    allowed_plugins: BTreeSet<String>,
}

impl OtaManager {
    /// Creates an [`OtaManager`] that keeps its state and the installed patch in `cache_dir`, and
    /// accepts patches that one of `keys` signed for `app` and for the host binary's
    /// `native_abi_fingerprint()`.
    pub fn new(
        cache_dir: impl Into<PathBuf>,
        keys: impl Into<TrustedKeys>,
        app: AppIdentity,
    ) -> Self {
        Self {
            cache_dir: cache_dir.into(),
            keys: keys.into(),
            app,
            now: None,
            expected_native_abi_fingerprint: native_abi_fingerprint(),
            limits: OtaLimits::default(),
            allowed_plugins: BTreeSet::new(),
        }
    }

    /// Overrides the expected `native_abi_fingerprint` (primarily for tests).
    pub fn with_expected_fingerprint(mut self, fingerprint: impl Into<String>) -> Self {
        self.expected_native_abi_fingerprint = fingerprint.into();
        self
    }

    /// Uses `unix_seconds` instead of the device's clock (primarily for tests).
    pub fn with_now(mut self, unix_seconds: u64) -> Self {
        self.now = Some(unix_seconds);
        self
    }

    /// Overrides the sandbox [`OtaLimits`] (fuel metering, memory cap, op-batch cap).
    pub fn with_limits(mut self, limits: OtaLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Lets patches drive the plugins that `[ota.allowed_plugins]` sets to `true` in `scion_toml`,
    /// the contents of the app's `scion.toml`. Every other plugin refuses them.
    pub fn with_allowed_plugins(mut self, scion_toml: &str) -> Self {
        self.allowed_plugins = parse_allowed_plugins(scion_toml);
        self
    }

    /// The file with the versions, the time and the bad patches this device has seen. A second copy
    /// next to it takes over if it is damaged.
    pub fn state_path(&self) -> PathBuf {
        State::path(&self.cache_dir)
    }

    /// Checks everything about a patch that has to hold before it is installed or run, and returns
    /// the state it was checked against.
    ///
    /// The time never goes back: it is the latest this device has seen, so moving the clock does
    /// not revive an expired patch.
    pub(crate) fn check(
        &self,
        manifest: &PatchManifest,
        wasm_bytes: &[u8],
    ) -> Result<State, OtaError> {
        let mut state = State::load(&self.cache_dir)?;
        let now = self.now.unwrap_or_else(unix_now);
        let native = self.app.native_version();
        let is_upgrade = state.native_version.as_deref().map(|seen| is_newer(native, seen));
        if is_upgrade.unwrap_or_else(|| is_version(native)) {
            state.native_version = Some(native.to_string());
        }
        // A new native app starts the time afresh, which rescues a device whose clock was once far
        // ahead.
        if now > state.latest_time || is_upgrade == Some(true) {
            state.latest_time = now;
            state.save(&self.cache_dir)?;
        }
        verify_patch_manifest(
            &self.keys,
            &self.app,
            state.latest_time,
            manifest,
            wasm_bytes,
            &self.expected_native_abi_fingerprint,
        )?;
        if state.bad.contains(&manifest.sha256) {
            return Err(OtaError::PreviousBootCrashed(manifest.sha256.clone()));
        }

        // A patch replaces only what is older: the app itself, and each patch seen so far on this
        // channel. The same version is accepted again only with the same bytes.
        let refuse = |floor: &str| {
            Err(OtaError::DowngradeRejected {
                floor: floor.to_string(),
                attempted: manifest.version.clone(),
            })
        };
        if !is_newer(&manifest.version, native) {
            return refuse(native);
        }
        // Otherwise one signature on version 999 would outrank every later patch and native app.
        if !is_same_major(&manifest.version, native) {
            return Err(OtaError::WrongMajorVersion {
                native: native.to_string(),
                attempted: manifest.version.clone(),
            });
        }
        for (key, seen) in state.highest.get(&manifest.channel).into_iter().flatten() {
            let is_same = compare_versions(&manifest.version, &seen.version).is_eq()
                && manifest.sha256 == seen.sha256;
            if !self.keys.is_revoked(key) && !is_same && !is_newer(&manifest.version, &seen.version)
            {
                return refuse(&seen.version);
            }
        }
        Ok(state)
    }

    /// Takes the lock that keeps two processes from installing or booting at once.
    pub(crate) fn lock(&self) -> Result<BootLock, OtaError> {
        if !self.cache_dir.is_dir() {
            create_dir(&self.cache_dir)?;
            match self.cache_dir.parent() {
                Some(parent) if parent != Path::new("") => sync_dir(parent)?,
                _ => {}
            }
        }
        fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.cache_dir.join("boot.lock"))
            .and_then(|file| {
                file.try_lock()?;
                Ok(BootLock(file))
            })
            .map_err(|e| OtaError::Io(format!("failed locking the OTA state: {e}")))
    }

    /// Returns the path to `pending_patch.lock`.
    pub fn pending_lock_path(&self) -> PathBuf {
        self.cache_dir.join(PENDING_LOCK_FILE)
    }

    /// Checks whether the last start ended before its first frame. A patch that did that twice in
    /// a row is marked as bad for good, and its SHA-256 returned.
    pub fn recover_from_prior_crash(&self) -> Result<Option<String>, OtaError> {
        let _lock = self.lock()?;
        self.recover_locked()
    }

    fn recover_locked(&self) -> Result<Option<String>, OtaError> {
        let Some((sha256, starts)) = self.read_pending_lock()? else {
            return Ok(None);
        };
        if !sha256.is_empty() {
            if starts < MAX_UNFINISHED_STARTS {
                return Ok(None);
            }
            self.mark_patch_bad(&sha256)?;
        }
        remove_file(&self.pending_lock_path())?;
        Ok((!sha256.is_empty()).then_some(sha256))
    }

    /// Returns `true` if `sha256` has been quarantined after a failed boot or trap, or may have
    /// been: every patch is bad while the state is unreadable.
    pub fn is_patch_bad(&self, sha256: &str) -> bool {
        State::load(&self.cache_dir)
            .map_or(true, |state| state.bad.contains(&sha256.trim().to_ascii_lowercase()))
    }

    /// Clears `pending_patch.lock` once the native UI mounter has mounted the first OTA frame
    /// cleanly with zero crashes.
    pub fn confirm_first_frame_mounted(&self) -> Result<(), OtaError> {
        remove_file(&self.pending_lock_path())
    }

    /// Verifies `manifest` + `wasm_bytes`, arms `pending_patch.lock`, instantiates & boots the
    /// `.wasm` patch inside `wasmi`, and calls `mount_first_frame(&ops)`.
    ///
    /// - If verification fails, the patch is rejected before touching `wasmi` and `native_fallback` runs.
    /// - If `wasmi` instantiation, `scion_init`, or `mount_first_frame` fails/traps, the patch is
    ///   marked bad in the state file, `pending_patch.lock` is cleared, and `native_fallback` runs.
    /// - If the first frame mounts cleanly, `pending_patch.lock` is cleared and `OtaActive` is returned.
    pub fn boot_and_mount<M, F>(
        &self,
        manifest: &PatchManifest,
        wasm_bytes: &[u8],
        viewport: Viewport,
        measurer: Box<dyn TextMeasurer>,
        mount_first_frame: M,
        native_fallback: F,
    ) -> OtaBootOutcome
    where
        M: FnMut(&[MutationOp]) -> Result<(), String>,
        F: FnOnce(Viewport) -> Vec<MutationOp>,
    {
        self.lock()
            .and_then(|_lock| {
                self.recover_locked()?;
                self.boot_locked(manifest, wasm_bytes, viewport, measurer, mount_first_frame)
            })
            .unwrap_or_else(|reason| OtaBootOutcome::NativeFallback {
                ops: native_fallback(viewport),
                reason,
            })
    }

    /// Installs the patch in `bundle` as [`Self::install`] does, then boots the installed one as
    /// [`Self::boot_and_mount`] does.
    ///
    /// If `bundle` is missing, half downloaded or refused, the patch installed before stays.
    pub fn boot_bundle<M, F>(
        &self,
        bundle: &Path,
        viewport: Viewport,
        measurer: Box<dyn TextMeasurer>,
        mount_first_frame: M,
        native_fallback: F,
    ) -> OtaBootOutcome
    where
        M: FnMut(&[MutationOp]) -> Result<(), String>,
        F: FnOnce(Viewport) -> Vec<MutationOp>,
    {
        self.lock()
            .and_then(|_lock| {
                self.recover_locked()?;
                let installed = self.install_locked(bundle);
                match self.load_current()? {
                    Some(patch) => self.boot_locked(
                        &patch.manifest,
                        &patch.wasm,
                        viewport,
                        measurer,
                        mount_first_frame,
                    ),
                    None => Err(installed
                        .err()
                        .unwrap_or_else(|| OtaError::Io("no patch is installed".into()))),
                }
            })
            .unwrap_or_else(|reason| OtaBootOutcome::NativeFallback {
                ops: native_fallback(viewport),
                reason,
            })
    }

    fn boot_locked(
        &self,
        manifest: &PatchManifest,
        wasm_bytes: &[u8],
        viewport: Viewport,
        measurer: Box<dyn TextMeasurer>,
        mut mount_first_frame: impl FnMut(&[MutationOp]) -> Result<(), String>,
    ) -> Result<OtaBootOutcome, OtaError> {
        // Everything is checked, and the version recorded, before `wasmi` gets a single byte: a
        // version that runs unrecorded could be rolled back.
        self.check(manifest, wasm_bytes)?
            .record(&self.cache_dir, manifest)?;
        self.write_pending_lock(&manifest.sha256)?;

        let boot_result: Result<(OtaSession, Vec<MutationOp>), OtaError> =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut session =
                    OtaSession::instantiate_with_limits(wasm_bytes, measurer, self.limits)?
                        .with_allowed_plugins(self.allowed_plugins.clone());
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
                self.confirm_first_frame_mounted()?;
                Ok(OtaBootOutcome::OtaActive {
                    session: Box::new(session),
                    initial_ops,
                    version: manifest.version.clone(),
                    sha256: manifest.sha256.clone(),
                })
            }
            Err(err) => {
                if self.mark_patch_bad(&manifest.sha256).is_ok() {
                    let _ = self.confirm_first_frame_mounted();
                }
                Err(err)
            }
        }
    }

    /// The patch whose start has not finished, and how often that has happened in a row.
    fn read_pending_lock(&self) -> Result<Option<(String, u32)>, OtaError> {
        let path = self.pending_lock_path();
        if !path.is_file() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| OtaError::Io(format!("failed reading {}: {e}", path.display())))?;
        let (sha256, starts) = raw.trim().split_once(' ').unwrap_or((raw.trim(), ""));
        Ok(Some((sha256.to_string(), starts.parse().unwrap_or(MAX_UNFINISHED_STARTS))))
    }

    fn write_pending_lock(&self, sha256: &str) -> Result<(), OtaError> {
        let before = match self.read_pending_lock()? {
            Some((pending, starts)) if pending == sha256 => starts,
            _ => 0,
        };
        write_atomic(&self.pending_lock_path(), format!("{sha256} {}", before + 1).as_bytes())
    }

    fn mark_patch_bad(&self, sha256: &str) -> Result<(), OtaError> {
        let mut state = State::load(&self.cache_dir)?;
        state.bad.insert(sha256.trim().to_ascii_lowercase());
        state.save(&self.cache_dir)
    }
}

/// Held while a patch is installed or booted.
///
/// The OS releases this lock if boot terminates abruptly. Unlocking explicitly on drop also
/// prevents a concurrently `fork()`-ed child (before `exec()` closes O_CLOEXEC fds) from
/// transiently keeping the flock alive after that on Linux.
pub(crate) struct BootLock(fs::File);

impl Drop for BootLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// A version in SemVer precedence order. Missing core components count as `0`, and build metadata,
/// which has no precedence, is dropped.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    core: Vec<u64>,
    /// A release outranks every pre-release of the same core.
    is_release: bool,
    pre: Vec<Identifier>,
}

/// A dot-separated part of a pre-release. Numbers order below names, as the variants do.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Identifier {
    Number(u64),
    Name(String),
}

impl Version {
    fn parse(version: &str) -> Option<Self> {
        let version = version.trim();
        let version = version.split_once('+').map_or(version, |(v, _build)| v);
        let (core, pre) = match version.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (version, None),
        };
        let is_number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        let mut core = core
            .split('.')
            .map(|part| if is_number(part) { part.parse().ok() } else { None })
            .collect::<Option<Vec<u64>>>()
            .filter(|core| core.len() <= 3)?;
        core.resize(3, 0);
        let pre = pre
            .into_iter()
            .flat_map(|pre| pre.split('.'))
            .map(|id| match id.is_empty() {
                true => None,
                false if is_number(id) => id.parse().ok().map(Identifier::Number),
                false => Some(Identifier::Name(id.to_string())),
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            core,
            is_release: pre.is_empty(),
            pre,
        })
    }
}

/// Whether `version` can be ordered. A device refuses a patch whose version cannot.
pub fn is_version(version: &str) -> bool {
    Version::parse(version).is_some()
}

/// Whether version `a` outranks `b`. A malformed version outranks nothing and is outranked by
/// nothing, so the anti-downgrade floor holds whichever side it is on.
fn is_newer(a: &str, b: &str) -> bool {
    match (Version::parse(a), Version::parse(b)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// Whether `a` and `b` have the same major version. A device runs a patch only on that of its native
/// app.
pub fn is_same_major(a: &str, b: &str) -> bool {
    match (Version::parse(a), Version::parse(b)) {
        (Some(a), Some(b)) => a.core[0] == b.core[0],
        _ => false,
    }
}

/// Compares two SemVer version strings in precedence order (`major.minor.patch[-pre][+build]`).
///
/// Build metadata is ignored and a release outranks every pre-release of the same core. A
/// malformed version sorts below any well-formed one (and two malformed versions compare equal),
/// so an `is_le()` publish/install guard refuses it rather than letting it through.
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (Version::parse(a), Version::parse(b)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Reads the plugins set to exactly `true` in the `[ota.allowed_plugins]` table of a `scion.toml`.
fn parse_allowed_plugins(scion_toml: &str) -> BTreeSet<String> {
    let mut in_table = false;
    let mut allowed = BTreeSet::new();
    for line in scion_toml.lines() {
        let line = line.split_once('#').map_or(line, |(code, _comment)| code).trim();
        if line.starts_with('[') {
            in_table = line == "[ota.allowed_plugins]";
        } else if in_table
            && let Some((slug, "true")) = line.split_once('=').map(|(k, v)| (k.trim(), v.trim()))
        {
            allowed.insert(slug.trim_matches('"').to_string());
        }
    }
    allowed
}
