//! `scion dev`: Flutter-style interactive hot reload against a running debug app.
//!
//! The app runs on the device (Simulator, USB / LAN iPhone, Android) with the `hot-reload`
//! feature, which keeps its `DevTools` server on port 9339 listening for `scion dev`. Rust edits
//! rebuild a thin `wasm32-unknown-unknown` guest of the app and push it over that socket:
//!
//! - `r` hot reload: state, routes and scroll offsets survive; views are patched in place.
//! - `R` hot restart: all state resets, the app runs from `main()` again.
//! - `p` perf HUD, `d` `DevTools` dashboard, `c` clear, `q` / `Ctrl+C` quit.
//!
//! Saving a `.rs` file reloads automatically; saving design tokens (`*.tokens.json`,
//! `tokens/*.json`) or shaders (`*.metal`, `*.agsl`) patches them live with no Rust compile.
//! Build errors and reload traps show in a dismissible banner on the device; the next clean
//! build clears it.

use std::collections::BTreeMap;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use scion_core::hot::protocol::{DiagnosticKind, HotDiagnostic, HotMessage, ShaderLang, ShaderSource};

use crate::android_package;
use crate::build_cache::{BuildKind, ScionCargoRunner};
use crate::build_lock;
use crate::devtools::{self, Client};
use crate::lockfile;
use crate::mac_host;
use crate::ship::ShipPlatform;

/// Quiet period that ends a burst of file events (an editor's save-rename-chmod dance).
pub const DEBOUNCE: Duration = Duration::from_millis(120);
/// How long `scion dev` waits for the device to apply a message.
const APPLY_TIMEOUT: Duration = Duration::from_secs(120);

/// Where the app runs.
#[derive(Clone, Debug, PartialEq)]
pub enum Device {
    /// The booted iOS Simulator (shares the Mac's loopback).
    Simulator,
    /// A window on this Mac, which shares its loopback too.
    Mac(mac_host::Window),
    /// A USB iPhone, reached through `iproxy`.
    IosUsb,
    /// An Android device or emulator, reached through `adb forward`.
    Android,
    /// A device on the LAN (`--host <ip>[:port]`); needs a pairing token.
    Host(String, u16),
}

impl Device {
    /// Parses `--device` / `--host` values.
    ///
    /// # Errors
    /// An unknown device name or a bad port.
    pub fn parse(value: &str, port: u16) -> Result<Self, String> {
        Ok(match value {
            "sim" | "simulator" => Self::Simulator,
            mac_host::DEVICE => Self::Mac(mac_host::Window::default()),
            "ios" | "iphone" => Self::IosUsb,
            "android" => Self::Android,
            host => {
                let (name, port) = match host.rsplit_once(':') {
                    Some((name, p)) if !name.is_empty() && !name.ends_with(':') => {
                        (name.to_string(), p.parse().map_err(|_| format!("bad port in `{host}`"))?)
                    }
                    _ => (host.to_string(), port),
                };
                if name.is_empty() {
                    return Err("expected --device sim|mac|ios|android|<host:port>".into());
                }
                Self::Host(name, port)
            }
        })
    }
}

/// `scion dev` options.
#[derive(Clone)]
pub struct HotDevOptions {
    /// App package.
    pub package: String,
    /// Project (or workspace) root.
    pub project_root: PathBuf,
    /// Target device.
    pub device: Device,
    /// `DevTools` port on the device.
    pub port: u16,
    /// Pairing token for LAN devices (`SCION_DEV_TOKEN`).
    pub token: Option<String>,
    /// Skip the file watcher.
    pub no_watch: bool,
    /// Do not build, install and launch the native app first.
    pub no_install: bool,
    /// A package that already exports `scion_init` to use as the guest, instead of generating one.
    pub guest: Option<String>,
    /// The app's root builder, `fn(&mut Runtime)`, as a path in the app crate.
    pub entry: String,
    /// Scripted keys (`rR`): run them in order, then exit. No raw mode, no watcher.
    pub keys: Option<String>,
}

/// Without the pairing token: whoever has it can drive the app on the device.
impl std::fmt::Debug for HotDevOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HotDevOptions")
            .field("package", &self.package)
            .field("project_root", &self.project_root)
            .field("device", &self.device)
            .field("port", &self.port)
            .field("token", &self.token.as_ref().map(|_| scion_core::REDACTION_PLACEHOLDER))
            .field("no_watch", &self.no_watch)
            .field("no_install", &self.no_install)
            .field("guest", &self.guest)
            .field("entry", &self.entry)
            .field("keys", &self.keys)
            .finish()
    }
}

/// What a changed file asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    /// Rebuild the guest and hot reload.
    Reload,
    /// Patch design tokens (no Rust compile).
    Tokens,
    /// Patch a shader (no Rust compile).
    Shader(ShaderLang),
    /// Not something `scion dev` reacts to.
    Ignore,
}

/// Routes an edited file: Rust and manifests reload, token files and shaders patch live.
#[must_use]
pub fn classify(path: &Path) -> ChangeKind {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let in_dir = |dir: &str| path.components().any(|c| c.as_os_str() == dir);
    if name.starts_with('.') || name.ends_with('~') || name.ends_with(".swp") || in_dir("target") || in_dir(".git") {
        return ChangeKind::Ignore;
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some("rs") => ChangeKind::Reload,
        Some("metal") => ChangeKind::Shader(ShaderLang::Metal),
        Some("agsl") => ChangeKind::Shader(ShaderLang::Agsl),
        Some("json") if name.ends_with(".tokens.json") || in_dir("tokens") => ChangeKind::Tokens,
        Some("toml") if name == "Cargo.toml" || name == "scion.toml" => ChangeKind::Reload,
        Some("png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "ttf" | "otf") if in_dir("assets") => ChangeKind::Reload,
        _ => ChangeKind::Ignore,
    }
}

/// Reads a flat (or one-level grouped) JSON token file into `(name, value)` pairs.
///
/// # Errors
/// Unreadable JSON, or a value that is neither a string nor a number.
pub fn read_tokens(text: &str) -> Result<Vec<(String, String)>, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?;
    let object = value.as_object().ok_or("a token file is a JSON object of name -> value")?;
    let mut out = Vec::new();
    let mut put = |name: &str, value: &serde_json::Value| -> Result<(), String> {
        let text = match value {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            other => return Err(format!("token `{name}`: expected a string or number, got {other}")),
        };
        out.push((name.to_string(), text));
        Ok(())
    };
    for (name, value) in object {
        match value.as_object() {
            Some(group) => {
                for (inner, value) in group {
                    put(inner, value)?;
                }
            }
            None => put(name, value)?,
        }
    }
    Ok(out)
}

/// Checks every token against `scion_ui::Theme`, so a typo is reported here, not ignored.
///
/// # Errors
/// The first unknown token or unparsable value.
pub fn validate_tokens(tokens: &[(String, String)]) -> Result<(), String> {
    let mut theme = scion_ui::theme::Theme::light();
    tokens.iter().try_for_each(|(name, value)| theme.set_token(name, value))
}

/// The guest module and the first error of a `cargo build --message-format=json`.
#[derive(Debug, Default)]
pub struct CargoOutcome {
    /// `.wasm` (or binary) artifact of the target crate.
    pub artifact: Option<PathBuf>,
    /// First error, located.
    pub error: Option<HotDiagnostic>,
    /// Its `rendered` text (with colors), for the terminal.
    pub rendered: Option<String>,
}

/// Parses `cargo --message-format=json*` output: the last artifact named `target` (with
/// `extension`, or its executable) and the first `error`-level compiler message.
#[must_use]
pub fn parse_cargo_messages(stdout: &str, target: &str, extension: Option<&str>) -> CargoOutcome {
    let mut out = CargoOutcome::default();
    for line in stdout.lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        match message["reason"].as_str() {
            Some("compiler-artifact") if message["target"]["name"].as_str().is_some_and(|n| n.replace('-', "_") == target.replace('-', "_")) => {
                let files = message["filenames"].as_array().cloned().unwrap_or_default();
                let found = match extension {
                    Some(ext) => files.iter().filter_map(|f| f.as_str()).find(|f| f.ends_with(ext)).map(PathBuf::from),
                    None => message["executable"].as_str().map(PathBuf::from),
                };
                if found.is_some() {
                    out.artifact = found;
                }
            }
            Some("compiler-message") if out.error.is_none() && message["message"]["level"] == "error" => {
                let msg = &message["message"];
                let spans = msg["spans"].as_array().cloned().unwrap_or_default();
                let primary = spans.iter().find(|s| s["is_primary"] == true).or_else(|| spans.first());
                let num = |v: &serde_json::Value| u32::try_from(v.as_u64().unwrap_or(0)).unwrap_or(0);
                out.error = Some(HotDiagnostic {
                    kind: DiagnosticKind::Build,
                    file: primary.and_then(|s| s["file_name"].as_str()).unwrap_or("").to_string(),
                    line: primary.map_or(0, |s| num(&s["line_start"])),
                    column: primary.map_or(0, |s| num(&s["column_start"])),
                    message: msg["message"].as_str().unwrap_or("build failed").to_string(),
                });
                out.rendered = msg["rendered"].as_str().map(str::to_string);
            }
            _ => {}
        }
    }
    out
}

/// One line per reload: `Hot reloaded in 640ms (compile 590ms · transfer 12ms · apply 38ms ·
/// preserved 14 signals)`.
#[must_use]
pub fn timing_line(verb: &str, total: Duration, compile: Option<Duration>, transfer: Duration, apply_us: u64, preserved: Option<u32>) -> String {
    let ms = |d: Duration| d.as_millis();
    let mut parts = Vec::new();
    if let Some(compile) = compile {
        parts.push(format!("compile {}ms", ms(compile)));
    }
    parts.push(format!("transfer {}ms", ms(transfer)));
    parts.push(format!("apply {}ms", apply_us.div_ceil(1000)));
    if let Some(n) = preserved {
        parts.push(format!("preserved {n} signal{}", if n == 1 { "" } else { "s" }));
    }
    format!("{verb} in {}ms ({})", ms(total), parts.join(" \u{b7} "))
}

/// A Cargo package of the project (from `cargo metadata`).
#[derive(Clone, Debug)]
struct Package {
    dir: PathBuf,
    /// The names the package has for its direct dependencies.
    deps: Vec<String>,
    /// Whether it has a feature `hot-reload` of its own, as `scion new` writes it.
    has_hot_reload: bool,
}

/// What `scion dev` needs to know about the project.
#[derive(Clone, Debug)]
pub struct Project {
    root: PathBuf,
    /// The directory whose `scion.toml` and assets the app has: that of its package, which is not always that of the workspace.
    described: PathBuf,
    app: Package,
    /// `path = ...` or `version = ...` for `scion-wasm-abi` in the generated guest.
    abi_source: String,
    /// The lockfiles that the generated guest is built from: the project's, and that of the Scion checkout it uses.
    locks: Vec<PathBuf>,
    /// Source directories to watch: the app and its local path dependencies.
    watch: Vec<PathBuf>,
}

impl Project {
    /// Reads the project with `cargo metadata`.
    ///
    /// # Errors
    /// When `cargo metadata` fails or `package` is not in the project.
    pub fn load(root: &Path, package: &str) -> Result<Self, String> {
        // The platform of the guest. Without one Cargo wants the sources of every platform, downloads crates
        // that no build here uses, and fails without a network.
        let mut cmd = lockfile::cargo();
        cmd.args(["metadata", "--format-version", "1", "--filter-platform", "wasm32-unknown-unknown"]).current_dir(root);
        let out = run_cargo(&mut cmd, Command::output).map_err(|e| format!("cargo metadata: {e}"))?;
        if lockfile::is_stale(&String::from_utf8_lossy(&out.stderr)) {
            return Err(lockfile::refusal(root));
        }
        if !out.status.success() {
            return Err(format!("cargo metadata failed:\n{}", String::from_utf8_lossy(&out.stderr)));
        }
        let meta: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
        let packages = meta["packages"].as_array().cloned().unwrap_or_default();
        let by_name = |name: &str| packages.iter().find(|p| p["name"] == name);
        let dir_of = |p: &serde_json::Value| PathBuf::from(p["manifest_path"].as_str().unwrap_or("")).parent().map(Path::to_path_buf).unwrap_or_default();
        let app = by_name(package).ok_or_else(|| format!("package `{package}` is not in {}", root.display()))?;
        // Normal dependencies only: a dev-dependency is not part of the app.
        let deps: Vec<String> = app["dependencies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|d| d["kind"].is_null())
            .filter_map(|d| d["rename"].as_str().or(d["name"].as_str()).map(str::to_string))
            .collect();
        // A path checkout of Scion has `scion-wasm-abi` next to `scion-core`; a registry one has
        // the same version.
        let abi_source = match by_name("scion-wasm-abi").or_else(|| by_name("scion-core")) {
            Some(p) if p["source"].is_null() => {
                let dir = if p["name"] == "scion-wasm-abi" { dir_of(p) } else { dir_of(p).with_file_name("scion-wasm-abi") };
                format!("path = {:?}", dir.display().to_string())
            }
            Some(p) => format!("version = \"={}\"", p["version"].as_str().unwrap_or("*")),
            None => return Err(format!("`{package}` does not depend on Scion")),
        };
        let workspace = PathBuf::from(meta["workspace_root"].as_str().unwrap_or(&root.display().to_string()));
        let mut locks = vec![workspace.join("Cargo.lock")];
        let core = by_name("scion-core").filter(|p| p["source"].is_null());
        locks.extend(core.and_then(|p| Some(dir_of(p).ancestors().nth(2)?.join("Cargo.lock"))));
        // Local path dependencies (no registry source) are watched too: edits to a shared crate
        // reload like edits to the app.
        let mut watch: Vec<PathBuf> = packages
            .iter()
            .filter(|p| p["source"].is_null())
            .map(|p| dir_of(p).join("src"))
            .filter(|d| d.is_dir())
            .collect();
        let described = crate::dev::directory_of(package, root)?;
        for dir in [root, described.as_path()] {
            let extras = ["scion.toml", "shaders", "tokens", "assets"].map(|extra| dir.join(extra));
            watch.extend(extras.into_iter().filter(|path| path.exists()));
        }
        watch.sort();
        watch.dedup();
        Ok(Self {
            root: workspace,
            described,
            app: Package { dir: dir_of(app), deps, has_hot_reload: app["features"].get("hot-reload").is_some() },
            abi_source,
            locks,
            watch,
        })
    }

    /// The feature that the native app is built with: its own, or that of its UI crate. What its own brings is in its
    /// lockfile, and what the other brings may not be.
    fn hot_feature(&self) -> Option<String> {
        if self.app.has_hot_reload {
            return Some("hot-reload".to_string());
        }
        ["scion-framework", "scion", "scion-ui"]
            .into_iter()
            .find(|d| self.app.deps.iter().any(|x| x == d))
            .map(|d| format!("{d}/hot-reload"))
    }
}

/// The generated thin guest crate: `export_guest_app!(app::<entry>)`.
#[must_use]
pub fn guest_manifest(package: &str, app_dir: &Path, abi_source: &str) -> String {
    format!(
        r#"# Generated by `scion dev`: the app as a `wasm32-unknown-unknown` hot-reload guest.
[package]
name = "{package}-scion-dev-guest"
version = "0.0.0"
edition = "2024"
publish = false

[lib]
crate-type = ["cdylib"]
path = "lib.rs"

[dependencies]
app = {{ package = "{package}", path = {app:?} }}
scion-wasm-abi = {{ {abi_source}, features = ["guest-exports"] }}

[workspace]

[profile.dev]
opt-level = 1
debug = false
"#,
        app = app_dir.display().to_string()
    )
}

/// Builds the guest module.
struct GuestBuilder {
    manifest: PathBuf,
    crate_name: String,
    /// The lockfiles a generated crate (its own workspace) is built from. None for a package of the project.
    locks: Vec<PathBuf>,
    /// What they said when the crate got its versions, once it has them.
    fitted: std::cell::RefCell<Option<String>>,
}

impl GuestBuilder {
    fn new(project: &Project, opts: &HotDevOptions) -> Result<Self, String> {
        if let Some(guest) = &opts.guest {
            return Ok(Self { manifest: project.root.join("Cargo.toml"), crate_name: guest.clone(), locks: Vec::new(), fitted: Default::default() });
        }
        let digest = scion_ota::sha256_hex(project.app.dir.display().to_string().as_bytes());
        let dir = crate::paths::scion_home().join("cache").join("dev-guest").join(format!("{}-{}", opts.package, &digest[..10]));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let write_if_changed = |name: &str, text: &str| -> Result<(), String> {
            let path = dir.join(name);
            if std::fs::read_to_string(&path).ok().as_deref() != Some(text) {
                std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            Ok(())
        };
        write_if_changed("Cargo.toml", &guest_manifest(&opts.package, &project.app.dir, &project.abi_source))?;
        write_if_changed("lib.rs", &format!("//! Generated by `scion dev`.\nscion_wasm_abi::export_guest_app!(app::{});\n", opts.entry))?;
        let builder = Self {
            manifest: dir.join("Cargo.toml"),
            crate_name: format!("{}-scion-dev-guest", opts.package),
            locks: project.locks.clone(),
            fitted: Default::default(),
        };
        builder.fit()?;
        Ok(builder)
    }

    /// Gives the generated crate the versions of the project, again whenever the project's change.
    fn fit(&self) -> Result<(), String> {
        let now: String = self.locks.iter().filter_map(|lock| std::fs::read_to_string(lock).ok()).collect();
        if self.locks.is_empty() || self.fitted.borrow().as_ref() == Some(&now) {
            return Ok(());
        }
        let locks: Vec<&Path> = self.locks.iter().map(PathBuf::as_path).collect();
        lockfile::fit(self.manifest.parent().unwrap_or(Path::new(".")), &locks)?;
        *self.fitted.borrow_mut() = Some(now);
        Ok(())
    }

    /// Compiles the guest; `Ok` holds the module, `Err` the first error.
    fn build(&self) -> Result<Vec<u8>, (HotDiagnostic, String)> {
        let failed = |text: String| (HotDiagnostic::new(DiagnosticKind::Build, text), String::new());
        self.fit().map_err(failed)?;
        // The generated crate is Scion's own, and builds beside itself. Another is the project's.
        let runner = self.locks.is_empty().then(|| ScionCargoRunner::detect(BuildKind::Wasm, self.manifest.parent().unwrap_or(Path::new("."))));
        let mut cmd = runner.as_ref().map_or_else(lockfile::cargo, ScionCargoRunner::command);
        cmd.arg("build").arg("--manifest-path").arg(&self.manifest).args(["--lib", "--target", "wasm32-unknown-unknown", "--message-format=json-diagnostic-rendered-ansi"]);
        cmd.current_dir(self.manifest.parent().unwrap_or(Path::new(".")));
        if self.locks.is_empty() {
            cmd.args(["-p", &self.crate_name]);
            // As the generated guest's own profile: no DWARF (a debug guest is ~15x larger and
            // every byte crosses the socket) and light optimization (it runs interpreted).
            cmd.env("CARGO_PROFILE_DEV_DEBUG", "false").env("CARGO_PROFILE_DEV_OPT_LEVEL", "1");
        }
        let project = self.manifest.parent().unwrap_or(Path::new("."));
        let _lock = build_lock::hold(project, None, "scion dev").map_err(|e| failed(e.to_string()))?;
        let output = run_cargo(&mut cmd, build_lock::output).map_err(|e| failed(format!("could not run cargo: {e}")))?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let target = self.crate_name.replace('-', "_");
        let parsed = parse_cargo_messages(&stdout, &target, Some(".wasm"));
        if lockfile::is_stale(&String::from_utf8_lossy(&output.stderr)) {
            return Err(failed(lockfile::refusal(self.locks.first().and_then(|lock| lock.parent()).unwrap_or(project))));
        }
        if !output.status.success() || parsed.artifact.is_none() {
            let diag = parsed.error.unwrap_or_else(|| {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let last = stderr.lines().rev().find(|l| l.contains("error")).unwrap_or("guest build failed");
                HotDiagnostic::new(DiagnosticKind::Build, last.trim())
            });
            let rendered = parsed.rendered.unwrap_or_else(|| String::from_utf8_lossy(&output.stderr).into_owned());
            return Err((diag, rendered));
        }
        let path = parsed.artifact.unwrap_or_default();
        std::fs::read(&path).map_err(|e| failed(format!("{}: {e}", path.display())))
    }
}

/// Whether Cargo failed for want of a network: it could not reach the registry. Everything a session
/// needs is in the local registry once it has been built with a network, and `--offline` makes Cargo
/// use that; a fresh app without a lockfile resolves from it too.
fn needs_offline(stderr: &str) -> bool {
    ["unable to update registry", "Couldn't connect to server", "failed to get successful HTTP response", "spurious network error"]
        .iter()
        .any(|needle| stderr.contains(needle))
}

/// Runs `cmd`, and once more with `--offline` when the first run failed for want of a network.
fn run_cargo(cmd: &mut Command, run: fn(&mut Command) -> std::io::Result<std::process::Output>) -> std::io::Result<std::process::Output> {
    let first = run(cmd)?;
    if first.status.success() || !needs_offline(&String::from_utf8_lossy(&first.stderr)) {
        return Ok(first);
    }
    say("No network: Cargo works from the local registry (--offline).");
    cmd.arg("--offline");
    run(cmd)
}

/// Terminal raw mode for single-keystroke controls, restored on drop and on panic.
struct RawMode;

impl RawMode {
    fn enable() -> Option<Self> {
        crossterm::terminal::enable_raw_mode().ok()?;
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = crossterm::terminal::disable_raw_mode();
            previous(info);
        }));
        Some(Self)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

/// Prints a line that reads correctly in raw mode (which does not translate `\n`).
fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    for l in line.split('\n') {
        let _ = write!(out, "{l}\r\n");
    }
    let _ = out.flush();
}

enum Input {
    Key(char),
    Quit,
    Files(Vec<PathBuf>),
}

/// Forwards keystrokes (raw mode) to `tx`.
fn spawn_keys(tx: Sender<Input>) {
    use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, read};
    std::thread::spawn(move || {
        while let Ok(event) = read() {
            let Event::Key(key) = event else { continue };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            let input = match key.code {
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => Input::Quit,
                KeyCode::Char(c) => Input::Key(c),
                KeyCode::Esc => Input::Quit,
                _ => continue,
            };
            if tx.send(input).is_err() {
                break;
            }
        }
    });
}

/// Ends the session when the window on this Mac is closed.
fn spawn_end_of_app(app: mac_host::Watch, tx: Sender<Input>) {
    std::thread::spawn(move || {
        while app.is_running() {
            std::thread::sleep(Duration::from_millis(250));
        }
        say("The app was closed.");
        let _ = tx.send(Input::Quit);
    });
}

/// Collects file events and forwards each burst once it has been quiet for [`DEBOUNCE`].
fn spawn_watcher(paths: &[PathBuf], tx: Sender<Input>) -> Result<notify::RecommendedWatcher, String> {
    use notify::Watcher;
    let (raw_tx, raw_rx) = mpsc::channel::<PathBuf>();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event
            && !event.kind.is_access()
        {
            for path in event.paths {
                let _ = raw_tx.send(path);
            }
        }
    })
    .map_err(|e| format!("file watcher: {e}"))?;
    for path in paths {
        let mode = if path.is_dir() { notify::RecursiveMode::Recursive } else { notify::RecursiveMode::NonRecursive };
        watcher.watch(path, mode).map_err(|e| format!("watch {}: {e}", path.display()))?;
    }
    std::thread::spawn(move || {
        while let Ok(first) = raw_rx.recv() {
            let mut batch = vec![first];
            loop {
                match raw_rx.recv_timeout(DEBOUNCE) {
                    Ok(path) => batch.push(path),
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            batch.sort();
            batch.dedup();
            if tx.send(Input::Files(batch)).is_err() {
                return;
            }
        }
    });
    Ok(watcher)
}

/// The device's answer to one message.
#[derive(Debug, Default)]
struct DeviceResult {
    ok: bool,
    apply_us: u64,
    preserved: u32,
    defaulted: u32,
    reused: u64,
    created: u64,
    destroyed: u64,
    warnings: Vec<String>,
    error: Option<String>,
}

/// A connected session.
struct Session {
    client: Client,
    opts: HotDevOptions,
    guest: GuestBuilder,
    build_id: u64,
    dashboard: bool,
    failed: bool,
    /// Failures whose knowledge was shown already; the same failure again says only the id.
    explained: std::collections::BTreeSet<String>,
}

impl Session {
    /// Names what `scion diagnose` makes of a failed build and the knowledge for it, once.
    fn explain(&mut self, rendered: &str) {
        let found = crate::diagnose::retrieve(rendered, Some(&self.opts.project_root));
        for d in &found.report.diagnoses {
            if d.id == "unknown" {
                continue;
            }
            let key = crate::incidents::fingerprint(d);
            if self.explained.insert(key) {
                say(&format!("  {} ({}): {}", d.id, serde_json::to_value(d.status).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(), d.remediation));
            } else {
                say(&format!("  {} (seen before in this session)", d.id));
            }
        }
        let shown: Vec<String> = found.knowledge.iter().map(|c| c.id.clone()).filter(|id| self.explained.insert(format!("card:{id}"))).collect();
        let cards: Vec<_> = found.knowledge.into_iter().filter(|c| shown.contains(&c.id)).collect();
        if !cards.is_empty() {
            for line in crate::knowledge::render_cards(&cards).lines() {
                say(line);
            }
        }
    }
}

impl Session {
    fn next_build_id(&mut self) -> u64 {
        self.build_id += 1;
        self.build_id
    }

    /// Sends `message` and waits for its `hot_result`.
    fn send(&mut self, message: &HotMessage) -> Result<(Duration, DeviceResult), String> {
        let started = Instant::now();
        self.client.send_binary(&message.encode()).map_err(|e| format!("device connection lost ({e}); is the app still running?"))?;
        let transfer = started.elapsed();
        let deadline = Instant::now() + APPLY_TIMEOUT;
        loop {
            let left = deadline.checked_duration_since(Instant::now()).ok_or("the device did not answer in time")?;
            let text = self.client.next_of("hot_result", left).ok_or("the device did not answer in time")?;
            let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            if value["build_id"].as_u64() != Some(message.build_id()) {
                continue;
            }
            let error = value["error"].as_object().map(|e| {
                let at = match (e.get("file").and_then(|v| v.as_str()), e.get("line").and_then(serde_json::Value::as_u64)) {
                    (Some(f), Some(l)) if !f.is_empty() && l > 0 => format!("{f}:{l}: "),
                    _ => String::new(),
                };
                format!("{at}{}", e.get("message").and_then(|v| v.as_str()).unwrap_or(""))
            });
            let num = |k: &str| value[k].as_u64().unwrap_or(0);
            return Ok((transfer, DeviceResult {
                ok: value["ok"] == true,
                apply_us: num("apply_us"),
                preserved: u32::try_from(num("preserved")).unwrap_or(0),
                defaulted: u32::try_from(num("defaulted")).unwrap_or(0),
                reused: num("reused"),
                created: num("created"),
                destroyed: num("destroyed"),
                warnings: value["warnings"].as_array().into_iter().flatten().filter_map(|w| w.as_str().map(str::to_string)).collect(),
                error,
            }));
        }
    }

    /// `r` / `R`: rebuild the guest and push it.
    fn reload(&mut self, preserve: bool) {
        let (verb, failed_verb) = if preserve { ("Hot reloaded", "Hot reload") } else { ("Hot restarted", "Hot restart") };
        say(&format!("{} ...", if preserve { "Reloading" } else { "Restarting" }));
        let started = Instant::now();
        let wasm = match self.guest.build() {
            Ok(wasm) => wasm,
            Err((diag, rendered)) => {
                self.failed = true;
                say(rendered.trim_end());
                say(&format!("\u{2717} {failed_verb} skipped: {diag}"));
                self.explain(&rendered);
                let build_id = self.next_build_id();
                let _ = self.send(&HotMessage::BuildError { build_id, diagnostic: diag });
                return;
            }
        };
        let compile = started.elapsed();
        let build_id = self.next_build_id();
        let message = if preserve { HotMessage::ReloadWasm { build_id, wasm } } else { HotMessage::RestartWasm { build_id, wasm } };
        match self.send(&message) {
            Ok((transfer, result)) if result.ok => {
                say(&format!(
                    "\u{2713} {}",
                    timing_line(verb, started.elapsed(), Some(compile), transfer, result.apply_us, preserve.then_some(result.preserved))
                ));
                say(&format!(
                    "  views: {} kept, {} created, {} removed{}",
                    result.reused,
                    result.created,
                    result.destroyed,
                    if result.defaulted > 0 { format!(" \u{b7} {} reset to initial value", result.defaulted) } else { String::new() }
                ));
                for warning in &result.warnings {
                    say(&format!("  \u{26a0} {warning}"));
                }
            }
            Ok((_, result)) => {
                self.failed = true;
                say(&format!("\u{2717} {failed_verb} failed: {}", result.error.unwrap_or_default()));
                say("  The previous code is still running.");
            }
            Err(e) => {
                self.failed = true;
                say(&format!("\u{2717} {failed_verb} failed: {e}"));
            }
        }
    }

    /// Token / shader edits: patch them with no Rust compile.
    fn patch_assets(&mut self, files: &[PathBuf]) {
        let started = Instant::now();
        let mut tokens = BTreeMap::new();
        let mut shaders = Vec::new();
        for file in files {
            let Ok(text) = std::fs::read_to_string(file) else { continue };
            match classify(file) {
                ChangeKind::Tokens => match read_tokens(&text).and_then(|t| validate_tokens(&t).map(|()| t)) {
                    Ok(list) => tokens.extend(list),
                    Err(message) => {
                        self.failed = true;
                        let diag = HotDiagnostic { kind: DiagnosticKind::Token, file: file.display().to_string(), line: 0, column: 0, message };
                        say(&format!("\u{2717} {diag}"));
                        let build_id = self.next_build_id();
                        let _ = self.send(&HotMessage::BuildError { build_id, diagnostic: diag });
                        return;
                    }
                },
                ChangeKind::Shader(lang) => shaders.push(ShaderSource {
                    lang,
                    name: file.file_stem().and_then(|s| s.to_str()).unwrap_or("shader").to_string(),
                    source: text,
                }),
                _ => {}
            }
        }
        if tokens.is_empty() && shaders.is_empty() {
            return;
        }
        let (n_tokens, n_shaders) = (tokens.len(), shaders.len());
        let build_id = self.next_build_id();
        match self.send(&HotMessage::PatchAssets { build_id, tokens: tokens.into_iter().collect(), shaders }) {
            Ok((transfer, result)) if result.ok => {
                let what = match (n_tokens, n_shaders) {
                    (0, s) => format!("{s} shader{}", if s == 1 { "" } else { "s" }),
                    (t, 0) => format!("{t} token{}", if t == 1 { "" } else { "s" }),
                    (t, s) => format!("{t} tokens, {s} shaders"),
                };
                say(&format!("\u{2713} {} \u{2014} {what}", timing_line("Patched", started.elapsed(), None, transfer, result.apply_us, None)));
                for warning in &result.warnings {
                    say(&format!("  \u{26a0} {warning}"));
                }
            }
            Ok((_, result)) => {
                self.failed = true;
                say(&format!("\u{2717} Patch failed: {}", result.error.unwrap_or_default()));
            }
            Err(e) => {
                self.failed = true;
                say(&format!("\u{2717} Patch failed: {e}"));
            }
        }
    }

    /// Runs one keystroke; `false` quits.
    fn key(&mut self, key: char) -> bool {
        match key {
            'r' => self.reload(true),
            'R' => self.reload(false),
            'p' => match self.client.send("{\"cmd\":\"overlay_toggle\"}") {
                Ok(()) => say("Perf HUD toggled."),
                Err(e) => say(&format!("\u{2717} {e}")),
            },
            'd' => self.open_dashboard(),
            'c' => {
                let _ = crossterm::execute!(std::io::stdout(), crossterm::terminal::Clear(crossterm::terminal::ClearType::All), crossterm::cursor::MoveTo(0, 0));
            }
            'q' => return false,
            'h' | '?' => say(HELP),
            _ => {}
        }
        true
    }

    fn open_dashboard(&mut self) {
        let device_port = self.opts.port;
        if !self.dashboard {
            self.dashboard = true;
            std::thread::spawn(move || {
                let _ = devtools::serve_dashboard(devtools::HTTP_PORT, device_port);
            });
        }
        let url = format!("http://127.0.0.1:{}/", devtools::HTTP_PORT);
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        let _ = Command::new(opener).arg(&url).status();
        say(&format!("DevTools dashboard: {url}"));
    }

    /// Edited files, routed by kind.
    fn files(&mut self, files: &[PathBuf]) {
        let kinds: Vec<ChangeKind> = files.iter().map(|f| classify(f)).collect();
        let assets: Vec<PathBuf> = files.iter().zip(&kinds).filter(|(_, k)| matches!(k, ChangeKind::Tokens | ChangeKind::Shader(_))).map(|(f, _)| f.clone()).collect();
        if !assets.is_empty() {
            self.patch_assets(&assets);
        }
        if kinds.contains(&ChangeKind::Reload) {
            let shown: Vec<String> = files.iter().filter(|f| classify(f) == ChangeKind::Reload).filter_map(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).take(3).collect();
            say(&format!("Changed: {}", shown.join(", ")));
            self.reload(true);
        }
    }
}

const HELP: &str = "  r  hot reload (keep state)    R  hot restart (reset state)\n  p  toggle perf HUD            d  open DevTools dashboard\n  c  clear                      q  quit";

/// Connects to the device, retrying while the app starts.
fn connect(opts: &HotDevOptions, app: Option<&mac_host::Running>) -> Result<Client, String> {
    let (host, port) = match &opts.device {
        Device::Host(host, port) => (host.clone(), *port),
        _ => ("127.0.0.1".to_string(), opts.port),
    };
    let path = opts.token.as_deref().map_or_else(|| "/".to_string(), |t| format!("/?token={t}"));
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match Client::connect_to(&host, port, &path) {
            Ok(client) => return Ok(client),
            Err(_) if app.is_some_and(|app| !app.is_running()) => return Err("the app ended before it answered".to_string()),
            Err(e) if Instant::now() > deadline => {
                return Err(format!(
                    "no app answered on {host}:{port} ({e}). Start a debug build with `--features scion-ui/hot-reload`, or drop --no-install."
                ));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(400)),
        }
    }
}

/// Builds the native app with hot reload for `target`, which `place` names; returns its program.
fn build_ios(project: &Project, opts: &HotDevOptions, target: &str, place: &str) -> Result<PathBuf, String> {
    let feature = project.hot_feature().ok_or("the app depends on neither `scion` nor `scion-ui`; pass --no-install and build it with hot-reload yourself")?;
    let adapters = crate::xcode::adapters::prepare("scion dev", &project.root, &opts.package, crate::xcode::adapters::Target::new(target, false))?;
    lockfile::require_features(&project.root, &opts.package, &feature, target)?;
    say(&format!("Building {} for {place} ({feature}) ...", opts.package));
    // Not into the project's own `target/`: what lies there can have come with the repository.
    let runner = ScionCargoRunner::detect(BuildKind::Cross, &project.root);
    let _lock = build_lock::hold(&project.root, Some(runner.target_dir()), "scion dev")?;
    let mut cargo = runner.command();
    cargo
        .args([adapters.verb(), "--target", target, "-p", &opts.package, "--bin", &opts.package, "--features", &feature, "--message-format=json-diagnostic-rendered-ansi"])
        .current_dir(&project.root);
    adapters.finish(&mut cargo, &opts.package);
    let out = run_cargo(&mut cargo, build_lock::output).map_err(|e| format!("cargo: {e}"))?;
    let parsed = parse_cargo_messages(&String::from_utf8_lossy(&out.stdout), &opts.package, None);
    match (out.status.success(), parsed.artifact) {
        (true, Some(bin)) => Ok(bin),
        _ if lockfile::is_stale(&String::from_utf8_lossy(&out.stderr)) => Err(lockfile::refusal(&project.root)),
        _ => Err(parsed.rendered.unwrap_or_else(|| String::from_utf8_lossy(&out.stderr).into_owned())),
    }
}

/// Builds the native app with hot reload for this Mac and opens it in its window. The port is one that nobody listens
/// on: another app of Scion's on the usual one would be taken for this.
fn open_on_mac(project: &Project, opts: &mut HotDevOptions, window: mac_host::Window) -> Result<mac_host::Running, String> {
    mac_host::check_target()?;
    let bin = build_ios(project, opts, mac_host::TARGET, "this Mac")?;
    let bundle = mac_host::stage(&project.described, &opts.package, &bin)?;
    if let Ok(free) = std::net::TcpListener::bind(("127.0.0.1", opts.port)).or_else(|_| std::net::TcpListener::bind(("127.0.0.1", 0)))
        && let Ok(address) = free.local_addr()
    {
        opts.port = address.port();
    }
    let mut environment = vec![("SCION_DEVTOOLS_PORT", opts.port.to_string())];
    if crate::dev::perf_overlay_requested(&project.described) {
        environment.push(("SCION_PERF_OVERLAY", "1".to_string()));
    }
    mac_host::Running::start(&bundle, window, &environment, Some(say))
}

/// Builds the native app with hot reload for the Simulator, installs and (re)launches it.
fn install_simulator(project: &Project, opts: &HotDevOptions) -> Result<(), String> {
    let bin = build_ios(project, opts, "aarch64-apple-ios-sim", "the Simulator")?;
    let bundle = crate::dev::stage_ios_app(&project.described, &opts.package, &bin)?;
    let installed = Command::new("xcrun").args(["simctl", "install", "booted"]).arg(&bundle).status().map_err(|e| e.to_string())?;
    if !installed.success() {
        return Err("`xcrun simctl install booted` failed (is a Simulator booted?)".into());
    }
    let bundle_id = crate::dev::app_options(ShipPlatform::Ios, &opts.package, &project.described)?.resolved_bundle_id();
    let launched = Command::new("xcrun")
        .args(["simctl", "launch", "--terminate-running-process", "booted", &bundle_id])
        .stdout(std::process::Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if !launched.success() {
        return Err(format!("could not launch {bundle_id}"));
    }
    Ok(())
}

/// Builds the debug `.apk` with hot reload for the attached Android device, installs and launches it.
fn install_android(project: &Project, opts: &HotDevOptions) -> Result<(), String> {
    let feature = project.hot_feature().ok_or("the app depends on neither `scion` nor `scion-ui`; pass --no-install and build it with hot-reload yourself")?;
    let device = android_package::debug_device()?;
    say(&format!("Building {} for {} ({feature}) ...", opts.package, device.name));
    let app = crate::dev::app_options(ShipPlatform::Android, &opts.package, &project.described)?;
    let apk = android_package::build_debug_apk(&app, &android_package::abi_of(Some(&device.id)), Some(&feature))?;
    let overlay = crate::dev::perf_overlay_requested(&project.described);
    android_package::install_and_launch(&device.id, &apk, &app.resolved_bundle_id(), overlay)
}

/// Makes the device reachable on `127.0.0.1:port`.
fn forward(opts: &HotDevOptions) -> Result<(), String> {
    match opts.device {
        Device::Android => {
            if !devtools::forward_android(opts.port) {
                return Err("no Android device attached (`adb devices`), or `adb forward` failed".into());
            }
        }
        Device::IosUsb => {
            let started = Command::new("iproxy")
                .args([opts.port.to_string(), opts.port.to_string()])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            if started.is_err() {
                return Err("a USB iPhone needs `iproxy` (brew install libimobiledevice), or use --host <ip> over Wi-Fi".into());
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        Device::Simulator | Device::Mac(_) | Device::Host(..) => {}
    }
    Ok(())
}

/// Runs `scion dev`. Returns whether every scripted action succeeded.
///
/// # Errors
/// Setup failures: project, toolchain, install, connection.
pub fn run(mut opts: HotDevOptions) -> Result<bool, String> {
    let project = Project::load(&opts.project_root, &opts.package)?;
    let targets = Command::new("rustup").args(["target", "list", "--installed"]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    if !targets.is_empty() && !targets.lines().any(|t| t.trim() == "wasm32-unknown-unknown") {
        return Err("hot reload compiles a wasm guest: run `rustup target add wasm32-unknown-unknown`".into());
    }
    let mut app = None;
    if !opts.no_install {
        match opts.device {
            Device::Mac(window) => app = Some(open_on_mac(&project, &mut opts, window)?),
            Device::Simulator => install_simulator(&project, &opts)?,
            Device::Android => install_android(&project, &opts)?,
            _ => say("Install and launch a debug build with `--features scion-ui/hot-reload` on the device (or the Simulator target); scion dev attaches to it."),
        }
    }
    forward(&opts)?;
    let guest = GuestBuilder::new(&project, &opts)?;
    say("Building the hot-reload guest (the first build compiles the app for wasm32) ...");
    let warm = Instant::now();
    match guest.build() {
        Ok(wasm) => say(&format!("Guest ready ({} KiB, {}s).", wasm.len() / 1024, warm.elapsed().as_secs())),
        Err((diag, rendered)) => {
            say(rendered.trim_end());
            say(&format!("\u{26a0} the guest does not build yet ({diag}); fix it and press r"));
        }
    }
    let client = connect(&opts, app.as_ref())?;
    if !client.hello.contains("\"hot_reload\":true") {
        return Err("the app on the device was built without hot reload: rebuild it with `--features scion-ui/hot-reload` (debug)".into());
    }
    let mut session = Session { client, opts: opts.clone(), guest, build_id: 0, dashboard: false, failed: false, explained: Default::default() };
    say(&format!("Connected to {} on port {}.", opts.package, opts.port));

    if let Some(keys) = &opts.keys {
        for key in keys.chars() {
            if !session.key(key) {
                break;
            }
        }
        return Ok(!session.failed);
    }

    let (tx, rx) = mpsc::channel();
    let _watcher = if opts.no_watch {
        None
    } else {
        say(&format!("Watching {} location(s); saving a file reloads it.", project.watch.len()));
        Some(spawn_watcher(&project.watch, tx.clone())?)
    };
    if let Some(app) = &app {
        spawn_end_of_app(app.watch(), tx.clone());
    }
    let raw = std::io::stdin().is_terminal().then(RawMode::enable).flatten();
    if raw.is_some() {
        spawn_keys(tx);
    }
    say(HELP);
    // The app ends with this function, also on an error.
    event_loop(&mut session, &rx);
    drop(raw);
    say("Disconnected.");
    Ok(true)
}

fn event_loop(session: &mut Session, rx: &Receiver<Input>) {
    while let Ok(input) = rx.recv() {
        match input {
            Input::Quit => return,
            Input::Key(key) => {
                if !session.key(key) {
                    return;
                }
            }
            Input::Files(files) => session.files(&files),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plain `scion dev` from the root of this repository gave a lab the identifier and the pictures of the repository.
    #[test]
    fn an_app_of_a_workspace_runs_as_itself() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
        let project = Project::load(&root, "scion-travel").unwrap();
        let lab = root.join("examples/scion-travel");
        let own = crate::scion_toml::ScionToml::load(&lab).unwrap().get("app.bundle_id").unwrap();
        for platform in [ShipPlatform::Ios, ShipPlatform::Android] {
            let app = crate::dev::app_options(platform, "scion-travel", &project.described).unwrap();
            assert_eq!(app.resolved_bundle_id(), own);
        }
        // Cargo still runs for the workspace, and what describes the app is watched.
        assert_eq!((&project.root, &project.described), (&root, &lab));
        assert!(project.watch.contains(&lab.join("scion.toml")) && project.watch.contains(&lab.join("assets")), "{:?}", project.watch);
    }

    #[test]
    fn files_are_routed_by_kind() {
        assert_eq!(classify(Path::new("app/src/screens/home.rs")), ChangeKind::Reload);
        assert_eq!(classify(Path::new("app/Cargo.toml")), ChangeKind::Reload);
        assert_eq!(classify(Path::new("app/scion.toml")), ChangeKind::Reload);
        assert_eq!(classify(Path::new("app/brand.tokens.json")), ChangeKind::Tokens);
        assert_eq!(classify(Path::new("app/tokens/dark.json")), ChangeKind::Tokens);
        assert_eq!(classify(Path::new("app/data.json")), ChangeKind::Ignore);
        assert_eq!(classify(Path::new("app/shaders/aurora.metal")), ChangeKind::Shader(ShaderLang::Metal));
        assert_eq!(classify(Path::new("app/shaders/aurora.agsl")), ChangeKind::Shader(ShaderLang::Agsl));
        assert_eq!(classify(Path::new("app/target/debug/build/x.rs")), ChangeKind::Ignore);
        assert_eq!(classify(Path::new("app/src/.home.rs.swp")), ChangeKind::Ignore);
        assert_eq!(classify(Path::new("app/assets/logo.png")), ChangeKind::Reload);
    }

    #[test]
    fn devices_parse() {
        assert_eq!(Device::parse("sim", 9339), Ok(Device::Simulator));
        assert_eq!(Device::parse("android", 9339), Ok(Device::Android));
        assert_eq!(Device::parse("mac", 9339), Ok(Device::Mac(mac_host::Window::default())));
        assert_eq!(Device::parse("192.168.1.20", 9339), Ok(Device::Host("192.168.1.20".into(), 9339)));
        assert_eq!(Device::parse("192.168.1.20:9400", 9339), Ok(Device::Host("192.168.1.20".into(), 9400)));
        assert!(Device::parse("phone:x", 9339).is_err());
    }

    #[test]
    fn token_files_flatten_and_validate() {
        let tokens = read_tokens(r##"{"accent": "#FF5A5F", "spacing": {"l": 18, "xl": 28}}"##).unwrap();
        assert!(tokens.contains(&("accent".into(), "#FF5A5F".into())));
        assert!(tokens.contains(&("l".into(), "18".into())));
        assert!(validate_tokens(&tokens).is_ok());
        assert!(validate_tokens(&[("acent".into(), "#FFF".into())]).unwrap_err().contains("unknown design token"));
        assert!(read_tokens("[1, 2]").is_err());
        assert!(read_tokens(r#"{"accent": true}"#).is_err());
    }

    #[test]
    fn cargo_messages_give_the_artifact_and_the_first_error() {
        let stdout = concat!(
            r#"{"reason":"compiler-message","message":{"level":"warning","message":"unused","spans":[],"rendered":"w"}}"#, "\n",
            r#"{"reason":"compiler-message","message":{"level":"error","message":"expected `;`","rendered":"error: expected `;`","spans":[{"file_name":"src/lib.rs","line_start":12,"column_start":5,"is_primary":true}]}}"#, "\n",
            r#"{"reason":"compiler-message","message":{"level":"error","message":"second","spans":[]}}"#, "\n",
            r#"{"reason":"compiler-artifact","target":{"name":"app_guest"},"filenames":["/t/app_guest.d","/t/app_guest.wasm"],"executable":null}"#, "\n",
        );
        let out = parse_cargo_messages(stdout, "app_guest", Some(".wasm"));
        assert_eq!(out.artifact, Some(PathBuf::from("/t/app_guest.wasm")));
        let error = out.error.unwrap();
        assert_eq!((error.file.as_str(), error.line, error.column, error.message.as_str()), ("src/lib.rs", 12, 5, "expected `;`"));
        assert_eq!(out.rendered.as_deref(), Some("error: expected `;`"));
    }

    #[test]
    fn timing_lines_read_like_flutter() {
        let line = timing_line("Hot reloaded", Duration::from_millis(640), Some(Duration::from_millis(590)), Duration::from_millis(12), 37_200, Some(14));
        assert_eq!(line, "Hot reloaded in 640ms (compile 590ms \u{b7} transfer 12ms \u{b7} apply 38ms \u{b7} preserved 14 signals)");
        let line = timing_line("Patched", Duration::from_millis(21), None, Duration::from_millis(1), 4_000, None);
        assert_eq!(line, "Patched in 21ms (transfer 1ms \u{b7} apply 4ms)");
    }

    #[test]
    fn crates_for_other_platforms_are_not_asked_for() {
        let dir = std::env::temp_dir().join(format!("scion_hot_dev_{}", std::process::id()));
        let core = Path::new(env!("CARGO_MANIFEST_DIR")).with_file_name("scion-core");
        for (name, dependencies) in [
            ("app", format!("scion-core = {{ path = {core:?} }}\n[target.'cfg(windows)'.dependencies]\nwindows-only = {{ path = \"../windows-only\" }}\n")),
            ("windows-only", String::new()),
        ] {
            std::fs::create_dir_all(dir.join(name).join("src")).unwrap();
            std::fs::write(dir.join(name).join("src/lib.rs"), "").unwrap();
            let manifest = format!("[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[dependencies]\n{dependencies}[workspace]\n");
            std::fs::write(dir.join(name).join("Cargo.toml"), manifest).unwrap();
        }
        let app = dir.join("app");
        lockfile::fit(&app, &[&core.ancestors().nth(2).unwrap().join("Cargo.lock")]).unwrap();
        let project = Project::load(&app, "app");
        let _ = std::fs::remove_dir_all(&dir);
        let watch = project.unwrap().watch;
        assert!(watch.iter().any(|d| d.ends_with("app/src")) && watch.iter().any(|d| d.ends_with("scion-core/src")), "{watch:?}");
        assert!(!watch.iter().any(|d| d.ends_with("windows-only/src")), "{watch:?}");
    }

    /// Cargo knows a dependency by the name the app gave it: `scion = { package = "scion-framework", .. }`, as every
    /// scaffolded app has it.
    #[test]
    fn hot_reload_is_turned_on_under_the_name_the_app_uses() {
        let dir = std::env::temp_dir().join(format!("scion_hot_name_{}", std::process::id()));
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize().unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/lib.rs"), "").unwrap();
        let manifest = format!(
            "[package]\nname = \"app\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[dependencies]\nscion = {{ package = \"scion-framework\", path = {:?} }}\n[workspace]\n",
            crates.join("scion")
        );
        std::fs::write(dir.join("Cargo.toml"), manifest).unwrap();
        lockfile::fit(&dir, &[&crates.join("../Cargo.lock")]).unwrap();
        let project = Project::load(&dir, "app");
        // As `scion new` writes it: the feature is the app's own, and so is in its lockfile with all it brings.
        let own = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap() + "[features]\nhot-reload = [\"scion/hot-reload\"]\n";
        std::fs::write(dir.join("Cargo.toml"), own).unwrap();
        lockfile::fit(&dir, &[&crates.join("../Cargo.lock")]).unwrap();
        let written = Project::load(&dir, "app");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(project.unwrap().hot_feature().as_deref(), Some("scion/hot-reload"));
        assert_eq!(written.unwrap().hot_feature().as_deref(), Some("hot-reload"));
    }

    #[test]
    fn cargo_runs_again_offline_when_the_registry_is_out_of_reach() {
        // A cargo that fails without `--offline` and succeeds with it, as a build without a network does.
        let script = "case \"$*\" in *--offline*) echo ok;; *) echo 'warning: spurious network error (1 try remaining): [7] Couldn'\\''t connect to server' >&2; echo 'error: failed to get `slotmap` as a dependency' >&2; echo 'Caused by: unable to update registry `crates-io`' >&2; exit 1;; esac";
        let mut cmd = Command::new("sh");
        cmd.args(["-c", script, "sh"]);
        let out = run_cargo(&mut cmd, Command::output).unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok");
        // Any other failure is reported as it is, without a second run.
        let mut other = Command::new("sh");
        other.args(["-c", "echo 'error: could not compile' >&2; exit 1", "sh"]);
        assert!(!run_cargo(&mut other, Command::output).unwrap().status.success());
        assert!(!needs_offline("error: could not compile `app`"));
    }

    /// The guest has the versions of the project, and gets them again when the project's lockfile changes in a session.
    #[test]
    fn a_guest_follows_the_lockfile_of_the_project() {
        let dir = std::env::temp_dir().join(format!("scion_dev_guest_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("guest")).unwrap();
        std::fs::write(dir.join("guest/lib.rs"), "").unwrap();
        std::fs::write(dir.join("guest/Cargo.toml"), "[package]\nname = \"guest\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[lib]\npath = \"lib.rs\"\n[workspace]\n").unwrap();
        let guest = GuestBuilder {
            manifest: dir.join("guest/Cargo.toml"),
            crate_name: "guest".into(),
            locks: vec![dir.join("Cargo.lock")],
            fitted: Default::default(),
        };
        assert!(guest.fit().unwrap_err().contains("scion lock"), "a project without a lockfile");
        let lock = |more: &str| std::fs::write(dir.join("Cargo.lock"), format!("version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n{more}")).unwrap();
        let theirs = || std::fs::metadata(dir.join("guest/Cargo.lock")).unwrap().modified().unwrap();
        lock("");
        guest.fit().unwrap();
        let first = theirs();
        guest.fit().unwrap();
        assert_eq!(theirs(), first, "nothing changed, and it was written again");
        lock("\n[[package]]\nname = \"other\"\nversion = \"0.1.0\"\n");
        guest.fit().unwrap();
        assert_ne!(theirs(), first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_guest_manifest_is_its_own_workspace() {
        let manifest = guest_manifest("shop", Path::new("/w/apps/shop"), "path = \"/w/crates/scion-wasm-abi\"");
        assert!(manifest.contains("app = { package = \"shop\", path = \"/w/apps/shop\" }"), "{manifest}");
        assert!(manifest.contains("scion-wasm-abi = { path = \"/w/crates/scion-wasm-abi\", features = [\"guest-exports\"] }"));
        assert!(manifest.contains("\n[workspace]\n"));
        assert!(manifest.contains("crate-type = [\"cdylib\"]"));
    }
}
