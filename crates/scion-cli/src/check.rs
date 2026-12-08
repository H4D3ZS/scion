//! `scion check` — Fast static pre-flight diagnostics and guardrail enforcement.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde::Serialize;

use crate::paths::shared_target_dir;

/// Severity level for a `scion check` diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Blocks build/run.
    Error,
    /// Advisory notice.
    Warning,
}

/// Structured pre-flight diagnostic emitted by `scion check`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CheckDiagnostic {
    /// Severity level (`error` or `warning`).
    pub severity: Severity,
    /// Machine-readable diagnostic code.
    pub code: String,
    /// Relative path to the offending file.
    pub file: String,
    /// Human-readable actionable message.
    pub message: String,
}

/// Complete report returned by [`run_check`].
#[derive(Clone, Debug, Serialize)]
pub struct CheckReport {
    /// `true` when zero `Error`-level diagnostics were produced.
    pub passed: bool,
    /// Root path audited.
    pub project_root: String,
    /// Number of Rust source files scanned.
    pub rust_files_scanned: usize,
    /// Collected diagnostics.
    pub diagnostics: Vec<CheckDiagnostic>,
}

const FORBIDDEN_EXTENSIONS: &[&str] = &["swift", "kt", "kts", "m", "mm"];
const FORBIDDEN_FILENAMES: &[&str] = &[
    "Package.swift",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
];

/// Runs static guardrail & asset checks on `project_root`, plus `cargo check` when
/// `run_cargo_check` is `true`.
pub fn run_check(project_root: &Path, run_cargo_check: bool) -> CheckReport {
    let mut diagnostics = Vec::new();
    let mut rust_files_scanned = 0usize;

    let manifest = project_root.join("Cargo.toml");
    if !manifest.is_file() {
        diagnostics.push(CheckDiagnostic {
            severity: Severity::Error,
            code: "SCION001".to_string(),
            file: "Cargo.toml".to_string(),
            message: "Cargo.toml not found in project root".to_string(),
        });
    } else if let Ok(toml) = fs::read_to_string(&manifest) {
        if !toml.contains("scion-ui") && !toml.contains("[workspace]") {
            diagnostics.push(CheckDiagnostic {
                severity: Severity::Warning,
                code: "SCION002".to_string(),
                file: "Cargo.toml".to_string(),
                message: "Cargo.toml does not reference `scion-ui`".to_string(),
            });
        }
    }

    scan_directory(project_root, project_root, &mut rust_files_scanned, &mut diagnostics);

    if run_cargo_check && diagnostics.iter().all(|d| d.severity != Severity::Error) {
        let output = Command::new("cargo")
            .arg("check")
            .arg("--manifest-path")
            .arg(&manifest)
            .env("CARGO_TARGET_DIR", shared_target_dir())
            .output();

        match output {
            Ok(out) if out.status.success() => {}
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr);
                diagnostics.push(CheckDiagnostic {
                    severity: Severity::Error,
                    code: "SCION010".to_string(),
                    file: "Cargo.toml".to_string(),
                    message: format!("cargo check failed:\n{}", stderr.trim()),
                });
            }
            Err(err) => {
                diagnostics.push(CheckDiagnostic {
                    severity: Severity::Error,
                    code: "SCION011".to_string(),
                    file: "Cargo.toml".to_string(),
                    message: format!("failed to invoke cargo check: {err}"),
                });
            }
        }
    }

    let passed = diagnostics.iter().all(|d| d.severity != Severity::Error);
    CheckReport {
        passed,
        project_root: project_root.display().to_string(),
        rust_files_scanned,
        diagnostics,
    }
}

fn scan_directory(
    root: &Path,
    dir: &Path,
    rust_files_scanned: &mut usize,
    diagnostics: &mut Vec<CheckDiagnostic>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();

        // Skip build artifacts, git internals, and framework runner templates.
        if matches!(
            name.as_ref(),
            "target" | ".git" | "node_modules" | "t3code" | "templates"
        ) {
            continue;
        }

        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();

        if path.is_dir() {
            if name.ends_with(".xcodeproj") || name.ends_with(".xcworkspace") {
                diagnostics.push(CheckDiagnostic {
                    severity: Severity::Error,
                    code: "SCION003".to_string(),
                    file: rel,
                    message: "Xcode project bundles are forbidden in Project Scion user repos"
                        .to_string(),
                });
                continue;
            }
            scan_directory(root, &path, rust_files_scanned, diagnostics);
            continue;
        }

        if FORBIDDEN_FILENAMES.contains(&name.as_ref()) {
            diagnostics.push(CheckDiagnostic {
                severity: Severity::Error,
                code: "SCION004".to_string(),
                file: rel,
                message: "Gradle and SwiftPM manifests are forbidden in Project Scion user repos"
                    .to_string(),
            });
            continue;
        }

        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if FORBIDDEN_EXTENSIONS.contains(&ext) {
                diagnostics.push(CheckDiagnostic {
                    severity: Severity::Error,
                    code: "SCION005".to_string(),
                    file: rel,
                    message: format!(
                        "forbidden native source file (.{ext}); Project Scion drives OS views directly from Rust"
                    ),
                });
                continue;
            }

            if ext == "rs" {
                *rust_files_scanned += 1;
                inspect_rust_file(root, &path, &rel, diagnostics);
            }
        }
    }
}

fn inspect_rust_file(
    root: &Path,
    path: &Path,
    rel: &str,
    diagnostics: &mut Vec<CheckDiagnostic>,
) {
    let Ok(content) = fs::read_to_string(path) else {
        return;
    };

    // Flag raw `unsafe {` blocks in user app crates (quarantined FFI crates live under `crates/scion-{ios,android}`).
    let is_ffi_crate = rel.starts_with("crates/scion-ios/")
        || rel.starts_with("crates/scion-android/");

    if !is_ffi_crate && content.contains("unsafe {") {
        diagnostics.push(CheckDiagnostic {
            severity: Severity::Error,
            code: "SCION006".to_string(),
            file: rel.to_string(),
            message: "user application code must be 100% Safe Rust; quarantine unsafe FFI inside scion-ios/scion-android".to_string(),
        });
    }

    // Validate explicit `assets/...` string literals resolve on disk.
    for token in content.split('"') {
        if token.starts_with("assets/") && !token.contains('{') && !token.contains(' ') {
            let asset_path = root.join(token);
            if !asset_path.exists() {
                diagnostics.push(CheckDiagnostic {
                    severity: Severity::Error,
                    code: "SCION007".to_string(),
                    file: rel.to_string(),
                    message: format!("referenced asset '{token}' does not exist at {}", asset_path.display()),
                });
            }
        }
    }
}
