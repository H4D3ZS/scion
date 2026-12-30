//! `scion ship` verifies the app it ships, and refuses when that one fails, whatever the demo bundled
//! with the CLI does. Every test plants an app that must not get through.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use scion_cli::scaffold::ScionSource;
use scion_cli::ship::{ShipOptions, ShipPlatform, run_preflight};
use serde_json::Value;

/// A directory that is gone when the test is over.
struct App(PathBuf);

impl App {
    fn new(package: &str, dependencies: &str, lib: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("scion-ship-verify-{package}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        let app = Self(dir);
        app.write(
            "Cargo.toml",
            &format!(
                "[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n\n\
                 [dependencies]\n{dependencies}\n\n\
                 [profile.release]\nopt-level = \"z\"\nlto = \"thin\"\nstrip = \"symbols\"\n"
            ),
        );
        app.write("src/lib.rs", lib);
        app
    }

    fn write(&self, path: &str, contents: &str) {
        fs::write(self.0.join(path), contents).unwrap();
    }

    fn options(&self, package: &str) -> ShipOptions {
        let mut opts = ShipOptions::new(ShipPlatform::Ios, package, self.0.clone());
        opts.dry_run = true;
        opts.ad_hoc = true;
        opts
    }
}

impl Drop for App {
    fn drop(&mut self) {
        scion_cli::build_cache::forget_build_files(&self.0);
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn checkout() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// One button, `size` points wide and high.
fn one_button(size: u32) -> String {
    format!(
        "//! An app with one button.\n#![deny(unsafe_code)]\n\nuse scion::prelude::*;\n\n\
         /// Mounts the app.\npub fn build_app(rt: &mut Runtime) {{\n    rt.build(|cx| {{\n        \
         cx.screen(|cx| {{\n            cx.button(\"+\").width({size}.0).height({size}.0);\n        }});\n    }});\n}}\n"
    )
}

/// Compiles the app and its verify harness, so it is the slow one here. It is not ignored: it is the only
/// test that sees an app's own layout stop its release.
#[test]
fn an_app_that_fails_verification_is_not_shipped_and_is_once_it_is_repaired() {
    let package = "tiny-target";
    let scion = ScionSource::built_from().unwrap().scion_dependency();
    let app = App::new(package, &scion, &one_button(10));
    let out = Command::new(env!("CARGO_BIN_EXE_scion"))
        .args(["ship", "--platform", "ios", "--dry-run", "--ad-hoc", "--static-only"])
        .current_dir(&app.0)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "shipped a 10 pt button: {}", String::from_utf8_lossy(&out.stdout));
    assert!(stderr.contains("scion verify failed for `tiny-target`"), "{stderr}");
    assert!(stderr.contains("layout violations, first "), "refused, but not for its layout: {stderr}");
    assert!(!app.0.join("target/ship").exists());

    // Nothing else about the app was wrong.
    // Room for the `+` in the largest text too.
    app.write("src/lib.rs", &one_button(80));
    let mut opts = app.options(package);
    opts.static_check_only = true;
    let report = run_preflight(&opts).expect("the repaired app passes");
    assert_eq!((&report.verify["app"], &report.verify["passed"]), (&Value::from(package), &Value::from(true)));
    assert_eq!(report.verify["total_violations"], 0);
}

#[test]
fn an_app_with_the_name_of_the_bundled_demo_is_not_taken_for_it() {
    let app = App::new("hello-lippie", "", "//! Not the demo.\n");
    let error = run_preflight(&app.options("hello-lippie")).expect_err("there is nothing to verify");
    assert!(error.contains("scion verify failed for `hello-lippie`: package `hello-lippie` does not depend on"), "{error}");
}

#[test]
fn a_package_that_is_not_in_the_project_is_not_replaced_by_the_demo() {
    let app = App::new("some-app", "", "//! Some app.\n");
    let mut opts = app.options("another-app");
    // Fails without compiling, and even when nothing is to be compiled.
    opts.static_check_only = true;
    let error = run_preflight(&opts).expect_err("there is no such package");
    assert!(error.contains("scion verify failed for `another-app`: no package `another-app`"), "{error}");
}

/// The demo is verified from a copy inside the CLI, which is right only while the two are the same.
#[test]
fn the_bundled_demo_is_still_the_demo_and_the_report_names_it() {
    let mut opts = ShipOptions::new(ShipPlatform::Ios, "hello-lippie", checkout());
    (opts.dry_run, opts.ad_hoc, opts.static_check_only) = (true, true, true);
    let report = run_preflight(&opts).expect(
        "if this could not find `build_app`: crates/scion-cli/src/reference_app.rs and \
         examples/hello-lippie/src/lib.rs have grown apart",
    );
    assert_eq!(report.verify["app"], "hello-lippie");
    assert_eq!(report.verify["passed"], true);
}

/// Without Scion there is no app to mount. `--static-only` lets that through, but says so.
#[test]
fn an_app_that_was_not_verified_is_not_reported_as_verified() {
    let app = App::new("no-scion", "", "//! No app.\n");
    let mut opts = app.options("no-scion");
    assert!(run_preflight(&opts).expect_err("not verified").contains("scion verify failed for `no-scion`"));
    opts.static_check_only = true;
    let report = run_preflight(&opts).unwrap();
    assert_eq!(report.verify["app"], "no-scion");
    assert!(report.verify["passed"].is_null() && report.verify["not_run"].is_string(), "{}", report.verify);
}
