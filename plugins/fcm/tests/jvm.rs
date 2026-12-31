//! `native/android/*.java` compiled against the real library, version 26.0.3, and run on a desktop JVM.
//!
//! `cargo test -p scion-plugin-fcm --test jvm -- --ignored`. It fetches four archives of 1.5 MB together, each held to
//! its SHA-256, and needs a JDK 17 or later and an Android platform. It needs no phone and no Firebase project, and
//! asks Google for nothing but the archives.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const GOOGLE: &str = "https://dl.google.com/android/maven2/";
/// The library, and those of its own that the two classes run on.
const ARCHIVES: [(&str, &str); 3] = [
    ("com/google/firebase/firebase-messaging/26.0.3/firebase-messaging-26.0.3.aar", "ba602eaf3086ec20423470d32936899e00ce18ef981bf64c658c7a6c0869a886"),
    ("com/google/android/gms/play-services-tasks/18.4.1/play-services-tasks-18.4.1.aar", "e8e3a012e50209f80ce2d988ad3b31927d20fee155d0b6538859bc0d903673d2"),
    ("com/google/android/gms/play-services-basement/18.9.0/play-services-basement-18.9.0.aar", "c6ed7236b1b3ce0296b508a5c0a09108fd52d83559d35cad2639505cd04ab255"),
];
const COLLECTION: (&str, &str) = ("androidx/collection/collection/1.1.0/collection-1.1.0.jar", "632a0e5407461de774409352940e292a291037724207a787820c77daf7d33b72");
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
fn fetched(url: &str, sha256: &str, dir: &Path) -> PathBuf {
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

#[test]
#[ignore = "fetches the messaging library; needs a JDK and an Android platform"]
fn what_the_library_brings_reaches_the_runner() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fcm");
    let (stubs, classes) = (work.join("stubs"), work.join("classes"));
    for dir in [&stubs, &classes] {
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir).unwrap();
    }
    let mut libraries = vec![fetched(&format!("{GOOGLE}{}", COLLECTION.0), COLLECTION.1, &work)];
    for (path, sha256) in ARCHIVES {
        let aar = fetched(&format!("{GOOGLE}{path}"), sha256, &work);
        let into = work.join(aar.file_stem().unwrap());
        run(Command::new("unzip").args(["-oq"]).arg(&aar).arg("classes.jar").arg("-d").arg(&into));
        libraries.push(into.join("classes.jar"));
    }
    let (json, android) = (fetched(JSON.0, JSON.1, &work), android_jar());
    let paths = |first: &[&Path]| {
        let all = first.iter().map(|path| path.to_path_buf()).chain(libraries.iter().cloned()).chain([android.clone()]);
        std::env::join_paths(all).unwrap()
    };

    // As a build compiles it: against the platform, the library and the runner, and nothing else.
    let runner = here.join("../../templates/android-runner/src/dev/scion/runner");
    let mut javac = jdk("javac");
    javac.args(["-nowarn", "-source", "11", "-target", "11", "-encoding", "UTF-8", "-proc:none", "-Xlint:none", "-d"]).arg(&classes);
    javac.arg("-cp").arg(paths(&[])).arg("-sourcepath").arg(here.join("../../templates/android-runner/src"));
    javac.args([runner.join("ScionPlugin.java"), runner.join("ScionNotificationReceiver.java")]);
    run(javac.args(["FcmPlugin.java", "ScionMessagingService.java"].map(|file| here.join("native/android").join(file))));

    let mut sources = Vec::new();
    for part in include_str!("jvm/stubs.txt").split("=== ").skip(1) {
        let (name, source) = part.split_once('\n').unwrap();
        let path = stubs.join("src").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, source).unwrap();
        sources.push(path);
    }
    let test = stubs.join("src/FcmTest.java");
    fs::write(&test, include_str!("jvm/FcmTest.java.tmpl")).unwrap();
    sources.push(test);
    let mut javac = jdk("javac");
    javac.args(["-nowarn", "-encoding", "UTF-8", "-proc:none", "-Xlint:none", "-d"]).arg(&stubs);
    run(javac.arg("-cp").arg(paths(&[&classes, &json])).args(&sources));

    let mut java = jdk("java");
    let said = run(java.args(["-Dfile.encoding=UTF-8", "-cp"]).arg(paths(&[&stubs, &classes, &json])).arg("dev.scion.runner.FcmTest"));
    print!("{said}");
    assert_eq!(said.lines().filter(|line| line.starts_with("passed ")).count(), 8, "a scenario did not run");
}
