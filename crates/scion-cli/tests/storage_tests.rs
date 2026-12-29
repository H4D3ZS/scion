//! `scion storage` and `scion clean` against a home directory of their own.
#![cfg(unix)]

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use serde_json::Value;

/// A home directory, a Cargo home and a project, so no test touches the real caches.
struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "scion-storage-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root);
        for dir in ["home", "cargo/targets", "app"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        Self(fs::canonicalize(root).unwrap())
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }

    fn file(&self, rel: &str, size: usize) -> PathBuf {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![0u8; size]).unwrap();
        path
    }

    fn scion(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_scion"))
            .args(args)
            .current_dir(self.path("app"))
            .env("HOME", self.path("home"))
            .env("CARGO_HOME", self.path("cargo"))
            .env("SCION_CACHE_MAX_GB", "0")
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("SCION_BUILD_LOCK_TOKEN")
            .env_remove("SCION_BUILD_LOCK_TIMEOUT")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    /// `scion storage clean --cargo --json`, whose output is one JSON document.
    fn clean(&self, more: &[&str]) -> Value {
        let mut args = vec!["storage", "clean", "--cargo", "--json"];
        args.extend(more);
        let out = self.scion(&args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// Makes `app` a library called `name`.
    fn project(&self, name: &str) {
        let manifest = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n");
        fs::write(self.path("app/Cargo.toml"), manifest).unwrap();
        self.file("app/src/lib.rs", 0);
    }

    /// `scion build-lock run -- <command>`, with the toolchain this test was built by.
    fn locked(&self, command: &[&str]) -> String {
        let rustup = std::env::var_os("RUSTUP_HOME")
            .map_or_else(|| std::env::home_dir().unwrap().join(".rustup"), PathBuf::from);
        let out = Command::new(env!("CARGO_BIN_EXE_scion"))
            .args(["build-lock", "run", "--"])
            .args(command)
            .current_dir(self.path("app"))
            .env("HOME", self.path("home"))
            .env("CARGO_HOME", self.path("cargo"))
            .env("RUSTUP_HOME", rustup)
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("SCION_BUILD_LOCK_TOKEN")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{stderr}");
        stderr
    }
}

/// Makes everything in `dir` look two hours old.
fn age(dir: &Path) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            age(&path);
        }
        let then = SystemTime::now() - Duration::from_secs(2 * 60 * 60);
        File::open(&path).unwrap().set_modified(then).unwrap();
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn an_incremental_cache_goes_only_while_cargos_own_lock_is_free() {
    let sandbox = Sandbox::new();
    let root = "cargo/targets/app-0123abcd";
    // One profile for each Cargo: the fork and upstream name their locks differently.
    let profiles = [
        ("debug", ".cargo-build-lock"),
        ("aarch64-apple-ios/debug", ".cargo-lock"),
    ];
    let caches = profiles.map(|(profile, _)| {
        sandbox.file(
            &format!("{root}/{profile}/incremental/a/dep-graph.bin"),
            100,
        )
    });
    let locks = profiles.map(|(profile, lock)| {
        File::open(sandbox.file(&format!("{root}/{profile}/{lock}"), 0)).unwrap()
    });
    let unit = sandbox.file(&format!("{root}/debug/deps/app"), 100);
    let release = sandbox.file(&format!("{root}/release/incremental/a/dep-graph.bin"), 100);
    sandbox.file(&format!("{root}/release/.cargo-lock"), 0);
    let unlockable = sandbox.file(
        &format!("{root}/wasm32-unknown-unknown/debug/incremental/a/dep-graph.bin"),
        100,
    );

    for lock in &locks {
        lock.lock().unwrap();
    }
    let report = sandbox.clean(&[]);
    assert_eq!(
        report["cargo"]["reclaimed"].as_array().unwrap().len(),
        0,
        "{report}"
    );
    assert_eq!(
        report["cargo"]["kept"].as_array().unwrap().len(),
        3,
        "{report}"
    );
    assert!(caches.iter().all(|cache| cache.is_file()));

    drop(locks);
    let report = sandbox.clean(&["--dry-run"]);
    assert_eq!(
        report["cargo"]["reclaimed"].as_array().unwrap().len(),
        2,
        "{report}"
    );
    assert!(
        caches.iter().all(|cache| cache.is_file()),
        "a dry run deletes nothing"
    );
    let report = sandbox.clean(&[]);
    assert_eq!(
        report["cargo"]["reclaimed"].as_array().unwrap().len(),
        2,
        "{report}"
    );
    assert!(!caches.iter().any(|cache| cache.exists()));
    assert!(unit.is_file() && release.is_file() && unlockable.is_file());
}

/// The compiled units share the object files that the last edit did not change.
#[test]
fn what_a_unit_still_holds_is_not_reported_as_freed() {
    let sandbox = Sandbox::new();
    let profile = "cargo/targets/app-0123abcd/debug";
    sandbox.file(&format!("{profile}/.cargo-build-lock"), 0);
    sandbox.file(&format!("{profile}/incremental/a/dep-graph.bin"), 100);
    let shared = sandbox.file(&format!("{profile}/incremental/a/same.o"), 1 << 20);
    let unit = sandbox.path(&format!("{profile}/unit.o"));
    fs::hard_link(&shared, &unit).unwrap();

    let report = sandbox.clean(&[]);
    let freed = report["cargo"]["reclaimed"][0]["bytes"].as_u64().unwrap();
    assert!((100..1 << 20).contains(&freed), "{report}");
    assert!(unit.is_file() && !shared.exists());
}

/// `demo-app` is a name anybody can give a project.
#[test]
fn a_workspace_named_like_a_test_fixture_is_kept() {
    let sandbox = Sandbox::new();
    let root = "cargo/targets/demo-c92895c9";
    sandbox.file(&format!("{root}/debug/.cargo-build-lock"), 0);
    let kept = [
        sandbox.file(&format!("{root}/debug/deps/demo"), 100),
        sandbox.file(&format!("{root}/release/demo"), 100),
    ];
    let report = sandbox.clean(&["--all"]);
    assert_eq!(
        report["cargo"]["reclaimed"].as_array().unwrap().len(),
        0,
        "{report}"
    );
    assert!(kept.iter().all(|file| file.is_file()));
}

#[test]
fn a_linked_cache_is_not_followed() {
    let sandbox = Sandbox::new();
    let precious = sandbox.file("elsewhere/debug/incremental/data", 100);
    sandbox.file("elsewhere/debug/.cargo-lock", 0);
    std::os::unix::fs::symlink(
        sandbox.path("elsewhere"),
        sandbox.path("cargo/targets/app-0123abcd"),
    )
    .unwrap();
    let report = sandbox.clean(&[]);
    assert_eq!(
        report["cargo"]["reclaimed"].as_array().unwrap().len(),
        0,
        "{report}"
    );
    assert!(precious.is_file());
}

#[test]
fn a_preflight_fails_when_the_reserve_would_not_stay_free() {
    let sandbox = Sandbox::new();
    for (reserve, code) in [("0", 0), ("1000000", 1)] {
        assert!(sandbox.scion(&["storage", "budget", "--min-free-gb", reserve]).status.success());
        for args in [&["storage", "preflight"][..], &["storage", "preflight", "--json"]] {
            assert_eq!(sandbox.scion(args).status.code(), Some(code), "{args:?} with {reserve} GiB in reserve");
        }
    }
}

#[test]
fn a_deliberate_clean_is_recorded() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(sandbox.path("app/target")).unwrap();
    fs::write(
        sandbox.path("app/target/CACHEDIR.TAG"),
        "# This file is a cache directory tag created by cargo.\n",
    )
    .unwrap();
    sandbox.file("app/target/aarch64-apple-ios/debug/deps/app", 100);
    let out = sandbox.scion(&["clean"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let history = fs::read_to_string(sandbox.path("home/.scion/artifact-history.json")).unwrap();
    let history: Value = serde_json::from_str(&history).unwrap();
    assert_eq!(
        history["targets"]["app/aarch64-apple-ios"]["outcome"], "cleaned",
        "{history}"
    );
}

/// The record comes from a real build, and the root is the one Cargo chose.
#[test]
fn a_deleted_project_takes_its_build_directory_along() {
    let sandbox = Sandbox::new();
    sandbox.project("gone");
    sandbox.locked(&["cargo", "build", "--offline"]);
    let records: Vec<_> = fs::read_dir(sandbox.path("home/.scion/origins")).unwrap().collect();
    assert_eq!(records.len(), 1);

    let reclaim = |more: &[&str]| -> Value {
        let mut args = vec!["storage", "reclaim", "--json"];
        args.extend(more);
        let out = sandbox.scion(&args);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let of_app = |report: &Value| {
        let items = report["items"].as_array().unwrap().clone();
        items.into_iter().find(|i| i["path"].as_str().unwrap().contains("/gone-"))
    };
    // Upstream Cargo keeps everything in the project, so there is nothing to clean up.
    let Some(item) = of_app(&reclaim(&[])) else {
        assert!(sandbox.path("app/target/debug").is_dir());
        return;
    };
    let root = PathBuf::from(item["path"].as_str().unwrap());
    assert_eq!(item["state"], "protected", "{item}");

    // The command runs in the project directory, so only the workspace in it disappears.
    fs::rename(sandbox.path("app"), sandbox.path("moved")).unwrap();
    fs::create_dir(sandbox.path("other")).unwrap();
    let run = |args: &[&str]| -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_scion"))
            .args(["storage", "reclaim", "--json"])
            .args(args)
            .current_dir(sandbox.path("other"))
            .env("HOME", sandbox.path("home"))
            .env("CARGO_HOME", sandbox.path("cargo"))
            .env_remove("SCION_BUILD_LOCK_TOKEN")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let report = run(&[]);
    assert_eq!(of_app(&report).unwrap()["state"], "reclaimable", "{report:#}");
    assert!(root.is_dir(), "without --apply nothing is deleted");
    let report = run(&["--apply"]);
    assert_eq!(of_app(&report).unwrap()["state"], "reclaimed", "{report:#}");
    assert!(!root.exists());
}

/// The shared-store Cargo gives every version of the sources a unit of its own and removes none.
#[test]
fn a_finished_build_removes_what_edits_left_more_than_an_hour_ago() {
    let sandbox = Sandbox::new();
    sandbox.project("edited");
    let build = |source: &str| {
        fs::write(sandbox.path("app/src/lib.rs"), source).unwrap();
        sandbox.locked(&["cargo", "build", "--offline"])
    };
    let units = || {
        let roots = fs::read_dir(sandbox.path("cargo/targets")).unwrap();
        let units = roots.filter_map(|root| fs::read_dir(root.unwrap().path().join("debug/build/edited")).ok());
        units.flatten().filter(|entry| entry.as_ref().unwrap().path().is_dir()).count()
    };
    build("pub fn one() {}");
    if units() == 0 {
        return; // Upstream Cargo replaces them.
    }
    build("pub fn two() {}");
    assert_eq!(units(), 2, "what was built within the hour stays");

    age(&sandbox.path("cargo/targets"));
    age(&sandbox.path("home/.scion/build-cleaned"));
    let said = build("pub fn three() {}");
    assert_eq!(units(), 1, "{said}");
    assert!(said.contains("scion: removed 2 old build unit(s)"), "{said}");
    assert!(!build("pub fn three() {}").contains("Compiling"));

    // A nested command leaves it to the one that holds the lock.
    let marks = sandbox.path("home/.scion/build-cleaned");
    fs::remove_dir_all(&marks).unwrap();
    let scion = env!("CARGO_BIN_EXE_scion");
    sandbox.locked(&["sh", "-c", &format!("'{scion}' build-lock run -- true && ! [ -e '{}' ]", marks.display())]);
    assert!(marks.is_dir());
}

/// Cargo runs the doctests last, with what the build script wrote before the first test ran.
#[test]
fn a_scion_that_a_test_starts_leaves_the_build_of_the_cargo_running_it() {
    let sandbox = Sandbox::new();
    sandbox.project("tested");
    let script = "println!(\"cargo::rerun-if-changed=src\"); std::fs::write(std::path::Path::new(&std::env::var(\"OUT_DIR\").unwrap()).join(\"said\"), \"\").unwrap();";
    fs::write(sandbox.path("app/build.rs"), format!("fn main() {{ {script} }}")).unwrap();
    let test = |more: &str| {
        let source = format!(
            "#![doc = include_str!(concat!(env!(\"OUT_DIR\"), \"/said\"))]\n{more}\n#[test]\nfn nested() {{\n    let scion = std::process::Command::new({:?}).args([\"build-lock\", \"run\", \"--\", \"true\"]).status();\n    assert!(scion.unwrap().success());\n}}\n",
            env!("CARGO_BIN_EXE_scion")
        );
        fs::write(sandbox.path("app/src/lib.rs"), source).unwrap();
        let rustup = std::env::var_os("RUSTUP_HOME")
            .map_or_else(|| std::env::home_dir().unwrap().join(".rustup"), PathBuf::from);
        let out = Command::new("cargo")
            .args(["test", "--offline"])
            .current_dir(sandbox.path("app"))
            .env("HOME", sandbox.path("home"))
            .env("CARGO_HOME", sandbox.path("cargo"))
            .env("RUSTUP_HOME", rustup)
            .env("CARGO_BUILD_GC_ENABLED", "false")
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("SCION_BUILD_LOCK_TOKEN")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    let marks = sandbox.path("home/.scion/build-cleaned");
    test("pub fn one() {}");
    age(&sandbox.path("cargo/targets"));
    test("pub fn two() {}");
    let _ = fs::remove_dir_all(&marks);
    // Cargo finds the first version's build as it left it, now older than the second's.
    test("pub fn one() {}");
    assert!(!marks.exists());
}

/// `scion storage guard` with the free disk capped at `free_gib`, which may change while it runs.
fn guard(sandbox: &Sandbox, free_gib: u64, args: &[&str]) -> std::process::Child {
    simulate_free(sandbox, free_gib);
    Command::new(env!("CARGO_BIN_EXE_scion"))
        .args(["storage", "guard"])
        .args(args)
        .current_dir(sandbox.path("app"))
        .env("HOME", sandbox.path("home"))
        .env("CARGO_HOME", sandbox.path("cargo"))
        .env("SCION_STORAGE_SIMULATED_FREE", sandbox.path("free"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

fn simulate_free(sandbox: &Sandbox, gib: u64) {
    // Renamed into place, so the guard never reads half a number.
    fs::write(sandbox.path("free.new"), (gib << 30).to_string()).unwrap();
    fs::rename(sandbox.path("free.new"), sandbox.path("free")).unwrap();
}

/// The reserve these tests keep: one that the real disk of any machine that builds Scion has.
const RESERVE: [&str; 2] = ["--need-gb", "0.1"];

fn small_reserve(sandbox: &Sandbox) {
    sandbox.file("home/.scion/storage.json", 0);
    fs::write(
        sandbox.path("home/.scion/storage.json"),
        r#"{"max_gb":8.0,"build_gb":20.0,"min_free_gb":2.0}"#,
    )
    .unwrap();
}

#[test]
fn guard_refuses_to_start_what_would_break_the_reserve() {
    let sandbox = Sandbox::new();
    small_reserve(&sandbox);
    let touch = ["--", "touch", "started"];
    let run = |free, args: &[&str]| {
        let out = guard(&sandbox, free, &[args, &touch[..]].concat())
            .wait_with_output()
            .unwrap();
        let started = fs::remove_file(sandbox.path("app/started")).is_ok();
        (out.status.code().unwrap(), started)
    };
    assert_eq!(run(5, &RESERVE), (0, true));
    assert_eq!(
        run(5, &["--need-gb", "3.5"]),
        (75, false),
        "the projection breaks the reserve"
    );
    assert_eq!(run(2, &RESERVE), (75, false), "below 1.5 times the reserve");
    assert_eq!(run(1, &RESERVE), (75, false), "below the reserve");
    assert_eq!(run(3, &RESERVE), (0, true));
    assert_eq!(
        run(3, &["--need-gb", "0.1", "--batch"]),
        (75, false),
        "no batch below twice the reserve"
    );
    assert_eq!(
        run(5, &["--need-gb", "0.1", "--min-free-gb", "4"]),
        (75, false),
        "a stricter reserve"
    );
    assert_eq!(
        run(3, &["--need-gb", "0.1", "--min-free-gb", "0"]),
        (0, true)
    );
    assert_eq!(
        run(1, &["--need-gb", "0", "--min-free-gb", "0"]),
        (75, false),
        "the flag cannot lower it"
    );
    fs::remove_file(sandbox.path("free")).unwrap();
    let out = guard(&sandbox, 5, &RESERVE).wait_with_output().unwrap();
    assert!(out.status.success(), "without a command it only answers");
}

#[test]
fn guard_ends_the_command_and_its_children_when_the_reserve_is_reached() {
    let sandbox = Sandbox::new();
    small_reserve(&sandbox);
    let script = "(while :; do date > beat; sleep 0.1; done) & echo $! > child; wait";
    let args = [
        "--need-gb",
        "0.1",
        "--log",
        "guard.jsonl",
        "--",
        "sh",
        "-c",
        script,
    ];
    let guard = guard(&sandbox, 5, &args);
    let child = sandbox.path("app/child");
    for _ in 0..100 {
        if fs::read_to_string(&child).is_ok_and(|pid| !pid.trim().is_empty()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    simulate_free(&sandbox, 1);
    let out = guard.wait_with_output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(75),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let pid = fs::read_to_string(child).unwrap();
    let alive = Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(!alive.success(), "the grandchild still runs");
    let log = fs::read_to_string(sandbox.path("app/guard.jsonl")).unwrap();
    let row: Value = serde_json::from_str(log.trim()).unwrap();
    assert_eq!(row["outcome"], "stopped");
    assert_eq!(row["free_lowest"], 1u64 << 30);
}

#[test]
fn guard_passes_the_exit_code_on() {
    let sandbox = Sandbox::new();
    small_reserve(&sandbox);
    let out = guard(&sandbox, 5, &["--need-gb", "0", "--", "sh", "-c", "exit 7"])
        .wait_with_output()
        .unwrap();
    assert_eq!(out.status.code(), Some(7));
}

#[test]
fn a_simulated_limit_never_adds_free_disk() {
    let sandbox = Sandbox::new();
    // An exbibyte is asked for and an exbibyte is simulated: the real disk decides.
    let out = guard(
        &sandbox,
        1 << 30,
        &["--need-gb", "1000000", "--", "touch", "started"],
    );
    assert_eq!(out.wait_with_output().unwrap().status.code(), Some(75));
    assert!(!sandbox.path("app/started").exists());
}

#[test]
fn storage_and_every_subcommand_of_it_print_their_usage() {
    let sandbox = Sandbox::new();
    for args in [
        &["storage", "--help"][..],
        &["storage", "-h"],
        &["storage", "help"],
        &["storage", "inspect", "--help"],
        &["storage", "clean", "--help"],
        &["storage", "reclaim", "--help"],
        &["storage", "duplicates", "--help"],
        &["storage", "budget", "--help"],
        &["storage", "preflight", "--help"],
        &["storage", "guard", "--help"],
    ] {
        let out = sandbox.scion(args);
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "{args:?}");
        assert!(text.contains("scion storage"), "{args:?}: {text}");
    }
    let root = sandbox.scion(&["--help"]);
    assert!(String::from_utf8_lossy(&root.stdout).contains("    storage "));
}

#[test]
fn help_after_a_double_dash_goes_to_the_guarded_command() {
    let sandbox = Sandbox::new();
    small_reserve(&sandbox);
    let out = guard(
        &sandbox,
        5,
        &["--need-gb", "0", "--", "sh", "-c", "echo $1", "sh", "--help"],
    )
    .wait_with_output()
    .unwrap();
    assert!(out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains("scion storage guard"));
}
