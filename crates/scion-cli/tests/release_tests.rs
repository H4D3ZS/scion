//! `scion ship --stage`, `scion ota publish` and `scion open ios`, on machines without Xcode or
//! Gradle: where those would run, stand-ins on `PATH` record it.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use scion_cli::cache::{PruneOptions, prune_cache};
use scion_cli::fingerprint::{FingerprintInputs, SourceCoverage, collect_inputs};
use scion_cli::plugin::parse_plugin_manifest;
use scion_cli::release::{
    BuildStage, CacheDecision, PlanInput, ReleaseSettings, ShellChanges, ShipStep,
    cache_decision, codesign_args, plan_steps, run_release_in, set_plist_version,
};
use scion_cli::scion_toml::ScionToml;
use scion_cli::shell_cache::{self, ShellRecord, ship_status};
use scion_cli::ship::{AndroidFormat, ShipOptions, ShipPlatform};

/// A throwaway directory holding an app in `app/` and a home in `home/`.
struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("scion_release_{}_{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let sandbox = Self(dir);
        sandbox.write(
            "app/Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n\
             [profile.release]\nopt-level = \"z\"\nlto = \"thin\"\nstrip = \"symbols\"\n",
        );
        sandbox.write("app/src/lib.rs", "//! Demo.\n");
        sandbox.write("app/scion.toml", "[app]\nname = \"Demo\"\n\n[links]\nscheme = \"demo\"\n");
        sandbox.write("home/.keep", "");
        sandbox
    }

    fn write(&self, path: &str, contents: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
        path
    }

    fn app(&self) -> PathBuf {
        self.0.join("app")
    }

    fn scion_home(&self) -> PathBuf {
        self.0.join("home/.scion")
    }

    fn options(&self, platform: ShipPlatform) -> ShipOptions {
        let mut opts = ShipOptions::new(platform, "demo", self.app());
        opts.stage = Some(BuildStage::PostDev);
        opts.ad_hoc = true;
        opts.dry_run = true;
        opts.static_check_only = true;
        opts
    }

    fn fingerprint(&self, change: impl FnOnce(&mut ShipOptions)) -> String {
        let mut opts = self.options(ShipPlatform::Ios);
        change(&mut opts);
        let settings = ReleaseSettings::resolve(&mut opts).unwrap();
        collect_inputs(&opts, &settings, SourceCoverage::UnlessGuest).unwrap().digest()
    }

    /// The fingerprint of a release, and whether a cached shell fits it.
    fn decide(&self, change: impl FnOnce(&mut ShipOptions)) -> (String, CacheDecision) {
        let mut opts = self.options(ShipPlatform::Ios);
        change(&mut opts);
        cache_decision(&opts, &self.scion_home()).unwrap()
    }

    /// Every file of the app.
    fn app_files(&self) -> BTreeSet<PathBuf> {
        fn visit(dir: &Path, out: &mut BTreeSet<PathBuf>) {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    visit(&path, out);
                } else {
                    out.insert(path);
                }
            }
        }
        let mut files = BTreeSet::new();
        visit(&self.app(), &mut files);
        files
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn age(path: &Path, by: Duration) {
    let file = fs::File::options().append(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - by).unwrap();
}

const PLUGIN: &str = "[plugin]\nname = \"scan\"\n\n[ios]\nxcframework_url = \"https://example.com/Scan.zip\"\n\
     xcframework_sha256 = \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n\n\
     [android]\npermissions = [\"android.permission.CAMERA\", \"android.permission.NFC\"]\n";
const LOCK: &str = "[[package]]\nname = \"objc2\"\nversion = \"0.6.1\"\nchecksum = \"c1\"\n\n\
     [[package]]\nname = \"jni\"\nversion = \"0.22.4\"\nchecksum = \"c2\"\n";

// Fingerprint

#[test]
fn stages_parse_and_bind_to_channels() {
    for (name, channel) in [
        ("dev", None),
        ("post-dev", Some("staging")),
        ("production", Some("production")),
    ] {
        let stage = BuildStage::parse(name).unwrap();
        assert_eq!((stage.as_str(), stage.ota_channel()), (name, channel));
    }
    assert!(BuildStage::parse("prod").is_err());
}

#[test]
fn fingerprint_ignores_the_order_of_its_inputs() {
    let build = |toml: &str, plugin: &str, lock: &str| {
        let mut inputs = FingerprintInputs::default();
        inputs.add_cargo_lock(lock);
        inputs.add_settings(&ScionToml::parse(toml));
        inputs.add_plugins(&[parse_plugin_manifest(plugin).unwrap()]);
        inputs.digest()
    };
    let toml = "[a]\nx = \"1\"\ny = \"2\"\n[b]\nz = \"3\"\n";
    let one = build(toml, PLUGIN, LOCK);
    let (first, second) = LOCK.split_at(LOCK.rfind("[[package]]").unwrap());
    let two = build(
        "# note\n[b]\nz = \"3\"\n[a]\ny = \"2\"\nx = '1'\n",
        &PLUGIN.replace(
            "\"android.permission.CAMERA\", \"android.permission.NFC\"",
            "\"android.permission.NFC\", \"android.permission.CAMERA\"",
        ),
        &format!("{second}\n{first}"),
    );
    assert_eq!(one, two);

    let pair = |inputs: [(&str, &str); 2]| {
        let mut all = FingerprintInputs::default();
        for (label, value) in inputs {
            all.add(label, value);
        }
        all.digest()
    };
    assert_eq!(pair([("a", "1"), ("b", "2")]), pair([("b", "2"), ("a", "1")]));
    assert_ne!(pair([("a", "1"), ("b", "2")]), pair([("a", "2"), ("b", "1")]));
    assert_ne!(pair([("ab", "c"), ("", "")]), pair([("a", "bc"), ("", "")]));
}

#[test]
fn fingerprint_changes_with_each_native_input() {
    let sandbox = Sandbox::new();
    let mut seen = BTreeSet::from([sandbox.fingerprint(|_| {})]);
    assert_eq!(seen.first().unwrap(), &sandbox.fingerprint(|_| {}), "not deterministic");

    // Without a package to resolve, Cargo leaves the made-up lockfile alone.
    fs::remove_file(sandbox.app().join("Cargo.toml")).unwrap();
    let edits = [
        ("app/scion.toml", "[app]\nname = \"Demo 2\"\n\n[links]\nscheme = \"demo\"\n"),
        ("app/scion.toml", "[app]\nname = \"Demo\"\n\n[links]\nscheme = \"other\"\n"),
        ("app/scion-plugin.toml", PLUGIN),
        ("app/scion-plugin.toml", &PLUGIN.replace("aaaa", "bbbb")),
        ("app/scion-plugin.toml", &PLUGIN.replace("NFC", "VIBRATE")),
        (
            "app/scion-plugin.toml",
            &PLUGIN.replace(
                "[ios]\n",
                "[ios]\nprivacy_api_types = [\"NSPrivacyAccessedAPICategoryUserDefaults=CA92.1\"]\n",
            ),
        ),
        ("app/Cargo.lock", LOCK),
        ("app/Cargo.lock", &LOCK.replace("0.22.4", "0.22.5")),
        ("app/Cargo.lock", &LOCK.replace("c1", "c3")),
        ("app/src/lib.rs", "//! Demo, changed.\n"),
    ];
    for (path, contents) in edits {
        sandbox.write(path, contents);
        assert!(seen.insert(sandbox.fingerprint(|_| {})), "{path}: {contents}");
    }

    let certificate = sandbox.write("cert.p12", "one");
    let p12 = |opts: &mut ShipOptions| opts.p12_path = Some(certificate.clone());
    assert!(seen.insert(sandbox.fingerprint(p12)));
    sandbox.write("cert.p12", "two");
    assert!(seen.insert(sandbox.fingerprint(p12)));
    assert!(seen.insert(sandbox.fingerprint(|o| o.signing_identity = Some("Me".into()))));
    assert!(seen.insert(sandbox.fingerprint(|o| o.team_id = Some("TEAM".into()))));
    assert!(seen.insert(sandbox.fingerprint(|o| o.ad_hoc = false)));
    assert!(seen.insert(sandbox.fingerprint(|o| o.bundle_id = Some("com.other.app".into()))));
    assert!(seen.insert(sandbox.fingerprint(|o| o.platform = ShipPlatform::Android)));
    assert!(seen.insert(sandbox.fingerprint(|o| {
        o.platform = ShipPlatform::Android;
        o.android_format = AndroidFormat::Aab;
    })));
}

#[test]
fn fingerprint_ignores_what_a_cached_shell_can_be_given() {
    let sandbox = Sandbox::new();
    let before = sandbox.fingerprint(|_| {});
    // Shipping writes this one.
    sandbox.write("app/scion-abi.lock", "abc");
    sandbox.write("app/target/ship/demo.ipa", "ipa");
    let after = sandbox.fingerprint(|opts| {
        opts.version = "9.9.9".into();
        opts.build_number = 99;
    });
    assert_eq!(before, after);

    // With a guest, the app's code is in app.wasm.
    sandbox.write("app/scion.toml", "[ship]\nguest = \"demo-wasm\"\n");
    let before = sandbox.fingerprint(|_| {});
    sandbox.write("app/src/lib.rs", "//! Changed.\n");
    assert_eq!(before, sandbox.fingerprint(|_| {}));
}

// Cache decision

/// Caches a stand-in shell of version 0.1.0 (1).
fn cache_shell(sandbox: &Sandbox, platform: ShipPlatform, print: &str, artifact: &Path) -> PathBuf {
    let dir = shell_cache::entry_dir(&sandbox.scion_home(), BuildStage::PostDev, platform, print);
    let record = ShellRecord {
        fingerprint: print.into(),
        package: "demo".into(),
        version: "0.1.0".into(),
        build_number: 1,
        ..ShellRecord::default()
    };
    shell_cache::store(&dir, artifact, record).unwrap();
    dir
}

#[test]
fn a_shell_is_reused_only_while_it_is_whole_and_nothing_native_changed() {
    let sandbox = Sandbox::new();
    let ipa = sandbox.write("built/demo.ipa", "signed");
    let hit = |change: fn(&mut ShipOptions)| sandbox.decide(change).1 == CacheDecision::Hit;

    assert!(!hit(|_| {}));
    let print = sandbox.fingerprint(|_| {});
    let dir = cache_shell(&sandbox, ShipPlatform::Ios, &print, &ipa);
    assert_eq!(
        sandbox.decide(|opts| opts.build_number = 2),
        (print.clone(), CacheDecision::Hit)
    );
    assert!(hit(|opts| opts.version = "0.2.0".into()));

    assert!(!hit(|opts| opts.force_rebuild = true));
    assert!(!hit(|opts| opts.stage = Some(BuildStage::Production)));
    assert!(!hit(|opts| opts.platform = ShipPlatform::Android));

    sandbox.write("app/src/lib.rs", "//! Changed.\n");
    assert!(!hit(|_| {}), "stale native code would ship");
    sandbox.write("app/src/lib.rs", "//! Demo.\n");
    assert!(hit(|_| {}));

    fs::write(dir.join("demo.ipa"), "tampered").unwrap();
    assert!(!hit(|_| {}));
    cache_shell(&sandbox, ShipPlatform::Ios, &print, &ipa);
    assert!(hit(|_| {}));
    fs::remove_file(dir.join("shell.json")).unwrap();
    assert!(!hit(|_| {}), "an interrupted build is not a shell");
}

#[test]
fn an_apk_is_rebuilt_for_a_new_version_name_only() {
    let sandbox = Sandbox::new();
    let decide = |version: &str, build: u32| {
        sandbox.decide(|opts| {
            opts.platform = ShipPlatform::Android;
            opts.android_format = AndroidFormat::Apk;
            opts.version = version.into();
            opts.build_number = build;
        })
    };
    let built = sandbox.write("built/demo.apk", "signed");
    cache_shell(&sandbox, ShipPlatform::Android, &decide("0.1.0", 1).0, &built);
    assert_eq!(decide("0.1.0", 2).1, CacheDecision::Hit);
    assert!(matches!(decide("0.2.0", 2).1, CacheDecision::Miss { .. }));
}

#[test]
fn releases_that_no_store_takes_are_refused() {
    let sandbox = Sandbox::new();
    let refused = |change: fn(&mut ShipOptions)| {
        let mut opts = sandbox.options(ShipPlatform::Android);
        opts.stage = Some(BuildStage::Production);
        opts.android_format = AndroidFormat::Aab;
        change(&mut opts);
        run_release_in(&opts, &sandbox.scion_home()).unwrap_err()
    };
    assert!(refused(|o| o.android_format = AndroidFormat::Apk).contains(".aab"));
    assert!(refused(|o| o.upload = true).contains("ad-hoc"));
    assert!(refused(|o| o.cloud = true).contains("--cloud"));
    sandbox.write("app/Cargo.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n");
    assert!(refused(|_| {}).contains("strip"));
}

#[test]
fn a_dev_build_is_planned_without_a_shell() {
    let sandbox = Sandbox::new();
    let mut opts = sandbox.options(ShipPlatform::Ios);
    opts.stage = Some(BuildStage::Dev);
    let report = run_release_in(&opts, &sandbox.scion_home()).unwrap();
    assert_eq!(report.steps, [ShipStep::DevBuild]);
    assert_eq!((report.cache, report.ota_channel), (None, None));
}

// Plan

const NATIVE_TOOLS: [ShipStep; 5] = [
    ShipStep::MaterializeXcodeProject,
    ShipStep::XcodeArchive,
    ShipStep::XcodeExportArchive,
    ShipStep::MaterializeGradleProject,
    ShipStep::GradleBuild,
];

#[test]
fn every_change_to_a_cached_shell_is_signed_before_it_is_packaged() {
    for platform in [ShipPlatform::Ios, ShipPlatform::Android] {
        for (guest, version) in [(false, false), (true, false), (false, true), (true, true)] {
            let steps = plan_steps(&PlanInput {
                platform,
                cached: Some(ShellChanges { guest, version }),
                use_native_tool: true,
                upload: false,
            });
            let at = |step: ShipStep| steps.iter().position(|s| *s == step);
            let context = format!("{platform:?} {guest} {version}: {steps:?}");
            assert!(!steps.iter().any(|s| NATIVE_TOOLS.contains(s)), "{context}");
            assert!(!steps.contains(&ShipStep::PackageDirectly), "{context}");
            assert_eq!(at(ShipStep::InjectGuest).is_some(), guest, "{context}");
            assert_eq!(at(ShipStep::SetVersion).is_some(), version, "{context}");
            assert_eq!(at(ShipStep::Sign).is_some(), guest || version, "{context}");
            assert!(at(ShipStep::InjectGuest) < at(ShipStep::Sign) || !guest, "{context}");
            assert!(at(ShipStep::SetVersion) < at(ShipStep::Sign) || !version, "{context}");
            if at(ShipStep::PackageIpa).is_some() {
                assert!(at(ShipStep::Sign) < at(ShipStep::PackageIpa), "{context}");
            }
            assert!(at(ShipStep::Doctor) < at(ShipStep::Deliver), "{context}");
        }
    }
}

#[test]
fn a_new_shell_is_audited_before_it_is_cached() {
    for platform in [ShipPlatform::Ios, ShipPlatform::Android] {
        for use_native_tool in [false, true] {
            let steps = plan_steps(&PlanInput {
                platform,
                cached: None,
                use_native_tool,
                upload: true,
            });
            let at = |step: ShipStep| steps.iter().position(|s| *s == step);
            assert_eq!(steps.iter().any(|s| NATIVE_TOOLS.contains(s)), use_native_tool);
            assert!(at(ShipStep::Doctor).unwrap() < at(ShipStep::StoreShell).unwrap());
            assert!(at(ShipStep::StoreShell) < at(ShipStep::Deliver));
            assert_eq!(steps.contains(&ShipStep::Upload), platform == ShipPlatform::Ios);
        }
    }
}

#[test]
fn codesign_replaces_the_signature_with_entitlements() {
    let args = codesign_args("Apple Distribution", Path::new("E.plist"), Path::new("Demo.app"));
    assert_eq!(
        args.join(" "),
        "--force --sign Apple Distribution --entitlements E.plist Demo.app"
    );
}

#[test]
fn versions_are_set_in_xml_and_binary_property_lists() {
    let sandbox = Sandbox::new();
    let path = sandbox.0.join("Info.plist");
    let info = plist::Value::Dictionary(plist::Dictionary::from_iter([
        ("CFBundleVersion", "1"),
        ("CFBundleName", "Demo"),
    ]));
    for binary in [false, true] {
        if binary {
            info.to_file_binary(&path).unwrap();
        } else {
            info.to_file_xml(&path).unwrap();
        }
        set_plist_version(&path, "2.0.0", 7).unwrap();
        let updated = plist::Value::from_file(&path).unwrap().into_dictionary().unwrap();
        let text = |key: &str| updated.get(key).and_then(|v| v.as_string()).unwrap();
        assert_eq!(text("CFBundleVersion"), "7");
        assert_eq!(text("CFBundleShortVersionString"), "2.0.0");
        assert_eq!(text("CFBundleName"), "Demo");
    }
}

// Status and prune

/// Caches a shell last shipped `days` ago.
fn cached(sandbox: &Sandbox, stage: BuildStage, platform: ShipPlatform, name: &str, days: u64) {
    let artifact = sandbox.write("built/demo.ipa", vec![0; 1000]);
    let dir = shell_cache::entry_dir(&sandbox.scion_home(), stage, platform, name);
    let record = ShellRecord {
        fingerprint: name.into(),
        package: "demo".into(),
        version: "1.2.0".into(),
        build_number: 7,
        ..ShellRecord::default()
    };
    shell_cache::store(&dir, &artifact, record).unwrap();
    age(&dir.join("shell.json"), Duration::from_secs(days * 86_400 + 60));
}

fn cached_names(sandbox: &Sandbox) -> Vec<String> {
    let rows = ship_status(&sandbox.scion_home());
    rows.iter().map(|r| format!("{}/{}/{}", r.stage, r.platform, r.fingerprint)).collect()
}

#[test]
fn status_lists_every_shell_newest_first() {
    use {BuildStage::*, ShipPlatform::*};
    let sandbox = Sandbox::new();
    assert!(ship_status(&sandbox.scion_home()).is_empty());
    cached(&sandbox, PostDev, Ios, "old", 9);
    cached(&sandbox, PostDev, Ios, "new", 1);
    cached(&sandbox, Production, Android, "only", 30);
    assert_eq!(
        cached_names(&sandbox),
        ["post-dev/ios/new", "post-dev/ios/old", "production/android/only"]
    );
    let row = &ship_status(&sandbox.scion_home())[0];
    assert_eq!(row.package.as_deref(), Some("demo"));
    assert_eq!(row.version.as_deref(), Some("1.2.0 (7)"));
    assert!(row.bytes >= 1000);
    assert_eq!(row.age_secs / 86_400, 1);
}

#[test]
fn prune_keeps_the_newest_shell_per_stage_and_platform() {
    use {BuildStage::*, ShipPlatform::*};
    let options = |days: Option<u64>, max: Option<u64>, all: bool, dry_run: bool| PruneOptions {
        max_age_days: days,
        max_bytes: max,
        all,
        dry_run,
    };
    let fill = |sandbox: &Sandbox| {
        for (stage, platform) in [(PostDev, Ios), (PostDev, Android), (Production, Ios)] {
            for (name, days) in [("ancient", 90), ("older", 30), ("newest", 20)] {
                cached(sandbox, stage, platform, name, days);
            }
        }
        cached(sandbox, Production, Android, "newest", 400);
    };
    let newest = [
        "post-dev/android/newest",
        "post-dev/ios/newest",
        "production/android/newest",
        "production/ios/newest",
    ];
    let cache = |sandbox: &Sandbox| sandbox.scion_home().join("cache");

    let sandbox = Sandbox::new();
    fill(&sandbox);
    let dry = prune_cache(&cache(&sandbox), &options(Some(7), None, false, true));
    assert_eq!(dry.evicted_shells, 6);
    assert_eq!(cached_names(&sandbox).len(), 10);
    let wet = prune_cache(&cache(&sandbox), &options(Some(7), None, false, false));
    assert_eq!((wet.evicted_shells, wet.errors.len()), (6, 0));
    assert_eq!(cached_names(&sandbox), newest);
    prune_cache(&cache(&sandbox), &options(None, Some(0), true, false));
    assert_eq!(cached_names(&sandbox), newest, "even --all keeps them");

    // By age alone, what is young enough stays.
    let sandbox = Sandbox::new();
    fill(&sandbox);
    prune_cache(&cache(&sandbox), &options(Some(60), None, false, false));
    assert_eq!(cached_names(&sandbox).len(), 7);

    // By size alone, the oldest go first, and no more than needed.
    let sandbox = Sandbox::new();
    fill(&sandbox);
    let total: u64 = ship_status(&sandbox.scion_home()).iter().map(|row| row.bytes).sum();
    let fits = prune_cache(&cache(&sandbox), &options(None, Some(total), false, false));
    assert_eq!(fits.evicted_shells, 0);
    let over = prune_cache(&cache(&sandbox), &options(None, Some(total - 1), false, false));
    assert_eq!(over.evicted_shells, 1);
    let left = cached_names(&sandbox);
    assert_eq!(left.iter().filter(|name| name.ends_with("ancient")).count(), 2, "{left:?}");

    // Shells of apps in active use survive a cache that other artifacts fill up.
    let sandbox = Sandbox::new();
    cached(&sandbox, PostDev, Ios, "one-app", 1);
    cached(&sandbox, PostDev, Ios, "another-app", 0);
    prune_cache(&cache(&sandbox), &options(None, Some(0), false, false));
    assert_eq!(cached_names(&sandbox).len(), 2);
}

#[test]
fn a_build_in_progress_is_neither_pruned_nor_kept_as_the_newest() {
    let sandbox = Sandbox::new();
    cached(&sandbox, BuildStage::PostDev, ShipPlatform::Ios, "done", 30);
    sandbox.write("home/.scion/cache/ship/post-dev/ios/building/build/x", "x");
    let everything = PruneOptions {
        max_age_days: Some(0),
        max_bytes: Some(0),
        all: true,
        dry_run: false,
    };
    assert_eq!(prune_cache(&sandbox.scion_home().join("cache"), &everything).evicted_shells, 0);
    assert_eq!(cached_names(&sandbox).len(), 2);
}

// The command line, with stand-ins for the native tools

#[cfg(unix)]
mod cli {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Output};

    use scion_cli::check::run_check;
    use scion_cli::ship::{
        IosBundleSpec, generate_ios_privacy_manifest, generate_ios_release_plist,
        inspect_zip_entries,
    };
    use scion_ota::{PatchManifest, encode_hex, public_key_from_secret, verify_patch_manifest};
    use scion_wasm_abi::native_abi_fingerprint;
    use serde_json::Value;

    const KEY: [u8; 32] = [7; 32];

    impl Sandbox {
        /// Puts a tool on `PATH` that logs its arguments, then runs `script`.
        fn tool(&self, name: &str, script: &str) {
            let log = self.0.join("tools.log");
            let body = format!("#!/bin/sh\necho \"{name} $*\" >> '{}'\n{script}\n", log.display());
            let path = self.write(&format!("bin/{name}"), body);
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }

        /// The tools run so far.
        fn log(&self) -> String {
            fs::read_to_string(self.0.join("tools.log")).unwrap_or_default()
        }

        fn scion(&self, args: &[&str]) -> Output {
            let key = self.write("signing.key", encode_hex(&KEY));
            let path = std::env::var("PATH").unwrap_or_default();
            let mut command = Command::new(env!("CARGO_BIN_EXE_scion"));
            command
                .args(args)
                .current_dir(self.app())
                .env("PATH", format!("{}:{path}", self.0.join("bin").display()))
                .env("HOME", self.0.join("home"))
                .env("SCION_SIGNING_KEY_FILE", key)
                .env("SCION_CACHE_MAX_GB", "0");
            for var in [
                "SCION_IOS_P12_PATH",
                "SCION_IOS_CERT_PATH",
                "SCION_IOS_IDENTITY",
                "SCION_IOS_TEAM_ID",
                "SCION_IOS_PROVISIONING_PROFILE",
                "ASC_KEY_ID",
            ] {
                command.env_remove(var);
            }
            command.output().unwrap()
        }

        fn json(&self, args: &[&str]) -> Value {
            let out = self.scion(args);
            let (stdout, stderr) =
                (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success(), "{args:?}\n{stdout}\n{stderr}");
            serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("{e}: {stdout}"))
        }

        fn failure(&self, args: &[&str]) -> String {
            let out = self.scion(args);
            assert!(!out.status.success(), "{args:?} succeeded");
            String::from_utf8_lossy(&out.stderr).into_owned()
        }

        /// Writes an `.ipa` that passes the store audit.
        fn ipa(&self) -> PathBuf {
            let app = "ipa/Payload/Demo.app";
            let spec = IosBundleSpec {
                executable: "demo".into(),
                app_name: "Demo".into(),
                bundle_id: "com.scion.demo".into(),
                short_version: "0.1.0".into(),
                build_version: "1".into(),
                min_ios_version: "15.0".into(),
            };
            self.write(&format!("{app}/Info.plist"), generate_ios_release_plist(&spec));
            self.write(&format!("{app}/PrivacyInfo.xcprivacy"), generate_ios_privacy_manifest());
            self.write(&format!("{app}/_CodeSignature/CodeResources"), "original");
            // A 64-bit Mach-O header and one LC_BUILD_VERSION, for iOS 15.
            let words = [
                0xfeed_facfu32, 0x0100_000c, 0, 2, 1, 24, 0, 0, 0x32, 24, 2, 15 << 16, 0, 0,
            ];
            let macho: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
            self.write(&format!("{app}/demo"), macho);
            let ipa = self.0.join("demo.ipa");
            let zip = Command::new("zip")
                .args(["-q", "-r"])
                .arg(&ipa)
                .arg("Payload")
                .current_dir(self.0.join("ipa"))
                .status();
            assert!(zip.unwrap().success());
            ipa
        }

        /// A `codesign` that seals the app with a listing of what is in it at the time.
        fn codesign(&self) {
            self.tool(
                "codesign",
                "case \"$1\" in --force) for app in \"$@\"; do :; done\n\
                 { cat \"$app/app.wasm\" 2>/dev/null; grep -A1 CFBundleVersion \"$app/Info.plist\"; } \
                 > \"$app/_CodeSignature/CodeResources\" ;; esac",
            );
        }
    }

    fn unzipped(archive: &Path, entry: &str) -> String {
        let out = Command::new("unzip").arg("-p").arg(archive).arg(entry).output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    #[test]
    fn a_hit_resigns_after_its_last_change_and_starts_no_native_tool() {
        let sandbox = Sandbox::new();
        for tool in ["xcodebuild", "gradle", "gradlew"] {
            sandbox.tool(tool, "exit 1");
        }
        sandbox.codesign();
        let wasm = sandbox.write("new.wasm", "\0asm-new");
        let wasm = wasm.to_str().unwrap();
        let ship = |extra: &[&str]| {
            let mut args = vec![
                "ship", "--stage", "post-dev", "--platform", "ios", "--package", "demo",
                "--ad-hoc", "--static-only", "--wasm", wasm,
            ];
            args.extend(extra);
            sandbox.json(&args)
        };

        let planned = ship(&["--dry-run"]);
        assert_eq!(planned["cache"]["result"], "miss");
        let dir = shell_cache::entry_dir(
            &sandbox.scion_home(),
            BuildStage::PostDev,
            ShipPlatform::Ios,
            planned["native_fingerprint"].as_str().unwrap(),
        );
        let record = ShellRecord {
            fingerprint: planned["native_fingerprint"].as_str().unwrap().into(),
            package: "demo".into(),
            version: "0.1.0".into(),
            build_number: 1,
            wasm_sha256: Some("an older one".into()),
            ..ShellRecord::default()
        };
        shell_cache::store(&dir, &sandbox.ipa(), record).unwrap();
        fs::write(dir.join("Entitlements.plist"), "").unwrap();

        let report = ship(&["--build-number", "42"]);
        assert_eq!(report["cache"]["result"], "hit", "{report:#}");
        let ipa = sandbox.app().join("target/ship/demo.ipa");
        let entries = inspect_zip_entries(&ipa).unwrap();
        for file in ["app.wasm", "patch-manifest.json"] {
            assert!(entries.contains(&format!("Payload/Demo.app/{file}")), "{entries:?}");
        }
        // The signature was made when the app already held what it ships with.
        let seal = unzipped(&ipa, "Payload/Demo.app/_CodeSignature/CodeResources");
        assert!(seal.contains("asm-new") && seal.contains("<string>42</string>"), "{seal}");

        let manifest: PatchManifest =
            serde_json::from_str(&unzipped(&ipa, "Payload/Demo.app/patch-manifest.json")).unwrap();
        verify_patch_manifest(
            &public_key_from_secret(&KEY),
            &manifest,
            b"\0asm-new",
            &native_abi_fingerprint(),
        )
        .unwrap();

        let log = sandbox.log();
        let sign = log.lines().find(|line| line.starts_with("codesign --force")).unwrap();
        assert!(sign.contains("--sign - --entitlements"), "{sign}");
        assert!(!log.contains("xcodebuild") && !log.contains("gradle"), "{log}");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_miss_builds_in_the_cache_and_the_next_ship_is_a_hit() {
        let sandbox = Sandbox::new();
        sandbox.codesign();
        sandbox.tool("rustup", "echo aarch64-apple-ios");
        let ipa = sandbox.ipa();
        sandbox.tool(
            "xcodebuild",
            &format!(
                "while [ $# -gt 0 ]; do case \"$1\" in\n\
                 archive) archive=1 ;;\n\
                 -archivePath) [ -z \"$archive\" ] || mkdir -p \"$2/dSYMs\" ;;\n\
                 -exportPath) mkdir -p \"$2\"; cp '{}' \"$2/demo.ipa\" ;;\n\
                 esac; shift; done",
                ipa.display()
            ),
        );
        sandbox.write("app/scion.toml", "[ios]\nteam_id = \"TEAM123456\"\nsigning_identity = \"Me\"\n");
        sandbox.fingerprint(|_| {}); // Has Cargo write its lockfile.
        let before = sandbox.app_files();
        let ship = |build: &str| {
            sandbox.json(&[
                "ship", "--stage", "production", "--platform", "ios", "--package", "demo",
                "--static-only", "--build-number", build, "--out-dir", "../out",
            ])
        };

        let report = ship("1");
        assert_eq!(report["cache"]["result"], "miss", "{report:#}");
        let fingerprint = report["native_fingerprint"].as_str().unwrap();
        let dir = sandbox.scion_home().join("cache/ship/production/ios").join(fingerprint);
        for file in [
            "shell.json",
            "demo.ipa",
            "Entitlements.plist",
            "App.xcarchive/dSYMs",
            "build/App.xcodeproj/project.pbxproj",
            "build/Info.plist",
            "build/Entitlements.plist",
            "build/PrivacyInfo.xcprivacy",
            "build/ExportOptions.plist",
        ] {
            assert!(dir.join(file).exists(), "{file}");
        }
        let info = fs::read_to_string(dir.join("build/Info.plist")).unwrap();
        assert!(info.contains("<key>ScionOtaChannel</key>\n    <string>production</string>"));
        let mut expected = before;
        expected.insert(sandbox.app().join("scion-abi.lock"));
        assert_eq!(sandbox.app_files(), expected, "the build left files in the app");
        assert!(sandbox.0.join("out/demo-1.xcarchive/dSYMs").is_dir());
        assert_eq!(report["doctor"][0]["ok"], true);

        let built = sandbox.log();
        assert!(built.contains("xcodebuild archive") && built.contains("xcodebuild -exportArchive"));
        assert_eq!(ship("2")["cache"]["result"], "hit");
        let log = sandbox.log();
        let hit = log.strip_prefix(&built).unwrap();
        assert!(!hit.contains("archive") && hit.contains("codesign --force --sign Me"), "{hit}");

        let rows = sandbox.json(&["ship", "--status", "--json"]);
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!(rows[0]["fingerprint"], fingerprint);
        let table = sandbox.scion(&["ship", "--status"]);
        let table = String::from_utf8_lossy(&table.stdout).into_owned();
        assert!(table.contains("production") && table.contains(&fingerprint[..12]), "{table}");
    }

    #[test]
    fn a_gradle_project_is_generated_in_the_cache() {
        let sandbox = Sandbox::new();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let runner = "templates/android-runner/ScionActivity.aar";
        sandbox.write(&format!("app/{runner}"), fs::read(root.join(runner)).unwrap());
        let before = sandbox.app_files();
        let library = sandbox.write("libdemo.so", "elf");
        let mut opts = sandbox.options(ShipPlatform::Android);
        opts.version = "1.5.0".into();
        opts.build_number = 12;

        let dir = shell_cache::entry_dir(
            &sandbox.scion_home(),
            BuildStage::PostDev,
            ShipPlatform::Android,
            "abc",
        );
        assert!(dir.starts_with(&sandbox.0));
        scion_cli::gradle::write_project(
            &dir.join("build"),
            &opts,
            &[("arm64-v8a".to_string(), library)],
        )
        .unwrap();
        let read = |file: &str| fs::read_to_string(dir.join("build").join(file)).unwrap();
        let gradle = read("build.gradle.kts");
        for expected in [
            "applicationId = \"com.scion.demo\"",
            "versionCode = 12",
            "versionName = \"1.5.0\"",
            "include(\"*.jar\", \"*.aar\")",
        ] {
            assert!(gradle.contains(expected), "{expected} not in {gradle}");
        }
        let manifest = read("src/main/AndroidManifest.xml");
        assert!(manifest.contains("android:name=\"scion.ota_channel\" android:value=\"staging\""));
        assert!(dir.join("build/src/main/jniLibs/arm64-v8a/libdemo.so").is_file());
        assert!(dir.join("build/libs/scion-runner.jar").is_file());
        assert!(dir.join("build/settings.gradle.kts").is_file());
        assert_eq!(sandbox.app_files(), before);
    }

    // scion ota publish

    fn publish(stage: &'static str, version: &'static str) -> Vec<&'static str> {
        vec![
            "ota", "publish", "--stage", stage, "--version", version, "--wasm", "../app.wasm",
        ]
    }

    fn publishable() -> Sandbox {
        let sandbox = Sandbox::new();
        for tool in ["xcodebuild", "gradle", "gradlew", "codesign", "cargo", "curl"] {
            sandbox.tool(tool, "exit 1");
        }
        sandbox.write("app.wasm", "\0asm-patch");
        sandbox.write("app/scion-abi.lock", native_abi_fingerprint());
        sandbox
    }

    #[test]
    fn publish_signs_onto_the_channel_without_any_native_tool() {
        let sandbox = publishable();
        for (stage, channel) in [("post-dev", "staging"), ("production", "production")] {
            let report = sandbox.json(&publish(stage, "1.0.1"));
            assert_eq!(report["channel"], channel);
            let dir = sandbox.app().join("dist/ota").join(channel);
            let wasm = fs::read(dir.join("app.wasm")).unwrap();
            let manifest: PatchManifest =
                serde_json::from_slice(&fs::read(dir.join("patch-manifest.json")).unwrap()).unwrap();
            assert_eq!(manifest.version, "1.0.1");
            verify_patch_manifest(
                &public_key_from_secret(&KEY),
                &manifest,
                &wasm,
                &native_abi_fingerprint(),
            )
            .unwrap();
        }
        assert_eq!(sandbox.log(), "", "a native tool ran");
    }

    #[test]
    fn publish_refuses_downgrades_and_other_abis() {
        let sandbox = publishable();
        sandbox.json(&publish("production", "1.2.0"));
        for version in ["1.2.0", "1.1.9", "1.2.0-rc1"] {
            assert!(sandbox.failure(&publish("production", version)).contains("downgrade"));
        }
        // Channels have versions of their own.
        sandbox.json(&publish("post-dev", "1.0.0"));
        sandbox.json(&publish("production", "1.10.0"));

        assert!(sandbox.failure(&publish("dev", "2.0.0")).contains("no OTA channel"));
        sandbox.write("app.wasm", "not wasm");
        assert!(sandbox.failure(&publish("production", "2.0.0")).contains("WebAssembly"));
        sandbox.write("app.wasm", "\0asm");
        sandbox.write("app/scion-abi.lock", "another");
        assert!(sandbox.failure(&publish("production", "2.0.0")).contains("ABI changed"));
        fs::remove_file(sandbox.app().join("scion-abi.lock")).unwrap();
        assert!(sandbox.failure(&publish("production", "2.0.0")).contains("ship the app first"));
        assert_eq!(sandbox.log(), "");
    }

    #[test]
    fn publish_goes_where_scion_toml_says() {
        let sandbox = publishable();
        sandbox.write(
            "app/scion.toml",
            "[ota.channels]\nstaging = \"../cdn/staging\"\nproduction = \"https://cdn.example.com/live/\"\n",
        );
        sandbox.json(&publish("post-dev", "1.0.0"));
        assert!(sandbox.0.join("cdn/staging/app.wasm").is_file());

        let push = |stage: &'static str, version: &'static str| {
            [publish(stage, version), vec!["--push"]].concat()
        };
        assert!(sandbox.failure(&push("post-dev", "1.0.1")).contains("https://"));
        // Without --push, nothing leaves the machine.
        sandbox.json(&publish("production", "1.0.0"));
        assert_eq!(sandbox.log(), "");
        assert!(sandbox.app().join("dist/ota/production/app.wasm").is_file());

        sandbox.tool("curl", "case \"$*\" in *http_code*) printf '\\n404' ;; esac");
        sandbox.json(&push("production", "1.0.1"));
        let log = sandbox.log();
        let calls: Vec<&str> = log
            .lines()
            .filter_map(|line| line.split_once("https://cdn.example.com/live/"))
            .map(|(_, file)| file)
            .collect();
        assert_eq!(calls, ["patch-manifest.json", "app.wasm", "patch-manifest.json"], "{log}");

        // The remote channel sets the floor too.
        let newer = "printf '{\"version\":\"9.0.0\",\"abi_version\":1,\"native_abi_fingerprint\":\"\",\
                     \"sha256\":\"\",\"ed25519_sig\":\"\"}\\n200'";
        sandbox.tool("curl", newer);
        assert!(sandbox.failure(&push("production", "1.0.2")).contains("downgrade"));

        sandbox.write("app/scion.toml", "[ota.channels]\nproduction = \"http://cdn.example.com\"\n");
        assert!(sandbox.failure(&push("production", "1.0.3")).contains("https"));
    }

    // scion open ios

    #[test]
    fn open_ios_generates_a_host_project_outside_version_control() {
        let sandbox = Sandbox::new();
        sandbox.tool("xcodebuild", "exit 1");
        sandbox.tool("open", "exit 1");
        sandbox.write("vendor/Scan.xcframework/ios-arm64/Scan.framework/Scan", "lib");
        sandbox.write("vendor/Old.xcframework/ios-arm64/libold.a", "lib");
        sandbox.write("app/icon.png", "png");
        sandbox.write("app/assets/logo.png", "png");
        sandbox.write("app/.gitignore", "/target");
        sandbox.write(
            "app/scion-plugin.toml",
            "[plugin]\nname = \"cam\"\n[ios.info_plist]\nNSCameraUsageDescription = \"To scan\"\n\
             [ios.entitlements]\naps-environment = \"production\"\n",
        );
        sandbox.write(
            "app/scion.toml",
            "[app]\nbundle_id = \"com.example.demo\"\nicon = \"icon.png\"\n[links]\nscheme = \"demo\"\n\
             [ios]\nteam_id = \"TEAM123456\"\nframeworks = [\"StoreKit\"]\n\
             xcframeworks = [\"../vendor/Scan.xcframework\", \"../vendor/Old.xcframework\"]\n",
        );
        sandbox.write("app.wasm", "\0asm");
        let open = ["open", "ios", "--no-open", "--wasm", "../app.wasm"];
        let out = sandbox.scion(&open);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

        let ios = sandbox.app().join(".scion/ios");
        let read = |file: &str| fs::read_to_string(ios.join(file)).unwrap();
        let project = read("App.xcodeproj/project.pbxproj");
        for expected in [
            "isa = PBXShellScriptBuildPhase",
            "build-native.sh",
            "build/libscion_app.a",
            "System/Library/Frameworks/UIKit.framework",
            "System/Library/Frameworks/CoreText.framework",
            "System/Library/Frameworks/Security.framework",
            "System/Library/Frameworks/AuthenticationServices.framework",
            "System/Library/Frameworks/StoreKit.framework",
            "Scan.xcframework",
            "Old.xcframework",
            "isa = PBXCopyFilesBuildPhase",
            "isa = PBXResourcesBuildPhase",
            "DEVELOPMENT_TEAM = \"TEAM123456\"",
            "PRODUCT_BUNDLE_IDENTIFIER = \"com.example.demo\"",
            "ASSETCATALOG_COMPILER_APPICON_NAME",
        ] {
            assert!(project.contains(expected), "{expected} not in {project}");
        }
        for resource in ["app.wasm", "patch-manifest.json", "PrivacyInfo.xcprivacy", "Assets.xcassets", "assets"] {
            let id = project
                .lines()
                .find(|line| line.contains("PBXFileReference") && line.contains(&format!("name = \"{resource}\"")))
                .and_then(|line| line.split_whitespace().next())
                .unwrap_or_else(|| panic!("{resource} not in {project}"));
            let build = project
                .lines()
                .find(|line| line.contains("PBXBuildFile") && line.contains(id))
                .and_then(|line| line.split_whitespace().next())
                .unwrap();
            let phase = project.lines().find(|line| line.contains("PBXResourcesBuildPhase")).unwrap();
            assert!(phase.contains(build), "{resource} is not copied into the app");
        }
        // Frameworks are embedded, static libraries are not.
        assert_eq!(project.matches("CodeSignOnCopy").count(), 1);

        let script = read("build-native.sh");
        for expected in [
            "target=aarch64-apple-ios ",
            "cargo rustc --target \"$target\" --release",
            "--crate-type staticlib",
            ".scion/cache/target/",
            "libscion_app.a",
            "native_fingerprint unchanged",
        ] {
            assert!(script.contains(expected), "{expected} not in {script}");
        }
        let syntax = Command::new("sh").arg("-n").arg(ios.join("build-native.sh")).status();
        assert!(syntax.unwrap().success());
        let info = read("Info.plist");
        for expected in ["NSCameraUsageDescription", "CFBundleURLSchemes", "com.example.demo"] {
            assert!(info.contains(expected), "{expected} not in {info}");
        }
        assert!(read("Entitlements.plist").contains("aps-environment"));
        assert!(read("main.c").contains("scion_app_main"));

        // Generated files neither fail `scion check` nor show up in Git.
        assert!(run_check(&sandbox.app(), false).passed);
        let ignore = sandbox.app().join(".gitignore");
        let ignored = fs::read_to_string(&ignore).unwrap();
        assert_eq!(ignored, "/target\n.scion/*\n!.scion/plugins/\n");

        // Generating again changes nothing, not even timestamps.
        let files = sandbox.app_files();
        let written = fs::metadata(ios.join("App.xcodeproj/project.pbxproj")).unwrap().modified().unwrap();
        assert!(sandbox.scion(&open).status.success());
        assert_eq!(files, sandbox.app_files());
        assert_eq!(project, read("App.xcodeproj/project.pbxproj"));
        assert_eq!(ignored, fs::read_to_string(&ignore).unwrap());
        let again = fs::metadata(ios.join("App.xcodeproj/project.pbxproj")).unwrap().modified().unwrap();
        assert_eq!(written, again);
        assert_eq!(sandbox.log(), "", "--no-open ran a tool");
    }

    #[test]
    fn open_ios_respects_an_existing_gitignore_entry() {
        for entry in [".scion/", "/.scion", ".scion/*"] {
            let sandbox = Sandbox::new();
            let ignore = sandbox.write("app/.gitignore", format!("{entry}\n"));
            assert!(sandbox.scion(&["open", "ios", "--no-open"]).status.success());
            assert_eq!(fs::read_to_string(ignore).unwrap(), format!("{entry}\n"));
        }
        let sandbox = Sandbox::new();
        assert!(sandbox.scion(&["open", "ios", "--no-open"]).status.success());
        assert!(fs::read_to_string(sandbox.app().join(".gitignore")).unwrap().contains(".scion/"));
        assert!(sandbox.failure(&["open", "android"]).contains("usage"));
        assert!(sandbox.failure(&["open", "ios", "--nope"]).contains("--nope"));
    }

    #[test]
    fn the_docs_cover_the_release_commands() {
        let sandbox = Sandbox::new();
        for args in [vec!["docs", "--llms"], vec!["docs", "--llms", "--topic", "shipping"]] {
            let out = sandbox.scion(&args);
            let text = String::from_utf8_lossy(&out.stdout);
            for command in [
                "scion ship --stage",
                "--force-rebuild",
                "scion ship --status",
                "scion ota publish --stage",
                "scion open ios",
            ] {
                assert!(text.contains(command), "{command} not in {args:?}");
            }
        }
    }
}
