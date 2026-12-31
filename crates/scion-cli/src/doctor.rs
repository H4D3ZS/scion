//! `scion doctor` — Toolchain readiness diagnostics with exact remediation commands, and App Store
//! and Google Play submission audits.

use std::path::Path;
use std::process::Command;

use serde::Serialize;

use crate::android_sdk;
use crate::build_cache::{BuildKind, ScionCargoRunner};
use crate::paths::{
    find_android_sdk, find_javac, find_tool_in_path, jdk_starts, jdk_tools,
};
use crate::ship::{ShipOptions, ShipPlatform, store_checks};
use crate::toolchain::{ToolchainFacts, is_fork, toolchain_checks};

/// The version that this repository is audited with, built with its own lockfile (`scripts/setup/versions.env`).
pub(crate) const CARGO_AUDIT_FIX: &str = "cargo install --locked cargo-audit@0.22.2";

/// Homebrew installs whatever is newest, so this names where the releases are.
pub(crate) const TART_FIX: &str = "install a release from https://github.com/cirruslabs/tart/releases";

/// Homebrew's own `openjdk` is not visible to `java_home`; the Temurin package is.
pub(crate) const JDK_FIX: &str =
    "brew install --cask temurin@21 && export JAVA_HOME=$(/usr/libexec/java_home -v 21)";

/// Individual toolchain probe result reported by `scion doctor`.
#[derive(Clone, Debug, Serialize)]
pub struct DoctorCheck {
    /// Component identifier (e.g., `rustup:aarch64-apple-ios-sim`, `android:aapt2`).
    pub name: String,
    /// Whether this check passed.
    pub ok: bool,
    /// Whether this check is optional for local dev (e.g. `bundletool`, `tart`).
    pub optional: bool,
    /// Resolved path or diagnostic detail.
    pub detail: String,
    /// Exact copy-paste remediation command if `!ok`.
    pub fix: Option<String>,
}

/// Complete machine-readable `scion doctor` report.
#[derive(Clone, Debug, Serialize)]
pub struct DoctorReport {
    /// `true` if all required (non-optional) checks succeeded.
    pub all_ok: bool,
    /// Centralized Cargo artifact cache path.
    pub shared_target_dir: String,
    /// Individual probe checks.
    pub checks: Vec<DoctorCheck>,
}

/// The fix for `build:eviction`, which `scion diagnose` repeats.
pub(crate) const EVICTION_FIX: &str =
    "rebuild the affected targets; `scion clean` records deliberate removals";

/// Runs the host, iOS, Android and release toolchain probes, then audits the project in the current
/// directory against App Store and Google Play rules.
pub fn run_doctor() -> DoctorReport {
    run_doctor_in(Path::new("."))
}

/// Like [`run_doctor`], auditing the project in `project_root`.
pub fn run_doctor_in(project_root: &Path) -> DoctorReport {
    let mut checks = run_toolchain_checks();
    checks.extend(run_build_health_checks(project_root));
    checks.extend(run_store_checks(project_root));
    checks.extend(crate::commerce::doctor(project_root));
    let all_ok = checks.iter().all(|c| c.ok || c.optional);
    DoctorReport {
        all_ok,
        shared_target_dir: ScionCargoRunner::detect(BuildKind::Host, project_root)
            .target_dir()
            .display()
            .to_string(),
        checks,
    }
}

/// Diagnoses the build/artifact environment: destructive Cargo GC, artifact eviction, disk
/// pressure, orphaned legacy caches, Cargo-fork compatibility and optional compiler acceleration.
///
/// Each failing check names the root cause and the affected artifacts, and carries a copy-paste
/// `fix`. None of these checks mutate configuration.
pub fn run_build_health_checks(project_root: &Path) -> Vec<DoctorCheck> {
    let mut checks = Vec::new();
    let facts = ToolchainFacts::detect(project_root);

    // --- Destructive Cargo build GC -------------------------------------------------------
    let fork = facts.cargo.as_deref().is_some_and(is_fork);
    let guarded = crate::storage::build_gc_disabled(project_root);
    checks.push(gc_check(fork, guarded));
    let gc_off = !fork || guarded;

    // --- Artifact history: distinguish eviction from "never built" -------------------------
    //
    // An empty `target/<triple>` is ambiguous on its own. Classified against the recorded
    // history, only a triple that was *observed with artifacts* and is now empty counts as a
    // problem; a target this host deliberately never builds (an iOS simulator, say) is reported
    // as never-built and does not fail the gate or demand a pointless build to clear it.
    let states = classify_target_dirs(project_root, !gc_off);
    let mut evicted = Vec::new();
    let mut unknown = Vec::new();
    let mut never = Vec::new();
    let mut cleaned = Vec::new();
    for (triple, state) in &states {
        match state {
            crate::storage::ArtifactState::EvictedByGc => evicted.push(triple.clone()),
            crate::storage::ArtifactState::MissingUnknown => unknown.push(triple.clone()),
            crate::storage::ArtifactState::NeverBuilt => never.push(triple.clone()),
            crate::storage::ArtifactState::IntentionallyCleaned => cleaned.push(triple.clone()),
            _ => {}
        }
    }
    // Record what is present now, so a future disappearance is attributable.
    crate::storage::record_observations(
        project_root,
        &states
            .iter()
            .filter(|(_, s)| matches!(s, crate::storage::ArtifactState::Present))
            .map(|(t, _)| (t.clone(), crate::cache::disk_usage(&project_root.join("target").join(t))))
            .collect::<Vec<_>>(),
    );
    let mut detail = Vec::new();
    if !evicted.is_empty() {
        detail.push(format!("evicted by the Cargo GC: {}", evicted.join(", ")));
    }
    if !unknown.is_empty() {
        detail.push(format!("previously built, now missing, cause unknown: {}", unknown.join(", ")));
    }
    if !cleaned.is_empty() {
        detail.push(format!("intentionally cleaned: {}", cleaned.join(", ")));
    }
    if !never.is_empty() {
        detail.push(format!("never built on this host: {}", never.join(", ")));
    }
    if detail.is_empty() {
        detail.push("all target artifacts present".to_string());
    }
    let anomalous = !evicted.is_empty() || !unknown.is_empty();
    checks.push(DoctorCheck {
        name: "build:eviction".to_string(),
        ok: !anomalous,
        optional: false,
        detail: detail.join("; "),
        fix: anomalous.then(|| EVICTION_FIX.to_string()),
    });

    // --- Disk pressure ----------------------------------------------------------------------
    let report_budget = crate::storage::load_budget();
    let free = free_gb(project_root);
    let disk_ok = free >= report_budget.min_free_gb;
    checks.push(DoctorCheck {
        name: "build:disk".to_string(),
        ok: disk_ok,
        optional: false,
        detail: format!("{free:.1} GiB free, reserve {:.1} GiB", report_budget.min_free_gb),
        fix: (!disk_ok).then(|| "scion storage clean --dry-run".to_string()),
    });

    // --- Orphaned legacy caches ---------------------------------------------------------------
    let legacy = legacy_cache_dirs();
    checks.push(DoctorCheck {
        name: "build:legacy-cache".to_string(),
        ok: legacy.is_empty(),
        optional: false,
        detail: if legacy.is_empty() {
            "no pre-versioning cache layouts left behind".to_string()
        } else {
            format!("legacy layout no longer written to: {}", legacy.join(", "))
        },
        fix: (!legacy.is_empty()).then(|| "scion storage inspect".to_string()),
    });

    // --- Cargo, rustc and compiler acceleration --------------------------------------------------
    checks.extend(toolchain_checks(&facts));

    checks
}

/// The destructive build GC exists only in the fork, so only the fork needs the guard. A guard left
/// over from a fork host is inert on upstream Cargo, which warns about the unknown key.
fn gc_check(fork: bool, guarded: bool) -> DoctorCheck {
    let ok = !fork || guarded;
    DoctorCheck {
        name: "build:gc".to_string(),
        ok,
        optional: false,
        detail: match (fork, guarded) {
            (true, true) => "[build.gc] enabled = false — host builds cannot evict cross-target artifacts",
            (true, false) => {
                "the Cargo build GC is active: an ordinary host build sweeps 'stale' units across \
                 every target triple, deleting iOS, Android, wasm and CLI artifacts it never built"
            }
            (false, true) => {
                "upstream Cargo has no build GC; the [build.gc] guard is inert here and protects \
                 machines that use the fork"
            }
            (false, false) => "upstream Cargo has no build GC",
        }
        .to_string(),
        fix: (!ok).then(|| {
            "mkdir -p .cargo && printf '\\n[build.gc]\\nenabled = false\\n' >> .cargo/config.toml"
                .to_string()
        }),
    }
}

/// Classifies every target triple directory under `project_root/target` against its history.
fn classify_target_dirs(
    project_root: &Path,
    gc_active: bool,
) -> Vec<(String, crate::storage::ArtifactState)> {
    let target = project_root.join("target");
    let history = crate::storage::load_history();
    let mut out = Vec::new();
    for child in crate::cache::children(&target) {
        if !child.is_dir() {
            continue;
        }
        let name = crate::cache::file_name(&child).to_string();
        // Only real target triples (`aarch64-apple-ios`, `wasm32-unknown-unknown`, …). Profile
        // directories (`debug`, `release`, `ios-deploy`) and generated output are never triples,
        // and an unused profile directory being empty is normal rather than evidence of a sweep.
        let is_triple = name.matches('-').count() >= 2 && !name.ends_with("-deploy");
        if !is_triple || name == "flycheck0" {
            continue;
        }
        // A swept triple keeps Cargo's bookkeeping (`CACHEDIR.TAG`, `.rustc_info.json`, locks) but
        // loses every profile's artifacts, so emptiness is measured per profile, not on the triple.
        let has_artifacts = crate::cache::children(&child)
            .iter()
            .any(|profile| profile.is_dir() && crate::cache::disk_usage(profile) > 0);
        let state = crate::storage::classify_target(
            project_root,
            &name,
            has_artifacts,
            crate::cache::build_is_active(&child),
            gc_active,
            &history,
        );
        out.push((name, state));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Pre-versioning Scion cache layouts that the current CLI no longer writes to.
fn legacy_cache_dirs() -> Vec<String> {
    let cache = crate::paths::scion_home().join("cache");
    let mut out = Vec::new();
    // `~/.scion/cache/target` is versioned (`v<cli version>`) now; a bare `debug/` is the old shape.
    let target = cache.join("target");
    if target.join("debug").is_dir()
        && !crate::cache::children(&target)
            .iter()
            .any(|p| crate::cache::file_name(p).starts_with('v') && p.is_dir())
    {
        out.push("~/.scion/cache/target/debug".to_string());
    }
    // The wasm fixture is built under per-workspace hashed roots; a bare triple dir is the old shape.
    let fixture = cache.join("wasm-fixture");
    if fixture.join("wasm32-unknown-unknown").is_dir() {
        out.push("~/.scion/cache/wasm-fixture/wasm32-unknown-unknown".to_string());
    }
    out
}

/// Free space in GiB on the volume holding `path`.
fn free_gb(path: &Path) -> f64 {
    let Ok(out) = Command::new("df").arg("-k").arg(path).output() else {
        return f64::INFINITY;
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .nth(1)
        .and_then(|l| l.split_whitespace().nth(3))
        .and_then(|kb| kb.parse::<f64>().ok())
        .map_or(f64::INFINITY, |kb| kb / (1024.0 * 1024.0))
}

/// Audits the project in `project_root` as `scion ship` would submit it to each store.
fn run_store_checks(project_root: &Path) -> Vec<DoctorCheck> {
    if !project_root.join("Cargo.toml").is_file() {
        return Vec::new();
    }
    let package = package_name(project_root).unwrap_or_else(|| "hello-lippie".to_string());
    [ShipPlatform::Ios, ShipPlatform::Android]
        .into_iter()
        .flat_map(|platform| {
            let opts = ShipOptions::for_app(platform, package.as_str(), project_root.to_path_buf());
            opts.and_then(|opts| store_checks(&opts)).unwrap_or_else(|e| {
                vec![DoctorCheck {
                    name: "store:plugins".to_string(),
                    ok: false,
                    optional: false,
                    detail: e,
                    fix: None,
                }]
            })
        })
        .collect()
}

/// The `[package]` name in `project_root`'s `Cargo.toml`. A workspace root has none.
pub(crate) fn package_name(project_root: &Path) -> Option<String> {
    let manifest = std::fs::read_to_string(project_root.join("Cargo.toml")).ok()?;
    let mut lines = manifest
        .lines()
        .skip_while(|line| line.trim() != "[package]")
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with('['));
    lines.find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "name").then(|| value.trim().trim_matches('"').to_string())
    })
}

/// The Rust targets a project needs, given what `rustup` lists or why it does not. Without an answer nothing is known
/// about them, and `rustup target add` would not help.
fn target_checks(installed: Result<String, String>) -> Vec<DoctorCheck> {
    let check = |name: &str, ok, detail: String, fix: Option<String>| DoctorCheck {
        name: format!("rustup:{name}"),
        ok,
        optional: false,
        detail,
        fix,
    };
    let installed = match installed {
        Ok(installed) => installed,
        Err(why) => {
            let fix = "install it from https://rustup.rs, or in a Scion checkout: scripts/setup/bootstrap.sh --only rust";
            return vec![check("toolchain", false, format!("{why}; the targets are not known"), Some(fix.to_string()))];
        }
    };
    // `scion dev` sends an edit as a wasm guest, whatever the phone is.
    let mut wanted = vec!["wasm32-unknown-unknown", "aarch64-linux-android"];
    if cfg!(target_os = "macos") {
        wanted.extend(["aarch64-apple-ios", "aarch64-apple-ios-sim"]);
    }
    wanted
        .into_iter()
        .map(|target| match installed.lines().any(|line| line.trim() == target) {
            true => check(target, true, "installed".to_string(), None),
            false => check(target, false, "missing rustup target".to_string(), Some(format!("rustup target add {target}"))),
        })
        .collect()
}

/// Runs all host, iOS, Android, and release-shipping toolchain probes.
pub fn run_toolchain_checks() -> Vec<DoctorCheck> {
    let mut checks = Vec::new();

    // 1. Rust targets
    checks.extend(target_checks(match Command::new("rustup").args(["target", "list", "--installed"]).output() {
        Ok(listed) if listed.status.success() => Ok(String::from_utf8_lossy(&listed.stdout).into_owned()),
        Ok(listed) => Err(format!(
            "rustup does not say what is installed: {}",
            String::from_utf8_lossy(&listed.stderr).lines().next().unwrap_or("no reason given")
        )),
        Err(why) => Err(format!("rustup cannot be run: {why}")),
    }));

    if cfg!(target_os = "macos") {
        let missing = crate::mac_host::check_target().is_err();
        checks.push(DoctorCheck {
            name: format!("rustup:{}", crate::mac_host::TARGET),
            ok: !missing,
            // An iOS app is built, tested and shipped without it.
            optional: true,
            detail: if missing {
                "missing (30 MB): shows an iOS app in a window on this Mac, without a Simulator".to_string()
            } else {
                "installed: `scion dev --platform ios --device mac` shows an iOS app in a window on this Mac".to_string()
            },
            fix: missing.then(|| format!("rustup target add {}", crate::mac_host::TARGET)),
        });
    }

    // 2. Xcode / xcrun simctl (macOS)
    if cfg!(target_os = "macos") {
        let simctl_ok = Command::new("xcrun")
            .args(["simctl", "help"])
            .output()
            .is_ok_and(|o| o.status.success());
        checks.push(DoctorCheck {
            name: "ios:xcrun-simctl".to_string(),
            ok: simctl_ok,
            optional: false,
            detail: if simctl_ok {
                "available".to_string()
            } else {
                "xcrun simctl unavailable".to_string()
            },
            fix: if simctl_ok {
                None
            } else {
                Some("xcode-select --install".to_string())
            },
        });
    }

    // 3. Java / JAVA_HOME
    let javac = find_javac();
    let java_home_env = std::env::var("JAVA_HOME").ok();
    let java_starts = javac.as_deref().is_some_and(jdk_starts);
    let crashing: Vec<String> = jdk_tools("javac")
        .iter()
        .filter(|tool| !jdk_starts(tool))
        .map(|tool| tool.display().to_string())
        .collect();
    checks.push(DoctorCheck {
        name: "java:javac".to_string(),
        ok: java_starts,
        optional: false,
        detail: match &javac {
            None => "javac not found".to_string(),
            Some(path) => {
                let java_home = java_home_env.as_deref().unwrap_or("<unset>");
                let mut detail = format!("{} (JAVA_HOME={java_home})", path.display());
                if !crashing.is_empty() {
                    detail.push_str(&format!("; does not start: {}", crashing.join(", ")));
                }
                detail
            }
        },
        fix: (!java_starts).then(|| JDK_FIX.to_string()),
    });

    // 4. Android SDK / build-tools / NDK / adb / emulator
    let sdk = find_android_sdk();
    checks.push(DoctorCheck {
        name: "android:sdk".to_string(),
        ok: sdk.is_some(),
        optional: false,
        detail: sdk
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "ANDROID_HOME not found".to_string()),
        fix: if sdk.is_some() {
            None
        } else {
            Some("export ANDROID_HOME=\"$HOME/Library/Android/sdk\"".to_string())
        },
    });

    if let Some(sdk_dir) = sdk {
        // The one version that Scion builds with, and every file of it as Google released it.
        for tool in ["aapt2", "d8", "zipalign", "apksigner"] {
            checks.push(held(tool, android_sdk::tool(&sdk_dir, tool), &android_sdk::build_tools()));
        }
        checks.push(held("platform", android_sdk::platform_jar(&sdk_dir), &android_sdk::platform()));

        let adb = sdk_dir.join("platform-tools").join("adb");
        checks.push(DoctorCheck {
            name: "android:adb".to_string(),
            ok: adb.is_file(),
            optional: false,
            detail: if adb.is_file() {
                adb.display().to_string()
            } else {
                "adb not found".to_string()
            },
            fix: if adb.is_file() {
                None
            } else {
                Some("sdkmanager \"platform-tools\"".to_string())
            },
        });

        let emulator = sdk_dir.join("emulator").join("emulator");
        checks.push(DoctorCheck {
            name: "android:emulator".to_string(),
            ok: emulator.is_file(),
            optional: false,
            detail: if emulator.is_file() {
                emulator.display().to_string()
            } else {
                "Android emulator binary not found".to_string()
            },
            fix: if emulator.is_file() {
                None
            } else {
                Some("sdkmanager \"emulator\"".to_string())
            },
        });

        checks.push(ndk(&sdk_dir));
    }

    // 5. Optional release / cloud shipping tools (`scion ship`)
    let cargo_audit = find_tool_in_path("cargo-audit");
    checks.push(DoctorCheck {
        name: "release:cargo-audit".to_string(),
        ok: cargo_audit.is_some(),
        optional: true,
        detail: cargo_audit
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "cargo-audit not installed (optional unless --strict)".to_string()),
        fix: if cargo_audit.is_some() {
            None
        } else {
            Some(CARGO_AUDIT_FIX.to_string())
        },
    });

    let bundletool = crate::bundletool::find();
    checks.push(DoctorCheck {
        name: "release:bundletool".to_string(),
        ok: bundletool.is_ok(),
        optional: true,
        fix: bundletool.is_err().then(|| crate::bundletool::INSTALL.to_string()),
        detail: match bundletool {
            Ok(tool) if tool.is_pinned => {
                format!("{} ({}, SHA-256 verified)", tool.path.display(), crate::bundletool::VERSION)
            }
            Ok(tool) => format!(
                "{} (named by {}, not the pinned {})",
                tool.path.display(),
                crate::bundletool::PATH_VAR,
                crate::bundletool::VERSION
            ),
            Err(e) => format!("needed for --format aab: {e}"),
        },
    });

    let tart = find_tool_in_path("tart");
    checks.push(DoctorCheck {
        name: "release:tart".to_string(),
        ok: tart.is_some(),
        optional: true,
        detail: tart
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "tart not installed (optional: needed for --cloud macOS VM)".to_string()),
        fix: if tart.is_some() {
            None
        } else {
            Some(TART_FIX.to_string())
        },
    });

    checks
}

/// A part of the Android SDK that a build takes, asked for as the build does it.
fn held(name: &str, found: Result<std::path::PathBuf, String>, package: &str) -> DoctorCheck {
    DoctorCheck {
        name: format!("android:{name}"),
        ok: found.is_ok(),
        optional: false,
        fix: found.is_err().then(|| android_sdk::install(package)),
        detail: found.map_or_else(|why| why, |path| path.display().to_string()),
    }
}

fn ndk(sdk: &std::path::Path) -> DoctorCheck {
    held("ndk", android_sdk::ndk_linker(sdk, "arm64-v8a"), android_sdk::NDK)
}

#[cfg(test)]
mod build_health_tests {
    use super::*;
    use std::fs;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("scion_doctor_{}_{name}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        dir
    }

    /// It took any version, and the build then refused it.
    #[test]
    fn the_doctor_asks_for_the_ndk_that_a_build_takes() {
        let sdk = temp("ndk");
        fs::create_dir_all(sdk.join("ndk/99.0.1/toolchains")).unwrap();
        let check = ndk(&sdk);
        fs::remove_dir_all(&sdk).ok();
        assert!(!check.ok && check.fix.as_deref() == Some("sdkmanager \"ndk;30.0.16248370\""), "{check:?}");
    }

    #[test]
    fn a_machine_without_rustup_is_not_told_to_add_targets() {
        let checks = target_checks(Err("rustup cannot be run: No such file or directory".to_string()));
        assert_eq!(checks.len(), 1);
        assert!(!checks[0].ok && !checks[0].optional && checks[0].detail.contains("not known"), "{:?}", checks[0]);
        assert!(checks[0].fix.as_deref().is_some_and(|fix| fix.contains("rustup.rs") && !fix.contains("target add")));
    }

    #[test]
    fn the_wasm_target_that_scion_dev_builds_for_is_asked_for() {
        let checks = target_checks(Ok("aarch64-linux-android\naarch64-apple-ios\naarch64-apple-ios-sim\n".to_string()));
        let missing: Vec<_> = checks.iter().filter(|check| !check.ok).collect();
        assert_eq!(missing.len(), 1, "{missing:?}");
        assert_eq!(missing[0].name, "rustup:wasm32-unknown-unknown");
        assert_eq!(missing[0].fix.as_deref(), Some("rustup target add wasm32-unknown-unknown"));
    }

    #[test]
    fn only_the_fork_needs_the_gc_guard() {
        // A fresh upstream project has no guard, needs none, and must not be told to add one:
        // upstream Cargo would then warn about it on every command.
        assert!(gc_check(false, false).ok && gc_check(false, false).fix.is_none());
        assert!(gc_check(false, true).ok);
        assert!(gc_check(true, true).ok);
        // The same project moved to a fork host is unprotected.
        let moved = gc_check(true, false);
        assert!(!moved.ok && !moved.optional && moved.fix.is_some());
    }

    #[test]
    fn empty_triple_without_history_is_never_built_not_evicted() {
        let root = temp("sweep");
        let target = root.join("target");
        // An empty triple with Cargo bookkeeping only.
        let swept = target.join("aarch64-apple-ios-sim");
        fs::create_dir_all(swept.join("release")).expect("mkdir swept");
        fs::write(swept.join("CACHEDIR.TAG"), "Signature: created by cargo").expect("tag");
        // A healthy triple still has an artifact under a profile.
        let healthy = target.join("aarch64-linux-android");
        fs::create_dir_all(healthy.join("release")).expect("mkdir healthy");
        fs::write(healthy.join("release").join("libapp.so"), vec![0u8; 64]).expect("artifact");

        let states = classify_target_dirs(&root, true);
        let by = |t: &str| {
            states.iter().find(|(n, _)| n == t).map(|(_, s)| *s).expect("classified")
        };
        // With no recorded history, absence is NOT evidence of eviction: this is what stops the
        // gate demanding an iOS simulator build that this host deliberately never performs.
        assert_eq!(by("aarch64-apple-ios-sim"), crate::storage::ArtifactState::NeverBuilt);
        assert_eq!(by("aarch64-linux-android"), crate::storage::ArtifactState::Present);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn profile_dirs_are_never_classified_as_triples() {
        let root = temp("profiles");
        let target = root.join("target");
        for name in ["debug", "release", "ios-deploy"] {
            fs::create_dir_all(target.join(name)).expect("mkdir profile");
        }
        assert!(classify_target_dirs(&root, true).is_empty());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn history_separates_eviction_from_deliberate_cleaning() {
        use crate::storage::{ArtifactHistory, ArtifactState, TargetRecord, classify_target};
        let root = temp("history");
        fs::create_dir_all(&root).expect("mkdir");
        let mut history = ArtifactHistory::default();
        let seen = |outcome: &str| TargetRecord {
            last_seen_bytes: 4096,
            last_seen_secs: 1,
            outcome: outcome.to_string(),
        };
        history
            .targets
            .insert(crate::storage::history_key(&root, "aarch64-apple-ios"), seen("built"));
        history
            .targets
            .insert(crate::storage::history_key(&root, "wasm32-unknown-unknown"), seen("cleaned"));

        // Previously built, now empty, GC active -> a confirmed eviction.
        assert_eq!(
            classify_target(&root, "aarch64-apple-ios", false, false, true, &history),
            ArtifactState::EvictedByGc
        );
        // Same, but the GC is disabled -> missing for an unknown reason, not blamed on the GC.
        assert_eq!(
            classify_target(&root, "aarch64-apple-ios", false, false, false, &history),
            ArtifactState::MissingUnknown
        );
        // Removed on purpose by `scion clean` -> not an anomaly.
        assert_eq!(
            classify_target(&root, "wasm32-unknown-unknown", false, false, true, &history),
            ArtifactState::IntentionallyCleaned
        );
        // An active build outranks every other classification.
        assert_eq!(
            classify_target(&root, "aarch64-apple-ios", false, true, true, &history),
            ArtifactState::Active
        );
        fs::remove_dir_all(&root).ok();
    }
}
