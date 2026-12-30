//! `native/android/PlayBillingPlugin.java` compiled against the real library, version 9.2.1, and run on a desktop JVM.
//!
//! `cargo test -p scion-plugin-play-billing --test jvm -- --ignored`. It fetches two archives of 0.6 MB together, each
//! held to its SHA-256, and needs a JDK 17 or later and an Android platform. It needs no phone and no account.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The library itself. What it depends on is not needed to compile against it.
const BILLING: (&str, &str) = (
    "https://dl.google.com/dl/android/maven2/com/android/billingclient/billing/9.2.1/billing-9.2.1.aar",
    "6b337b7c7231ac09fa0eb60d7dba45d4f33f1912875192d2a5ec282c136ddbbb",
);
/// Android's own `org.json`, which `android.jar` has only the names of.
const JSON: (&str, &str) = (
    "https://repo1.maven.org/maven2/com/vaadin/external/google/android-json/0.0.20131108.vaadin1/android-json-0.0.20131108.vaadin1.jar",
    "dfb7bae2f404cfe0b72b4d23944698cb716b7665171812a0a4d0f5926c0fac79",
);

fn run(command: &mut Command) -> String {
    let output = command.output().unwrap_or_else(|e| panic!("{command:?}: {e}"));
    let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "{command:?} ended with {}:\n{text}", output.status);
    text
}

/// The archive, from an earlier run if it is the one that is meant.
fn fetched((url, sha256): (&str, &str), dir: &Path) -> PathBuf {
    let path = dir.join(url.rsplit('/').next().unwrap());
    let is_good = |path: &Path| path.is_file() && run(Command::new("shasum").args(["-a", "256"]).arg(path)).starts_with(sha256);
    if !is_good(&path) {
        run(Command::new("curl").args(["-sSfL", "--max-time", "60", "-o"]).arg(&path).arg(url));
        assert!(is_good(&path), "{url} is not the archive that was read when this was written");
    }
    path
}

fn android_jar() -> PathBuf {
    let home = std::env::var("ANDROID_HOME").or_else(|_| std::env::var("ANDROID_SDK_ROOT"));
    let sdk = home.map_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap()).join("Library/Android/sdk"), PathBuf::from);
    let platforms = fs::read_dir(sdk.join("platforms")).expect("an Android platform");
    let mut jars: Vec<PathBuf> = platforms.flatten().map(|dir| dir.path().join("android.jar")).filter(|jar| jar.is_file()).collect();
    jars.sort();
    jars.pop().expect("an Android platform")
}

fn jdk(tool: &str) -> Command {
    Command::new(std::env::var("JAVA_HOME").map_or_else(|_| PathBuf::from(tool), |home| Path::new(&home).join("bin").join(tool)))
}

fn paths(parts: &[&Path]) -> std::ffi::OsString {
    std::env::join_paths(parts).unwrap()
}

#[test]
#[ignore = "fetches the billing library; needs a JDK and an Android platform"]
fn the_adapter_says_what_the_library_says() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("play-billing");
    let (stubs, classes) = (work.join("stubs"), work.join("classes"));
    for dir in [&stubs, &classes] {
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir).unwrap();
    }
    let (aar, json, android) = (fetched(BILLING, &work), fetched(JSON, &work), android_jar());
    run(Command::new("unzip").args(["-oq"]).arg(&aar).arg("classes.jar").arg("-d").arg(&work));
    let billing = work.join("classes.jar");

    // As a build compiles it: against the platform, the library and the runner, and nothing else.
    let runner = here.join("../../templates/android-runner/src/dev/scion/runner");
    let adapter = here.join("native/android/PlayBillingPlugin.java");
    let mut javac = jdk("javac");
    javac.args(["-nowarn", "-source", "11", "-target", "11", "-encoding", "UTF-8", "-proc:none", "-Xlint:none", "-d"]).arg(&classes);
    javac.arg("-cp").arg(paths(&[&android, &billing]));
    run(javac.args([runner.join("ScionPlugin.java"), runner.join("ScionPlugins.java"), adapter]));

    let mut sources = Vec::new();
    for part in include_str!("jvm/stubs.txt").split("=== ").skip(1) {
        let (name, source) = part.split_once('\n').unwrap();
        let path = stubs.join("src").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, source).unwrap();
        sources.push(path);
    }
    let test = stubs.join("src/PlayBillingTest.java");
    fs::write(&test, include_str!("jvm/PlayBillingTest.java.tmpl")).unwrap();
    sources.push(test);
    let mut javac = jdk("javac");
    javac.args(["-nowarn", "-encoding", "UTF-8", "-proc:none", "-Xlint:none", "-d"]).arg(&stubs);
    run(javac.arg("-cp").arg(paths(&[&classes, &billing, &json, &android])).args(&sources));

    let mut java = jdk("java");
    let said = run(java.args(["-Dfile.encoding=UTF-8", "-cp"]).arg(paths(&[&stubs, &classes, &json, &billing, &android])).arg("dev.scion.runner.PlayBillingTest"));
    print!("{said}");
    assert_eq!(said.lines().filter(|line| line.starts_with("passed ")).count(), 15, "a scenario did not run");
}
