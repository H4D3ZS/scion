//! Versioned runner lockfile (`scion.lock`) and `scion sdk <status|verify|pin>` commands
//! pinning deterministic SHA-256 digests of `templates/ios-shell.app` and
//! `templates/android-runner/{ScionActivity.aar,classes.dex}`.

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::plugin::{sha256_file, sha256_path_recursive};

/// Filename of the workspace runner lockfile.
pub const SDK_LOCKFILE_NAME: &str = "scion.lock";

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
    })
}

/// Serializes `lock` to canonical, human-readable `scion.lock` TOML text.
pub fn render_sdk_lockfile(lock: &SdkLockfile) -> String {
    format!(
        "# Project Scion runner artifact lockfile — managed by `scion sdk pin` / `scion sdk verify`\n\
         schema_version = {schema}\n\
         sdk_version = \"{sdk}\"\n\n\
         [runners]\n\
         ios_shell_sha256 = \"{ios}\"\n\
         android_aar_sha256 = \"{aar}\"\n\
         android_dex_sha256 = \"{dex}\"\n",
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
            _ => {}
        }
    }

    Ok(SdkLockfile {
        schema_version: schema_version.ok_or("scion.lock missing schema_version")?,
        sdk_version: sdk_version.ok_or("scion.lock missing sdk_version")?,
        ios_shell_sha256: ios_shell_sha256.ok_or("scion.lock missing ios_shell_sha256")?,
        android_aar_sha256: android_aar_sha256.ok_or("scion.lock missing android_aar_sha256")?,
        android_dex_sha256: android_dex_sha256.ok_or("scion.lock missing android_dex_sha256")?,
    })
}

/// Pins current runner checksums into `<project_root>/scion.lock`.
pub fn write_sdk_lockfile(project_root: &Path) -> Result<SdkLockfile, String> {
    let lock = compute_current_lockfile(project_root)?;
    let path = project_root.join(SDK_LOCKFILE_NAME);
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
        return Err(format!(
            "scion.lock checksum mismatch: {}",
            mismatches.join("; ")
        ));
    }
    Ok(report)
}
