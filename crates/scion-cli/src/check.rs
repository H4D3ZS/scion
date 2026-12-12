//! `scion check` — Fast static pre-flight diagnostics and guardrail enforcement.

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::build_cache::{BuildKind, ScionCargoRunner};
use crate::project_docs::stale_project_docs;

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

/// Overall gate status: a gate never passes silently when part of it could not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GateStatus {
    /// Every check ran and none reported an error.
    Pass,
    /// At least one check reported an error.
    Fail,
    /// No errors, but a check was skipped because a tool or SDK it needs is missing.
    Degraded,
}

/// Outcome of one check inside the gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckOutcome {
    /// Ran, no error.
    Pass,
    /// Ran, reported an error.
    Fail,
    /// Did not run (a missing tool, a flag, nothing to audit); the receipt says why.
    Skipped,
}

/// One line of the gate receipt: what ran and what it found.
#[derive(Clone, Debug, Serialize)]
pub struct GateCheck {
    /// Check name (`static_rules`, `cargo_check`, `release_binary_audit`, ...).
    pub name: &'static str,
    /// Outcome.
    pub outcome: CheckOutcome,
    /// What was checked, or why it was skipped.
    pub detail: String,
}

/// A tool or SDK the gate looked for.
#[derive(Clone, Debug, Serialize)]
pub struct ToolProbe {
    /// Tool name (`cargo`, `android_sdk`, `xcode`).
    pub name: &'static str,
    /// Whether it was found.
    pub found: bool,
    /// Where, or what is missing.
    pub detail: String,
}

/// Verifiable summary of a gate run: the exact git tree it ran on, the tools it found and
/// every check it ran or skipped.
#[derive(Clone, Debug, Default, Serialize)]
pub struct GateReceipt {
    /// `git rev-parse HEAD` of the project, when it is a git checkout.
    pub git_head: Option<String>,
    /// Whether the working tree had uncommitted changes.
    pub git_dirty: Option<bool>,
    /// Tools and SDKs probed.
    pub tools: Vec<ToolProbe>,
    /// Checks, in the order they ran.
    pub checks: Vec<GateCheck>,
}

/// Complete report returned by [`run_check`].
#[derive(Clone, Debug, Serialize)]
pub struct CheckReport {
    /// `true` when zero `Error`-level diagnostics were produced.
    pub passed: bool,
    /// `pass`, `fail`, or `degraded` when a check could not run (see `receipt`).
    pub status: GateStatus,
    /// Root path audited.
    pub project_root: String,
    /// Number of Rust source files scanned.
    pub rust_files_scanned: usize,
    /// Collected diagnostics.
    pub diagnostics: Vec<CheckDiagnostic>,
    /// What ran, on which tree, with which tools.
    pub receipt: GateReceipt,
}

/// A rule enforced by `scion check`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LintDef {
    /// Diagnostic code.
    pub code: &'static str,
    /// What it requires.
    pub summary: &'static str,
}

/// Every diagnostic `scion check` can emit, in code order. Generated documentation lists these.
pub const LINTS: &[LintDef] = &[
    LintDef {
        code: "SCION001",
        summary: "The project has a `Cargo.toml`",
    },
    LintDef {
        code: "SCION002",
        summary: "`Cargo.toml` depends on `scion` / `scion-ui` or is a workspace (warning)",
    },
    LintDef {
        code: "SCION003",
        summary: "No Xcode projects or workspaces",
    },
    LintDef {
        code: "SCION004",
        summary: "No Gradle or SwiftPM manifests",
    },
    LintDef {
        code: "SCION005",
        summary: "No Swift, Kotlin or Objective-C sources",
    },
    LintDef {
        code: "SCION006",
        summary: "`unsafe` blocks only in the quarantined FFI modules",
    },
    LintDef {
        code: "SCION007",
        summary: "Every referenced `assets/` file exists",
    },
    LintDef {
        code: "SCION008",
        summary: "Secrets go in `SecureStorage`, not `storage::kv()`",
    },
    LintDef {
        code: "SCION009",
        summary: "UI modules take colors from theme tokens, not hex literals",
    },
    LintDef {
        code: "SCION010",
        summary: "Money and domain values are integers, not floats",
    },
    LintDef {
        code: "SCION011",
        summary: "`Query` screens handle every state, and lazy lists name a reuse template",
    },
    LintDef {
        code: "SCION012",
        summary: "`domain-*` crates import no framework or IO crates",
    },
    LintDef {
        code: "SCION013",
        summary: "`ARCHITECTURE.md` and `llms.txt` match the code (`--strict` only)",
    },
    LintDef {
        code: "SCION014",
        summary: "`cargo check` passes",
    },
    LintDef {
        code: "SCION015",
        summary: "`cargo check` can run",
    },
    LintDef {
        code: "SCION016",
        summary: "iOS release binaries link no interpreter or dynamic code loader (`--strict` only)",
    },
    LintDef {
        code: "SCION017",
        summary: "No `.unwrap()` / `.expect()` in production code (tests exempt)",
    },
    LintDef {
        code: "SCION018",
        summary: "Every `unsafe` block or fn is preceded by a `// SAFETY:` comment",
    },
    LintDef {
        code: "SCION019",
        summary: "`#[allow(..)]` carries a `reason = \"..\"` (warning)",
    },
    LintDef {
        code: "SCION020",
        summary: "Files with `async` code make no blocking calls (sleep, sync fs, `block_on`) (warning)",
    },
    LintDef {
        code: "SCION021",
        summary: "`[sdk]` enables only known modules and sets no unused `[sdk.usage]` privacy keys (--strict)",
    },
    LintDef {
        code: "SCION022",
        summary: "No hardcoded fixed width `> 360.0` without `max_width` / flex / a responsive helper (clips on 320-375pt phones) (warning)",
    },
    LintDef {
        code: "SCION023",
        summary: "No orientation lock / `resizeableActivity=\"false\"` (breaks Android 16+ large-screen compliance) (warning)",
    },
];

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
    check_project(project_root, run_cargo_check, false)
}

/// Like [`run_check`], and also reports generated documentation that no longer matches the code.
/// Meant for CI, where a commit should carry its documentation with it.
pub fn run_check_strict(project_root: &Path, run_cargo_check: bool) -> CheckReport {
    check_project(project_root, run_cargo_check, true)
}

fn check_project(project_root: &Path, run_cargo_check: bool, strict: bool) -> CheckReport {
    let mut diagnostics = Vec::new();
    let mut rust_files_scanned = 0usize;
    let mut receipt = GateReceipt {
        git_head: git_output(project_root, &["rev-parse", "HEAD"]),
        git_dirty: git_output(project_root, &["status", "--porcelain"]).map(|out| !out.is_empty()),
        ..GateReceipt::default()
    };
    let errors_before = |diagnostics: &[CheckDiagnostic]| {
        diagnostics.iter().filter(|d| d.severity == Severity::Error).count()
    };

    let manifest = project_root.join("Cargo.toml");
    if !manifest.is_file() {
        diagnostics.push(CheckDiagnostic {
            severity: Severity::Error,
            code: "SCION001".to_string(),
            file: "Cargo.toml".to_string(),
            message: "Cargo.toml not found in project root".to_string(),
        });
    } else if let Ok(toml) = fs::read_to_string(&manifest)
        && !depends_on_scion(&toml) && !toml.contains("[workspace]") {
            diagnostics.push(CheckDiagnostic {
                severity: Severity::Warning,
                code: "SCION002".to_string(),
                file: "Cargo.toml".to_string(),
                message: "Cargo.toml does not reference `scion` (or `scion-ui`)".to_string(),
            });
        }

    scan_directory(project_root, project_root, &mut rust_files_scanned, &mut diagnostics);
    let static_errors = errors_before(&diagnostics);
    receipt.checks.push(GateCheck {
        name: "static_rules",
        outcome: if static_errors == 0 { CheckOutcome::Pass } else { CheckOutcome::Fail },
        detail: format!("SCION001-SCION012, SCION017-SCION020, SCION022-SCION023 over {rust_files_scanned} Rust files"),
    });

    if strict && manifest.is_file() {
        let before = errors_before(&diagnostics);
        check_docs_sync(project_root, &mut diagnostics);
        receipt.checks.push(GateCheck {
            name: "docs_sync",
            outcome: if errors_before(&diagnostics) == before { CheckOutcome::Pass } else { CheckOutcome::Fail },
            detail: "ARCHITECTURE.md and llms.txt match the code (SCION013)".to_string(),
        });
        let binaries = crate::release_audit::ios_release_binaries(project_root);
        let before = errors_before(&diagnostics);
        check_release_binaries(project_root, &mut diagnostics);
        receipt.checks.push(if binaries.is_empty() {
            GateCheck {
                name: "release_binary_audit",
                outcome: CheckOutcome::Skipped,
                detail: "no iOS release binary under target/aarch64-apple-ios/release (SCION016)".to_string(),
            }
        } else {
            GateCheck {
                name: "release_binary_audit",
                outcome: if errors_before(&diagnostics) == before { CheckOutcome::Pass } else { CheckOutcome::Fail },
                detail: format!(
                    "{} binaries scanned for wasmi / dlopen / dlsym / NSBundle loading (SCION016)",
                    binaries.len()
                ),
            }
        });
        let before = errors_before(&diagnostics);
        let warnings_before = diagnostics.len();
        check_sdk_consistency(project_root, &mut diagnostics);
        let sdk_ok = errors_before(&diagnostics) == before;
        receipt.checks.push(GateCheck {
            name: "sdk_consistency",
            outcome: if sdk_ok { CheckOutcome::Pass } else { CheckOutcome::Fail },
            detail: format!(
                "[sdk] modules resolve and no unused privacy/usage keys (SCION021); {} note(s)",
                diagnostics.len() - warnings_before
            ),
        });
    } else {
        for (name, detail) in [
            ("docs_sync", "needs --strict"),
            ("release_binary_audit", "needs --strict"),
            ("sdk_consistency", "needs --strict"),
        ] {
            receipt.checks.push(GateCheck { name, outcome: CheckOutcome::Skipped, detail: detail.to_string() });
        }
    }

    receipt.tools.push(probe_tool("cargo", crate::paths::find_tool_in_path("cargo"), "not on PATH"));
    receipt.tools.push(probe_tool(
        "android_sdk",
        crate::paths::find_android_sdk(),
        "ANDROID_HOME / ANDROID_SDK_ROOT unset and no ~/Library/Android/sdk",
    ));
    if cfg!(target_os = "macos") {
        receipt.tools.push(probe_tool("xcode", crate::paths::find_tool_in_path("xcrun"), "xcrun not on PATH"));
    }
    let cargo_found = receipt.tools.iter().any(|t| t.name == "cargo" && t.found);

    if !run_cargo_check {
        receipt.checks.push(GateCheck {
            name: "cargo_check",
            outcome: CheckOutcome::Skipped,
            detail: "--static-only".to_string(),
        });
    } else if !diagnostics.iter().all(|d| d.severity != Severity::Error) {
        receipt.checks.push(GateCheck {
            name: "cargo_check",
            outcome: CheckOutcome::Skipped,
            detail: "static rules already failed".to_string(),
        });
    } else if !cargo_found {
        diagnostics.push(CheckDiagnostic {
            severity: Severity::Error,
            code: "SCION015".to_string(),
            file: "Cargo.toml".to_string(),
            message: "failed to invoke cargo check: cargo is not on PATH".to_string(),
        });
        receipt.checks.push(GateCheck {
            name: "cargo_check",
            outcome: CheckOutcome::Fail,
            detail: "cargo is not on PATH (SCION015)".to_string(),
        });
    } else {
        let output = ScionCargoRunner::detect(BuildKind::Host, project_root)
            .command()
            .arg("check")
            .arg("--manifest-path")
            .arg(&manifest)
            .output();

        let outcome = match output {
            Ok(out) if out.status.success() => CheckOutcome::Pass,
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr);
                diagnostics.push(CheckDiagnostic {
                    severity: Severity::Error,
                    code: "SCION014".to_string(),
                    file: "Cargo.toml".to_string(),
                    message: format!("cargo check failed:\n{}", stderr.trim()),
                });
                CheckOutcome::Fail
            }
            Err(err) => {
                diagnostics.push(CheckDiagnostic {
                    severity: Severity::Error,
                    code: "SCION015".to_string(),
                    file: "Cargo.toml".to_string(),
                    message: format!("failed to invoke cargo check: {err}"),
                });
                CheckOutcome::Fail
            }
        };
        receipt.checks.push(GateCheck {
            name: "cargo_check",
            outcome,
            detail: "cargo check on the project manifest (SCION014 / SCION015)".to_string(),
        });
    }

    // Platform SDKs the project will need to build: missing ones degrade the gate instead of
    // passing in silence.
    for (name, tool, detail) in [
        ("android_sdk", "android_sdk", "Android builds (`scion dev --device android`, `scion ship --platform android`)"),
        ("xcode", "xcode", "iOS builds (`scion dev`, `scion ship`)"),
    ] {
        if let Some(probe) = receipt.tools.iter().find(|t| t.name == tool) {
            receipt.checks.push(GateCheck {
                name,
                outcome: if probe.found { CheckOutcome::Pass } else { CheckOutcome::Skipped },
                detail: format!("{detail}: {}", probe.detail),
            });
        }
    }

    let passed = diagnostics.iter().all(|d| d.severity != Severity::Error);
    let degraded = receipt.checks.iter().any(|c| {
        c.outcome == CheckOutcome::Skipped && matches!(c.name, "android_sdk" | "xcode")
    });
    let status = match (passed, degraded) {
        (false, _) => GateStatus::Fail,
        (true, true) => GateStatus::Degraded,
        (true, false) => GateStatus::Pass,
    };
    CheckReport {
        passed,
        status,
        project_root: project_root.display().to_string(),
        rust_files_scanned,
        diagnostics,
        receipt,
    }
}

fn probe_tool(name: &'static str, found: Option<std::path::PathBuf>, missing: &str) -> ToolProbe {
    match found {
        Some(path) => ToolProbe { name, found: true, detail: path.display().to_string() },
        None => ToolProbe { name, found: false, detail: missing.to_string() },
    }
}

fn git_output(project_root: &Path, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(project_root)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// SCION016 — App Store guideline 2.5.2: every iOS release executable the project has built
/// (`target/aarch64-apple-ios/release/`) must link neither the `wasmi` interpreter nor a dynamic
/// code loader. Nothing to audit (no release artifact yet) is not a diagnostic.
fn check_release_binaries(project_root: &Path, diagnostics: &mut Vec<CheckDiagnostic>) {
    for binary in crate::release_audit::ios_release_binaries(project_root) {
        let file = binary
            .strip_prefix(project_root)
            .unwrap_or(&binary)
            .display()
            .to_string();
        match crate::release_audit::audit_release_binary_for_project(project_root, &binary) {
            Ok(found) => {
                for pattern in found {
                    diagnostics.push(CheckDiagnostic {
                        severity: Severity::Error,
                        code: "SCION016".to_string(),
                        file: file.clone(),
                        message: format!(
                            "release binary contains `{}`: {}. Build without the `ota` / `hot-reload` features and drop the dependency that pulls it in.",
                            pattern.name, pattern.reason
                        ),
                    });
                }
            }
            Err(err) => diagnostics.push(CheckDiagnostic {
                severity: Severity::Error,
                code: "SCION016".to_string(),
                file,
                message: format!("cannot audit release binary: {err}"),
            }),
        }
    }
}

/// SCION013 — reports generated documentation that no longer matches the code.
/// SCION021: the `[sdk]` block is internally consistent. Every enabled module must be a known
/// Wave 1 module (else the generated Info.plist / manifest / privacy declarations are wrong), and
/// every `[sdk.usage]` override key must belong to an enabled module (else it is a dead privacy
/// key — a usage string Apple review will flag as unjustified).
fn check_sdk_consistency(project_root: &Path, diagnostics: &mut Vec<CheckDiagnostic>) {
    let toml = match crate::scion_toml::ScionToml::load(project_root) {
        Ok(t) => t,
        Err(_) => return,
    };
    let enabled = toml.list("sdk.enabled");
    if enabled.is_empty() {
        return;
    }
    let (_, unknown) = crate::sdk_modules::validate_modules(&enabled);
    for name in unknown {
        diagnostics.push(CheckDiagnostic {
            severity: Severity::Error,
            code: "SCION021".to_string(),
            file: "scion.toml".to_string(),
            message: format!(
                "[sdk] enables unknown module '{name}'; valid modules: {}",
                crate::sdk_modules::module_names().join(", ")
            ),
        });
    }
    let allowed = crate::sdk_modules::enabled_usage_keys(&enabled);
    for key in crate::sdk_modules::all_usage_keys() {
        if toml.get(&format!("sdk.usage.{key}")).is_some() && !allowed.contains(&key) {
            diagnostics.push(CheckDiagnostic {
                severity: Severity::Warning,
                code: "SCION021".to_string(),
                file: "scion.toml".to_string(),
                message: format!(
                    "[sdk.usage] sets '{key}' but no enabled module introduces it; remove it or \
                     enable the matching module (unused Info.plist usage strings fail App review)"
                ),
            });
        }
    }
}

fn check_docs_sync(project_root: &Path, diagnostics: &mut Vec<CheckDiagnostic>) {
    let mut report = |file: &str, message: String| {
        diagnostics.push(CheckDiagnostic {
            severity: Severity::Error,
            code: "SCION013".to_string(),
            file: file.to_string(),
            message,
        });
    };
    match stale_project_docs(project_root) {
        Ok(stale) => {
            for file in stale {
                report(
                    file,
                    "out of date; run `scion docs --write` and commit the result".to_string(),
                );
            }
        }
        Err(e) => report("Cargo.toml", format!("cannot generate documentation: {e}")),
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

        // The host project `scion open ios` generates is not part of the app.
        if name == "ios" && dir.file_name().is_some_and(|parent| parent == ".scion") {
            continue;
        }

        // The framework comparison's Flutter and React Native twins (and the probes they share)
        // are other frameworks' apps by design; website build outputs are static web assets.
        if matches!(
            rel.as_str(),
            "benchmarks/compare/flutter_bench"
                | "benchmarks/compare/rn_bench"
                | "benchmarks/compare/ios_probe"
                | "benchmarks/compare/android_probe"
                | "website/dist"
                | "website/.astro"
        ) {
            continue;
        }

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
        || rel.starts_with("crates/scion-plugin/src/ffi/")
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

    // Anti-slop & Clean Architecture / DDD lints (scoped to user app code; the framework's own
    // `crates/scion-*`, `examples/`, and `templates/` trees are exempt so `scion check` stays
    // green on this repo).
    if !is_framework_tree(rel) {
        flag_raw_hex_colors(&content, rel, diagnostics); // SCION009
        flag_domain_floats(&content, rel, diagnostics); // SCION010
        flag_query_and_lazylist(&content, rel, diagnostics); // SCION011
        flag_domain_purity(&content, rel, diagnostics); // SCION012
        flag_production_hygiene(&content, rel, diagnostics); // SCION017-SCION020
        flag_responsive_hazards(&content, rel, diagnostics); // SCION022-SCION023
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

// ---- Anti-slop & Clean Architecture / DDD lints (SCION009-012) ----

/// Monetary / domain float field names that must be modeled as `i64` minor units, never floats.
const MONEY_FIELD_NAMES: &[&str] = &[
    "price", "amount", "total", "subtotal", "tax", "discount", "balance",
];

/// Framework-owned trees exempt from the user-facing anti-slop / DDD lints.
fn is_framework_tree(rel: &str) -> bool {
    rel.starts_with("crates/scion-") || rel.starts_with("examples/") || rel.starts_with("templates/")
}

/// A UI screen/component module (user app convention): a `screens`/`components` directory segment
/// or a `crates/ui-*` layer crate.
fn is_ui_module(rel: &str) -> bool {
    rel.contains("/screens/")
        || rel.contains("/components/")
        || rel.starts_with("crates/ui-")
        || rel.contains("/ui-screens/")
        || rel.contains("/ui-components/")
}

/// A theme/token definition module, where semantic color tokens legitimately hold raw values.
fn is_theme_module(rel: &str) -> bool {
    rel.contains("theme") || rel.contains("tokens") || rel.contains("palette")
}

/// A DDD domain crate (`crates/domain-*` or a `/domain/` layer), which must stay pure.
fn is_domain_crate(rel: &str) -> bool {
    rel.starts_with("crates/domain-") || rel.starts_with("crates/domain/") || rel.contains("/domain/")
}

// ---- Production hygiene (SCION017-020): zero-compile static audit, tests exempt ----

/// Integration tests, benches and examples: never production code.
fn is_test_path(rel: &str) -> bool {
    rel.starts_with("tests/")
        || rel.contains("/tests/")
        || rel.starts_with("benches/")
        || rel.contains("/benches/")
        || rel.starts_with("examples/")
        || rel.contains("/examples/")
}

/// The production part of a file: everything before its first `#[cfg(test)]` (test modules
/// follow the code they test).
fn production_source(content: &str) -> &str {
    content.split("#[cfg(test)]").next().unwrap_or_default()
}

/// The code part of a line (no `//` comment), for rules that must ignore prose.
fn code_of(line: &str) -> &str {
    let code = line.split("//").next().unwrap_or_default();
    code.trim()
}

/// SCION017 `.unwrap()` / `.expect()`, SCION018 `unsafe` without `// SAFETY:`, SCION019
/// `#[allow(..)]` without `reason`, SCION020 blocking calls in a file with `async` code.
fn flag_production_hygiene(content: &str, rel: &str, diagnostics: &mut Vec<CheckDiagnostic>) {
    if is_test_path(rel) {
        return;
    }
    let source = production_source(content);
    let lines: Vec<&str> = source.lines().collect();
    let is_async_file = lines.iter().any(|l| {
        let code = code_of(l);
        code.contains("async fn ") || code.contains(".await") || code.contains("async move") || code.contains("async {")
    });
    let mut push = |code: &str, severity: Severity, line_no: usize, message: String| {
        diagnostics.push(CheckDiagnostic {
            severity,
            code: code.to_string(),
            file: format!("{rel}:{}", line_no + 1),
            message,
        });
    };
    for (i, line) in lines.iter().enumerate() {
        let code = code_of(line);
        if code.is_empty() {
            continue;
        }
        if code.contains(".unwrap()") || code.contains(".expect(") {
            push(
                "SCION017",
                Severity::Error,
                i,
                "`.unwrap()` / `.expect()` in production code: handle the error (`?`, `match`, `unwrap_or_else`) or move it under `#[cfg(test)]`".to_string(),
            );
        }
        if code.contains("unsafe {") || code.contains("unsafe fn ") || code.contains("unsafe impl ") {
            let documented = (i.saturating_sub(3)..=i).any(|j| lines[j].contains("// SAFETY:"));
            if !documented {
                push(
                    "SCION018",
                    Severity::Error,
                    i,
                    "`unsafe` without a `// SAFETY:` comment on the lines above it explaining why the invariants hold".to_string(),
                );
            }
        }
        if (code.starts_with("#[allow(") || code.starts_with("#![allow(")) && !code.contains("reason") {
            push(
                "SCION019",
                Severity::Warning,
                i,
                "`#[allow(..)]` without a `reason = \"..\"`: say why the lint does not apply here".to_string(),
            );
        }
        if is_async_file {
            const BLOCKING: [&str; 7] = [
                "thread::sleep(",
                "std::fs::read",
                "std::fs::write",
                "fs::read_to_string(",
                "block_on(",
                "TcpStream::connect(",
                ".recv()",
            ];
            if let Some(call) = BLOCKING.iter().find(|call| code.contains(*call)) {
                push(
                    "SCION020",
                    Severity::Warning,
                    i,
                    format!("blocking call `{}` in a file with `async` code: it stalls the UI thread; use `cx.spawn` with `scion::net`, or move the work to an `Effect::task`", call.trim_end_matches('(')),
                );
            }
        }
    }
}

fn is_hex_digit(b: u8) -> bool {
    b.is_ascii_hexdigit()
}

/// Orientation-lock values that break Android 16+ large-screen (foldable / tablet / desktop)
/// resizability compliance when pinned.
const LOCKED_ORIENTATIONS: &[&str] = &[
    "portrait",
    "landscape",
    "sensorPortrait",
    "sensorLandscape",
    "reversePortrait",
    "reverseLandscape",
    "userPortrait",
    "userLandscape",
];

/// SCION022 — hardcoded fixed widths `> 360.0` set without a `max_width` / flex / responsive
/// helper (they clip on 320–375pt phones like the iPhone SE / mini). SCION023 — orientation lock
/// or `resizeableActivity="false"`, which breaks Android 16+ large-screen compliance. Both are
/// warnings, scoped to user app code (the framework trees are exempt via the caller).
fn flag_responsive_hazards(content: &str, rel: &str, diagnostics: &mut Vec<CheckDiagnostic>) {
    if is_test_path(rel) {
        return;
    }
    for (i, line) in production_source(content).lines().enumerate() {
        let code = code_of(line);
        if code.is_empty() {
            continue;
        }
        // SCION022: a `.width(<literal>)` over 360.0 with no responsive escape on the same line.
        let responsive_escape = code.contains("max_width")
            || code.contains("Fill")
            || code.contains("flex")
            || code.contains("fluid")
            || code.contains("responsive")
            || code.contains("ResponsiveValue")
            || code.contains("column_width")
            || code.contains(".min(");
        if !responsive_escape
            && let Some(w) = fixed_width_literal(code)
            && w > 360.0
        {
            diagnostics.push(CheckDiagnostic {
                severity: Severity::Warning,
                code: "SCION022".to_string(),
                file: format!("{rel}:{}", i + 1),
                message: format!(
                    "hardcoded fixed width {w} > 360.0 will clip on 320-375pt phones: use `max_width`, flex/`Fill`, or a `scion::responsive` helper (ResponsiveValue / columns_for_min_width)"
                ),
            });
        }
        // SCION023: orientation lock / non-resizeable activity antipatterns.
        let orientation_locked = LOCKED_ORIENTATIONS
            .iter()
            .any(|o| code.contains(&format!("screenOrientation=\"{o}\"")) || code.contains(&format!("screenOrientation=\\\"{o}\\\"")));
        if orientation_locked
            || code.contains("resizeableActivity=\"false\"")
            || code.contains("resizeableActivity=\\\"false\\\"")
        {
            diagnostics.push(CheckDiagnostic {
                severity: Severity::Warning,
                code: "SCION023".to_string(),
                file: format!("{rel}:{}", i + 1),
                message: "orientation lock / resizeableActivity=\"false\" breaks Android 16+ large-screen (foldable/tablet/desktop) compliance: keep activities resizeable and orientation-agnostic".to_string(),
            });
        }
    }
}

/// Parses the numeric literal in the first `.width( <literal> )` call on a line, if the argument is
/// a plain float/int literal (not a variable, token, or responsive expression). Returns `None`
/// otherwise so only genuinely hardcoded widths are flagged.
fn fixed_width_literal(code: &str) -> Option<f32> {
    let start = code.find(".width(")? + ".width(".len();
    let rest = &code[start..];
    let arg: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();
    if arg.is_empty() {
        return None;
    }
    // Require the argument to end the call (a bare literal), e.g. `.width(420.0)`.
    let after = rest[arg.len()..].trim_start();
    if !after.starts_with(')') {
        return None;
    }
    arg.parse::<f32>().ok()
}

/// SCION009 — flags raw hex color literals (`0xRRGGBB[AA]` or `"#rrggbb[aa]"`) inside UI
/// screen/component modules, outside theme/token definitions. Colors must come from
/// `ThemeStyle` semantic tokens.
fn flag_raw_hex_colors(content: &str, rel: &str, diagnostics: &mut Vec<CheckDiagnostic>) {
    if !is_ui_module(rel) || is_theme_module(rel) {
        return;
    }
    let bytes = content.as_bytes();

    // `0x` hex color literals (exactly 6 or 8 hex digits — byte masks like 0xFF are not colors).
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        if bytes[i] == b'0' && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
            let mut j = i + 2;
            while j < bytes.len() && (is_hex_digit(bytes[j]) || bytes[j] == b'_') {
                j += 1;
            }
            let digits: String = content[i + 2..j].chars().filter(|c| *c != '_').collect();
            if digits.len() == 6 || digits.len() == 8 {
                diagnostics.push(CheckDiagnostic {
                    severity: Severity::Error,
                    code: "SCION009".to_string(),
                    file: rel.to_string(),
                    message: format!(
                        "raw hex color literal `0x{digits}` in a UI module; use a semantic `ThemeStyle` token instead"
                    ),
                });
            }
            i = j;
            continue;
        }
        i += 1;
    }

    // `"#rrggbb"` / `"#rrggbbaa"` string literals.
    let mut search = 0usize;
    while let Some(rel_idx) = content[search..].find("\"#") {
        let start = search + rel_idx + 2;
        let mut j = start;
        while j < bytes.len() && is_hex_digit(bytes[j]) {
            j += 1;
        }
        let len = j - start;
        if (len == 6 || len == 8) && content[j..].starts_with('"') {
            diagnostics.push(CheckDiagnostic {
                severity: Severity::Error,
                code: "SCION009".to_string(),
                file: rel.to_string(),
                message: format!(
                    "raw hex color string `\"#{}\"` in a UI module; use a semantic `ThemeStyle` token instead",
                    &content[start..j]
                ),
            });
        }
        search = start;
    }
}

/// Returns `true` if `content` uses `f32`/`f64` as a standalone type token.
fn has_float_type_token(content: &str) -> bool {
    for needle in ["f32", "f64"] {
        let mut search = 0usize;
        while let Some(rel_idx) = content[search..].find(needle) {
            let idx = search + rel_idx;
            let before_ok = idx == 0
                || !matches!(content.as_bytes()[idx - 1], b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_');
            let after_idx = idx + needle.len();
            let after_ok = after_idx >= content.len()
                || !matches!(content.as_bytes()[after_idx], b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_');
            if before_ok && after_ok {
                return true;
            }
            search = idx + needle.len();
        }
    }
    false
}

/// SCION010 — flags floating-point money/domain modeling: any `f32`/`f64` in a domain crate, or a
/// struct field named `price`/`amount`/`total`/… declared as `f32`/`f64` anywhere. Money must be
/// `i64` minor units with checked arithmetic.
fn flag_domain_floats(content: &str, rel: &str, diagnostics: &mut Vec<CheckDiagnostic>) {
    if is_domain_crate(rel) && has_float_type_token(content) {
        diagnostics.push(CheckDiagnostic {
            severity: Severity::Error,
            code: "SCION010".to_string(),
            file: rel.to_string(),
            message:
                "floating-point type in a domain crate; model money as `i64` minor units with checked arithmetic"
                    .to_string(),
        });
    }

    for &name in MONEY_FIELD_NAMES {
        let mut search = 0usize;
        while let Some(rel_idx) = content[search..].find(name) {
            let idx = search + rel_idx;
            search = idx + name.len();
            // Require a whole-word field name immediately followed by `: f32|f64`.
            let before_ok = idx == 0
                || !matches!(content.as_bytes()[idx - 1], b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_');
            if !before_ok {
                continue;
            }
            let rest = content[idx + name.len()..].trim_start();
            let Some(after_colon) = rest.strip_prefix(':') else {
                continue;
            };
            let ty = after_colon.trim_start();
            if ty.starts_with("f32") || ty.starts_with("f64") {
                diagnostics.push(CheckDiagnostic {
                    severity: Severity::Error,
                    code: "SCION010".to_string(),
                    file: rel.to_string(),
                    message: format!(
                        "monetary field `{name}` typed as float; use `Money` / `i64` minor units with checked arithmetic"
                    ),
                });
            }
        }
    }
}

/// SCION011 — in UI modules, flags a `.lazy_list(` invocation with no explicit `template_id`
/// (unpooled list), and a `Query<T>` view that fails to handle both `QueryState::Loading` and
/// `QueryState::Error`.
fn flag_query_and_lazylist(content: &str, rel: &str, diagnostics: &mut Vec<CheckDiagnostic>) {
    if !is_ui_module(rel) {
        return;
    }

    if content.contains(".lazy_list(")
        && !content.contains("lazy_list_templated")
        && !content.contains(".template_id(")
    {
        diagnostics.push(CheckDiagnostic {
            severity: Severity::Error,
            code: "SCION011".to_string(),
            file: rel.to_string(),
            message:
                "`.lazy_list(...)` without an explicit `.template_id(...)`; pooled lists must declare a template"
                    .to_string(),
        });
    }

    if content.contains("QueryState")
        && (!content.contains("QueryState::Loading") || !content.contains("QueryState::Error"))
    {
        diagnostics.push(CheckDiagnostic {
            severity: Severity::Error,
            code: "SCION011".to_string(),
            file: rel.to_string(),
            message:
                "`Query<T>` view must handle all four states (missing `QueryState::Loading` and/or `QueryState::Error`)"
                    .to_string(),
        });
    }
}

/// Framework crate identifiers a pure domain crate must never depend on.
const DOMAIN_FORBIDDEN_CRATES: &[&str] = &[
    "scion::",
    "scion_core",
    "scion_ui",
    "scion_platform",
    "scion_ios",
    "scion_android",
    "scion_web",
    "scion_ai",
];

/// Whether a manifest depends on the umbrella `scion` crate or the `scion-ui` facade.
fn depends_on_scion(toml: &str) -> bool {
    toml.contains("scion-ui")
        || toml.lines().any(|line| {
            let line = line.trim_start();
            line.starts_with("scion =")
                || line.starts_with("scion.")
                || line == "[dependencies.scion]"
                || line.starts_with("scion-framework =")
                || line.starts_with("scion-framework.")
                || line == "[dependencies.scion-framework]"
        })
}

/// SCION012 — flags a `crates/domain-*` file importing any Scion framework / IO crate, violating
/// the Clean Architecture inward-only dependency rule.
fn flag_domain_purity(content: &str, rel: &str, diagnostics: &mut Vec<CheckDiagnostic>) {
    if !is_domain_crate(rel) {
        return;
    }
    for &krate in DOMAIN_FORBIDDEN_CRATES {
        if content.contains(krate) {
            diagnostics.push(CheckDiagnostic {
                severity: Severity::Error,
                code: "SCION012".to_string(),
                file: rel.to_string(),
                message: format!(
                    "domain crate depends on `{krate}`; domain layer must be pure (inward-only dependencies)"
                ),
            });
        }
    }
}

#[cfg(test)]
mod lint_tests {
    use super::*;

    fn codes(diags: &[CheckDiagnostic]) -> Vec<&str> {
        diags.iter().map(|d| d.code.as_str()).collect()
    }

    #[test]
    fn scion022_flags_hardcoded_wide_fixed_width() {
        let mut d = Vec::new();
        flag_responsive_hazards("cx.view(..).width(420.0);", "apps/shop/src/screens/home.rs", &mut d);
        assert!(codes(&d).contains(&"SCION022"), "wide hardcoded width should flag");

        // A narrow fixed width (<= 360) is fine on phones.
        let mut ok = Vec::new();
        flag_responsive_hazards("cx.view(..).width(320.0);", "apps/shop/src/screens/home.rs", &mut ok);
        assert!(!codes(&ok).contains(&"SCION022"));

        // A wide width WITH a responsive escape (max_width) is intentional, not flagged.
        let mut escaped = Vec::new();
        flag_responsive_hazards("card.width(680.0).max_width(680.0);", "apps/shop/src/screens/home.rs", &mut escaped);
        assert!(!codes(&escaped).contains(&"SCION022"));

        // A non-literal width (a variable or responsive expression) is not flagged.
        let mut dyn_w = Vec::new();
        flag_responsive_hazards("row.width(col_w);", "apps/shop/src/screens/home.rs", &mut dyn_w);
        assert!(!codes(&dyn_w).contains(&"SCION022"));
    }

    #[test]
    fn scion023_flags_orientation_lock_and_non_resizeable() {
        let mut d = Vec::new();
        flag_responsive_hazards("let m = \"screenOrientation=\\\"portrait\\\"\";", "apps/app/src/android.rs", &mut d);
        assert!(codes(&d).contains(&"SCION023"), "orientation lock should flag");

        let mut d2 = Vec::new();
        flag_responsive_hazards("xml.push(\"resizeableActivity=\\\"false\\\"\");", "apps/app/src/android.rs", &mut d2);
        assert!(codes(&d2).contains(&"SCION023"));

        // Resizeable / unspecified orientation is fine.
        let mut ok = Vec::new();
        flag_responsive_hazards("let m = \"resizeableActivity=\\\"true\\\"\";", "apps/app/src/android.rs", &mut ok);
        assert!(!codes(&ok).contains(&"SCION023"));
    }

    #[test]
    fn responsive_hazards_exempt_tests() {
        let mut d = Vec::new();
        flag_responsive_hazards("foo.width(999.0);", "apps/app/tests/layout.rs", &mut d);
        assert!(d.is_empty(), "test files are exempt");
    }

    #[test]
    fn scion009_flags_raw_hex_in_ui_but_not_theme_or_tokens() {
        let mut d = Vec::new();
        flag_raw_hex_colors(".background(0xFF3366FF)", "crates/ui-screens/src/catalog.rs", &mut d);
        assert!(codes(&d).contains(&"SCION009"));

        let mut d2 = Vec::new();
        flag_raw_hex_colors("let accent = \"#FF3366\";", "apps/shop-mobile/src/screens/cart.rs", &mut d2);
        assert!(codes(&d2).contains(&"SCION009"));

        // Theme token definitions are exempt.
        let mut d3 = Vec::new();
        flag_raw_hex_colors("let accent = 0xFF3366FF;", "crates/ui-theme/src/tokens.rs", &mut d3);
        assert!(d3.is_empty());

        // 2-digit byte masks are not colors.
        let mut d4 = Vec::new();
        flag_raw_hex_colors("let mask = 0xFF;", "crates/ui-screens/src/x.rs", &mut d4);
        assert!(d4.is_empty());

        // Token-based UI is clean.
        let mut d5 = Vec::new();
        flag_raw_hex_colors(".background(theme.accent)", "crates/ui-screens/src/catalog.rs", &mut d5);
        assert!(d5.is_empty());
    }

    #[test]
    fn scion010_flags_domain_floats_and_money_fields() {
        let mut d = Vec::new();
        flag_domain_floats("pub struct Money { minor: f64 }", "crates/domain-catalog/src/money.rs", &mut d);
        assert!(codes(&d).contains(&"SCION010"));

        // money-named float field anywhere (not just domain).
        let mut d2 = Vec::new();
        flag_domain_floats("struct Line { price: f32 }", "crates/app-shop/src/cart.rs", &mut d2);
        assert!(codes(&d2).contains(&"SCION010"));

        // i64 money in a domain crate is clean.
        let mut d3 = Vec::new();
        flag_domain_floats("pub struct Money { minor_units: i64 }", "crates/domain-cart/src/lib.rs", &mut d3);
        assert!(d3.is_empty());
    }

    #[test]
    fn scion011_flags_unpooled_lazylist_and_incomplete_query() {
        let mut d = Vec::new();
        flag_query_and_lazylist("cx.lazy_list(n, |cx, i| row(cx, i))", "crates/ui-screens/src/feed.rs", &mut d);
        assert!(codes(&d).contains(&"SCION011"));

        let mut d2 = Vec::new();
        flag_query_and_lazylist(
            "match q { QueryState::Loading => a, QueryState::Ready(v) => b }",
            "crates/ui-screens/src/feed.rs",
            &mut d2,
        );
        assert!(codes(&d2).contains(&"SCION011")); // missing Error arm

        // Pooled list + full 4-state handling is clean.
        let mut d3 = Vec::new();
        flag_query_and_lazylist(
            "cx.lazy_list(n, b).template_id(1); match q { QueryState::Loading=>a, QueryState::Error(_)=>b, QueryState::Ready(v)=>c, QueryState::Idle=>d }",
            "crates/ui-screens/src/feed.rs",
            &mut d3,
        );
        assert!(d3.is_empty());
    }

    #[test]
    fn scion012_flags_framework_imports_in_domain() {
        let mut d = Vec::new();
        flag_domain_purity("use scion_core::Signal;", "crates/domain-cart/src/lib.rs", &mut d);
        assert!(codes(&d).contains(&"SCION012"));

        // pure domain is clean.
        let mut d2 = Vec::new();
        flag_domain_purity("use std::collections::HashMap;", "crates/domain-cart/src/lib.rs", &mut d2);
        assert!(d2.is_empty());

        // app layer may import scion_core (not a domain crate).
        let mut d3 = Vec::new();
        flag_domain_purity("use scion_core::Store;", "crates/app-shop/src/lib.rs", &mut d3);
        assert!(d3.is_empty());
    }

    #[test]
    fn scion017_to_020_audit_production_code_but_not_tests() {
        let src = "fn load() -> u32 {\n    let v = std::fs::read_to_string(\"x\").unwrap();\n    v.len() as u32\n}\n\
                   async fn go() { std::thread::sleep(std::time::Duration::from_secs(1)); go2().await }\n\
                   #[allow(dead_code)]\nfn dead() {}\n\
                   fn raw() { unsafe { std::hint::unreachable_unchecked() } }\n\
                   // SAFETY: the pointer came from Box::into_raw above.\nfn ok() { unsafe { drop(Box::from_raw(std::ptr::null_mut::<u8>())) } }\n\
                   #[cfg(test)]\nmod tests { fn t() { None::<u8>.unwrap(); unsafe { } } }\n";
        let mut d = Vec::new();
        flag_production_hygiene(src, "crates/app-shell/src/lib.rs", &mut d);
        let codes = codes(&d);
        assert_eq!(codes.iter().filter(|c| **c == "SCION017").count(), 1, "{d:?}");
        assert_eq!(codes.iter().filter(|c| **c == "SCION018").count(), 1, "{d:?}");
        assert_eq!(codes.iter().filter(|c| **c == "SCION019").count(), 1, "{d:?}");
        // The sync file read and the sleep both block an async file.
        assert_eq!(codes.iter().filter(|c| **c == "SCION020").count(), 2, "{d:?}");
        assert!(d.iter().any(|x| x.code == "SCION017" && x.file.ends_with(":2")), "line numbers: {d:?}");

        // Integration tests and documented allows are clean; a sync file may read a file.
        let mut t = Vec::new();
        flag_production_hygiene(src, "tests/smoke.rs", &mut t);
        assert!(t.is_empty());
        let mut a = Vec::new();
        flag_production_hygiene(
            "#[allow(clippy::too_many_arguments, reason = \"mirrors the op\")]\nfn f() { let _ = std::fs::read_to_string(\"x\"); }\n",
            "src/lib.rs",
            &mut a,
        );
        assert!(a.is_empty(), "{a:?}");
    }

    #[test]
    fn every_emitted_code_is_documented() {
        let codes: Vec<&str> = LINTS.iter().map(|lint| lint.code).collect();
        let expected: Vec<String> = (1..=LINTS.len()).map(|n| format!("SCION{n:03}")).collect();
        assert_eq!(codes, expected);

        let source = include_str!("check.rs");
        let emitted = source.split("code: \"").skip(1).filter_map(|s| s.get(..8));
        for code in emitted.filter(|c| c.starts_with("SCION")) {
            assert!(codes.contains(&code), "{code} is emitted but not in LINTS");
        }
    }
}
