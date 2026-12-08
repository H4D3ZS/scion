//! `scion dev --platform <ios|android>` incremental dev loop & `scion gc` disk hygiene.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use crate::paths::{cached_ios_shell_app, find_android_sdk, latest_subdir, shared_target_dir};
use crate::plugin::{discover_plugins, merge_ios_plist};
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

/// Runs `scion gc`: prunes stale files/dirs in `target_dir` older than `max_age_days`
/// and runs `xcrun simctl delete unavailable` on macOS.
pub fn run_gc(target_dir: &Path, max_age_days: u64, dry_run: bool) -> GcReport {
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(max_age_days.saturating_mul(86_400)))
        .unwrap_or(SystemTime::UNIX_EPOCH);

    let mut removed_entries = 0usize;
    let mut reclaimed_bytes = 0u64;

    if target_dir.is_dir() {
        prune_stale_entries(
            target_dir,
            cutoff,
            dry_run,
            &mut removed_entries,
            &mut reclaimed_bytes,
        );
    }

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
        removed_entries,
        reclaimed_bytes,
        cleaned_simulators,
        dry_run,
    }
}

fn prune_stale_entries(
    dir: &Path,
    cutoff: SystemTime,
    dry_run: bool,
    removed_entries: &mut usize,
    reclaimed_bytes: &mut u64,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let modified = meta.modified().unwrap_or(SystemTime::now());
        if modified < cutoff {
            let size = entry_size(&path);
            *removed_entries += 1;
            *reclaimed_bytes = reclaimed_bytes.saturating_add(size);
            if !dry_run {
                if meta.is_dir() {
                    let _ = fs::remove_dir_all(&path);
                } else {
                    let _ = fs::remove_file(&path);
                }
            }
        } else if meta.is_dir() {
            prune_stale_entries(&path, cutoff, dry_run, removed_entries, reclaimed_bytes);
        }
    }
}

fn entry_size(path: &Path) -> u64 {
    let Ok(meta) = fs::metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(path) {
        for e in entries.flatten() {
            total = total.saturating_add(entry_size(&e.path()));
        }
    }
    total
}

/// Checks whether nightly Cranelift codegen (`-Zcodegen-backend=cranelift`) is available
/// on the active toolchain.
pub fn has_cranelift_backend() -> bool {
    Command::new("rustc")
        .args(["+nightly", "-Z", "codegen-backend=cranelift", "--version"])
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Runs the incremental `scion dev` build + package + watch loop using
/// `CARGO_TARGET_DIR=~/.scion/cache/target` with zero Xcode DerivedData and zero Gradle.
pub fn run_dev(opts: &DevOptions) -> Result<(), String> {
    let use_cranelift = has_cranelift_backend();
    println!(
        "[scion dev] platform={} package={} target_dir={} codegen={}",
        opts.platform,
        opts.package,
        shared_target_dir().display(),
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
    let target_dir = shared_target_dir();
    let _ = fs::create_dir_all(&target_dir);

    match opts.platform.as_str() {
        "ios" => {
            let mut cmd = Command::new("cargo");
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
            .current_dir(&opts.project_root)
            .env("CARGO_TARGET_DIR", &target_dir);
            if use_cranelift {
                cmd.env("RUSTFLAGS", "-Zcodegen-backend=cranelift");
            }

            let status = cmd
                .status()
                .map_err(|e| format!("failed to run cargo build for iOS: {e}"))?;
            if !status.success() {
                return Err("iOS simulator build failed".to_string());
            }

            // Copy directly into ~/.scion/cache/ios-shell.app (zero DerivedData!).
            let bin = target_dir
                .join("aarch64-apple-ios-sim")
                .join("debug")
                .join(&opts.package);
            let app_bundle = cached_ios_shell_app();
            fs::create_dir_all(&app_bundle)
                .map_err(|e| format!("failed to create {}: {e}", app_bundle.display()))?;
            fs::copy(&bin, app_bundle.join(&opts.package))
                .map_err(|e| format!("failed to copy binary {}: {e}", bin.display()))?;

            let template_plist = opts
                .project_root
                .join("templates")
                .join("ios-shell.app")
                .join("Info.plist");
            if template_plist.is_file() {
                let raw = fs::read_to_string(&template_plist)
                    .map_err(|e| format!("failed to read Info.plist template: {e}"))?;
                let patched = raw
                    .replace("<string>scion-app</string>", &format!("<string>{}</string>", opts.package))
                    .replace(
                        "<string>com.scion.app</string>",
                        &format!("<string>com.scion.{}</string>", opts.package),
                    );
                let plugins = discover_plugins(&opts.project_root)?;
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

            let _ = Command::new("xcrun")
                .args(["simctl", "install", "booted", &app_bundle.display().to_string()])
                .status();

            // Deep-launch directly into a single screen, bypassing login/onboarding.
            if let Some(screen) = opts.initial_screen.as_deref() {
                let bundle_id = format!("com.scion.{}", opts.package);
                let _ = Command::new("xcrun")
                    .args(["simctl", "launch", "booted", &bundle_id])
                    .env("SIMCTL_CHILD_SCION_INITIAL_SCREEN", screen)
                    .status();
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
            let status = Command::new("cargo")
                .args([
                    "build",
                    "--target",
                    "aarch64-linux-android",
                    "-p",
                    &opts.package,
                    "--lib",
                ])
                .current_dir(&opts.project_root)
                .env("CARGO_TARGET_DIR", &target_dir)
                .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", &linker)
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
