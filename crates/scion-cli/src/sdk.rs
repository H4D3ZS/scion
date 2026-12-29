//! Versioned runner lockfile (`scion.lock`) and `scion sdk <status|verify|pin>` commands
//! pinning deterministic SHA-256 digests of `templates/ios-shell.app` and
//! `templates/android-runner/{ScionActivity.aar,classes.dex}`, and of the sources the last two
//! were built from.

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::cache::children;
use crate::plugin::{sha256_file, sha256_hex, sha256_path_recursive};

/// Filename of the workspace runner lockfile.
pub const SDK_LOCKFILE_NAME: &str = "scion.lock";

/// Rebuilds the Android runner and pins it together with the sources it was built from.
const BUILD_ANDROID_RUNNER: &str = "bash scripts/build-android-runner.sh";

/// Parsed representation of `scion.lock`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SdkLockfile {
    /// Lockfile format schema version (currently `1`).
    pub schema_version: u32,
    /// Scion CLI / SDK release version.
    pub sdk_version: String,
    /// Recursive SHA-256 digest of `templates/ios-shell.app`.
    pub ios_shell_sha256: String,
    /// SHA-256 digest of `templates/android-runner/ScionActivity.aar`.
    pub android_aar_sha256: String,
    /// SHA-256 digest of `templates/android-runner/classes.dex`.
    pub android_dex_sha256: String,
    /// Digest of the Java sources and manifest that both were built from, where known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub android_sources_sha256: Option<String>,
}

/// Verification status for a single pinned runner artifact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SdkArtifactStatus {
    /// Logical artifact key (e.g., `"ios_shell"`, `"android_aar"`, `"android_dex"`).
    pub name: String,
    /// Relative path from project root.
    pub path: String,
    /// SHA-256 digest pinned in `scion.lock`, if present.
    pub expected_sha256: Option<String>,
    /// Current SHA-256 digest computed from disk, if present.
    pub actual_sha256: Option<String>,
    /// `true` when the artifact exists on disk and matches `expected_sha256` (or no lockfile yet in status mode).
    pub matches: bool,
}

/// Structured status/verification report returned by `scion sdk status` and `scion sdk verify`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SdkStatusReport {
    /// Overall verification result (`true` only when `scion.lock` exists and every artifact matches).
    pub ok: bool,
    /// Whether `scion.lock` exists at the project root.
    pub lockfile_exists: bool,
    /// Path to `scion.lock`.
    pub lockfile_path: String,
    /// SDK version recorded in `scion.lock` (or current crate version).
    pub sdk_version: String,
    /// Individual runner artifact digest comparisons.
    pub artifacts: Vec<SdkArtifactStatus>,
}

/// Digest of the runner's two manifests and `src/**/*.java`, or `None` for a runner that comes
/// without its sources. `scripts/build-android-runner.sh` computes the same digest, from
/// lines of `<sha256>  <path>` sorted by path.
fn android_sources_sha256(runner: &Path) -> Result<Option<String>, String> {
    let mut sources = Vec::new();
    let mut pending = vec![runner.join("src")];
    while let Some(dir) = pending.pop() {
        for path in children(&dir) {
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "java") {
                sources.push(path);
            }
        }
    }
    if sources.is_empty() {
        return Ok(None);
    }
    sources.push(runner.join("AndroidManifest.xml"));
    // The library's, which a runner from before it had one does not have.
    sources.extend(Some(runner.join("library-manifest.xml")).filter(|manifest| manifest.is_file()));
    let mut lines = Vec::new();
    for path in &sources {
        let name = path
            .strip_prefix(runner)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        lines.push((name, sha256_file(path)?));
    }
    lines.sort();
    let listing: String = lines
        .iter()
        .map(|(name, digest)| format!("{digest}  {name}\n"))
        .collect();
    Ok(Some(sha256_hex(listing.as_bytes())))
}

/// Refuses an Android runner that is not the one pinned in the `scion.lock` of `root`, or that was
/// built from other sources than the ones beside it. Without a lockfile there is nothing to compare.
pub fn check_android_runner(root: &Path) -> Result<(), String> {
    let report = inspect_sdk_status(root)?;
    if !report.lockfile_exists {
        return Ok(());
    }
    match report
        .artifacts
        .iter()
        .find(|a| !a.matches && a.name.starts_with("android_"))
    {
        Some(stale) => Err(format!(
            "the precompiled Android runner is stale: {} does not match {}. Run \
             `{BUILD_ANDROID_RUNNER}` to rebuild and pin it",
            stale.path, report.lockfile_path
        )),
        None => Ok(()),
    }
}

/// Computes live SHA-256 digests for all runner artifacts in `project_root`.
pub fn compute_current_lockfile(project_root: &Path) -> Result<SdkLockfile, String> {
    let ios_shell = project_root.join("templates").join("ios-shell.app");
    let android_aar = project_root
        .join("templates")
        .join("android-runner")
        .join("ScionActivity.aar");
    let android_dex = project_root
        .join("templates")
        .join("android-runner")
        .join("classes.dex");

    Ok(SdkLockfile {
        schema_version: 1,
        sdk_version: env!("CARGO_PKG_VERSION").to_string(),
        ios_shell_sha256: sha256_path_recursive(&ios_shell)?,
        android_aar_sha256: sha256_file(&android_aar)?,
        android_dex_sha256: sha256_file(&android_dex)?,
        android_sources_sha256: android_sources_sha256(
            &project_root.join("templates/android-runner"),
        )?,
    })
}

/// Serializes `lock` to canonical, human-readable `scion.lock` TOML text.
pub fn render_sdk_lockfile(lock: &SdkLockfile) -> String {
    let sources = lock.android_sources_sha256.as_ref();
    let sources = sources
        .map(|sha| format!("android_sources_sha256 = \"{sha}\"\n"))
        .unwrap_or_default();
    format!(
        "# Project Scion runner artifact lockfile — managed by `scion sdk pin` / `scion sdk verify`\n\
         schema_version = {schema}\n\
         sdk_version = \"{sdk}\"\n\n\
         [runners]\n\
         ios_shell_sha256 = \"{ios}\"\n\
         android_aar_sha256 = \"{aar}\"\n\
         android_dex_sha256 = \"{dex}\"\n{sources}",
        schema = lock.schema_version,
        sdk = lock.sdk_version,
        ios = lock.ios_shell_sha256,
        aar = lock.android_aar_sha256,
        dex = lock.android_dex_sha256,
    )
}

/// Parses a `scion.lock` file back into an [`SdkLockfile`].
pub fn parse_sdk_lockfile(src: &str) -> Result<SdkLockfile, String> {
    let mut schema_version: Option<u32> = None;
    let mut sdk_version = None;
    let mut ios_shell_sha256 = None;
    let mut android_aar_sha256 = None;
    let mut android_dex_sha256 = None;
    let mut android_sources_sha256 = None;

    for raw in src.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('[') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim().trim_matches('"');
        match key {
            "schema_version" => schema_version = val.parse().ok(),
            "sdk_version" => sdk_version = Some(val.to_string()),
            "ios_shell_sha256" => ios_shell_sha256 = Some(val.to_string()),
            "android_aar_sha256" => android_aar_sha256 = Some(val.to_string()),
            "android_dex_sha256" => android_dex_sha256 = Some(val.to_string()),
            "android_sources_sha256" => android_sources_sha256 = Some(val.to_string()),
            _ => {}
        }
    }

    Ok(SdkLockfile {
        schema_version: schema_version.ok_or("scion.lock missing schema_version")?,
        sdk_version: sdk_version.ok_or("scion.lock missing sdk_version")?,
        ios_shell_sha256: ios_shell_sha256.ok_or("scion.lock missing ios_shell_sha256")?,
        android_aar_sha256: android_aar_sha256.ok_or("scion.lock missing android_aar_sha256")?,
        android_dex_sha256: android_dex_sha256.ok_or("scion.lock missing android_dex_sha256")?,
        android_sources_sha256,
    })
}

/// Pins current runner checksums into `<project_root>/scion.lock`.
///
/// A `classes.dex` that is already pinned keeps the source digest pinned with it: it was not
/// rebuilt, so pinning again must not vouch for sources that changed since.
pub fn write_sdk_lockfile(project_root: &Path) -> Result<SdkLockfile, String> {
    let mut lock = compute_current_lockfile(project_root)?;
    let path = project_root.join(SDK_LOCKFILE_NAME);
    if let Ok(pinned) = fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|raw| parse_sdk_lockfile(&raw))
        && pinned.android_dex_sha256 == lock.android_dex_sha256
    {
        lock.android_sources_sha256 = pinned.android_sources_sha256;
    }
    fs::write(&path, render_sdk_lockfile(&lock))
        .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    Ok(lock)
}

/// Inspects `scion.lock` against the live runner templates on disk.
pub fn inspect_sdk_status(project_root: &Path) -> Result<SdkStatusReport, String> {
    let lock_path = project_root.join(SDK_LOCKFILE_NAME);
    let lockfile = if lock_path.is_file() {
        let raw = fs::read_to_string(&lock_path)
            .map_err(|e| format!("failed to read {}: {e}", lock_path.display()))?;
        Some(parse_sdk_lockfile(&raw)?)
    } else {
        None
    };

    let specs = [
        (
            "ios_shell",
            "templates/ios-shell.app",
            true,
            lockfile.as_ref().map(|l| l.ios_shell_sha256.clone()),
        ),
        (
            "android_aar",
            "templates/android-runner/ScionActivity.aar",
            false,
            lockfile.as_ref().map(|l| l.android_aar_sha256.clone()),
        ),
        (
            "android_dex",
            "templates/android-runner/classes.dex",
            false,
            lockfile.as_ref().map(|l| l.android_dex_sha256.clone()),
        ),
    ];

    let mut artifacts = Vec::with_capacity(specs.len());
    for (name, rel, is_dir, expected) in specs {
        let full = project_root.join(rel);
        let actual = if is_dir {
            sha256_path_recursive(&full).ok()
        } else {
            sha256_file(&full).ok()
        };
        let matches = match (&expected, &actual) {
            (Some(exp), Some(act)) => exp == act,
            _ => false,
        };
        artifacts.push(SdkArtifactStatus {
            name: name.to_string(),
            path: rel.to_string(),
            expected_sha256: expected,
            actual_sha256: actual,
            matches,
        });
    }
    if let Some(actual) = android_sources_sha256(&project_root.join("templates/android-runner"))? {
        let expected = lockfile
            .as_ref()
            .and_then(|l| l.android_sources_sha256.clone());
        artifacts.push(SdkArtifactStatus {
            name: "android_sources".to_string(),
            path: "templates/android-runner/src".to_string(),
            matches: expected.as_ref() == Some(&actual),
            expected_sha256: expected,
            actual_sha256: Some(actual),
        });
    }

    let ok = lockfile.is_some() && artifacts.iter().all(|a| a.matches);
    Ok(SdkStatusReport {
        ok,
        lockfile_exists: lockfile.is_some(),
        lockfile_path: lock_path.display().to_string(),
        sdk_version: lockfile
            .map(|l| l.sdk_version)
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string()),
        artifacts,
    })
}

/// Strictly verifies that `scion.lock` exists and every runner artifact matches its pinned SHA-256.
pub fn verify_sdk_lockfile(project_root: &Path) -> Result<SdkStatusReport, String> {
    let report = inspect_sdk_status(project_root)?;
    if !report.lockfile_exists {
        return Err(format!(
            "missing {} — run `scion sdk pin` to record runner checksums",
            report.lockfile_path
        ));
    }
    if !report.ok {
        let mismatches: Vec<String> = report
            .artifacts
            .iter()
            .filter(|a| !a.matches)
            .map(|a| {
                format!(
                    "{} ({}): expected {:?}, actual {:?}",
                    a.name, a.path, a.expected_sha256, a.actual_sha256
                )
            })
            .collect();
        let stale = report
            .artifacts
            .iter()
            .any(|a| a.name == "android_sources" && !a.matches);
        let fix = if stale {
            format!(
                "; the Android runner was not built from these sources: run `{BUILD_ANDROID_RUNNER}`"
            )
        } else {
            String::new()
        };
        return Err(format!(
            "scion.lock checksum mismatch: {}{fix}",
            mismatches.join("; ")
        ));
    }
    Ok(report)
}
