//! `scion doctor` — Toolchain readiness diagnostics with exact remediation commands, and App Store
//! and Google Play submission audits.

use std::path::Path;
use std::process::Command;

use serde::Serialize;

use crate::build_cache::{BuildKind, ScionCargoRunner};
use crate::paths::{
    find_android_sdk, find_bundletool, find_javac, find_tool_in_path, latest_subdir,
};
use crate::ship::{ShipOptions, ShipPlatform, store_checks};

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
    let runner = ScionCargoRunner::detect(BuildKind::Host, project_root);

    // --- Destructive Cargo build GC -------------------------------------------------------
    let gc_off = crate::storage::build_gc_disabled(project_root);
    checks.push(DoctorCheck {
        name: "build:gc".to_string(),
        ok: gc_off,
        optional: false,
        detail: if gc_off {
            "[build.gc] enabled = false — host builds cannot evict cross-target artifacts"
                .to_string()
        } else {
            "the Cargo build GC is active: an ordinary host build sweeps 'stale' units across \
             every target triple, deleting iOS, Android, wasm and CLI artifacts it never built"
                .to_string()
        },
        fix: (!gc_off).then(|| {
            "printf '[build.gc]\\nenabled = false\\n' >> .cargo/config.toml".to_string()
        }),
    });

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
        fix: anomalous.then(|| {
            "rebuild the affected targets; `scion storage clean` records deliberate removals"
                .to_string()
        }),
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

    // --- Cargo fork compatibility --------------------------------------------------------------
    let version = cargo_version();
    let fork = version.contains("huacnlee");
    let upstream = upstream_cargo().is_some();
    checks.push(DoctorCheck {
        name: "build:cargo".to_string(),
        ok: !fork || upstream,
        optional: false,
        detail: if fork && upstream {
            format!("{version} (fork; upstream fallback available)")
        } else if fork {
            format!("{version} (fork, and NO upstream cargo fallback found)")
        } else {
            version.clone()
        },
        fix: (fork && !upstream)
            .then(|| "rustup toolchain install stable  # restores an upstream cargo".to_string()),
    });

    // --- Optional compiler acceleration --------------------------------------------------------
    // `sccache` is opt-in: measured to cost more than it saves on this workload, so "installed but
    // inactive" is the intended healthy state, not a problem to fix.
    let wrapper = runner.rustc_wrapper().map(|p| p.display().to_string());
    let installed = find_tool_in_path("sccache");
    let (detail, fix) = match (&wrapper, &installed) {
        (Some(active), _) => (format!("active: {active}"), None),
        (None, Some(path)) => (
            format!(
                "installed at {} but not enabled; opt in with {}=1 (measured ~0.03-0.06s slower \
                 per incremental build on this workload)",
                path.display(),
                crate::build_cache::SCCACHE_OPT_IN
            ),
            None,
        ),
        (None, None) => (
            "not installed; optional compiler cache unavailable".to_string(),
            Some(format!(
                "brew install sccache && export {}=1",
                crate::build_cache::SCCACHE_OPT_IN
            )),
        ),
    };
    checks.push(DoctorCheck {
        name: "build:sccache".to_string(),
        // Optional, and inactive-by-design counts as healthy.
        ok: true,
        optional: true,
        detail,
        fix,
    });

    checks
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

/// `cargo --version`, or a placeholder when Cargo cannot be run.
fn cargo_version() -> String {
    Command::new("cargo")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "cargo not found".to_string())
}

/// An upstream (non-fork) Cargo shipped by a rustup toolchain, if one is installed.
fn upstream_cargo() -> Option<std::path::PathBuf> {
    let toolchains = crate::paths::home_dir().join(".rustup").join("toolchains");
    for toolchain in crate::cache::children(&toolchains) {
        let candidate = toolchain.join("bin").join("cargo");
        if candidate.is_file() {
            let out = Command::new(&candidate).arg("--version").output().ok()?;
            if !String::from_utf8_lossy(&out.stdout).contains("huacnlee") {
                return Some(candidate);
            }
        }
    }
    None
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
            let opts = ShipOptions::new(platform, package.as_str(), project_root.to_path_buf());
            store_checks(&opts).unwrap_or_else(|e| {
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

/// Runs all host, iOS, Android, and release-shipping toolchain probes.
pub fn run_toolchain_checks() -> Vec<DoctorCheck> {
    let mut checks = Vec::new();

    // 1. Rust targets
    let installed_targets = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();

    let required_targets: &[&str] = if cfg!(target_os = "macos") {
        &[
            "aarch64-apple-ios-sim",
            "aarch64-apple-ios",
            "aarch64-linux-android",
        ]
    } else {
        &["aarch64-linux-android"]
    };

    for target in required_targets {
        let present = installed_targets.lines().any(|l| l.trim() == *target);
        checks.push(DoctorCheck {
            name: format!("rustup:{target}"),
            ok: present,
            optional: false,
            detail: if present {
                "installed".to_string()
            } else {
                "missing rustup target".to_string()
            },
            fix: if present {
                None
            } else {
                Some(format!("rustup target add {target}"))
            },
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
    checks.push(DoctorCheck {
        name: "java:javac".to_string(),
        ok: javac.is_some(),
        optional: false,
        detail: javac
            .as_ref()
            .map(|p| {
                format!(
                    "{} (JAVA_HOME={})",
                    p.display(),
                    java_home_env.as_deref().unwrap_or("<unset>")
                )
            })
            .unwrap_or_else(|| "javac not found".to_string()),
        fix: if javac.is_some() {
            None
        } else {
            Some(
                "brew install openjdk@17 && export JAVA_HOME=$(/usr/libexec/java_home -v 17)"
                    .to_string(),
            )
        },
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
        let build_tools = latest_subdir(&sdk_dir.join("build-tools"));
        for tool in ["aapt2", "d8", "zipalign", "apksigner"] {
            let tool_path = build_tools.as_ref().map(|bt| bt.join(tool));
            let exists = tool_path.as_ref().is_some_and(|p| p.is_file());
            checks.push(DoctorCheck {
                name: format!("android:{tool}"),
                ok: exists,
                optional: false,
                detail: tool_path
                    .filter(|p| p.is_file())
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| format!("{tool} missing in build-tools")),
                fix: if exists {
                    None
                } else {
                    Some("sdkmanager \"build-tools;36.0.0\"".to_string())
                },
            });
        }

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

        let ndk = latest_subdir(&sdk_dir.join("ndk"));
        checks.push(DoctorCheck {
            name: "android:ndk".to_string(),
            ok: ndk.is_some(),
            optional: false,
            detail: ndk
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "Android NDK not installed".to_string()),
            fix: if ndk.is_some() {
                None
            } else {
                Some("sdkmanager \"ndk;27.1.12297006\"".to_string())
            },
        });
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
            Some("cargo install cargo-audit".to_string())
        },
    });

    let bundletool = find_bundletool();
    checks.push(DoctorCheck {
        name: "release:bundletool".to_string(),
        ok: bundletool.is_some(),
        optional: true,
        detail: bundletool
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "bundletool not installed (needed for --format aab)".to_string()),
        fix: if bundletool.is_some() {
            None
        } else {
            Some("brew install bundletool".to_string())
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
            Some("brew install cirruslabs/cli/tart".to_string())
        },
    });

    checks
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
        // Removed on purpose by `scion storage clean` -> not an anomaly.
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
