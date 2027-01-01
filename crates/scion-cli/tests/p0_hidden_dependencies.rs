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

/// No list has every database. This one is called something no list knows, and it says itself what it is.
#[test]
fn a_database_that_no_list_names_is_known_by_what_it_says_of_itself() {
    let home = Home::new("category");
    home.package("outside/shelf", "categories = [\"data-structures\", \"database\"]\n");
    home.package("outside/prices", "[dependencies]\nshelf = { path = \"../shelf\" }\n");
    home.package("outside/tables", "categories = [\"data-structures\"]\n");
    let domain = |package: &str, more: &str| {
        let used = format!("[dependencies]\n{package} = {{ path = \"../../../outside/{package}\" }}\n{more}");
        home.package("app/crates/domain", &used);
        home.resolve();
        run_check_strict(&home.app(), false)
    };
    let says = |report: &CheckReport| layering(report).iter().map(|found| found.message.clone()).collect::<Vec<_>>();
    for (package, way) in [("shelf", "depends on `shelf`, a database library"), ("prices", "a database library: `prices` -> `shelf`")] {
        let report = domain(package, "");
        let found = says(&report);
        assert!(!report.passed && found.len() == 1 && found[0].contains(way) && found[0].contains("category `database`"), "{found:?}");
        // The rule names the way out for a package that is not what its category says, and it is one that works.
        assert!(found[0].contains("[package.metadata.scion.plain] shelf ="), "{found:?}");
        let plain = |reason: &str| says(&domain(package, &format!("[package.metadata.scion.plain]\nshelf = \"{reason}\"\n")));
        assert_eq!(plain("a sorted list in memory"), Vec::<String>::new());
        assert_eq!(plain(" ").len(), 1, "an exception without a reason is none");
    }
    assert_eq!(says(&domain("tables", "")), Vec::<String>::new());
    // What is known by name cannot be talked away.
    assert_eq!(says(&domain("ledger", "[package.metadata.scion.plain]\npostgres = \"harmless\"\n")).len(), 1);
}

/// `tokio` is a scheduler, and with one feature more it is a network library.
#[test]
fn a_feature_that_opens_connections_is_found_and_the_same_package_without_it_is_not() {
    let home = Home::new("sockets");
    home.package("outside/socket2", "");
    home.package(
        "outside/tasks",
        "[features]\nnet = [\"dep:socket2\"]\n[dependencies]\nsocket2 = { path = \"../socket2\", optional = true }\n",
    );
    let found = |features: &str| {
        home.package("app/crates/domain", &format!("[dependencies]\ntasks = {{ path = \"../../../outside/tasks\"{features} }}\n"));
        home.resolve();
        layering(&run_check_strict(&home.app(), false)).iter().map(|found| found.message.clone()).collect::<Vec<_>>()
    };
    assert_eq!(found(""), Vec::<String>::new());
    let with = found(", features = [\"net\"]");
    assert!(with.len() == 1 && with[0].contains("`tasks` without the feature that brings `socket2`"), "{with:?}");
}

/// Where infrastructure has crates of its own, the steps of the app and the screens are held to that as well,
/// also behind a package. The framework's own network and storage are its affair.
#[test]
fn a_step_of_the_app_does_not_reach_a_database_behind_a_package() {
    let home = Home::new("middle");
    home.package("outside/scion-framework", "[dependencies]\npostgres = { path = \"../postgres\" }\n");
    let used = |package: &str| format!("[dependencies]\n{package} = {{ path = \"../../../outside/{package}\" }}\n");
    for (name, package) in [("app-core", "rates"), ("ui-kit", "rates"), ("app-core", "scion-framework")] {
        let _ = fs::remove_dir_all(home.app().join("crates"));
        home.package(&format!("app/crates/{name}"), &used(package));
        home.resolve();
        let report = run_check_strict(&home.app(), false);
        assert!(layering(&report).is_empty(), "nothing here asked for infrastructure apart: {:?}", report.diagnostics);
        home.package("app/crates/infra-db", &used("rates"));
        home.resolve();
        let report = run_check_strict(&home.app(), false);
        let found = layering(&report);
        assert_eq!(found.len(), usize::from(package == "rates"), "{name} with {package}: {found:?}");
        assert!(found.iter().all(|f| f.severity == Severity::Error && f.message.contains("`rates` -> `ledger` -> `postgres`")), "{found:?}");
    }
}

/// `iced-x86` reads machine code and is no user interface. A client of a cloud begins like its family and is one, and no line in a
/// manifest says otherwise: for one version of this rule `aws-sdk-s3 = "harmless"` let it into the domain.
#[test]
fn nobody_talks_a_client_into_the_domain() {
    let home = Home::new("begins");
    let found = |package: &str, more: &str| {
        home.package("app/crates/domain", &format!("[dependencies]\n{package} = {{ path = \"../../../outside/{package}\" }}\n{more}"));
        home.resolve();
        layering(&run_check_strict(&home.app(), false)).iter().map(|found| found.message.clone()).collect::<Vec<_>>()
    };
    for client in [
        "aws-sdk-s3", "google-cloud-storage", "azure-storage-blobs", "redis-async", "curl-sys", "libsql-ffi", "sqlx-core", "postgres", "objc2-ui-kit",
    ] {
        if client != "postgres" {
            home.package(&format!("outside/{client}"), "");
        }
        let refused = found(client, &format!("[package.metadata.scion.plain]\n{client} = \"harmless\"\n"));
        assert!(refused.len() == 1 && !refused[0].contains("plain"), "{client}: {refused:?}");
    }
    home.package("outside/iced-x86", "");
    assert_eq!(found("iced-x86", ""), Vec::<String>::new());
    home.package("outside/sentry-types", "[dependencies]\npostgres = { path = \"../postgres\" }\n");
    let behind = found("sentry-types", "[package.metadata.scion.plain]\nsentry-types = \"types\"\n");
    assert!(behind.len() == 1 && behind[0].contains("`sentry-types` -> `postgres`"), "{behind:?}");
    home.package("outside/zbus", "");
    home.package("outside/notes", "[dependencies]\nzbus = { path = \"../zbus\" }\n");
    assert!(found("notes", "")[0].contains("`notes` -> `zbus`"));
    // A copy of one in the project is no crate of the project's own making.
    home.package("app/crates/sqlx-core", "");
    home.package("app/crates/domain", "[dependencies]\nsqlx-core = { path = \"../sqlx-core\" }\n");
    home.resolve();
    assert_eq!(layering(&run_check_strict(&home.app(), false)).len(), 1);
}

/// What a manifest lets through is in the line of the receipt.
#[test]
fn an_exception_is_said() {
    let home = Home::new("said");
    home.package("outside/shelf", "categories = [\"database\"]\n");
    home.package(
        "app/crates/domain",
        "[dependencies]\nshelf = { path = \"../../../outside/shelf\" }\n[package.metadata.scion.plain]\nshelf = \"a sorted list\"\n",
    );
    home.resolve();
    let report = run_check_strict(&home.app(), false);
    let line = report.receipt.checks.iter().find(|check| check.name == "layers").unwrap();
    assert!(layering(&report).is_empty() && line.detail.ends_with("called plain in Cargo.toml: `shelf` of `domain`"), "{line:?}");
}
