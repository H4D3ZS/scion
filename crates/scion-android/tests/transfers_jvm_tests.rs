//! Runs `ScionTransfers.java`, `ScionShared.java` and `ScionFiles.java` on a desktop JVM, over the stand-ins for Android in
//! `tests/jvm`. Transfers go to a server in the same program, over real connections; when Android gives a job its time, and
//! which apps are in the share sheet, is not shown here.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn jdk(tool: &str) -> Option<PathBuf> {
    let home = std::env::var_os("JAVA_HOME").map(|home| Path::new(&home).join("bin").join(tool)).filter(|path| path.is_file());
    home.or_else(|| {
        let found = Command::new("which").arg(tool).output().ok().filter(|out| out.status.success())?;
        Some(PathBuf::from(String::from_utf8_lossy(&found.stdout).trim()))
    })
}

fn parts(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.split("\n=== ").skip(1).map(|part| part.split_once('\n').unwrap())
}

/// Compiles `runner`, each a class of the runner's with its native method and what stands for it, with the stand-ins of
/// `own`, and runs the harness among them.
fn harness(name: &str, own: &str, runner: &[(&str, Option<(&str, &str)>)]) {
    let (Some(javac), Some(java)) = (jdk("javac"), jdk("java")) else {
        assert!(std::env::var_os("SCION_REQUIRE_JVM").is_none(), "SCION_REQUIRE_JVM is set and no JDK was found");
        eprintln!("skipping the JVM test of {name}: no JDK found (SCION_REQUIRE_JVM=1 makes this a failure)");
        return;
    };
    let dir = std::env::temp_dir().join(format!("scion-{name}-jvm-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    // JSON, the log and the environment are those of the other harness.
    let shared = ["org/json/", "android/util/", "android/system/"];
    let mut files: BTreeMap<String, String> = parts(include_str!("jvm/notifications.txt"))
        .filter(|(name, _)| shared.iter().any(|folder| name.starts_with(folder)))
        .chain(parts(own))
        .map(|(name, text)| (name.to_owned(), text.to_owned()))
        .collect();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates/android-runner/src/dev/scion/runner");
    for (class, native) in runner {
        let mut source = fs::read_to_string(folder.join(format!("{class}.java"))).unwrap();
        if let Some((native, stands_for_it)) = native {
            assert_eq!(source.matches(native).count(), 1, "{class}: {native}");
            source = source.replace(native, stands_for_it);
        }
        files.insert(format!("dev/scion/runner/{class}.java"), source);
    }
    let mut sources = Vec::new();
    for (name, text) in files {
        let path = dir.join("src").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        sources.push(path);
    }
    let run = |command: &mut Command| {
        let out = command.current_dir(&dir).output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{said}");
        said
    };
    let classes = dir.join("classes");
    run(Command::new(javac).args(["-Xlint:-options", "-d"]).arg(&classes).args(&sources));
    let said = run(Command::new(java).arg("-cp").arg(&classes).arg("dev.scion.runner.Harness"));
    assert!(said.lines().any(|line| line == "OK"), "{said}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_transfer_goes_on_from_where_it_was_and_says_how_it_ended() {
    let native = "private static native void nativeEvent(Context app, String label, int how, long a, long b, String text);";
    let told = "private static void nativeEvent(Context app, String label, int how, long a, long b, String text) { Harness.event(label, how, a, b, text); }";
    harness("transfers", include_str!("jvm/transfers.txt"), &[("ScionTransfers", Some((native, told))), ("ScionStart", None)]);
}

/// The activity is exported, so whatever is in the intent may be from anybody.
#[test]
fn what_is_shared_is_copied_whole_and_never_from_this_app() {
    let native = "private static native void nativeReceived();";
    let told = "private static void nativeReceived() { Harness.HEARD.add(\"received\"); }";
    let runner = [("ScionShared", Some((native, told))), ("ScionFiles", None), ("ScionPicks", None), ("ScionStart", None)];
    harness("shared", include_str!("jvm/shared.txt"), &runner);
}
