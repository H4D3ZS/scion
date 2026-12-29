//! What an app that embeds Scion gets from `ScionActivity.aar` besides its classes.

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn stdout(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

/// `xml` without its comments.
fn declared(xml: &str) -> String {
    let mut parts = xml.split("<!--");
    let first = parts.next().unwrap_or_default().to_string();
    parts.fold(first, |kept, part| kept + part.split_once("-->").map_or("", |(_, rest)| rest))
}

/// It carried the reference app's: a host got a second launcher icon, and asked for the camera and
/// the microphone.
#[test]
fn the_packaged_library_asks_nothing_of_the_app_it_is_merged_into() {
    let runner = repo().join("templates/android-runner");
    let packaged = stdout(Command::new("unzip").arg("-p").arg(runner.join("ScionActivity.aar")).arg("AndroidManifest.xml"));
    let manifest = declared(&packaged);
    for own in [
        "<uses-permission",
        "<uses-feature",
        "<intent-filter",
        "<meta-data",
        "android.intent.category.LAUNCHER",
        "android:exported=\"true\"",
        "android:launchMode",
        "android:targetSdkVersion",
        "android:versionCode",
        "hello_lippie",
    ] {
        assert!(!manifest.contains(own), "ScionActivity.aar declares {own}:\n{manifest}");
    }
    assert!(manifest.contains("<application>"), "an attribute of <application> would become the host's:\n{manifest}");
    assert!(manifest.contains("package=\"dev.scion.runner\"") && manifest.contains("android:minSdkVersion=\"24\""));

    let source = fs::read_to_string(runner.join("library-manifest.xml")).unwrap();
    assert_eq!(packaged, source, "run scripts/build-android-runner.sh");
}

/// A manifest left out of either would let an edit to it go unnoticed.
#[test]
fn the_script_and_the_cli_digest_the_same_runner_sources() {
    let repo = repo();
    let digest = |root: &Path| {
        let script = "source \"$1\"; runner_sources_sha256";
        stdout(
            Command::new("bash")
                .args(["-euo", "pipefail", "-c", script, "bash"])
                .arg(repo.join("scripts/android-runner-digest.sh"))
                .env("ROOT_DIR", root)
                .env("RUNNER_DIR", root.join("templates/android-runner")),
        )
        .trim()
        .to_string()
    };
    let root = std::env::temp_dir().join(format!("scion-library-manifest-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write("templates/ios-shell.app/Info.plist", "<plist/>");
    for file in ["ScionActivity.aar", "classes.dex", "AndroidManifest.xml", "src/a/A.java"] {
        write(&format!("templates/android-runner/{file}"), file);
    }
    let cli = |root: &Path| scion_cli::sdk::compute_current_lockfile(root).unwrap().android_sources_sha256.unwrap();
    let before = cli(&root);
    assert_eq!(before, digest(&root));
    write("templates/android-runner/library-manifest.xml", "<manifest/>");
    assert_ne!(before, cli(&root));
    assert_eq!(cli(&root), digest(&root));
    let _ = fs::remove_dir_all(&root);
}
