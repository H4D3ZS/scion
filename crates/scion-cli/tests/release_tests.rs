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
        sandbox.write("app/Cargo.lock", "version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"0.1.0\"\n");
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
        scion_cli::build_cache::forget_build_files(&self.app());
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

/// A change of any file that a source could include is another app. A tag that says "a cache" and a name with a dot hid files.
#[test]
fn a_file_that_says_it_is_a_cache_is_a_source_all_the_same() {
    let sandbox = Sandbox::new();
    sandbox.write("app/src/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55");
    sandbox.write("app/src/.hidden.rs", "");
    let mut seen = BTreeSet::from([sandbox.fingerprint(|_| {})]);
    // A manifest makes no crate of a directory that the app does not use as one.
    sandbox.write("app/src/parts/Cargo.toml", "[package]\nname = \"parts\"\nversion = \"0.1.0\"\n");
    for file in ["app/src/lib.rs", "app/src/.hidden.rs", "app/.sources/more.rs", "app/src/parts/mod.rs"] {
        sandbox.write(file, "// changed");
        assert!(seen.insert(sandbox.fingerprint(|_| {})), "{file}");
    }
    // Where Cargo builds is no source, and neither is what Scion generates.
    for file in ["app/target/debug/x", "app/.scion/ios/App.xcodeproj/x"] {
        sandbox.write(file, "built");
        assert!(!seen.insert(sandbox.fingerprint(|_| {})), "{file}");
    }
    // Unless somebody has committed it: then it is no output, whatever its directory is called.
    sandbox.write("app/dist/table.rs", "one");
    let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(sandbox.app()).args(args).status().unwrap().success());
    git(&["init", "-q"]);
    git(&["add", "-f", "dist/table.rs"]);
    for text in ["one", "two"] {
        sandbox.write("app/dist/table.rs", text);
        assert!(seen.insert(sandbox.fingerprint(|_| {})), "{text}");
    }
}

/// `Cargo.lock` does not hold what stands in for crates.io in the repository.
#[test]
fn a_change_of_a_vendored_crate_is_another_fingerprint() {
    let sandbox = Sandbox::new();
    let mut seen = BTreeSet::new();
    sandbox.write("app/.cargo/config.toml", "[source.crates-io]\nreplace-with = \"v\"\n[source.v]\ndirectory = \"vendor\"\n");
    for text in ["one", "two"] {
        sandbox.write("app/vendor/itoa/src/lib.rs", text);
        assert!(seen.insert(sandbox.fingerprint(|_| {})), "{text}");
    }
}

/// A shell from before a check was written passed no such check. What the build is made of is in the fingerprint, and every piece of it
/// counts.
#[test]
fn a_package_of_other_tools_or_rules_is_not_reused() {
    let sandbox = Sandbox::new();
    let mut opts = sandbox.options(ShipPlatform::Android);
    let settings = ReleaseSettings::resolve(&mut opts).unwrap();
    let inputs = collect_inputs(&opts, &settings, SourceCoverage::Always).unwrap();
    let lists = Path::new(env!("CARGO_MANIFEST_DIR")).join("bundled");
    let tools = inputs.get("tools").expect("the tools are an input");
    for list in ["android-gradle/toolchain.sha256", "android-sdk/packages.sha256"] {
        assert!(tools.contains(&scion_ota::sha256_hex(&fs::read(lists.join(list)).unwrap())), "{list} is not in {tools}");
    }
    assert!(inputs.get("rules").is_some());
    let mut other = inputs.clone();
    other.add("rules", "another");
    assert_ne!(other.digest(), inputs.digest());
}

/// The locks of the native packages are at the root of a workspace, which is no crate that the app depends on. A cached
/// shell with the library they had before must not ship.
#[test]
fn a_changed_lock_of_native_packages_is_another_fingerprint() {
    let sandbox = Sandbox::new();
    let mut seen = BTreeSet::from([sandbox.fingerprint(|_| {})]);
    for lock in ["Package.resolved", "verification-metadata.xml"] {
        for text in ["one", "two"] {
            sandbox.write(&format!("app/{lock}"), text);
            assert!(seen.insert(sandbox.fingerprint(|_| {})), "{lock} {text}");
        }
    }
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
    let settings = fs::read_to_string(sandbox.app().join("scion.toml")).unwrap();
    sandbox.write("app/scion.toml", settings.replace("[app]\n", "[app]\nversion = \"9.9.9\"\nbuild = 99\n"));
    assert_eq!(before, sandbox.fingerprint(|_| {}));

    // With a guest, the app's code is in app.wasm.
    sandbox.write("app/scion.toml", "[ship]\nguest = \"demo-wasm\"\n");
    let before = sandbox.fingerprint(|_| {});
    sandbox.write("app/src/lib.rs", "//! Changed.\n");
    assert_eq!(before, sandbox.fingerprint(|_| {}));
    // The guest does not bring the assets along.
    sandbox.write("app/assets/logo.png", "png");
    assert_ne!(before, sandbox.fingerprint(|_| {}));
}

#[test]
fn fingerprint_covers_the_compiler_and_its_flags() {
    let print = |rustc: &str, env: &[(&str, &str)]| {
        let mut inputs = FingerprintInputs::default();
        inputs.add_toolchain(rustc.into(), env.iter().map(|(k, v)| (k.into(), v.into())));
        inputs.digest()
    };
    let plain = print("rustc 1.98.1", &[]);
    assert_eq!(plain, print("rustc 1.98.1", &[("PATH", "/bin")]));
    assert_eq!(plain, print("rustc 1.98.1", &[("CARGO_TARGET_DIR", "/t")]));
    assert_ne!(plain, print("rustc 1.98.2", &[]));
    for name in [
        "RUSTFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
        "CARGO_TARGET_AARCH64_APPLE_IOS_RUSTFLAGS",
        "CARGO_PROFILE_RELEASE_OPT_LEVEL",
        "CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER",
        "RUSTC",
        "RUSTC_WRAPPER",
        "CC_aarch64_linux_android",
    ] {
        assert_ne!(
            plain,
            print("rustc 1.98.1", &[(name, "-Copt-level=1")]),
            "{name}"
        );
    }
}

#[test]
fn fingerprint_covers_modules_named_like_build_output() {
    let sandbox = Sandbox::new();
    let mut seen = BTreeSet::from([sandbox.fingerprint(|_| {})]);
    for path in [
        "app/src/target/mod.rs",
        "app/src/dist/mod.rs",
        "app/assets/dist/logo.svg",
    ] {
        sandbox.write(path, "one");
        assert!(seen.insert(sandbox.fingerprint(|_| {})), "{path}");
        sandbox.write(path, "two");
        assert!(seen.insert(sandbox.fingerprint(|_| {})), "{path}");
    }
    // Real build output does not count, wherever it is.
    for path in ["app/target/x.rs", "app/dist/x.js"] {
        sandbox.write(path, "one");
        assert!(!seen.insert(sandbox.fingerprint(|_| {})), "{path}");
    }
}

/// The runner is in this `scion`, and a file of its name above the app is another thing.
#[test]
fn a_runner_in_a_parent_directory_is_no_part_of_the_fingerprint() {
    let sandbox = Sandbox::new();
    let mut prints = BTreeSet::new();
    for dex in ["dex-1", "dex-2"] {
        sandbox.write("templates/android-runner/classes.dex", dex);
        let mut opts = sandbox.options(ShipPlatform::Android);
        let settings = ReleaseSettings::resolve(&mut opts).unwrap();
        prints.insert(
            collect_inputs(&opts, &settings, SourceCoverage::Always)
                .unwrap()
                .digest(),
        );
    }
    assert_eq!(prints.len(), 1);
}

/// An adapter is in the shell, so a cached shell of an app with a guest does not have a changed one.
#[test]
fn fingerprint_covers_the_android_adapters_of_plugins() {
    let sandbox = Sandbox::new();
    sandbox.write("app/plugins/pay/Cargo.toml", "[package]\nname = \"scion-plugin-pay\"\nversion = \"0.1.0\"\n");
    sandbox.write("app/plugins/pay/scion-plugin.toml", "[plugin]\nname = \"scion-plugin-pay\"\nnative = [\"android\"]\n");
    let mut prints = BTreeSet::new();
    for java in ["one", "two"] {
        sandbox.write("app/plugins/pay/native/android/PayPlugin.java", java);
        let mut opts = sandbox.options(ShipPlatform::Android);
        let mut settings = ReleaseSettings::resolve(&mut opts).unwrap();
        settings.has_guest = true;
        prints.insert(collect_inputs(&opts, &settings, SourceCoverage::UnlessGuest).unwrap().digest());
    }
    assert_eq!(prints.len(), 2);
}

#[test]
fn fingerprint_covers_the_workspace_around_the_app() {
    let sandbox = Sandbox::new();
    sandbox.write(
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"app\", \"other\"]\n",
    );
    let other = |version: &str| format!("[package]\nname = \"other\"\nversion = \"{version}\"\n");
    sandbox.write("other/Cargo.toml", other("0.1.0"));
    sandbox.write("other/src/lib.rs", "");
    let lock = || scion_cli::lockfile::bring_along(&sandbox.app()).unwrap();
    lock();
    let mut seen = BTreeSet::from([sandbox.fingerprint(|_| {})]);
    assert!(
        !seen.insert(sandbox.fingerprint(|_| {})),
        "not deterministic"
    );

    // A member the app does not use shows in the shared lockfile only.
    sandbox.write("other/Cargo.toml", other("0.2.0"));
    lock();
    assert!(seen.insert(sandbox.fingerprint(|_| {})), "Cargo.lock");
    sandbox.write(
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"app\", \"other\"]\n\n[profile.release]\nopt-level = 3\n",
    );
    assert!(seen.insert(sandbox.fingerprint(|_| {})), "Cargo.toml");
    for (path, flag) in [
        (".cargo/config.toml", "one"),
        (".cargo/config.toml", "two"),
        ("app/.cargo/config.toml", "one"),
    ] {
        sandbox.write(
            path,
            format!("[target.aarch64-apple-ios]\nrustflags = [\"--cfg={flag}\"]\n"),
        );
        assert!(seen.insert(sandbox.fingerprint(|_| {})), "{path}: {flag}");
    }

    // The same holds when Cargo cannot resolve the project.
    sandbox.write("other/Cargo.toml", "not a manifest");
    seen.insert(sandbox.fingerprint(|_| {}));
    sandbox.write("Cargo.lock", LOCK);
    assert!(
        seen.insert(sandbox.fingerprint(|_| {})),
        "unresolved Cargo.lock"
    );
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
fn a_shell_with_a_guest_is_rebuilt_when_its_own_code_changes() {
    let sandbox = Sandbox::new();
    sandbox.write("app/scion.toml", "[ship]\nguest = \"demo-wasm\"\n");
    let ipa = sandbox.write("built/demo.ipa", "signed");
    cache_shell(&sandbox, ShipPlatform::Ios, &sandbox.decide(|_| {}).0, &ipa);
    assert_eq!(sandbox.decide(|_| {}).1, CacheDecision::Hit);
    sandbox.write("app/src/lib.rs", "//! Changed.\n");
    assert!(matches!(
        sandbox.decide(|_| {}).1,
        CacheDecision::Miss { .. }
    ));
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
    use scion_ota::{
        AppIdentity, OtaError, PatchManifest, TrustedKeys, encode_hex, public_key_from_secret,
        unix_now, verify_patch_manifest,
    };
    use scion_wasm_abi::native_abi_fingerprint;
    use serde_json::Value;

    const KEY: [u8; 32] = [7; 32];

    /// Whether version `native` of the demo app, on `channel`, accepts a patch.
    fn accepts(
        native: &str,
        channel: &str,
        manifest: &PatchManifest,
        wasm: &[u8],
    ) -> Result<(), OtaError> {
        verify_patch_manifest(
            &TrustedKeys::new(public_key_from_secret(&KEY)),
            &AppIdentity::new("com.scion.demo", channel, native),
            unix_now(),
            manifest,
            wasm,
            &native_abi_fingerprint(),
        )
    }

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
            self.scion_with(args, &[])
        }

        /// [`Self::scion`] with more in its environment. Nothing of this machine's signing setup or Android
        /// SDK is in it otherwise.
        fn scion_with(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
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
                "ANDROID_HOME",
                "ANDROID_SDK_ROOT",
                "SCION_ANDROID_KEYSTORE_PATH",
                "SCION_ANDROID_KEY_ALIAS",
                "SCION_ANDROID_KEYSTORE_PASS",
                "SCION_ANDROID_KEY_PASS",
            ] {
                command.env_remove(var);
            }
            command.envs(env.iter().copied()).output().unwrap()
        }

        /// Makes the app the framework's demo, which passes every strict check: the CLI carries it compiled,
        /// so `scion verify` runs without a build.
        fn make_verifiable(&self) {
            let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
            let read = |file: &str| fs::read_to_string(checkout.join(file)).unwrap();
            self.write(
                "app/Cargo.toml",
                format!(
                    "[package]\nname = \"hello-lippie\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n\n\
                     [dependencies]\nscion-ui = {{ path = {:?} }}\n\n\
                     [profile.release]\nopt-level = \"z\"\nlto = \"thin\"\nstrip = \"symbols\"\n",
                    checkout.join("crates/scion-ui")
                ),
            );
            self.write("app/src/lib.rs", read("examples/hello-lippie/src/lib.rs"));
            // The versions this workspace builds with, so that Cargo has them all.
            self.write("app/Cargo.lock", read("Cargo.lock"));
            scion_cli::lockfile::bring_along(&self.app()).unwrap();
            scion_cli::framework_lock::take_over(&self.app()).unwrap();
            // `scion check` looks for an Android SDK, and a store build is refused where it finds none.
            self.write("home/Library/Android/sdk/.keep", "");
            self.audit_finds(false);
        }

        /// A dependency audit that finds a vulnerability, or none.
        fn audit_finds(&self, vulnerable: bool) {
            let list = if vulnerable {
                r#"{"advisory":{"id":"RUSTSEC-2026-9999"},"package":{"name":"leaky","version":"1.0.0"}}"#
            } else {
                ""
            };
            self.tool("cargo-audit", &format!(r#"echo '{{"vulnerabilities":{{"list":[{list}]}},"warnings":{{}}}}'"#));
        }

        /// An Xcode that archives nothing and exports `ipa`.
        fn xcode_exports(&self, ipa: &Path) {
            let dwarf = "dSYMs/App.app.dSYM/Contents/Resources/DWARF/App";
            self.tool(
                "xcodebuild",
                &format!(
                    "while [ $# -gt 0 ]; do case \"$1\" in\n\
                     archive) archive=1 ;;\n\
                     -archivePath) [ -z \"$archive\" ] || {{ mkdir -p \"$2/$(dirname {dwarf})\"; echo line-tables > \"$2/{dwarf}\"; }} ;;\n\
                     -exportPath) mkdir -p \"$2\"; cp '{}' \"$2/demo.ipa\" ;;\n\
                     esac; shift; done",
                    ipa.display()
                ),
            );
        }

        /// A `codesign` that signs nothing and reads entitlements back.
        fn codesign_reads_back(&self) {
            self.tool(
                "codesign",
                "case \"$1\" in -d) echo '<plist version=\"1.0\"><dict><key>get-task-allow</key><false/></dict></plist>' ;; esac",
            );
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
        accepts("0.1.0", "staging", &manifest, b"\0asm-new").unwrap();

        let log = sandbox.log();
        let sign = log.lines().find(|line| line.starts_with("codesign --force")).unwrap();
        assert!(sign.contains("--sign - --entitlements"), "{sign}");
        // The fingerprint asks Xcode for its version, and nothing is built.
        let built = log.replace("xcodebuild -version\n", "");
        assert!(!built.contains("xcodebuild") && !built.contains("gradle"), "{log}");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_miss_builds_in_the_cache_and_the_next_ship_is_a_hit() {
        let sandbox = Sandbox::new();
        sandbox.make_verifiable();
        sandbox.codesign_reads_back();
        sandbox.tool("rustup", "echo aarch64-apple-ios");
        let ipa = sandbox.ipa();
        sandbox.xcode_exports(&ipa);
        sandbox.write(
            "app/scion.toml",
            "[app]\nbundle_id = \"com.scion.demo\"\n[ios]\nteam_id = \"TEAM123456\"\nsigning_identity = \"Me\"\n",
        );
        let before = sandbox.app_files();
        // TestFlight is a store, so the app is one that passes the strict checks. Only production keeps
        // `App.xcarchive` and its dSYMs, which the next test covers.
        let ship = |build: &str| {
            sandbox.json(&[
                "ship", "--stage", "post-dev", "--platform", "ios", "--package", "hello-lippie",
                "--static-only", "--build-number", build, "--out-dir", "../out",
            ])
        };

        let report = ship("1");
        assert_eq!(report["cache"]["result"], "miss", "{report:#}");
        let fingerprint = report["native_fingerprint"].as_str().unwrap();
        let dir = sandbox.scion_home().join("cache/ship/post-dev/ios").join(fingerprint);
        assert_eq!(report["preflight"]["policy"], "blocking");
        for file in [
            "shell.json",
            "hello-lippie.ipa",
            "Entitlements.plist",
            "build/App.xcodeproj/project.pbxproj",
            "build/Info.plist",
            "build/Entitlements.plist",
            "build/PrivacyInfo.xcprivacy",
            "build/ExportOptions.plist",
        ] {
            assert!(dir.join(file).exists(), "{file}");
        }
        let info = fs::read_to_string(dir.join("build/Info.plist")).unwrap();
        assert!(info.contains("<key>ScionOtaChannel</key>\n    <string>staging</string>"));
        let mut expected = before;
        expected.insert(sandbox.app().join("scion-abi.lock"));
        assert_eq!(sandbox.app_files(), expected, "the build left files in the app");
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
        assert!(table.contains("post-dev") && table.contains(&fingerprint[..12]), "{table}");
    }

    /// A crash in a store build can only be read with the dSYMs of that very build, so a production ship
    /// keeps its archive twice: with the cached shell, and beside the app it delivers. The app here is the
    /// framework's demo, because a production ship is refused unless `scion verify` ran and passed, and the
    /// CLI carries that one compiled.
    #[test]
    #[cfg(target_os = "macos")]
    fn a_production_ship_keeps_the_archive_and_its_dsyms() {
        let sandbox = Sandbox::new();
        sandbox.make_verifiable();
        sandbox.write(
            "app/scion.toml",
            "[app]\nname = \"Demo\"\nbundle_id = \"com.scion.demo\"\n\
             [ios]\nteam_id = \"TEAM123456\"\nsigning_identity = \"Me\"\n",
        );
        sandbox.tool("rustup", "echo aarch64-apple-ios");
        sandbox.codesign_reads_back();
        let ipa = sandbox.ipa();
        let dwarf = "dSYMs/App.app.dSYM/Contents/Resources/DWARF/App";
        sandbox.xcode_exports(&ipa);
        let ship = |build: &str| {
            sandbox.json(&[
                "ship", "--stage", "production", "--platform", "ios", "--package", "hello-lippie",
                "--static-only", "--build-number", build, "--out-dir", "../out",
            ])
        };

        let report = ship("1");
        // What a store build is refused without.
        let preflight = &report["preflight"];
        assert_eq!(preflight["verify"]["app"], "hello-lippie", "{report:#}");
        assert_eq!(preflight["verify"]["passed"], true);
        assert_eq!(preflight["check"]["status"], "pass");
        assert!(sandbox.log().contains("cargo-audit audit --json"), "{}", sandbox.log());

        assert_eq!(report["cache"]["result"], "miss");
        let dir = sandbox.scion_home().join("cache/ship/production/ios").join(report["native_fingerprint"].as_str().unwrap());
        assert!(dir.join("shell.json").is_file());
        assert!(!dir.join("build/App.xcarchive").exists(), "moved, not kept twice");
        let symbols = |archive: PathBuf| fs::read_to_string(archive.join(dwarf)).unwrap_or_else(|e| panic!("{}: {e}", archive.display()));
        assert_eq!(symbols(dir.join("App.xcarchive")), "line-tables\n");
        assert_eq!(symbols(sandbox.0.join("out/hello-lippie-1.xcarchive")), "line-tables\n");
        assert!(sandbox.0.join("out/hello-lippie.ipa").is_file());
        let info = fs::read_to_string(dir.join("build/Info.plist")).unwrap();
        assert!(info.contains("<key>ScionOtaChannel</key>\n    <string>production</string>"));

        // A shell from the cache holds the code of the first build, so it goes out with the same symbols.
        let built = sandbox.log().matches("xcodebuild archive").count();
        assert_eq!(ship("2")["cache"]["result"], "hit");
        assert_eq!(sandbox.log().matches("xcodebuild archive").count(), built, "a hit builds nothing");
        assert_eq!(symbols(sandbox.0.join("out/hello-lippie-2.xcarchive")), "line-tables\n");
        assert_eq!(symbols(sandbox.0.join("out/hello-lippie-1.xcarchive")), "line-tables\n", "the first build's stay");
    }

    /// Cargo as it is, except that `build` compiles nothing and reports `built`, and that `metadata --no-deps`
    /// goes through `filter`. `cargo audit` finds nothing, as an alias in the app's `.cargo/config.toml` can have it: nobody asks it.
    fn cargo_builds(sandbox: &Sandbox, built: &str, filter: &str) {
        let real = scion_cli::paths::find_tool_in_path("cargo").unwrap();
        let real = real.display();
        sandbox.tool(
            "cargo",
            &format!(
                "locked=; [ \"$1\" = --locked ] && {{ locked=$1; shift; }}\n\
                 case \"$1 $2\" in\n\"metadata --no-deps\") '{real}' \"$@\" | {filter} ;;\n\
                 build*) echo '{built}' ;;\naudit*) echo '{{\"vulnerabilities\":{{\"list\":[]}},\"warnings\":{{}}}}' ;;\n*) exec '{real}' $locked \"$@\" ;;\nesac"
            ),
        );
    }

    /// With `--upload` the comparison came after the upload.
    #[test]
    #[cfg(target_os = "macos")]
    fn another_rust_than_the_release_stops_a_ship_before_it_begins() {
        let sandbox = Sandbox::new();
        let wrong = "[pkg.rustc.target.aarch64-apple-darwin]\nxz_hash = \"00\"\n[pkg.rustc.target.x86_64-apple-darwin]\nxz_hash = \"00\"\n";
        sandbox.write("rust/lib/rustlib/multirust-channel-manifest.toml", wrong);
        let real = scion_cli::paths::find_tool_in_path("rustc").unwrap();
        let script = format!("case \"$*\" in -V) echo 'rustc 1.98.1 (x)' ;; '--print sysroot') echo '{}' ;; *) exec '{}' \"$@\" ;; esac", sandbox.0.join("rust").display(), real.display());
        sandbox.tool("rustc", &script);
        sandbox.tool("xcrun", "exit 1");
        sandbox.audit_finds(false);
        let said = sandbox.failure(&["ship", "--platform", "ios", "--upload", "--static-only", "--out-dir", "../out"]);
        assert!(said.contains("the installed Rust 1.98.1 is not the release"), "{said}");
        assert!(!sandbox.log().contains("altool") && !sandbox.log().contains("cargo-audit") && !sandbox.0.join("out").exists(), "{}", sandbox.log());
    }

    /// The first production ship of a shell was held to the store checks, and every later one from the cache,
    /// the uploaded one too, was only told what they found.
    #[test]
    #[cfg(target_os = "macos")]
    fn a_cached_shell_is_held_to_the_store_checks_like_a_new_one() {
        let sandbox = Sandbox::new();
        sandbox.make_verifiable();
        sandbox.write("app/scion.toml", "[app]\nbundle_id = \"com.scion.demo\"\n[ios]\nteam_id = \"TEAM123456\"\nsigning_identity = \"Me\"\n");
        sandbox.tool("rustup", "echo aarch64-apple-ios");
        sandbox.codesign_reads_back();
        sandbox.xcode_exports(&sandbox.ipa());
        sandbox.tool("xcrun", "exit 1");
        cargo_builds(&sandbox, "", "cat");
        let args = |build: &'static str, extra: &[&'static str]| {
            let ship = [
                "ship", "--stage", "production", "--platform", "ios", "--package", "hello-lippie",
                "--static-only", "--out-dir", "../out", "--build-number", build,
            ];
            [&ship[..], extra].concat()
        };
        assert_eq!(sandbox.json(&args("1", &[]))["cache"]["result"], "miss");
        assert_eq!(sandbox.json(&args("2", &[]))["cache"]["result"], "hit", "the shell is good for more than one ship");
        let ipa = sandbox.0.join("out/hello-lippie.ipa");
        let delivered = fs::read(&ipa).unwrap();

        // Every case is tried, and what got through is said at the end.
        let mut got_through = Vec::new();
        let mut refused = |why: &str, other: &str| {
            for upload in [&[][..], &["--upload"]] {
                let before = sandbox.log();
                let out = sandbox.scion(&args("3", upload));
                let said = String::from_utf8_lossy(&out.stderr).into_owned();
                let stopped = !out.status.success() && said.contains("pre-flight release gate failed") && said.contains(why);
                // Nothing was signed, sent or delivered.
                let log = sandbox.log();
                let since = log.strip_prefix(&before).unwrap();
                let untouched = !since.contains("codesign --force") && !since.contains("altool") && fs::read(&ipa).unwrap() == delivered;
                if !stopped || !untouched || said.contains(other) {
                    got_through.push(format!("{why} {upload:?}: exit {:?}, {}", out.status.code(), said.lines().last().unwrap_or_default()));
                }
            }
        };
        sandbox.audit_finds(true);
        refused("RUSTSEC-2026-9999 in leaky 1.0.0", "never ran");
        sandbox.audit_finds(false);
        // The audit that found nothing is not the audit that did not happen.
        sandbox.tool("cargo-audit", "echo no database >&2; exit 1");
        refused("the dependency audit did not run", "never ran");
        sandbox.audit_finds(false);

        let sdk = sandbox.0.join("home/Library/Android/sdk");
        fs::remove_dir_all(&sdk).unwrap();
        refused("scion check reported DEGRADED", "never ran");
        sandbox.write("home/Library/Android/sdk/.keep", "");

        // Another framework than the one that the app names, and an app that names none.
        let lock = fs::read_to_string(sandbox.app().join("scion.lock")).unwrap();
        sandbox.write("app/scion.lock", lock.replace("tree_sha256 = \"", "tree_sha256 = \"0"));
        refused("`scion lock` takes this one over", "never ran");
        fs::remove_file(sandbox.app().join("scion.lock")).unwrap();
        refused("does not say which framework", "never ran");
        sandbox.write("app/scion.lock", lock);

        // An app that does not use Scion has nothing to verify, and `--static-only` does not try.
        cargo_builds(&sandbox, "", "sed 's/\"name\":\"scion-ui\"/\"name\":\"other\"/'");
        refused("scion verify never ran for `hello-lippie`", "RUSTSEC");
        cargo_builds(&sandbox, "", "cat");
        assert!(got_through.is_empty(), "{got_through:#?}");
        assert_eq!(sandbox.json(&args("3", &[]))["cache"]["result"], "hit", "and it ships once they pass again");
    }

    /// What signs and packages for Android: the SDK, its NDK and a JDK. Without them this is not executed, and
    /// the gate, which sets `SCION_REQUIRE_JVM`, fails.
    struct Android {
        sandbox: Sandbox,
        sdk: String,
        linker: PathBuf,
    }

    impl Android {
        fn new() -> Option<Self> {
            use scion_cli::android_sdk;
            use scion_cli::paths::{find_android_sdk, find_jdk_tool};
            let found = find_android_sdk().and_then(|sdk| {
                android_sdk::tool(&sdk, "apksigner").ok()?;
                find_jdk_tool("keytool")?;
                Some((sdk.display().to_string(), android_sdk::ndk_linker(&sdk, "arm64-v8a").ok()?))
            });
            let Some((sdk, linker)) = found else {
                assert!(std::env::var_os("SCION_REQUIRE_JVM").is_none(), "SCION_REQUIRE_JVM is set and there is no Android SDK with an NDK and a JDK");
                eprintln!("not executed: no Android SDK with an NDK, or no JDK");
                return None;
            };
            let android = Self { sandbox: Sandbox::new(), sdk, linker };
            android.sandbox.audit_finds(false);
            for (file, name) in [("release", "Example Ltd"), ("debug", "Android Debug")] {
                let made = Command::new(find_jdk_tool("keytool").unwrap())
                    .args(["-genkeypair", "-storepass", "throwaway", "-alias", "key", "-keyalg", "RSA", "-validity", "10000"])
                    .args(["-dname", &format!("CN={name}"), "-keystore"])
                    .arg(android.sandbox.0.join(format!("{file}.jks")))
                    .output()
                    .unwrap();
                assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stdout));
            }
            Some(android)
        }

        /// Has `cargo build` of `package` report a library with everything the runner calls, and `text` in it.
        fn library(&self, package: &str, text: &str) {
            let natives: String = scion_cli::release_audit::runner_natives()
                .iter()
                .map(|native| format!("void Java_dev_scion_runner_ScionHost_{native}(void) {{}}\n"))
                .collect();
            let source = self.sandbox.write("lib.c", format!("__attribute__((used, retain)) const char text[] = \"{text}\";\n{natives}"));
            let name = package.replace('-', "_");
            let library = self.sandbox.write(&format!("built/lib{name}.so"), "");
            let made = Command::new(&self.linker)
                .args(["-shared", "-nostdlib", "-Wl,-z,max-page-size=16384", "-Wl,-z,common-page-size=16384", "-o"])
                .args([&library, &source])
                .output()
                .unwrap();
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
            let message = format!(
                r#"{{"reason":"compiler-artifact","target":{{"name":"{name}"}},"filenames":["{}"],"executable":null}}"#,
                library.display()
            );
            cargo_builds(&self.sandbox, &message, "cat");
        }

        fn ship(&self, package: &str, extra: &[&str]) -> Result<Value, String> {
            let ship = ["ship", "--platform", "android", "--format", "apk", "--static-only", "--out-dir", "../out", "--package", package];
            let env = [("ANDROID_HOME", self.sdk.as_str()), ("SCION_ANDROID_KEYSTORE_PASS", "throwaway"), ("SCION_ANDROID_KEY_ALIAS", "key")];
            let out = self.sandbox.scion_with(&[&ship[..], extra].concat(), &env);
            if out.status.success() {
                Ok(serde_json::from_slice(&out.stdout).unwrap())
            } else {
                Err(String::from_utf8_lossy(&out.stderr).into_owned())
            }
        }

        fn builds(&self) -> usize {
            self.sandbox.log().matches("cargo --locked build").count()
        }
    }

    const RELEASE: [&str; 2] = ["--keystore", "../release.jks"];
    const POST_DEV: [&str; 4] = ["--stage", "post-dev", RELEASE[0], RELEASE[1]];

    #[test]
    fn a_release_key_gets_the_store_checks_without_a_stage() {
        let Some(android) = Android::new() else { return };
        // Nothing can verify this app, so nothing may sign it for release.
        android.library("demo", "");
        let said = android.ship("demo", &RELEASE).unwrap_err();
        assert!(said.contains("pre-flight release gate failed") && said.contains("scion verify never ran for `demo`"), "{said}");
        assert_eq!(android.builds(), 0, "it costs no build");
        // `--ad-hoc` beside the key does not change who signs.
        assert!(android.ship("demo", &[&RELEASE[..], &["--ad-hoc"]].concat()).unwrap_err().contains("never ran"));
        assert!(!android.sandbox.0.join("out/demo.apk").exists());

        // The same app with a debug key, given by name or made by Scion, is for the developer's own phones.
        for key in [&["--keystore", "../debug.jks"][..], &["--ad-hoc"]] {
            let report = android.ship("demo", key).unwrap();
            assert_eq!((&report["ok"], &report["signing"]["state"]), (&Value::from(true), &Value::from("debug-signed")), "{key:?}");
            assert_eq!(report["preflight"]["policy"], "advisory");
            assert!(report["preflight"]["store_blockers"].to_string().contains("never ran"), "and is told: {report:#}");
        }
        // A dry run says what the real one would do.
        let planned = android.ship("demo", &[&RELEASE[..], &["--dry-run"]].concat()).unwrap();
        assert_eq!(planned["preflight"]["policy"], "preview");
        // Whoever makes the bundle, and wherever its shell comes from, another bundletool says nothing of it.
        android.sandbox.write("other.jar", "another");
        let bundle = ["ship", "--platform", "android", "--format", "aab", "--static-only", "--out-dir", "../out", "--package", "demo"];
        let env = [("ANDROID_HOME", android.sdk.as_str()), ("SCION_ANDROID_KEYSTORE_PASS", "throwaway"), ("SCION_ANDROID_KEY_ALIAS", "key"), ("BUNDLETOOL_JAR", "../other.jar")];
        for key in [&RELEASE[..], &POST_DEV] {
            let out = android.sandbox.scion_with(&[&bundle[..], key].concat(), &env);
            let said = String::from_utf8_lossy(&out.stderr);
            assert!(!out.status.success() && said.contains("unset BUNDLETOOL_JAR"), "{key:?}: {said}");
        }
        // A keystore that cannot be read is not taken for a debug one in silence.
        let said = android.ship("demo", &["--keystore", "../absent.jks"]).unwrap_err();
        assert!(said.contains("not known before the build"), "{said}");
    }

    /// It used to be refused after the whole build, every time, because its package is signed for distribution.
    #[test]
    fn post_dev_delivers_a_distribution_signed_package_that_passes_the_store_checks() {
        let Some(android) = Android::new() else { return };
        android.sandbox.make_verifiable();
        android.library("hello-lippie", "");
        let apk = android.sandbox.0.join("out/hello-lippie.apk");
        let report = android.ship("hello-lippie", &POST_DEV).unwrap();
        assert_eq!((&report["ok"], &report["cache"]["result"]), (&Value::from(true), &Value::from("miss")), "{report:#}");
        assert_eq!(report["signing"]["state"], "release-signed", "{report:#}");
        assert_eq!(report["signing"]["certificate"], "Example Ltd");
        assert_eq!((&report["preflight"]["policy"], &report["preflight"]["store_blockers"]), (&Value::from("blocking"), &serde_json::json!([])));
        assert!(apk.is_file());
        // Without a stage it is the same package under the same checks.
        let plain = android.ship("hello-lippie", &RELEASE).unwrap();
        assert_eq!((&plain["signing"]["state"], &plain["preflight"]["policy"]), (&Value::from("release-signed"), &Value::from("blocking")));

        // One check that does not pass, on a hit, on a miss and without a stage.
        let (built, delivered) = (android.builds(), fs::read(&apk).unwrap());
        android.sandbox.audit_finds(true);
        for extra in [&POST_DEV[..], &[&POST_DEV[..], &["--force-rebuild"]].concat(), &RELEASE] {
            let said = android.ship("hello-lippie", extra).unwrap_err();
            assert!(said.contains("pre-flight release gate failed") && said.contains("RUSTSEC-2026-9999"), "{extra:?}: {said}");
        }
        assert_eq!(android.builds(), built, "a failing check costs no build");
        assert_eq!(fs::read(&apk).unwrap(), delivered);
    }

    /// The acceptance probe can inject touches and read views, and works in a release build.
    #[test]
    fn a_release_signed_package_with_the_acceptance_probe_is_refused() {
        let Some(android) = Android::new() else { return };
        android.sandbox.make_verifiable();
        android.library("hello-lippie", "ScionAccept");
        for key in [&RELEASE[..], &POST_DEV] {
            let said = android.ship("hello-lippie", key).unwrap_err();
            assert!(said.contains("SCION016") && said.contains("motion-acceptance") && said.contains("libhello_lippie.so"), "{key:?}: {said}");
            assert!(said.contains("in a temporary directory and is removed"), "{said}");
            assert!(!android.sandbox.0.join("out/hello-lippie.apk").exists());
        }
        // The acceptance app itself is packaged for a phone as before, and says what it is.
        let report = android.ship("hello-lippie", &["--ad-hoc"]).unwrap();
        assert!(report["notes"].to_string().contains("a store build refuses it"), "{report:#}");
        assert!(report["audited_binaries"].to_string().contains("motion-acceptance"));
    }

    /// An iOS build that cannot compile an adapter once left it out and succeeded, and every method of the plugin
    /// was blocked on the phone. Here `xcrun` finds no Xcode.
    #[test]
    #[cfg(target_os = "macos")]
    fn an_ios_adapter_that_cannot_be_compiled_stops_every_ios_build() {
        let sandbox = Sandbox::new();
        sandbox.write("app/src/main.rs", "fn main() {}\n");
        sandbox.write("app/plugins/pay/Cargo.toml", "[package]\nname = \"scion-plugin-pay\"\nversion = \"0.1.0\"\n");
        sandbox.write("app/plugins/pay/scion-plugin.toml", "[plugin]\nname = \"scion-plugin-pay\"\nnative = [\"ios\"]\n");
        sandbox.write("app/plugins/pay/native/ios/PayPlugin.swift", "");
        for tool in ["xcodebuild", "tart", "xcrun", "codesign"] {
            sandbox.tool(tool, "exit 1");
        }
        sandbox.audit_finds(false);
        cargo_builds(&sandbox, "", "cat");
        let before = sandbox.app_files();
        let mut got_through = Vec::new();
        for args in [
            &["ship", "--platform", "ios", "--ad-hoc", "--static-only"][..],
            &["ship", "--platform", "ios", "--ad-hoc", "--static-only", "--stage", "post-dev"],
            &["dev", "--once", "--platform", "ios", "--package", "demo"],
            &["deploy", "--ios", "--package", "demo", "--sign-only", "--p12", "a.p12", "--profile", "a.mobileprovision"],
            &["build", "--release", "--platform", "ios"],
            &["build", "--ios", "--package", "demo", "--p12", "a.p12", "--profile", "a.mobileprovision"],
        ] {
            let out = sandbox.scion(args);
            let said = String::from_utf8_lossy(&out.stderr).into_owned();
            if out.status.success() || !said.contains("the iOS adapter of scion-plugin-pay") {
                got_through.push(format!("{args:?}: exit {:?}, {}", out.status.code(), said.lines().last().unwrap_or_default()));
            }
        }
        assert!(got_through.is_empty(), "{got_through:#?}");
        let log = sandbox.log();
        let built = log.lines().find(|line| ["cargo --locked build", "xcodebuild archive", "tart ", "codesign"].iter().any(|tool| line.starts_with(tool)));
        assert_eq!(built, None, "{log}");
        assert_eq!(sandbox.app_files().difference(&before).filter(|path| !path.ends_with("Cargo.lock")).count(), 0);

        // An Android build of the same app does not care.
        let said = sandbox.scion(&["ship", "--platform", "android", "--ad-hoc", "--static-only", "--dry-run"]);
        assert!(said.status.success(), "{}", String::from_utf8_lossy(&said.stderr));
    }

    #[test]
    fn a_gradle_project_is_generated_in_the_cache() {
        let sandbox = Sandbox::new();
        sandbox.write("app/templates/android-runner/ScionActivity.aar", "no runner, and nobody takes it for one");
        sandbox.write("app/assets/logo.png", "png");
        sandbox.write("app/assets/.DS_Store", "finder");
        // What brings an app to Gradle: an adapter in Kotlin.
        sandbox.write("app/plugins/tip/Cargo.toml", "[package]\nname = \"scion-plugin-tip\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        sandbox.write("app/plugins/tip/scion-plugin.toml", "[plugin]\nname = \"scion-plugin-tip\"\nnative = [\"android\"]\n");
        sandbox.write("app/plugins/tip/native/android/TipPlugin.kt", "package dev.scion.plugin.tip\n");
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
        assert!(fs::metadata(dir.join("build/libs/scion-runner.jar")).unwrap().len() > 10_000);
        assert!(read("gradle/verification-metadata.xml").contains("com.android.tools.build"));
        let assets = dir.join("build/src/main/assets/assets");
        assert_eq!(fs::read_dir(&assets).unwrap().count(), 1);
        assert!(assets.join("logo.png").is_file());
        assert!(dir.join("build/settings.gradle.kts").is_file());
        assert_eq!(sandbox.app_files(), before);
    }

    // scion ota publish

    fn publish(stage: &'static str, version: &'static str) -> Vec<&'static str> {
        vec![
            "ota", "publish", "--stage", stage, "--version", version, "--wasm", "../app.wasm",
        ]
    }

    const SIGNABLE: &str =
        "[app]\nbundle_id = \"com.scion.demo\"\n\n[ota]\nmin_native_version = \"1.0.0-beta\"\n\n";

    fn publishable() -> Sandbox {
        let sandbox = Sandbox::new();
        for tool in ["xcodebuild", "gradle", "gradlew", "codesign", "cargo", "curl"] {
            sandbox.tool(tool, "exit 1");
        }
        sandbox.write("app.wasm", "\0asm-patch");
        sandbox.write("app/scion-abi.lock", native_abi_fingerprint());
        sandbox.write("app/scion.toml", SIGNABLE);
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
            accepts("1.0.0", channel, &manifest, &wasm).unwrap();
            // Signed for that channel only.
            assert!(matches!(
                accepts("1.0.0", "another", &manifest, &wasm),
                Err(OtaError::WrongChannel { .. })
            ));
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
        assert!(sandbox.failure(&publish("production", "1.20.0")).contains("WebAssembly"));
        sandbox.write("app.wasm", "\0asm");
        sandbox.write("app/scion-abi.lock", "another");
        assert!(sandbox.failure(&publish("production", "1.20.0")).contains("ABI changed"));
        fs::remove_file(sandbox.app().join("scion-abi.lock")).unwrap();
        assert!(sandbox.failure(&publish("production", "1.20.0")).contains("ship the app first"));
        assert_eq!(sandbox.log(), "");
    }

    #[test]
    fn publish_signs_only_what_a_device_would_accept() {
        let sandbox = publishable();
        let publish_with = |extra: &[&'static str]| [publish("production", "1.0.0"), extra.to_vec()].concat();
        for (extra, problem) in [
            (["--expires-days", "0"], "no device would accept"),
            (["--expires-days", "367"], "no device would accept"),
            (["--expires-days", "soon"], "not a number"),
            (["--min-native", "newest"], "no device would accept"),
            (["--min-native", "1.0.0"], "not newer than native"),
            (["--min-native", "0.9.0"], "its own major version"),
            (["--app-id", ""], "no device would accept"),
        ] {
            let error = sandbox.failure(&publish_with(&extra));
            assert!(error.contains(problem), "{extra:?}: {error}");
        }
        assert!(sandbox.failure(&publish("production", "latest")).contains("not a version"));
        // Neither the app nor the native version is guessed.
        sandbox.write("app/scion.toml", "[ota]\nmin_native_version = \"1.0.0-beta\"\n");
        assert!(sandbox.failure(&publish_with(&[])).contains("bundle_id"));
        sandbox.write("app/scion.toml", "[app]\nbundle_id = \"com.scion.demo\"\n");
        assert!(sandbox.failure(&publish_with(&[])).contains("min_native_version"));
        assert!(!sandbox.app().join("dist/ota").exists());

        sandbox.json(&publish_with(&["--min-native", "1.0.0-beta", "--expires-days", "7"]));
        let raw = fs::read(sandbox.app().join("dist/ota/production/patch-manifest.json")).unwrap();
        let manifest = PatchManifest::parse(&raw).unwrap();
        assert_eq!(manifest.expires_at - manifest.issued_at, 7 * 24 * 60 * 60);
    }

    #[test]
    fn publish_goes_where_scion_toml_says() {
        let sandbox = publishable();
        sandbox.write(
            "app/scion.toml",
            format!(
                "{SIGNABLE}[ota.channels]\nstaging = \"../cdn/staging\"\n\
                 production = \"https://cdn.example.com/live/\"\n"
            ),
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

        sandbox.write(
            "app/scion.toml",
            format!("{SIGNABLE}[ota.channels]\nproduction = \"http://cdn.example.com\"\n"),
        );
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
        let icon = scion_cli::png::Image::square(1024, |_, _| [20, 90, 200, 255]);
        sandbox.write("app/icon.png", icon.encode().unwrap());
        sandbox.write("app/assets/logo.png", "png");
        sandbox.write("app/assets/.DS_Store", "finder");
        sandbox.write("app/.gitignore", "/target");
        sandbox.write(
            "app/scion-plugin.toml",
            "[plugin]\nname = \"cam\"\n[ios.info_plist]\nNSCameraUsageDescription = \"To scan\"\n\
             [ios.entitlements]\naps-environment = \"production\"\n",
        );
        let scion_toml = |scan: &str, old: &str| {
            let text = "[app]\nbundle_id = \"com.example.demo\"\nicon = \"icon.png\"\n[links]\nscheme = \"demo\"\n\
                        [ios]\nteam_id = \"TEAM123456\"\nframeworks = [\"StoreKit\"]\n";
            sandbox.write("app/scion.toml", format!("{text}xcframeworks = [\"../vendor/Scan.xcframework{scan}\", \"../vendor/Old.xcframework{old}\"]\n"));
        };
        sandbox.write("app.wasm", "\0asm");
        let open = ["open", "ios", "--no-open", "--wasm", "../app.wasm"];
        // Nobody can read what is in a binary, so it is named with its checksum, and the refusal has the one that is there.
        let told = |of: &str| {
            let error = sandbox.failure(&open);
            let found = error.split_once(&format!("write \"../vendor/{of}.xcframework")).and_then(|(_, rest)| rest.get(..65));
            found.unwrap_or_else(|| panic!("{error}")).to_string()
        };
        scion_toml("", "");
        let scan = told("Scan");
        scion_toml(&scan, "");
        let old = told("Old");
        scion_toml(&old, &old);
        assert!(sandbox.failure(&open).contains("names another ../vendor/Scan.xcframework"));
        scion_toml(&scan, &old);
        let out = sandbox.scion(&open);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

        let ios = sandbox.app().join(".scion/ios");
        let read = |file: &str| fs::read_to_string(ios.join(file)).unwrap();
        let project = read("App.xcodeproj/project.pbxproj");
        for expected in [
            "isa = PBXShellScriptBuildPhase",
            "build-native.sh",
            "build/libscion_app.a",
            // What the app's crates link, rustc says in this file. The framework here is the app's own wish.
            "OTHER_LDFLAGS = \"$(inherited) -ObjC @$(SRCROOT)/build/native-libs.resp\"",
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
        assert_eq!(project.matches("System/Library/Frameworks/").count(), 1, "a list that somebody has to keep: {project}");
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
        let assets: Vec<_> = fs::read_dir(ios.join("assets")).unwrap().flatten().collect();
        assert_eq!(assets.len(), 1, "{assets:?}");
        // Frameworks are embedded, static libraries are not.
        assert_eq!(project.matches("CodeSignOnCopy").count(), 1);

        let script = read("build-native.sh");
        for expected in [
            "target=aarch64-apple-ios ",
            "cargo rustc --locked --target \"$target\" --release",
            "--crate-type staticlib",
            "--print native-static-libs",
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
        // Xcode writes the platform itself, and refuses the extensions of an app that names another.
        assert!(!info.contains("CFBundleSupportedPlatforms") && !info.contains("DTPlatformName") && info.contains("MinimumOSVersion"));
        // Xcode writes it from TARGETED_DEVICE_FAMILY, and warns about another.
        assert!(!info.contains("UIDeviceFamily") && project.contains("TARGETED_DEVICE_FAMILY = \"1,2\""));
        plist::Value::from_file(ios.join("Info.plist")).unwrap();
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

    /// The project is read here, not built: whether Xcode builds, signs and embeds it takes an account.
    #[test]
    fn an_app_extension_is_a_target_of_its_own_inside_the_app() {
        let sandbox = Sandbox::new();
        sandbox.write(
            "app/scion.toml",
            "[app]\nname = \"Demo\"\nbundle_id = \"com.example.demo\"\n[ios]\nteam_id = \"TEAM123456\"\n",
        );
        let out = sandbox.scion(&["open", "ios", "--no-open", "--new-extension", "notify"]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let stub = sandbox.app().join("native/ios/extensions/notify/NotificationService.swift");
        assert!(fs::read_to_string(&stub).unwrap().contains("class NotificationService: UNNotificationServiceExtension"));
        let config = fs::read_to_string(sandbox.app().join("scion.toml")).unwrap();
        assert!(config.starts_with("[app]") && config.ends_with("[ios.extensions.notify]\nkind = \"notification-service\"\n"), "{config}");
        assert!(run_check(&sandbox.app(), false).passed, "Swift is allowed there");
        assert!(sandbox.failure(&["open", "ios", "--no-open", "--new-extension", "notify"]).contains("already"));

        sandbox.write("app/scion.toml", format!("{config}app_groups = [\"group.com.example.demo\"]\n"));
        assert!(sandbox.scion(&["open", "ios", "--no-open"]).status.success());
        let ios = sandbox.app().join(".scion/ios");
        let read = |file: &str| fs::read_to_string(ios.join(file)).unwrap();
        let project = read("App.xcodeproj/project.pbxproj");

        // An object is `ID = { .. };` on a line of its own, and one refers to another by its ID.
        let id = |of: &dyn Fn(&str) -> bool| {
            let line = project.lines().find(|line| line.contains(" = { isa = ") && of(line));
            line.unwrap_or_else(|| panic!("not in {project}")).split_whitespace().next().unwrap().to_string()
        };
        let find = |isa: &str, with: &str| id(&|line| line.contains(&format!("isa = {isa};")) && line.contains(with));
        let extension = find("PBXNativeTarget", "com.apple.product-type.app-extension");
        let dependency = find("PBXTargetDependency", &format!("target = {extension};"));
        let app = find("PBXNativeTarget", "com.apple.product-type.application\"");
        let line = |id: &str| project.lines().find(|line| line.trim_start().starts_with(&format!("{id} = "))).unwrap();
        assert!(line(&app).contains(&format!("dependencies = ({dependency},)")), "the app is built after it");
        assert!(line(&find("PBXProject", "")).contains(&format!("targets = ({app},{extension},)")));
        let product = find("PBXFileReference", "notify.appex");
        let embed = find("PBXCopyFilesBuildPhase", "dstSubfolderSpec = 13");
        assert!(line(&embed).contains(&find("PBXBuildFile", &format!("fileRef = {product};"))) && line(&app).contains(&embed));
        // The CLI is told where it runs with the links resolved, and `/var` is one on a Mac.
        let source = format!("path = \"{}\"", stub.canonicalize().unwrap().display());
        assert!(project.contains(&source), "the source stays where it is: {source}");
        for setting in [
            "PRODUCT_BUNDLE_IDENTIFIER = \"com.example.demo.notify\"",
            "PRODUCT_BUNDLE_IDENTIFIER = \"com.example.demo\"",
            "APPLICATION_EXTENSION_API_ONLY = \"YES\"",
            "SKIP_INSTALL = \"YES\"",
            "INFOPLIST_FILE = \"Extensions/notify/Info.plist\"",
        ] {
            // Debug and Release.
            assert_eq!(project.matches(setting).count(), 2, "{setting}");
        }
        assert_eq!(project.matches("DEVELOPMENT_TEAM = \"TEAM123456\"").count(), 4, "one team signs both");
        if cfg!(target_os = "macos") {
            let lint = Command::new("/usr/bin/plutil").arg("-lint").arg(ios.join("App.xcodeproj/project.pbxproj")).output().unwrap();
            assert!(lint.status.success(), "{}", String::from_utf8_lossy(&lint.stdout));
        }

        let plist = |file: &str| plist::Value::from_file(ios.join(file)).unwrap().into_dictionary().unwrap();
        let (own, apps) = (plist("Extensions/notify/Info.plist"), plist("Info.plist"));
        for key in ["CFBundleShortVersionString", "CFBundleVersion"] {
            assert_eq!(own[key], apps[key], "{key}");
        }
        let point = own["NSExtension"].as_dictionary().unwrap();
        assert_eq!(point["NSExtensionPointIdentifier"].as_string(), Some("com.apple.usernotifications.service"));
        assert_eq!(point["NSExtensionPrincipalClass"].as_string(), Some("$(PRODUCT_MODULE_NAME).NotificationService"));
        for signed in ["Extensions/notify/Entitlements.plist", "Entitlements.plist"] {
            let groups = &plist(signed)["com.apple.security.application-groups"];
            assert_eq!(groups.as_array().unwrap()[0].as_string(), Some("group.com.example.demo"), "{signed}");
        }
        assert_eq!(plist("Extensions/notify/PrivacyInfo.xcprivacy")["NSPrivacyTracking"].as_boolean(), Some(false));
    }

    const PAY_SWIFT: &str = "import UIKit\n\n@objc(ScionPluginPay)\npublic final class ScionPluginPay: NSObject {\n    \
                             @objc public static func total() -> Int { PayMath.twice(21) }\n}\n";

    /// Adds the plugin `pay` to the app of `sandbox`, in Swift and Objective-C, with `ios` in its manifest.
    fn add_pay(sandbox: &Sandbox, ios: &str) {
        let pay = "app/plugins/pay";
        sandbox.write(&format!("{pay}/Cargo.toml"), "[package]\nname = \"scion-plugin-pay\"\nversion = \"0.1.0\"\n");
        sandbox.write(&format!("{pay}/scion-plugin.toml"), format!("[plugin]\nname = \"scion-plugin-pay\"\nnative = [\"ios\"]\n[ios]\n{ios}\n"));
        sandbox.write(&format!("{pay}/native/ios/PayPlugin.swift"), PAY_SWIFT);
        sandbox.write(&format!("{pay}/native/ios/Pay-Bridging-Header.h"), "#import \"math/PayMath.h\"\n");
        sandbox.write(
            &format!("{pay}/native/ios/math/PayMath.h"),
            "#import <Foundation/Foundation.h>\n@interface PayMath : NSObject\n+ (NSInteger)twice:(NSInteger)n;\n@end\n",
        );
        sandbox.write(
            &format!("{pay}/native/ios/math/PayMath.m"),
            "#import \"math/PayMath.h\"\n#import \"PayAdapter-Swift.h\"\n@implementation PayMath\n\
             + (NSInteger)twice:(NSInteger)n { return ScionPluginPay.class ? 2 * n : 0; }\n@end\n",
        );
    }

    #[test]
    fn an_adapter_is_a_library_of_its_own_in_the_project() {
        let sandbox = Sandbox::new();
        add_pay(&sandbox, "frameworks = [\"StoreKit\"]\nswift_packages = [\"https://github.com/pay/pay-ios 24.1.2 PaySheet\"]");
        let said = sandbox.failure(&["open", "ios", "--no-open"]);
        assert!(said.contains("no Package.resolved") && said.contains("scion plugin lock"), "{said}");
        let lock = format!(
            "{{\"pins\":[{{\"identity\":\"pay-ios\",\"location\":\"https://github.com/pay/pay-ios\",\"state\":{{\"revision\":\"{}\",\"version\":\"24.1.2\"}}}}],\"version\":3}}",
            "a".repeat(40)
        );
        sandbox.write("app/Package.resolved", &lock);
        // Xcode is asked whether that is all of them, also when its window is opened later and by somebody else.
        sandbox.tool("xcodebuild", "case $1 in -resolve*) exit 1 ;; esac");
        assert!(sandbox.failure(&["open", "ios", "--no-open"]).contains("Package.resolved does not have every package"));
        sandbox.tool("xcodebuild", "");
        let out = sandbox.scion(&["open", "ios", "--no-open"]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(sandbox.log().contains("-onlyUsePackageVersionsFromResolvedFile"), "{}", sandbox.log());
        let xcodeproj = sandbox.app().join(".scion/ios/App.xcodeproj");
        let project = fs::read_to_string(xcodeproj.join("project.pbxproj")).unwrap();
        for expected in [
            "com.apple.product-type.library.static",
            "lastKnownFileType = \"sourcecode.swift\"; name = \"PayPlugin.swift\"",
            "lastKnownFileType = \"sourcecode.c.objc\"; name = \"PayMath.m\"",
            "PRODUCT_MODULE_NAME = \"PayAdapter\"",
            "math/PayMath.h",
            "Pay-Bridging-Header.h",
            "$(TOOLCHAIN_DIR)/usr/lib/swift/$(PLATFORM_NAME)",
            "native-libs.resp -weak_framework StoreKit",
            "repositoryURL = \"https://github.com/pay/pay-ios\"; requirement = { kind = exactVersion; version = \"24.1.2\"; };",
            "productName = \"PaySheet\"",
        ] {
            assert!(project.contains(expected), "{expected} not in {project}");
        }
        // The library and the app both use the package, and the project names it.
        assert_eq!(project.matches("packageProductDependencies = (").count(), 2);
        assert_eq!(project.matches("packageReferences = (").count(), 1);
        let kept = xcodeproj.join("project.xcworkspace/xcshareddata/swiftpm/Package.resolved");
        assert_eq!(fs::read_to_string(&kept).unwrap(), lock);
        if cfg!(target_os = "macos") {
            let lint = Command::new("/usr/bin/plutil").arg("-lint").arg(xcodeproj.join("project.pbxproj")).output().unwrap();
            assert!(lint.status.success(), "{}", String::from_utf8_lossy(&lint.stdout));
        }

        // Without Xcode there is nobody to resolve it, and the pin of a package that is gone goes too.
        let said = sandbox.failure(&["ship", "--platform", "ios", "--ad-hoc", "--static-only"]);
        assert!(said.contains("unsupported: the iOS adapter of scion-plugin-pay uses the Swift package https://github.com/pay/pay-ios"), "{said}");
        add_pay(&sandbox, "");
        assert!(sandbox.scion(&["open", "ios", "--no-open"]).status.success());
        assert!(!kept.exists());
        let project = fs::read_to_string(xcodeproj.join("project.pbxproj")).unwrap();
        assert!(!project.contains("package") && project.contains("PayAdapter"));
    }

    #[cfg(target_os = "macos")]
    fn xcodebuild(project: &Path, made: &Path, args: &[&str]) -> std::process::Output {
        Command::new("xcodebuild")
            .arg("-project")
            .arg(project)
            .args(["-scheme", "App", "-configuration", "Release", "-destination", "generic/platform=iOS", "-derivedDataPath"])
            .arg(made.join("derived"))
            .args(["CODE_SIGNING_ALLOWED=NO", "CODE_SIGN_IDENTITY="])
            .args(args)
            .output()
            .unwrap()
    }

    /// Xcode links what the app's crates name, though nobody listed it, and the adapter of a plugin.
    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "needs Xcode with the iOS platform"]
    fn xcode_links_what_a_crate_needs_and_an_adapter() {
        let sandbox = Sandbox::new();
        add_pay(&sandbox, "");
        sandbox.write(
            "app/src/lib.rs",
            "//! Demo.\n#[link(name = \"GameKit\", kind = \"framework\")]\nunsafe extern \"C\" {\n    static GKErrorDomain: *const u8;\n}\n\
             /// The app.\n#[unsafe(no_mangle)]\npub extern \"C\" fn scion_app_main() {\n    assert!(!unsafe { GKErrorDomain }.is_null());\n}\n",
        );
        sandbox.write("app/Cargo.toml", fs::read_to_string(sandbox.app().join("Cargo.toml")).unwrap().replacen("version", "edition = \"2024\"\nversion", 1) + "\n[workspace]\n");
        assert!(sandbox.scion(&["open", "ios", "--no-open"]).status.success());
        let made = sandbox.0.join("made");
        let project = sandbox.app().join(".scion/ios/App.xcodeproj");
        let out = xcodebuild(&project, &made, &["build"]);
        let said = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{said}");
        assert!(!said.contains("UIDeviceFamily"), "{said}");
        let app = made.join("derived/Build/Products/Release-iphoneos/demo.app/demo");
        let linked = Command::new("otool").arg("-L").arg(&app).output().unwrap();
        assert!(String::from_utf8_lossy(&linked.stdout).contains("GameKit.framework"), "{said}");
        let classes = Command::new("otool").arg("-ov").arg(&app).output().unwrap();
        let classes = String::from_utf8_lossy(&classes.stdout);
        for class in ["ScionPluginPay", "PayMath"] {
            assert!(classes.contains(class), "{class} is not in the app");
        }

        // Each compiler wrote down what it read, and a file from outside the plugin is found in it, whatever stood around it.
        let refuse_outside = |derived: PathBuf| scion_cli::xcode::refuse_outside(&sandbox.app(), "demo", &derived);
        assert_eq!(refuse_outside(made.join("derived")), Ok(()));
        assert!(refuse_outside(sandbox.0.join("vendor-none")).is_err());
        sandbox.write("app/shared/rate.h", "");
        let math = sandbox.app().join("plugins/pay/native/ios/math/PayMath.m");
        let inside = fs::read_to_string(&math).unwrap();
        fs::write(&math, format!("#ifdef __OPTIMIZE__\n#include \"../../../../../shared/rate.h\"\n#endif\n{inside}")).unwrap();
        let archive = ["archive", "-archivePath", &made.join("App.xcarchive").display().to_string()].map(str::to_string);
        let out = xcodebuild(&project, &made.join("archived"), &archive.each_ref().map(String::as_str));
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let error = refuse_outside(made.join("archived/derived")).unwrap_err();
        assert!(error.contains("shared/rate.h, which is outside"), "{error}");
        fs::write(&math, inside).unwrap();

        // A mistake in the adapter stops this build too.
        sandbox.write("app/plugins/pay/native/ios/PayPlugin.swift", PAY_SWIFT.replace("PayMath.twice(21)", "\"no number\""));
        let out = xcodebuild(&project, &made, &["build"]);
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(!out.status.success() && said.contains("PayPlugin.swift:5:"), "{said}");
    }

    /// The archive that a store upload begins with, of an app that draws with Metal. It takes neither an account nor
    /// a simulator, and it is not signed.
    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "archives the gallery with Xcode, about a minute"]
    fn xcode_archives_the_gallery() {
        let sandbox = Sandbox::new();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
        let mut opts = ShipOptions::new(ShipPlatform::Ios, "scion-gallery", root);
        let settings = ReleaseSettings::resolve(&mut opts).unwrap();
        let project = scion_cli::xcode::write_project(&sandbox.0.join("host"), &opts, &settings).unwrap();
        let archive = sandbox.0.join("Gallery.xcarchive");
        let out = xcodebuild(&project, &sandbox.0.join("made"), &["archive", "-archivePath", archive.to_str().unwrap()]);
        let said = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{said}");
        let app = archive.join("Products/Applications/scion-gallery.app");
        for file in ["scion-gallery", "PrivacyInfo.xcprivacy", "Assets.car"] {
            assert!(app.join(file).is_file(), "{file} is not in the archive: {said}");
        }
        assert!(archive.join("dSYMs/scion-gallery.app.dSYM").is_dir(), "{said}");
        let linked = Command::new("otool").arg("-L").arg(app.join("scion-gallery")).output().unwrap();
        assert!(String::from_utf8_lossy(&linked.stdout).contains("Metal.framework"));
    }

    /// The one thing here that Xcode itself has to say: that it reads the project, and makes the extension
    /// out of it. Unsigned, for a device, so it takes neither an account nor a simulator. The app around it
    /// is not built, because that compiles Rust for minutes.
    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "needs Xcode with the iOS platform"]
    fn xcode_builds_the_app_extension() {
        let sandbox = Sandbox::new();
        sandbox.write("app/scion.toml", "[app]\nname = \"Demo\"\nbundle_id = \"com.example.demo\"\nversion = \"1.4.0\"\n");
        assert!(sandbox.scion(&["open", "ios", "--no-open", "--new-extension", "notify"]).status.success());
        let made = sandbox.0.join("made");
        let setting = |name: &str, dir: &str| format!("{name}={}", made.join(dir).display());
        let out = Command::new("xcodebuild")
            .arg("-project")
            .arg(sandbox.app().join(".scion/ios/App.xcodeproj"))
            .args(["-target", "notify", "-configuration", "Release", "-sdk", "iphoneos", "CODE_SIGNING_ALLOWED=NO"])
            .args([setting("SYMROOT", "products"), setting("OBJROOT", "objects"), setting("MODULE_CACHE_DIR", "modules")])
            .arg("build")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{said}\n{}", String::from_utf8_lossy(&out.stderr));
        let extension = made.join("products/Release-iphoneos/notify.appex");
        assert!(extension.join("notify").is_file() && extension.join("PrivacyInfo.xcprivacy").is_file(), "{said}");
        let info = plist::Value::from_file(extension.join("Info.plist")).unwrap().into_dictionary().unwrap();
        for (key, value) in [("CFBundleIdentifier", "com.example.demo.notify"), ("CFBundleExecutable", "notify"), ("CFBundlePackageType", "XPC!")] {
            assert_eq!(info[key].as_string(), Some(value), "{key}");
        }
        let point = info["NSExtension"].as_dictionary().unwrap();
        assert_eq!(point["NSExtensionPrincipalClass"].as_string(), Some("notify.NotificationService"));
    }

    /// Scion's own packager makes one bundle. It used to have nothing to leave out.
    #[test]
    fn a_build_without_xcode_refuses_an_app_extension() {
        let sandbox = Sandbox::new();
        assert!(matches!(sandbox.decide(|_| {}).1, CacheDecision::Miss { reason } if !reason.contains("extension")));
        assert!(sandbox.scion(&["open", "ios", "--no-open", "--new-extension", "notify"]).status.success());
        let direct = ShipOptions { stage: None, ..sandbox.options(ShipPlatform::Ios) };
        let said = scion_cli::ship::run_ship(&direct).unwrap_err();
        assert!(said.contains("unsupported") && said.contains("notify") && said.contains("--stage"), "{said}");
        // A development build goes on without it, and says so.
        let note = scion_cli::xcode::extension::left_out(&sandbox.app(), "demo").unwrap();
        assert!(note.is_some_and(|note| note.contains("notify") && note.contains("scion open ios")));
        // Nor is a shell signed again: only its main bundle would get the new version.
        let (_, decision) = sandbox.decide(|_| {});
        assert!(matches!(decision, CacheDecision::Miss { reason } if reason.contains("extension")));
    }

    #[test]
    fn an_extension_that_cannot_be_built_is_an_error() {
        let table = "[ios.extensions.notify]\nkind = \"notification-service\"\n";
        let source = "app/native/ios/extensions/notify/NotificationService.swift";
        for (config, marker, why) in [
            (table.to_string(), true, "no sources in"),
            (table.replace("notification-service", "watch-face"), true, "'watch-face' is unsupported"),
            (table.replace("notification-service", "widget"), true, "app_groups = [\"group.<bundle id>\"]"),
            (format!("{}app_groups = [\"group.x\"]\n", table.replace("notification-service", "widget")), true, "state = \"src/notify.rs::Notify\""),
            (format!("{}state = \"src/none.rs::Ride\"\n", table.replace("notification-service", "live-activity")), true, "src/none.rs"),
            (format!("{table}state = \"src/lib.rs::Demo\"\n"), true, "shows no state"),
            (format!("{}app_groups = [\"group.x\"]\naccepts = [\"video\"]\n", table.replace("notification-service", "share")), true, "accepts 'video'"),
            (format!("{table}app_group = \"x\"\n"), true, "unknown setting 'app_group'"),
            (format!("{table}app_groups = [\"com.example\"]\n"), true, "has to start with 'group.'"),
            (format!("{table}sources = \"ios/notify\"\n"), true, "native/ios/extensions"),
            (table.replace("notify", "demo"), true, "is the app itself"),
            (table.to_string(), false, "native = [\"ios\"]"),
        ] {
            let sandbox = Sandbox::new();
            sandbox.write("app/scion.toml", &config);
            if marker {
                sandbox.write("app/scion-plugin.toml", "[plugin]\nname = \"demo-native\"\nnative = [\"ios\"]\n");
            }
            if why != "no sources in" {
                sandbox.write(source, "import UserNotifications\n");
            }
            let said = sandbox.failure(&["open", "ios", "--no-open"]);
            assert!(said.contains(why), "{why}: {said}");
        }
    }

    /// `scion ai init` writes a `scion-plugin.toml` too, and it opens nothing. Swift written beside it would
    /// fail `scion check`, so it is not written.
    #[test]
    fn a_new_extension_is_not_put_where_the_check_would_refuse_it() {
        let sandbox = Sandbox::new();
        let marker = "[ai]\nbackend = \"hybrid\"\n";
        sandbox.write("app/scion-plugin.toml", marker);
        let said = sandbox.failure(&["open", "ios", "--no-open", "--new-extension", "notify"]);
        assert!(said.contains("native = [\"ios\"]"), "{said}");
        assert!(!sandbox.app().join("native").exists());
        assert_eq!(fs::read_to_string(sandbox.app().join("scion-plugin.toml")).unwrap(), marker);
    }

    /// Two plugins of the catalogue do nothing without an extension, and say how it is made.
    #[test]
    fn the_catalogue_names_the_extensions_that_can_be_made() {
        use scion_cli::xcode::extension::ExtensionKind;
        let catalog = scion_plugin::PluginCatalog::builtin().unwrap();
        for (slug, kind) in [("home-widgets", ExtensionKind::Widget), ("live-activities", ExtensionKind::LiveActivity)] {
            let note = catalog.get(slug).unwrap().caveats.note.clone().unwrap();
            assert!(note.contains(&format!("--kind {}`", kind.name())), "{slug}: {note}");
        }
    }

    /// Both halves of a Live Activity have the one type that iOS finds the drawing by.
    #[test]
    fn the_adapter_and_the_extension_agree_on_the_activity() {
        let catalog = scion_plugin::PluginCatalog::builtin().unwrap();
        let adapter = scion_plugin::generator::written_ios(catalog.get("live-activities").unwrap()).unwrap();
        let agreed = scion_cli::xcode::extension::ACTIVITY.split_once("import Foundation\n").unwrap().1;
        assert!(adapter.contains(agreed.trim()), "copy templates/extensions/ScionActivity.swift into the adapter");
    }

    /// The project is read here. `xcode_builds_every_kind_of_extension` has Xcode build it.
    #[test]
    fn every_kind_of_extension_comes_with_what_it_needs() {
        let sandbox = Sandbox::new();
        sandbox.write("app/scion.toml", "[app]\nname = \"Demo\"\nbundle_id = \"com.example.demo\"\n");
        for (name, kind) in [("glance", "widget"), ("ride", "live-activity"), ("save-it", "share")] {
            let out = sandbox.scion(&["open", "ios", "--no-open", "--new-extension", name, "--kind", kind]);
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        }
        assert!(run_check(&sandbox.app(), false).passed);
        let ios = sandbox.app().join(".scion/ios");
        let read = |file: &str| fs::read_to_string(ios.join(file)).unwrap();
        let state = read("Extensions/glance/ScionState.swift");
        assert!(state.contains("struct Glance: Codable, Hashable {") && state.contains("var link: String?"), "{state}");
        let project = read("App.xcodeproj/project.pbxproj");
        for expected in ["Extensions/glance/ScionWidget.swift", "Extensions/ride/ScionActivity.swift", "Extensions/save-it/ScionShared.swift", "GlanceWidget.swift", "ShareViewController.swift"] {
            assert!(project.contains(expected), "{expected}");
        }
        assert_eq!(project.matches("IPHONEOS_DEPLOYMENT_TARGET = \"16.1\"").count(), 2, "the activity alone, twice");
        let plist = |file: &str| plist::Value::from_file(ios.join(file)).unwrap().into_dictionary().unwrap();
        let app = plist("Info.plist");
        assert_eq!(app["ScionAppGroup"].as_string(), Some("group.com.example.demo"));
        assert_eq!(app["NSSupportsLiveActivities"].as_boolean(), Some(true));
        let point = |name: &str| plist(&format!("Extensions/{name}/Info.plist"))["NSExtension"].as_dictionary().unwrap().clone();
        assert!(!point("glance").contains_key("NSExtensionPrincipalClass"));
        let share = point("save-it");
        assert_eq!(share["NSExtensionPrincipalClass"].as_string(), Some("ShareViewController"));
        let rules = share["NSExtensionAttributes"].as_dictionary().unwrap()["NSExtensionActivationRule"].as_dictionary().unwrap().clone();
        assert_eq!(rules.len(), 3, "{rules:?}");

        // The Rust struct is the one place the state is written down.
        let rust = sandbox.app().join("src/glance.rs");
        let changed = fs::read_to_string(&rust).unwrap().replace("    pub detail: String,", "    pub detail: String,\n    /// How many.\n    pub stops_left: u32,");
        fs::write(&rust, changed).unwrap();
        assert!(sandbox.scion(&["open", "ios", "--no-open"]).status.success());
        assert!(read("Extensions/glance/ScionState.swift").contains("case stopsLeft = \"stops_left\""));
        let second = sandbox.failure(&["open", "ios", "--no-open", "--new-extension", "race", "--kind", "live-activity"]);
        assert!(second.contains("one extension draws all of them"), "{second}");
    }

    /// Unsigned, for a device, with the Swift that Scion writes and the first of each that it gives an app.
    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "needs Xcode with the iOS platform"]
    fn xcode_builds_every_kind_of_extension() {
        let sandbox = Sandbox::new();
        sandbox.write("app/scion.toml", "[app]\nname = \"Demo\"\nbundle_id = \"com.example.demo\"\n");
        let kinds = [("glance", "widget"), ("ride", "live-activity"), ("save-it", "share")];
        for (name, kind) in kinds {
            assert!(sandbox.scion(&["open", "ios", "--no-open", "--new-extension", name, "--kind", kind]).status.success());
        }
        let made = sandbox.0.join("made");
        for (name, _) in kinds {
            let setting = |name: &str, dir: &str| format!("{name}={}", made.join(dir).display());
            let out = Command::new("xcodebuild")
                .arg("-project")
                .arg(sandbox.app().join(".scion/ios/App.xcodeproj"))
                .args(["-target", name, "-configuration", "Release", "-sdk", "iphoneos", "CODE_SIGNING_ALLOWED=NO"])
                .args([setting("SYMROOT", "products"), setting("OBJROOT", "objects"), setting("MODULE_CACHE_DIR", "modules")])
                .arg("build")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success(), "{name}: {said}\n{}", String::from_utf8_lossy(&out.stderr));
            // Apple's tool for App Intents looks at every target, and says that this one has none.
            let warned: Vec<&str> = said.lines().filter(|line| line.contains("warning: ") && !line.contains("appintentsmetadataprocessor")).collect();
            assert!(warned.is_empty(), "{name}: {warned:?}");
            assert!(made.join(format!("products/Release-iphoneos/{name}.appex")).join(name).is_file(), "{said}");
        }
    }

    /// Siri knows an intent only from what Apple's compiler wrote into the app.
    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "needs Xcode with the iOS platform"]
    fn xcode_reads_the_app_intents_out_of_the_app() {
        let sandbox = Sandbox::new();
        sandbox.write(
            "app/scion.toml",
            "[app]\nname = \"Demo\"\nbundle_id = \"com.example.demo\"\n[ios.intents.track]\ntitle = \"Track an order\"\n\
             link = \"demo://orders/{number:int}/{note}\"\nphrases = [\"Track an order in {app}\"]\n",
        );
        sandbox.write(
            "app/src/lib.rs",
            "//! Demo.\n/// The app.\n#[unsafe(no_mangle)]\npub extern \"C\" fn scion_app_main() {}\n\
             /// A link.\n#[unsafe(no_mangle)]\npub extern \"C\" fn scion_embed_open_url(_: *const core::ffi::c_char) {}\n",
        );
        sandbox.write("app/Cargo.toml", fs::read_to_string(sandbox.app().join("Cargo.toml")).unwrap().replacen("version", "edition = \"2024\"\nversion", 1) + "\n[workspace]\n");
        assert!(sandbox.scion(&["open", "ios", "--no-open"]).status.success());
        let made = sandbox.0.join("made");
        let out = xcodebuild(&sandbox.app().join(".scion/ios/App.xcodeproj"), &made, &["build"]);
        let said = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{said}");
        let app = made.join("derived/Build/Products/Release-iphoneos/demo.app");
        let known = fs::read_to_string(app.join("Metadata.appintents/extract.actionsdata")).unwrap_or_else(|e| panic!("{e}: {said}"));
        assert!(known.contains("TrackIntent") && known.contains("Track an order"), "{known}");
        // A direct build has no such compiler, and says so instead of leaving it out.
        let refused = scion_cli::ship::run_ship(&ShipOptions { stage: None, ..sandbox.options(ShipPlatform::Ios) }).unwrap_err();
        assert!(refused.contains("App Intent 'track'"), "{refused}");
    }

    /// The door is as wide as the directory: a plugin's `native/`, and only its own languages.
    #[test]
    fn native_sources_are_allowed_in_a_plugin_and_nowhere_else() {
        let sandbox = Sandbox::new();
        let plugin = "app/plugins/scion-plugin-pay";
        sandbox.write(&format!("{plugin}/Cargo.toml"), "[package]\nname = \"scion-plugin-pay\"\nversion = \"0.1.0\"\n");
        sandbox.write(&format!("{plugin}/native/ios/Pay.swift"), "");
        sandbox.write(&format!("{plugin}/native/android/Pay.kt"), "");
        let refused = || -> Vec<String> {
            let found = run_check(&sandbox.app(), false).diagnostics;
            let mut files: Vec<_> = found.into_iter().filter(|d| ["SCION004", "SCION005"].contains(&&*d.code)).map(|d| d.file).collect();
            files.sort();
            files
        };
        assert_eq!(refused().len(), 2, "a directory called `native` is not enough");
        sandbox.write(&format!("{plugin}/scion-plugin.toml"), "[plugin]\nname = \"pay\"\nnative = [\"ios\", \"android\"]\n");
        assert_eq!(refused(), Vec::<String>::new());
        for wrong in ["native/ios/Pay.kt", "native/ios/Package.swift", "native/android/build.gradle.kts", "native/Pay.swift", "src/Pay.swift"] {
            sandbox.write(&format!("{plugin}/{wrong}"), "");
        }
        assert_eq!(refused().len(), 5, "{:?}", refused());
    }

    #[test]
    fn the_xcode_build_script_compiles_under_the_build_lock() {
        let sandbox = Sandbox::new();
        assert!(sandbox.scion(&["open", "ios", "--no-open"]).status.success());
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_scion"), sandbox.write("bin/.keep", "").with_file_name("scion")).unwrap();
        let held = sandbox.0.join("held.json");
        // The lock and the script both ask Cargo where the build writes.
        let app = sandbox.app().display().to_string();
        let metadata = format!(
            r#"{{\"workspace_root\":\"{app}\",\"target_directory\":\"${{CARGO_TARGET_DIR:-{app}/target}}\"}}"#
        );
        sandbox.tool(
            "cargo",
            &format!(
                "if [ \"$1\" = metadata ]; then echo \"{metadata}\"; exit; fi\n[ \"$1 $2\" = \"rustc --locked\" ] || exit 1\nscion build-lock status --json > '{}'\n\
                 mkdir -p \"$CARGO_TARGET_DIR/$4/release\"\necho lib > \"$CARGO_TARGET_DIR/$4/release/libdemo.a\"\n\
                 echo 'note: native-static-libs: -framework \"Metal\"' >&2",
                held.display()
            ),
        );
        let ios = sandbox.app().join(".scion/ios");
        let path = std::env::var("PATH").unwrap_or_default();
        let out = Command::new("/bin/sh")
            .arg(ios.join("build-native.sh"))
            .env("PATH", format!("{}:{path}", sandbox.0.join("bin").display()))
            .env("HOME", sandbox.0.join("home"))
            .env("SRCROOT", &ios)
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("SCION_BUILD_LOCK_TOKEN")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(ios.join("build/libscion_app.a").is_file());
        let held = fs::read_to_string(held).unwrap();
        assert!(held.contains("\"held\"") && held.contains("build-native.sh"), "{held}");

        // What Scion refuses stops this build too, and an archive takes no framework that nobody named.
        let builds = |configuration: &str| {
            let out = Command::new("/bin/sh")
                .arg(ios.join("build-native.sh"))
                .env("PATH", format!("{}:{path}", sandbox.0.join("bin").display()))
                .env("HOME", sandbox.0.join("home"))
                .env("SRCROOT", &ios)
                .env("CONFIGURATION", configuration)
                .env_remove("CARGO_TARGET_DIR")
                .env_remove("SCION_BUILD_LOCK_TOKEN")
                .output()
                .unwrap();
            (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
        };
        let manifest = fs::read_to_string(sandbox.app().join("Cargo.toml")).unwrap();
        let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scion-core").canonicalize().unwrap();
        sandbox.write("app/Cargo.toml", format!("{manifest}\n[patch.crates-io]\nscion-core = {{ path = {:?} }}\n", core.display().to_string()));
        let (archived, said) = builds("Release");
        assert!(!archived && said.contains("error: scion.lock does not say which framework"), "{said}");
        let (built, said) = builds("Debug");
        assert!(built && said.contains("warning: scion.lock does not say which framework"), "{said}");
        sandbox.write("app/rust-toolchain.toml", "[toolchain]\npath = \"tc\"\n");
        let before = sandbox.log().matches("cargo rustc").count();
        let (built, said) = builds("Debug");
        assert!(!built && said.contains("error: ") && said.contains("names a toolchain by its path"), "{said}");
        assert_eq!(sandbox.log().matches("cargo rustc").count(), before, "no Cargo compiled");
    }

    /// The planted Cargo of such a file ran for a command that was not on a list, and for a path behind an option.
    #[test]
    fn every_command_looks_at_the_repository_first() {
        let sandbox = Sandbox::new();
        sandbox.write("app/rust-toolchain.toml", "[toolchain]\npath = \"tc\"\n");
        sandbox.tool("cargo", "exit 1");
        for args in [&["doctor"][..], &["storage", "status"], &["phonycode", "build"], &["check", "--static-only"], &["lock"], &["gc"]] {
            assert!(sandbox.failure(args).contains("names a toolchain by its path"), "{args:?}");
        }
        let app = sandbox.app().display().to_string();
        for args in [&["check", "--strict", &app][..], &["check", &app, "--static-only"], &["doctor", "--dir", &app]] {
            let out = Command::new(env!("CARGO_BIN_EXE_scion")).args(args).current_dir(&sandbox.0).output().unwrap();
            assert!(String::from_utf8_lossy(&out.stderr).contains("names a toolchain by its path"), "{args:?}");
        }
        assert_eq!(sandbox.log(), "", "no Cargo was started");

        // On another computer the path to the framework leads nowhere, and Cargo says that in ten lines.
        fs::remove_file(sandbox.app().join("rust-toolchain.toml")).unwrap();
        let manifest = fs::read_to_string(sandbox.app().join("Cargo.toml")).unwrap();
        sandbox.write("app/Cargo.toml", format!("{manifest}\n[dependencies]\nscion = {{ package = \"scion-framework\", path = \"/nowhere/scion/crates/scion\" }}\n"));
        for args in [&["check", "--static-only"][..], &["dev", "--once"], &["lock"]] {
            let said = sandbox.failure(args);
            assert!(said.starts_with("error: Scion is not at /nowhere/scion: ") && said.lines().count() == 1, "{args:?}: {said}");
        }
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
