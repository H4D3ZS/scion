//! Android packages without Gradle: the precompiled runner every app starts with, the `.apk` that
//! `scion dev` and `scion ship` both assemble around it, and putting a debug one on a device.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::android_adapters::{self, dex_name};
use crate::app_icon;
use crate::build_cache::{BuildKind, ScionCargoRunner};
use crate::build_lock;
use crate::device::{DeviceInfo, attached_android_devices};
use crate::paths::{
    android_abi_spec, android_cc_env, find_adb,
    find_android_sdk, scion_home,
};
use crate::plugin::{discover_app_plugins, sha256_file, sha256_hex};
use crate::release::{copy_guest, run_logged};
use crate::ship::{
    ShipOptions, TempDirGuard, android_manifest, android_runner_dex, append_android_16kb_rustflags,
    cargo_artifact, check_runner_in_use, debug_keystore, sign_apk_with,
};

/// The runner `scripts/build-android-runner.sh` builds and `scion.lock` pins. An app outside the
/// framework's checkout has no copy of its own.
const RUNNER_DEX: &[u8] = include_bytes!("../bundled/android-runner/classes.dex");
/// The same runner as a library, for a generated Gradle project.
const RUNNER_AAR: &[u8] = include_bytes!("../bundled/android-runner/ScionActivity.aar");

/// The activity that hosts every app.
const ACTIVITY: &str = "dev.scion.runner.ScionActivity";

/// The runner's `classes.dex` for the app at `project_root`: the one this CLI was built with. In the framework's own checkout the one
/// there has to be the same.
pub fn runner_dex(project_root: &Path) -> Result<PathBuf, String> {
    check_runner_in_use(project_root)?;
    let theirs = project_root.join("templates/android-runner");
    if theirs.is_dir() && android_runner_dex(project_root).is_none() {
        eprintln!("[scion android] {} is not used: the Android runner is the one that comes with scion", theirs.display());
    }
    materialise(&runner_cache(), "classes.dex", RUNNER_DEX)
}

/// The runner's `.aar`, found as [`runner_dex`] is.
pub(crate) fn runner_aar(project_root: &Path) -> Result<PathBuf, String> {
    check_runner_in_use(project_root)?;
    materialise(&runner_cache(), "ScionActivity.aar", RUNNER_AAR)
}

/// Fails when the runner in `dir`, that of the framework's checkout, is not the one in this `scion`.
pub(crate) fn refuse_another_runner(dir: &Path) -> Result<(), String> {
    for (name, own) in [("classes.dex", RUNNER_DEX), ("ScionActivity.aar", RUNNER_AAR)] {
        if fs::read(dir.join(name)).ok().as_deref() != Some(own) {
            return Err(format!("{} is not the Android runner in this scion: build scion again, and it takes the new one in", dir.join(name).display()));
        }
    }
    Ok(())
}

/// The SHA-256 of what [`runner_dex`] returns.
pub(crate) fn runner_dex_sha256() -> String {
    sha256_hex(RUNNER_DEX)
}

fn runner_cache() -> PathBuf {
    scion_home().join("cache").join("android-runner")
}

/// Writes `bytes` to `<cache>/<their SHA-256>/<name>`, unless that file is there and intact.
fn materialise(cache: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let sha256 = sha256_hex(bytes);
    let path = cache.join(&sha256).join(name);
    if path.is_file() && sha256_file(&path)? == sha256 {
        return Ok(path);
    }
    let fail = |e: std::io::Error| format!("failed to write the Android runner to {}: {e}", path.display());
    fs::create_dir_all(cache.join(&sha256)).map_err(fail)?;
    // Another command may be reading it.
    let partial = path.with_extension(format!("{}.partial", std::process::id()));
    fs::write(&partial, bytes).map_err(fail)?;
    fs::rename(&partial, &path).map_err(fail)?;
    Ok(path)
}

/// Has aapt2 link `manifest` and the resources in `res` into `out`, an `.apk` that holds nothing else
/// yet, in the form an `.aab` is made from if `proto`.
pub(crate) fn link_manifest(sdk: &Path, manifest: &Path, res: &Path, proto: bool, out: &Path) -> Result<(), String> {
    let platform_jar = crate::android_sdk::platform_jar(sdk)?;
    let aapt2 = crate::android_sdk::tool(sdk, "aapt2")?;
    let compiled = out.with_extension("res.zip");
    let mut compile = Command::new(&aapt2);
    compile.args(["compile", "--dir"]).arg(res).arg("-o").arg(&compiled);
    run_logged(&mut compile, "aapt2 compile")?;
    let mut link = Command::new(aapt2);
    link.arg("link");
    if proto {
        link.arg("--proto-format");
    }
    link.arg("-I").arg(platform_jar).arg("--manifest").arg(manifest).arg("-o").arg(out).arg(&compiled);
    run_logged(&mut link, "aapt2 link")
}

/// What an `.apk` is assembled from.
pub(crate) struct ApkContents<'a> {
    /// The app as Gradle packaged it (`gradle::shell`), which then has the manifest, the resources and every dex.
    pub shell: Option<&'a Path>,
    pub manifest: &'a Path,
    /// The Android resources: its icon and theme.
    pub res: &'a Path,
    pub runner_dex: &'a Path,
    /// The dex files of the plugins' adapters, which follow the runner's.
    pub adapters: &'a [PathBuf],
    /// `(abi, path)` of the app's library.
    pub libraries: &'a [(String, PathBuf)],
    /// What the library is called without `lib` and `.so`.
    pub lib_name: &'a str,
    /// The app's project, whose `assets/` go in.
    pub project_root: &'a Path,
    /// The signed guest files, for an app that runs one.
    pub guest: Option<&'a Path>,
}

/// Assembles an `.apk` in `work` and returns it, neither aligned nor signed.
pub(crate) fn assemble_apk(sdk: &Path, contents: &ApkContents<'_>, work: &Path) -> Result<PathBuf, String> {
    let unaligned = work.join("unaligned.apk");
    match contents.shell {
        Some(shell) => fs::copy(shell, &unaligned).map(|_| ()).map_err(|e| format!("failed to copy {}: {e}", shell.display()))?,
        None => link_manifest(sdk, contents.manifest, contents.res, false, &unaligned)?,
    }

    let staging = work.join("apk_staging");
    let stage = |from: &Path, entry: &str| {
        let to = staging.join(entry);
        fs::create_dir_all(to.parent().unwrap_or(&staging))
            .and_then(|()| fs::copy(from, &to))
            .map(|_| ())
            .map_err(|e| format!("failed to stage {entry} from {}: {e}", from.display()))
    };
    let own = std::iter::once(contents.runner_dex).chain(contents.adapters.iter().map(PathBuf::as_path));
    for (index, dex) in own.filter(|_| contents.shell.is_none()).enumerate() {
        stage(dex, &dex_name(index + 1))?;
    }
    for (abi, library) in contents.libraries {
        stage(library, &format!("lib/{abi}/lib{}.so", contents.lib_name))?;
    }
    crate::app_assets::copy_to(contents.project_root, &staging.join("assets"))?;
    if let Some(guest) = contents.guest {
        copy_guest(guest, &staging.join("assets"))?;
    }
    let unaligned = std::path::absolute(&unaligned).map_err(|e| e.to_string())?;
    run_logged(
        Command::new("zip").args(["-q", "-r", "-D"]).arg(&unaligned).arg(".").current_dir(&staging),
        "zip",
    )?;
    Ok(unaligned)
}

/// Compiles, packages and signs a debug `.apk` of the app for `abi`, with the Cargo features
/// `features` on, and returns where it is.
pub fn build_debug_apk(opts: &ShipOptions, abi: &str, features: Option<&str>) -> Result<PathBuf, String> {
    // Looked up first: compiling takes minutes.
    let sdk = find_android_sdk()
        .ok_or("the Android SDK was not found: set ANDROID_HOME to it (`scion doctor` lists what is missing)")?;
    let (triple, linker_env, _) =
        android_abi_spec(abi).ok_or_else(|| format!("unsupported Android ABI '{abi}'"))?;
    let linker = crate::android_sdk::ndk_linker(&sdk, abi)?;
    let runner_dex = runner_dex(&opts.project_root)?;
    let icon = app_icon::source(opts)?;
    let mut adapters = android_adapters::find(&opts.project_root, &opts.package)?;
    let shell = if adapters.needs_gradle() {
        Some(crate::gradle::shell(opts, &mut adapters, &[abi.to_string()], true)?)
    } else {
        None
    };

    let runner = ScionCargoRunner::detect(BuildKind::Cross, &opts.project_root);
    let _ = fs::create_dir_all(runner.target_dir());
    if let Some(features) = features {
        crate::lockfile::require_features(&opts.project_root, &opts.package, features, triple)?;
    }
    // Held until the library is packaged.
    let _lock = build_lock::hold(&opts.project_root, Some(runner.target_dir()), "scion dev")?;
    let mut build = runner.command();
    build
        .args(["build", "--target", triple, "-p", &opts.package, "--lib"])
        .args(features.into_iter().flat_map(|features| ["--features", features]))
        .current_dir(&opts.project_root)
        .env(linker_env, &linker)
        .envs(android_cc_env(triple, &linker));
    if triple != "armv7-linux-androideabi" {
        let existing = std::env::var("RUSTFLAGS").ok();
        build.env("RUSTFLAGS", append_android_16kb_rustflags(existing.as_deref()));
    }
    let failed = format!("Android debug build failed for target {triple}");
    let library = cargo_artifact(&mut build, &opts.package, Some(".so"), &failed)?;
    let lib_name = opts.package.replace('-', "_");
    let bytes = fs::read(&library).map_err(|e| format!("cannot read {}: {e}", library.display()))?;
    let missing = crate::release_audit::missing_natives(&format!("lib{lib_name}.so"), &bytes)?;
    if !missing.is_empty() {
        return Err(missing.join("\n"));
    }

    let staging = TempDirGuard::new("android_dev")?;
    let manifest = staging.path().join("AndroidManifest.xml");
    let plugins = discover_app_plugins(&opts.project_root, &opts.package)?;
    fs::write(&manifest, debuggable(&android_manifest(opts, &plugins)))
        .map_err(|e| format!("failed to write {}: {e}", manifest.display()))?;
    let res = staging.path().join("res");
    app_icon::write_android_resources(&res, &icon, opts.splash)?;
    crate::google_services::write(&opts.project_root, &opts.resolved_bundle_id(), &res)?;
    let adapter_dexes = if shell.is_some() { Vec::new() } else { adapters.dex(&sdk, &opts.project_root, staging.path())? };
    for note in &adapters.notes {
        eprintln!("[scion android] {note}");
    }
    let contents = ApkContents {
        shell: shell.as_deref(),
        manifest: &manifest,
        res: &res,
        runner_dex: &runner_dex,
        adapters: &adapter_dexes,
        libraries: &[(abi.to_string(), library)],
        lib_name: &lib_name,
        project_root: &opts.project_root,
        guest: None,
    };
    let unaligned = assemble_apk(&sdk, &contents, staging.path())?;

    let apk = debug_apk_path(runner.target_dir(), &opts.package);
    fs::create_dir_all(apk.parent().unwrap_or(runner.target_dir()))
        .map_err(|e| format!("failed to create the directory of {}: {e}", apk.display()))?;
    // One that is left over must not be taken for this one.
    let _ = fs::remove_file(&apk);
    sign_apk_with(&unaligned, &apk, &debug_keystore()?)?;
    Ok(apk)
}

fn debug_apk_path(target_dir: &Path, package: &str) -> PathBuf {
    target_dir.join("android").join(format!("{package}.apk"))
}

/// `manifest`, the one the app ships with, as a debug build has it.
fn debuggable(manifest: &str) -> String {
    manifest.replacen("android:debuggable=\"false\"", "android:debuggable=\"true\"", 1)
}

/// The device a debug build goes to, or why there is none: the only one attached, or the one
/// `ANDROID_SERIAL` names, as for `adb`.
pub fn debug_device() -> Result<DeviceInfo, String> {
    pick_device(attached_android_devices(), std::env::var("ANDROID_SERIAL").ok().as_deref())
}

fn pick_device(mut attached: Vec<DeviceInfo>, serial: Option<&str>) -> Result<DeviceInfo, String> {
    if let Some(serial) = serial.filter(|serial| !serial.is_empty()) {
        return attached
            .into_iter()
            .find(|device| device.id == serial)
            .ok_or_else(|| format!("no Android device `{serial}` (ANDROID_SERIAL) is attached"));
    }
    match attached.len() {
        0 => Err("no Android device is attached: connect one with USB debugging on, or start an \
                  emulator (`scion device list` shows them)"
            .to_string()),
        1 => Ok(attached.remove(0)),
        _ => {
            let serials: Vec<&str> = attached.iter().map(|device| device.id.as_str()).collect();
            Err(format!(
                "several Android devices are attached ({}): set ANDROID_SERIAL to the one to use",
                serials.join(", ")
            ))
        }
    }
}

/// The ABI to build for `serial`: its own if Scion builds it, and otherwise that of nearly every
/// phone.
pub fn abi_of(serial: Option<&str>) -> String {
    let reported = serial.zip(find_adb()).and_then(|(serial, adb)| {
        let out = Command::new(adb).args(["-s", serial, "shell", "getprop", "ro.product.cpu.abi"]).output().ok()?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    });
    reported.filter(|abi| android_abi_spec(abi).is_some()).unwrap_or_else(|| "arm64-v8a".to_string())
}

/// Installs `apk` on `serial` and starts it, with the perf HUD on if `perf_overlay`.
pub fn install_and_launch(serial: &str, apk: &Path, app_id: &str, perf_overlay: bool) -> Result<(), String> {
    let adb = find_adb().ok_or("adb not found: install the Android SDK platform-tools")?;
    install_and_launch_with(&adb, serial, apk, app_id, perf_overlay)
}

fn install_and_launch_with(
    adb: &Path,
    serial: &str,
    apk: &Path,
    app_id: &str,
    perf_overlay: bool,
) -> Result<(), String> {
    install_with(adb, serial, apk, app_id)?;
    let mut launch = Command::new(adb);
    // `-S` stops the version that was running.
    launch.args(["-s", serial, "shell", "am", "start", "-S", "-n", &format!("{app_id}/{ACTIVITY}")]);
    if perf_overlay {
        launch.args(["--ez", "scion.perf_overlay", "true"]);
    }
    // `am start` reports a missing activity in its output and still succeeds.
    let out = launch.output().map_err(|e| format!("failed to run adb: {e}"))?;
    let said = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
    if !out.status.success() || said.contains("Error:") {
        return Err(format!("could not launch {app_id} on {serial}: {}", said.trim()));
    }
    Ok(())
}

/// Installs `apk`, the app `app_id`, on `serial`, over an earlier version.
pub fn install(serial: &str, apk: &Path, app_id: &str) -> Result<(), String> {
    let adb = find_adb().ok_or("adb not found: install the Android SDK platform-tools")?;
    install_with(&adb, serial, apk, app_id)
}

fn install_with(adb: &Path, serial: &str, apk: &Path, app_id: &str) -> Result<(), String> {
    let out = Command::new(adb)
        .args(["-s", serial, "install", "-r"])
        .arg(apk)
        .output()
        .map_err(|e| format!("failed to run adb: {e}"))?;
    let said = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
    if out.status.success() && !said.contains("Failure [") {
        return Ok(());
    }
    let hint = if said.contains("INSTALL_FAILED_UPDATE_INCOMPATIBLE") {
        format!("\nThe installed {app_id} has another signature: `adb -s {serial} uninstall {app_id}` removes it and its data")
    } else {
        String::new()
    };
    Err(format!("could not install {} on {serial}: {}{hint}", apk.display(), said.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::{ShipPlatform, generate_android_release_manifest};

    fn device(id: &str) -> DeviceInfo {
        DeviceInfo {
            platform: "android".into(),
            id: id.into(),
            name: id.into(),
            version: "Android".into(),
            booted: true,
        }
    }

    #[test]
    fn the_embedded_runner_is_the_one_scion_lock_pins() {
        let lock = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scion.lock");
        let lock = fs::read_to_string(lock).unwrap();
        for (key, bytes) in [("android_dex_sha256", RUNNER_DEX), ("android_aar_sha256", RUNNER_AAR)] {
            let pin = format!("{key} = \"{}\"", sha256_hex(bytes));
            assert!(lock.contains(&pin), "scion.lock has no `{pin}`: run scripts/build-android-runner.sh");
        }
    }

    #[test]
    fn a_project_without_a_runner_gets_an_intact_embedded_one() {
        let dir = TempDirGuard::new("runner_cache").unwrap();
        let path = materialise(dir.path(), "classes.dex", RUNNER_DEX).unwrap();
        assert!(path.starts_with(dir.path().join(sha256_hex(RUNNER_DEX))));
        fs::write(&path, b"damaged").unwrap();
        assert_eq!(materialise(dir.path(), "classes.dex", RUNNER_DEX).unwrap(), path);
        assert_eq!(fs::read(&path).unwrap(), RUNNER_DEX);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    /// A pull request can put a file into an app, and an app is built in a directory that others write to.
    #[test]
    fn a_runner_in_an_app_or_above_it_is_not_used() {
        let dir = TempDirGuard::new("planted_runner").unwrap();
        let app = dir.path().join("apps/shop");
        for planted in [&app, dir.path()] {
            let runner = planted.join("templates/android-runner");
            fs::create_dir_all(&runner).unwrap();
            fs::write(runner.join("classes.dex"), "planted").unwrap();
            fs::write(runner.join("ScionActivity.aar"), "planted").unwrap();
        }
        assert_eq!(fs::read(runner_dex(&app).unwrap()).unwrap(), RUNNER_DEX);
        assert_eq!(fs::read(runner_aar(&app).unwrap()).unwrap(), RUNNER_AAR);
        // Nor is one that lies where the framework's own would: the checkout is known by its path, and by what is in it.
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hello-lippie");
        assert_eq!(fs::read(runner_aar(&example).unwrap()).unwrap(), RUNNER_AAR);
        assert!(refuse_another_runner(&dir.path().join("templates/android-runner")).unwrap_err().contains("is not the Android runner in this scion"));
    }

    #[test]
    fn a_debug_manifest_is_debuggable_and_otherwise_the_shipped_one() {
        let opts = ShipOptions::new(ShipPlatform::Android, "demo", PathBuf::from("/nowhere"));
        let shipped = android_manifest(&opts, &[]);
        let debug = debuggable(&shipped);
        assert!(debug.contains("android:debuggable=\"true\""));
        assert_eq!(debug.replace("debuggable=\"true\"", "debuggable=\"false\""), shipped);
    }

    /// The runner's own manifest is for the reference app; every attribute the host relies on has to
    /// be in the generated one as well.
    #[test]
    fn a_shipped_manifest_has_what_the_runner_manifest_declares() {
        let runner = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../templates/android-runner/AndroidManifest.xml");
        let runner = fs::read_to_string(runner).unwrap();
        let shipped = generate_android_release_manifest(&crate::ship::AndroidReleaseSpec {
            package_id: "com.scion.hello_lippie".into(),
            app_label: "Hello Lippie".into(),
            native_lib: "hello_lippie".into(),
            version_name: "0.1.0".into(),
            version_code: 1,
        });
        let attributes = |manifest: &str| -> std::collections::BTreeSet<String> {
            manifest
                .split_whitespace()
                .filter(|word| word.starts_with("android:"))
                .map(|word| word.trim_end_matches(['>', '/']).to_string())
                .collect()
        };
        let shipped = attributes(&shipped);
        let absent: Vec<String> =
            attributes(&runner).into_iter().filter(|attribute| !shipped.contains(attribute)).collect();
        // An app names its own scheme in `[links]`.
        // Its theme has the runner's as its parent.
        assert_eq!(
            absent,
            [
                "android:name=\"android.intent.action.VIEW\"",
                "android:name=\"android.intent.category.BROWSABLE\"",
                "android:name=\"android.intent.category.DEFAULT\"",
                "android:scheme=\"scion\"",
                "android:theme=\"@android:style/Theme.DeviceDefault.Light.NoActionBar\"",
            ]
        );
    }

    #[test]
    fn a_debug_build_goes_to_the_only_device_or_the_named_one() {
        assert!(pick_device(vec![], None).unwrap_err().contains("no Android device is attached"));
        assert_eq!(pick_device(vec![device("a")], Some("")).unwrap().id, "a");
        let two = || vec![device("a"), device("b")];
        assert!(pick_device(two(), None).unwrap_err().contains("(a, b): set ANDROID_SERIAL"));
        assert_eq!(pick_device(two(), Some("b")).unwrap().id, "b");
        assert!(pick_device(two(), Some("c")).unwrap_err().contains("`c`"));
    }

    #[cfg(unix)]
    #[test]
    fn installing_and_launching_report_what_adb_reports() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDirGuard::new("adb").unwrap();
        let log = dir.path().join("log");
        let adb = |name: &str, script: &str| {
            let path = dir.path().join(name);
            fs::write(&path, format!("#!/bin/sh\necho \"$@\" >> '{}'\n{script}\n", log.display())).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let run = |adb: &Path| install_and_launch_with(adb, "s1", Path::new("a.apk"), "com.x", true);

        run(&adb("works", "exit 0")).unwrap();
        assert_eq!(
            fs::read_to_string(&log).unwrap(),
            "-s s1 install -r a.apk\n-s s1 shell am start -S -n com.x/dev.scion.runner.ScionActivity \
             --ez scion.perf_overlay true\n"
        );
        let refused = adb("refuses", "echo 'Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: x]' >&2; exit 1");
        assert!(run(&refused).unwrap_err().contains("adb -s s1 uninstall com.x"));
        let no_activity = adb("nothing", "case \"$*\" in *am*) echo 'Error: Activity class does not exist.';; esac");
        assert!(run(&no_activity).unwrap_err().contains("could not launch com.x on s1"));
    }
}
