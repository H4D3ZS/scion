//! `scion dev --platform <ios|android>` incremental dev loop & `scion gc` disk hygiene.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use crate::android_package;
use crate::app_icon;
use crate::build_cache::{BuildKind, ScionCargoRunner};
use crate::build_lock;
use crate::cache::prune_target_dir;
use crate::device::list_ios_simulators;
use crate::paths::cached_ios_shell_app;
use crate::plugin::{discover_app_plugins, merge_ios_plist};
use crate::scion_toml::ScionToml;
use crate::ship::{ShipOptions, ShipPlatform, brand_ios_template, cargo_artifact, ios_plist};
use crate::xcode::adapters::{self, Target};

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
    /// The window on this Mac that an iOS app is shown in, instead of a Simulator.
    pub mac: Option<crate::mac_host::Window>,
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

/// Whether the nightly toolchain has Cranelift (`-Zcodegen-backend=cranelift`) and the standard
/// library for the iOS Simulator.
pub fn has_cranelift_backend() -> bool {
    let nightly = |args: &[&str]| {
        Command::new("rustc").arg("+nightly").args(args).output().ok().filter(|out| out.status.success())
    };
    // `--version` succeeds without the backend; `-vV` loads it to ask for its version.
    nightly(&["-Zcodegen-backend=cranelift", "-vV"]).is_some()
        && nightly(&["--target", "aarch64-apple-ios-sim", "--print", "target-libdir"])
            .is_some_and(|out| Path::new(String::from_utf8_lossy(&out.stdout).trim()).is_dir())
}

/// Runs the incremental `scion dev` build + package + watch loop using the shared
/// [`ScionCargoRunner`] artifact directory with zero Xcode DerivedData and zero Gradle.
pub fn run_dev(opts: &DevOptions) -> Result<(), String> {
    let sources = &opts.project_root;
    let opts = &DevOptions { project_root: directory_of(&opts.package, sources)?, ..opts.clone() };
    // Android and its linker are only built with the default backend.
    let use_cranelift = opts.platform == "ios" && opts.mac.is_none() && has_cranelift_backend();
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
    let mut explained: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut last_mtime = latest_source_mtime(sources);
    loop {
        std::thread::sleep(Duration::from_millis(250));
        let current = latest_source_mtime(sources);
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
                    // What the failure is and what is known about it, once per failure.
                    let found = crate::diagnose::retrieve(&err, Some(&opts.project_root));
                    if !found.is_empty() {
                        let key = found.report.diagnoses.iter().map(crate::incidents::fingerprint).collect::<Vec<_>>().join("+");
                        if explained.insert(key) {
                            eprint!("{}", found.render());
                        } else {
                            eprintln!("[scion dev] {} (explained above)", found.report.diagnoses[0].id);
                        }
                    }
                }
            }
        }
    }
}

/// The directory whose `scion.toml` and `assets/` the app `package` is packaged with, for a command run in `found`. In a
/// workspace that is the package's own, not the one the command was typed in: the app would be built under another name
/// and with the pictures of another.
///
/// # Errors
/// When `package` is not in the project at `found`, or the two disagree about which `scion.toml` is the app's.
pub(crate) fn directory_of(package: &str, found: &Path) -> Result<PathBuf, String> {
    let at = found.display();
    let metadata = crate::release_audit::cargo_metadata(found).ok_or_else(|| {
        format!("Cargo cannot read the project at {at}, so nothing says where the package `{package}` is: `cargo metadata --no-deps` there shows why")
    })?;
    let packages: Vec<(&str, &Path)> = metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|each| Some((each["name"].as_str()?, Path::new(each["manifest_path"].as_str()?).parent()?)))
        .collect();
    let (_, own) = packages
        .iter()
        .find(|(name, _)| *name == package)
        .ok_or_else(|| format!("the package `{package}` is not in the project at {at}: name one that is, or the project with `--dir`"))?;
    let same = |a: &Path, b: &Path| a.canonicalize().ok() == b.canonicalize().ok();
    if same(own, found) {
        return Ok(found.to_path_buf());
    }
    let described = |dir: &Path| dir.join("scion.toml").is_file();
    match (described(own), described(found)) {
        (true, false) => Ok(own.to_path_buf()),
        (true, true) => Err(format!(
            "the package `{package}` has a scion.toml in {own}, and the project at {at} has another: run this with `--dir {own}`",
            own = own.display(),
        )),
        (false, true) => {
            let meant = ScionToml::load(found).ok().and_then(|toml| toml.get("dev.package"));
            let other = packages.iter().find(|(_, dir)| same(dir, found)).map(|(name, _)| *name);
            match other {
                Some(other) if meant.as_deref() != Some(package) => Err(format!(
                    "the package `{package}` has no scion.toml in {}, and the one of the project at {at} is that of `{other}`: \
                     give `{package}` its own, or name it as `package` under `[dev]` in the project's",
                    own.display(),
                )),
                _ => Ok(found.to_path_buf()),
            }
        }
        // Nothing names the app here, so its name is the same from both. Its pictures are not.
        (false, false) if own.join(crate::app_assets::DIR).is_dir() => Ok(own.to_path_buf()),
        (false, false) => Ok(found.to_path_buf()),
    }
}

fn build_and_install_once(opts: &DevOptions, use_cranelift: bool) -> Result<(), String> {
    match opts.platform.as_str() {
        "ios" => dev_ios(opts, use_cranelift),
        "android" => dev_android(opts),
        other => Err(format!(
            "unsupported dev platform '{other}' (expected ios or android)"
        )),
    }
}

fn dev_ios(opts: &DevOptions, use_cranelift: bool) -> Result<(), String> {
    if let Some(window) = opts.mac {
        let mut environment = Vec::new();
        if let Some(screen) = opts.initial_screen.clone() {
            environment.push(("SCION_INITIAL_SCREEN", screen));
        }
        if perf_overlay_requested(&opts.project_root) {
            environment.push(("SCION_PERF_OVERLAY", "1".to_string()));
        }
        return crate::mac_host::dev_once(&opts.project_root, &opts.package, window, &environment);
    }
    let triple = "aarch64-apple-ios-sim";
    let adapters = adapters::prepare("scion dev", &opts.project_root, &opts.package, Target::new(triple, false))?;
    let runner = ScionCargoRunner::detect(BuildKind::Cross, &opts.project_root);
    let target_dir = runner.target_dir();
    let _ = fs::create_dir_all(target_dir);
    let _lock = build_lock::hold(&opts.project_root, Some(target_dir), "scion dev")?;

    let mut cmd = runner.command();
    if use_cranelift {
        cmd.env("RUSTUP_TOOLCHAIN", "nightly").env("RUSTFLAGS", "-Zcodegen-backend=cranelift");
    }
    cmd.args([adapters.verb(), "--target", triple, "-p", &opts.package]).current_dir(&opts.project_root);
    adapters.finish(&mut cmd, &opts.package);
    let bin = cargo_artifact(&mut cmd, &opts.package, None, "iOS simulator build failed")?;
    let app_bundle = stage_ios_app(&opts.project_root, &opts.package, &bin)?;
    println!("[scion dev] app: {}", app_bundle.display());

    if !list_ios_simulators().iter().any(|simulator| simulator.booted) {
        println!(
            "[scion dev] not installed: no Simulator is booted. Boot one (`scion device list` shows \
             them) and run this again, or use `--device mac` for a window on this Mac"
        );
        return Ok(());
    }
    let installed = Command::new("xcrun")
        .args(["simctl", "install", "booted"])
        .arg(&app_bundle)
        .status()
        .map_err(|e| format!("failed to run xcrun: {e}"))?;
    if !installed.success() {
        return Err(format!("`xcrun simctl install booted {}` failed", app_bundle.display()));
    }

    // Deep-launch directly into a single screen, bypassing login/onboarding, and/or with
    // the perf HUD on (`scion.toml` `[dev] perf_overlay = true`).
    let bundle_id = app_options(ShipPlatform::Ios, &opts.package, &opts.project_root)?.resolved_bundle_id();
    let mut launch = Command::new("xcrun");
    launch.args(["simctl", "launch", "--terminate-running-process", "booted", &bundle_id]);
    if let Some(screen) = opts.initial_screen.as_deref() {
        launch.env("SIMCTL_CHILD_SCION_INITIAL_SCREEN", screen);
    }
    if perf_overlay_requested(&opts.project_root) {
        launch.env("SIMCTL_CHILD_SCION_PERF_OVERLAY", "1");
    }
    let launched = launch.status().map_err(|e| format!("failed to run xcrun: {e}"))?;
    if !launched.success() {
        return Err(format!("could not launch {bundle_id} on the booted Simulator"));
    }
    println!("[scion dev] running {bundle_id} on the booted Simulator");
    Ok(())
}

fn dev_android(opts: &DevOptions) -> Result<(), String> {
    if opts.initial_screen.is_some() {
        println!("[scion dev] --screen has no effect on Android: the app starts on its first screen");
    }
    let app = app_options(ShipPlatform::Android, &opts.package, &opts.project_root)?;
    let device = android_package::debug_device();
    let abi = android_package::abi_of(device.as_ref().ok().map(|device| device.id.as_str()));
    let apk = android_package::build_debug_apk(&app, &abi, None)?;
    println!("[scion dev] apk: {}", apk.display());
    match device {
        Ok(device) => {
            let app_id = app.resolved_bundle_id();
            let overlay = perf_overlay_requested(&opts.project_root);
            android_package::install_and_launch(&device.id, &apk, &app_id, overlay)?;
            println!("[scion dev] running {app_id} on {} ({})", device.name, device.id);
        }
        Err(why) => println!("[scion dev] not installed: {why}"),
    }
    Ok(())
}

/// What a debug build of `package` for `platform` is called and how it is identified: what it ships
/// as.
pub(crate) fn app_options(
    platform: ShipPlatform,
    package: &str,
    project_root: &Path,
) -> Result<ShipOptions, String> {
    ShipOptions::for_app(platform, package, project_root.to_path_buf())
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
        } else if matches!(path.extension().and_then(|e| e.to_str()), Some("rs" | "swift" | "m" | "mm" | "h" | "java" | "kt"))
            && let Ok(modified) = entry.metadata().and_then(|m| m.modified())
                && modified > *newest {
                    *newest = modified;
                }
    }
}

/// The Rust target of an app on a Simulator.
pub(crate) const SIMULATOR_TARGET: &str = "aarch64-apple-ios-sim";

/// Puts the simulator binary `bin` of `package` in the cached iOS shell bundle, with an `Info.plist`
/// made from the project's `templates/ios-shell.app` if it has one and otherwise from the plist the app
/// ships with, and ad-hoc signs it; returns the bundle path.
///
/// # Errors
/// When copying, writing the plist or `codesign` fails.
pub fn stage_ios_app(project_root: &Path, package: &str, bin: &Path) -> Result<PathBuf, String> {
    // Copy directly into ~/.scion/cache/ios-shell.app (zero DerivedData!).
    let app_bundle = cached_ios_shell_app();
    // Every app is staged here: nothing of the last one may stay.
    if app_bundle.exists() {
        fs::remove_dir_all(&app_bundle)
            .map_err(|e| format!("failed to clear {}: {e}", app_bundle.display()))?;
    }
    fs::create_dir_all(&app_bundle)
        .map_err(|e| format!("failed to create {}: {e}", app_bundle.display()))?;
    fs::copy(bin, app_bundle.join(package))
        .map_err(|e| format!("failed to copy binary {}: {e}", bin.display()))?;
    let opts = app_options(ShipPlatform::Ios, package, project_root)?;
    fs::write(app_bundle.join("Info.plist"), simulator_plist(&opts)?)
        .map_err(|e| format!("failed to write Info.plist: {e}"))?;
    let icon = app_icon::source(&opts)?;
    if let Some(lacks) = app_icon::brand_ios_app(&app_bundle, &icon, opts.splash, "iphonesimulator")? {
        println!("[scion dev] {lacks}");
    }
    crate::app_assets::copy_to(project_root, &app_bundle)?;
    if let Some(note) = crate::xcode::extension::left_out(project_root, package)? {
        println!("[scion dev] {note}");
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

fn simulator_plist(opts: &ShipOptions) -> Result<String, String> {
    let package = &opts.package;
    let plugins = discover_app_plugins(&opts.project_root, package)?;
    let template_plist = opts
        .project_root
        .join("templates")
        .join("ios-shell.app")
        .join("Info.plist");
    if !template_plist.is_file() {
        return Ok(ios_plist(opts, &plugins)
            .replace("<string>iPhoneOS</string>", "<string>iPhoneSimulator</string>")
            .replace("<string>iphoneos</string>", "<string>iphonesimulator</string>"));
    }
    let raw = fs::read_to_string(&template_plist)
        .map_err(|e| format!("failed to read Info.plist template: {e}"))?;
    let patched = raw
        .replace("<string>scion-app</string>", &format!("<string>{package}</string>"))
        .replace(
            "<string>com.scion.app</string>",
            &format!("<string>{}</string>", opts.resolved_bundle_id()),
        );
    Ok(merge_ios_plist(&brand_ios_template(&patched, opts)?, &plugins))
}

/// Whether `scion.toml` asks for the in-app perf HUD at launch (`[dev] perf_overlay = true`).
#[must_use]
pub fn perf_overlay_requested(project_root: &Path) -> bool {
    ScionToml::load(project_root)
        .ok()
        .and_then(|t| t.get("dev.perf_overlay"))
        .is_some_and(|v| v == "true")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_is_packaged_as_itself_from_every_directory_of_its_workspace() {
        let dir = crate::temp_dir::TempDirGuard::new("directory_of").unwrap();
        let write = |path: &str, text: &str| {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let krate = |name: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        write("Cargo.toml", "[workspace]\nmembers = [\"apps/*\"]\nresolver = \"3\"\n");
        // Put together here: `scion check` takes a whole name in the source for a file that has to be there.
        let asset = |file: &str| format!("{}/{file}", crate::app_assets::DIR);
        write(&asset("mascot.webp"), "of the repository");
        write("apps/travel/Cargo.toml", &krate("travel"));
        write("apps/travel/src/lib.rs", "");
        write("apps/travel/scion.toml", "[app]\nname = \"Travel\"\nbundle_id = \"dev.example.travel\"\n");
        write(&format!("apps/travel/{}", asset("lisbon.jpg")), "of the app");
        write("apps/plain/Cargo.toml", &krate("plain"));
        write("apps/plain/src/lib.rs", "");

        for from in ["", "apps/travel", "apps/plain"] {
            let project = directory_of("travel", &dir.path().join(from)).unwrap();
            for platform in [ShipPlatform::Ios, ShipPlatform::Android] {
                let app = app_options(platform, "travel", &project).unwrap();
                assert_eq!(app.resolved_bundle_id(), "dev.example.travel", "from `{from}`");
            }
            assert_eq!(crate::app_assets::list(&project).unwrap(), [asset("lisbon.jpg")], "from `{from}`");
        }

        // Two that claim to be the app's: both are named, and neither is taken.
        let refusal = |package: &str| directory_of(package, dir.path()).unwrap_err();
        write("scion.toml", "[app]\nname = \"Shop\"\n");
        let error = refusal("travel");
        assert!(error.contains("`travel`") && error.contains("apps/travel`") && error.contains(&dir.path().display().to_string()), "{error}");
        // A file for the whole workspace speaks for an app without one, until it is that of another package.
        assert_eq!(directory_of("plain", dir.path()).unwrap(), dir.path());
        write("Cargo.toml", &format!("{}[workspace]\nmembers = [\"apps/*\"]\n", krate("shop")));
        write("src/lib.rs", "");
        let error = refusal("plain");
        assert!(error.contains("`plain`") && error.contains("`shop`"), "{error}");
        write("scion.toml", "[app]\nname = \"Shop\"\n[dev]\npackage = \"plain\"\n");
        assert_eq!(directory_of("plain", dir.path()).unwrap(), dir.path());

        let error = refusal("absent");
        assert!(error.contains("`absent`") && error.contains(&dir.path().display().to_string()), "{error}");
    }
}
