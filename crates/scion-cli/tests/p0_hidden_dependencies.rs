//! SCION026 behind a package from outside the project: `Cargo.lock` says what may be there, and Cargo itself
//! whether a domain crate is built against it. The packages are made here, so that nothing is downloaded.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use scion_cli::check::{CheckDiagnostic, CheckReport, Severity, Skip, run_check, run_check_strict};

/// `app` is the project. The packages in `outside` are none of its crates.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("scion_p0_hidden_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let home = Self(dir);
        home.package("outside/postgres", "");
        home.package("outside/ledger", "[dependencies]\npostgres = { path = \"../postgres\" }\n");
        home.package("outside/rates", "[dependencies]\nledger = { path = \"../ledger\" }\n");
        home.package(
            "outside/rust_decimal",
            "[features]\ndb = [\"dep:postgres\"]\n[dependencies]\npostgres = { path = \"../postgres\", optional = true }\n",
        );
        fs::create_dir_all(home.app()).unwrap();
        fs::write(home.app().join("Cargo.toml"), "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n").unwrap();
        home
    }

    fn app(&self) -> PathBuf {
        self.0.join("app")
    }

    fn package(&self, dir: &str, more: &str) {
        let name = dir.rsplit('/').next().unwrap();
        let dir = self.0.join(dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/lib.rs"), "").unwrap();
        let about = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
        fs::write(dir.join("Cargo.toml"), about + more).unwrap();
    }

    fn resolve(&self) {
        let out = Command::new("cargo").args(["generate-lockfile", "--offline"]).current_dir(self.app()).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn layering(report: &CheckReport) -> Vec<&CheckDiagnostic> {
    report.diagnostics.iter().filter(|found| found.code == "SCION026").collect()
}

fn crates_read(report: &CheckReport) -> (Option<Skip>, &str) {
    let line = report.receipt.checks.iter().find(|check| check.name == "crates_read").unwrap();
    (line.skip, &line.detail)
}

#[test]
fn a_database_behind_two_packages_is_found() {
    let home = Home::new("behind");
    home.package("app/crates/domain", "[dependencies]\nrates = { path = \"../../../outside/rates\" }\n");
    home.resolve();
    let report = run_check_strict(&home.app(), false);
    let found = layering(&report);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].severity == Severity::Error && found[0].message.contains("`rates` -> `ledger` -> `postgres`"), "{found:?}");
    assert_eq!(crates_read(&report).0, None);
}

/// A decimal type is what the rules of a money app should use. That a crate for the database asks the same
/// package for its database types does not bring them into the domain.
#[test]
fn a_feature_that_another_crate_turns_on_is_not_held_against_the_domain() {
    let home = Home::new("feature");
    let decimal = "{ path = \"../../../outside/rust_decimal\"";
    home.package("app/crates/domain", &format!("[dependencies]\nrust_decimal = {decimal} }}\n"));
    home.package("app/crates/infra-db", &format!("[dependencies]\nrust_decimal = {decimal}, features = [\"db\"] }}\n"));
    home.resolve();
    let report = run_check_strict(&home.app(), false);
    assert!(layering(&report).is_empty(), "{:?}", report.diagnostics);
    assert_eq!(crates_read(&report).0, None);

    // Where Cargo must not run, that cannot be told, and it is not called an error.
    let report = run_check(&home.app(), false);
    let found = layering(&report);
    assert!(report.passed && found.len() == 1 && found[0].severity == Severity::Warning, "{found:?}");
    assert!(found[0].message.contains("may be built against"), "{found:?}");

    // The domain asks for them itself.
    home.package("app/crates/domain", &format!("[dependencies]\nrust_decimal = {decimal}, features = [\"db\"] }}\n"));
    let report = run_check_strict(&home.app(), false);
    assert!(layering(&report).iter().any(|found| found.severity == Severity::Error), "{:?}", report.diagnostics);
}

#[test]
fn a_package_that_was_not_resolved_yet_was_not_looked_behind() {
    let home = Home::new("unresolved");
    home.package("app/crates/domain", "[dependencies]\nrates = { path = \"../../../outside/rates\" }\n");
    let report = run_check_strict(&home.app(), false);
    let (skip, detail) = crates_read(&report);
    assert!(skip == Some(Skip::NotRun) && detail.contains("`rates` of `domain`"), "{detail}");
}
