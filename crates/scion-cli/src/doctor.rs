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
