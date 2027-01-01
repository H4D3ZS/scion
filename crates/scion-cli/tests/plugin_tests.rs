//! End-to-end tests for `scion plugin <search|info|add>`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use scion_cli::check::run_check;
use scion_plugin::generator::AndroidLanguage;
use scion_cli::plugin::{
    PluginOrigin, add_plugins, discover_app_plugins, discover_plugins, merge_android_manifest, merge_ios_entitlements,
    merge_ios_plist,
};

/// A scratch app directory, removed on drop.
struct App(PathBuf);

impl App {
    /// Creates an app whose `[dependencies]` holds `dependency`.
    fn new(tag: &str, dependency: &str) -> Self {
        let app = Self(std::env::temp_dir().join(format!("scion_plugin_{tag}_{}", std::process::id())));
        let _ = fs::remove_dir_all(&app.0);
        app.write(
            "Cargo.toml",
            &format!(
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n{dependency}\n\n[profile.dev]\ndebug = false\n"
            ),
        );
        app.write("src/lib.rs", "#![forbid(unsafe_code)]\n");
        app
    }

    /// Creates an app that depends on this repository's Scion crates by path.
    fn local(tag: &str) -> Self {
        let path = crates_dir().join("scion-platform");
        Self::new(tag, &format!("scion-platform = {{ path = {path:?} }}"))
    }

    fn write(&self, path: &str, contents: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Removes the directory that `huacnlee/cargo` keeps in `~/.cargo/targets` for the package of this
/// name, which must be unique.
struct Intermediates(String);

impl Drop for Intermediates {
    fn drop(&mut self) {
        let home = std::env::var_os("CARGO_HOME").map(PathBuf::from);
        let home = home.or_else(|| std::env::home_dir().map(|home| home.join(".cargo")));
        for dir in home
            .iter()
            .flat_map(|home| fs::read_dir(home.join("targets")))
            .flatten()
            .flatten()
        {
            let name = dir.file_name();
            let hash = name
                .to_str()
                .and_then(|name| name.strip_prefix(&self.0)?.strip_prefix('-'));
            if hash
                .is_some_and(|hash| hash.len() == 8 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                let _ = fs::remove_dir_all(dir.path());
            }
        }
    }
}

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize().unwrap()
}

fn scion(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_scion"))
        .args(args)
        .output()
        .expect("run scion")
}

fn stdout(args: &[&str]) -> String {
    let output = scion(args);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "scion {args:?}: {stderr}");
    String::from_utf8(output.stdout).unwrap()
}

fn stderr_of_failure(args: &[&str]) -> String {
    let output = scion(args);
    assert!(!output.status.success(), "scion {args:?} should fail");
    String::from_utf8(output.stderr).unwrap()
}

/// Parses the TOML subset `scion plugin add` writes, so that duplicate tables or keys (which
/// make a file invalid) fail the test.
fn tables(src: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current = String::new();
    for line in src.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = name.to_string();
            let previous = out.insert(current.clone(), BTreeMap::new());
            assert!(previous.is_none(), "duplicate table [{current}]");
            continue;
        }
        let (key, value) = line.split_once('=').unwrap_or_else(|| panic!("bad line: {line}"));
        let key = key.trim().trim_matches('"').to_string();
        let previous = out
            .get_mut(&current)
            .unwrap_or_else(|| panic!("key outside a table: {line}"))
            .insert(key.clone(), value.trim().to_string());
        assert!(previous.is_none(), "duplicate key {key} in [{current}]");
    }
    out
}

#[test]
fn add_wires_three_tiers_into_an_app_that_compiles() {
    let app = App::local("e2e");
    app.write("scion.toml", "[links]\nscheme = \"demo\" # keep me\n");
    let dir = app.0.to_str().unwrap();
    let output = stdout(&["plugin", "add", "paymongo", "contacts", "mapbox", "--dir", dir]);
    for expected in ["+ paymongo: generated", "PAYMONGO_PUBLIC_KEY", "MBXAccessToken", "pin the vendor SDK"] {
        assert!(output.contains(expected), "missing {expected} in:\n{output}");
    }
    // Adding a native plugin is not having one: the entry that nobody wrote says what is still missing on each phone,
    // the one that is written says that it is, and the HTTP one says nothing of the kind.
    for (said, times) in [
        ("Until it is in the app every method is blocked on Android", 1),
        ("where every iOS build compiles them. Until it is in the app every method is blocked on iOS", 1),
        ("the adapter is written (native/android/ContactsPlugin.java)", 1),
        ("the adapter is written (native/ios/ContactsPlugin.swift)", 1),
        ("where every Android build compiles it with com.mapbox.maps:android:11.8.0. Run `scion plugin lock` once", 1),
    ] {
        assert_eq!(output.matches(said).count(), times, "{said}:\n{output}");
    }

    let cargo = tables(&app.read("Cargo.toml"));
    let dependencies = &cargo["dependencies"];
    assert_eq!(dependencies.len(), 4);
    assert!(dependencies.contains_key("scion-platform"));
    for slug in ["paymongo", "contacts", "mapbox"] {
        let name = format!("scion-plugin-{slug}");
        let path = format!(".scion/plugins/{name}");
        assert_eq!(dependencies[&name], format!("{{ path = \"{path}\" }}"));
        assert!(app.0.join(path).join("src/lib.rs").is_file());
    }

    let scion_toml = app.read("scion.toml");
    assert!(scion_toml.starts_with("[links]\nscheme = \"demo\" # keep me\n"));
    let config = tables(&scion_toml);
    assert_eq!(config["plugins.paymongo"]["tier"], "\"A\"");
    assert_eq!(config["plugins.paymongo"]["secrets"], "[\"PAYMONGO_PUBLIC_KEY\"]");
    assert!(config["plugins.contacts.ios.info_plist"].contains_key("NSContactsUsageDescription"));
    assert_eq!(
        config["plugins.contacts.android"]["permissions"],
        "[\"android.permission.READ_CONTACTS\", \"android.permission.WRITE_CONTACTS\"]"
    );
    assert!(config["plugins.mapbox.ios.info_plist"].contains_key("NSLocationWhenInUseUsageDescription"));
    let allowed: Vec<_> = config["ota.allowed_plugins"].iter().collect();
    assert_eq!(allowed.len(), 3);
    assert!(allowed.iter().all(|(_, value)| *value == "true"));

    // The plugins reach the merged Info.plist and AndroidManifest.xml exactly once.
    let plugins = discover_plugins(&app.0).unwrap();
    let plist = merge_ios_plist("<dict>\n</dict>\n", &plugins);
    for key in ["NSContactsUsageDescription", "NSLocationWhenInUseUsageDescription", "MBXAccessToken"] {
        assert_eq!(plist.matches(&format!("<key>{key}</key>")).count(), 1, "{key}");
    }
    let manifest = merge_android_manifest("<manifest>\n<application>\n</application>\n</manifest>", &plugins);
    for permission in ["INTERNET", "READ_CONTACTS", "ACCESS_FINE_LOCATION"] {
        let name = format!("android.permission.{permission}\"");
        assert_eq!(manifest.matches(&name).count(), 1, "{permission}");
    }

    // Generated crates pass the app's own guardrails.
    let report = run_check(&app.0, false);
    assert!(report.passed, "{:?}", report.diagnostics);

    // Adding again changes nothing.
    let (cargo, scion_toml) = (app.read("Cargo.toml"), app.read("scion.toml"));
    let again = stdout(&["plugin", "add", "mapbox", "paymongo", "mapbox", "--dir", dir]);
    assert!(again.contains("+ mapbox: kept"));
    assert_eq!(app.read("Cargo.toml"), cargo);
    assert_eq!(app.read("scion.toml"), scion_toml);

    // The app compiles and drives all three through their mocks.
    app.write(
        "src/lib.rs",
        r#"#![forbid(unsafe_code)]

#[test]
fn drives_every_tier() {
    use scion_plugin_paymongo::json;

    let (payments, http) = scion_plugin_paymongo::MockPlugin::new()
        .with_response("/payment_methods", 200, &json!({ "id": "pm_1" }))
        .build();
    assert_eq!(payments.create_payment_method(&json!({})).unwrap()["id"], "pm_1");
    assert!(http.recorded_requests()[0].url.ends_with("/payment_methods"));

    let native = scion_plugin_contacts::ScriptedNative::new().answers("list_contacts", json!({ "contacts": [{ "given": "Ada" }] }));
    let (contacts, _) = scion_plugin_contacts::ContactsPlugin::scripted(native);
    assert_eq!(contacts.list_contacts(5).wait().unwrap().contacts[0]["given"], "Ada");

    let native = scion_plugin_mapbox::ScriptedNative::new().answers("move_camera", json!(null));
    let (map, native) = scion_plugin_mapbox::MapboxPlugin::scripted(native);
    map.move_camera("main", 48.85, 2.35, 12.0, true).wait().unwrap();
    assert_eq!(native.calls()[0].0, "move_camera");
}
"#,
    );
    // Build the versions this repository locks, rather than whatever is newest.
    fs::copy(crates_dir().join("../Cargo.lock"), app.0.join("Cargo.lock")).unwrap();
    let target = app.0.join("target");
    // Cargo's directory for the app is named after its package: a name of its own tells it from
    // the ones of other projects.
    let intermediates = Intermediates(format!("scion-plugin-e2e-{}", std::process::id()));
    let manifest = app.read("Cargo.toml");
    app.write(
        "Cargo.toml",
        &manifest.replacen("\"demo\"", &format!("\"{}\"", intermediates.0), 1),
    );
    let build = Command::new(env!("CARGO"))
        .args(["test", "--quiet", "--lib"])
        .current_dir(&app.0)
        .env("CARGO_TARGET_DIR", target)
        .env("RUSTC_WRAPPER", "")
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
}

#[test]
fn add_is_all_or_nothing() {
    let app = App::local("atomic");
    let before = app.read("Cargo.toml");
    let dir = app.0.to_str().unwrap();
    let error = stderr_of_failure(&["plugin", "add", "paymongo", "biometric", "--dir", dir]);
    assert!(error.contains("did you mean: biometrics"), "{error}");
    let error = stderr_of_failure(&["plugin", "add", "../../evil", "--dir", dir]);
    assert!(error.contains("no plugin called"), "{error}");
    assert_eq!(app.read("Cargo.toml"), before);
    assert!(!app.0.join(".scion").exists());
    assert!(!app.0.join("scion.toml").exists());

    // An inline allow-list would collide with the table this command writes.
    app.write("scion.toml", "[ota]\nallowed_plugins = [\"x\"]\n");
    let error = stderr_of_failure(&["plugin", "add", "paymongo", "--dir", dir]);
    assert!(error.contains("[ota.allowed_plugins]"), "{error}");
    assert_eq!(app.read("Cargo.toml"), before);

    // Virtual workspaces and missing manifests are not apps.
    app.write("Cargo.toml", "[workspace]\nmembers = []\n");
    assert!(stderr_of_failure(&["plugin", "add", "paymongo", "--dir", dir]).contains("--dir"));
    fs::remove_file(app.0.join("Cargo.toml")).unwrap();
    stderr_of_failure(&["plugin", "add", "paymongo", "--dir", dir]);
    stderr_of_failure(&["plugin", "add"]);
}

#[test]
fn add_prefers_hand_crafted_crates_and_respects_existing_choices() {
    let app = App::local("handcrafted");
    app.write(
        "plugins/nfc/Cargo.toml",
        "[package]\nname = \"my-nfc\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
    );
    app.write(
        "plugins/nfc/scion-plugin.toml",
        "[plugin]\nname = \"my-nfc\"\n[ios.info_plist]\nNFCReaderUsageDescription = \"Custom.\"\n",
    );
    app.write("scion.toml", "[ota.allowed_plugins]\nnfc = false\n");

    let added = add_plugins(&app.0, &["nfc"], false, AndroidLanguage::Java).unwrap();
    assert_eq!(added[0].origin, PluginOrigin::HandCrafted);
    assert_eq!(added[0].crate_name, "my-nfc");
    assert!(!app.0.join(".scion").exists());
    assert!(app.read("Cargo.toml").contains("my-nfc = { path = \"plugins/nfc\" }"));
    let config = tables(&app.read("scion.toml"));
    assert_eq!(config["ota.allowed_plugins"]["nfc"], "false", "an OTA opt-out survives");
    assert_eq!(
        config["plugins.nfc.ios.info_plist"]["NFCReaderUsageDescription"],
        "\"Custom.\""
    );
    let plugins = discover_plugins(&app.0).unwrap();
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins[0].name, "my-nfc");
}

#[test]
fn scion_toml_overrides_plugin_manifests() {
    let app = App::local("override");
    add_plugins(&app.0, &["hypertrack", "background-audio", "apple-auth", "ar-view", "livekit"], false, AndroidLanguage::Java).unwrap();

    let plugins = discover_plugins(&app.0).unwrap();
    let plist = merge_ios_plist("<dict>\n</dict>\n", &plugins);
    for mode in ["audio", "location"] {
        assert!(plist.contains(&format!("<string>{mode}</string>")), "{plist}");
    }
    assert_eq!(plist.matches("<key>UIBackgroundModes</key>").count(), 1);
    let entitlements = merge_ios_entitlements(&plugins).unwrap();
    assert!(entitlements.contains("<key>com.apple.developer.applesignin</key>\n    <array>"));

    // Dropping a permission and rewording a description in scion.toml takes effect.
    let edited = app
        .read("scion.toml")
        .replace(", \"android.permission.ACCESS_BACKGROUND_LOCATION\"", "")
        .replace("Your location is used to show where you are and what is nearby.", "Reworded.")
        .replace("The camera is used to share your video during calls.", "Support calls.");
    app.write("scion.toml", &edited);
    let plugins = discover_plugins(&app.0).unwrap();
    let manifest = merge_android_manifest("<manifest><application></application></manifest>", &plugins);
    assert!(manifest.contains("ACCESS_FINE_LOCATION"));
    assert!(!manifest.contains("ACCESS_BACKGROUND_LOCATION"));
    let plist = merge_ios_plist("<dict></dict>", &plugins);
    assert!(plist.contains("<string>Reworded.</string>"));
    // LiveKit's reworded text beats AR View's default, although AR View sorts first.
    assert!(plist.contains("<string>Support calls.</string>"), "{plist}");
    assert_eq!(plist.matches("<key>NSCameraUsageDescription</key>").count(), 1);
}

#[test]
fn force_regenerates_but_a_plain_add_keeps_local_edits() {
    let app = App::local("force");
    add_plugins(&app.0, &["text-to-speech"], false, AndroidLanguage::Java).unwrap();
    let lib = ".scion/plugins/scion-plugin-text-to-speech/src/lib.rs";
    let original = app.read(lib);
    app.write(lib, "// edited\n");
    assert_eq!(add_plugins(&app.0, &["text-to-speech"], false, AndroidLanguage::Java).unwrap()[0].origin, PluginOrigin::Existing);
    assert_eq!(app.read(lib), "// edited\n");
    assert_eq!(add_plugins(&app.0, &["text-to-speech"], true, AndroidLanguage::Java).unwrap()[0].origin, PluginOrigin::Generated);
    assert_eq!(app.read(lib), original);
}

#[test]
fn generated_crates_copy_how_the_app_depends_on_scion() {
    let generated = |app: &App, root: &str| {
        add_plugins(&app.0.join(root), &["text-to-speech"], false, AndroidLanguage::Java).unwrap();
        app.read(&format!("{root}.scion/plugins/scion-plugin-text-to-speech/Cargo.toml"))
    };
    let published = App::new("published", "scion-ui = \"0.1\"");
    assert!(generated(&published, "").contains("scion-plugin = { version = \"0.1\" }"));

    let git = App::new("git", "scion-ui = { git = \"https://example.com/scion\", rev = \"abc\" }");
    assert!(generated(&git, "").contains(
        "scion-plugin = { git = \"https://example.com/scion\", rev = \"abc\" }"
    ));

    // A workspace member inheriting a path dependency gets a path relative to its new crate.
    let workspace = App::new("workspace", "");
    workspace.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"apps/demo\"]\n\n[workspace.dependencies]\nscion-ui = { path = \"vendor/scion-ui\" }\n",
    );
    for name in ["scion-ui", "scion-plugin"] {
        workspace.write(&format!("vendor/{name}/Cargo.toml"), "[package]\n");
    }
    workspace.write(
        "apps/demo/Cargo.toml",
        "[package]\nname = \"demo\"\n\n[dependencies]\nscion-ui.workspace = true\n",
    );
    assert!(generated(&workspace, "apps/demo/").contains(
        "scion-plugin = { path = \"../../../../../vendor/scion-plugin\" }"
    ));

    let unknown = App::new("unknown", "serde = \"1\"");
    assert!(add_plugins(&unknown.0, &["text-to-speech"], false, AndroidLanguage::Java).unwrap_err().contains("add `scion`"));
    let umbrella = App::new("umbrella", "scion = \"0.1\"");
    assert!(generated(&umbrella, "").contains("scion-plugin = { version = \"0.1\" }"));
    let broken = App::new("broken", "scion-ui = { path = \"../nowhere/scion-ui\" }");
    assert!(add_plugins(&broken.0, &["text-to-speech"], false, AndroidLanguage::Java).is_err());
}

#[test]
fn workspace_apps_share_generated_crates_and_ship_their_own_plugins() {
    let workspace = App::new("shared", "");
    workspace.write("Cargo.toml", "[workspace]\nresolver = \"2\"\nmembers = [\"apps/*\"]\n");
    let scion = crates_dir().join("scion-platform");
    for name in ["a", "b"] {
        workspace.write(
            &format!("apps/{name}/Cargo.toml"),
            &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nscion-platform = {{ path = {scion:?} }}\n"),
        );
        workspace.write(&format!("apps/{name}/src/lib.rs"), "");
    }
    let app = |name: &str| workspace.0.join("apps").join(name);
    assert_eq!(add_plugins(&app("a"), &["nfc", "ble"], false, AndroidLanguage::Java).unwrap()[0].origin, PluginOrigin::Generated);
    let second = add_plugins(&app("b"), &["nfc"], false, AndroidLanguage::Java).unwrap();
    assert_eq!(second[0].origin, PluginOrigin::Existing);
    assert_eq!(second[0].path, "../a/.scion/plugins/scion-plugin-nfc");

    // Cargo still accepts the workspace.
    let metadata = Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--offline", "--format-version", "1"])
        .current_dir(&workspace.0)
        .output()
        .unwrap();
    assert!(metadata.status.success(), "{}", String::from_utf8_lossy(&metadata.stderr));

    // `scion dev` and `scion ship` run at the workspace root, yet find the packaged app's plugins.
    let plist = |name: &str| {
        let plugins = discover_app_plugins(&workspace.0, name).unwrap();
        merge_ios_plist("<dict></dict>", &plugins)
    };
    assert!(plist("a").contains("NSBluetoothAlwaysUsageDescription"));
    assert!(plist("b").contains("NFCReaderUsageDescription"));
    assert!(!plist("b").contains("NSBluetoothAlwaysUsageDescription"));
}

#[test]
fn add_completes_a_partial_registration_without_duplicating_tables() {
    let app = App::local("partial");
    app.write(
        "scion.toml",
        "[plugins.contacts.ios.info_plist]\nNSContactsUsageDescription = \"My text\"\n\n[[other]]\nkey = 1.5\n",
    );
    add_plugins(&app.0, &["contacts", "admob"], false, AndroidLanguage::Java).unwrap();
    let src = app.read("scion.toml");
    assert_eq!(src.matches("[plugins.contacts.ios.info_plist]").count(), 1);
    assert_eq!(src.matches("[plugins.contacts]").count(), 1);
    let plugins = discover_plugins(&app.0).unwrap();
    assert!(merge_ios_plist("<dict></dict>", &plugins).contains("<string>My text</string>"));

    // AdMob crashes at launch without its application ID in the manifest.
    let manifest = merge_android_manifest("<manifest>\n<application>\n</application>\n</manifest>", &plugins);
    assert!(manifest.contains("<meta-data android:name=\"com.google.android.gms.ads.APPLICATION_ID\""));
}

#[test]
fn search_filters_by_query_category_and_tier() {
    let all = stdout(&["plugin", "search"]);
    assert!(all.contains("151 plugin(s)"), "{all}");
    // The line below the table is counted from it.
    let rows = |standing: &str| all.lines().filter(|line| line.split_whitespace().nth(2) == Some(standing)).count();
    for standing in ["ran", "ran-ios", "partial", "missing", "delegated"] {
        assert!(rows(standing) > 0 && all.contains(&format!(" {} {standing}", rows(standing))), "{standing}: {all}");
    }
    assert_eq!(rows("unsupported"), 0, "widgets and Live Activities were: {all}");
    assert!(rows("verified") == 0 && all.contains("is not verified on a phone"), "{all}");
    for column in ["SLUG", "TIER", "STANDING", "OVERHEAD", "PLATFORMS", "0 KB", "Native Artifact"] {
        assert!(all.contains(column), "missing {column}");
    }

    let tier_c = stdout(&["plugin", "search", "--category", "payments", "--tier", "c"]);
    assert!(tier_c.contains("stripe") && !tier_c.contains("paymongo") && !tier_c.contains("0 KB"));
    assert!(!tier_c.contains("on a phone"), "nothing of these ran: {tier_c}");
    assert!(stdout(&["plugin", "search", "zzzz"]).contains("No plugins match"));

    let json = stdout(&["plugin", "search", "face", "id", "--tier", "B", "--json"]);
    let hits: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(hits[0]["slug"], "biometrics");
    assert_eq!(hits[0]["standing"], "delegated");
    assert_eq!(hits[0]["standing_text"], "delegated: Scion has this as `sdk::biometrics`");
    assert_eq!(hits[0]["tier"], "B");
    assert_eq!(hits[0]["overhead"], "0 KB");
    assert_eq!(hits[0]["platforms"]["ios"], true);
    assert_eq!(hits[0]["ios_plist_keys"][0]["key"], "NSFaceIDUsageDescription");
    assert_eq!(stdout(&["plugin", "search", "zzzz", "--json"]).trim(), "[]");

    assert!(stderr_of_failure(&["plugin", "search", "--tier", "d"]).contains("unknown tier"));
    assert!(stderr_of_failure(&["plugin", "search", "--category", "x"]).contains("unknown category"));
    stderr_of_failure(&["plugin"]);
    stderr_of_failure(&["plugin", "bogus"]);
}

#[test]
fn info_shows_everything_needed_to_integrate() {
    let livekit = stdout(&["plugin", "info", "livekit"]);
    for expected in [
        "Tier:       C (Native Artifact)",
        "Standing:   missing: the contract is there and nobody has written the native half",
        "Note:       The parameter of `participant` is JSON",
        "NSCameraUsageDescription = The camera is used",
        "UIBackgroundModes = [audio]",
        "android.permission.RECORD_AUDIO",
        "io.livekit:livekit-android:",
        "LIVEKIT_ACCESS_TOKEN",
        "scion plugin add livekit",
        "LivekitPlugin::linked()?",
    ] {
        assert!(livekit.contains(expected), "missing {expected} in:\n{livekit}");
    }
    // Empty sections are left out.
    assert!(!stdout(&["plugin", "info", "paymongo"]).contains("Info.plist:"));
    assert!(stderr_of_failure(&["plugin", "info", "nope-nope"]).contains("no plugin called"));
    stderr_of_failure(&["plugin", "info"]);
}

#[test]
fn docs_topic_indexes_every_plugin() {
    let docs = stdout(&["docs", "--llms", "--topic", "plugins"]);
    let catalog = scion_plugin::PluginCatalog::builtin().unwrap();
    for entry in catalog.entries() {
        let item = format!(" {}({})", entry.slug, entry.tier);
        assert!(docs.contains(&item), "missing{item}");
    }
    for expected in ["scion plugin search", "scion plugin info", "scion plugin add", "Tier A", "Tier B", "Tier C"] {
        assert!(docs.contains(expected), "missing {expected}");
    }
}

#[test]
fn every_generated_ios_plist_unlocks_promotion_once() {
    use scion_cli::plugin::{PROMOTION_PLIST_KEY, ensure_promotion_key, merge_ios_plist};
    let bare = "<plist version=\"1.0\">\n<dict>\n    <key>CFBundleName</key>\n    <string>x</string>\n</dict>\n</plist>\n";
    let once = ensure_promotion_key(bare);
    assert!(once.contains(&format!("<key>{PROMOTION_PLIST_KEY}</key>\n    <true/>\n</dict>")), "{once}");
    assert_eq!(ensure_promotion_key(&once), once, "idempotent");
    let merged = merge_ios_plist(bare, &[]);
    assert_eq!(merged.matches(PROMOTION_PLIST_KEY).count(), 1);
    let release = scion_cli::ship::generate_ios_release_plist(&scion_cli::ship::IosBundleSpec {
        executable: "app".into(),
        app_name: "App".into(),
        bundle_id: "com.example.app".into(),
        short_version: "1.0".into(),
        build_version: "1".into(),
        min_ios_version: "15.0".into(),
    });
    assert_eq!(merge_ios_plist(&release, &[]).matches(PROMOTION_PLIST_KEY).count(), 1);
    let shell = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../templates/ios-shell.app/Info.plist")).unwrap();
    assert!(shell.contains(PROMOTION_PLIST_KEY));
}

/// `scion plugin new` scaffolds a Rust API and two adapters with the table of its methods, and registers
/// them in the app.
#[test]
fn plugin_new_scaffolds_a_swift_and_a_java_adapter() {
    let app = App::local("new");
    let out = scion(&["plugin", "new", "payments", "--dir", app.0.to_str().unwrap(), "--methods", "pay,refund", "--streams", "status", "--ios-frameworks", "PassKit"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("plugins/scion-plugin-payments"), "{stdout}");

    let lib = app.read("plugins/scion-plugin-payments/src/lib.rs");
    for api in ["pub fn pay(&self, args: &Value)", "pub fn refund(&self, args: &Value)", "pub fn status(&self, args: &Value, on_event", "pub struct MockPlugin", "pub const SLUG: &str = \"payments\""] {
        assert!(lib.contains(api), "lib.rs misses `{api}`:\n{lib}");
    }
    // One table in three places, or the host would call every method unsupported.
    let swift = app.read("plugins/scion-plugin-payments/native/ios/PaymentsPlugin.swift");
    assert!(app.read("plugins/scion-plugin-payments/native/ios/ScionBridge.swift").contains("extension ScionPluginPayments {"));
    assert!(!app.0.join("plugins/scion-plugin-payments/adapters").exists());
    let java = app.read("plugins/scion-plugin-payments/native/android/PaymentsPlugin.java");
    for line in ["\"pay call\"", "\"refund call\"", "\"status stream\""] {
        assert!(lib.contains(line) && swift.contains(line) && java.contains(line), "{line}");
    }
    for expected in ["import PassKit", "@objc(ScionPluginPayments)", ".missing(\"not written yet\")"] {
        assert!(swift.contains(expected), "Swift adapter misses `{expected}`:\n{swift}");
    }
    for expected in ["package dev.scion.plugin.payments;", "public final class PaymentsPlugin extends ScionPlugin {", "super(\"payments\");"] {
        assert!(java.contains(expected), "Java adapter misses `{expected}`:\n{java}");
    }
    assert!(lib.contains("include_str!(\"../native/android/PaymentsPlugin.java\")"), "{lib}");
    assert!(lib.contains("include_str!(\"../native/ios/PaymentsPlugin.swift\")"), "{lib}");
    let readme = app.read("plugins/scion-plugin-payments/README.md");
    for expected in ["docs/NATIVE_PLUGINS.md", "`native/android/PaymentsPlugin.java`", "`native/ios/PaymentsPlugin.swift`", "Every Scion build compiles both adapters"] {
        assert!(readme.contains(expected), "{expected}:\n{readme}");
    }
    assert!(app.read("Cargo.toml").contains("scion-plugin-payments = { path = \"plugins/scion-plugin-payments\" }"));
    let scion_toml = app.read("scion.toml");
    assert!(scion_toml.contains("[plugins.payments]") && scion_toml.contains("payments = true"), "{scion_toml}");

    // Names that would not be valid Rust / wire identifiers are refused with a reason.
    let bad = scion(&["plugin", "new", "Payments", "--dir", app.0.to_str().unwrap(), "--methods", "pay"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("lowercase-kebab"));
    let word = scion(&["plugin", "new", "native", "--dir", app.0.to_str().unwrap(), "--methods", "pay"]);
    assert!(!word.status.success());
    assert!(String::from_utf8_lossy(&word.stderr).contains("a word of Java"));
    let none = scion(&["plugin", "new", "wallet", "--dir", app.0.to_str().unwrap(), "--methods", ""]);
    assert!(!none.status.success());
    assert!(String::from_utf8_lossy(&none.stderr).contains("at least one method"));
}

/// With no method named it has two that work, on both phones and in either language of Android. With types in the
/// line it has the client that is awaited, and a permission brings its keys.
#[test]
fn plugin_new_begins_with_something_that_works() {
    let app = App::local("sample");
    let dir = app.0.to_str().unwrap();
    stdout(&["plugin", "new", "greeter", "--dir", dir]);
    stdout(&["plugin", "new", "greeter-two", "--dir", dir, "--kotlin"]);
    let read = |plugin: &str, file: &str| app.read(&format!("plugins/scion-plugin-{plugin}/{file}"));
    for (plugin, file) in [("greeter", "native/ios/GreeterPlugin.swift"), ("greeter", "native/android/GreeterPlugin.java"), ("greeter-two", "native/android/GreeterTwoPlugin.kt")] {
        let adapter = read(plugin, file);
        assert!(adapter.contains("hello call name:text -> greeting:text") && adapter.contains("ticks stream -> count:int"), "{adapter}");
        assert!(!adapter.contains("missing(\"hello") && !adapter.contains("{{") && !adapter.contains(": .missing"), "{adapter}");
    }
    assert!(read("greeter", "src/lib.rs").contains("pub fn hello(&self, name: &str) -> Reply<HelloReply>"));

    let methods = "lens permission NSCameraUsageDescription android.permission.CAMERA; preview view; snap call main -> jpeg:bytes";
    stdout(&["plugin", "new", "lens", "--dir", dir, "--methods", methods]);
    let manifest = read("lens", "scion-plugin.toml");
    assert!(manifest.contains("\"NSCameraUsageDescription\" = \"Say here why") && manifest.contains("android.permission.CAMERA"), "{manifest}");
    assert!(read("lens", "src/lib.rs").contains("pub fn preview_view(&self)"));
    let error = stderr_of_failure(&["plugin", "new", "odd", "--dir", dir, "--methods", "pay call cents:number -> nothing"]);
    assert!(error.contains("malformed field 'cents:number'"), "{error}");
    let report = run_check(&app.0, false);
    assert!(report.passed, "{:?}", report.diagnostics);
}

/// Kotlin is there for who asks, and what it costs is said: Gradle compiles it.
#[test]
fn kotlin_is_written_only_when_asked_for() {
    let app = App::local("kotlin");
    let dir = app.0.to_str().unwrap();
    let new = stdout(&["plugin", "new", "wallet", "--dir", dir, "--methods", "pay", "--kotlin"]);
    assert!(new.contains("native/android/WalletPlugin.kt (every Android build compiles it, with Gradle"), "{new}");
    let wallet = "plugins/scion-plugin-wallet";
    assert!(app.read(&format!("{wallet}/native/android/WalletPlugin.kt")).contains("class WalletPlugin : ScionPlugin(\"wallet\")"));
    assert!(app.read(&format!("{wallet}/src/lib.rs")).contains("include_str!(\"../native/android/WalletPlugin.kt\")"));
    assert!(app.read(&format!("{wallet}/README.md")).contains("the Kotlin with Gradle"));
    assert!(!app.0.join(wallet).join("native/android/WalletPlugin.java").exists());

    let added = stdout(&["plugin", "add", "ble", "device-power", "--dir", dir, "--kotlin"]);
    assert!(added.contains("compiles it, with Gradle"), "{added}");
    assert!(app.0.join(".scion/plugins/scion-plugin-ble/adapters/android/BlePlugin.kt.tmpl").is_file());
    // The one that is written is in Java, and saying Kotlin does not lose it.
    assert!(added.contains("the adapter is written, in Java whatever `--kotlin` says"), "{added}");
    assert!(app.0.join(".scion/plugins/scion-plugin-device-power/native/android/DevicePowerPlugin.java").is_file());
}

/// `device-power` comes with both halves.
#[test]
fn an_adapter_that_is_written_comes_with_the_plugin() {
    let app = App::local("written");
    let added = stdout(&["plugin", "add", "device-power", "--dir", app.0.to_str().unwrap()]);
    assert!(added.contains("Android: the adapter is written (native/android/DevicePowerPlugin.java)"), "{added}");
    assert!(added.contains("iOS: the adapter is written (native/ios/DevicePowerPlugin.swift)"), "{added}");
    assert!(!added.contains("blocked on"), "{added}");
    let java = app.read(".scion/plugins/scion-plugin-device-power/native/android/DevicePowerPlugin.java");
    assert!(java.contains("package dev.scion.plugin.device_power;") && !java.contains("missing("));
    let report = run_check(&app.0, false);
    assert!(report.passed, "{:?}", report.diagnostics);
}

/// What the framework has, and what no build can make, is not generated: the crate would look like a plugin
/// and could never be one. One refusal is the refusal of the whole list, and nothing is written.
#[test]
fn add_refuses_what_the_framework_has_and_what_cannot_be_built() {
    let app = App::local("refused");
    let before = (app.read("Cargo.toml"), app.0.join("scion.toml").exists());
    let dir = app.0.to_str().unwrap();
    let error = stderr_of_failure(&["plugin", "add", "paymongo", "camera", "apns", "--dir", dir]);
    for expected in [
        "nothing was added",
        "camera: Scion has this already, as `sdk::camera`",
        "apns: Scion has this already, as `sdk::push`",
    ] {
        assert!(error.contains(expected), "missing {expected} in:\n{error}");
    }
    assert!(!error.contains("paymongo"), "the one that could be added is not blamed: {error}");
    assert_eq!((app.read("Cargo.toml"), app.0.join("scion.toml").exists()), before);
    assert!(!app.0.join(".scion/plugins").exists());

    // A crate that somebody wrote for the same slug is theirs: it is used, and nothing is generated.
    let own = App::local("refused-own");
    own.write("plugins/scion-plugin-camera/Cargo.toml", "[package]\nname = \"scion-plugin-camera\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    own.write("plugins/scion-plugin-camera/src/lib.rs", "");
    own.write("plugins/scion-plugin-camera/scion-plugin.toml", "[plugin]\nname = \"scion-plugin-camera\"\nnative = [\"ios\"]\n");
    let used = add_plugins(&own.0, &["camera"], false, AndroidLanguage::Java).unwrap();
    assert_eq!(used[0].origin, PluginOrigin::HandCrafted);
    assert!(!own.0.join(".scion/plugins").exists());

    // `info` says the same, and offers no install line for it.
    let camera = stdout(&["plugin", "info", "camera"]);
    assert!(camera.contains("Standing:   delegated: Scion has this as `sdk::camera`"), "{camera}");
    assert!(camera.contains("Not installed by `scion plugin add`") && !camera.contains("scion plugin add camera"), "{camera}");

    // What is added says how far it is from working.
    let output = stdout(&["plugin", "add", "paymongo", "mapbox", "onesignal", "--dir", dir]);
    for expected in [
        "tested against a generated mock only",
        "note: The view's parameters are JSON",
        "note: On iOS, images, delivery receipts and badges need a notification service extension",
    ] {
        assert!(output.contains(expected), "missing {expected} in:\n{output}");
    }
}
