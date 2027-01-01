//! Which framework `scion verify` audits an app with, where it leaves its files, and what it takes for
//! overflow. Compiles no app.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use scion_cli::verify::{AuditViolation, PROJECT_HARNESS_DIR, run_verify_with_builder};
use scion_core::{Dimension, ScrollAxis};
use serde_json::Value;

/// Two checkouts that hold no more than what makes them one, and an app in a workspace that uses the first.
struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("scion-verify-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let fixture = Self(dir.canonicalize().unwrap());
        for checkout in ["used", "other"] {
            fixture.write(
                &format!("{checkout}/crates/scion/Cargo.toml"),
                "[package]\nname = \"scion-framework\"\nversion = \"0.1.0\"\n[workspace]\n",
            );
            fixture.write(&format!("{checkout}/crates/scion/src/lib.rs"), "");
            fixture.write(
                &format!("{checkout}/crates/scion-cli/Cargo.toml"),
                "[package]\nname = \"scion-cli\"\nversion = \"0.1.0\"\n[workspace]\n",
            );
            fixture.write(&format!("{checkout}/crates/scion-cli/src/lib.rs"), "");
        }
        fixture.write("ws/Cargo.toml", "[workspace]\nresolver = \"2\"\nmembers = [\"app\"]\n");
        fixture.write(
            "ws/app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\n\
             scion = { package = \"scion-framework\", path = \"../../used/crates/scion\" }\n",
        );
        fixture.write("ws/app/src/lib.rs", "");
        // Builds no harness, and is Cargo for everything else. It keeps the lockfile that a harness began with.
        let cargo = format!("#!/bin/sh\ncase \"$*\" in \"--locked run \"*) exit 1;; \"update --workspace --offline\") cp Cargo.lock began.lock;; esac\nexec '{}' \"$@\"\n", env!("CARGO"));
        fixture.write("bin/cargo", &cargo);
        fs::set_permissions(fixture.0.join("bin/cargo"), fs::Permissions::from_mode(0o755)).unwrap();
        fixture
    }

    fn write(&self, path: &str, contents: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    /// The error of `scion verify` in the app, with a home of its own.
    fn verify(&self, scion_src: Option<&str>) -> String {
        let home = std::env::var_os("HOME").unwrap();
        let tool_home = |name: &str, dir: &str| {
            std::env::var_os(name).unwrap_or_else(|| Path::new(&home).join(dir).into_os_string())
        };
        let mut command = Command::new(env!("CARGO_BIN_EXE_scion"));
        command
            .args(["verify", "--dir"])
            .arg(self.0.join("ws/app"))
            .env("CARGO_HOME", tool_home("CARGO_HOME", ".cargo"))
            .env("RUSTUP_HOME", tool_home("RUSTUP_HOME", ".rustup"))
            .env("HOME", self.0.join("home"))
            .env("PATH", format!("{}:{}", self.0.join("bin").display(), std::env::var("PATH").unwrap()))
            .env_remove("SCION_SRC");
        if let Some(checkout) = scion_src {
            command.env("SCION_SRC", self.0.join(checkout));
        }
        let out = command.output().unwrap();
        assert!(!out.status.success());
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        report["error"].as_str().unwrap().to_string()
    }

    fn harness(&self) -> Option<String> {
        fs::read_to_string(self.0.join("home/.scion/cache/verify/0/Cargo.toml")).ok()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn an_app_is_verified_with_the_checkout_it_compiles() {
    let fixture = Fixture::new("compiled");
    fixture.write("used/Cargo.lock", "version = 4\n");
    for scion_src in [None, Some("used")] {
        fixture.verify(scion_src);
        let expected = format!("scion-cli = {{ path = {:?} }}", fixture.0.join("used/crates/scion-cli"));
        let harness = fixture.harness().unwrap();
        assert!(harness.contains(&expected), "{harness}");
    }
}

/// The harness resolved versions of its own, the newest of the day: an app was audited with 52 of 360 crates in other versions
/// than it shipped with, and kept them when its lockfile changed. Now it begins with the lockfiles of the app and of the framework,
/// and an app that has neither is not audited.
#[test]
fn an_app_is_verified_in_the_versions_it_is_built_with() {
    let fixture = Fixture::new("versions");
    // None of them needs another, so the joined file reads like its parts.
    let lock = |packages: &[(&str, &str)]| {
        let blocks = packages.iter().map(|(name, version)| format!("\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n"));
        format!("version = 4\n{}", blocks.collect::<String>())
    };
    let started_from = || fs::read_to_string(fixture.0.join("home/.scion/cache/verify/0/began.lock")).ok();
    fixture.write("used/Cargo.lock", &lock(&[("jni", "0.22.4"), ("rand", "0.9.9")]));
    fixture.verify(None);
    assert_eq!(started_from(), Some(lock(&[("jni", "0.22.4"), ("rand", "0.9.9")])), "an app that was never built");
    // The app's own versions come first, also when they change after a run that kept others.
    for rand in ["0.9.5", "0.9.6"] {
        fixture.write("ws/Cargo.lock", &lock(&[("app", "0.1.0"), ("rand", rand)]));
        fixture.verify(None);
        assert_eq!(started_from(), Some(lock(&[("app", "0.1.0"), ("rand", rand), ("jni", "0.22.4")])));
    }
    // The next project gets the same slot, and none of this one's versions.
    for path in ["ws/Cargo.lock", "used/Cargo.lock"] {
        fs::remove_file(fixture.0.join(path)).unwrap();
    }
    fs::remove_file(fixture.0.join("home/.scion/cache/verify/0/began.lock")).unwrap();
    let error = fixture.verify(None);
    assert!(error.contains("no Cargo.lock to build with") && error.contains("scion lock"), "{error}");
    assert_eq!(started_from(), None);
}

/// Git ignores the `target` of a workspace. One inside a member shows up as an untracked file.
#[test]
fn verifying_a_member_leaves_nothing_inside_it() {
    let fixture = Fixture::new("member");
    fixture.write("used/Cargo.lock", "version = 4\n");
    fixture.verify(None);
    assert!(fixture.harness().is_some());
    assert!(!fixture.0.join("ws/app/target").exists());
    assert!(fixture.0.join("ws").join(PROJECT_HARNESS_DIR).join("app").is_dir());
}

#[test]
fn another_checkout_in_scion_src_is_refused_and_not_ignored() {
    let fixture = Fixture::new("refused");
    let error = fixture.verify(Some("other"));
    assert!(error.contains("SCION_SRC") && error.contains("/used") && error.contains("/other"), "{error}");
    let error = fixture.verify(Some("nowhere"));
    assert!(error.contains("SCION_SRC") && error.contains("nowhere"), "{error}");
    assert!(fixture.harness().is_none(), "a harness was written");
}

#[test]
fn content_that_scrolls_sideways_does_not_overflow_but_its_scroller_can() {
    let overflows = |axis: ScrollAxis, scroller: f32| {
        let report = run_verify_with_builder("strip", move |rt| {
            rt.build(|cx| {
                cx.screen(|cx| {
                    cx.scroll_view(axis, |cx| {
                        cx.view(|_| {}).width(4000.0).height(80.0).tag("strip");
                    })
                    .width(scroller)
                    .height(100.0)
                    .tag("scroller");
                });
            });
        });
        // What is not looked at is said, and only then.
        assert_eq!(report.not_judged.len(), usize::from(axis != ScrollAxis::Vertical), "{:?}", report.not_judged);
        assert_eq!(serde_json::to_value(&report).unwrap().get("not_judged").is_some(), !report.not_judged.is_empty());
        let found = report.violations.iter().filter(|v| v.kind == "horizontal_overflow");
        let mut tags: Vec<_> = found.filter_map(|v| v.tag.clone()).collect();
        tags.sort();
        tags.dedup();
        tags
    };
    assert_eq!(overflows(ScrollAxis::Horizontal, 300.0), [] as [&str; 0]);
    assert_eq!(overflows(ScrollAxis::Vertical, 300.0), ["strip"]);
    assert_eq!(overflows(ScrollAxis::Horizontal, 3000.0), ["scroller"]);
}

/// Only a `Screen` applies the safe insets. What is around it, such as the stage of a router and the
/// layer toasts appear in, is as wide as the window, and every app with a router failed on a phone on
/// its side. What such a container shows is still held to the insets.
#[test]
fn what_is_around_a_screen_may_reach_under_a_cutout_and_what_it_shows_may_not() {
    let flagged = |inner: f32| {
        let report = run_verify_with_builder("shell", move |rt| {
            rt.build(|cx| {
                cx.zstack(|cx| {
                    let full = Dimension::Percent(100.0);
                    cx.view(|cx| {
                        cx.screen(|cx| {
                            cx.view(|_| {}).width(inner).height(80.0).tag("in the screen");
                        });
                    })
                    .width(full)
                    .height(full)
                    .tag("stage");
                    cx.view(|_| {}).width(900.0).height(10.0).tag("past the window");
                    cx.view(|_| {}).width(full).height(60.0).on_tap(|| {}).a11y_label("Go").tag("control");
                    cx.text("Hello").tag("text");
                })
                .width(Dimension::Percent(100.0))
                .height(Dimension::Percent(100.0))
                .tag("shell");
            });
        });
        let landscape = |v: &&AuditViolation| v.kind == "horizontal_overflow" && v.scenario.starts_with("landscape");
        let mut tags: Vec<_> = report.violations.iter().filter(landscape).filter_map(|v| v.tag.clone()).collect();
        tags.sort();
        tags.dedup();
        tags
    };
    assert_eq!(flagged(734.0), ["control", "past the window", "text"]);
    // Inside a screen the insets have been applied, so a plain container that crosses them has overflowed.
    assert_eq!(flagged(780.0), ["control", "in the screen", "past the window", "text"]);
}

/// A program of somebody's own may give `run_harness` a builder that borrows. It is only compiled here: nothing else compares the
/// bounds of a public function with those it had.
#[test]
fn a_harness_takes_a_builder_that_borrows() {
    fn compiles(title: &str) -> i32 {
        scion_cli::verify::run_harness("mine", |rt| {
            let _ = (rt.node_count(), title.len());
        })
    }
    let _: fn(&str) -> i32 = compiles;
}
