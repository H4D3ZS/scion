//! Runs `ScionNotifications.java`, `ScionNotificationReceiver.java`, `ScionAnswers.java` and `ScionLaunch.java` on a desktop JVM, over the
//! stand-ins for Android in `tests/jvm/notifications.txt`. They refuse what the platform's documentation says it refuses, so this
//! shows what the runner asks of Android and keeps for itself, and not that Android does it: that is
//! `scripts/android-notifications.sh`, on an emulator.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_jdk_bin(tool: &str) -> Option<PathBuf> {
    if let Ok(home) = std::env::var("JAVA_HOME") {
        let p = Path::new(&home).join("bin").join(tool);
        if p.is_file() {
            return Some(p);
        }
    }
    let output = Command::new("which").arg(tool).output().ok()?;
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (output.status.success() && !path.is_empty()).then(|| PathBuf::from(path))
}

/// Writes the stand-ins below `dir` and returns where they are.
fn stand_ins(dir: &Path) -> Vec<PathBuf> {
    let parts = include_str!("jvm/notifications.txt").split("\n=== ").skip(1);
    parts
        .map(|part| {
            let (name, source) = part.split_once('\n').unwrap();
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, source).unwrap();
            path
        })
        .collect()
}

#[test]
fn notifications_wait_over_a_restart_and_their_buttons_reach_rust() {
    let (Some(javac), Some(java)) = (find_jdk_bin("javac"), find_jdk_bin("java")) else {
        assert!(std::env::var_os("SCION_REQUIRE_JVM").is_none(), "SCION_REQUIRE_JVM is set and no JDK was found");
        eprintln!("skipping the JVM test of notifications: no JDK found (SCION_REQUIRE_JVM=1 makes this a failure)");
        return;
    };
    let dir = std::env::temp_dir().join(format!("scion-notifications-jvm-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let runner = here.join("../../templates/android-runner/src/dev/scion/runner");
    let mut sources: Vec<_> = ["ScionAnswers.java", "ScionLaunch.java", "ScionNotifications.java", "ScionStart.java"].iter().map(|file| runner.join(file)).collect();
    sources.extend(stand_ins(&dir.join("src")));

    // The natives have no library here, so they tell the harness.
    let mut receiver = fs::read_to_string(runner.join("ScionNotificationReceiver.java")).unwrap();
    for (native, heard) in [
        (
            "    private static native void nativeResponse(\n            Context app, long run, String key, String id, String button, String text, String link, String payload);",
            "    private static void nativeResponse(Context app, long run, String key, String id, String button, String text, String link, String payload) {\n\
             \x20       Harness.HEARD.add(\"response \" + id + \" \" + button + \" \" + text + \" \" + link + \" \" + payload\n\
             \x20       + (new java.io.File(ScionAnswers.folder(app), key + \".json\").isFile() ? \" on disk\" : \"\")); finished(run); finished(run); }",
        ),
        (
            "    private static native void nativeMessage(Context app, long run, String payload, String shown);",
            "    private static void nativeMessage(Context app, long run, String payload, String shown) {\n\
             \x20       if (payload.equals(\"broken\")) throw new UnsatisfiedLinkError(\"nativeMessage\");\n\
             \x20       Harness.HEARD.add(\"message \" + payload + \" \" + shown); finished(run); }",
        ),
        (
            "    private static native void nativeAgain(Context app, long run);",
            "    private static void nativeAgain(Context app, long run) { Harness.HEARD.add(\"again\"); finished(run); }",
        ),
        (
            "    private static native void nativeToken(Context app, String token, String failure);",
            "    private static void nativeToken(Context app, String token, String failure) {}",
        ),
    ] {
        assert_eq!(receiver.matches(native).count(), 1, "{native}");
        receiver = receiver.replace(native, heard);
    }
    let changed = dir.join("src/ScionNotificationReceiver.java");
    fs::write(&changed, receiver).unwrap();
    sources.push(changed);

    let run = |command: &mut Command| {
        let out = command.current_dir(&dir).output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{said}");
        said
    };
    let classes = dir.join("classes");
    run(Command::new(javac).args(["-Xlint:-options", "--release", "11", "-d"]).arg(&classes).args(&sources));
    let said = run(Command::new(java).arg("-cp").arg(&classes).arg("dev.scion.runner.Harness"));
    assert!(said.lines().any(|line| line == "OK"), "{said}");
    let _ = fs::remove_dir_all(&dir);
}
