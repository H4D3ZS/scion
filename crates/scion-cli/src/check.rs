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
    } else if let Ok(toml) = fs::read_to_string(&manifest)
        && !toml.contains("scion-ui") && !toml.contains("[workspace]") {
            diagnostics.push(CheckDiagnostic {
                severity: Severity::Warning,
                code: "SCION002".to_string(),
                file: "Cargo.toml".to_string(),
                message: "Cargo.toml does not reference `scion-ui`".to_string(),
            });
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

    // Flag raw `unsafe {` blocks in user app crates. Quarantined FFI lives under the platform
    // crates and `scion-ai`'s `src/ffi/` (native llama.cpp / Apple Foundation Models bindings).
    let is_ffi_crate = rel.starts_with("crates/scion-ios/")
        || rel.starts_with("crates/scion-android/")
        || rel.starts_with("crates/scion-ai/src/ffi/")
        || rel == "crates/scion-wasm-abi/src/guest.rs";

    if !is_ffi_crate && contains_unsafe_block(&content) {
        diagnostics.push(CheckDiagnostic {
            severity: Severity::Error,
            code: "SCION006".to_string(),
            file: rel.to_string(),
            message: "user application code must be 100% Safe Rust; quarantine unsafe FFI inside scion-ios/scion-android".to_string(),
        });
    }

    // Flag secrets stored in plaintext `storage::kv()` instead of the encrypted `SecureStorage`.
    flag_insecure_secret_storage(&content, rel, diagnostics);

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

/// Sensitive key names that must never be persisted via plaintext `storage::kv()`; they belong in
/// the OS-encrypted `scion_platform::SecureStorage` (iOS Keychain / Android KeyStore).
const SENSITIVE_KEY_NAMES: &[&str] = &[
    "token",
    "secret",
    "password",
    "api_key",
    "private_key",
    "refresh_token",
];

/// Flags a store method call on the plaintext key/value store that reads or writes a value under a
/// sensitive key name (e.g. a bearer token or password) — these must use the encrypted
/// `SecureStorage` API instead of the plaintext app-data key/value store. Emits `SCION008`.
///
/// Matches only a genuine method-call expression on the kv store (a `.` must follow the call),
/// so mere mentions of the API in comments, docs, or diagnostic strings are not flagged.
fn flag_insecure_secret_storage(content: &str, rel: &str, diagnostics: &mut Vec<CheckDiagnostic>) {
    // Needle is the full call with closing paren; a method access (`.`) must follow.
    const NEEDLE: &str = "storage::kv()";
    // Bounded forward window scanned after the method access for a sensitive string-literal key.
    const WINDOW: usize = 200;
    let mut search_from = 0usize;
    while let Some(rel_idx) = content[search_from..].find(NEEDLE) {
        let after = search_from + rel_idx + NEEDLE.len();
        search_from = after;
        // Require a method call directly on the store handle (skip insignificant whitespace).
        let rest = content[after..].trim_start();
        if !rest.starts_with('.') {
            continue;
        }
        let mut window_end = (after + WINDOW).min(content.len());
        while window_end > after && !content.is_char_boundary(window_end) {
            window_end -= 1;
        }
        if let Some(key) = sensitive_key_in_literal(&content[after..window_end]) {
            diagnostics.push(CheckDiagnostic {
                severity: Severity::Error,
                code: "SCION008".to_string(),
                file: rel.to_string(),
                message: format!(
                    "sensitive key '{key}' stored via plaintext `storage::kv()`; use encrypted \
                     `scion_platform::SecureStorage` (iOS Keychain / Android KeyStore) instead"
                ),
            });
        }
    }
}

/// Returns the sensitive key name found inside a double-quoted string literal within `window`,
/// matching case-insensitively against [`SENSITIVE_KEY_NAMES`].
fn sensitive_key_in_literal(window: &str) -> Option<&'static str> {
    let bytes = window.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let rest = &window[i + 1..];
            if let Some(close) = rest.find('"') {
                let literal = rest[..close].to_ascii_lowercase();
                for &key in SENSITIVE_KEY_NAMES {
                    if literal.contains(key) {
                        return Some(key);
                    }
                }
                i += 1 + close + 1;
                continue;
            } else {
                break;
            }
        }
        i += 1;
    }
    None
}

/// Scans Rust source code for `unsafe {` blocks while ignoring line/block comments and
/// string literals (preventing false positives on docs or test fixtures).
fn contains_unsafe_block(src: &str) -> bool {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut stripped = String::with_capacity(len);

    while i < len {
        // Line comment `// ...`
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            stripped.push(' ');
            continue;
        }
        // Block comment `/* ... */`
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            stripped.push(' ');
            continue;
        }
        // Raw string literal `r#"..."#`
        if bytes[i] == b'r' {
            let mut j = i + 1;
            let mut hashes = 0usize;
            while j < len && bytes[j] == b'#' {
                hashes += 1;
                j += 1;
            }
            if j < len && bytes[j] == b'"' {
                i = j + 1;
                while i < len {
                    if bytes[i] == b'"' {
                        let mut k = i + 1;
                        let mut matched = 0usize;
                        while matched < hashes && k < len && bytes[k] == b'#' {
                            matched += 1;
                            k += 1;
                        }
                        if matched == hashes {
                            i = k;
                            break;
                        }
                    }
                    i += 1;
                }
                stripped.push(' ');
                continue;
            }
        }
        // Standard string literal `"..."`
        if bytes[i] == b'"' {
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(len);
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            stripped.push(' ');
            continue;
        }
        stripped.push(bytes[i] as char);
        i += 1;
    }

    // Match keyword `unsafe` followed by whitespace and `{`.
    let chars = stripped.char_indices().peekable();
    for (idx, ch) in chars {
        if ch == 'u' && stripped[idx..].starts_with("unsafe") {
            let prev_is_ident = idx > 0
                && stripped.as_bytes()[idx - 1].is_ascii_alphanumeric()
                || (idx > 0 && stripped.as_bytes()[idx - 1] == b'_');
            let after = &stripped[idx + 6..];
            let next_is_ident = after
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_');
            if !prev_is_ident && !next_is_ident && after.trim_start().starts_with('{') {
                return true;
            }
        }
    }
    false
}
