//! There is one oldest iOS version, `store_audit::MIN_IOS_VERSION`. What a build targets, what its
//! `Info.plist` says and what the audit accepts once were 16.0, 15.0 and 13.0.

use std::fs;
use std::path::{Path, PathBuf};

use scion_cli::ios_deploy::prepare_phonycode_env;
use scion_cli::ship::{ShipOptions, ShipPlatform, run_preflight};
use scion_cli::store_audit::{MIN_IOS_VERSION, audit_info_plist};

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn shell_plist() -> String {
    fs::read_to_string(crate_dir().join("../../templates/ios-shell.app/Info.plist")).unwrap()
}

fn minimum_os(plist: &str) -> String {
    let info = plist::Value::from_reader_xml(plist.as_bytes()).unwrap();
    info.as_dictionary().unwrap()["MinimumOSVersion"].as_string().unwrap().to_string()
}

#[test]
fn the_shell_template_asks_for_the_floor() {
    assert_eq!(minimum_os(&shell_plist()), MIN_IOS_VERSION, "templates/ios-shell.app/Info.plist");
}

#[test]
fn the_audit_accepts_the_floor_and_nothing_older() {
    let problems = |version: &str| {
        let asks = format!("<string>{version}</string>");
        let plist = shell_plist().replace(&format!("<string>{MIN_IOS_VERSION}</string>"), &asks);
        assert_eq!(minimum_os(&plist), version);
        audit_info_plist(&plist).errors.into_iter().filter(|e| e.contains("MinimumOSVersion")).count()
    };
    let major: u32 = MIN_IOS_VERSION.split('.').next().unwrap().parse().unwrap();
    assert_eq!(problems(MIN_IOS_VERSION), 0);
    assert_eq!(problems(&format!("{}.9", major - 1)), 1);
}

#[test]
fn a_device_build_targets_the_floor() {
    let name = "IPHONEOS_DEPLOYMENT_TARGET";
    assert!(std::env::var_os(name).is_none(), "unset {name} to run this test");
    let target = |min_ios| {
        prepare_phonycode_env(false, min_ios).map(|env| env.into_iter().find(|(key, _)| key == name).unwrap().1)
    };
    // Elsewhere a build needs an imported iPhoneOS.sdk; the version is chosen by the same function.
    if cfg!(target_os = "macos") && std::env::var_os("SCION_IOS_PHONYCODE").is_none() {
        assert_eq!(target(None).as_deref(), Ok(MIN_IOS_VERSION));
        assert_eq!(target(Some("18.0")).as_deref(), Ok("18.0"));
    }
    assert!(target(Some("13.0")).unwrap_err().contains(MIN_IOS_VERSION));
}

#[test]
fn a_shipped_plist_passes_the_audit() {
    let mut opts = ShipOptions::new(ShipPlatform::Ios, "hello-lippie", crate_dir().join("../.."));
    (opts.dry_run, opts.ad_hoc, opts.static_check_only) = (true, true, true);
    let report = run_preflight(&opts).unwrap();
    assert!(report.doctor.iter().any(|check| check.name == "store:ios-info-plist" && check.ok));
}

/// Keeps a second number from being written down next to the first.
#[test]
fn no_other_source_line_states_a_floor() {
    fn visit(dir: &Path, found: &mut Vec<String>) {
        for path in fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()) {
            if path.is_dir() {
                visit(&path, found);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let source = fs::read_to_string(&path).unwrap();
                for (index, line) in source.lines().enumerate().filter(|(_, line)| states_a_floor(line)) {
                    found.push(format!("{}:{}: {}", path.display(), index + 1, line.trim()));
                }
            }
        }
    }
    fn states_a_floor(line: &str) -> bool {
        let names_it = ["MIN_IOS_VERSION: &str", "DEPLOYMENT_TARGET", "resolve_deployment_target(", "--minimum-deployment-target"];
        let version = line.split('"').skip(1).step_by(2).any(|text| {
            text.split_once('.').is_some_and(|(major, minor)| major.parse::<u32>().is_ok() && minor.parse::<u32>().is_ok())
        });
        !line.trim_start().starts_with("//") && version && names_it.iter().any(|name| line.contains(name))
    }
    assert!(states_a_floor("let deployment = resolve_deployment_target(\"16.0\", min_ios);"));
    let mut found = Vec::new();
    visit(&crate_dir().join("src"), &mut found);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("store_audit.rs"), "{found:#?}");
}
