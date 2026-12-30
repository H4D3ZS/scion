//! SCION021 compares what an app compiles with what its `scion.toml` declares. A Cargo feature puts the code
//! of an sdk module in and `[sdk]` puts its permission in, and an app with only the first passed `scion check
//! --strict --require-tools` and failed on the device without a word.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use scion_cli::check::{CheckOutcome, CheckReport, GateCheck, GateStatus, Severity, Skip, run_check_strict, run_check_strict_read_only};

/// A workspace whose `scion` and `scion-platform` hold no more than the features, and two apps.
struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("scion-sdk-features-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let project = Self(dir);
        project.write("Cargo.toml", "[workspace]\nresolver = \"2\"\nmembers = [\"apps/*\", \"crates/*\"]\n");
        project.write(
            "crates/platform/Cargo.toml",
            "[package]\nname = \"scion-platform\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[features]\nsdk-haptics = []\n\
             sdk-camera = [\"sdk-filesystem\"]\nsdk-filesystem = []\nsdk-clipboard = []\nsdk-device = []\n",
        );
        project.write("crates/platform/src/lib.rs", "");
        project.write(
            "crates/scion/Cargo.toml",
            "[package]\nname = \"scion-framework\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\n\
             scion-platform = { path = \"../platform\" }\n[features]\nsdk-haptics = [\"scion-platform/sdk-haptics\"]\n\
             sdk-camera = [\"scion-platform/sdk-camera\"]\nsdk-clipboard = [\"scion-platform/sdk-clipboard\"]\n\
             sdk-device = [\"scion-platform/sdk-device\"]\n",
        );
        project.write("crates/scion/src/lib.rs", "");
        // A crate of the app between it and the feature: the text of the app's manifest does not name it.
        project.write(
            "crates/feel/Cargo.toml",
            "[package]\nname = \"feel\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\n\
             scion = { package = \"scion-framework\", path = \"../scion\", features = [\"sdk-haptics\"] }\n",
        );
        project.write("crates/feel/src/lib.rs", "");
        project.app("plain", "", "");
        project
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn app(&self, name: &str, features: &str, more: &str) {
        self.write(
            &format!("apps/{name}/Cargo.toml"),
            &format!(
                "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n\
                 [dependencies]\nscion = {{ package = \"scion-framework\", path = \"../../crates/scion\", features = [{features}] }}\n{more}"
            ),
        );
        self.write(&format!("apps/{name}/src/lib.rs"), "");
    }

    /// The strict check, after the versions were resolved as a build does.
    fn check(&self) -> CheckReport {
        let out = Command::new("cargo").args(["generate-lockfile", "--offline"]).current_dir(&self.0).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        run_check_strict(&self.0, false)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn line(report: &CheckReport) -> &GateCheck {
    report.receipt.checks.iter().find(|check| check.name == "sdk_consistency").unwrap()
}

/// `(severity, file, message)` of every SCION021 finding.
fn found(report: &CheckReport) -> Vec<(Severity, &str, &str)> {
    let ours = report.diagnostics.iter().filter(|found| found.code == "SCION021");
    ours.map(|found| (found.severity, found.file.as_str(), found.message.as_str())).collect()
}

#[test]
fn a_module_that_is_compiled_and_not_declared_is_an_error_without_any_sdk_block() {
    let project = Project::new("undeclared");
    assert_eq!(line(&project.check()).skip, Some(Skip::NothingToCheck), "no feature, no block: nothing to compare");

    project.app("remote", "\"sdk-camera\"", "");
    let report = project.check();
    let findings = found(&report);
    assert!(
        findings.iter().any(|(severity, file, message)| {
            (*severity, *file) == (Severity::Error, "apps/remote/scion.toml")
                && ["`remote`", "android.permission.CAMERA", "NSCameraUsageDescription"].iter().all(|said| message.contains(said))
        }),
        "{findings:?}"
    );
    assert_eq!((line(&report).outcome, report.status), (CheckOutcome::Fail, GateStatus::Fail));

    // Declared by the app itself, or for all of them.
    project.write("apps/remote/scion.toml", "[sdk]\nenabled = [\"camera\", \"filesystem\"]\n");
    assert_eq!((found(&project.check()), line(&project.check()).outcome), (Vec::new(), CheckOutcome::Pass));
    fs::remove_file(project.0.join("apps/remote/scion.toml")).unwrap();
    project.write("scion.toml", "[sdk]\nenabled = [\"camera\", \"filesystem\"]\n");
    assert_eq!(found(&project.check()), []);
}

#[test]
fn a_feature_that_comes_through_another_crate_counts_and_belongs_to_that_app_alone() {
    let project = Project::new("through");
    project.app("buzz", "", "feel = { path = \"../../crates/feel\" }\n");
    let report = project.check();
    let findings = found(&report);
    assert_eq!(findings.len(), 1, "`plain` is in the same workspace and compiles nothing: {findings:?}");
    assert!(findings[0].2.contains("`buzz` compiles `sdk-haptics`") && findings[0].2.contains("android.permission.VIBRATE"));
}

#[test]
fn a_module_that_needs_nothing_is_no_finding_and_one_that_apple_asks_about_is_a_warning() {
    let project = Project::new("harmless");
    project.app("notes", "\"sdk-clipboard\"", "");
    assert_eq!((found(&project.check()), line(&project.check()).outcome), (Vec::new(), CheckOutcome::Pass));
    project.app("notes", "\"sdk-device\"", "");
    let report = project.check();
    assert!(matches!(found(&report).as_slice(), [(Severity::Warning, _, message)] if message.contains("SystemBootTime")));
    assert_eq!(line(&report).outcome, CheckOutcome::Pass);
}

#[test]
fn a_module_that_is_declared_and_not_compiled_asks_for_what_no_code_uses() {
    let project = Project::new("unused");
    project.app("remote", "\"sdk-haptics\"", "");
    project.write("scion.toml", "[sdk]\nenabled = [\"haptics\", \"camera\"]\n");
    let report = project.check();
    assert!(
        matches!(found(&report).as_slice(), [(Severity::Warning, "scion.toml", message)] if message.contains("`camera`")),
        "{:?}",
        found(&report)
    );
}

/// Not known is not nothing: without an answer from Cargo the check did not run, and `--require-tools` stops.
#[test]
fn what_cargo_cannot_say_is_not_a_pass() {
    let project = Project::new("unknown");
    project.app("remote", "\"sdk-camera\"", "");
    let _ = project.check();
    fs::remove_file(project.0.join("Cargo.lock")).unwrap();
    for report in [run_check_strict(&project.0, false), run_check_strict_read_only(&project.0)] {
        assert_eq!(line(&report).skip, Some(Skip::NotRun), "{:?}", line(&report));
        assert_ne!(report.status, GateStatus::Pass);
    }
    let report = run_check_strict(&project.0, false);
    assert!(line(&report).detail.contains("run `cargo fetch` once"), "it says what helps: {:?}", line(&report));
}
