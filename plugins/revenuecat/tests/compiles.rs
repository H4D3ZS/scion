//! The Java half against RevenueCat's real library, 11.12.0.
//!
//! `cargo test -p scion-plugin-revenuecat --test compiles -- --ignored`. It fetches two archives of 7 MB together, each
//! held to its SHA-256, and needs a JDK 17 or later and an Android platform. It runs nothing: that needs an account.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const LIBRARIES: [(&str, &str); 2] = [
    (
        "https://repo1.maven.org/maven2/com/revenuecat/purchases/purchases/11.12.0/purchases-11.12.0.aar",
        "3be13a092144d372076bfd4383fadc0053e5d098c43c62d4689fd56e7e27279c",
    ),
    (
        "https://repo1.maven.org/maven2/org/jetbrains/kotlin/kotlin-stdlib/2.2.21/kotlin-stdlib-2.2.21.jar",
        "6558a3d233da56a20934b32159f9db5f86ed5816ef098f78a2c223dc6abb79dd",
    ),
];

fn run(command: &mut Command) -> String {
    let output = command.output().unwrap_or_else(|e| panic!("{command:?}: {e}"));
    let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "{command:?} ended with {}:\n{text}", output.status);
    text
}

fn fetched((url, sha256): (&str, &str), dir: &Path) -> PathBuf {
    let path = dir.join(url.rsplit('/').next().unwrap());
    let is_good = |path: &Path| path.is_file() && run(Command::new("shasum").args(["-a", "256"]).arg(path)).starts_with(sha256);
    if !is_good(&path) {
        run(Command::new("curl").args(["-sSfL", "--max-time", "60", "-o"]).arg(&path).arg(url));
        assert!(is_good(&path), "{url} is not the archive that was read when this was written");
    }
    path
}

#[test]
#[ignore = "fetches RevenueCat's library; needs a JDK and an Android platform"]
fn the_java_half_compiles_against_the_library() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("revenuecat");
    fs::create_dir_all(work.join("classes")).unwrap();
    let [library, kotlin] = LIBRARIES.map(|library| fetched(library, &work));
    run(Command::new("unzip").arg("-oq").arg(&library).arg("classes.jar").arg("-d").arg(&work));
    let sdk = std::env::var("ANDROID_HOME").map_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap()).join("Library/Android/sdk"), PathBuf::from);
    let mut platforms: Vec<PathBuf> = fs::read_dir(sdk.join("platforms")).expect("an Android platform").flatten().map(|dir| dir.path().join("android.jar")).collect();
    platforms.retain(|jar| jar.is_file());
    platforms.sort();
    let javac = std::env::var("JAVA_HOME").map_or_else(|_| PathBuf::from("javac"), |home| Path::new(&home).join("bin/javac"));
    let classpath = std::env::join_paths([platforms.pop().expect("an Android platform"), work.join("classes.jar"), kotlin]).unwrap();
    let runner = here.join("../../templates/android-runner/src/dev/scion/runner");
    let mut javac = Command::new(javac);
    javac.args(["-nowarn", "-source", "11", "-target", "11", "-encoding", "UTF-8", "-proc:none", "-Xlint:none", "-d"]).arg(work.join("classes")).arg("-cp").arg(classpath);
    run(javac.args([runner.join("ScionPlugin.java"), runner.join("ScionPlugins.java"), here.join("native/android/RevenuecatPlugin.java")]));
    assert!(work.join("classes/dev/scion/plugin/revenuecat/RevenuecatPlugin.class").is_file());
}
