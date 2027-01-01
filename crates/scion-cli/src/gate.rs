//! `scion verify --gate`: the tests of an app, `scion check` and `scion verify`, with one answer.
//!
//! They were three commands and three answers for every change. Each says here what it found in a line, and more only where it
//! failed. What did not run is "not executed", never "passed": a check that could not look at everything names what it left out, and the
//! whole has not passed. The one exception is the audit of release binaries, which a change does not have: `scion ship` does it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use serde_json::{Value, json};

use crate::check::{CheckReport, GateStatus, Severity, run_check_strict};
use crate::verify::{VerifyScope, compile_errors, is_framework_checkout, run_verify_project_scoped};

/// Lines of detail for one stage.
const DETAILS: usize = 12;

/// How one of the three ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stage {
    /// `tests`, `check` or `verify`.
    pub name: &'static str,
    /// `None` when it did not run.
    pub passed: Option<bool>,
    /// What it says, in a line.
    pub says: String,
    /// Why it failed.
    pub details: Vec<String>,
}

impl Stage {
    fn new(name: &'static str, passed: bool, says: String, details: Vec<String>) -> Self {
        Self { name, passed: Some(passed), says, details }
    }

    fn not_executed(name: &'static str, why: &str) -> Self {
        Self { name, passed: None, says: why.to_owned(), details: Vec::new() }
    }

    const fn state(&self) -> &'static str {
        match self.passed {
            Some(true) => "passed",
            Some(false) => "failed",
            None => "not executed",
        }
    }
}

/// Whether every stage ran and passed.
#[must_use]
pub fn passed(stages: &[Stage]) -> bool {
    !stages.is_empty() && stages.iter().all(|stage| stage.passed == Some(true))
}

/// The answer as text.
#[must_use]
pub fn render(stages: &[Stage]) -> String {
    let mut out = String::new();
    for stage in stages {
        let _ = writeln!(out, "{:<7} {:<13} {}", stage.name, stage.state(), stage.says);
        for line in stage.details.iter().take(DETAILS) {
            let _ = writeln!(out, "  {}", line.replace('\n', "\n  "));
        }
        if stage.details.len() > DETAILS {
            let _ = writeln!(out, "  and {} more", stage.details.len() - DETAILS);
        }
    }
    out
}

/// The answer as JSON.
#[must_use]
pub fn to_json(stages: &[Stage]) -> Value {
    let of = |stage: &Stage| json!({ "name": stage.name, "outcome": stage.state(), "says": stage.says, "details": stage.details.iter().take(DETAILS).collect::<Vec<_>>() });
    json!({ "passed": passed(stages), "stages": stages.iter().map(of).collect::<Vec<_>>() })
}

/// Runs all three on the app at `root`.
///
/// # Errors
/// In a checkout of Scion, which has a gate of its own.
pub fn run(root: &Path) -> Result<Vec<Stage>, String> {
    if is_framework_checkout(root) {
        return Err("--gate is for an app; a checkout of Scion has scripts/gate/full-gate.sh".to_owned());
    }
    let (tests, compiles) = tests(root);
    if !compiles {
        let why = "the app or its tests do not compile";
        return Ok(vec![tests, Stage::not_executed("check", why), Stage::not_executed("verify", why)]);
    }
    let checked = check(root);
    Ok(vec![tests, checked, verify(root)])
}

/// The tests of the whole workspace, and whether they compile.
fn tests(root: &Path) -> (Stage, bool) {
    let name = "tests";
    let broken = |why: String| (Stage::new(name, false, "they could not be run".to_owned(), vec![why]), false);
    let cargo = |more: &[&str]| {
        let mut cargo = crate::lockfile::cargo();
        cargo.args(["test", "--workspace"]).args(more).current_dir(root);
        cargo
    };
    let _lock = match crate::build_lock::hold(root, None, "scion verify --gate") {
        Ok(lock) => lock,
        Err(why) => return broken(why.to_string()),
    };
    let built = match crate::build_lock::output(&mut cargo(&["--no-run", "--quiet", "--message-format=json"])) {
        Ok(built) => built,
        Err(why) => return broken(format!("cannot run cargo: {why}")),
    };
    if !built.status.success() {
        let stderr = String::from_utf8_lossy(&built.stderr);
        if crate::lockfile::is_stale(&stderr) {
            return broken(crate::lockfile::refusal(root));
        }
        let messages: Vec<Value> = String::from_utf8_lossy(&built.stdout).lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
        let errors = compile_errors(&messages, root);
        let errors = if errors.is_empty() { stderr.trim().to_owned() } else { errors.trim_end().to_owned() };
        return (Stage::new(name, false, "it does not compile".to_owned(), vec![errors]), false);
    }
    // What the tests save is not what somebody saved who ran the app by hand.
    let data = match crate::temp_dir::TempDirGuard::new("gate") {
        Ok(data) => data,
        Err(why) => return broken(why),
    };
    match crate::build_lock::output(cargo(&["--no-fail-fast"]).env(crate::verify::APP_DATA_ENV, data.path())) {
        Ok(ran) => (read_tests(&String::from_utf8_lossy(&ran.stdout), ran.status.success()), true),
        Err(why) => broken(format!("cannot run cargo: {why}")),
    }
}

/// What the test programs printed, as a stage.
fn read_tests(printed: &str, succeeded: bool) -> Stage {
    let (mut passed, mut failed) = (0, 0);
    for line in printed.lines().filter_map(|line| line.strip_prefix("test result: ")) {
        let of = |what: &str| line.split(['.', ';']).find_map(|part| part.trim().strip_suffix(what)?.trim().parse::<usize>().ok()).unwrap_or_default();
        passed += of("passed");
        failed += of("failed");
    }
    let mut why: Vec<String> = Vec::new();
    let mut lines = printed.lines().peekable();
    while let Some(line) = lines.next() {
        let Some(test) = line.strip_prefix("---- ").and_then(|rest| rest.strip_suffix(" stdout ----")) else { continue };
        let mut said = Vec::new();
        while let Some(line) = lines.next_if(|line| !line.starts_with("---- ") && *line != "failures:") {
            let noise = line.trim().is_empty() || line.starts_with("note: run with") || line.starts_with("stack backtrace");
            if !noise && said.len() < 5 {
                said.push(line.trim_end());
            }
        }
        why.push(format!("{test}: {}", said.join("\n")));
    }
    let says = if failed == 0 { format!("{passed} tests") } else { format!("{failed} of {} tests", passed + failed) };
    // No test at all proves nothing.
    if succeeded && passed == 0 {
        return Stage::not_executed("tests", "the app has no tests");
    }
    if !succeeded && why.is_empty() {
        why.push("a test program ended without saying which test it was".to_owned());
    }
    Stage::new("tests", succeeded, says, why)
}

/// The check that no change can pass or fail: it reads what a release build made. It is named, and holds nothing up.
const OF_A_RELEASE: &str = "release_binary_audit";

fn check(root: &Path) -> Stage {
    read_check(&run_check_strict(root, true))
}

/// The report of `scion check --strict`, as a stage.
fn read_check(report: &CheckReport) -> Stage {
    let wrong: Vec<String> = report
        .diagnostics
        .iter()
        .filter(|found| !report.passed || found.severity != Severity::Error)
        .map(|found| format!("{} {}: {}", found.code, found.file, found.message))
        .collect();
    let says = format!("{} findings in {} files", report.diagnostics.len(), report.rust_files_scanned);
    let (later, missing): (Vec<_>, Vec<_>) = report.receipt.checks.iter().filter(|check| check.degrades()).partition(|check| check.name == OF_A_RELEASE);
    if report.status == GateStatus::Fail {
        return Stage::new("check", false, says, wrong);
    }
    let later = if later.is_empty() { "" } else { "; not executed: release_binary_audit, which reads a release build and is done by `scion ship`" };
    if !missing.is_empty() {
        let left_out = missing.iter().map(|check| format!("{}: {}", check.name, check.detail));
        let says = format!("not all of it, for a reason that no change to the app removes; what ran has {says}{later}");
        return Stage { name: "check", passed: None, says, details: left_out.chain(wrong).collect() };
    }
    Stage::new("check", true, says + later, wrong)
}

fn verify(root: &Path) -> Stage {
    match run_verify_project_scoped(root, &VerifyScope::Declared) {
        Ok(report) => read_verify(&report),
        Err(why) => Stage::new("verify", false, "it did not run to its end".to_owned(), vec![why]),
    }
}

/// The report of `scion verify`, as a stage: one line for each kind of finding on each route.
fn read_verify(report: &Value) -> Stage {
    let mut kinds: BTreeMap<(String, String), (usize, String)> = BTreeMap::new();
    for found in report["violations"].as_array().into_iter().flatten() {
        // The same rule as `AuditViolation::blocks`.
        if found["tier"] == "finish" || (found["tier"] == "reflex" && found["justified"] == true) {
            continue;
        }
        let text = |key: &str| found[key].as_str().unwrap_or_default().to_owned();
        let place = if text("route").is_empty() { "launch screen".to_owned() } else { text("route") };
        let first = format!("{} ({})", text("message"), text("scenario"));
        kinds.entry((place, text("kind"))).or_insert((0, first)).0 += 1;
    }
    let mut why: Vec<String> = kinds.into_iter().map(|((route, kind), (count, first))| format!("{route}: {kind}, {count} times: {first}")).collect();
    let passed = report["passed"] == true;
    if !passed && why.is_empty() {
        why.extend(["error", "perf", "parity", "interaction"].iter().filter(|part| **part == "error" || report[**part]["passed"] == false).map(|part| match &report[*part] {
            Value::String(text) => text.clone(),
            other => format!("{part}: {other}"),
        }).filter(|text| text != "error: null"));
    }
    let routes = report["routes"]["summary"].as_str().unwrap_or("no route was looked at");
    Stage::new("verify", passed, format!("{} scenarios; {routes}", report["total_scenarios"]), why)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_test_is_named_with_what_it_said() {
        let printed = "running 2 tests\ntest a ... ok\ntest b ... FAILED\n\nfailures:\n\n---- b stdout ----\n\nthread 'b' panicked at src/lib.rs:7:5:\nassertion failed\nnote: run with `RUST_BACKTRACE=1`\n\n\nfailures:\n    b\n\ntest result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n\ntest result: ok. 3 passed; 0 failed; 0 ignored\n";
        let stage = read_tests(printed, false);
        assert_eq!((stage.passed, stage.says.as_str()), (Some(false), "1 of 5 tests"));
        assert_eq!(stage.details, ["b: thread 'b' panicked at src/lib.rs:7:5:\nassertion failed"]);
        assert_eq!(read_tests("test result: ok. 3 passed; 0 failed; 0 ignored\n", true).says, "3 tests");
        // Nothing that ran is no success.
        assert_eq!(read_tests("test result: ok. 0 passed; 0 failed; 0 ignored\n", true).passed, None);
        assert_eq!(read_tests("", false).passed, Some(false));
    }

    #[test]
    fn a_finding_is_said_once_for_each_route_and_one_that_does_not_block_is_not() {
        let found = |route: &str, tier: &str, justified: bool, scenario: &str| json!({ "route": route, "kind": "value_cut", "tier": tier, "justified": justified, "message": "cut", "scenario": scenario });
        let report = json!({
            "passed": false, "total_scenarios": 48, "routes": { "summary": "2 routes" },
            "violations": [found("home", "floor", false, "a"), found("home", "floor", false, "b"), found("shop", "reflex", true, "a"), found("shop", "finish", false, "a")],
        });
        let stage = read_verify(&report);
        assert_eq!(stage.details, ["home: value_cut, 2 times: cut (a)"]);
        assert_eq!(stage.says, "48 scenarios; 2 routes");
        assert_eq!(read_verify(&json!({ "passed": false, "error": "no routes", "total_scenarios": 24 })).details, ["no routes"]);
    }

    /// Every guardrail that could not run has to show, or a green answer covers what nobody looked at.
    #[test]
    fn a_check_that_did_not_see_everything_has_not_passed_and_says_what_it_left_out() {
        let dir = crate::temp_dir::TempDirGuard::new("gate_check").unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/lib.rs"), "").unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n").unwrap();
        std::fs::write(dir.path().join("Cargo.lock"), "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n").unwrap();
        // The ordinary check does not ask for release binaries, and would not name them.
        let stage = check(dir.path());
        assert!(stage.passed != Some(false) && stage.says.contains("not executed: release_binary_audit"), "{stage:?}");

        let mut report = run_check_strict(dir.path(), false);
        // Of this computer: whether it has the tools of both phones is not what is asked here.
        report.receipt.checks.retain(|check| !matches!(check.name, "android_sdk" | "xcode"));
        let stage = read_check(&report);
        assert!(stage.passed == Some(true) && stage.says.contains("not executed: release_binary_audit"), "an app without a release build: {stage:?}");

        let mut without = report.receipt.checks.iter().find(|check| check.name == OF_A_RELEASE).unwrap().clone();
        (without.name, without.detail) = ("android_sdk", "NOT RUN: no Android SDK".to_owned());
        report.receipt.checks.push(without);
        report.status = GateStatus::Degraded;
        let stage = read_check(&report);
        assert!(stage.passed.is_none() && !passed(std::slice::from_ref(&stage)), "a check that left something out: {stage:?}");
        assert_eq!(stage.details[0], "android_sdk: NOT RUN: no Android SDK");

        report.status = GateStatus::Fail;
        assert_eq!(read_check(&report).passed, Some(false));
    }

    #[test]
    fn what_did_not_run_has_not_passed() {
        let stages = [Stage::new("tests", true, "3 tests".into(), Vec::new()), Stage::not_executed("check", "why")];
        assert!(!passed(&stages) && !passed(&[]) && passed(&stages[..1]));
        assert!(render(&stages).contains("check   not executed  why"), "{}", render(&stages));
        assert_eq!(to_json(&stages)["stages"][1]["outcome"], "not executed");
    }
}
