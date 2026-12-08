//! Static browser bundle packaging.
use crate::paths::shared_target_dir;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(crate) fn guest(package: &str) -> Result<Vec<u8>> {
    guest_in(package, &shared_target_dir())
}

fn guest_in(package: &str, target_dir: &Path) -> Result<Vec<u8>> {
    let mut cmd = Command::new("cargo");
    cmd.args([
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
    let out = cmd
        .env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "z")
        .env("CARGO_TARGET_DIR", target_dir)
        .output()?;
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
pub fn build(package: &str, dir: &Path) -> Result<()> {
    build_in(package, dir, &shared_target_dir())
}

fn build_in(package: &str, dir: &Path, target_dir: &Path) -> Result<()> {
    let wasm = guest_in(package, target_dir)?;
    fs::create_dir_all(dir)?;
    fs::write(dir.join("app.wasm"), wasm)?;
    fs::write(
        dir.join("loader.js"),
        scion_web::generate_web_loader_js("app.wasm"),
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
pub fn run(args: &[String]) -> Result<()> {
    let [mode, rest @ ..] = args else {
        return Err("usage: scion web build|dev PACKAGE [DIR]".into());
    };
    if !matches!(mode.as_str(), "build" | "dev") || rest.len() > 2 {
        return Err("usage: scion web build|dev PACKAGE [DIR]".into());
    }
    let package = rest.first().map(String::as_str).unwrap_or("");
    let dir = PathBuf::from(rest.get(1).map(String::as_str).unwrap_or("dist"));
    build(package, &dir)?;
    if mode == "dev"
        && !Command::new("python3")
            .args(["-m", "http.server", "8000", "--bind", "127.0.0.1"])
            .current_dir(dir)
            .status()?
            .success()
    {
        return Err("preview server failed".into());
    }
    Ok(())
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
        build_in("hello-lippie-wasm", &dir, &fixture_target).unwrap();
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
