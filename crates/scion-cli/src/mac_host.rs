//! An iOS app in a window on this Mac: the UIKit host of `scion-ios`, built for Mac Catalyst.
//!
//! It is real UIKit with real text, controls and materials, and it needs neither a Simulator runtime nor Xcode's build
//! system. It is not an iPhone: the window has the idiom of an iPad, there is no keyboard on the screen, no status bar,
//! and nothing measured here says how fast a phone is. Evidence from here is of the tier "catalyst".

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

use crate::build_cache::{BuildKind, ScionCargoRunner};
use crate::build_lock;
use crate::device::{DeviceInfo, list_ios_simulators};
use crate::plugin::discover_app_plugins;
use crate::ship::{ShipPlatform, cargo_artifact, ios_plist};
use crate::xcode::adapters::{self, Target};

/// The name of this Mac for `--device`, and its id in `scion device list`.
pub const DEVICE: &str = "mac";

/// The Rust target of a UIKit app on this Mac.
pub const TARGET: &str =
    if cfg!(target_arch = "x86_64") { "x86_64-apple-ios-macabi" } else { "aarch64-apple-ios-macabi" };

/// The window an app is shown in: the size of a phone or tablet in points, and the parts of it that its status bar and
/// home indicator take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    /// Width in points.
    pub width: f32,
    /// Height in points.
    pub height: f32,
    /// Safe area at the top.
    pub top: f32,
    /// Safe area at the bottom.
    pub bottom: f32,
}

/// The sizes that have a name. The first is the usual one.
pub const WINDOWS: [(&str, Window); 4] = [
    ("phone", Window { width: 393.0, height: 852.0, top: 59.0, bottom: 34.0 }),
    ("small", Window { width: 375.0, height: 667.0, top: 20.0, bottom: 0.0 }),
    ("large", Window { width: 430.0, height: 932.0, top: 59.0, bottom: 34.0 }),
    ("tablet", Window { width: 834.0, height: 1194.0, top: 24.0, bottom: 20.0 }),
];

impl Default for Window {
    fn default() -> Self {
        WINDOWS[0].1
    }
}

impl Window {
    /// Reads `--window`: a name of [`WINDOWS`], or `<width>x<height>`, which has no insets.
    ///
    /// # Errors
    /// When it is neither, or a size no window has.
    pub fn parse(value: &str) -> Result<Self, String> {
        if let Some((_, window)) = WINDOWS.iter().find(|(name, _)| *name == value) {
            return Ok(*window);
        }
        let size = value.split_once('x').and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?)));
        match size {
            Some((width, height)) if (200.0..=4000.0).contains(&width) && (200.0..=4000.0).contains(&height) => {
                Ok(Self { width, height, top: 0.0, bottom: 0.0 })
            }
            _ => {
                let names: Vec<&str> = WINDOWS.iter().map(|(name, _)| *name).collect();
                Err(format!("--window expects {} or <width>x<height> in points, not `{value}`", names.join(", ")))
            }
        }
    }

    /// What tells the host about it (`crates/scion-ios/src/mac.rs`).
    fn environment(self) -> [(&'static str, String); 2] {
        [
            ("SCION_MAC_WINDOW", format!("{}x{}", self.width, self.height)),
            ("SCION_MAC_INSETS", format!("{},{}", self.top, self.bottom)),
        ]
    }
}

/// The version of macOS this runs on, such as `26.2`, and nothing where it cannot be asked.
#[must_use]
pub fn macos_version() -> String {
    let version = Command::new("sw_vers").arg("-productVersion").output();
    version.map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string()).unwrap_or_default()
}

/// This Mac as a device, when it is one.
#[must_use]
pub fn device() -> Option<DeviceInfo> {
    cfg!(target_os = "macos").then(|| {
        let version = macos_version();
        DeviceInfo {
            platform: "ios".to_string(),
            id: DEVICE.to_string(),
            name: "This Mac (UIKit in a window, not an iPhone)".to_string(),
            version: format!("macOS {version}, Mac Catalyst"),
            booted: true,
        }
    })
}

/// Whether an iOS app that no device was named for is shown on this Mac: there is no Simulator it could go to, and no
/// iPhone attached.
#[must_use]
pub fn is_the_default() -> bool {
    cfg!(target_os = "macos")
        && !list_ios_simulators().iter().any(|simulator| simulator.booted)
        && crate::ios_deploy::first_devicectl_device().is_none()
}

/// What the choice of [`is_the_default`] is explained with.
pub const DEFAULT_NOTE: &str = "no Simulator is booted and no iPhone is attached: the app opens in a window on this Mac \
    (UIKit through Mac Catalyst, not an iPhone). `--device sim` asks for the Simulator";

/// Whether `target` is installed, or how to install it.
///
/// # Errors
/// When rustup says it is not. A toolchain without rustup is believed.
pub fn check_target() -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("an iOS app runs in a window on a Mac only; this is not one".to_string());
    }
    let listed = Command::new("rustup").args(["target", "list", "--installed"]).output();
    match listed {
        Ok(out) if out.status.success() && !String::from_utf8_lossy(&out.stdout).lines().any(|t| t.trim() == TARGET) => {
            Err(format!("the Rust target for iOS apps on this Mac is missing (30 MB): rustup target add {TARGET}"))
        }
        _ => Ok(()),
    }
}

/// Puts `bin`, a program of `package` for [`TARGET`], into a bundle macOS opens, with the identity, plist entries and
/// assets the app ships with, and signs it ad hoc. Every app has a bundle of its own in the cache, so two can run.
///
/// # Errors
/// When the files cannot be written or `codesign` fails.
pub fn stage(project_root: &Path, package: &str, bin: &Path) -> Result<PathBuf, String> {
    let bundle = crate::paths::scion_home().join("cache").join("mac").join(format!("{package}.app"));
    stage_as(project_root, package, bin, &bundle)
}

/// [`stage`], as `bundle`.
pub(crate) fn stage_as(project_root: &Path, package: &str, bin: &Path, bundle: &Path) -> Result<PathBuf, String> {
    let fail = |at: &Path, e: std::io::Error| format!("{}: {e}", at.display());
    if bundle.exists() {
        fs::remove_dir_all(bundle).map_err(|e| fail(bundle, e))?;
    }
    let contents = bundle.join("Contents");
    let program = contents.join("MacOS").join(package);
    fs::create_dir_all(contents.join("MacOS")).map_err(|e| fail(&contents, e))?;
    fs::create_dir_all(contents.join("Resources")).map_err(|e| fail(&contents, e))?;
    fs::copy(bin, &program).map_err(|e| fail(bin, e))?;

    let opts = crate::dev::app_options(ShipPlatform::Ios, package, project_root)?;
    let shipped = ios_plist(&opts, &discover_app_plugins(&opts.project_root, package)?);
    let plist = contents.join("Info.plist");
    fs::write(&plist, on_a_mac(&shipped)?).map_err(|e| fail(&plist, e))?;
    crate::app_assets::copy_to(project_root, &contents.join("Resources"))?;

    let signed = Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(bundle)
        .output()
        .map_err(|e| format!("failed to run codesign: {e}"))?;
    if !signed.status.success() {
        return Err(format!("ad-hoc codesign failed: {}", String::from_utf8_lossy(&signed.stderr).trim()));
    }
    Ok(bundle.to_path_buf())
}

/// The home that the program of `bundle` has when Scion starts it.
pub(crate) fn home_of(bundle: &Path) -> PathBuf {
    bundle.with_extension("home")
}

/// The program of `bundle`, to be run in `window` with a home of its own: what the container is on a phone, so that the
/// app never writes into the home of whoever runs it. The app ends with this process.
pub(crate) fn command(bundle: &Path, window: Window) -> Result<Command, String> {
    let mut command = Command::new(bundle.join("Contents").join("MacOS").join(bundle.file_stem().unwrap_or_default()));
    let home = home_of(bundle);
    fs::create_dir_all(home.join("tmp")).map_err(|e| format!("{}: {e}", home.display()))?;
    command.env("HOME", &home).env("CFFIXED_USER_HOME", &home).env("TMPDIR", home.join("tmp"));
    command.envs(window.environment()).env("SCION_MAC_TIED", "1").stdin(Stdio::null());
    Ok(command)
}

/// An `Info.plist` for a phone as one that macOS takes. What only a phone or a store reads is left out.
fn on_a_mac(shipped: &str) -> Result<String, String> {
    let fail = |e: plist::Error| format!("the Info.plist cannot be read: {e}");
    let mut info = plist::Value::from_reader_xml(shipped.as_bytes()).map_err(fail)?;
    let keys = info.as_dictionary_mut().ok_or("the Info.plist is not a dictionary")?;
    for phone_only in ["LSRequiresIPhoneOS", "MinimumOSVersion", "UIRequiredDeviceCapabilities", "DTPlatformName"] {
        keys.remove(phone_only);
    }
    keys.insert("CFBundleSupportedPlatforms".into(), plist::Value::Array(vec!["MacOSX".into()]));
    keys.insert("LSMinimumSystemVersion".into(), "13.1".into());
    // The iPad's idiom. With the Mac's own (6), UIKit draws the controls of a Mac.
    keys.insert("UIDeviceFamily".into(), plist::Value::Array(vec![2.into()]));
    let mut xml = Vec::new();
    info.to_writer_xml(&mut xml).map_err(fail)?;
    String::from_utf8(xml).map_err(|e| e.to_string())
}

/// An app that runs in a window here. It ends when this is dropped, and when this process ends in any other way.
pub struct Running {
    child: Watch,
}

/// Tells whether the app of a [`Running`] still runs.
#[derive(Clone)]
pub struct Watch(Arc<Mutex<Child>>);

impl Watch {
    fn child(&self) -> std::sync::MutexGuard<'_, Child> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether it still runs, which it does until its window is closed.
    #[must_use]
    pub fn is_running(&self) -> bool {
        matches!(self.child().try_wait(), Ok(None))
    }
}

impl Running {
    /// Starts the app of `bundle` in `window`, with `environment` besides. With `line`, each line it writes goes there;
    /// without, it writes to the terminal itself.
    ///
    /// # Errors
    /// When it cannot be started.
    pub fn start(
        bundle: &Path,
        window: Window,
        environment: &[(&str, String)],
        line: Option<fn(&str)>,
    ) -> Result<Self, String> {
        let mut command = command(bundle, window)?;
        command.envs(environment.iter().cloned());
        if line.is_some() {
            command.stdout(Stdio::piped()).stderr(Stdio::piped());
        }
        let mut child = command.spawn().map_err(|e| format!("cannot start {}: {e}", bundle.display()))?;
        if let Some(line) = line {
            let (out, err) = (child.stdout.take(), child.stderr.take());
            std::thread::spawn(move || out.into_iter().for_each(|out| pass_on(out, line)));
            std::thread::spawn(move || err.into_iter().for_each(|err| pass_on(err, line)));
        }
        Ok(Self { child: Watch(Arc::new(Mutex::new(child))) })
    }

    /// Whether the app still runs.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.child.is_running()
    }

    /// To ask from another thread.
    #[must_use]
    pub fn watch(&self) -> Watch {
        self.child.clone()
    }

    /// Waits until the window is closed. `Err` when the app ended in any other way.
    ///
    /// # Errors
    /// With what became of it.
    pub fn wait(&self) -> Result<(), String> {
        let ended = self.child.child().wait();
        match ended {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(format!("the app ended with {status}")),
            Err(e) => Err(format!("the app was lost: {e}")),
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut child = self.child.child();
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Has the app that `scion dev` shows on this Mac write a picture of its window to `out`, and the tree of its native
/// views beside it, as `.json`. The app draws it itself, so no permission to record the screen is needed.
///
/// # Errors
/// When no app is shown, or it does not answer.
pub fn screenshot(out: &Path) -> Result<String, String> {
    let apps = crate::paths::scion_home().join("cache").join("mac");
    let running = |home: &Path| {
        let pid = fs::read_to_string(home.join("tmp").join("scion-mac.pid")).ok()?;
        let alive = Command::new("ps").args(["-o", "comm=", "-p", pid.trim()]).output().ok()?;
        let program = String::from_utf8_lossy(&alive.stdout).into_owned();
        let changed = fs::metadata(home.join("tmp").join("scion-mac.pid")).and_then(|file| file.modified()).ok()?;
        program.contains(".app/Contents/MacOS/").then_some(changed)
    };
    let homes = fs::read_dir(&apps).into_iter().flatten().flatten().map(|entry| entry.path());
    // The one that was started last.
    let home = homes
        .filter_map(|home| Some((running(&home)?, home)))
        .max()
        .map(|(_, home)| home)
        .ok_or("no app is shown on this Mac: start one with `scion dev --platform ios --device mac`")?;
    let out = std::path::absolute(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let _ = fs::remove_file(&out);
    let wanted = home.join("tmp").join("scion-picture-wanted");
    fs::write(&wanted, out.display().to_string()).map_err(|e| format!("{}: {e}", wanted.display()))?;
    for _ in 0..100 {
        if out.is_file() {
            return Ok(out.display().to_string());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let _ = fs::remove_file(&wanted);
    Err(format!("the app of {} did not answer in ten seconds", home.display()))
}

fn pass_on(from: impl std::io::Read, line: fn(&str)) {
    for text in BufReader::new(from).lines() {
        let Ok(text) = text else { return };
        line(&text);
    }
}

/// `scion dev --once` on this Mac: builds the app, opens it and stays until its window is closed or Ctrl-C.
pub(crate) fn dev_once(
    project_root: &Path,
    package: &str,
    window: Window,
    environment: &[(&str, String)],
) -> Result<(), String> {
    check_target()?;
    let adapters = adapters::prepare("scion dev", project_root, package, Target::new(TARGET, false))?;
    let runner = ScionCargoRunner::detect(BuildKind::Cross, project_root);
    let target_dir = runner.target_dir();
    let _ = fs::create_dir_all(target_dir);
    let bundle = {
        let _lock = build_lock::hold(project_root, Some(target_dir), "scion dev")?;
        let mut cmd = runner.command();
        cmd.args([adapters.verb(), "--target", TARGET, "-p", package]).current_dir(project_root);
        adapters.finish(&mut cmd, package);
        let bin = cargo_artifact(&mut cmd, package, None, "the iOS build for this Mac failed")?;
        stage(project_root, package, &bin)?
    };
    println!("[scion dev] app: {}", bundle.display());
    let app = Running::start(&bundle, window, environment, None)?;
    println!("[scion dev] running {package} in a window on this Mac; close it or press Ctrl-C to end");
    app.wait()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_has_a_name_or_a_size() {
        assert_eq!(Window::parse("phone"), Ok(Window::default()));
        assert_eq!(Window::parse("tablet").map(|w| (w.width, w.height)), Ok((834.0, 1194.0)));
        assert_eq!(Window::parse("400x700"), Ok(Window { width: 400.0, height: 700.0, top: 0.0, bottom: 0.0 }));
        for wrong in ["watch", "400", "0x0", "400x", "NaNx800"] {
            assert!(Window::parse(wrong).unwrap_err().contains("phone, small, large, tablet"), "{wrong}");
        }
        assert_eq!(Window::default().environment()[0].1, "393x852");
    }

    #[test]
    fn the_plist_of_a_phone_becomes_one_of_a_mac() {
        let spec = crate::ship::IosBundleSpec {
            executable: "shop".into(),
            app_name: "Shop".into(),
            bundle_id: "com.example.shop".into(),
            short_version: "1.0".into(),
            build_version: "1".into(),
            min_ios_version: "15.0".into(),
        };
        let mac = on_a_mac(&crate::ship::generate_ios_release_plist(&spec)).unwrap();
        let info = plist::Value::from_reader_xml(mac.as_bytes()).unwrap();
        let info = info.as_dictionary().unwrap();
        assert_eq!(info["CFBundleIdentifier"].as_string(), Some("com.example.shop"));
        assert_eq!(info["CFBundleExecutable"].as_string(), Some("shop"));
        assert_eq!(info["CFBundleSupportedPlatforms"], plist::Value::Array(vec!["MacOSX".into()]));
        assert!(info.contains_key("UIApplicationSceneManifest"));
        assert!(!info.contains_key("MinimumOSVersion") && !info.contains_key("LSRequiresIPhoneOS"));
    }
}
