//! A check that did not run cannot be read as one that passed, in any receipt of `scion check`.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use scion_cli::check::{CheckDiagnostic, CheckOutcome, CheckReport, GateCheck, GateStatus, Skip, run_check, run_check_strict, run_check_strict_read_only};

/// Every check there is. One that has no line in a receipt did not run either, and nothing would say so.
const CHECKS: [&str; 12] = [
    "static_rules", "layers", "crates_read", "modules", "limits", "docs_sync", "release_binary_audit", "sdk_consistency", "cargo_check", "cargo_check_devices",
    "android_sdk", "xcode",
];

struct Project(PathBuf);

impl Project {
    /// A workspace with a domain crate, so that every static check has something to look at.
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("scion_p0_receipt_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let project = Self(dir);
        project.write("Cargo.toml", "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n");
        project.write(
            "crates/domain-cart/Cargo.toml",
            "[package]\nname = \"domain-cart\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        );
        project.write("Cargo.lock", "version = 4\n\n[[package]]\nname = \"domain-cart\"\nversion = \"0.1.0\"\n");
        project.write("crates/domain-cart/src/lib.rs", "pub fn total(cents: i64) -> i64 {\n    cents\n}\n");
        project.write("scion.toml", "[sdk]\nenabled = [\"haptics\"]\n");
        project
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        scion_cli::build_cache::forget_build_files(&self.0);
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn line<'a>(report: &'a CheckReport, name: &str) -> &'a GateCheck {
    report.receipt.checks.iter().find(|check| check.name == name).unwrap_or_else(|| panic!("no line for {name}"))
}

/// What holds for every receipt.
fn assert_honest(report: &CheckReport) {
    let names: Vec<&str> = report.receipt.checks.iter().map(|check| check.name).collect();
    assert_eq!(names, CHECKS, "a check has no line, or a new one is missing from this test");
    // What could not be read is an error, in every mode.
    let unread = report.diagnostics.iter().any(|found| found.code == "SCION028");
    assert_eq!(unread, report.receipt.checks.iter().any(|check| check.detail.starts_with("NOT COMPLETE: ")));
    assert!(!unread || (report.status == GateStatus::Fail && !report.passed));
    for check in &report.receipt.checks {
        let word = match check.skip {
            None => {
                assert_ne!(check.outcome, CheckOutcome::Skipped, "{check:?} does not say why");
                continue;
            }
            Some(Skip::NotRun) => {
                assert_ne!(report.status, GateStatus::Pass, "{check:?} did not run, and the gate passes");
                "NOT RUN: "
            }
            Some(Skip::NotAskedFor) => "not asked for: ",
            Some(Skip::NothingToCheck) => "nothing to check: ",
            Some(Skip::NotExecuted) => "not executed: ",
        };
        assert_eq!(check.outcome, CheckOutcome::Skipped, "{check:?}");
        assert!(check.detail.starts_with(word), "{check:?}");
    }
}

/// `check` could not read all it is for: an error that names `what`, with or without `--strict`.
fn assert_incomplete(project: &Project, check: &str, what: &str, modes: &[fn(&Project) -> CheckReport]) {
    for mode in modes {
        let report = mode(project);
        assert_honest(&report);
        let line = line(&report, check);
        assert!(line.outcome == CheckOutcome::Fail && line.detail.starts_with("NOT COMPLETE: "), "{line:?}");
        let named = |found: &CheckDiagnostic| found.code == "SCION028" && found.message.contains(what);
        assert!(report.diagnostics.iter().any(named), "{:?}", report.diagnostics);
    }
}

const DEFAULT: fn(&Project) -> CheckReport = |project| run_check(&project.0, false);
const STRICT: fn(&Project) -> CheckReport = |project| run_check_strict(&project.0, false);
const READ_ONLY: fn(&Project) -> CheckReport = |project| run_check_strict_read_only(&project.0);

#[test]
fn every_check_has_a_line_that_says_what_it_did() {
    let project = Project::new("lines");
    let report = run_check(&project.0, false);
    assert_honest(&report);
    for ran in ["static_rules", "layers"] {
        assert_eq!(line(&report, ran).outcome, CheckOutcome::Pass, "{:?}", line(&report, ran));
    }
    for name in ["crates_read", "docs_sync", "release_binary_audit", "sdk_consistency", "cargo_check"] {
        assert_eq!(line(&report, name).skip, Some(Skip::NotAskedFor));
    }
    let report = run_check_strict(&project.0, true);
    assert_honest(&report);
    assert_eq!(line(&report, "cargo_check").outcome, CheckOutcome::Pass, "{:?}", report.diagnostics);
    assert_eq!(line(&report, "sdk_consistency").outcome, CheckOutcome::Pass);
    assert!(line(&report, "crates_read").detail.contains("all 1 crates"), "{:?}", line(&report, "crates_read"));
    assert_eq!(line(&report, "docs_sync").skip, Some(Skip::NothingToCheck));
}

#[test]
fn the_layer_rules_that_could_not_read_the_crates_did_not_pass() {
    let project = Project::new("layers");
    project.write("Cargo.toml", "[workspace]\nmembers = [\"missing\"]\n");
    assert_incomplete(&project, "layers", "missing", &[DEFAULT, STRICT, READ_ONLY]);
    // The root is a package too, so that the crates found are not simply none.
    project.write(
        "Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\nmembers = [\"missing\"]\n",
    );
    project.write("src/lib.rs", "");
    assert_incomplete(&project, "layers", "missing", &[DEFAULT, STRICT, READ_ONLY]);
}

/// Whatever way Cargo accepts to name the members, the rules see the same crates, also where they read the
/// manifests themselves because Cargo must not run.
#[test]
fn the_layer_rules_see_the_crates_that_cargo_sees() {
    let project = Project::new("globs");
    let package = |dir: &str, more: &str| {
        let name = dir.rsplit('/').next().unwrap().trim_start_matches('.');
        let about = "version = \"0.1.0\"\nedition = \"2021\"\n[package.metadata.scion]\nlayer = \"domain\"\n";
        project.write(&format!("{dir}/Cargo.toml"), &format!("[package]\nname = \"{name}\"\n{about}{more}"));
        project.write(&format!("{dir}/src/lib.rs"), "");
    };
    package("crates/app-shell", "[dependencies]\nshared = { path = \"../../other/shared\" }\n");
    package("crates/bee", "[dev-dependencies]\nfixtures = { path = \"../../other/fixtures\" }\n");
    for dir in ["crates/.hidden", "crates/domain-cart", "other/shared", "other/fixtures"] {
        package(dir, "");
    }
    let members = |settings: &str| project.write("Cargo.toml", &format!("[workspace]\nresolver = \"2\"\n{settings}\n"));
    for (settings, count) in [
        ("members = [\"crates/[a-c]*\", \"crates/d*\"]", 5),
        ("members = [\"crates/[!a-c]*\"]", 2),
        ("members = [\"crates/domain-cart\", \"./crates/b?e\"]", 3),
        ("members = [\"**/bee\", \"*/domain-*/\"]", 3),
        ("members = [\n  \"crates/[a-d]*\", # all\n]\nexclude = [\"crates/bee\", \"other\"]", 2),
        ("members = [\"crates/bee\", \"crates/d*\"]\nexclude = [\"crates\", \"other\"]", 1),
    ] {
        members(settings);
        let strict = STRICT(&project);
        assert_honest(&strict);
        let read = line(&strict, "crates_read");
        assert!(read.detail.contains(&format!("all {count} crates")), "{settings}: {read:?}");
        for report in [strict, READ_ONLY(&project), DEFAULT(&project)] {
            let layers = line(&report, "layers");
            let expected = format!("the dependencies of {count} crates with a layer (SCION026, SCION027)");
            assert_eq!((layers.outcome, &layers.detail), (CheckOutcome::Pass, &expected), "{settings}");
        }
    }
    // The rule itself, in a crate that only a pattern names.
    package("crates/domain-cart", "[dependencies]\nreqwest = \"0.12\"\n");
    members("members = [\"crates/[a-c]*\", \"crates/d*\"]");
    for mode in [DEFAULT, STRICT, READ_ONLY] {
        assert_eq!(mode(&project).diagnostics.iter().filter(|found| found.code == "SCION026").count(), 1);
    }
}

/// A crate that cannot be made sense of does not hide what the others do, nor what it can still be seen to do.
#[test]
fn what_was_found_is_reported_beside_what_could_not_be_read() {
    let project = Project::new("dropped");
    let manifest = |text: &str| project.write("crates/domain-cart/Cargo.toml", text);
    manifest("[package]\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    assert_incomplete(&project, "layers", "domain-cart", &[DEFAULT, STRICT, READ_ONLY]);

    // A stale path: the package it names is known, and forbidden here.
    for framework in ["scion = { package = \"scion-framework\", path = \"../gone\" }", "scion-core = { path = \"../gone\" }"] {
        manifest(&format!("[package]\nname = \"domain-cart\"\nversion = \"0.1.0\"\n[dependencies]\n{framework}\n"));
        assert_incomplete(&project, "layers", "gone", &[DEFAULT, STRICT, READ_ONLY]);
        for mode in [DEFAULT, STRICT, READ_ONLY] {
            let found = mode(&project).diagnostics;
            assert_eq!(found.iter().filter(|found| found.code == "SCION026").count(), 1, "{framework}: {found:?}");
        }
    }
}

#[test]
fn an_audit_that_this_machine_cannot_make_is_not_a_passed_one() {
    let project = Project::new("binaries");
    for mode in [STRICT, READ_ONLY] {
        let report = mode(&project);
        assert_honest(&report);
        assert_eq!(line(&report, "release_binary_audit").skip, Some(Skip::NotRun));
        assert_eq!(report.status, GateStatus::Degraded, "{:?}", report.diagnostics);
    }
}

#[test]
fn rules_that_saw_no_code_did_not_pass() {
    let project = Project::new("code");
    fs::remove_file(project.0.join("crates/domain-cart/src/lib.rs")).unwrap();
    assert_incomplete(&project, "static_rules", "no Rust file", &[DEFAULT, STRICT, READ_ONLY]);
    // Not UTF-8: the compiler would refuse it, and so no rule can have looked at it.
    project.write("crates/domain-cart/src/lib.rs", "");
    fs::write(project.0.join("crates/domain-cart/src/other.rs"), [0xff, 0xfe]).unwrap();
    assert_incomplete(&project, "static_rules", "other.rs", &[DEFAULT, STRICT, READ_ONLY]);
}

#[test]
fn settings_that_cannot_be_read_were_not_checked() {
    let project = Project::new("settings");
    fs::write(project.0.join("scion.toml"), [0xff, 0xfe]).unwrap();
    assert_incomplete(&project, "sdk_consistency", "scion.toml", &[STRICT, READ_ONLY]);
    fs::remove_file(project.0.join("scion.toml")).unwrap();
    assert_eq!(line(&STRICT(&project), "sdk_consistency").skip, Some(Skip::NothingToCheck));
}

/// The receipt as a tool reads it.
fn json(report: &CheckReport) -> serde_json::Value {
    serde_json::to_value(report).unwrap()
}

/// A directory called `t3code` is code like any other, except the clone that the framework's own `.gitignore`
/// names. Its Swift and its `unsafe` were never seen, and the receipt said `pass`.
#[test]
fn a_directory_called_t3code_is_checked_like_any_other() {
    let project = Project::new("t3code");
    project.write("t3code/App.swift", "import UIKit\n");
    project.write("crates/domain-cart/src/t3code/raw.rs", "pub fn raw() {\n    unsafe { std::hint::unreachable_unchecked() }\n}\n");
    let report = DEFAULT(&project);
    assert_honest(&report);
    let found: Vec<(&str, &str)> = report.diagnostics.iter().map(|d| (d.code.as_str(), d.file.as_str())).collect();
    assert!(found.contains(&("SCION005", "t3code/App.swift")), "{found:?}");
    assert!(found.contains(&("SCION006", "crates/domain-cart/src/t3code/raw.rs")), "{found:?}");

    // In a checkout of the framework it is the clone, and only at the root. The receipt says that it was not read.
    project.write("crates/scion/src/lib.rs", "");
    project.write("crates/scion-core/src/lib.rs", "");
    let report = DEFAULT(&project);
    let named = |file: &str| report.diagnostics.iter().any(|d| d.file == file);
    assert!(!named("t3code/App.swift") && named("crates/domain-cart/src/t3code/raw.rs"), "{:?}", report.diagnostics);
    assert_eq!(json(&report)["receipt"]["not_read"][0]["path"], "t3code", "{:?}", report.receipt);
}

/// `pass` is said of what was read, and the rest is named.
#[test]
fn the_receipt_names_every_directory_the_rules_did_not_read() {
    let project = Project::new("notread");
    let plain = DEFAULT(&project);
    assert_eq!(json(&plain)["receipt"]["not_read"], serde_json::json!([]));
    assert!(!line(&plain, "static_rules").detail.contains("NOT READ"), "{:?}", line(&plain, "static_rules"));

    let left_out = [".git", ".scion/ios", "crates/domain-cart/target", "node_modules", "target", "templates/android-runner", "web/node_modules"];
    for dir in left_out {
        project.write(&format!("{dir}/Hidden.swift"), "import UIKit\n");
    }
    for report in [DEFAULT(&project), STRICT(&project), READ_ONLY(&project)] {
        assert_honest(&report);
        assert!(report.diagnostics.iter().all(|d| !d.file.contains("Hidden")), "{:?}", report.diagnostics);
        let not_read = json(&report)["receipt"]["not_read"].clone();
        let paths: Vec<&str> = not_read.as_array().unwrap().iter().map(|dir| dir["path"].as_str().unwrap()).collect();
        assert_eq!(paths, left_out);
        assert!(not_read.as_array().unwrap().iter().all(|dir| !dir["reason"].as_str().unwrap().is_empty()), "{not_read}");
        let rules = line(&report, "static_rules");
        assert_eq!(rules.outcome, CheckOutcome::Pass, "{rules:?}");
        for dir in left_out {
            assert!(rules.detail.contains(&format!("{dir} (")), "{dir}: {rules:?}");
        }
    }
}

/// Some rules are for apps and not for the framework's own crates and examples. An app can have an `examples`
/// directory too, and is told that they were not applied there.
#[test]
fn rules_that_were_not_applied_to_a_file_are_not_said_to_have_passed_over_it() {
    let project = Project::new("examples");
    assert!(!line(&DEFAULT(&project), "static_rules").detail.contains("but only"));
    project.write("examples/demo.rs", "fn main() {}\n");
    let report = DEFAULT(&project);
    let rules = line(&report, "static_rules");
    assert!(rules.detail.contains("over 2 Rust files, but only SCION003-SCION008 over the 1 of them"), "{rules:?}");
}

/// `cargo check` compiles for this computer. An error in the code for a phone was behind a `pass`.
#[test]
fn a_check_of_the_host_does_not_pass_for_the_phones() {
    let project = Project::new("devices");
    project.write(
        "crates/domain-cart/src/lib.rs",
        "#[cfg(any(target_os = \"ios\", target_os = \"android\"))]\ncompile_error!(\"only a phone sees this\");\n",
    );
    let report = run_check(&project.0, true);
    assert_honest(&report);
    let host = line(&report, "cargo_check");
    assert_eq!(host.outcome, CheckOutcome::Pass, "{:?}", report.diagnostics);
    assert!(host.detail.contains(std::env::consts::OS) && host.detail.contains("without tests"), "{host:?}");
    // The gate is not worse for it: it is said, and it is not a failure.
    let seen = json(&report);
    let phones = seen["receipt"]["checks"].as_array().unwrap().iter().find(|check| check["name"] == "cargo_check_devices");
    let phones = phones.unwrap_or_else(|| panic!("nothing says that the phones were not compiled for: {seen}"));
    assert_eq!((phones["outcome"].as_str(), phones["skip"].as_str()), (Some("skipped"), Some("not-executed")), "{phones}");
    assert!(phones["detail"].as_str().unwrap().contains("iOS or Android"), "{phones}");
    assert!(report.passed);
}

/// "match the code" is said only of documents that were compared.
#[test]
fn documents_that_are_not_there_do_not_match_the_code() {
    let project = Project::new("docs");
    assert_eq!(line(&STRICT(&project), "docs_sync").skip, Some(Skip::NothingToCheck));
    project.write("ARCHITECTURE.md", "# Mine\n");
    assert_eq!(line(&STRICT(&project), "docs_sync").skip, Some(Skip::NothingToCheck));
    fs::remove_file(project.0.join("ARCHITECTURE.md")).unwrap();
    scion_cli::project_docs::write_project_docs(&project.0).unwrap();
    assert_eq!(line(&STRICT(&project), "docs_sync").outcome, CheckOutcome::Pass);
}

#[test]
fn a_directory_without_a_project_fails_on_every_line() {
    let project = Project::new("empty");
    fs::remove_file(project.0.join("Cargo.toml")).unwrap();
    let report = run_check_strict(&project.0, true);
    assert_honest(&report);
    assert_eq!(report.status, GateStatus::Fail);
    assert_eq!(line(&report, "layers").skip, Some(Skip::NotRun));
}

/// The command itself: `--require-tools` accepts no check that did not run.
#[test]
fn require_tools_refuses_what_did_not_run() {
    let project = Project::new("command");
    let scion = |more: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_scion")).arg("check").arg(&project.0).args(more).output().unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let (ok, out) = scion(&["--strict", "--static-only", "--require-tools"]);
    assert!(!ok && out.contains("DEGRADED") && !out.contains("PASS"), "{out}");
    let audit = out.lines().find(|line| line.contains("release_binary_audit")).unwrap();
    assert!(audit.contains("NOT RUN"), "{audit}");
    // Without it, 0 with DEGRADED says that this machine lacks something, and nothing else.
    let (ok, out) = scion(&["--strict", "--static-only"]);
    assert!(ok && out.contains("DEGRADED"), "{out}");
    let manifest = fs::read_to_string(project.0.join("Cargo.toml")).unwrap();
    project.write("Cargo.toml", "[workspace]\nmembers = [\"missing\"]\n");
    for more in [&["--static-only"][..], &["--strict", "--static-only"]] {
        let (ok, out) = scion(more);
        assert!(!ok && out.contains("FAIL") && out.contains("NOT COMPLETE"), "{out}");
    }
    project.write("Cargo.toml", &manifest);
    let (_, json) = scion(&["--strict", "--static-only", "--json"]);
    let report: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["status"], "degraded");
    let audit = report["receipt"]["checks"].as_array().unwrap().iter().find(|c| c["name"] == "release_binary_audit");
    assert_eq!((&audit.unwrap()["outcome"], &audit.unwrap()["skip"]), (&"skipped".into(), &"not-run".into()));
}
