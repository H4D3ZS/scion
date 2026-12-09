//! `scion dev --platform <ios|android>` incremental dev loop & `scion gc` disk hygiene.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use crate::build_cache::{BuildKind, ScionCargoRunner};
use crate::cache::prune_target_dir;
use crate::paths::{android_cc_env, cached_ios_shell_app, find_android_sdk, latest_subdir};
use crate::plugin::{discover_app_plugins, merge_ios_plist};
use crate::ship::append_android_16kb_rustflags;

/// Summary returned by [`run_gc`].
#[derive(Clone, Debug, Serialize)]
pub struct GcReport {
    /// Directory pruned.
    pub target_dir: String,
    /// Number of stale entries removed (or matched in dry-run mode).
    pub removed_entries: usize,
    /// Total bytes reclaimed (or reclaimable in dry-run mode).
    pub reclaimed_bytes: u64,
    /// Whether `xcrun simctl delete unavailable` ran.
    pub cleaned_simulators: bool,
    /// Whether this was a dry run.
    pub dry_run: bool,
}

/// Configuration for `scion dev`.
#[derive(Clone, Debug)]
pub struct DevOptions {
    /// Target platform (`"ios"` or `"android"`).
    pub platform: String,
    /// Package name to compile (default `"hello-lippie"`).
    pub package: String,
    /// Workspace or project root directory.
    pub project_root: PathBuf,
    /// If `true`, perform a single build/package/install pass and exit instead of watching `src/`.
    pub once: bool,
    /// Optional deep-link route to boot directly into (`--screen <route>`), bypassing
    /// login/onboarding. Forwarded to the launched app via the `SCION_INITIAL_SCREEN` env var.
    pub initial_screen: Option<String>,
}

/// Runs `scion gc`: evicts Cargo units in `target_dir` unused for `max_age_days`
/// and runs `xcrun simctl delete unavailable` on macOS.
pub fn run_gc(target_dir: &Path, max_age_days: u64, dry_run: bool) -> GcReport {
    let pruned = prune_target_dir(target_dir, max_age_days, dry_run);

    let cleaned_simulators = if cfg!(target_os = "macos") && !dry_run {
        Command::new("xcrun")
            .args(["simctl", "delete", "unavailable"])
            .status()
            .is_ok_and(|s| s.success())
    } else {
        false
    };

    GcReport {
        target_dir: target_dir.display().to_string(),
        removed_entries: pruned.evicted_units,
        reclaimed_bytes: pruned.before_bytes.saturating_sub(pruned.after_bytes),
        cleaned_simulators,
        dry_run,
    }
}

/// Checks whether nightly Cranelift codegen (`-Zcodegen-backend=cranelift`) is available
/// on the active toolchain.
pub fn has_cranelift_backend() -> bool {
    Command::new("rustc")
        .args(["+nightly", "-Z", "codegen-backend=cranelift", "--version"])
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Runs the incremental `scion dev` build + package + watch loop using the shared
/// [`ScionCargoRunner`] artifact directory with zero Xcode DerivedData and zero Gradle.
pub fn run_dev(opts: &DevOptions) -> Result<(), String> {
    let use_cranelift = has_cranelift_backend();
    println!(
        "[scion dev] platform={} package={} target_dir={} codegen={}",
        opts.platform,
        opts.package,
        ScionCargoRunner::detect(BuildKind::Cross, &opts.project_root)
            .target_dir()
            .display(),
        if use_cranelift { "cranelift" } else { "rustc" }
    );

    build_and_install_once(opts, use_cranelift)?;
    if opts.once {
        return Ok(());
    }

    println!("[scion dev] watching source files for incremental reloads (Ctrl+C to stop)...");
    let mut last_mtime = latest_source_mtime(&opts.project_root);
    loop {
        std::thread::sleep(Duration::from_millis(250));
        let current = latest_source_mtime(&opts.project_root);
        if current > last_mtime {
            last_mtime = current;
            let t0 = Instant::now();
            match build_and_install_once(opts, use_cranelift) {
                Ok(()) => {
                    println!(
                        "[scion dev] hot-reloaded in {}ms",
                        t0.elapsed().as_millis()
                    );
                }
                Err(err) => {
                    eprintln!("[scion dev] rebuild error: {err}");
                }
            }
        }
    }
}

fn build_and_install_once(opts: &DevOptions, use_cranelift: bool) -> Result<(), String> {
    let runner = ScionCargoRunner::detect(BuildKind::Cross, &opts.project_root);
    let target_dir = runner.target_dir();
    let _ = fs::create_dir_all(target_dir);

    match opts.platform.as_str() {
        "ios" => {
            let mut cmd = runner.command();
            if use_cranelift {
                cmd.arg("+nightly");
            }
            cmd.args([
                "build",
                "--target",
                "aarch64-apple-ios-sim",
                "-p",
                &opts.package,
            ])
            .current_dir(&opts.project_root);
            if use_cranelift {
                cmd.env("RUSTFLAGS", "-Zcodegen-backend=cranelift");
            }

            let status = cmd
                .status()
                .map_err(|e| format!("failed to run cargo build for iOS: {e}"))?;
            if !status.success() {
                return Err("iOS simulator build failed".to_string());
            }

            let bin = target_dir
                .join("aarch64-apple-ios-sim")
                .join("debug")
                .join(&opts.package);
            let app_bundle = stage_ios_app(&opts.project_root, &opts.package, &bin)?;

            let _ = Command::new("xcrun")
                .args(["simctl", "install", "booted", &app_bundle.display().to_string()])
                .status();

            // Deep-launch directly into a single screen, bypassing login/onboarding, and/or with
            // the perf HUD on (`scion.toml` `[dev] perf_overlay = true`).
            let overlay = perf_overlay_requested(&opts.project_root);
            if opts.initial_screen.is_some() || overlay {
                let bundle_id = format!("com.scion.{}", opts.package);
                let mut launch = Command::new("xcrun");
                launch.args(["simctl", "launch", "booted", &bundle_id]);
                if let Some(screen) = opts.initial_screen.as_deref() {
                    launch.env("SIMCTL_CHILD_SCION_INITIAL_SCREEN", screen);
                }
                if overlay {
                    launch.env("SIMCTL_CHILD_SCION_PERF_OVERLAY", "1");
                }
                let _ = launch.status();
            }
            Ok(())
        }
        "android" => {
            let sdk = find_android_sdk().ok_or("ANDROID_HOME not found")?;
            let ndk = latest_subdir(&sdk.join("ndk")).ok_or("Android NDK not installed")?;
            let host_tag = if cfg!(target_os = "macos") {
                "darwin-x86_64"
            } else {
                "linux-x86_64"
            };
            let linker = ndk
                .join("toolchains/llvm/prebuilt")
                .join(host_tag)
                .join("bin/aarch64-linux-android24-clang");

            let existing_rustflags = std::env::var("RUSTFLAGS").ok();
            let android_rustflags = append_android_16kb_rustflags(existing_rustflags.as_deref());
            let status = runner
                .command()
                .args([
                    "build",
                    "--target",
                    "aarch64-linux-android",
                    "-p",
                    &opts.package,
                    "--lib",
                ])
                .current_dir(&opts.project_root)
                .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", &linker)
                .envs(android_cc_env("aarch64-linux-android", &linker))
                .env("RUSTFLAGS", &android_rustflags)
                .status()
                .map_err(|e| format!("failed to run cargo build for Android: {e}"))?;
            if !status.success() {
                return Err("Android cdylib build failed".to_string());
            }

            let packager = opts.project_root.join("scripts").join("package-android-apk.sh");
            if packager.is_file() {
                let lib_name = opts.package.replace('-', "_");
                let out_apk = target_dir
                    .join("android")
                    .join(format!("{}.apk", opts.package));
                let mut cmd = Command::new("bash");
                cmd.arg(&packager)
                    .arg(&opts.package)
                    .arg(&lib_name)
                    .arg(&out_apk)
                    .current_dir(&opts.project_root);
                if let Some(screen) = opts.initial_screen.as_deref() {
                    cmd.env("SCION_INITIAL_SCREEN", screen);
                }
                let _ = cmd.status();
            }
            Ok(())
        }
        other => Err(format!(
            "unsupported dev platform '{other}' (expected ios or android)"
        )),
    }
}

fn latest_source_mtime(root: &Path) -> SystemTime {
    let mut newest = SystemTime::UNIX_EPOCH;
    visit_rs_mtimes(root, &mut newest);
    newest
}

fn visit_rs_mtimes(dir: &Path, newest: &mut SystemTime) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if matches!(name.to_str(), Some("target" | ".git" | "t3code")) {
            continue;
        }
        if path.is_dir() {
            visit_rs_mtimes(&path, newest);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs")
            && let Ok(modified) = entry.metadata().and_then(|m| m.modified())
                && modified > *newest {
                    *newest = modified;
                }
    }
}

/// Copies the simulator binary `bin` of `package` into the cached iOS shell bundle with a patched
/// `Info.plist` (bundle id `com.scion.<package>`) and ad-hoc signs it; returns the bundle path.
///
/// # Errors
/// When copying, plist patching or `codesign` fails.
pub fn stage_ios_app(project_root: &Path, package: &str, bin: &Path) -> Result<PathBuf, String> {
    // Copy directly into ~/.scion/cache/ios-shell.app (zero DerivedData!).
    let app_bundle = cached_ios_shell_app();
    fs::create_dir_all(&app_bundle)
        .map_err(|e| format!("failed to create {}: {e}", app_bundle.display()))?;
    fs::copy(bin, app_bundle.join(package))
        .map_err(|e| format!("failed to copy binary {}: {e}", bin.display()))?;

    let template_plist = project_root
        .join("templates")
        .join("ios-shell.app")
        .join("Info.plist");
    if template_plist.is_file() {
        let raw = fs::read_to_string(&template_plist)
            .map_err(|e| format!("failed to read Info.plist template: {e}"))?;
        let patched = raw
            .replace("<string>scion-app</string>", &format!("<string>{package}</string>"))
            .replace(
                "<string>com.scion.app</string>",
                &format!("<string>com.scion.{package}</string>"),
            );
        let plugins = discover_app_plugins(project_root, package)?;
        let merged = merge_ios_plist(&patched, &plugins);
        fs::write(app_bundle.join("Info.plist"), merged)
            .map_err(|e| format!("failed to write Info.plist: {e}"))?;
    }

    let sign = Command::new("codesign")
        .args(["--force", "--sign", "-", &app_bundle.display().to_string()])
        .status()
        .map_err(|e| format!("failed to run codesign: {e}"))?;
    if !sign.success() {
        return Err("ad-hoc codesign failed".to_string());
    }
    Ok(app_bundle)
}

/// Whether `scion.toml` asks for the in-app perf HUD at launch (`[dev] perf_overlay = true`).
#[must_use]
pub fn perf_overlay_requested(project_root: &Path) -> bool {
    crate::scion_toml::ScionToml::load(project_root)
        .ok()
        .and_then(|t| t.get("dev.perf_overlay"))
        .is_some_and(|v| v == "true")
}
