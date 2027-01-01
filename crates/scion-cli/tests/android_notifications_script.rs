//! `scripts/android-notifications.sh` passes nothing that it has not looked at. It ran once against an `adb` that answered
//! nothing, and 23 of its lines said that all was well: "nothing waits" is true of a list that could not be read.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

#[test]
fn nothing_passes_when_nothing_can_be_read() {
    let dir = std::env::temp_dir().join(format!("scion-blind-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let program = |name: &str, body: &str| {
        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/bash\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    // An emulator that says that it is one, is root and has the app, and answers nothing else.
    program("adb", r#"case "$*" in *qemu*|*boot_completed*) echo 1;; *"id -u"*) echo 0;; *"pm path"*) echo package:/base.apk;; esac"#);
    program("cargo", "exit 0");
    program("sleep", "exit 0");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/android-notifications.sh");
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
    let run = |parts: &[&str]| {
        let out = Command::new("bash").arg(&script).arg("emulator-0").args(parts).env("PATH", &path).env("TMPDIR", &dir).output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned())
    };
    // Without the two parts that start a server.
    let parts = ["whose", "many", "answers", "strangers", "shared", "accounts", "reminders", "clock", "stop", "taps", "restart", "late"];
    let (code, said) = run(&parts);
    let of = |what: &str| said.lines().filter(|line| line.starts_with(what)).count();
    assert_eq!((code, of("passed"), of("measured")), (Some(1), 0, 0), "{said}");
    assert!(of("failed") > 60, "{said}");
    for part in parts {
        assert!(said.contains(&format!("--- {part}\n")), "{part}");
    }
    assert_eq!(run(&["tapps"]).0, Some(2), "a part that is not there is no part that passed");
    let _ = fs::remove_dir_all(dir);
}
