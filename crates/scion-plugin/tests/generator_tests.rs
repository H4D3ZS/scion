//! Generates every catalog plugin, compiles all 150, and runs the `MockPlugin` round trips of a
//! representative set from each tier.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

use scion_plugin::generator::{GeneratedFiles, ScionSource, generate, type_name, write_files};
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
        assert!(lib.contains("pub struct MockPlugin"), "{}", entry.slug);
        assert!(lib.contains(&format!("pub struct {} {{", type_name(entry))));
        assert!(!lib.contains(".unwrap()") && !lib.contains(".expect("));
        assert!(files["Cargo.toml"].contains(&entry.crate_name()));
        assert!(files.contains_key("tests/roundtrip.rs"), "{}", entry.slug);
        for (path, contents) in &files {
            assert!(!contents.contains("{{"), "{}: placeholder in {path}", entry.slug);
            // `scion check` forbids native sources in app repositories.
            for banned in [".swift", ".kt", ".gradle"] {
                assert!(!path.ends_with(banned), "{path}");
            }
        }

        let adapter = |extension: &str| files.keys().any(|path| path.ends_with(extension));
        let native = entry.tier == PluginTier::TierB;
        assert_eq!(adapter(".swift.tmpl"), native && entry.platforms.ios);
        assert_eq!(adapter(".kt.tmpl"), native && entry.platforms.android);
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
