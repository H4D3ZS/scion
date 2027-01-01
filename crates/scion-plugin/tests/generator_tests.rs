//! Generates every catalog plugin, compiles all 151, and runs the `MockPlugin` round trips of a
//! representative set from each tier.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

use scion_plugin::generator::{
    AndroidLanguage, GeneratedFiles, ScionSource, generate, generate_in, type_name, write_files, written_android, written_ios,
};
use scion_plugin::{PluginCatalog, PluginEntry, PluginTier};

/// Plugins whose generated test suites run, one group per tier.
const REPRESENTATIVES: &[&str] = &[
    // Tier A
    "paymongo",
    "clerk",
    "posthog",
    "pocketbase",
    "stream-chat",
    // Tier B
    "apple-auth",
    "biometrics",
    "ble",
    "nfc",
    "vision-ocr",
    "speech-to-text",
    "device-attestation",
    "live-activities",
    // Tier B with typed methods, over the bridge
    "device-power",
    // Tier B with a native half that both hosts have
    "secure-storage",
    "storekit2",
    // Tier C
    "mapbox",
    "livekit",
    "admob",
];

fn entries() -> &'static [PluginEntry] {
    PluginCatalog::builtin()
        .expect("embedded catalog parses")
        .entries()
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn source() -> ScionSource {
    ScionSource::Path(workspace_root().join("crates").display().to_string())
}

#[test]
fn output_is_deterministic_safe_and_complete() {
    for entry in entries() {
        let files = generate(entry, &source());
        assert_eq!(files, generate(entry, &source()), "{}", entry.slug);

        let lib = &files["src/lib.rs"];
        assert!(lib.contains("#![forbid(unsafe_code)]"), "{}", entry.slug);
        assert!(lib.contains("#![warn(missing_docs)]"), "{}", entry.slug);
        let mock = if entry.is_typed() { "pub fn scripted(" } else { "pub struct MockPlugin" };
        assert!(lib.contains(mock), "{}", entry.slug);
        assert!(lib.contains(&format!("pub struct {} {{", type_name(entry))));
        assert!(!lib.contains(".unwrap()") && !lib.contains(".expect("));
        assert!(files["Cargo.toml"].contains(&entry.crate_name()));
        assert!(files.contains_key("tests/roundtrip.rs"), "{}", entry.slug);
        for (path, contents) in &files {
            assert!(!contents.contains("{{"), "{}: placeholder in {path}", entry.slug);
            // `scion check` lets native sources of a plugin into its `native/` only.
            for banned in [".swift", ".kt", ".gradle", ".java"] {
                assert!(!path.ends_with(banned) || path.starts_with("native/"), "{path}");
            }
        }

        let adapter = |extension: &str| files.keys().any(|path| path.ends_with(extension));
        let native = entry.tier != PluginTier::TierA;
        let in_swift = written_ios(entry).is_some();
        assert_eq!(adapter(".swift.tmpl"), native && entry.platforms.ios && !in_swift);
        assert_eq!(adapter(".swift"), in_swift);
        // Java, unless somebody asks for the other: it is what an Android build of Scion can compile.
        let written = written_android(entry).is_some();
        assert_eq!(adapter(".java.tmpl"), native && entry.platforms.android && !written);
        assert_eq!(adapter(".java"), written);
        assert!(!adapter(".kt.tmpl"));
        let kotlin = generate_in(entry, &source(), AndroidLanguage::Kotlin);
        assert_eq!(kotlin.keys().any(|path| path.ends_with(".kt.tmpl")), native && entry.platforms.android && !written);
        assert!(!kotlin.keys().any(|path| path.ends_with(".java.tmpl")));
    }
}

/// These have a native half with a body. The catalogue says of each where it has run, if it has.
#[test]
fn a_written_adapter_comes_as_a_source_and_only_with_its_own_table() {
    let written = |of: fn(&PluginEntry) -> Option<&'static str>| {
        let mut slugs: Vec<&str> = entries().iter().filter(|entry| of(entry).is_some()).map(|entry| entry.slug.as_str()).collect();
        slugs.sort_unstable();
        slugs.join(" ")
    };
    assert_eq!(written(written_ios), "app-tracking apple-fm apple-mapkit calendar contacts device-power home-widgets image-editor live-activities passkeys pdf-kit rating-prompt text-to-speech vision-ocr");
    assert_eq!(written(written_android), "calendar contacts device-power image-editor passkeys pdf-kit rating-prompt text-to-speech");
    // A half that is written is there for every phone the entry is for, and has a body for each line or says why not.
    for entry in entries().iter().filter(|entry| written_ios(entry).is_some() || written_android(entry).is_some()) {
        assert_eq!((written_ios(entry).is_some(), written_android(entry).is_some()), (entry.platforms.ios, entry.platforms.android), "{}", entry.slug);
        for source in [written_ios(entry), written_android(entry)].into_iter().flatten() {
            assert!(!source.contains("not written yet"), "{}", entry.slug);
        }
    }
    let power = entries().iter().find(|entry| entry.slug == "device-power").unwrap();
    for language in [AndroidLanguage::Java, AndroidLanguage::Kotlin] {
        let files = generate_in(power, &source(), language);
        let java = &files["native/android/DevicePowerPlugin.java"];
        assert!(!java.contains("missing(") && java.contains("getCurrentThermalStatus"));
        assert!(files["src/lib.rs"].contains("include_str!(\"../native/android/DevicePowerPlugin.java\")"));
        let swift = &files["native/ios/DevicePowerPlugin.swift"];
        assert!(!swift.contains("missing(") && swift.contains("thermalStateDidChangeNotification"));
        assert!(files["native/ios/ScionBridge.swift"].contains("extension ScionPluginDevicePower {"));
        assert!(files["src/lib.rs"].contains("include_str!(\"../native/ios/DevicePowerPlugin.swift\")"));
    }
    // `scion plugin new device-power --methods pay` is another plugin.
    let mut other = power.clone();
    other.operations.retain(|op| op.name == "keep_awake");
    other.operations[0].name = "pay".into();
    assert_eq!((written_ios(&other), written_android(&other)), (None, None));
}

/// `examples/plugin-probe` and `examples/plugin-tour` run the crates that `scion plugin add` writes, one for each entry
/// with a body. If the generator or an adapter changes, they have to have the new one (`scion plugin add <slug>
/// --force --dir examples/plugin-tour`), and what was seen on a device was seen with the old one.
#[test]
fn the_examples_have_the_crates_that_the_generator_writes() {
    let written = entries().iter().filter(|entry| written_ios(entry).is_some() || written_android(entry).is_some());
    for entry in written {
        let app = match entry.slug.as_str() {
            "device-power" => "plugin-probe",
            "home-widgets" | "live-activities" => "notifications",
            _ => "plugin-tour",
        };
        let dir = workspace_root().join("examples").join(app).join(".scion/plugins").join(entry.crate_name());
        for (path, contents) in generate(entry, &ScionSource::Path("../../../../../crates".into())) {
            assert_eq!(fs::read_to_string(dir.join(&path)).unwrap_or_default(), contents, "{}: {path}", entry.slug);
        }
    }
}

/// The generated adapters and the generated client carry one table, and the Android one does in both
/// languages. If one of the generators
/// changed a line alone, every app would report the method as unsupported.
#[test]
fn the_three_generated_tables_are_the_same() {
    let quoted = |source: &str| -> Vec<String> {
        source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .flat_map(|line| line.split('"').skip(1).step_by(2))
            .filter(|text| matches!(text.split(' ').nth(1), Some("call" | "stream")))
            .map(str::to_owned)
            .collect()
    };
    let mut native = 0;
    for entry in entries().iter().filter(|entry| entry.tier != PluginTier::TierA) {
        native += 1;
        let files = generate(entry, &source());
        let rust = quoted(&files["src/lib.rs"]);
        let operations = entry.operations.iter().filter(|op| op.signature().is_some()).count();
        assert_eq!(rust.len(), operations + usize::from(!entry.env_secrets.is_empty()), "{}", entry.slug);
        let in_kotlin = generate_in(entry, &source(), AndroidLanguage::Kotlin);
        let is_adapter = |path: &str| (path.starts_with("adapters/") || path.starts_with("native/")) && !path.contains("ScionBridge");
        let adapters: Vec<_> = files.iter().chain(&in_kotlin).filter(|(path, _)| is_adapter(path)).collect();
        assert_eq!(adapters.len(), 2 * (usize::from(entry.platforms.ios) + usize::from(entry.platforms.android)), "{}", entry.slug);
        for (path, contents) in adapters {
            assert_eq!(quoted(contents), rust, "{}: {path}", entry.slug);
        }
        assert_eq!(quoted(&in_kotlin["src/lib.rs"]), rust, "{}", entry.slug);
        // The names the hosts look for (`ScionPlugins.className`, `scion_ios::embed::plugins`).
        let name = scion_platform::plugin_bridge::native_name(&entry.slug);
        if entry.platforms.ios {
            let swift = files.iter().find(|(path, _)| path.contains(&format!("ios/{name}Plugin.swift"))).unwrap().1;
            assert!(swift.contains(&format!("@objc(ScionPlugin{name})")), "{}", entry.slug);
        }
        if entry.platforms.android {
            let package = format!("package dev.scion.plugin.{}", entry.slug.replace('-', "_"));
            let java = files.iter().find(|(path, _)| path.contains(&format!("android/{name}Plugin.java"))).unwrap().1;
            assert!(java.contains(&format!("{package};\n")), "{}", entry.slug);
            assert!(java.contains(&format!("public final class {name}Plugin extends ScionPlugin {{")), "{}", entry.slug);
            assert!(java.contains(&format!("public {name}Plugin() {{\n        super(\"{}\");", entry.slug)), "{}", entry.slug);
            if let Some(kotlin) = in_kotlin.get(&format!("adapters/android/{name}Plugin.kt.tmpl")) {
                assert!(kotlin.contains(&format!("{package}\n")));
                assert!(kotlin.contains(&format!("class {name}Plugin : ScionPlugin(\"{}\")", entry.slug)));
            }
        }
    }
    assert_eq!(native, 112);
}

/// A generated adapter does nothing yet, and must say so: it is unsupported, and neither fails nor passes.
#[test]
fn an_adapter_nobody_wrote_promises_nothing() {
    for entry in entries().iter().filter(|entry| entry.tier != PluginTier::TierA) {
        let (java, kotlin) = (generate(entry, &source()), generate_in(entry, &source(), AndroidLanguage::Kotlin));
        for (path, contents) in java.iter().chain(&kotlin).filter(|(path, _)| path.starts_with("adapters/")) {
            let table = contents.lines().filter(|line| line.contains(" call") || line.contains(" stream"));
            for line in table.filter(|line| !line.trim_start().starts_with("//") && line.trim_start().starts_with(['"', 'm'])) {
                assert!(line.contains("not written yet"), "{path}: {line}");
            }
        }
    }
}

#[test]
fn a_typed_plugin_has_typed_functions() {
    let lib = |slug: &str| generate(entries().iter().find(|e| e.slug == slug).unwrap(), &source())["src/lib.rs"].clone();
    let power = lib("device-power");
    for expected in [
        "pub fn battery_state(&self) -> Reply<BatteryStateReply>",
        "pub fn keep_awake(&self, on: bool) -> Reply<()>",
        "pub fn watch_power_state(&self) -> Events<WatchPowerStateEvent>",
        "pub level: Option<f64>",
        r#"Method::new("keep_awake call on:bool -> nothing").on_main()"#,
        ".on_main().flowing(scion_plugin::Flow::Latest)",
        r#"platforms: &["ios", "android"]"#,
    ] {
        assert!(power.contains(expected), "{expected}");
    }
    // Whoever has the token of a Live Activity can write to it, so it is in no log.
    let tokens = lib("live-activities");
    let event = &tokens[tokens.find("pub struct TokensEvent").unwrap() - 40..];
    assert!(event.contains("#[derive(Clone, PartialEq)]"), "{}", &event[..200]);
    assert!(event.contains(r#"f.debug_struct("TokensEvent").field("token", &"[redacted]").finish()"#));
    assert!(power.contains("#[derive(Clone, Debug, PartialEq)]\npub struct BatteryStateReply"), "an answer without a secret shows itself");
    // A purchase waits for a person, and there is a way to finish it.
    let store = lib("storekit2");
    for expected in [
        "pub fn purchase(&self, product: &str, quantity: Option<i64>, account: Option<&str>) -> Reply<PurchaseReply>",
        ".on_main().for_a_person()",
        "pub fn finish_transaction(&self, id: &str) -> Reply<()>",
        "pub transactions: Vec<Value>",
    ] {
        assert!(store.contains(expected), "{expected}");
    }
}

#[test]
fn manifests_carry_the_exact_native_requirements() {
    let manifest = |slug: &str| {
        let entry = entries().iter().find(|e| e.slug == slug).unwrap();
        generate(entry, &source())["scion-plugin.toml"].clone()
    };
    let biometrics = manifest("biometrics");
    assert!(biometrics.contains("\"NSFaceIDUsageDescription\" = \"Face ID is used"));
    assert!(biometrics.contains("permissions = [\"android.permission.USE_BIOMETRIC\", \"android.permission.USE_FINGERPRINT\"]"));
    assert!(!biometrics.contains("xcframework_url"));

    let apple = manifest("apple-auth");
    assert!(apple.contains("\"com.apple.developer.applesignin\" = [\"Default\"]"));

    let mapbox = manifest("mapbox");
    assert!(mapbox.contains("frameworks = [\"MapboxMaps\", \"CoreLocation\"]"));
    assert!(mapbox.contains("maven = [\"com.mapbox.maps:android:11.8.0\"]"));
    assert!(mapbox.contains("# xcframework_sha256"));

    assert!(manifest("live-activities").contains("\"NSSupportsLiveActivities\" = true"));
    assert!(!manifest("live-activities").contains("[android]"));
    assert!(!manifest("play-billing").contains("[ios]"));

    // Which phones a plugin has a native half for is what lets Swift and Kotlin into its crate.
    assert!(biometrics.contains("\nnative = [\"ios\", \"android\"]\n"));
    assert!(manifest("live-activities").contains("\nnative = [\"ios\"]\n"));
    assert!(manifest("play-billing").contains("\nnative = [\"android\"]\n"));
    assert!(!manifest("paymongo").contains("native ="), "an HTTP plugin has none");
}

#[test]
fn dependency_source_is_configurable() {
    let posthog = entries().iter().find(|e| e.slug == "posthog").unwrap();
    let cargo = |source: &ScionSource| generate(posthog, source)["Cargo.toml"].clone();
    let path = cargo(&ScionSource::Path("../../../crates/".into()));
    assert!(path.contains(
        "scion-plugin = { path = \"../../../crates/scion-plugin\", features = [\"sqlite\"] }"
    ));
    let version = cargo(&ScionSource::Spec("version = \"0.1\"".into()));
    assert!(version.contains("scion-core = { version = \"0.1\" }"));
    assert!(version.contains("scion-plugin = { version = \"0.1\", features = [\"sqlite\"] }"));
}

/// Writes only files whose contents changed, so repeated runs stay incremental.
fn sync_files(dir: &Path, files: GeneratedFiles) {
    let changed = files
        .into_iter()
        .filter(|(path, contents)| fs::read_to_string(dir.join(path)).ok().as_ref() != Some(contents))
        .collect();
    write_files(dir, &changed).expect("write generated crate");
}

/// Deletes generated sources a previous run left behind that `files` no longer has.
fn prune_files(root: &Path, dir: &Path, files: &GeneratedFiles) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            prune_files(root, &path, files);
            continue;
        }
        let relative = path.strip_prefix(root).unwrap_or(&path);
        if !files.contains_key(&relative.to_string_lossy().replace('\\', "/")) {
            fs::remove_file(&path).expect("prune stale file");
        }
    }
}

fn run_cargo(fixture: &Path, args: &[&str]) -> Result<(), String> {
    let output = Command::new(env!("CARGO"))
        .args(args)
        .current_dir(fixture)
        // A private target directory: the outer `cargo test` may hold the shared build lock.
        .env("CARGO_TARGET_DIR", fixture.join("target"))
        .env("SCION_APP_DATA_DIR", fixture.join("app-data"))
        // A compiler-cache wrapper costs more than compiling hundreds of tiny crates.
        .env("RUSTC_WRAPPER", "")
        .output()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    // Generated crates must not print warnings, such as a missing doc comment, in users' builds.
    let warned = String::from_utf8_lossy(&output.stderr).contains("warning:");
    if output.status.success() && !warned {
        return Ok(());
    }
    Err(format!(
        "cargo {} failed\n{}\n{}",
        args.join(" "),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ))
}

/// Who adds an analytics plugin did not write it, and would not know that the events of the last person wait in it.
#[test]
fn a_plugin_with_a_queue_has_a_sign_out_empty_it() {
    let mut with_a_queue = 0;
    for entry in entries() {
        let lib = &generate(entry, &source())["src/lib.rs"];
        if lib.contains("pub fn open_queue()") {
            with_a_queue += 1;
            let clears = format!("OfflineQueue::clear_at_sign_out(SLUG, \"the events of {} that wait\");", entry.name);
            assert!(lib.contains("OfflineQueue::open_for_a_person(SLUG)") && lib.contains(&clears), "{}", entry.slug);
        }
    }
    assert_eq!(with_a_queue, 7, "the changelog names them");
}

#[test]
fn all_plugins_compile_and_representatives_round_trip() {
    // One fixture per checkout: worktrees share a target directory and may test concurrently.
    let mut checkout = DefaultHasher::new();
    env!("CARGO_MANIFEST_DIR").hash(&mut checkout);
    let fixture = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("plugin-fixture-{:016x}", checkout.finish()));
    let members: Vec<String> = entries().iter().map(PluginEntry::crate_name).collect();
    for entry in entries() {
        let dir = fixture.join(entry.crate_name());
        let files = generate(entry, &source());
        prune_files(&dir, &dir, &files);
        sync_files(&dir, files);
    }
    let workspace = format!(
        "[workspace]\nresolver = \"2\"\nmembers = {members:?}\n\n[profile.dev]\ndebug = false\nincremental = false\n"
    );
    sync_files(&fixture, GeneratedFiles::from([("Cargo.toml".into(), workspace)]));
    // Pin the same dependency versions as the repository.
    fs::copy(workspace_root().join("Cargo.lock"), fixture.join("Cargo.lock"))
        .expect("seed Cargo.lock");

    // `--examples` also compiles every catalog quickstart snippet.
    let check = ["check", "--workspace", "--lib", "--examples", "--quiet"];
    run_cargo(&fixture, &check).unwrap_or_else(|e| panic!("{e}"));

    let mut test = vec!["test", "--quiet", "--test", "roundtrip"];
    let packages: Vec<String> = REPRESENTATIVES
        .iter()
        .map(|slug| format!("scion-plugin-{slug}"))
        .collect();
    for package in &packages {
        test.extend(["-p", package]);
    }
    run_cargo(&fixture, &test).unwrap_or_else(|e| panic!("{e}"));
}

/// What an adapter of the catalogue makes for the app goes into the folder that a sign-out deletes, and into no other.
#[test]
fn every_file_that_an_adapter_makes_goes_with_a_sign_out() {
    let folder = format!("\"{}\"", scion_platform::sdk::taken::FOLDER);
    let mut makes_files = Vec::new();
    for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src/adapters")).unwrap() {
        let path = entry.unwrap().path();
        let source = std::fs::read_to_string(&path).unwrap();
        let places = ["getCacheDir()", "getExternalCacheDir()", "getFilesDir()", "createTempFile(", "cachesDirectory", "documentDirectory", "temporaryDirectory", "NSTemporaryDirectory"];
        for line in source.lines().filter(|line| places.iter().any(|place| line.contains(place))) {
            assert!(line.contains(&folder), "{}: this stays after a sign-out: {}", path.display(), line.trim());
            makes_files.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    makes_files.sort();
    assert_eq!(makes_files, ["ImageEditorPlugin.java.tmpl", "ImageEditorPlugin.swift.tmpl"]);
}
