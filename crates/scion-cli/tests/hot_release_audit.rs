//! Release builds carry no `scion dev` machinery. The debug Simulator gallery built with
//! `hot-reload` carries the reload transport, snapshot bridge and error banner (positive
//! control); the same build in release is refused outright (App Store guideline 2.5.2: the
//! interpreter is debug-only), and a plain release build contains none of the markers and
//! passes the `scion check --strict` release-binary audit.
//!
//! Slow (full release builds), so opt-in:
//! `cargo test -p scion-cli --test hot_release_audit -- --ignored`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Strings that exist only in hot-reload code paths.
const MARKERS: [&str; 5] = [
    "dismissHotError:",     // the banner's Objective-C action
    "scion_hot_snapshot",   // the guest snapshot export the host binds
    "\"hot_result\"",       // the result posted back to `scion dev`
    "SCION_DEVTOOLS_BIND",  // the LAN socket opt-in
    "saved state slot(s)", // the rehydration report
];

/// Builds the Simulator gallery; `Ok(path)` on success, `Err(stderr)` when cargo refuses.
fn build(release: bool, hot_reload: bool) -> Result<PathBuf, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(&root).args([
        "build", "-p", "scion-gallery", "--bin", "scion-gallery", "--target", "aarch64-apple-ios-sim",
        "--message-format=json",
    ]);
    if hot_reload {
        cmd.args(["--features", "scion-ui/hot-reload"]);
    }
    if release {
        cmd.arg("--release");
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        // With `--message-format=json` rustc's diagnostics arrive on stdout as JSON lines.
        let rendered: String = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter_map(|v| v["message"]["rendered"].as_str().map(str::to_string))
            .collect();
        return Err(format!("{rendered}{}", String::from_utf8_lossy(&out.stderr)));
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["reason"] == "compiler-artifact" && v["target"]["name"] == "scion-gallery")
        .find_map(|v| v["executable"].as_str().map(PathBuf::from))
        .ok_or_else(|| "no scion-gallery artifact in cargo's output".to_string())
}

fn found(binary: &Path) -> Vec<&'static str> {
    let bytes = std::fs::read(binary).unwrap();
    MARKERS.into_iter().filter(|m| bytes.windows(m.len()).any(|w| w == m.as_bytes())).collect()
}

#[test]
#[ignore = "slow: builds the gallery for the iOS Simulator in release"]
fn release_app_binaries_carry_no_hot_reload_code() {
    let targets = Command::new("rustup").args(["target", "list", "--installed"]).output().unwrap();
    if !String::from_utf8_lossy(&targets.stdout).contains("aarch64-apple-ios-sim") {
        assert!(std::env::var_os("SCION_REQUIRE_IOS").is_none(), "SCION_REQUIRE_IOS is set, and aarch64-apple-ios-sim is not installed");
        eprintln!("not executed: aarch64-apple-ios-sim is not installed");
        return;
    }
    let debug = build(false, true).expect("debug binary");
    assert_eq!(found(&debug), MARKERS, "positive control: the debug app has the reload code");
    // A release build cannot even enable the interpreter.
    let refused = build(true, true).expect_err("release + hot-reload must not build");
    assert!(
        refused.contains("debug-only") && refused.contains("2.5.2"),
        "expected the 2.5.2 compile error, got:\n{refused}"
    );
    let release = build(true, false).expect("release binary");
    assert_eq!(found(&release), Vec::<&str>::new(), "release app {}", release.display());
    assert!(
        scion_cli::release_audit::audit_release_binary(&release).unwrap().is_empty(),
        "release app {} links an interpreter or dynamic loader",
        release.display()
    );
}
