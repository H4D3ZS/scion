//! Release builds carry no `scion dev` machinery, even with the `hot-reload` feature on: builds
//! the iOS Simulator gallery in debug (positive control) and release, and searches both binaries
//! for strings only the reload transport, snapshot bridge and error banner contain.
//!
//! Slow (a full release build), so opt-in:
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

fn build(release: bool) -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(&root).args([
        "build", "-p", "scion-gallery", "--bin", "scion-gallery", "--target", "aarch64-apple-ios-sim",
        "--features", "scion-ui/hot-reload", "--message-format=json",
    ]);
    if release {
        cmd.arg("--release");
    }
    let out = cmd.output().ok()?;
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["reason"] == "compiler-artifact" && v["target"]["name"] == "scion-gallery")
        .find_map(|v| v["executable"].as_str().map(PathBuf::from))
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
        eprintln!("skipped: aarch64-apple-ios-sim is not installed");
        return;
    }
    let debug = build(false).expect("debug binary");
    assert_eq!(found(&debug), MARKERS, "positive control: the debug app has the reload code");
    let release = build(true).expect("release binary");
    assert_eq!(found(&release), Vec::<&str>::new(), "release app {}", release.display());
}
