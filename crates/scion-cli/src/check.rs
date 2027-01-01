//! `scion check` — Fast static pre-flight diagnostics and guardrail enforcement.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::api_index::is_framework_checkout;
use crate::app_assets;
use crate::build_cache::{self, BuildKind, ScionCargoRunner};
use crate::build_lock;
use crate::project_docs::{ARCHITECTURE_FILE, LLMS_FILE, stale_project_docs};
use crate::receipts::ReceiptStore;
use crate::release_audit::{AuditedBinary, BuiltBinary};

mod account;
mod launch;
mod layers;
mod process;
mod sdk_features;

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

/// What `scion diagnose` makes of a failed `cargo check`, appended to the SCION014 message so the
/// person or agent reading the gate gets the classification, the fix and the knowledge entries
/// without a second command. Entries are named, never applied.
fn diagnosed(stderr: &str, project_root: &Path) -> String {
    let found = crate::diagnose::retrieve(stderr, Some(project_root));
    if found.is_empty() {
        return String::new();
    }
    let mut out = String::from("\n\nscion diagnose:\n");
    out.push_str(&found.render());
    out.trim_end().to_string()
}

/// Overall gate status: a gate never passes silently when part of it could not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GateStatus {
    /// Every check ran and none reported an error.
    Pass,
    /// At least one check reported an error.
    Fail,
    /// No errors, but a check that was asked for did not run ([`Skip::NotRun`]): this machine lacks a tool,
    /// an SDK or a built binary for it. What is wrong with the project itself is an error, not this.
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
    /// Did not run; [`GateCheck::skip`] and the detail say why.
    Skipped,
}

/// Why a check did not run. Only the first reason counts against the gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Skip {
    /// It was asked for and could not run. The gate is [`GateStatus::Degraded`].
    NotRun,
    /// The caller chose a gate without it: no `--strict`, or `--static-only`.
    NotAskedFor,
    /// It ran as far as it could: the project has nothing of the kind it checks.
    NothingToCheck,
    /// No option of `scion check` does this; another command does, or a person. The line is there so that a pass is not
    /// read as covering it.
    NotExecuted,
}

/// One line of the gate receipt: what ran and what it found.
#[derive(Clone, Debug, Serialize)]
pub struct GateCheck {
    /// Check name (`static_rules`, `cargo_check`, `release_binary_audit`, ...).
    pub name: &'static str,
    /// Outcome.
    pub outcome: CheckOutcome,
    /// Why it did not run, if it was skipped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip: Option<Skip>,
    /// What was checked, or why it was skipped.
    pub detail: String,
}

impl GateCheck {
    /// A check that ran.
    fn ran(name: &'static str, ok: bool, detail: impl Into<String>) -> Self {
        let outcome = if ok { CheckOutcome::Pass } else { CheckOutcome::Fail };
        Self { name, outcome, skip: None, detail: detail.into() }
    }

    /// A check that did not. The detail starts with the reason, so that no line of a receipt can be read as
    /// work that was done.
    fn skipped(name: &'static str, skip: Skip, why: impl std::fmt::Display) -> Self {
        let reason = match skip {
            Skip::NotRun => "NOT RUN",
            Skip::NotAskedFor => "not asked for",
            Skip::NothingToCheck => "nothing to check",
            Skip::NotExecuted => "not executed",
        };
        Self { name, outcome: CheckOutcome::Skipped, skip: Some(skip), detail: format!("{reason}: {why}") }
    }

    /// This check, failed when something it is for could not be read. What it did find still counts.
    fn unless_unread(mut self, unread: &[String], diagnostics: &mut Vec<CheckDiagnostic>) -> Self {
        if unread.is_empty() {
            return self;
        }
        diagnostics.extend(unread.iter().map(|what| CheckDiagnostic {
            severity: Severity::Error,
            code: "SCION028".to_string(),
            file: "Cargo.toml".to_string(),
            message: format!("`{}` did not see the whole project: {what}", self.name),
        }));
        let detail = format!("NOT COMPLETE: {} thing(s) could not be read (SCION028); {}", unread.len(), self.detail);
        self = Self::ran(self.name, false, detail);
        self
    }

    /// Whether the gate cannot pass because of this one. A skip has to say that it is harmless to be so.
    pub(crate) fn degrades(&self) -> bool {
        self.outcome == CheckOutcome::Skipped
            && !matches!(self.skip, Some(Skip::NotAskedFor | Skip::NothingToCheck | Skip::NotExecuted))
    }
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

/// A directory whose files no static rule read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnreadDirectory {
    /// Path, relative to the project.
    pub path: String,
    /// Why it is left out.
    pub reason: &'static str,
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
    /// Checks, in the order they ran. Every check has a line here, also when it did not run. Those of
    /// [`crate::sdlc`] are here only in a project that keeps such records.
    pub checks: Vec<GateCheck>,
    /// The directories that `static_rules` left out, in path order. Whatever is in them was not checked.
    pub not_read: Vec<UnreadDirectory>,
    /// The iOS release binaries `release_binary_audit` read.
    pub release_binaries: Vec<AuditedBinary>,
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
        summary: "No Swift, Kotlin, Java or Objective-C sources, except in `native/ios/` and `native/android/` of a plugin crate whose `scion-plugin.toml` names that phone under `[plugin] native`",
    },
    LintDef {
        code: "SCION006",
        summary: "`unsafe` code only in the quarantined FFI modules",
    },
    LintDef {
        code: "SCION007",
        summary: "Every referenced asset is a file under `assets/` that gets packaged",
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
        summary: "`Query` screens handle every state, and lists are virtual lists: `lazy_list` draws no rows",
    },
    LintDef {
        code: "SCION012",
        summary: "Source of the domain layer names no framework crate",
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
        summary: "iOS release binaries link no interpreter, dynamic code loader or DevTools server (`--strict` only)",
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
        summary: "Every sdk module an app compiles is enabled in `[sdk]`, which names only known modules and sets no unused `[sdk.usage]` keys (--strict)",
    },
    LintDef {
        code: "SCION022",
        summary: "No hardcoded fixed width `> 360.0` without `max_width` / flex / a responsive helper (clips on 320-375pt phones) (warning)",
    },
    LintDef {
        code: "SCION023",
        summary: "No orientation lock / `resizeableActivity=\"false\"` (breaks Android 16+ large-screen compliance) (warning)",
    },
    LintDef {
        code: "SCION024",
        summary: "Every native method of the Android runner is exported by the packaged library (checked by `scion ship`)",
    },
    LintDef {
        code: "SCION025",
        summary: "System symbols named in code have a drawing on Android and the web, not only on iOS (warning)",
    },
    LintDef {
        code: "SCION026",
        summary: "Nothing builds against what its layer may not use: `domain`, `ports` and `contract` no framework, platform, HTTP or database crate and no disk or network of `std`; with `infra` crates in the project, `app`, `state` and `ui` no HTTP or database crate; a `backend` no part of the app's framework",
    },
    LintDef {
        code: "SCION027",
        summary: "Every crate and module with a layer depends only on layers its own may use (`domain` <- `ports` <- `app` <- `infra`; `state` never on `ui`; `ui` never on `infra`; only `shell` on all of the app; no part of the app on `backend`)",
    },
    LintDef {
        code: "SCION028",
        summary: "Every manifest, setting and source file of the project can be read, so that no rule passes on what it did not see",
    },
    LintDef {
        code: "SCION029",
        summary: "No more circles of modules that use each other than `module_cycles` in `[workspace.metadata.scion.limits]` allows, if it is set",
    },
    LintDef {
        code: "SCION030",
        summary: "No source file has more lines than `file_lines` in `[workspace.metadata.scion.limits]` allows, if it is set",
    },
    LintDef {
        code: "SCION031",
        summary: "Every line of `[store.products]` in `scion.toml` means something, an app that sells registers the plugins of both stores, and no release has the fake store",
    },
    LintDef {
        code: "SCION032",
        summary: "In a project with `[sdlc]` in `scion.toml`, no record of `docs/sdlc/` claims more than there is behind it",
    },
    LintDef {
        code: "SCION033",
        summary: "In such a project, every signature is one of a listed approver and for the text as it is now",
    },
    LintDef {
        code: "SCION034",
        summary: "An app with a gate or a sign-in calls `signed_out()` somewhere, so that the next person finds nothing of the last one",
    },
    LintDef {
        code: "SCION035",
        summary: "A handler for what a phone starts the app for with no screen is registered before a screen is built, on both phones",
    },
];

const FORBIDDEN_EXTENSIONS: &[&str] = &["swift", "kt", "kts", "java", "m", "mm"];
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
    check_project(project_root, run_cargo_check, Strictness::Default)
}

/// Like [`run_check`], and also reports generated documentation that no longer matches the code.
/// Meant for CI, where a commit should carry its documentation with it.
pub fn run_check_strict(project_root: &Path, run_cargo_check: bool) -> CheckReport {
    check_project(project_root, run_cargo_check, Strictness::Strict)
}

/// Like [`run_check_strict`], but starts no Cargo, which a project can replace with a toolchain of
/// its own. The release binaries are therefore not located, and the receipt says so.
pub fn run_check_strict_read_only(project_root: &Path) -> CheckReport {
    check_project(project_root, false, Strictness::StrictReadOnly)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Strictness {
    Default,
    Strict,
    StrictReadOnly,
}

fn check_project(
    project_root: &Path,
    run_cargo_check: bool,
    strictness: Strictness,
) -> CheckReport {
    let strict = strictness != Strictness::Default;
    let mut diagnostics = Vec::new();
    let mut scan = Scan::default();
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

    scan_directory(project_root, project_root, &mut scan, &mut diagnostics);
    std::mem::take(&mut scan.accounts).judge(&mut diagnostics);
    std::mem::take(&mut scan.launches).judge(|dir| package_in(&project_root.join(dir)), &mut diagnostics);
    let rust_files_scanned = scan.rust_files;
    if manifest.is_file() && rust_files_scanned == 0 {
        scan.unread.push("there is no Rust file in it".to_string());
    }
    let mut detail =
        format!("SCION001-SCION012, SCION017-SCION020, SCION022-SCION023, SCION025, SCION034-SCION035 over {rust_files_scanned} Rust files");
    if scan.framework_files > 0 {
        detail += &format!(
            ", but only SCION003-SCION008 over the {} of them in `crates/scion-*`, `examples` and `templates`",
            scan.framework_files
        );
    }
    scan.not_read.sort_by(|a, b| a.path.cmp(&b.path));
    if !scan.not_read.is_empty() {
        let each: Vec<String> = scan.not_read.iter().map(|dir| format!("{} ({})", dir.path, dir.reason)).collect();
        detail += &format!("; NOT READ: {}", each.join(", "));
    }
    receipt.not_read = std::mem::take(&mut scan.not_read);
    detail += &format!("; {}", crate::commerce::check(project_root, &mut diagnostics));
    let rules = GateCheck::ran("static_rules", errors_before(&diagnostics) == 0, detail);
    receipt.checks.push(rules.unless_unread(&scan.unread, &mut diagnostics));

    if !manifest.is_file() {
        for name in ["layers", "crates_read", "modules", "limits", "docs_sync", "release_binary_audit", "sdk_consistency"] {
            receipt.checks.push(GateCheck::skipped(name, Skip::NotRun, "there is no Cargo.toml"));
        }
    } else {
        let not_asked = match strictness {
            Strictness::StrictReadOnly => {
                Some((Skip::NotRun, "counting the crates runs Cargo, and this workspace is read-only"))
            }
            Strictness::Default if !run_cargo_check => {
                Some((Skip::NotAskedFor, "whether `layers` saw every crate Cargo has needs --strict or `cargo check`"))
            }
            _ => None,
        };
        receipt.checks.extend(layers::check_layers(project_root, not_asked, &mut diagnostics));
    }
    if strict && manifest.is_file() {
        receipt.checks.push(check_docs_sync(project_root, &mut diagnostics));
        receipt.checks.push(if strictness == Strictness::StrictReadOnly {
            let why = "locating the release binaries runs Cargo, and this workspace is read-only";
            GateCheck::skipped("release_binary_audit", Skip::NotRun, why)
        } else {
            match crate::release_audit::audit_built_binaries(project_root) {
                Ok(binaries) => {
                    let check = check_release_binaries(project_root, &binaries, &mut diagnostics);
                    receipt.release_binaries = binaries.into_iter().map(|binary| binary.record).collect();
                    check
                }
                Err(err) => {
                    diagnostics.push(CheckDiagnostic {
                        severity: Severity::Error,
                        code: "SCION016".to_string(),
                        file: "Cargo.toml".to_string(),
                        message: err,
                    });
                    let detail = "release binaries could not be located and read (SCION016)";
                    GateCheck::ran("release_binary_audit", false, detail)
                }
            }
        });
        receipt.checks.push(check_sdk_consistency(project_root, strictness, &mut diagnostics));
    } else if !strict && manifest.is_file() {
        for name in ["docs_sync", "release_binary_audit", "sdk_consistency"] {
            receipt.checks.push(GateCheck::skipped(name, Skip::NotAskedFor, "needs --strict"));
        }
    }

    receipt.checks.extend(process::check_process(project_root, &ReceiptStore::default(), &mut diagnostics));

    receipt.tools.push(probe_tool("cargo", crate::paths::find_tool_in_path("cargo"), "not on PATH"));
    receipt.tools.push(probe_tool(
        "android_sdk",
        crate::paths::find_android_sdk(),
        "ANDROID_HOME / ANDROID_SDK_ROOT unset and no ~/Library/Android/sdk",
    ));
    if cfg!(target_os = "macos") {
        // `xcrun` is on every Mac's PATH, Xcode or not, so it cannot be what is probed.
        receipt.tools.push(probe_tool(
            "xcode",
            crate::paths::find_xcode_with_ios_platform(),
            "no Xcode with the iOS platform is selected (`xcode-select -p`)",
        ));
    }
    let cargo_found = receipt.tools.iter().any(|t| t.name == "cargo" && t.found);

    if !run_cargo_check {
        receipt.checks.push(GateCheck::skipped("cargo_check", Skip::NotAskedFor, "--static-only"));
    } else if !diagnostics.iter().all(|d| d.severity != Severity::Error) {
        receipt.checks.push(GateCheck::skipped("cargo_check", Skip::NotRun, "the checks above already failed"));
    } else if !cargo_found {
        diagnostics.push(CheckDiagnostic {
            severity: Severity::Error,
            code: "SCION015".to_string(),
            file: "Cargo.toml".to_string(),
            message: "failed to invoke cargo check: cargo is not on PATH".to_string(),
        });
        receipt.checks.push(GateCheck::ran("cargo_check", false, "cargo is not on PATH (SCION015)"));
    } else {
        let runner = ScionCargoRunner::detect(BuildKind::Host, project_root);
        let output = build_lock::hold(project_root, Some(runner.target_dir()), "scion check")
            .map_err(std::io::Error::from)
            .and_then(|_lock| {
                build_lock::output(
                    runner.command().arg("check").arg("--manifest-path").arg(&manifest),
                )
            });

        let ok = match output {
            Ok(out) if out.status.success() => true,
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr);
                diagnostics.push(CheckDiagnostic {
                    severity: Severity::Error,
                    code: "SCION014".to_string(),
                    file: "Cargo.toml".to_string(),
                    message: format!("cargo check failed:\n{}{}", stderr.trim(), diagnosed(&stderr, project_root)),
                });
                false
            }
            Err(err) => {
                diagnostics.push(CheckDiagnostic {
                    severity: Severity::Error,
                    code: "SCION015".to_string(),
                    file: "Cargo.toml".to_string(),
                    message: format!("failed to invoke cargo check: {err}"),
                });
                false
            }
        };
        let detail = format!(
            "`cargo check` of the default members, with their default features and without tests, for {} only (SCION014 / SCION015)",
            cargo_check_target(project_root)
        );
        receipt.checks.push(GateCheck::ran("cargo_check", ok, detail));
    }
    // An error in it shows only when someone builds for the phone, and the line above would look like a pass over it.
    receipt.checks.push(GateCheck::skipped(
        "cargo_check_devices",
        Skip::NotExecuted,
        "no step of `scion check` compiles for iOS or Android, so code under `cfg(target_os)` for a phone was not compiled; \
         `scion dev` and `scion ship` compile it",
    ));

    // Platform SDKs the project will need to build: missing ones degrade the gate instead of
    // passing in silence.
    for (name, tool, detail) in [
        ("android_sdk", "android_sdk", "Android builds (`scion dev --device android`, `scion ship --platform android`)"),
        ("xcode", "xcode", "iOS builds (`scion dev`, `scion ship`)"),
    ] {
        receipt.checks.push(match receipt.tools.iter().find(|t| t.name == tool) {
            Some(probe) if probe.found => GateCheck::ran(name, true, format!("{detail}: {}", probe.detail)),
            Some(probe) => GateCheck::skipped(name, Skip::NotRun, format!("{detail}: {}", probe.detail)),
            None => GateCheck::skipped(name, Skip::NothingToCheck, format!("{detail} need macOS")),
        });
    }

    let passed = diagnostics.iter().all(|d| d.severity != Severity::Error);
    let degraded = receipt.checks.iter().any(GateCheck::degrades);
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

/// What a `cargo check` without `--target` compiles for: this computer, unless Cargo's settings name a target.
fn cargo_check_target(project_root: &Path) -> String {
    let set = std::env::var("CARGO_BUILD_TARGET").ok().filter(|target| !target.is_empty()).or_else(|| {
        let configs = build_cache::cargo_configs(project_root, &|key| std::env::var_os(key));
        configs.iter().find_map(|(_, config)| build_cache::build_string(config, "target"))
    });
    match set {
        Some(target) => format!("the target that Cargo's settings name ({target})"),
        None => format!("this computer ({} {})", std::env::consts::OS, std::env::consts::ARCH),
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

/// SCION016 — App Store guideline 2.5.2: no iOS release executable the project has built may link the
/// `wasmi` interpreter, a dynamic code loader or the DevTools server. One that the current source does not
/// build is audited too, but passing says nothing about what would ship, so then the check has not run.
fn check_release_binaries(
    project_root: &Path,
    binaries: &[BuiltBinary],
    diagnostics: &mut Vec<CheckDiagnostic>,
) -> GateCheck {
    for binary in binaries {
        for pattern in &binary.found {
            diagnostics.push(CheckDiagnostic {
                severity: Severity::Error,
                code: "SCION016".to_string(),
                file: binary.record.path.clone(),
                message: format!(
                    "release binary contains `{}`: {}. Build without the `ota` / `hot-reload` / `devtools` features and drop the dependency that pulls it in.",
                    pattern.name, pattern.reason
                ),
            });
        }
    }
    let dirty = binaries.iter().any(|binary| !binary.found.is_empty());
    let unproven = if dirty { Vec::new() } else { crate::release_audit::unproven(project_root, binaries) };
    let name = "release_binary_audit";
    if dirty {
        GateCheck::ran(name, false, format!("{} binaries scanned (SCION016)", binaries.len()))
    } else if binaries.is_empty() {
        let why = "this project has built no iOS release binary, so none was scanned (SCION016)";
        GateCheck::skipped(name, Skip::NotRun, why)
    } else if !unproven.is_empty() {
        let each = unproven.iter().map(|(path, why)| format!("{path} is not evidence for this source: {why}"));
        GateCheck::skipped(name, Skip::NotRun, format!("{} (SCION016)", each.collect::<Vec<_>>().join("; ")))
    } else {
        let scanned = "binaries scanned for wasmi / dlopen / dlsym / bundle loading / DevTools (SCION016)";
        GateCheck::ran(name, true, format!("{} {scanned}", binaries.len()))
    }
}

/// SCION021: what each app compiles and what `[sdk]` declares are the same modules, every one of them is
/// known, and every `[sdk.usage]` override key belongs to one that is enabled (else it is a dead privacy
/// key — a usage string Apple review will flag as unjustified).
///
/// The two are separate switches: a Cargo feature puts the code in, and `[sdk]` puts the permission in. With
/// only the first set, the call returns on the device as if it had worked.
fn check_sdk_consistency(project_root: &Path, strictness: Strictness, diagnostics: &mut Vec<CheckDiagnostic>) -> GateCheck {
    let name = "sdk_consistency";
    let toml = match crate::scion_toml::ScionToml::load(project_root) {
        Ok(t) => t,
        Err(e) => return GateCheck::ran(name, true, "no setting was looked at (SCION021)").unless_unread(&[e], diagnostics),
    };
    let enabled = toml.list("sdk.enabled");
    let before = diagnostics.len();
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
    let compared = if strictness == Strictness::StrictReadOnly {
        Err("asking which sdk features an app compiles runs Cargo, and this workspace is read-only".to_string())
    } else {
        sdk_features::compare(project_root, &enabled, diagnostics)
    };
    let found = &diagnostics[before..];
    let ok = found.iter().all(|d| d.severity != Severity::Error);
    let notes = found.len();
    match compared {
        // What was found stands, whatever else could not be asked.
        Err(why) if ok => GateCheck::skipped(name, Skip::NotRun, format!("{why} (SCION021)")),
        Err(why) => GateCheck::ran(name, false, format!("{notes} note(s), and not all was compared: {why} (SCION021)")),
        Ok(compiled) if compiled.modules == 0 && enabled.is_empty() => {
            GateCheck::skipped(name, Skip::NothingToCheck, "no app compiles an sdk feature and scion.toml enables no [sdk] module (SCION021)")
        }
        Ok(compiled) => GateCheck::ran(
            name,
            ok,
            format!(
                "[sdk] against the {} sdk module(s) that {} app(s) compile (SCION021); {notes} note(s)",
                compiled.modules, compiled.apps
            ),
        ),
    }
}

/// SCION013 — reports generated documentation that no longer matches the code.
fn check_docs_sync(project_root: &Path, diagnostics: &mut Vec<CheckDiagnostic>) -> GateCheck {
    let before = diagnostics.len();
    // `stale_project_docs` finds nothing wrong with documents that Scion did not generate.
    let generated = |file: &&str| {
        fs::read_to_string(project_root.join(file)).is_ok_and(|text| text.contains("Generated by `scion docs --write`"))
    };
    let managed = project_root.join("crates/scion-core").is_dir() || [ARCHITECTURE_FILE, LLMS_FILE].iter().any(generated);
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
    if !managed && diagnostics.len() == before {
        let why = "the project has no generated ARCHITECTURE.md or llms.txt (SCION013)";
        return GateCheck::skipped("docs_sync", Skip::NothingToCheck, why);
    }
    GateCheck::ran("docs_sync", diagnostics.len() == before, "ARCHITECTURE.md and llms.txt match the code (SCION013)")
}

/// How far the static rules got.
#[derive(Default)]
struct Scan {
    rust_files: usize,
    /// Those of `rust_files` that only the rules for the framework itself were applied to.
    framework_files: usize,
    /// Directories that are left out.
    not_read: Vec<UnreadDirectory>,
    /// What could not be read, with the reason.
    unread: Vec<String>,
    /// Whether somebody is let in, and out again (SCION034).
    accounts: account::Accounts,
    /// Whether what the system starts the app for finds a handler (SCION035).
    launches: launch::Launches,
}

impl Scan {
    /// The value, or a note that it could not be read. What is gone by the time it is read was no source.
    fn read<T>(&mut self, path: &Path, result: std::io::Result<T>) -> Option<T> {
        result
            .map_err(|e| {
                if e.kind() != std::io::ErrorKind::NotFound {
                    self.unread.push(format!("{} ({e})", path.display()));
                }
            })
            .ok()
    }
}

/// Why the static rules leave out the entry `name` of `dir`, which is `rel` seen from `root`, if they do.
fn left_out(root: &Path, dir: &Path, name: &str, rel: &str) -> Option<&'static str> {
    match name {
        ".git" => return Some("git internals"),
        "node_modules" => return Some("installed npm packages"),
        // A `target` module of the app is source code like any other.
        "target"
            if dir == root || dir.join("Cargo.toml").is_file() || dir.join(name).join("CACHEDIR.TAG").is_file() =>
        {
            return Some("build output");
        }
        // The one `.gitignore` of the framework names: a clone of T3 Code beside the crates, for reference.
        // Anywhere else a directory of this name is code of the project.
        "t3code" if dir == root && is_framework_checkout(root) => return Some("a clone of another project"),
        "ios" if dir.file_name().is_some_and(|parent| parent == ".scion") => {
            return Some("the host project that `scion open ios` generates");
        }
        _ => {}
    }
    match rel {
        "crates/scion-cli/templates" => Some("templates of the scaffold, not code of this workspace"),
        "templates/android-runner" => Some("the Android host itself"),
        "benchmarks/compare/flutter_bench"
        | "benchmarks/compare/rn_bench"
        | "benchmarks/compare/ios_probe"
        | "benchmarks/compare/android_probe" => Some("apps of other frameworks, to compare with"),
        "website/dist" | "website/.astro" => Some("build output of the website"),
        _ => None,
    }
}

fn scan_directory(root: &Path, dir: &Path, scan: &mut Scan, diagnostics: &mut Vec<CheckDiagnostic>) {
    let Some(entries) = scan.read(dir, fs::read_dir(dir)) else { return };
    for entry in entries {
        let Some(entry) = scan.read(dir, entry) else { continue };
        let path = entry.path();
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();

        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();

        if path.is_dir() {
            if let Some(reason) = left_out(root, dir, &name, &rel) {
                scan.not_read.push(UnreadDirectory { path: rel, reason });
                continue;
            }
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
            scan_directory(root, &path, scan, diagnostics);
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
            if matches!(ext, "java" | "kt")
                && !is_framework_tree(&rel)
                && let Some(content) = scan.read(&path, fs::read_to_string(&path))
            {
                scan.launches.read_native(&content, &rel);
            }
            if FORBIDDEN_EXTENSIONS.contains(&ext) && !is_plugin_adapter(root, &path, ext) {
                diagnostics.push(CheckDiagnostic {
                    severity: Severity::Error,
                    code: "SCION005".to_string(),
                    file: rel,
                    message: format!(
                        "forbidden native source file (.{ext}); Project Scion drives OS views directly from Rust, and the \
                         native half of a plugin belongs in `native/ios/` or `native/android/` of the crate whose \
                         `scion-plugin.toml` names that phone: `native = [\"ios\", \"android\"]` under `[plugin]`"
                    ),
                });
                continue;
            }

            if ext == "rs" {
                let Some(content) = scan.read(&path, fs::read_to_string(&path)) else { continue };
                scan.rust_files += 1;
                if is_framework_tree(&rel) {
                    scan.framework_files += 1;
                } else {
                    scan.accounts.read(&content, &rel);
                    scan.launches.read(&content, &rel);
                }
                inspect_rust_file(root, &path, &rel, &content, diagnostics);
            }
        }
    }
}

/// Whether the native source at `path` is where a plugin keeps its native half: in `native/ios/` or
/// `native/android/` of a crate whose `scion-plugin.toml`, beside its `Cargo.toml`, names that phone under
/// `[plugin] native`, in a language of that phone.
///
/// A folder called `native` in an ordinary crate is not, and neither is a manifest that says nothing of a
/// native half: the one of an HTTP plugin, or the one `scion ai init` writes into an app, which has no
/// `[plugin]` at all. Otherwise any app could keep Swift by adding a file with that name.
fn is_plugin_adapter(root: &Path, path: &Path, ext: &str) -> bool {
    path.ancestors().skip(1).take_while(|dir| *dir != root).any(|dir| {
        let (phone, languages): (&str, &[&str]) = match dir.file_name().and_then(|name| name.to_str()) {
            Some("ios") => ("ios", &["swift", "m", "mm"]),
            Some("android") => ("android", &["kt", "java"]),
            _ => return false,
        };
        let holder = dir.parent().filter(|native| native.ends_with("native")).and_then(Path::parent);
        languages.contains(&ext) && holder.is_some_and(|plugin| crate::plugin::has_native_half(plugin, phone))
    })
}

/// What the `include!` and `#[path]` of a file lead to.
#[derive(Default)]
struct PulledIn {
    /// The files' text, including what they pull in themselves.
    sources: Vec<String>,
    /// Those that lead nowhere a static check can read.
    unreadable: Vec<String>,
    /// Whether one of them includes what a build script generates.
    generated: bool,
}

/// Follows the `include!` and `#[path]` of `path`, which can name files the scan does not reach.
fn pulled_in_sources(path: &Path, content: &str) -> PulledIn {
    let mut found = PulledIn::default();
    let mut seen = std::collections::BTreeSet::new();
    let mut pending = vec![(path.to_path_buf(), content.to_string())];
    while let Some((file, text)) = pending.pop() {
        let code = code_only(&text);
        let dir = file.parent().unwrap_or(Path::new(""));
        let mut targets = Vec::new();
        for at in includes(&code) {
            let argument = code[at..].trim_start();
            if argument.starts_with("concat!") && text[at..].contains("env!(\"OUT_DIR\")") {
                found.generated = true;
                continue;
            }
            targets.push((at, vec![dir.to_path_buf()]));
        }
        for at in path_attributes(&code) {
            // In an inline module the path starts at that module's directory.
            let modules: PathBuf = inline_modules(&code[..at]).into_iter().collect();
            let mut bases = vec![dir.join(&modules)];
            if modules.components().next().is_some() {
                bases.push(file.with_extension("").join(&modules));
            }
            targets.push((at, bases));
        }
        for (at, bases) in targets {
            let files: Vec<PathBuf> = literal_at(&code, &text, at)
                .into_iter()
                .flat_map(|name| bases.iter().map(move |base| base.join(name)))
                .filter_map(|target| target.canonicalize().ok())
                .collect();
            let mut readable = false;
            for target in files {
                if seen.contains(&target) {
                    readable = true;
                } else if let Ok(source) = fs::read_to_string(&target) {
                    readable = true;
                    seen.insert(target.clone());
                    found.sources.push(source.clone());
                    pending.push((target, source));
                }
            }
            if !readable {
                let line = text[..at].matches('\n').count();
                let line = text.lines().nth(line).unwrap_or_default().trim();
                found.unreadable.push(line.to_string());
            }
        }
    }
    found
}

/// Where each `word` of `code` ends.
fn words<'a>(code: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    let part = |b: Option<&u8>| b.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
    code.match_indices(word).filter_map(move |(at, _)| {
        let end = at + word.len();
        let before = at.checked_sub(1).and_then(|i| code.as_bytes().get(i));
        (!part(before) && !part(code.as_bytes().get(end))).then_some(end)
    })
}

/// Where the argument of each `include!` starts.
fn includes(code: &str) -> Vec<usize> {
    words(code, "include")
        .filter_map(|end| {
            let rest = code[end..].trim_start().strip_prefix('!')?.trim_start();
            let argument = rest.strip_prefix(['(', '[', '{'])?.trim_start();
            Some(code.len() - argument.len())
        })
        .collect()
}

/// Where the value of each `#[path = ..]` starts, also inside a `cfg_attr`.
fn path_attributes(code: &str) -> Vec<usize> {
    let mut found = Vec::new();
    for (at, _) in code.match_indices('#') {
        let rest = code[at + 1..].trim_start();
        let rest = rest.strip_prefix('!').unwrap_or(rest).trim_start();
        let Some(rest) = rest.strip_prefix('[') else {
            continue;
        };
        let start = code.len() - rest.len();
        // Whether each open bracket belongs to the attribute itself or to a `cfg_attr`.
        let mut open = vec![true];
        for (i, c) in rest.char_indices() {
            let before = rest[..i].trim_end();
            match c {
                '(' | '[' | '{' => open.push(
                    open.last() == Some(&true) && words(before, "cfg_attr").last() == Some(before.len()),
                ),
                ')' | ']' | '}' => {
                    open.pop();
                    if open.is_empty() {
                        break;
                    }
                }
                '=' if open.last() == Some(&true)
                    && words(before, "path").last() == Some(before.len()) =>
                {
                    let value = rest[i + 1..].trim_start();
                    found.push(start + rest.len() - value.len());
                }
                _ => {}
            }
        }
    }
    found
}

/// The inline modules that are still open at the end of `code`, outermost first.
fn inline_modules(code: &str) -> Vec<&str> {
    let mut open = Vec::new();
    for (at, c) in code.char_indices() {
        if c == '{' {
            let before = code[..at].trim_end();
            let name = before
                .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .map_or(before, |i| &before[i + 1..]);
            let head = before[..before.len() - name.len()].trim_end();
            let is_module = words(head, "mod").last() == Some(head.len());
            open.push(is_module.then_some(name));
        } else if c == '}' {
            open.pop();
        }
    }
    open.into_iter().flatten().collect()
}

/// The name of the package in `dir`.
fn package_in(dir: &Path) -> Option<String> {
    let manifest = fs::read_to_string(dir.join("Cargo.toml")).ok()?;
    let (_, package) = manifest.split_once("[package]")?;
    let name = package.lines().find_map(|line| line.trim().strip_prefix("name")?.trim_start().strip_prefix('='))?;
    Some(name.trim().trim_matches('"').to_owned())
}

/// The string literal at `at`, whose delimiters `code` keeps. `None` for anything else, and for one
/// with escapes.
fn literal_at<'a>(code: &str, text: &'a str, at: usize) -> Option<&'a str> {
    let open = at
        + code[at..]
            .strip_prefix('r')
            .map_or(0, |rest| 1 + rest.len() - rest.trim_start_matches('#').len());
    let start = open + 1;
    let len = code[open..].strip_prefix('"')?.find('"')?;
    let literal = text.get(start..start + len)?;
    (open > at || !literal.contains('\\')).then_some(literal)
}

fn inspect_rust_file(root: &Path, path: &Path, rel: &str, content: &str, diagnostics: &mut Vec<CheckDiagnostic>) {
    // Flag `unsafe` code in user app crates. Quarantined FFI lives under the platform crates.
    // `scion-ai` is not one of them: its bindings are deleted and the crate forbids `unsafe`.
    let is_ffi_crate = rel.starts_with("crates/scion-ios/")
        || rel.starts_with("crates/scion-android/")
        || rel.starts_with("crates/scion-plugin/src/ffi/")
        || rel == "crates/scion-wasm-abi/src/guest.rs";

    if !is_ffi_crate {
        let pulled_in = pulled_in_sources(path, content);
        let mut report = |severity, message: String| {
            diagnostics.push(CheckDiagnostic {
                severity,
                code: "SCION006".to_string(),
                file: rel.to_string(),
                message,
            });
        };
        if contains_unsafe(content) || pulled_in.sources.iter().any(|text| contains_unsafe(text)) {
            report(
                Severity::Error,
                "user application code must be 100% Safe Rust; quarantine unsafe FFI inside scion-ios/scion-android".to_string(),
            );
        }
        for line in pulled_in.unreadable {
            report(
                Severity::Error,
                format!("`{line}` cannot be followed, so its code cannot be checked for `unsafe`; name an existing file in a plain string literal"),
            );
        }
        if pulled_in.generated {
            report(
                Severity::Warning,
                "code generated into OUT_DIR is not checked for `unsafe`".to_string(),
            );
        }
    }

    // Flag secrets stored in plaintext `storage::kv()` instead of the encrypted `SecureStorage`.
    flag_insecure_secret_storage(content, rel, diagnostics);

    // Anti-slop & Clean Architecture / DDD lints (scoped to user app code; the framework's own
    // `crates/scion-*`, `examples/`, and `templates/` trees are exempt so `scion check` stays
    // green on this repo).
    if !is_framework_tree(rel) {
        flag_raw_hex_colors(content, rel, diagnostics); // SCION009
        flag_domain_floats(content, rel, diagnostics); // SCION010
        flag_query_and_lazylist(content, rel, diagnostics); // SCION011
        flag_domain_purity(content, rel, diagnostics); // SCION012
        flag_production_hygiene(content, rel, diagnostics); // SCION017-SCION020
        flag_responsive_hazards(content, rel, diagnostics); // SCION022-SCION023
        flag_undrawn_symbols(content, rel, diagnostics); // SCION025
    }

    // Validate explicit `assets/...` string literals resolve on disk.
    let mut missing = |message: String| {
        diagnostics.push(CheckDiagnostic {
            severity: Severity::Error,
            code: "SCION007".to_string(),
            file: rel.to_string(),
            message,
        });
    };
    let mut before = "";
    for token in content.split('"') {
        if token.starts_with("assets/") && !token.contains('{') && !token.contains(' ') {
            // What is compiled into the app need not be packaged, and a directory is not opened.
            let embedded = before.trim_end().ends_with("include_str!(")
                || before.trim_end().ends_with("include_bytes!(");
            if !root.join(token).exists() || !(embedded || root.join(token).is_dir()) {
                missing_asset(root, token).map(&mut missing);
            }
        }
        before = token;
    }
    if !is_framework_tree(rel) && content.contains(ASSET_SOURCE) {
        let code = code_only(content);
        for (at, _) in code.match_indices(ASSET_SOURCE) {
            let argument = code[at + ASSET_SOURCE.len()..].trim_start();
            let name = literal_at(&code, content, code.len() - argument.len());
            // `sf:` names a symbol of the system.
            if let Some(name) = name.filter(|name| !name.starts_with("sf:") && !name.starts_with("assets/")) {
                missing_asset(root, name).map(&mut missing);
            }
        }
    }
}

/// How app code names an asset.
const ASSET_SOURCE: &str = "ImageSource::Asset(";

/// Why the app at `root` would not find the asset `name`, if it would not.
fn missing_asset(root: &Path, name: &str) -> Option<String> {
    match app_assets::list(root) {
        Ok(assets) => app_assets::problem(root, &assets, name),
        Err(e) => Some(e),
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

/// `src` with comments and the insides of string and character literals blanked, byte for byte, so
/// that positions in one are positions in the other. String delimiters stay.
pub(crate) fn code_only(src: &str) -> String {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut code = String::with_capacity(len);
    let blank = |code: &mut String, to: usize| {
        for b in &bytes[code.len()..to] {
            code.push(if *b == b'\n' { '\n' } else { ' ' });
        }
    };

    while code.len() < len {
        let i = code.len();
        let rest = &bytes[i..];
        // Line comment `// ...`
        if rest.starts_with(b"//") {
            let end = rest.iter().position(|b| *b == b'\n').unwrap_or(rest.len());
            blank(&mut code, i + end);
            continue;
        }
        // Block comment `/* ... */`, which nests.
        if rest.starts_with(b"/*") {
            let mut depth = 1usize;
            let mut j = i + 2;
            while j < len && depth > 0 {
                if bytes[j..].starts_with(b"/*") {
                    depth += 1;
                    j += 2;
                } else if bytes[j..].starts_with(b"*/") {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            blank(&mut code, j);
            continue;
        }
        // Character literal `'"'` or `'\''`; anything else after a quote is a lifetime.
        if bytes[i] == b'\''
            && let Some(end) = char_literal_end(src, i)
        {
            blank(&mut code, end);
            continue;
        }
        // Raw string literal `r#"..."#`
        if bytes[i] == b'r' {
            let hashes = rest[1..].iter().take_while(|b| **b == b'#').count();
            let open = i + 1 + hashes;
            if bytes.get(open) == Some(&b'"') {
                let closing = format!("\"{}", "#".repeat(hashes));
                code.push_str(&src[i..=open]);
                let end = src[open + 1..].find(&closing).map(|at| open + 1 + at);
                blank(&mut code, end.unwrap_or(len));
                if end.is_some() {
                    code.push_str(&closing);
                }
                continue;
            }
        }
        // Standard string literal `"..."`
        if bytes[i] == b'"' {
            code.push('"');
            let mut j = i + 1;
            while j < len && bytes[j] != b'"' {
                j += if bytes[j] == b'\\' { 2 } else { 1 };
            }
            blank(&mut code, j.min(len));
            if j < len {
                code.push('"');
            }
            continue;
        }
        // The bytes of any other character can only be part of a name.
        code.push(if bytes[i].is_ascii() { bytes[i] as char } else { '_' });
    }
    code
}

/// Scans Rust source code for the `unsafe` keyword (blocks, functions, impls, traits and extern
/// blocks) while ignoring comments and string or character literals (preventing false positives on
/// docs or test fixtures). The attribute form, `#[unsafe(no_mangle)]`, does not count.
fn contains_unsafe(src: &str) -> bool {
    let code = code_only(src);
    words(&code, "unsafe").any(|end| !code[end..].trim_start().starts_with('('))
}

/// Where the character literal opened by the quote at `start` ends, or `None` for a lifetime.
fn char_literal_end(src: &str, start: usize) -> Option<usize> {
    let body = &src[start + 1..];
    let first = body.chars().next()?;
    let closing = if first == '\\' {
        let escaped = body.chars().nth(1)?;
        let after = 1 + escaped.len_utf8();
        after + body[after..].find('\'')?
    } else {
        first.len_utf8()
    };
    (first != '\'' && body.as_bytes().get(closing) == Some(&b'\''))
        .then_some(start + 1 + closing + 1)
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

/// SCION025 — a system symbol that only iOS can draw. Symbols are recognised where they are passed as literals:
/// `Icon::system("..")`, `.icon("..")`, `icon_button(cx, "..")` and any literal ending in `.fill`.
fn flag_undrawn_symbols(content: &str, rel: &str, diagnostics: &mut Vec<CheckDiagnostic>) {
    if is_test_path(rel) {
        return;
    }
    for (i, line) in production_source(content).lines().enumerate() {
        let code = code_of(line);
        let mut parts = code.split('"');
        let mut before = parts.next().unwrap_or_default();
        while let (Some(name), Some(after)) = (parts.next(), parts.next()) {
            let named = ["Icon::system(", ".icon(", "icon_button(cx, "].iter().any(|call| before.ends_with(call));
            let symbol_like = name.contains(|c: char| c.is_ascii_lowercase())
                && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.');
            if symbol_like && (named || name.ends_with(".fill")) && !scion_core::has_symbol(name) {
                diagnostics.push(CheckDiagnostic {
                    severity: Severity::Warning,
                    code: "SCION025".to_string(),
                    file: format!("{rel}:{}", i + 1),
                    message: format!(
                        "the system symbol `{name}` is drawn on iOS only and stays empty on Android and the web: use a name from `scion_core::SYMBOL_NAMES`, or an image"
                    ),
                });
            }
            before = after;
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
/// fields of `Theme`.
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
                        "raw hex color literal `0x{digits}` in a UI module; use a field of the `Theme` instead, such as `theme.accent`"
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
                    "raw hex color string `\"#{}\"` in a UI module; use a field of the `Theme` instead, such as `theme.accent`",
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

/// SCION011 — in UI modules, flags every `lazy_list`, which draws no rows on any host, and a
/// `Query<T>` view that fails to handle both `QueryState::Loading` and `QueryState::Error`.
fn flag_query_and_lazylist(content: &str, rel: &str, diagnostics: &mut Vec<CheckDiagnostic>) {
    if !is_ui_module(rel) {
        return;
    }

    if content.contains(".lazy_list(") || content.contains(".lazy_list_templated(") {
        diagnostics.push(CheckDiagnostic {
            severity: Severity::Error,
            code: "SCION011".to_string(),
            file: rel.to_string(),
            message:
                "`cx.lazy_list(...)` draws no rows on any host, with or without a `template_id`; use `virtual_list(...)` or `VirtualList::builder(...)`"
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
    fn scion025_flags_symbols_only_ios_can_draw() {
        let found = |line: &str| {
            let mut d = Vec::new();
            flag_undrawn_symbols(line, "apps/app/src/home.rs", &mut d);
            codes(&d).len()
        };
        assert_eq!(found("Icon::system(\"heart.fill\", 20.0, ink).mount(cx);"), 0);
        assert_eq!(found("Icon::system(\"visionpro\", 20.0, ink).mount(cx);"), 1);
        assert_eq!(found("(\"Home\", \"house.fill\"), (\"Lab\", \"visionpro.fill\")"), 1);
        assert_eq!(found("cx.text(\"visionpro\"); // Icon::system(\"visionpro\")"), 0);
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
    fn scion011_flags_every_lazy_list_and_incomplete_query() {
        for list in [
            "cx.lazy_list(n, |cx, i| row(cx, i))",
            "cx.lazy_list(n, row).template_id(1)",
            "cx.lazy_list_templated(n, 1, row)",
        ] {
            let mut d = Vec::new();
            flag_query_and_lazylist(list, "crates/ui-screens/src/feed.rs", &mut d);
            assert_eq!(codes(&d), ["SCION011"], "{list}");
            assert!(d[0].message.contains("VirtualList::builder"), "{}", d[0].message);
        }

        let mut d2 = Vec::new();
        flag_query_and_lazylist(
            "match q { QueryState::Loading => a, QueryState::Ready(v) => b }",
            "crates/ui-screens/src/feed.rs",
            &mut d2,
        );
        assert!(codes(&d2).contains(&"SCION011")); // missing Error arm

        // Virtual list + full 4-state handling is clean.
        let mut d3 = Vec::new();
        flag_query_and_lazylist(
            "VirtualList::builder(n, 56.0).build(cx, b); match q { QueryState::Loading=>a, QueryState::Error(_)=>b, QueryState::Ready(v)=>c, QueryState::Idle=>d }",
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

        let source = concat!(include_str!("check.rs"), include_str!("check/layers.rs"));
        let emitted = source.split("code: \"").chain(source.split("report(\"")).filter_map(|s| s.get(..8));
        for code in emitted.filter(|c| c.starts_with("SCION")) {
            assert!(codes.contains(&code), "{code} is emitted but not in LINTS");
        }
    }

    #[test]
    fn unsafe_code_is_found_in_every_form_and_behind_every_literal() {
        for source in [
            "fn f() { unsafe { g() } }",
            "unsafe fn f() {}",
            "unsafe impl Send for Handle {}",
            "unsafe trait Raw {}",
            "unsafe extern \"C\" { fn f(); }",
            "extern \"C\" { unsafe fn f(); }",
            "const QUOTE: char = '\"'; fn f() { unsafe { g() } }",
            "const QUOTE: u8 = b'\"'; fn f() { unsafe { g() } }",
            "const QUOTES: [char; 2] = ['\\'', '\"']; fn f() { unsafe { g() } }",
            "const OTHER: [char; 3] = ['\\\\', '\\u{22}', '\u{e9}']; fn f() { unsafe { g() } }",
            "fn f<'a>(x: &'a str) { unsafe { g(x) } }",
            "/* outer /* inner */ still outer */ fn f() { unsafe { g() } }",
        ] {
            assert!(contains_unsafe(source), "{source}");
        }
        for source in [
            "// unsafe { }",
            "/* outer /* inner */ unsafe { } */",
            "const S: &str = \"unsafe { }\";",
            "const S: &str = r#\"a \" unsafe { }\"#;",
            "const S: (char, &str) = ('\"', \"unsafe { }\");",
            "fn f<'a>(x: &'a str) -> &'a str { \"unsafe { }\" }",
            "#![forbid(unsafe_code)]",
            "#[unsafe(no_mangle)] pub extern \"C\" fn f() {}",
        ] {
            assert!(!contains_unsafe(source), "{source}");
        }
    }

    #[test]
    fn modules_named_like_build_output_are_scanned() {
        let dir = std::env::temp_dir().join(format!("scion_check_modules_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let write = |path: &str| {
            let path = dir.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "pub fn f() { unsafe {} }\n").unwrap();
        };
        write("src/templates/mod.rs");
        write("src/target/mod.rs");
        write("target/debug/build/out.rs");
        write("member/target/debug/build/out.rs");
        fs::write(dir.join("member/Cargo.toml"), "").unwrap();
        write("tools/target/debug/build/out.rs");
        fs::write(dir.join("tools/target/CACHEDIR.TAG"), "").unwrap();

        let mut diagnostics = Vec::new();
        scan_directory(&dir, &dir, &mut Scan::default(), &mut diagnostics);
        let mut found: Vec<&str> = diagnostics
            .iter()
            .filter(|d| d.code == "SCION006")
            .map(|d| d.file.as_str())
            .collect();
        found.sort_unstable();
        assert_eq!(found, ["src/target/mod.rs", "src/templates/mod.rs"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsafe_code_in_a_pulled_in_file_is_found() {
        let dir = std::env::temp_dir().join(format!("scion_check_include_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let app = dir.join("app");
        fs::create_dir_all(app.join("src")).unwrap();
        fs::write(app.join("src/part.inc"), "pub fn f() { unsafe {} }\n").unwrap();
        fs::write(app.join("src/outer.inc"), "include!(\"part.inc\");\n").unwrap();
        fs::write(app.join("src/safe.inc"), "pub fn f() {}\n").unwrap();
        fs::write(dir.join("outside.rs"), "pub fn f() { unsafe {} }\n").unwrap();
        fs::write(app.join("src/a.rs"), "include!(\"outer.inc\");\n").unwrap();
        fs::write(
            app.join("src/b.rs"),
            "#[path = \"../../outside.rs\"]\nmod outside;\n",
        )
        .unwrap();
        fs::write(app.join("src/c.rs"), "include!(\"safe.inc\");\n").unwrap();
        fs::create_dir_all(app.join("src/nest/inner")).unwrap();
        fs::write(
            app.join("src/nest/inner/raw.rs"),
            "pub fn f() { unsafe {} }\n",
        )
        .unwrap();
        for (name, source) in [
            (
                "d.rs",
                "#[cfg_attr(all(), path = \"../../outside.rs\")]\nmod outside;\n",
            ),
            ("e.rs", "# [ path = r\"../../outside.rs\" ]\nmod outside;\n"),
            ("f.rs", "include! {\n  r#\"part.inc\"#\n}\n"),
            (
                "nest.rs",
                "mod inner { #[path = \"raw.rs\"] mod raw; }\n",
            ),
            ("g.rs", "include!(concat!(\"part\", \".inc\"));\n"),
            ("h.rs", "#[path = \"missing.rs\"]\nmod missing;\n"),
            // None of these pulls anything in.
            (
                "i.rs",
                "// include!(\"part.inc\")\nconst S: &str = \"include!(\\\"part.inc\\\")\";\n#[doc(path = \"part.inc\")]\nfn f() { let path = \"part.inc\"; }\n",
            ),
        ] {
            fs::write(app.join("src").join(name), source).unwrap();
        }
        fs::write(
            app.join("src/j.rs"),
            "include!(concat!(env!(\"OUT_DIR\"), \"/gen.rs\"));\n",
        )
        .unwrap();

        let mut diagnostics = Vec::new();
        scan_directory(&app, &app, &mut Scan::default(), &mut diagnostics);
        let mut found: Vec<&str> = diagnostics
            .iter()
            .filter(|d| d.code == "SCION006")
            .map(|d| d.file.as_str())
            .collect();
        found.sort_unstable();
        assert_eq!(
            found,
            [
                "src/a.rs",
                "src/b.rs",
                "src/d.rs",
                "src/e.rs",
                "src/f.rs",
                "src/g.rs",
                "src/h.rs",
                "src/j.rs",
                "src/nest.rs",
                "src/nest/inner/raw.rs"
            ]
        );
        let unread: Vec<&str> = diagnostics
            .iter()
            .filter(|d| d.message.contains("cannot be followed"))
            .map(|d| d.file.as_str())
            .collect();
        assert_eq!(unread.len(), 2, "{unread:?}");
        assert!(
            diagnostics
                .iter()
                .all(|d| (d.severity == Severity::Warning) == (d.file == "src/j.rs"))
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// `tests/p0_release_provenance.rs` has the binaries that Cargo did build.
    #[test]
    fn a_stale_release_binary_degrades_the_strict_gate() {
        let dir = std::env::temp_dir().join(format!("scion_check_stale_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let release = dir.join("target/aarch64-apple-ios/release");
        fs::create_dir_all(&release).unwrap();
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[workspace]\n").unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        // Newer than every source, which says nothing about where it came from.
        fs::write(release.join("app"), [0xCF, 0xFA, 0xED, 0xFE]).unwrap();
        let report = run_check_strict(&dir, false);
        let check = report.receipt.checks.iter().find(|c| c.name == "release_binary_audit").unwrap();
        assert_eq!((check.outcome, report.receipt.release_binaries.len()), (CheckOutcome::Skipped, 1));
        assert!(check.detail.contains("is not evidence") && report.status != GateStatus::Pass, "{}", check.detail);
        let _ = fs::remove_dir_all(&dir);
    }
}
