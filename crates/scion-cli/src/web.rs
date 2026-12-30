//! Static browser bundle packaging.
use crate::build_cache::{BuildKind, ScionCargoRunner};
use crate::build_lock;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(crate) fn guest(package: &str) -> Result<Vec<u8>> {
    guest_at(Path::new("."), package)
}

/// Compiles the wasm guest `package` of the project at `root`.
pub(crate) fn guest_at(root: &Path, package: &str) -> Result<Vec<u8>> {
    guest_in(root, package, "", &ScionCargoRunner::detect(BuildKind::Wasm, root))
}

fn wasm_runner() -> ScionCargoRunner {
    ScionCargoRunner::detect(BuildKind::Wasm, Path::new("."))
}

fn guest_in(root: &Path, package: &str, features: &str, runner: &ScionCargoRunner) -> Result<Vec<u8>> {
    crate::lockfile::require_features(root, package, features, "wasm32-unknown-unknown")?;
    let mut cmd = runner.command();
    cmd.current_dir(root).args([
        "build",
        "--release",
        "--lib",
        "--target",
        "wasm32-unknown-unknown",
        "--message-format=json",
    ]);
    if !package.is_empty() {
        cmd.args(["-p", package]);
    }
    if !features.is_empty() {
        cmd.args(["--features", features]);
    }
    let _lock = build_lock::hold(root, Some(runner.target_dir()), "scion web guest build")?;
    let out = build_lock::output(cmd.env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "z"))?;
    if crate::lockfile::is_stale(&String::from_utf8_lossy(&out.stderr)) {
        return Err(crate::lockfile::refusal(root).into());
    }
    if !out.status.success() {
        return Err(format!(
            "Cargo failed: {} {}",
            String::from_utf8_lossy(&out.stderr),
            String::from_utf8_lossy(&out.stdout)
        )
        .into());
    }
    for line in out.stdout.split(|b| *b == b'\n').rev() {
        if let Ok(msg) = serde_json::from_slice::<serde_json::Value>(line)
            && let Some(paths) = msg["filenames"].as_array()
                && let Some(file) = paths
                    .iter()
                    .filter_map(|p| p.as_str())
                    .find(|p| p.ends_with(".wasm"))
                {
                    return Ok(fs::read(file)?);
                }
    }
    Err("package must export a Wasm cdylib".into())
}

/// Writes the browser loader, screen module and preview shell.
///
/// `dev_bridge` controls whether the dev-only `window.scionAgent` inspection/synthetic-input
/// bridge is emitted; release bundles pass `false` so zero agent hooks ship. `features` are the
/// package's own Cargo features, comma-separated.
pub fn build(package: &str, dir: &Path, features: &str, dev_bridge: bool) -> Result<()> {
    build_in(package, dir, features, &wasm_runner(), dev_bridge)
}

fn build_in(package: &str, dir: &Path, features: &str, runner: &ScionCargoRunner, dev_bridge: bool) -> Result<()> {
    let wasm = guest_in(Path::new("."), package, features, runner)?;
    fs::create_dir_all(dir)?;
    fs::write(dir.join("app.wasm"), wasm)?;
    fs::write(dir.join("symbols.z"), scion_core::SYMBOL_DRAWINGS)?;
    fs::write(
        dir.join("loader.js"),
        scion_web::generate_web_loader_js("app.wasm", dev_bridge),
    )?;
    fs::write(
        dir.join("index.html"),
        scion_web::generate_web_shell_html(
            if package.is_empty() { "Scion" } else { package },
            "app.wasm",
            "loader.js",
        ),
    )?;
    Ok(())
}

/// Builds the bundle and optionally serves it on localhost.
///
/// Flags (`--release`, `--dev-bridge`, `--features LIST`) may appear anywhere; remaining positional args are
/// `PACKAGE [DIR]`. The dev-only `window.scionAgent` browser bridge is emitted when `--dev-bridge`
/// is passed, or in debug CLI builds unless `--release` strips it (`scion web build --release`
/// ships zero inspection/synthetic-input hooks). The preview server always binds to `127.0.0.1`.
pub fn run(args: &[String]) -> Result<()> {
    let has_release = args.iter().any(|a| a == "--release");
    let has_dev_bridge = args.iter().any(|a| a == "--dev-bridge");
    let features = args.iter().position(|a| a == "--features").map(|i| i + 1);
    let positional: Vec<&String> =
        args.iter().enumerate().filter(|(i, a)| !a.starts_with("--") && Some(*i) != features).map(|(_, a)| a).collect();
    let features = features.and_then(|i| args.get(i)).map_or("", String::as_str);

    let [mode, rest @ ..] = positional.as_slice() else {
        return Err("usage: scion web build|dev PACKAGE [DIR] [--release] [--dev-bridge] [--features LIST]".into());
    };
    if !matches!(mode.as_str(), "build" | "dev") || rest.len() > 2 {
        return Err("usage: scion web build|dev PACKAGE [DIR] [--release] [--dev-bridge] [--features LIST]".into());
    }
    let package = rest.first().map(|s| s.as_str()).unwrap_or("");
    let dir = PathBuf::from(rest.get(1).map(|s| s.as_str()).unwrap_or("dist"));

    // Ship the agent bridge only when explicitly requested or in a non-release debug build.
    let dev_bridge = has_dev_bridge || (cfg!(debug_assertions) && !has_release);
    build(package, &dir, features, dev_bridge)?;
    if mode.as_str() == "dev" && !preview_server(&dir).status()?.success() {
        return Err("preview server failed".into());
    }
    Ok(())
}

/// Serves `dir` to this machine. Isolated (`-I`) so Python does not import modules out of it.
pub fn preview_server(dir: &Path) -> Command {
    let mut cmd = Command::new("python3");
    cmd.args(["-I", "-m", "http.server", "8000", "--bind", "127.0.0.1"])
        .arg("--directory")
        .arg(dir);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_static_bundle_from_compiled_screen() {
        let dir = std::env::temp_dir().join(format!("scion-web-test-{}", std::process::id()));
        // Isolate the nested wasm build in its own target root (`~/.scion/cache/wasm-fixture`,
        // a sibling of the shared `~/.scion/cache/target`) so it never contends on the
        // build-directory file lock held by the outer `cargo test --workspace` invocation.
        let fixture_target = crate::paths::scion_home().join("cache").join("wasm-fixture");
        let runner = wasm_runner().with_target_dir(fixture_target);
        build_in("hello-lippie-wasm", &dir, "", &runner, true).unwrap();
        assert!(
            fs::read(dir.join("app.wasm"))
                .unwrap()
                .starts_with(b"\0asm")
        );
        assert!(
            fs::read_to_string(dir.join("index.html"))
                .unwrap()
                .contains("loader.js")
        );
        assert!(
            fs::read_to_string(dir.join("loader.js"))
                .unwrap()
                .contains("app.wasm")
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
